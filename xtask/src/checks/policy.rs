//! `design/policy.toml` を読み、`check-meta` の一部として当てる（`DEC-Q9VX1S`）。
//!
//! 何を通すかの値は `policy.toml` が持ち、ここは当て方だけを持つ。
//!
//! - meta の記録が、GitHub に残す経緯の欄を持たない
//! - workflow の起動条件と、`github.event` から引く道は、一覧にあるものだけ
//! - Issue のひな形が、担当を自動で付けない
//!
//! workflow は YAML も式も解釈せず、注釈と文字列を区別せずに字を探す。 大文字小文字は区別しない。
//! `github` を丸ごと渡す形、添字や `*` で引く形、`GITHUB_EVENT_PATH` も落とす。
//!
//! 見ないもの。 workflow を足す PR のレビューで見る。
//!
//! - YAML のエスケープなどで字を隠したもの
//! - 外の action と再利用 workflow、`.github/actions/` の中。 action が自分で読むイベント
//!   （`actions/github-script` の `context.payload` など）
//! - `run:` の中で `gh` が引いた文、`.github/scripts` の外の script
//! - 許した値の使い方。 枝の名前（`head.ref`、`github.head_ref`）は人が決められる字

use std::collections::BTreeSet;
use std::path::Path;

use super::CheckContext;
use crate::diagnostic::{Location, Report};
use crate::repo::RepoView;

const POLICY: &str = "design/policy.toml";
/// このひな形があるのに決まりが無ければ落とす。 決まりを消しただけで、検査が黙って外れない。
const SIGNAL_FORM: &str = ".github/ISSUE_TEMPLATE/design-signal.yml";
const WORKFLOWS: &str = ".github/workflows";
const SCRIPTS: &str = ".github/scripts";
const FORMS: &str = ".github/ISSUE_TEMPLATE";
/// イベントの中身（題と本文を含む）を書いたファイルの場所。
const EVENT_FILE: &str = "github_event_path";

struct Policy {
    github_only_fields: Vec<String>,
    allowed_triggers: Vec<String>,
    allowed_event_paths: Vec<String>,
    forbidden_form_keys: Vec<String>,
}

pub(super) fn check_policy(ctx: &CheckContext<'_>, rep: &mut Report) {
    let view = RepoView::working_tree(ctx.root);
    let text = match view.read(POLICY) {
        Ok(Some(text)) => text,
        Ok(None) => {
            if view.exists(SIGNAL_FORM) {
                rep.error_code(
                    "policy.missing",
                    format!("{SIGNAL_FORM} があるのに {POLICY} が無い"),
                );
            }
            return;
        }
        Err(e) => {
            rep.error_code("policy.unreadable", format!("{POLICY}: {e}"));
            return;
        }
    };
    let policy = match parse(&text) {
        Ok(policy) => policy,
        Err(problems) => {
            for p in problems {
                rep.error_at(
                    "policy.invalid",
                    Some(Location::new(ctx.root.join(POLICY), None)),
                    format!("{POLICY}: {p}"),
                );
            }
            return;
        }
    };

    for e in ctx.entries {
        let mut found = Vec::new();
        fields_in(&e.table, "", &policy.github_only_fields, &mut found);
        for field in found {
            rep.error_at(
                "policy.process-field-in-meta",
                Some(Location::new(&e.path, None)),
                format!(
                    "{}: `{field}` は Issue と PR に残す経緯で、meta の記録には写さない（{POLICY}）",
                    e.path.display()
                ),
            );
        }
    }

    let yaml = [".yml", ".yaml"];
    let workflows = each_file(&view, WORKFLOWS, &yaml, rep, |rel, text, rep| {
        check_triggers(ctx.root, rel, text, &policy, rep);
        check_references(ctx.root, rel, text, &policy, rep);
    });
    let scripts = [".sh", ".ps1", ".py", ".js", ".mjs", ".ts"];
    each_file(&view, SCRIPTS, &scripts, rep, |rel, text, rep| {
        check_references(ctx.root, rel, text, &policy, rep);
    });
    let form_suffixes = [".yml", ".yaml", ".md"];
    let forms = each_file(&view, FORMS, &form_suffixes, rep, |rel, text, rep| {
        for key in &policy.forbidden_form_keys {
            if has_top_level_key(text, key) {
                rep.error_at(
                    "policy.form-key",
                    Some(Location::new(ctx.root.join(rel), None)),
                    format!("{rel}: Issue のひな形に `{key}` を置かない（{POLICY}）"),
                );
            }
        }
    });
    rep.note_code(
        "policy.checked",
        format!(
            "{POLICY}: meta のファイル {}、workflow {workflows}、Issue のひな形 {forms} を見た",
            ctx.entries.len()
        ),
    );
}

/// `dir` の下の、`suffixes` のファイルを読んで渡す。 返すのは読めた数。
fn each_file(
    view: &RepoView,
    dir: &str,
    suffixes: &[&str],
    rep: &mut Report,
    mut f: impl FnMut(&str, &str, &mut Report),
) -> usize {
    for why in view.unreadable_dirs(dir) {
        rep.error_code("policy.unreadable", why);
    }
    let mut count = 0;
    for rel in view.walk(dir) {
        if !suffixes.iter().any(|s| rel.ends_with(s)) {
            continue;
        }
        match view.read(&rel) {
            Ok(Some(text)) => {
                count += 1;
                f(&rel, &text, rep);
            }
            Ok(None) => rep.error_code("policy.unreadable", format!("{rel}: 読めない")),
            Err(e) => rep.error_code("policy.unreadable", format!("{rel}: {e}")),
        }
    }
    count
}

/// 形が合わなければ、合わない所を全部返す。
fn parse(text: &str) -> Result<Policy, Vec<String>> {
    let mut table = text
        .parse::<toml::Table>()
        .map_err(|e| vec![format!("TOML として読めない: {e}")])?;
    let mut problems = Vec::new();
    if table
        .remove("schema")
        .as_ref()
        .and_then(toml::Value::as_str)
        != Some("design-policy")
    {
        problems.push("`schema = 'design-policy'` が無い".to_owned());
    }
    let mut process = section(&mut table, "process", &mut problems);
    let mut untrusted = section(&mut table, "untrusted_text", &mut problems);
    let mut read = |table: &mut toml::Table, section: &str, key: &str| {
        list(table, section, key, &mut problems)
    };
    let policy = Policy {
        github_only_fields: read(&mut process, "process", "github_only_fields"),
        allowed_triggers: read(&mut untrusted, "untrusted_text", "allowed_triggers"),
        allowed_event_paths: read(&mut untrusted, "untrusted_text", "allowed_event_paths"),
        forbidden_form_keys: read(&mut untrusted, "untrusted_text", "forbidden_form_keys"),
    };
    // 読まない項目は、書いた人が効いていると思い込む。
    let unknown = table
        .keys()
        .cloned()
        .chain(process.keys().map(|k| format!("process.{k}")))
        .chain(untrusted.keys().map(|k| format!("untrusted_text.{k}")));
    problems.extend(unknown.map(|k| format!("知らない項目 `{k}`")));
    if problems.is_empty() {
        Ok(policy)
    } else {
        Err(problems)
    }
}

fn section(table: &mut toml::Table, name: &str, problems: &mut Vec<String>) -> toml::Table {
    if let Some(toml::Value::Table(t)) = table.remove(name) {
        t
    } else {
        problems.push(format!("`[{name}]` が無い"));
        toml::Table::new()
    }
}

fn list(
    table: &mut toml::Table,
    section: &str,
    key: &str,
    problems: &mut Vec<String>,
) -> Vec<String> {
    let values: Option<Vec<String>> = table.remove(key).and_then(|v| {
        v.as_array()?
            .iter()
            .map(|v| v.as_str().filter(|s| !s.is_empty()).map(str::to_owned))
            .collect()
    });
    match values {
        Some(values) if !values.is_empty() => values,
        _ => {
            problems.push(format!("`{section}.{key}` は、空でない文字列の配列で書く"));
            Vec::new()
        }
    }
}

/// `names` のどれかを名乗る欄を、どの深さでも拾う。
fn fields_in(table: &toml::Table, prefix: &str, names: &[String], out: &mut Vec<String>) {
    for (key, value) in table {
        let path = format!("{prefix}{key}");
        if names.contains(key) {
            out.push(path.clone());
        }
        fields_in_value(value, &path, names, out);
    }
}

fn fields_in_value(value: &toml::Value, path: &str, names: &[String], out: &mut Vec<String>) {
    match value {
        toml::Value::Table(t) => fields_in(t, &format!("{path}."), names, out),
        toml::Value::Array(a) => {
            for v in a {
                fields_in_value(v, path, names, out);
            }
        }
        _ => {}
    }
}

fn check_triggers(root: &Path, rel: &str, text: &str, policy: &Policy, rep: &mut Report) {
    let at = || Some(Location::new(root.join(rel), None));
    let Some(names) = triggers(text) else {
        rep.error_at(
            "policy.workflow-on",
            at(),
            format!("{rel}: 起動条件は、`on:` だけの行の下に、字下げした `名前:` を並べて書く"),
        );
        return;
    };
    for name in names {
        if !policy.allowed_triggers.iter().any(|t| t == name) {
            rep.error_at(
                "policy.workflow-trigger",
                at(),
                format!("{rel}: 起動条件 `{name}` は許していない（{POLICY} の allowed_triggers）"),
            );
        }
    }
}

/// `on:` の下に、1段字下げして並ぶ名前。 この形で書いていなければ `None`。
fn triggers(text: &str) -> Option<Vec<&str>> {
    let mut lines = text.lines().skip_while(|line| {
        line.strip_prefix("on:").is_none_or(|rest| {
            let value = rest.trim_start();
            !(value.is_empty() || value.starts_with('#'))
        })
    });
    lines.next()?;
    let mut indent = None;
    let mut names = Vec::new();
    for line in lines {
        let body = line.trim_start();
        if body.is_empty() || body.starts_with('#') {
            continue;
        }
        let depth = line.len() - body.len();
        if depth == 0 {
            // 字下げせずに並べた列は、下に何も無いと読まずに断る。
            if body.starts_with('-') {
                return None;
            }
            break;
        }
        let child = *indent.get_or_insert(depth);
        if depth < child {
            return None;
        }
        if depth == child {
            names.push(body.split_once(':')?.0.trim_end());
        }
    }
    (!names.is_empty()).then_some(names)
}

fn check_references(root: &Path, rel: &str, text: &str, policy: &Policy, rep: &mut Report) {
    for (line, reference) in refused_references(text, &policy.allowed_event_paths) {
        rep.error_at(
            "policy.workflow-event",
            Some(Location::new(root.join(rel), Some(line))),
            format!(
                "{rel}:{line}: `{reference}` の引き方は許していない（{POLICY} の allowed_event_paths）"
            ),
        );
    }
}

/// 通せない引き方と、その行。
fn refused_references(text: &str, allowed: &[String]) -> BTreeSet<(usize, String)> {
    let is_name = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '-';
    // ASCII だけを畳むので、`text` と同じ位置で切れる。
    let lower = text.to_ascii_lowercase();
    let line_of = |at: usize| lower[..at].matches('\n').count() + 1;
    let mut out: BTreeSet<(usize, String)> = lower
        .match_indices(EVENT_FILE)
        .map(|(at, found)| (line_of(at), text[at..at + found.len()].to_owned()))
        .collect();
    for (at, head) in lower.match_indices("github") {
        let mut rest = &lower[at + head.len()..];
        // 長い名前の一部（`github_token`、`my-github`）は、文脈ではない。
        if lower[..at].ends_with(is_name) || rest.starts_with(is_name) {
            continue;
        }
        let mut path = Vec::new();
        let opened = loop {
            let after = rest.trim_start();
            let Some(dotted) = after.strip_prefix('.') else {
                // 添字と、丸ごと渡す形。 後ろが語や `/` なら、文かパス。
                break after.starts_with('[')
                    || (path.is_empty()
                        && after.starts_with([')', '}', ',', '|', '&', '=', '!', '<', '>']));
            };
            let dotted = dotted.trim_start();
            let end = dotted.find(|c| !is_name(c)).unwrap_or(dotted.len());
            if end == 0 {
                // `.*` と `.[` は塊を引く。 ほかは文の句点。
                break dotted.starts_with(['*', '[']);
            }
            path.push(&dotted[..end]);
            rest = &dotted[end..];
        };
        let refused = opened
            || match path.split_first() {
                Some((&"event", under)) => {
                    let under = under.join(".");
                    !allowed.iter().any(|a| a.eq_ignore_ascii_case(&under))
                }
                Some((&first, _)) => first == "event_path",
                None => false,
            };
        if refused {
            let end = lower.len() - rest.len();
            out.insert((line_of(at), text[at..end].to_owned()));
        }
    }
    out
}

fn has_top_level_key(text: &str, key: &str) -> bool {
    text.lines().any(|line| {
        line.strip_prefix(key)
            .is_some_and(|rest| rest.trim_start().starts_with(':'))
    })
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;
    use crate::diagnostic::Severity;
    use crate::knowledge::{self, Entry, KnowledgeSnapshot};

    /// 一時ディレクトリに、渡されたファイルを置く。
    fn repo(name: &str, files: &[(&str, &str)]) -> PathBuf {
        // 試験は並んで走る。 同じ名前を渡しても、同じ場所を書き換え合わない。
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let unique = NEXT.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!(
            "xtask-policy-{}-{unique}-{name}",
            std::process::id()
        ));
        if root.exists() {
            fs::remove_dir_all(&root).expect("前の実行の分を消せる");
        }
        fs::create_dir_all(root.join("meta")).expect("meta を作れる");
        for (rel, text) in files {
            let path = root.join(rel);
            fs::create_dir_all(path.parent().expect("親がある")).expect("親を作れる");
            fs::write(path, text).expect("書ける");
        }
        root
    }

    const REAL: &str = include_str!("../../../design/policy.toml");

    const QUIET_WORKFLOW: &str = "on:\n  pull_request:\njobs: {}\n";

    fn real_root() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("..")
    }

    fn run(root: &Path, entries: &[Entry]) -> Report {
        let snapshot = KnowledgeSnapshot::default();
        let ctx = CheckContext {
            root,
            entries,
            snapshot: &snapshot,
            args: &[],
        };
        let mut rep = Report::default();
        check_policy(&ctx, &mut rep);
        rep
    }

    fn errors(rep: &Report) -> Vec<&'static str> {
        rep.diagnostics()
            .iter()
            .filter(|d| d.severity == Severity::Error)
            .map(|d| d.code)
            .collect()
    }

    fn errors_of(name: &str, files: &[(&str, &str)]) -> Vec<&'static str> {
        let mut all = vec![(POLICY, REAL)];
        all.extend_from_slice(files);
        let root = repo(name, &all);
        let entries = knowledge::load(&root, &mut Report::default());
        let found = errors(&run(&root, &entries));
        fs::remove_dir_all(&root).expect("片付けられる");
        found
    }

    /// 起動条件に問題の無い workflow に `tail` を足して、落ちた code を返す。
    fn errors_of_workflow(name: &str, tail: &str) -> Vec<&'static str> {
        let text = format!("{QUIET_WORKFLOW}{tail}");
        errors_of(name, &[(".github/workflows/a.yml", &text)])
    }

    /// どの書き方も、足すと落ちる。
    fn refuses(group: &str, tails: &[&str]) {
        for (i, tail) in tails.iter().enumerate() {
            let found = errors_of_workflow(&format!("{group}-{i}"), tail);
            assert!(!found.is_empty(), "{tail}");
            assert!(
                found.iter().all(|code| *code == "policy.workflow-event"),
                "{tail}: {found:?}"
            );
        }
    }

    #[test]
    fn このリポジトリは決まりを持ち_違反が無い() {
        let root = real_root();
        let entries = knowledge::load(&root, &mut Report::default());
        assert!(!entries.is_empty());
        assert!(root.join(SIGNAL_FORM).exists());
        let rep = run(&root, &entries);
        assert_eq!(errors(&rep), Vec::<&str>::new(), "{:?}", rep.diagnostics());
        assert!(rep.diagnostics().iter().any(|d| d.code == "policy.checked"));
    }

    /// 一覧は、いまの workflow が読んでいるものだけ。 どれを外しても、本物の workflow が落ちる。
    #[test]
    fn 許す一覧に要らない行は無い() {
        let policy = parse(REAL).expect("本物の決まりは読める");
        let workflows: Vec<(String, String)> = RepoView::working_tree(&real_root())
            .walk(WORKFLOWS)
            .into_iter()
            .map(|rel| {
                let text = fs::read_to_string(real_root().join(&rel)).expect("読める");
                (rel, text)
            })
            .collect();
        assert!(!workflows.is_empty());
        let lists = [
            ("policy.workflow-trigger", &policy.allowed_triggers),
            ("policy.workflow-event", &policy.allowed_event_paths),
        ];
        for (code, entries) in lists {
            for entry in entries {
                let line = format!("  '{entry}',\n");
                let without = if REAL.contains(&line) {
                    REAL.replacen(&line, "", 1)
                } else {
                    REAL.replacen(&format!("'{entry}', "), "", 1)
                };
                assert_ne!(without, REAL, "{entry} を外せない");
                let mut files = vec![(POLICY, without.as_str())];
                files.extend(workflows.iter().map(|(r, t)| (r.as_str(), t.as_str())));
                let root = repo("narrowed", &files);
                let found = errors(&run(&root, &[]));
                assert!(!found.is_empty(), "{entry} は使われていない");
                assert!(found.iter().all(|c| *c == code), "{entry}: {found:?}");
                fs::remove_dir_all(&root).expect("片付けられる");
            }
        }
    }

    #[test]
    fn check_meta_から呼ばれる() {
        let root = repo("wired", &[(SIGNAL_FORM, "name: x\n")]);
        let snapshot = KnowledgeSnapshot::default();
        let ctx = CheckContext {
            root: &root,
            entries: &[],
            snapshot: &snapshot,
            args: &[],
        };
        let mut rep = Report::default();
        super::super::meta::check_meta(&ctx, &mut rep);
        assert!(errors(&rep).contains(&"policy.missing"));
        fs::remove_dir_all(&root).expect("片付けられる");
    }

    #[test]
    fn meta_の記録は経緯の欄をどの深さでも持てない() {
        let head = "schema = 'evidence'\nid = 'EVID-A00001'\n";
        for (name, body) in [
            ("top", "transcript = '発言の写し'\n"),
            ("nested", "[[findings]]\ncomments = ['一言']\n"),
        ] {
            let record = format!("{head}{body}");
            let found = errors_of(name, &[("meta/evidence/EVID-A00001.toml", &record)]);
            assert_eq!(found, ["policy.process-field-in-meta"], "{name}");
        }
        let record = format!("{head}options = ['採らなかった案']\n");
        let found = errors_of("result", &[("meta/evidence/EVID-A00001.toml", &record)]);
        assert_eq!(found, Vec::<&str>::new());
    }

    #[test]
    fn 一覧に無い起動条件は落ちる() {
        for (name, on) in [
            (
                "issues",
                "on:\n  push:\n\n  # 説明\n  issues:\n    types: [opened]\n",
            ),
            ("comment", "on:\n  issue_comment:\n"),
            ("target", "on:\n  pull_request_target:\n"),
            ("quoted", "on:\n  \"issues\":\n"),
            ("merge", "on:\n  push:\n  <<: *more\n"),
        ] {
            let found = errors_of(name, &[(".github/workflows/a.yml", on)]);
            assert_eq!(found, ["policy.workflow-trigger"], "{name}");
        }
    }

    #[test]
    fn 読める形でない起動条件は通さない() {
        for (name, on) in [
            ("missing", "jobs: {}\n"),
            ("scalar", "on: issues\n"),
            ("array", "on: [push]\n"),
            ("key", "\"on\":\n  push:\n"),
            ("empty", "on:\njobs: {}\n"),
            ("flat-list", "on:\n- issues\n"),
            ("list", "on:\n  - issues\n"),
        ] {
            let found = errors_of(name, &[(".github/workflows/a.yaml", on)]);
            assert_eq!(found, ["policy.workflow-on"], "{name}");
        }
    }

    #[test]
    fn 一覧に無い道は引けない() {
        refuses(
            "path",
            &[
                "env:\n  X: ${{ github.event.issue.body }}\n",
                "env:\n  X: ${{ github.event.workflow_run.display_title }}\n",
                "env:\n  X: ${{ github.event.head_commit.message }}\n",
                "env:\n  X: ${{ toJSON(github.event.changes) }}\n",
                "env:\n  X: ${{ github.event.pull_request.head.repo.description }}\n",
                "env:\n  X: ${{ github . event\n    . issue . body }}\n",
            ],
        );
    }

    #[test]
    fn 引用符や鍵の書き方では隠せない() {
        refuses(
            "hidden",
            &[
                "if: contains(format(''' #'), github.event.issue.body)\n",
                "env:\n  X: ${{ format('}} #{0}', github.event.issue.body) }}\n",
                "env:\n  X: '${{ format('' #'', github.event.issue.body) }}'\n",
                "'if': github.event.issue.body\n",
                "if : github.event.issue.body\n",
            ],
        );
    }

    #[test]
    fn 注釈の中でも落ちる() {
        refuses(
            "comment",
            &[
                "# ${{ github.event.issue.body }}\n",
                "run: |\n  # github.event.issue.title\n",
            ],
        );
    }

    #[test]
    fn 大文字小文字を変えても引けない() {
        refuses(
            "case",
            &[
                "env:\n  X: ${{ GitHub.Event.issue.body }}\n",
                "env:\n  X: ${{ GITHUB.EVENT.ISSUE.BODY }}\n",
                "env:\n  X: ${{ toJson(GitHub) }}\n",
            ],
        );
    }

    #[test]
    fn 丸ごと渡せない() {
        refuses(
            "whole",
            &[
                "env:\n  X: ${{ toJSON(github) }}\n",
                "env:\n  X: ${{ toJSON( github.* ) }}\n",
                "env:\n  X: ${{ toJSON(github.event) }}\n",
                "env:\n  X: ${{ toJSON(github.event.pull_request) }}\n",
                "env:\n  X: ${{ github.event.pull_request.labels.*.name }}\n",
                "env:\n  X: ${{ github }}\n",
                "env:\n  X: ${{ github || 'x' }}\n",
                "env:\n  X: ${{ format('{0}', github, 1) }}\n",
            ],
        );
    }

    #[test]
    fn 添字で引けない() {
        refuses(
            "index",
            &[
                "env:\n  X: ${{ github['event'] }}\n",
                "env:\n  X: ${{ github.event['issue']['body'] }}\n",
                "env:\n  X: ${{ GitHub [ 'Event' ].issue.number }}\n",
                "env:\n  X: ${{ github.event.pull_request.head.sha['x'] }}\n",
            ],
        );
    }

    #[test]
    fn イベントのファイルは読めない() {
        refuses(
            "file",
            &[
                "run: jq .issue.body \"$GITHUB_EVENT_PATH\"\n",
                "env:\n  X: ${{ github.event_path }}\n",
            ],
        );
        let found = errors_of(
            "script",
            &[(".github/scripts/a.sh", "cat \"$GITHUB_EVENT_PATH\"\n")],
        );
        assert_eq!(found, ["policy.workflow-event"]);
    }

    #[test]
    fn 式でない字と許した道は通る() {
        let tail = "\
# GitHub のランナーに入っている。 github.com と .github/ は式ではない。
jobs:
  a:
    steps:
      - uses: actions/github-script@v7
        if: github.ref == 'refs/heads/main' && github.event_name == 'push'
        run: |
          git config user.name \"github-actions[bot]\"
          curl https://github.com/x/y .github/scripts/a.sh \"$GITHUB_TOKEN\"
      - env:
          A: ${{ GitHub.Event.Pull_Request.Base.SHA }}
          B: ${{ github.event.pull_request.head.repo.full_name == github.repository }}
          C: ${{ github.head_ref }}
";
        assert_eq!(errors_of_workflow("quiet", tail), Vec::<&str>::new());
    }

    #[test]
    fn issue_のひな形は担当を付けられない() {
        for (name, rel, text) in [
            (
                "form",
                ".github/ISSUE_TEMPLATE/a.yml",
                "name: a\nassignees: [x]\n",
            ),
            (
                "front-matter",
                ".github/ISSUE_TEMPLATE/a.md",
                "---\nassignees: x\n---\n",
            ),
        ] {
            let found = errors_of(name, &[(rel, text)]);
            assert_eq!(found, ["policy.form-key"], "{name}");
        }
    }

    #[test]
    fn 形の崩れた決まりは落ちる() {
        let cases = [
            ("schema", REAL.replace("'design-policy'", "'other'")),
            ("unknown", format!("{REAL}extra = 1\n")),
            ("empty", REAL.replace("['assignees']", "[]")),
        ];
        for (name, text) in cases {
            let root = repo(name, &[(POLICY, &text)]);
            assert_eq!(errors(&run(&root, &[])), ["policy.invalid"], "{name}");
            fs::remove_dir_all(&root).expect("片付けられる");
        }
    }

    #[test]
    fn ひな形も決まりも無いリポジトリには何も言わない() {
        let root = repo("absent", &[]);
        assert!(run(&root, &[]).diagnostics().is_empty());
        fs::remove_dir_all(&root).expect("片付けられる");
    }
}
