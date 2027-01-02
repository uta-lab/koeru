//! `cargo xtask reentry` — 保存した基準点と、いまの文脈を比べて、何が変わったかを出す（D05）。
//!
//! ```text
//! cargo xtask reentry save --root <ID>... [--at <rev>] [--replace]
//! cargo xtask reentry show [--at <rev>] [--format md|json] [--budget <n>]
//! ```
//!
//! 出典は提案書 13（C8）。 比べる処理は持たない。 保存した commit を比較元にして、
//! `context --from` と同じ [`Built`] を作る。 ここが足すのは、保存の読み書き（[`checkpoint`]）と、
//! root ごとの状態（消えた、置き換えられた、後継が分かる・分からない）だけ。
//!
//! 分からないことは埋めない。 基準点が無ければ以前の理解を推し量らず、後継の記録が無ければ
//! 「後継は分からない」と出す。 人の名前や理解の度合いは、聞かないし残さない。
//!
//! 終了コード。 比べられたら、変化の有無や root の状態によらず 0。 基準点が無い、読めない、
//! 版が違う、commit が手元に無い、root が基準点の版に無い、`context` が不完全、は 0 以外。

use std::collections::{BTreeSet, VecDeque};
use std::fmt::Write as _;
use std::path::Path;
use std::process::ExitCode;

use serde_json::{Value, json};

use super::compare::Change;
use super::compile::{RootInput, World};
use super::{Built, Format, Output, Request, diagnostics, render};
use crate::diagnostic::{Diagnostic, Severity, render_json, render_json_with};
use crate::graph::NodeKey;
use crate::knowledge::Id;
use crate::repo::{self, RepoView, RevisionRef, ViewError};
use checkpoint::{Checkpoint, LOCATION, Loaded};

mod checkpoint;

const USAGE: &str = "使い方: cargo xtask reentry save --root <ID>... [--at <rev>] [--replace]
       cargo xtask reentry show [--at <rev>] [--format md|json] [--budget <n>]";

/// 出力（`show`）の JSON の形の版。 `context` の形の版とは別に数える。
const FORMAT_VERSION: u32 = 1;

/// `cargo xtask reentry` の引数（コマンド名を除く）を受けて、終了コードを返す。
pub(crate) fn run(args: &[String]) -> ExitCode {
    let command = match parse(args) {
        Ok(command) => command,
        Err(message) => {
            eprintln!("{message}\n{USAGE}");
            return ExitCode::FAILURE;
        }
    };
    let result = repo::repo_root()
        .map_err(|e| format!("リポジトリのルートが見つからない: {e}"))
        .and_then(|root| match &command {
            Command::Save(request) => save(&root, request),
            Command::Show(request) => show(&root, request),
        });
    match result {
        Ok(output) => {
            print!("{}", output.text);
            if output.ok {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            }
        }
        Err(message) => {
            eprintln!("reentry: {message}");
            ExitCode::FAILURE
        }
    }
}

// ## 引数

#[derive(Debug)]
enum Command {
    Save(SaveRequest),
    Show(ShowRequest),
}

#[derive(Debug)]
struct SaveRequest {
    roots: Vec<String>,
    at: Option<String>,
    /// 読めない保存、知らない版の保存を、上書きしてよい。
    replace: bool,
}

#[derive(Debug)]
struct ShowRequest {
    at: Option<String>,
    format: Format,
    budget: Option<usize>,
}

fn parse(args: &[String]) -> Result<Command, String> {
    let Some((name, rest)) = args.split_first() else {
        return Err("`save` か `show` を指定する".to_owned());
    };
    let saving = match name.as_str() {
        "save" => true,
        "show" => false,
        other => return Err(format!("知らない指定 `{other}`")),
    };
    let mut roots = Vec::new();
    let (mut at, mut format, mut budget, mut replace) = (None, Format::Markdown, None, false);
    let mut it = rest.iter();
    while let Some(arg) = it.next() {
        let mut value = |what: &str| -> Result<String, String> {
            it.next()
                .cloned()
                .ok_or_else(|| format!("{arg} の値が無い（{what}）"))
        };
        match arg.as_str() {
            "--at" => at = Some(value("版")?),
            "--root" if saving => roots.push(value("ID")?),
            "--replace" if saving => replace = true,
            "--format" if !saving => {
                format = match value("md か json")?.as_str() {
                    "md" => Format::Markdown,
                    "json" => Format::Json,
                    other => return Err(format!("--format は md か json: `{other}`")),
                };
            }
            "--budget" if !saving => {
                let raw = value("項目数")?;
                budget = Some(
                    raw.parse::<usize>()
                        .ok()
                        .filter(|n| *n > 0)
                        .ok_or_else(|| format!("--budget は 1 以上の整数: `{raw}`"))?,
                );
            }
            other => return Err(format!("`{name}` は引数 `{other}` を受けない")),
        }
    }
    if !saving {
        return Ok(Command::Show(ShowRequest { at, format, budget }));
    }
    if roots.is_empty() {
        return Err("--root が1つも無い".to_owned());
    }
    Ok(Command::Save(SaveRequest { roots, at, replace }))
}

// ## 保存

fn save(root: &Path, request: &SaveRequest) -> Result<Output, String> {
    let rev = request.at.as_deref().unwrap_or("HEAD");
    let view = RepoView::revision(root, rev).map_err(|e| e.to_string())?;
    let world = World::load(&view);
    let Some(RevisionRef::Revision { sha }) = &world.identity else {
        return Err(format!("版 `{rev}` の commit が分からない"));
    };
    let mut roots: Vec<Id> = Vec::new();
    for raw in &request.roots {
        let RootInput::Id(id) = RootInput::parse(raw) else {
            return Err("--root は ID だけを受ける。 path は保存しない".to_owned());
        };
        if world.graph.node(&NodeKey::Object(id.clone())).is_none() {
            return Err(format!(
                "`{}` が版 `{rev}` に無い。 保存していない",
                id.as_str()
            ));
        }
        if !roots.contains(&id) {
            roots.push(id);
        }
    }

    let path = checkpoint::path(root)?;
    let previous = match checkpoint::load(&path) {
        Loaded::Missing => None,
        Loaded::Ok(old) => Some(format!(
            "前の基準点（置き換えた）: commit `{}`、root {}",
            old.commit,
            ids_text(&old.roots)
        )),
        Loaded::Broken(_) | Loaded::UnsupportedVersion(_) if !request.replace => {
            return Err(format!(
                "git の共通ディレクトリの `{LOCATION}` に、読めない保存か知らない版の保存がある。 \
                 捨ててよければ `--replace` を付ける"
            ));
        }
        Loaded::Broken(_) | Loaded::UnsupportedVersion(_) => {
            Some("読めなかった前の保存を置き換えた".to_owned())
        }
    };
    let saved = Checkpoint {
        commit: sha.clone(),
        roots,
    };
    checkpoint::save(&path, &saved).map_err(|e| format!("保存できない: {e}"))?;

    let mut text = String::new();
    let _ = writeln!(text, "基準点を保存した。\n");
    let _ = writeln!(text, "- commit: `{}`", saved.commit);
    let _ = writeln!(text, "- root: {}", ids_text(&saved.roots));
    let _ = writeln!(
        text,
        "- 置き場所: git の共通ディレクトリの `{LOCATION}`（手元だけ。 commit に入らない）"
    );
    if let Some(previous) = previous {
        let _ = writeln!(text, "- {previous}");
    }
    let dirty = request.at.is_none()
        && matches!(
            RepoView::working_tree(root).identity(),
            Ok(RevisionRef::WorkingTree { dirty: true, .. })
        );
    if dirty {
        let _ = writeln!(text, "- 未コミットの変更は、基準点に入っていない");
    }
    Ok(Output { text, ok: true })
}

// ## 状態

/// 比較全体の状態。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Status {
    NoCheckpoint,
    Broken(&'static str),
    UnsupportedVersion(u64),
    CommitMissing,
    RootNotInBaseline,
    Unchanged,
    Changed,
}

impl Status {
    fn code(self) -> &'static str {
        match self {
            Self::NoCheckpoint => "no-checkpoint",
            Self::Broken(_) => "checkpoint-broken",
            Self::UnsupportedVersion(_) => "checkpoint-version-unsupported",
            Self::CommitMissing => "baseline-commit-missing",
            Self::RootNotInBaseline => "root-not-in-baseline",
            Self::Unchanged => "unchanged",
            Self::Changed => "changed",
        }
    }

    /// 比べられなかった理由の診断の code。 比べられた状態は持たない。
    fn error_code(self) -> Option<&'static str> {
        match self {
            Self::NoCheckpoint => Some("reentry.no-checkpoint"),
            Self::Broken(_) => Some("reentry.checkpoint-broken"),
            Self::UnsupportedVersion(_) => Some("reentry.checkpoint-version-unsupported"),
            Self::CommitMissing => Some("reentry.baseline-commit-missing"),
            Self::RootNotInBaseline => Some("reentry.root-not-in-baseline"),
            Self::Unchanged | Self::Changed => None,
        }
    }

    fn message(self) -> String {
        match self {
            Self::NoCheckpoint => "基準点が保存されていない。 以前に何を見ていたかは推測しない。 \
                 現在の判断は `cargo xtask context --root <ID|パス>` で読み、基準点は `reentry save` で保存する"
                .to_owned(),
            Self::Broken(reason) => format!(
                "保存した基準点が壊れている: {reason}（git の共通ディレクトリの `{LOCATION}`）。 \
                 中身は使っていない"
            ),
            Self::UnsupportedVersion(found) => format!(
                "保存した基準点の形の版が違う: 保存は {found}、この xtask が読むのは {}。 中身は使っていない",
                checkpoint::VERSION
            ),
            Self::CommitMissing => "基準点の commit が手元の履歴に無い。 何が変わったかは比べていない。 \
                 浅い clone なら `git fetch --unshallow`、別の clone で保存した commit なら fetch してから走らせる"
                .to_owned(),
            Self::RootNotInBaseline => "保存した root が、基準点の版に無い。 保存と版が合っていないので比べていない。 \
                 `reentry save` で取り直す"
                .to_owned(),
            Self::Unchanged => "この root の Context に、基準点からの意味の変化は無い。 \
                 コードや、Context に入らない文書の変化は見ていない"
                .to_owned(),
            Self::Changed => "基準点から変化がある".to_owned(),
        }
    }
}

/// 見ていた root の1件が、読む版でどうなっているか。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Fate {
    Present,
    SupersededKnown,
    SupersededUnknown,
    RemovedKnown,
    RemovedUnknown,
    /// 読む版に無い。 基準点の版を読めないので、消えたのかは分からない。
    Absent,
    NotInBaseline,
}

impl Fate {
    fn code(self) -> &'static str {
        match self {
            Self::Present => "present",
            Self::SupersededKnown => "superseded-successor-known",
            Self::SupersededUnknown => "superseded-successor-unknown",
            Self::RemovedKnown => "removed-successor-known",
            Self::RemovedUnknown => "removed-successor-unknown",
            Self::Absent => "absent",
            Self::NotInBaseline => "not-in-baseline",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct RootFate {
    id: Id,
    fate: Fate,
    /// 後継のうち、読む版に在って、さらに置き換えられていないもの。
    successors: Vec<Id>,
    /// 記録が後継として挙げたものの全部。 消えたものや、さらに置き換えられたものを含む。
    named: Vec<Id>,
}

impl RootFate {
    fn sentence(&self) -> String {
        let named = || {
            if self.named.is_empty() {
                String::new()
            } else {
                format!(
                    "（後継に挙がる {} は、読む版に無いか、さらに置き換えられている）",
                    ids_text(&self.named)
                )
            }
        };
        match self.fate {
            Fate::Present => "読む版にあり、置き換えられていない".to_owned(),
            Fate::SupersededKnown => format!(
                "置き換えられた。 後継が分かっている: {}",
                ids_text(&self.successors)
            ),
            Fate::SupersededUnknown => {
                format!(
                    "置き換えられたと書かれているが、後継は分からない{}",
                    named()
                )
            }
            Fate::RemovedKnown => format!(
                "消えた。 後継が分かっている: {}",
                ids_text(&self.successors)
            ),
            Fate::RemovedUnknown => format!("消えた。 後継は分からない{}", named()),
            Fate::Absent => {
                format!("読む版に無い。 消えたのかは分からない{}", named())
            }
            Fate::NotInBaseline => "基準点の版に無い".to_owned(),
        }
    }
}

fn has(world: &World<'_>, id: &Id) -> bool {
    world.graph.node(&NodeKey::Object(id.clone())).is_some()
}

/// この版の記録が、`id` の後継として挙げるもの。 `supersedes` の edge と、`id` の `superseded_by`。
fn links(world: &World<'_>, id: &Id) -> BTreeSet<Id> {
    let declared = world
        .design
        .object(id)
        .and_then(|o| o.as_decision())
        .and_then(|d| d.superseded_by())
        .and_then(|s| s.parse().ok());
    world
        .design
        .successors(&world.graph, &NodeKey::Object(id.clone()))
        .into_iter()
        .chain(declared)
        .filter(|s| s != id)
        .collect()
}

/// 記録が、自分は置き換えられたと名乗っている。
fn declares_superseded(world: &World<'_>, id: &Id) -> bool {
    world.design.object(id).is_some_and(|o| {
        o.as_decision().is_some_and(|d| d.declares_superseded())
            || o.as_hypothesis().is_some_and(|h| h.declares_superseded())
    })
}

/// 読む版に在る記録は、読む版の結びつきだけを使う——取り消された置き換えを生き返らせない。
/// 消えた記録は、基準点の版の結びつきも使う——後継が旧い記録の ID を欄から外すと、読む版には
/// 結びつきが残らない。
fn next_of(now: &World<'_>, before: Option<&World<'_>>, id: &Id) -> BTreeSet<Id> {
    let mut out = links(now, id);
    if let Some(before) = before
        && !has(now, id)
    {
        out.extend(links(before, id));
    }
    out
}

fn fate_of(now: &World<'_>, before: Option<&World<'_>>, id: &Id) -> RootFate {
    let mut seen = BTreeSet::from([id.clone()]);
    let mut queue = VecDeque::from([id.clone()]);
    let (mut successors, mut named) = (Vec::new(), Vec::new());
    while let Some(at) = queue.pop_front() {
        let next = next_of(now, before, &at);
        if at != *id && next.is_empty() && has(now, &at) && !declares_superseded(now, &at) {
            successors.push(at);
        }
        for n in next {
            if seen.insert(n.clone()) {
                named.push(n.clone());
                queue.push_back(n);
            }
        }
    }
    successors.sort();
    named.sort();

    let present = has(now, id);
    let fate = match before.map(|b| has(b, id)) {
        Some(false) => Fate::NotInBaseline,
        _ if present && named.is_empty() && !declares_superseded(now, id) => Fate::Present,
        _ if present && successors.is_empty() => Fate::SupersededUnknown,
        _ if present => Fate::SupersededKnown,
        _ if !successors.is_empty() => Fate::RemovedKnown,
        Some(true) => Fate::RemovedUnknown,
        None => Fate::Absent,
    };
    RootFate {
        id: id.clone(),
        fate,
        successors,
        named,
    }
}

// ## 比較

struct Report {
    status: Status,
    checkpoint: Option<Checkpoint>,
    roots: Vec<RootFate>,
    built: Option<Built>,
    /// 基準点が、読む地点の祖先だと確かめられなかった。
    off_history: bool,
}

impl Report {
    fn stopped(status: Status, checkpoint: Option<Checkpoint>) -> Self {
        Self {
            status,
            checkpoint,
            roots: Vec::new(),
            built: None,
            off_history: false,
        }
    }
}

fn show(root: &Path, request: &ShowRequest) -> Result<Output, String> {
    let now_view = match &request.at {
        None => RepoView::working_tree(root),
        Some(rev) => match RepoView::revision(root, rev) {
            Ok(view) => view,
            Err(e) if request.format == Format::Json => {
                return Ok(unresolved(root, e.to_string()));
            }
            Err(e) => return Err(e.to_string()),
        },
    };
    let report = match checkpoint::load(&checkpoint::path(root)?) {
        Loaded::Missing => Report::stopped(Status::NoCheckpoint, None),
        Loaded::Broken(reason) => Report::stopped(Status::Broken(reason), None),
        Loaded::UnsupportedVersion(found) => {
            Report::stopped(Status::UnsupportedVersion(found), None)
        }
        Loaded::Ok(saved) => compare_with(root, request, &now_view, saved)?,
    };
    Ok(emit(root, request.format, &report))
}

/// `--at` を解決できないときの JSON。 `context` と同じ封筒で返す。
fn unresolved(root: &Path, message: String) -> Output {
    let diagnostic = Diagnostic {
        severity: Severity::Error,
        code: "reentry.revision-unresolved",
        location: None,
        message,
    };
    let text = format!("{}\n", render_json("reentry", &[diagnostic], Some(root)));
    Output { text, ok: false }
}

fn compare_with(
    root: &Path,
    request: &ShowRequest,
    now_view: &RepoView,
    saved: Checkpoint,
) -> Result<Report, String> {
    let before_view = match RepoView::revision(root, &saved.commit) {
        Ok(view) => Some(view),
        Err(ViewError::NoSuchRevision(_)) => None,
        Err(e) => return Err(e.to_string()),
    };
    let now = World::load(now_view);
    let before = before_view.as_ref().map(World::load);
    let roots: Vec<RootFate> = saved
        .roots
        .iter()
        .map(|id| fate_of(&now, before.as_ref(), id))
        .collect();
    if roots.iter().any(|r| r.fate == Fate::NotInBaseline) {
        return Ok(Report {
            roots,
            ..Report::stopped(Status::RootNotInBaseline, Some(saved))
        });
    }

    // 後継は root に足して比べる。 消えた root だけで比べると、後継が引き継いだ制約まで
    // 「Context から外れた」と出る。 基準点が読めないときは、読む版に在るものだけを渡す。
    let mut wanted: Vec<Id> = roots
        .iter()
        .filter(|r| before.is_some() || has(&now, &r.id))
        .map(|r| r.id.clone())
        .collect();
    let mut added: Vec<Id> = Vec::new();
    for successor in roots.iter().flat_map(|r| &r.successors) {
        if !wanted.contains(successor) {
            wanted.push(successor.clone());
            added.push(successor.clone());
        }
    }
    let built = (!wanted.is_empty()).then(|| {
        let context = Request {
            roots: wanted.iter().map(|id| id.as_str().to_owned()).collect(),
            at: request.at.clone(),
            from: before.is_some().then(|| saved.commit.clone()),
            format: request.format,
            budget: request.budget,
        };
        let mut built = Built::new(&context, &now, before.as_ref());
        // 足した root が基準点に無かったことは、ここが root を足した結果で、意味の変化ではない。
        if let Some(changes) = &mut built.changes {
            changes.list.retain(|c| {
                !matches!(c, Change::MappingChanged { root: RootInput::Id(id), .. } if added.contains(id))
            });
        }
        built
    });

    let status = match built.as_ref().and_then(|b| b.changes.as_ref()) {
        _ if before.is_none() => Status::CommitMissing,
        Some(changes) if changes.list.is_empty() => Status::Unchanged,
        _ => Status::Changed,
    };
    let off_history = before.is_some() && !is_ancestor(root, &saved.commit, now.identity.as_ref());
    Ok(Report {
        status,
        checkpoint: Some(saved),
        roots,
        built,
        off_history,
    })
}

/// `commit` が、読む地点の祖先か。 git が答えられないときも、確かめられないとして `false`。
fn is_ancestor(root: &Path, commit: &str, at: Option<&RevisionRef>) -> bool {
    let head = match at {
        Some(RevisionRef::Revision { sha }) => sha,
        Some(RevisionRef::WorkingTree { head, .. }) => head,
        None => return false,
    };
    repo::git(root, &["merge-base", commit, head]).is_ok_and(|base| base.trim() == commit)
}

// ## 出力

const OFF_HISTORY: &str = "基準点が、読む地点の祖先だと確かめられない。 別の枝の変更が、\
     「外れた」「消えた」として出ることがある";

fn ids_text(ids: &[Id]) -> String {
    ids.iter()
        .map(|i| format!("`{}`", i.as_str()))
        .collect::<Vec<_>>()
        .join("、")
}

fn emit(root: &Path, format: Format, report: &Report) -> Output {
    let ok = report.status.error_code().is_none()
        && report
            .built
            .as_ref()
            .is_none_or(|b| b.incomplete.is_empty());
    let text = match format {
        Format::Markdown => markdown(report),
        Format::Json => {
            let payload = Some(("reentry", json_payload(report)));
            format!(
                "{}\n",
                render_json_with("reentry", &all_diagnostics(report), Some(root), payload)
            )
        }
    };
    Output { text, ok }
}

fn markdown(report: &Report) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "# Re-entry\n");
    let _ = writeln!(
        out,
        "- 状態: `{}`。 {}",
        report.status.code(),
        report.status.message()
    );
    if let Some(saved) = &report.checkpoint {
        let _ = writeln!(out, "- 基準点の commit: `{}`", saved.commit);
        let _ = writeln!(out, "- 見ていた root: {}", ids_text(&saved.roots));
    }
    if report.off_history {
        let _ = writeln!(out, "- 注意: {OFF_HISTORY}");
    }
    if !report.roots.is_empty() {
        let _ = writeln!(out, "\n## root の状態\n");
        for r in &report.roots {
            let _ = writeln!(
                out,
                "- `{}`: `{}`。 {}",
                r.id.as_str(),
                r.fate.code(),
                r.sentence()
            );
        }
    }
    if let Some(built) = &report.built {
        let _ = writeln!(out);
        out.push_str(&render::markdown(&built.view()));
    }
    out
}

fn texts(ids: &[Id]) -> Vec<&str> {
    ids.iter().map(Id::as_str).collect()
}

fn json_payload(report: &Report) -> Value {
    json!({
        "version": FORMAT_VERSION,
        "status": report.status.code(),
        "checkpoint": report.checkpoint.as_ref().map(|c| json!({
            "commit": c.commit,
            "roots": texts(&c.roots),
        })),
        "baseline_is_ancestor": report
            .built
            .as_ref()
            .filter(|b| b.from.is_some())
            .map(|_| !report.off_history),
        "roots": report.roots.iter().map(|r| json!({
            "id": r.id.as_str(),
            "state": r.fate.code(),
            "successors": texts(&r.successors),
            "named_successors": texts(&r.named),
        })).collect::<Vec<_>>(),
        "context": report.built.as_ref().map(|b| render::json_payload(&b.view())),
    })
}

fn all_diagnostics(report: &Report) -> Vec<Diagnostic> {
    let plain = |severity, code, message: String| Diagnostic {
        severity,
        code,
        location: None,
        message,
    };
    let mut out = Vec::new();
    if let Some(code) = report.status.error_code() {
        out.push(plain(Severity::Error, code, report.status.message()));
    }
    if report.off_history {
        out.push(plain(
            Severity::Note,
            "reentry.baseline-not-ancestor",
            OFF_HISTORY.to_owned(),
        ));
    }
    if let Some(built) = &report.built {
        out.extend(diagnostics(&built.now, &built.incomplete));
    }
    out
}
