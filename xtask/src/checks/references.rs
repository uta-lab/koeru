//! `cargo xtask check-references`

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use super::CheckContext;
use crate::diagnostic::{Location, Report};
use crate::knowledge::{
    Id, IdForms, abbreviations, checks_quotes, citations, fsl_ids, id_tokens, is_sample_opaque,
    is_scanned, keeps_legacy_samples, list_of, squash, str_of, with_schema,
};
use crate::repo::SKIPPED_DIRS;

/// 手書き文書とソースコメントの ID 参照が、実体に解決できるかを検査する。
///
/// `check-meta` は TOML の中の参照しか見ない。しかし ID は Markdown と
/// ソースコメントにも書かれていて、そちらは誰も検査していなかった。
/// 参照が 1,600 件を超えた時点で、宙に浮いた ID が3件できていた。
///
/// 手書き文書には ID で参照させる、という規律（`AGENTS.md` の禁止事項6）は、
/// 参照が生きていることを機械が確かめないと成立しない。
pub(crate) fn check_references(ctx: &CheckContext<'_>, rep: &mut Report) {
    let root = ctx.root;
    let mut known = fsl_ids(root);
    // ID ごとの原文。`ID の「…」` と書かれた引用を突き合わせるために持つ。
    let mut source: BTreeMap<String, String> = BTreeMap::new();
    for e in ctx.entries {
        if let Some(id) = str_of(&e.table, "id") {
            known.insert(id.to_owned());
            source.insert(id.to_owned(), flatten(&e.table));
        }
        for item in e.items() {
            if let Some(id) = str_of(&item, "id") {
                known.insert(id.to_owned());
                source.insert(id.to_owned(), flatten(&item));
            }
        }
    }

    // 取り除いた技術要件は実体を持たない。 そう言う判断の中でだけ、引いてよい。
    let removals: BTreeMap<&Path, Vec<String>> = with_schema(ctx.entries, "decision")
        .map(|e| (e.path.as_path(), list_of(&e.table, "removes_requirements")))
        .filter(|(_, ids)| !ids.is_empty())
        .collect();
    let forms = IdForms::of(known.iter().map(String::as_str));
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
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(rd) = fs::read_dir(&dir) else { continue };
        for e in rd.filter_map(Result::ok) {
            let p = e.path();
            let name = e.file_name();
            let name = name.to_string_lossy();
            if p.is_dir() {
                if SKIPPED_DIRS.contains(&name.as_ref()) {
                    continue;
                }
                stack.push(p);
                continue;
            }
            if !is_scanned(&p, forms) {
                continue;
            }
            // symlink は辿らない。`CLAUDE.md` は `AGENTS.md` を指しているので、
            // 辿ると同じ行を二度報告することになる。
            if fs::symlink_metadata(&p).is_ok_and(|m| m.file_type().is_symlink()) {
                continue;
            }
            let Ok(text) = fs::read_to_string(&p) else {
                continue;
            };
            let rel = p.strip_prefix(root).unwrap_or(&p).to_path_buf();
            let legacy_samples = keeps_legacy_samples(&rel.to_string_lossy().replace('\\', "/"));
            let quotes_checked = checks_quotes(&p);
            let removed = removals.get(p.as_path());
            for (n, line) in text.lines().enumerate() {
                if forms == IdForms::Both {
                    shortened.extend(abbreviations(line).into_iter().map(|text| {
                        (
                            Location::new(&rel, Some(n + 1)),
                            format!(
                                "{}:{}: `{text}` は略記。 opaque の ID は並びを持たないので、1件ずつ書く",
                                rel.display(),
                                n + 1
                            ),
                        )
                    }));
                }
                for id in id_tokens(line, forms) {
                    total += 1;
                    if known.contains(&id) || removed.is_some_and(|ids| ids.contains(&id)) {
                        continue;
                    }
                    if forms == IdForms::Both && is_sample(&id, legacy_samples) {
                        samples += 1;
                        continue;
                    }
                    refs.entry(id).or_default().push((rel.clone(), n + 1));
                }
                for (id, quote) in citations(line, forms) {
                    quoted += 1;
                    let Some(src) = source.get(&id) else { continue };
                    if !squash(src).contains(&squash(&quote)) {
                        if !quotes_checked {
                            loose += 1;
                            continue;
                        }
                        stale.push((
                            Location::new(&rel, Some(n + 1)),
                            format!(
                                "{}:{}: {id} に「{quote}」という文字列が無い",
                                rel.display(),
                                n + 1
                            ),
                        ));
                    }
                }
            }
        }
    }

    for (count, what) in [(known.len(), "ID の実体"), (total, "ID の参照")] {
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
        format!("ID 参照 {total} 件、実体 {} 種", known.len()),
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
