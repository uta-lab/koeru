//! `cargo xtask check-references`

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use super::CheckContext;
use crate::diagnostic::{Location, Report};
use crate::knowledge::{
    Entry, Id, IdForms, abbreviations, checks_quotes, citations, fsl_sites_view, id_tokens,
    is_sample_opaque, keeps_legacy_samples, list_of, scanned_files, squash, str_of, with_schema,
};
use crate::repo::RepoView;

/// 参照できる ID と、その原文。
struct Known {
    ids: BTreeSet<String>,
    /// `ID の「…」` と書かれた引用を突き合わせるために持つ。
    source: BTreeMap<String, String>,
    /// 取り除いた技術要件は実体を持たない。 そう言う判断の中でだけ、引いてよい。
    removals: BTreeMap<PathBuf, Vec<String>>,
}

impl Known {
    fn load(view: &RepoView, entries: &[Entry]) -> Self {
        let mut ids: BTreeSet<String> = fsl_sites_view(view).into_keys().collect();
        let mut source = BTreeMap::new();
        for e in entries {
            if let Some(id) = str_of(&e.table, "id") {
                ids.insert(id.to_owned());
                source.insert(id.to_owned(), flatten(&e.table));
            }
            for item in e.items() {
                if let Some(id) = str_of(&item, "id") {
                    ids.insert(id.to_owned());
                    source.insert(id.to_owned(), flatten(&item));
                }
            }
        }
        let removals = with_schema(entries, "decision")
            .map(|e| (e.path.clone(), list_of(&e.table, "removes_requirements")))
            .filter(|(_, ids)| !ids.is_empty())
            .collect();
        Self {
            ids,
            source,
            removals,
        }
    }

    /// `path` に書かれた `id` を、実体があるものとして扱うか。
    fn has(&self, path: &Path, id: &str) -> bool {
        self.ids.contains(id)
            || self
                .removals
                .get(path)
                .is_some_and(|ids| ids.iter().any(|x| x == id))
    }
}

/// 付け直した版として読んだときに、実体が無いと言われる ID。 場所は（パス、行）。
///
/// 付け直しは、ここに出るものを写せない。 付け直す前の版でも、付け直したあとと同じ範囲を同じ
/// 判定で見る（`migration`）。
pub(crate) fn unresolved_ids(
    view: &RepoView,
    entries: &[Entry],
) -> BTreeMap<String, Vec<(String, usize)>> {
    let known = Known::load(view, entries);
    let mut out: BTreeMap<String, Vec<(String, usize)>> = BTreeMap::new();
    for rel in scanned_files(view, IdForms::Both.into()) {
        let Ok(Some(text)) = view.read(&rel) else {
            continue;
        };
        let path = view.root().join(&rel);
        let legacy_samples = keeps_legacy_samples(&rel);
        for (n, line) in text.lines().enumerate() {
            for id in id_tokens(line, IdForms::Both) {
                if !known.has(&path, &id) && !is_sample(&id, legacy_samples) {
                    out.entry(id).or_default().push((rel.clone(), n + 1));
                }
            }
        }
    }
    out
}

/// 手書き文書とソースコメントの ID 参照が、実体に解決できるかを検査する。
///
/// `check-meta` は TOML の中の参照しか見ない。しかし ID は Markdown と
/// ソースコメントにも書かれていて、そちらは誰も検査していなかった。
/// 参照が 1,600 件を超えた時点で、宙に浮いた ID が3件できていた。
///
/// 手書き文書には ID で参照させる、という規律（`AGENTS.md` の禁止事項6）は、
/// 参照が生きていることを機械が確かめないと成立しない。
pub(crate) fn check_references(ctx: &CheckContext<'_>, rep: &mut Report) {
    check_references_in(&RepoView::working_tree(ctx.root), ctx.entries, rep);
}

/// [`check_references`] を、作業ツリーでない版にも当てる。
pub(crate) fn check_references_in(view: &RepoView, entries: &[Entry], rep: &mut Report) {
    let known = Known::load(view, entries);
    let forms = IdForms::of(known.ids.iter().map(String::as_str));
    // 実体が無くてよい、例示の ID。 黙って飛ばさず、数を出す。
    let mut samples = 0usize;
    let mut shortened: Vec<(Location, String)> = Vec::new();
    // 付け直した版でだけ見るファイルにある、逐語でない引用。
    let mut loose = 0usize;

    // 実体の無い ID が書かれている場所。 文言は「相対のパス:行」に畳むが、場所は構造で持つ。
    let mut refs: BTreeMap<String, Vec<(PathBuf, usize)>> = BTreeMap::new();
    let mut total = 0usize;
    let mut stale: Vec<(Location, String)> = Vec::new();
    let mut quoted = 0usize;
    for rel in scanned_files(view, forms.into()) {
        let Ok(Some(text)) = view.read(&rel) else {
            continue;
        };
        let path = view.root().join(&rel);
        let legacy_samples = keeps_legacy_samples(&rel);
        let quotes_checked = checks_quotes(&path);
        for (n, line) in text.lines().enumerate() {
            let at = n + 1;
            if forms == IdForms::Both {
                shortened.extend(abbreviations(line).into_iter().map(|text| {
                    (
                        Location::new(&rel, Some(at)),
                        format!(
                            "{rel}:{at}: `{text}` は略記。 opaque の ID は並びを持たないので、1件ずつ書く"
                        ),
                    )
                }));
            }
            for id in id_tokens(line, forms) {
                total += 1;
                if known.has(&path, &id) {
                    continue;
                }
                if forms == IdForms::Both && is_sample(&id, legacy_samples) {
                    samples += 1;
                    continue;
                }
                refs.entry(id).or_default().push((PathBuf::from(&rel), at));
            }
            for (id, quote) in citations(line, forms) {
                quoted += 1;
                let Some(src) = known.source.get(&id) else {
                    continue;
                };
                if !squash(src).contains(&squash(&quote)) {
                    if !quotes_checked {
                        loose += 1;
                        continue;
                    }
                    stale.push((
                        Location::new(&rel, Some(at)),
                        format!("{rel}:{at}: {id} に「{quote}」という文字列が無い"),
                    ));
                }
            }
        }
    }

    for (count, what) in [(known.ids.len(), "ID の実体"), (total, "ID の参照")] {
        if count == 0 {
            rep.error_code(
                "references.nothing-to-check",
                format!("{what}が1件も無い。 置き場所を確かめる"),
            );
        }
    }
    for (id, at) in &refs {
        let sites: Vec<String> = at
            .iter()
            .map(|(p, n)| format!("{}:{n}", p.display()))
            .collect();
        // 場所は複数ある。 構造で持つのは最初の1つで、全部は文言にある。
        let first = at.first().map(|(p, n)| Location::new(p, Some(*n)));
        rep.error_at(
            "references.unknown-id",
            first,
            format!("{id} の実体が無い（{}）", sites.join(", ")),
        );
    }
    for (location, message) in stale {
        rep.error_at("references.stale-citation", Some(location), message);
    }
    for (location, message) in shortened {
        rep.error_at("references.abbreviated-range", Some(location), message);
    }
    rep.note_code(
        "references.summary",
        format!("ID 参照 {total} 件、実体 {} 種", known.ids.len()),
    );
    rep.note_code("references.summary", format!("引用 {quoted} 件"));
    if forms == IdForms::Both {
        rep.note_code(
            "references.summary",
            format!(
                "例示の ID {samples} 件（実体が無くてよい）、meta などにある逐語でない引用 {loose} 件（落とさない）"
            ),
        );
    }
}

/// 実体の無い ID が、例示として書かれたものか。
///
/// 目標の形は opaque で見分ける。 今の形（領域と番号）は、`legacy_samples` の文書の中でだけ許す
/// ——ほかの場所にあれば、付け直しが書き残したもの。
fn is_sample(id: &str, legacy_samples: bool) -> bool {
    match id.split_once('-') {
        Some((_, rest)) if is_sample_opaque(rest) => true,
        _ => legacy_samples && id.parse::<Id>().is_ok_and(|id| !id.is_target()),
    }
}

/// 表の中の文字列を全部つなぐ。引用がどのフィールドに書かれていても拾えるように。
fn flatten(t: &toml::Table) -> String {
    fn walk(v: &toml::Value, out: &mut String) {
        match v {
            toml::Value::String(s) => {
                out.push_str(s);
                out.push('\n');
            }
            toml::Value::Array(a) => a.iter().for_each(|v| walk(v, out)),
            toml::Value::Table(t) => t.values().for_each(|v| walk(v, out)),
            _ => {}
        }
    }
    let mut out = String::new();
    t.values().for_each(|v| walk(v, &mut out));
    out
}
