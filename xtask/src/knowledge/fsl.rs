//! FSL の原文から、宣言されている ID を拾う。

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use super::ids::Id;
use crate::repo::{RepoView, spec_dir};

/// FSL 仕様が所有している要求 ID を集める。
/// `fslc` に依存せず原文から拾う。ID 規約そのものの検査は `fslc lint --project` が担当する。
pub(crate) fn fsl_ids(root: &Path) -> BTreeSet<String> {
    fsl_sites(root).into_keys().collect()
}

/// FSL 仕様が所有している要求 ID を、書かれている場所とともに集める。 作業ツリーだけを
/// 読む、[`fsl_sites_view`] への薄い包み。
pub(crate) fn fsl_sites(root: &Path) -> BTreeMap<String, String> {
    fsl_sites_view(&RepoView::working_tree(root))
}

/// `view` の版から、FSL 仕様が所有している要求 ID を、書かれている場所とともに集める。
///
/// 本文は出さない。 条文の正本は FSL で、`fslc` を通さずに読むと
/// 「書かれているもの」と「検証されているもの」がずれる。場所だけ指す。
pub(crate) fn fsl_sites_view(view: &RepoView) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for (rel, text) in fsl_sources(view) {
        // 読めないものは `load_view` が診断に積む（[`unreadable_fsl`]）。
        let Ok(text) = text else {
            continue;
        };
        for (n, line) in text.lines().enumerate() {
            let mut ids = BTreeSet::new();
            collect_ids(line, &mut ids);
            for id in ids {
                out.entry(id).or_insert_with(|| format!("{rel}:{}", n + 1));
            }
        }
    }
    out
}

/// 仕様のファイルと本文。 パス順。 読めないものは、理由を持つ `Err`。
fn fsl_sources(view: &RepoView) -> Vec<(String, Result<String, String>)> {
    let mut rels: Vec<String> = view
        .walk(spec_dir(view))
        .into_iter()
        .filter(|rel| rel.ends_with(".fsl"))
        .collect();
    rels.sort();
    // 版から読むと、1件ずつでは `git` をファイルの数だけ起動する。 まとめて読む。
    let texts = view.read_many(&rels);
    rels.into_iter()
        .zip(texts)
        .map(|(rel, text)| {
            let text = match text {
                Ok(Some(text)) => Ok(text),
                Ok(None) => Err("読めない".to_owned()),
                Err(e) => Err(e.to_string()),
            };
            (rel, text)
        })
        .collect()
}

/// 読めない仕様のファイル。 （パス、理由）。
///
/// [`fsl_sites_view`] と [`id_policy`] は読めないものを飛ばすので、そこにある ID は
/// 書かれていないのと同じに見える。
pub(super) fn unreadable_fsl(view: &RepoView) -> Vec<(String, String)> {
    fsl_sources(view)
        .into_iter()
        .filter_map(|(rel, text)| text.err().map(|e| (rel, e)))
        .collect()
}

/// `@requirement("ID"` と、`acceptance ID` / `forbidden ID` の宣言 ID を拾う。
fn collect_ids(text: &str, out: &mut BTreeSet<String>) {
    out.extend(text.lines().filter_map(declaration).map(|(_, id)| id));
}

/// 宣言の種類。 `fslc` の ID 規約（`[id_policy.patterns]`）の鍵と同じ並び。
const DECLARATIONS: &[&str] = &["requirement", "acceptance", "forbidden"];

/// 1行が宣言なら、その種類（[`DECLARATIONS`]）と ID。
fn declaration(line: &str) -> Option<(&'static str, String)> {
    let line = line.trim();
    if let Some(rest) = line.strip_prefix("@requirement(\"") {
        return rest
            .find('"')
            .map(|end| (DECLARATIONS[0], rest[..end].to_owned()));
    }
    DECLARATIONS[1..].iter().find_map(|kind| {
        let rest = line.strip_prefix(kind)?.strip_prefix(' ')?;
        Some((*kind, rest.split_whitespace().next()?.to_owned()))
    })
}

/// `fslc lint` に渡す ID 規約の、仕様のディレクトリからの相対パス。
///
/// `fslc` は接頭辞と領域と番号の形しか規約に書けないので、付け直した ID は種類ごとに全部
/// 列挙する（`DEC-GR0QPN`）。 `fsl-project.toml` に節を足すと `fslc chain` がその manifest を
/// 拒むので、別のファイルにする。 名前を `fsl-` で始めない——CI はその名前のものを全部
/// `fslc chain` に渡す。
pub(crate) const ID_POLICY_FILE: &str = "id-policy.toml";

/// 付け直した版の ID 規約。 （パス、本文）。 付け直した FSL の宣言が1件も無ければ `None`。
///
/// `MODEL-*` は付け直さず、`fslc` の既定の規約に合うので載せない。
pub(crate) fn id_policy(view: &RepoView) -> Option<(String, String)> {
    let dir = spec_dir(view);
    let mut kinds: BTreeMap<&str, BTreeSet<String>> =
        DECLARATIONS.iter().map(|k| (*k, BTreeSet::new())).collect();
    for text in fsl_sources(view).into_iter().filter_map(|(_, t)| t.ok()) {
        for (kind, id) in text.lines().filter_map(declaration) {
            if id.parse::<Id>().is_ok_and(|id| id.is_target()) {
                kinds.entry(kind).or_default().insert(id);
            }
        }
    }
    if kinds.values().all(BTreeSet::is_empty) {
        return None;
    }
    let mut out = "# `fslc lint` の ID 規約。 手で書かない。 `cargo xtask index-fsl-ids` が FSL の宣言から作る。
#
# `fslc` の書式では opaque の ID を言い表せないので、宣言した ID を種類ごとに全部挙げる。

[id_policy.patterns]
"
    .to_owned();
    // `fslc` の manifest は、1行の配列と二重引用符だけを読む。
    for kind in DECLARATIONS {
        let ids: Vec<String> = kinds[kind].iter().map(|id| format!("\"{id}\"")).collect();
        if !ids.is_empty() {
            out.push_str(&format!("{kind} = [{}]\n", ids.join(", ")));
        }
    }
    Some((format!("{dir}/{ID_POLICY_FILE}"), out))
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::path::Path;

    use super::*;

    /// `INV-*` は `@requirement("INV-…")` で宣言され、拾われる。 `invariant 名前 { … }` の名前は
    /// ID ではない（宣言の ID は注釈が持つ）ので、注釈の無い invariant は拾わない。
    #[test]
    fn invariant_の_id_は_requirement_の注釈から拾う() {
        let fsl = "model Fix {
  @requirement(\"INV-fix-001\", \"不変条件\")
  invariant NamedByIdentifier {
    true
  }

  invariant NoAnnotation {
    true
  }

  @requirement(\"INV-6CQ3NA\", \"目標の形\")
  trans KeepsThings {
    true
  }
}
";
        let view = RepoView::in_memory(
            Path::new("/fixture"),
            BTreeMap::from([("specs/fix.fsl".to_owned(), fsl.to_owned())]),
        );
        let sites = fsl_sites_view(&view);
        assert_eq!(
            sites.into_iter().collect::<Vec<_>>(),
            [
                ("INV-6CQ3NA".to_owned(), "specs/fix.fsl:11".to_owned()),
                ("INV-fix-001".to_owned(), "specs/fix.fsl:2".to_owned()),
            ]
        );
    }

    #[test]
    fn id_規約は付け直した宣言だけを種類ごとに挙げる() {
        let fsl = "@requirement(\"OBL-A00001\", \"要求\")
@requirement(\"MODEL-fix-001\", \"仮定\")
@requirement(\"INV-A00002\", \"不変条件\")
acceptance ACC-A00003 \"見本\" {
}
// acceptance という語だけの行
forbiddenACC-A00004 {
}
";
        let view = |text: &str| {
            RepoView::in_memory(
                Path::new("/fixture"),
                BTreeMap::from([("meta/specs/a.fsl".to_owned(), text.to_owned())]),
            )
        };
        let (path, text) = id_policy(&view(fsl)).expect("規約がある");
        assert_eq!(path, "meta/specs/id-policy.toml");
        let table: toml::Table = text.parse().expect("TOML として読める");
        assert_eq!(
            table["id_policy"]["patterns"],
            toml::Value::Table(toml::toml! {
                requirement = ["INV-A00002", "OBL-A00001"]
                acceptance = ["ACC-A00003"]
            })
        );
        // 付け直す前の版には作らない。
        assert!(id_policy(&view("@requirement(\"REQ-fix-001\", \"要求\")\n")).is_none());
    }

    /// 実在する FSL の `INV-*` が拾われている。 README が挙げている不変条件は、すべて FSL の
    /// 注釈にある。
    #[test]
    fn 実在する_fsl_の_invariant_を拾えている() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .expect("リポジトリの根");
        let ids = fsl_ids(root);
        for id in ["INV-Y8VPSX", "INV-5SWMDT", "INV-VD5RB4", "INV-AQ1W32"] {
            assert!(ids.contains(id), "{id} を拾えていない");
        }
        assert!(ids.iter().filter(|id| id.starts_with("INV-")).count() > 1);
    }
}
