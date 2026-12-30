//! `check-meta` の一部: 切り替えの PR で、記録とその中身が前の版と同じか。
//!
//! 切り替え（`DEC-PLT-058`: 置き場所の移動、ID の付け直し、技術要件の分割）は機械の書き換えで、
//! 記録の意味を1つも変えない。 そのため切り替えの PR では、置き場所と ID だけを読み替えて、
//! 記録・仕様・引用が前の版と同じかを確かめる。 ふだんの PR では消えた ID を1行で知らせる。
//! 記録を消してよいのは ID を付け直したあとで、それまでは削除も落とす（`DEC-PLT-068`）。

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use crate::diagnostic::{Location, Report, Severity};
use crate::knowledge::{
    Entry, ID_POLICY_FILE, IdForms, Renames, ScanScope, UNREADABLE, fsl_sites_view, id_tokens,
    is_renumbered, is_requirement, keeps_legacy_samples, list_of, load_view, scanned_files, squash,
    str_of, with_schema,
};
use crate::repo::{
    META_DIR, MOVED_SPEC_DIR, RENAMES_PATH, RepoView, SPEC_DIR, ViewError, spec_dir,
};

/// 比べる1つの版。
pub(crate) struct Version<'v> {
    view: &'v RepoView,
    entries: Vec<Entry>,
    fsl: BTreeSet<String>,
    /// 読み込みの誤り。
    problems: Vec<String>,
    /// そのうち、本文を取り出せなかったもの。
    unreadable: Vec<String>,
}

/// 記録1件。 1件1ファイルのものと、収集ファイルの項目を同じに扱う。
struct Item<'e> {
    schema: &'static str,
    path: &'e Path,
    table: toml::Table,
}

impl<'v> Version<'v> {
    pub(crate) fn load(view: &'v RepoView) -> Self {
        let mut rep = Report::default();
        let entries = load_view(view, &mut rep);
        let errors = |only: Option<&str>| -> Vec<String> {
            rep.diagnostics()
                .iter()
                .filter(|d| d.severity == Severity::Error && only.is_none_or(|c| d.code == c))
                .map(|d| d.message.clone())
                .collect()
        };
        Self {
            view,
            entries,
            fsl: fsl_sites_view(view).into_keys().collect(),
            problems: errors(None),
            unreadable: errors(Some(UNREADABLE)),
        }
    }

    pub(crate) fn entries(&self) -> &[Entry] {
        &self.entries
    }

    pub(crate) fn problems(&self) -> &[String] {
        &self.problems
    }

    fn items(&self) -> BTreeMap<String, Item<'_>> {
        let mut out = BTreeMap::new();
        for e in &self.entries {
            let tables = if e.shape.entity.is_some() {
                vec![e.table.clone()]
            } else {
                e.items()
            };
            for table in tables {
                if let Some(id) = str_of(&table, "id").map(str::to_owned) {
                    out.insert(
                        id,
                        Item {
                            schema: e.shape.schema,
                            path: &e.path,
                            table,
                        },
                    );
                }
            }
        }
        out
    }

    fn rel(&self, path: &Path) -> String {
        let rel = path.strip_prefix(self.view.root()).unwrap_or(path);
        rel.to_string_lossy().replace('\\', "/")
    }

    fn is_moved(&self) -> bool {
        self.entries
            .iter()
            .any(|e| self.rel(&e.path).starts_with("meta/knowledge/"))
    }

    fn is_renumbered(&self, items: &BTreeMap<String, Item<'_>>) -> bool {
        is_renumbered(items.keys().chain(&self.fsl).map(String::as_str))
    }
}

/// 移す前の置き場所の書き方にそろえる。 両方の版に当てるので、移した先を説明する文も同じになる。
fn flatten_paths(text: &str) -> String {
    text.replace("meta/knowledge/", "meta/")
        .replace("meta/specs/", "specs/")
}

/// 切り替えの PR なら、記録・中身・引用を突き合わせて `true` を返す。 ふだんの PR なら、消えた ID を
/// 見て `false` を返す。
///
/// `replaced` は、別の検査が「ID が変わった」と報告した記録。 二重に出さない。
pub(crate) fn check_transition(
    old: &Version<'_>,
    new: &Version<'_>,
    renames: Option<&Renames>,
    replaced: &BTreeSet<String>,
    rep: &mut Report,
) -> bool {
    let (was, now) = (old.items(), new.items());
    let split = was.iter().any(|(id, item)| {
        let id = renames.map_or(id.as_str(), |r| r.follow(id));
        item.schema == "requirement-set" && now.get(id).is_some_and(|n| n.schema == "requirement")
    });
    let switching = renames.is_some()
        || split
        || old.is_moved() != new.is_moved()
        || spec_dir(old.view) != spec_dir(new.view)
        || old.is_renumbered(&was) != new.is_renumbered(&now);
    // 基準を読み切れなければ、読めなかった記録は消えても見えない。 ふだんの PR では、形の誤りを
    // 許す——schema を変えたあとに前の版を読むと、正しかった記録も今の形には合わない。
    let missed = if switching {
        &old.problems
    } else {
        &old.unreadable
    };
    for p in missed {
        rep.error_code(
            "meta.baseline-unavailable",
            format!("比較の基準を読み切れない: {p}"),
        );
    }
    if !switching {
        note_removed(old, new, &was, &now, replaced, rep);
        return false;
    }

    let none = Renames::default();
    let map = renames.unwrap_or(&none);
    if was.is_empty() || old.fsl.is_empty() {
        rep.error_code(
            "meta.nothing-compared",
            "比較の基準に、記録か FSL の要求が1件も無い",
        );
    }
    let old_ids: BTreeSet<&str> = was.keys().chain(&old.fsl).map(String::as_str).collect();
    let new_ids: BTreeSet<&str> = now.keys().chain(&new.fsl).map(String::as_str).collect();
    check_renames(map, &old_ids, &new_ids, rep);
    for id in &old_ids {
        if !new_ids.contains(map.follow(id)) {
            rep.error_code(
                "meta.record-lost",
                format!("`{id}` が切り替えで消えた。 付け直したのなら {RENAMES_PATH} に載せる"),
            );
        }
    }

    let same = |text: &str| flatten_paths(&map.apply(text));
    check_records(&was, &now, map, &same, rep);
    check_files(old, new, &same, rep);
    let (cited, documents) = check_citations(old, new, map, &same, rep);

    rep.note_code(
        "meta.transition",
        format!(
            "切り替えの比較: 記録 {} 件、FSL の要求 {} 件、引用 {cited} 件（{documents} ファイル）を、改名 {} 件を当てて突き合わせた",
            was.len(),
            old.fsl.len(),
            map.len()
        ),
    );
    let followed: BTreeSet<&str> = old_ids.iter().map(|id| map.follow(id)).collect();
    let added: Vec<&str> = new_ids.difference(&followed).copied().collect();
    if !added.is_empty() {
        rep.note_code(
            "meta.transition",
            format!(
                "切り替えと一緒に足された ID {} 件: {}",
                added.len(),
                added.join(", ")
            ),
        );
    }
    true
}

/// ふだんの PR。 消えた ID を知らせる。 付け直したあとの版では、記録を消してよく、残った引用だけを
/// 欄の行き先の検査と `check-references` が落とす。 付け直す前の版では、記録の削除そのものも
/// 落とす（[`refuse_removal`]）。
fn note_removed(
    old: &Version<'_>,
    new: &Version<'_>,
    was: &BTreeMap<String, Item<'_>>,
    now: &BTreeMap<String, Item<'_>>,
    replaced: &BTreeSet<String>,
    rep: &mut Report,
) {
    let mut gone: Vec<&str> = was
        .keys()
        .filter(|id| !now.contains_key(*id) && !replaced.contains(*id))
        .map(String::as_str)
        .collect();
    if !old.is_renumbered(was) {
        refuse_removal(old, new, was, &gone, rep);
    }
    gone.extend(old.fsl.difference(&new.fsl).map(String::as_str));
    if !gone.is_empty() {
        rep.note_code(
            "meta.record-removed",
            format!("基準から消えた ID {} 件: {}", gone.len(), gone.join(", ")),
        );
    }
}

/// ID を付け直すまでは、判断・問い・調査・仮説・技術要件の記録を消させない（`DEC-PLT-068`）。
/// 番号が使い回されるうえ、この形の版には、残った引用を検査が見ない場所がある。
fn refuse_removal(
    old: &Version<'_>,
    new: &Version<'_>,
    was: &BTreeMap<String, Item<'_>>,
    gone: &[&str],
    rep: &mut Report,
) {
    let removed: BTreeSet<String> = with_schema(&new.entries, "decision")
        .flat_map(|e| list_of(&e.table, "removes_requirements"))
        .collect();
    for &id in gone {
        let item = &was[id];
        let how = match item.schema {
            // `removes_requirements` で取り除けるのは技術要件だけ。 判断や問いを書いても消せない。
            schema if is_requirement(schema) => {
                if removed.contains(id) {
                    continue;
                }
                " 取り除くなら、その判断の removes_requirements に書く"
            }
            "decision" | "question" | "evidence" | "design-hypothesis" => "",
            _ => continue,
        };
        rep.error_code(
            "meta.record-lost",
            format!(
                "{}: `{id}` が消えた。 ID を付け直すまでは消さない（`DEC-PLT-068`）。{how}",
                old.rel(item.path)
            ),
        );
    }
}

/// 一覧の対が、2つの版にある ID と合うか。
fn check_renames(map: &Renames, old: &BTreeSet<&str>, new: &BTreeSet<&str>, rep: &mut Report) {
    let mut bad = |msg: String| {
        rep.error_at(
            "meta.renames-invalid",
            Some(Location::new(RENAMES_PATH, None)),
            format!("{RENAMES_PATH}: {msg}"),
        );
    };
    for (from, to) in map.pairs() {
        if !old.contains(from) {
            bad(format!("`{from}` は比較の基準に無い"));
        }
        if new.contains(from) {
            bad(format!("`{from}` がまだ残っている"));
        }
        if !new.contains(to) {
            bad(format!("`{to}` の実体が無い"));
        }
        if old.contains(to) {
            bad(format!("`{to}` は比較の基準でもう使われている"));
        }
    }
}

/// 文字列をすべて `f` に通す。
fn map_strings(v: &toml::Value, f: &impl Fn(&str) -> String) -> toml::Value {
    match v {
        toml::Value::String(s) => toml::Value::String(f(s)),
        toml::Value::Array(a) => toml::Value::Array(a.iter().map(|v| map_strings(v, f)).collect()),
        toml::Value::Table(t) => toml::Value::Table(map_table(t, f)),
        other => other.clone(),
    }
}

fn map_table(t: &toml::Table, f: &impl Fn(&str) -> String) -> toml::Table {
    t.iter()
        .map(|(k, v)| (k.clone(), map_strings(v, f)))
        .collect()
}

/// 値が違う欄の名前。
fn changed_fields<'t>(a: &'t toml::Table, b: &'t toml::Table) -> Vec<&'t str> {
    let keys: BTreeSet<&str> = a.keys().chain(b.keys()).map(String::as_str).collect();
    keys.into_iter()
        .filter(|k| a.get(*k) != b.get(*k))
        .collect()
}

/// 記録の中身が、ID と置き場所の書き換えのほかに変わっていないか。
fn check_records(
    was: &BTreeMap<String, Item<'_>>,
    now: &BTreeMap<String, Item<'_>>,
    map: &Renames,
    same: &impl Fn(&str) -> String,
    rep: &mut Report,
) {
    for (id, before) in was {
        let to = map.follow(id);
        let Some(after) = now.get(to) else { continue };
        let mut a = map_table(&before.table, same);
        let mut b = map_table(&after.table, &|s| flatten_paths(s));
        // 分割は、収集ファイルの項目に `schema` を足し、`needs_component` を落とす。
        if before.schema == "requirement-set" && after.schema == "requirement" {
            a.remove("needs_component");
            b.remove("schema");
        }
        let fields = changed_fields(&a, &b);
        if !fields.is_empty() {
            rep.error_at(
                "meta.record-changed",
                Some(Location::new(after.path, None)),
                format!(
                    "{}: `{to}` の {} が切り替えの前（`{id}`）と違う。 切り替えの PR では中身を変えない",
                    after.path.display(),
                    fields.join(" と ")
                ),
            );
        }
    }
}

/// meta と仕様のファイルのうち、本文を突き合わせないもの。 残っていることだけを見る。
///
/// - 文書（`.md`）: 置き場所が変わると相対リンクの深さが変わり、説明は人が直す。 引用の並びと、
///   違うファイルの一覧は [`check_citations`] が出す
/// - ID 規約: FSL の宣言から作る。 宣言が増えれば正しく変わる。 合っているかは
///   `meta.id-policy-stale` が見る
fn is_uncompared(rel: &str) -> bool {
    rel.ends_with(".md") || rel == format!("{MOVED_SPEC_DIR}/{ID_POLICY_FILE}")
}

/// meta と仕様のファイルか。
fn is_contract(rel: &str) -> bool {
    [META_DIR, SPEC_DIR]
        .iter()
        .any(|dir| rel.strip_prefix(dir).is_some_and(|r| r.starts_with('/')))
}

/// meta と仕様のファイルが残っているか。 記録でないものの本文と、収集ファイルの直下の欄も
/// 突き合わせる。
fn check_files(
    old: &Version<'_>,
    new: &Version<'_>,
    same: &impl Fn(&str) -> String,
    rep: &mut Report,
) {
    let sources: BTreeMap<String, &Entry> = new
        .entries
        .iter()
        .map(|e| (flatten_paths(&new.rel(&e.path)), e))
        .collect();
    let mut splits = BTreeSet::new();
    for e in old.entries.iter().filter(|e| e.shape.entity.is_none()) {
        let rel = old.rel(&e.path);
        let mut a = own_fields(e, same);
        match sources.get(&same(&rel)) {
            Some(after) => {
                let b = own_fields(after, &|s| flatten_paths(s));
                let fields = changed_fields(&a, &b);
                if !fields.is_empty() {
                    rep.error_at(
                        "meta.record-changed",
                        Some(Location::new(&after.path, None)),
                        format!(
                            "{}: ファイル直下の {} が切り替えの前と違う",
                            after.path.display(),
                            fields.join(" と ")
                        ),
                    );
                }
            }
            None if e.shape.schema == "requirement-set" => {
                splits.insert(rel.clone());
                // 領域の名前と旧い接頭辞は、opaque の ID を持つ1件1ファイルには行き先が無い。
                for k in ["schema", "domain", "domain_title", "prefix"] {
                    a.remove(k);
                }
                check_domain_fields(&rel, &a, new, rep);
            }
            None => rep.error_code("meta.file-lost", format!("{rel} が切り替えで消えた")),
        }
    }

    let owned = |v: &Version<'_>| -> Vec<String> {
        let mut rels = v.view.walk(META_DIR);
        rels.extend(v.view.walk(SPEC_DIR));
        rels
    };
    let after: BTreeMap<String, String> = owned(new)
        .into_iter()
        .map(|rel| (flatten_paths(&rel), rel))
        .collect();
    // 記録は ID で、分けた技術要件は上で見た。
    let records: BTreeSet<String> = old.entries.iter().map(|e| old.rel(&e.path)).collect();
    for rel in owned(old) {
        if records.contains(&rel) || rel == RENAMES_PATH || splits.contains(&rel) {
            continue;
        }
        let Some(to) = after.get(&same(&rel)) else {
            rep.error_code("meta.file-lost", format!("{rel} が切り替えで消えた"));
            continue;
        };
        if is_uncompared(&rel) {
            continue;
        }
        let read = |v: &Version<'_>, rel: &str| v.view.read(rel).ok().flatten();
        let (Some(a), Some(b)) = (read(old, &rel), read(new, to)) else {
            rep.error_code("meta.file-lost", format!("{rel} を読んで比べられない"));
            continue;
        };
        if let Some(line) = first_difference(&same(&a), &flatten_paths(&b)) {
            rep.error_at(
                "meta.spec-changed",
                Some(Location::new(to, Some(line))),
                format!("{to}:{line}: 本文が切り替えの前（{rel}）と違う"),
            );
        }
    }
}

/// 収集ファイルの直下の欄。 項目が ID を持たない表（資格の表）は、項目ごと含める。
fn own_fields(e: &Entry, f: &impl Fn(&str) -> String) -> toml::Table {
    let mut t = map_table(&e.table, f);
    if let Some((key, _, _)) = e.shape.collection
        && e.items().iter().any(|i| i.contains_key("id"))
    {
        t.remove(key);
    }
    t
}

/// 分けて無くなる技術要件のファイルが持っていた、領域全体にかかる欄（`domain_risks`）。
///
/// 1件1ファイルの技術要件には行き先が無い。 どの記録に移すかは人が決めるので、文が meta の
/// どこかに残っていることだけを見る。
fn check_domain_fields(rel: &str, fields: &toml::Table, new: &Version<'_>, rep: &mut Report) {
    let texts = |v: &toml::Value| {
        let mut out = Vec::new();
        collect_strings(v, &mut out);
        out
    };
    let kept: String = new
        .entries
        .iter()
        .flat_map(|e| e.table.values().flat_map(texts))
        .map(|s| squash(&flatten_paths(&s)) + "\n")
        .collect();
    for (key, value) in fields {
        let lost = texts(value)
            .iter()
            .filter(|s| !kept.contains(&squash(s)))
            .count();
        if lost > 0 {
            rep.error_code(
                "meta.record-lost",
                format!(
                    "{rel} の {key} のうち {lost} 件が、分割でどの記録にも残らない。 先に HYP・Q・DEC へ移す"
                ),
            );
        }
    }
}

fn collect_strings(v: &toml::Value, out: &mut Vec<String>) {
    match v {
        toml::Value::String(s) => out.push(s.clone()),
        toml::Value::Array(a) => a.iter().for_each(|v| collect_strings(v, out)),
        toml::Value::Table(t) => t.values().for_each(|v| collect_strings(v, out)),
        _ => {}
    }
}

/// 本文の引用が、付け直したあとの同じ記録を指しているか。 突き合わせた引用とファイルの数を返す。
///
/// 実在する別の ID に化けた引用は、参照の検査を通ってしまう。 前の版の引用が、写した先の ID で、
/// 同じファイルに同じ順で残っていることを確かめる。 足された引用は許す。
///
/// 本文を突き合わせていないファイルは、違うものを知らせる。 落とさないのは、生成物の作り直しや、
/// 人の言い換えが混ざりうるため。
fn check_citations(
    old: &Version<'_>,
    new: &Version<'_>,
    map: &Renames,
    same: &impl Fn(&str) -> String,
    rep: &mut Report,
) -> (usize, usize) {
    // 版から読むと、symlink は指す先のパスだけを本文に持つ。 作業ツリーの側はそれを辿らないので、
    // どちらにもあるものだけを比べる（消えたことは、引用を持つものについて言う）。
    let after: BTreeMap<String, String> = scanned_files(new.view, ScanScope::All)
        .into_iter()
        .map(|rel| (flatten_paths(&rel), rel))
        .collect();
    let rels: Vec<String> = scanned_files(old.view, ScanScope::All)
        .into_iter()
        // 索引は ID の順に並ぶので、付け直すと並びが変わる。 作り直したものと合うかは
        // `index-decisions --check` が見る。 例示を持つ文書は書き換えない。
        .filter(|rel| !rel.ends_with("/decisions/README.md") && !keeps_legacy_samples(rel))
        .collect();
    let mut cited = 0;
    let mut documents = 0;
    let mut differing: Vec<String> = Vec::new();
    for (rel, text) in rels.iter().zip(old.view.read_many(&rels)) {
        let text = match text {
            Ok(Some(text)) => text,
            // 本文として読めないものは、ID を引いていない。
            Err(ViewError::NotUtf8(_)) => continue,
            Ok(None) | Err(_) => {
                rep.error_code(
                    "meta.baseline-unavailable",
                    format!("比較の基準を読み切れない: {rel}: 読めない"),
                );
                continue;
            }
        };
        let want: Vec<String> = cited_ids(&text)
            .into_iter()
            .map(|id| map.follow(&id).to_owned())
            .collect();
        let Some(to) = after.get(&same(rel)) else {
            // meta と仕様のファイルは `check_files` が見る。
            if !want.is_empty() && !is_contract(rel) {
                rep.error_code(
                    "meta.file-lost",
                    format!("引用を持つ {rel} が切り替えで消えた。 切り替えの PR では消さない"),
                );
            }
            continue;
        };
        let now = new.view.read(to).ok().flatten().unwrap_or_default();
        let differs = first_difference(&same(&text), &flatten_paths(&now));
        if let Some(line) = differs
            && (!is_contract(rel) || is_uncompared(rel))
        {
            differing.push(format!("{to}:{line}"));
        }
        if want.is_empty() {
            continue;
        }
        documents += 1;
        cited += want.len();
        let have = cited_ids(&now);
        let mut lost = false;
        for (id, n) in count(&want) {
            let found = have.iter().filter(|h| *h == id).count();
            if found < n {
                lost = true;
                rep.error_at(
                    "meta.citation-lost",
                    Some(Location::new(to, None)),
                    format!("{to}: `{id}` への引用が {n} 件あるはずなのに {found} 件しか無い"),
                );
            }
        }
        // 同じファイルの中で引用が入れ替わると、件数では見えない。
        if !lost && let Some(id) = first_out_of_order(&want, &have) {
            rep.error_at(
                "meta.citation-moved",
                Some(Location::new(to, differs)),
                format!(
                    "{to}: 引用の並びが切り替えの前と違う。 `{id}` への引用が、前と同じ順では見つからない（本文が最初に違うのは {} 行目）",
                    differs.unwrap_or(1)
                ),
            );
        }
    }
    if !differing.is_empty() {
        rep.note_code(
            "meta.transition",
            format!(
                "ID と置き場所の書き換えだけでは説明できない差があるファイル {} 個（最初に違う行）。 人が読む: {}",
                differing.len(),
                differing.join(", ")
            ),
        );
    }
    (cited, documents)
}

/// 最初に違う行（1始まり）。 改行の種類は見ない。
fn first_difference(a: &str, b: &str) -> Option<usize> {
    if a.lines().eq(b.lines()) {
        return None;
    }
    let same = a.lines().zip(b.lines()).take_while(|(x, y)| x == y).count();
    Some(same + 1)
}

/// 本文が引く ID を、書かれた順に。
fn cited_ids(text: &str) -> Vec<String> {
    text.lines()
        .flat_map(|l| id_tokens(l, IdForms::Both))
        .collect()
}

fn count(ids: &[String]) -> BTreeMap<&str, usize> {
    let mut out = BTreeMap::new();
    for id in ids {
        *out.entry(id.as_str()).or_default() += 1;
    }
    out
}

/// `want` を、間に別のものが挟まるのは許して、`have` の中に順にたどる。 最初に見つからないもの。
fn first_out_of_order<'w>(want: &'w [String], have: &[String]) -> Option<&'w str> {
    let mut rest = have.iter();
    want.iter()
        .find(|id| !rest.any(|h| h == *id))
        .map(String::as_str)
}
