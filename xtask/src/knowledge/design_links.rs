//! `design-links.toml` — 画面の原本と安定した story から、意味の記録へ辿る対応。
//!
//! ファイルの注釈が引いている ID は書かない。 `context` はそちらを読む。 ここに置くのは、
//! 注釈だけでは辿れない対応だけ。 形と置き方の合否は `check-design-links` が持つ。

use std::collections::BTreeSet;

use toml::Value;

use crate::repo::RepoView;

/// 対応の置き場所（根からの相対）。
pub(crate) const DESIGN_LINKS_PATH: &str = "crates/koeru-app/ui/design-links.toml";

/// `path` を書くときの基準。 対応のファイルがある場所。
pub(crate) const UI_DIR: &str = "crates/koeru-app/ui";

/// ファイルが名乗る形。
const SCHEMA: &str = "design-links";

/// 対応1件。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DesignLink {
    /// [`UI_DIR`] からの相対。 ファイルか、その下をまとめるディレクトリ。
    pub(crate) path: String,
    pub(crate) roots: Vec<String>,
}

impl DesignLink {
    /// 根からの相対の `rel` が、この対応の下にあるか。
    pub(crate) fn covers(&self, rel: &str) -> bool {
        rel.strip_prefix(UI_DIR)
            .and_then(|r| r.strip_prefix('/'))
            .and_then(|r| r.strip_prefix(self.path.as_str()))
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
    }
}

/// 読んだ対応と、形の崩れ。
#[derive(Debug, Default)]
pub(crate) struct DesignLinks {
    pub(crate) links: Vec<DesignLink>,
    /// 読めなかった理由。 知らない鍵も挙げる——打ち間違いが、黙って0件になる。
    pub(crate) problems: Vec<String>,
}

impl DesignLinks {
    /// ファイルが無ければ `None`。
    pub(crate) fn load(view: &RepoView) -> Option<Self> {
        match view.read(DESIGN_LINKS_PATH) {
            Ok(Some(text)) => Some(Self::parse(&text)),
            Ok(None) => None,
            Err(e) => Some(Self {
                links: Vec::new(),
                problems: vec![format!("読めない: {e}")],
            }),
        }
    }

    fn parse(text: &str) -> Self {
        let mut out = Self::default();
        let table: toml::Table = match text.parse() {
            Ok(t) => t,
            Err(e) => {
                out.problems.push(format!("TOML として読めない: {e}"));
                return out;
            }
        };
        if table.get("schema").and_then(Value::as_str) != Some(SCHEMA) {
            out.problems.push(format!("`schema = '{SCHEMA}'` が無い"));
        }
        out.problems.extend(
            table
                .keys()
                .filter(|k| !["schema", "link"].contains(&k.as_str()))
                .map(|k| format!("知らない鍵 `{k}`")),
        );
        let entries = table.get("link").and_then(Value::as_array);
        if entries.is_none_or(Vec::is_empty) {
            out.problems.push("`[[link]]` が1件も無い".to_owned());
        }
        let mut seen = BTreeSet::new();
        for (n, entry) in entries.into_iter().flatten().enumerate() {
            match link_of(entry) {
                Ok(link) => {
                    if !seen.insert(link.path.clone()) {
                        out.problems
                            .push(format!("`{}` の対応が2件ある", link.path));
                    }
                    out.links.push(link);
                }
                Err(e) => out
                    .problems
                    .push(format!("{} 件目の `[[link]]`: {e}", n + 1)),
            }
        }
        out
    }

    /// `rel`（根からの相対）に掛かる対応が挙げる ID。
    pub(crate) fn roots_for<'a>(&'a self, rel: &'a str) -> impl Iterator<Item = &'a str> {
        self.links
            .iter()
            .filter(move |l| l.covers(rel))
            .flat_map(|l| l.roots.iter().map(String::as_str))
    }
}

fn link_of(entry: &Value) -> Result<DesignLink, String> {
    let table = entry.as_table().ok_or("表ではない")?;
    if let Some(k) = table
        .keys()
        .find(|k| !["path", "roots"].contains(&k.as_str()))
    {
        return Err(format!("知らない鍵 `{k}`"));
    }
    let path = table
        .get("path")
        .and_then(Value::as_str)
        .ok_or("`path` が無い")?;
    // 基準の外へ出る書き方を受けると、置き方の判定をすり抜ける。
    if path
        .split('/')
        .any(|part| ["", ".", ".."].contains(&part) || part.contains('\\'))
    {
        return Err(format!(
            "`path` は {UI_DIR} からの素直な相対で書く: `{path}`"
        ));
    }
    let roots: Vec<String> = table
        .get("roots")
        .and_then(Value::as_array)
        .and_then(|a| a.iter().map(|v| v.as_str().map(str::to_owned)).collect())
        .ok_or("`roots` が文字列の配列でない")?;
    if roots.is_empty() {
        return Err("`roots` が空".to_owned());
    }
    if roots.iter().collect::<BTreeSet<_>>().len() != roots.len() {
        return Err("`roots` に同じ ID が2回ある".to_owned());
    }
    Ok(DesignLink {
        path: path.to_owned(),
        roots,
    })
}
