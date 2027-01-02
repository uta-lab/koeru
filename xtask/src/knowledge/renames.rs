//! 付け直した ID の、旧と新の一覧（`DEC-GR0QPN` の写し方の2）。
//!
//! 付け直しの PR にだけ置く一時ファイル（[`RENAMES_PATH`]）で、前の版との比較が、消えた ID と
//! 現れた ID を対応づけるのに読む。 次の PR で消す。 meta の記録ではないので、読み込み
//! （`load_view`）も参照の走査も、このファイルを見ない。
//!
//! ```toml
//! schema = 'id-renames'
//!
//! [[rename]]
//! from = '<付け直す前の ID>'
//! to = '<付け直したあとの ID>'
//! ```

use std::collections::{BTreeMap, BTreeSet};

use super::ids::{Id, RENUMBERING, is_sample_opaque};
use super::refs::replace_ids;
use crate::repo::{RENAMES_PATH, RepoView};

const SCHEMA: &str = "id-renames";

/// 旧から新への対応。 1対1で、接頭辞の移り方は [`RENUMBERING`] に従う。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Renames {
    pairs: BTreeMap<String, String>,
}

impl Renames {
    /// `view` の版にある一覧。 ファイルが無ければ `None`。
    ///
    /// # Errors
    ///
    /// 読めない、または [`Self::parse`] が拒む。
    pub(crate) fn read(view: &RepoView) -> Result<Option<Self>, Vec<String>> {
        match view.read(RENAMES_PATH) {
            Ok(None) => Ok(None),
            Ok(Some(text)) => Self::parse(&text).map(Some),
            Err(e) => Err(vec![e.to_string()]),
        }
    }

    /// # Errors
    ///
    /// 形が崩れている、対が1件も無い、1対1でない、接頭辞の移り方が違う。 見つけたものを全部返す。
    pub(crate) fn parse(text: &str) -> Result<Self, Vec<String>> {
        let table = text
            .parse::<toml::Table>()
            .map_err(|e| vec![format!("TOML として読めない: {e}")])?;
        if table.get("schema").and_then(toml::Value::as_str) != Some(SCHEMA) {
            return Err(vec![format!("`schema = '{SCHEMA}'` を名乗っていない")]);
        }
        let mut problems: Vec<String> = table
            .keys()
            .filter(|k| !matches!(k.as_str(), "schema" | "rename"))
            .map(|k| format!("知らない欄 `{k}` がある"))
            .collect();
        let items = table
            .get("rename")
            .and_then(toml::Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or_default();
        if items.is_empty() {
            problems.push("`[[rename]]` が1件も無い".to_owned());
        }
        let mut pairs = BTreeMap::new();
        let mut taken = BTreeSet::new();
        for (i, item) in items.iter().enumerate() {
            let get = |k: &str| item.get(k).and_then(toml::Value::as_str);
            let (Some(from), Some(to), Some(2)) = (
                get("from"),
                get("to"),
                item.as_table().map(toml::Table::len),
            ) else {
                problems.push(format!(
                    "[[rename]] の {i} 件目は、文字列の `from` と `to` だけを持つ"
                ));
                continue;
            };
            if let Some(problem) = check_pair(from, to) {
                problems.push(problem);
            }
            if !taken.insert(to.to_owned()) {
                problems.push(format!("`{to}` が2件の移り先になっている"));
            }
            if pairs.insert(from.to_owned(), to.to_owned()).is_some() {
                problems.push(format!("`{from}` が2度出ている"));
            }
        }
        if problems.is_empty() {
            Ok(Self { pairs })
        } else {
            Err(problems)
        }
    }

    pub(crate) fn pairs(&self) -> impl Iterator<Item = (&str, &str)> {
        self.pairs
            .iter()
            .map(|(from, to)| (from.as_str(), to.as_str()))
    }

    /// 対を足した一覧。 [`Self::parse`] と同じ規則で確かめる。
    pub(crate) fn with(
        &self,
        added: impl IntoIterator<Item = (String, String)>,
    ) -> Result<Self, Vec<String>> {
        let mut pairs = self.pairs.clone();
        pairs.extend(added);
        Self::parse(&render(&pairs))
    }

    /// ファイルの本文。 [`Self::parse`] で同じ一覧に戻る。
    pub(crate) fn render(&self) -> String {
        render(&self.pairs)
    }

    pub(crate) fn contains(&self, id: &str) -> bool {
        self.pairs.contains_key(id)
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.pairs.is_empty()
    }

    pub(crate) fn len(&self) -> usize {
        self.pairs.len()
    }

    /// 付け直したあとの ID。 一覧に無ければそのまま。
    pub(crate) fn follow<'a>(&'a self, id: &'a str) -> &'a str {
        self.pairs.get(id).map_or(id, String::as_str)
    }

    /// 本文の中の ID を、付け直したあとのものにする。
    pub(crate) fn apply(&self, text: &str) -> String {
        replace_ids(text, |id| self.pairs.get(id).cloned())
    }
}

fn render(pairs: &BTreeMap<String, String>) -> String {
    let mut out = format!(
        "# ID の付け直しの一覧。 `cargo xtask migrate renumber` が作る。 次の PR で消す。\n\nschema = '{SCHEMA}'\n"
    );
    for (from, to) in pairs {
        out.push_str(&format!("\n[[rename]]\nfrom = '{from}'\nto = '{to}'\n"));
    }
    out
}

/// 1件の対の誤り。
fn check_pair(from: &str, to: &str) -> Option<String> {
    let (old, new) = match (from.parse::<Id>(), to.parse::<Id>()) {
        (Ok(old), Ok(new)) => (old, new),
        _ => return Some(format!("`{from}` と `{to}` のどちらかが ID の形でない")),
    };
    if old.is_target() {
        return Some(format!("`{from}` は、もう付け直したあとの形"));
    }
    let Some((_, want)) = RENUMBERING.iter().find(|(p, _)| *p == old.prefix()) else {
        return Some(format!("`{from}` の接頭辞は付け直さない"));
    };
    if !new.is_target() || new.prefix() != *want {
        return Some(format!(
            "`{from}` の移り先は `{want}-<opaque>`。 `{to}` は違う"
        ));
    }
    if new.opaque().is_some_and(is_sample_opaque) {
        return Some(format!("`{to}` は例示に空けてある"));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn up(s: &str) -> String {
        s.to_ascii_uppercase()
    }

    fn file(pairs: &[(&str, &str)]) -> String {
        let mut out = format!("schema = '{SCHEMA}'\n");
        for (from, to) in pairs {
            out.push_str(&format!(
                "\n[[rename]]\nfrom = '{}'\nto = '{}'\n",
                up(from),
                up(to)
            ));
        }
        out
    }

    #[test]
    fn 正しい一覧を読んで当てる() {
        let r = Renames::parse(&file(&[
            ("TR-fix-01", "REQ-b8m3rd"),
            ("REQ-fix-001", "OBL-c9n4se"),
            ("AC-fix-001", "ACC-d2p5tf"),
        ]))
        .expect("読める");
        assert_eq!(r.len(), 3);
        assert_eq!(r.follow(&up("TR-fix-01")), up("REQ-b8m3rd"));
        assert_eq!(r.follow(&up("cmp-081")), up("cmp-081"));
        // 技術要件と FSL の要求が同じ接頭辞をやり取りしても、混ざらない。
        assert_eq!(
            r.apply(&up("TR-fix-01 と REQ-fix-001")),
            up("REQ-b8m3rd と OBL-c9n4se")
        );
    }

    #[test]
    fn 対を足した一覧は書いて読み直しても同じ() {
        let one = Renames::parse(&file(&[("TR-fix-01", "REQ-b8m3rd")])).expect("読める");
        let two = one
            .with([(up("DEC-fix-001"), up("DEC-c9n4se"))])
            .expect("足せる");
        assert_eq!(two.len(), 2);
        assert_eq!(Renames::parse(&two.render()), Ok(two.clone()));
        // 移り先が重なるものは足せない。
        assert!(two.with([(up("TR-fix-02"), up("REQ-b8m3rd"))]).is_err());
    }

    #[test]
    fn 崩れた一覧は理由つきで落ちる() {
        for (pairs, needle) in [
            (&[][..], "1件も無い"),
            (&[("DEC-fix-001", "Q-b8m3rd")], "移り先は `DEC-<opaque>`"),
            (&[("TR-fix-01", "TR-fix-02")], "移り先は `REQ-<opaque>`"),
            (&[("DEC-b8m3rd", "DEC-c9n4se")], "もう付け直したあとの形"),
            (&[("cmp-081", "DEC-b8m3rd")], "付け直さない"),
            (&[("DEC-fix-001", "DEC-000000")], "例示"),
            (
                &[("DEC-fix-001", "DEC-b8m3rd"), ("DEC-fix-002", "DEC-b8m3rd")],
                "2件の移り先",
            ),
            (
                &[("DEC-fix-001", "DEC-b8m3rd"), ("DEC-fix-001", "DEC-c9n4se")],
                "2度出ている",
            ),
        ] {
            let problems = Renames::parse(&file(pairs)).expect_err("落ちる");
            assert!(problems.iter().any(|p| p.contains(needle)), "{problems:?}");
        }
        let extra = file(&[("DEC-fix-001", "DEC-b8m3rd")]).replace("to =", "note = 'x'\nto =");
        assert!(Renames::parse(&extra).is_err());
        assert!(Renames::parse("[[rename]]\n").is_err());
        assert!(Renames::parse("schema = 'id-renames'\n[[renmae]]\n").is_err());
    }
}
