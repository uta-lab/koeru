//! 要件を引いている製品のコードを拾う（`DEC-GR0QPN` の写し方の7）。
//!
//! 引用は、満たしていることの証明ではない。 「まだ満たしていない」と書くための引用も数に入る。

use std::collections::{BTreeMap, BTreeSet};

use crate::knowledge::{IdForms, id_tokens, scanned_files};
use crate::repo::RepoView;

/// 製品のコードの置き場所。 `xtask` と `talks` は要件を例として引くので、数えない。
const CODE_ROOT: &str = "crates/";

/// コードの拡張子。 設定（`toml` など）の引用は、依存や道具を選んだ理由で、実装ではない。
const CODE_EXT: &[&str] = &["rs", "ts", "tsx", "css", "sql", "cc", "h"];

/// 引いている ID ごとの、製品のコードのファイル（根からの相対）。
///
/// 見るファイルは `check-references` と同じ集合（[`scanned_files`]）から選ぶ。 自前で走査すると、
/// 片方の範囲だけが動いたときに気づけない。 実体の無い ID も返す——落とすのは `check-references`。
pub(super) fn citing_files(view: &RepoView, forms: IdForms) -> BTreeMap<String, BTreeSet<String>> {
    let files: Vec<String> = scanned_files(view, forms.into())
        .into_iter()
        .filter(|rel| is_product_code(rel))
        .collect();
    let mut out: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for (rel, text) in files.iter().zip(view.read_many(&files)) {
        let Ok(Some(text)) = text else { continue };
        for id in product_lines(&text)
            .into_iter()
            .flat_map(|line| id_tokens(line, forms))
        {
            out.entry(id).or_default().insert(rel.clone());
        }
    }
    out
}

fn is_product_code(rel: &str) -> bool {
    let (dir, name) = rel.rsplit_once('/').unwrap_or(("", rel));
    let is_code = name
        .rsplit_once('.')
        .is_some_and(|(_, ext)| CODE_EXT.contains(&ext));
    let is_test = dir.split('/').any(|d| d == "tests")
        || matches!(name, "tests.rs" | "test_hooks.rs")
        || [".story.", ".mock.", ".test."]
            .iter()
            .any(|mark| name.contains(mark));
    rel.starts_with(CODE_ROOT) && is_code && !is_test
}

/// Rust のファイル直下にある試験だけの項目（`#[cfg(test)] mod tests { … }` など）を除いた行。
///
/// 項目の終わりは行頭の `}`。 `rustfmt` が揃えるので、括弧を数えない。 試験の後ろに本体が
/// 続くファイルがあるので、ファイルの終わりまでは捨てない。
fn product_lines(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut test_only = false;
    let mut lines = text.lines();
    while let Some(line) = lines.next() {
        if line.starts_with("#[cfg(test)") || line.starts_with("#[cfg(all(test,") {
            test_only = true;
        } else if test_only && line.ends_with('{') {
            lines.by_ref().find(|l| *l == "}");
            test_only = false;
        } else {
            // 属性とコメントは、次の項目に付く。
            test_only &= line.starts_with("#[") || line.starts_with("//");
            out.push(line);
        }
    }
    out
}
