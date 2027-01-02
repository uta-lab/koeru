//! 型つきの ID。
//!
//! meta と FSL が使う ID は文字列のまま比べられてきたが、形は名前空間ごとに違う。
//! - `PREFIX-AREA-NUMBER`（`TR-fix-01`。 領域は大文字で書くが、ここでは実在する ID の引用に
//!   見えないように小文字にしてある）。 付け直す前の版では、要件も判断もこの形
//! - `PREFIX-NUMBER`（`CMP-<番号>`）。 領域を持たない
//! - `PREFIX-AREANUMBER`（`PROFILE-M2`）。 領域と番号のあいだにハイフンが無い
//! - `PREFIX-OPAQUE`（`DEC-6CQ3NA`）。 目標の形。 分類（領域）を持たず、opaque は
//!   Crockford Base32 の6文字固定（`DEC-FDA2XB`）。 接頭辞は [`TARGET_PREFIXES`] だけ
//! - `workload:<slug>`。 規模の記録だけは、人が付けた名前が ID を兼ねる（`DEC-GR0QPN`）
//!
//! 目標の形は、接頭辞が [`TARGET_PREFIXES`] にあり、`-` のあとが Crockford Base32 の6文字ちょうどの
//! ときだけ。 今の形（領域か番号を持つ）はその形に当たらないので、読みは変わらない。 `DEC-123456`
//! のように数字だけの opaque も目標の形として読む——今の名前空間に、目標の接頭辞で番号だけを持つ
//! ID は無い（実在する ID で試験している）。
//!
//! 番号は先頭 0 を持つことがあり、桁数も名前空間ごとに違う（`PROFILE-M2` は1桁、
//! `CMP` は3桁）。 数値として畳むと `01` と `1` が同じになり、元の表記へ
//! 書き戻せなくなるので、番号は文字列のまま持つ。

use std::fmt;
use std::str::FromStr;

/// 領域と番号のあいだのハイフンを省いてよい接頭辞。
///
/// 省いてよいのは実際にそう名乗っている名前空間だけにする。 ここを全名前空間に
/// 広げると `TR-REC02` のような打ち間違いが実在する ID として通ってしまう
/// ——`refs.rs` の `id_spans` が自由文からの拾い上げで同じ理由の線を引いている。
const HYPHENLESS_AREA: &[&str] = &["PROFILE"];

/// 目標の形（`PREFIX-OPAQUE`）で名乗れる接頭辞。 提案書 5.2 と 5.2.1、`DEC-FDA2XB`。
/// 種類との対応は `knowledge::design` が持つ。 ここは字面だけ。
pub(crate) const TARGET_PREFIXES: &[&str] = &[
    "Q", "HYP", "EVID", "DEC", "REQ", "PROBE", "OBL", "INV", "FB", "ACC",
];

/// 付け直しでの接頭辞の移り方（`DEC-GR0QPN`）。 ここに無い名前空間は番号のまま残る。
pub(crate) const RENUMBERING: &[(&str, &str)] = &[
    ("DEC", "DEC"),
    ("Q", "Q"),
    ("EVID", "EVID"),
    ("TR", "REQ"),
    ("REQ", "OBL"),
    ("INV", "INV"),
    ("FB", "FB"),
    ("AC", "ACC"),
];

/// 付け直しで、番号から opaque へ移る接頭辞。 `HYP` と `PROBE` は初めから目標の形なので入らない
/// ——付け直す前の版に加わっても、付け直しが済んだ印にはならない。
const RENUMBERED_PREFIXES: &[&str] = &["DEC", "Q", "EVID", "REQ", "OBL", "INV", "FB", "ACC"];

/// `ids` を持つ版が、付け直しを始めているか。 1つでも移っていれば、残り全部も移っているはず。
pub(crate) fn is_renumbered<'a>(ids: impl IntoIterator<Item = &'a str>) -> bool {
    ids.into_iter()
        .filter_map(|raw| raw.parse::<Id>().ok())
        .any(|id| id.is_target() && RENUMBERED_PREFIXES.contains(&id.prefix()))
}

/// 目標の ID の opaque の長さ。 `DEC-FDA2XB`。
pub(crate) const OPAQUE_LEN: usize = 6;

/// Crockford Base32 の字。 `0-9` と、I・L・O・U を除く大文字。 小文字は含まない。
pub(crate) fn is_crockford(b: u8) -> bool {
    b.is_ascii_digit() || (b.is_ascii_uppercase() && !matches!(b, b'I' | b'L' | b'O' | b'U'))
}

/// 規模の記録の ID の書き出し。 残りがファイル名（slug）。
pub(crate) const WORKLOAD_SCHEME: &str = "workload:";

/// slug に使える字だけか。 小文字の英数字とハイフン。
pub(crate) fn is_slug(slug: &str) -> bool {
    !slug.is_empty()
        && slug
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// 例示に使う opaque。 設計文書、発表資料、試験の fixture が、実体を持たない ID として書く。
///
/// ここにあるものは払い出さず（`new-id`）、引用されていても「実体が無い」と言わない。
/// 新しい例示には、下の [`is_sample_opaque`] の規則に当たる `X00001` の形を使う。
const SAMPLE_OPAQUES: &[&str] = &[
    "4K7DP2", "91MTWX", "91MTWY", "2V8JRF", "5T2WQM", "6CQ3NA", "6CQ3NB", "5H8NQ2", "3A1B2C",
    "4D5E6F", "3RW8KV", "7C4PXA", "A7K2QF", "2DK8RV", "8N2SQT", "3PX7NB", "T8W3QD", "Q4M9XA",
    "8ES5QC", "7DR4PB", "000000", "123456", "ZZZZZZ",
    // 発表資料にあり、`L` を含むので実在する ID にはならない。
    "4M9QDL", "6RZ2LB",
];

/// 例示のために空けてある opaque か。 `<英大文字>000<数字2つ>` は、まとめて例示に空けてある。
pub(crate) fn is_sample_opaque(opaque: &str) -> bool {
    let numbered = matches!(
        opaque.as_bytes(),
        [a, b'0', b'0', b'0', x, y]
            if a.is_ascii_uppercase() && x.is_ascii_digit() && y.is_ascii_digit()
    );
    numbered || SAMPLE_OPAQUES.contains(&opaque)
}

/// 型つきの ID。接頭辞・領域・番号に分けて持つ。
///
/// 領域が無い形（`CMP-<番号>`）もあるので `area` は `Option`。 元の表記は `raw` に
/// 持ち、`Display` はそれをそのまま書き戻す——組み立て直すと桁の情報が失われる。
///
/// 目標の形（`DEC-6CQ3NA`）は領域を持たず、opaque を `number` の場所に持つ。 外へは
/// [`Id::opaque`] で出し、[`Id::number`] は空にする。 目標の形かどうかは持たず、形から決める
/// ——持つと `Id` が大きくなり、`NodeKey` を2つ抱える `GraphIssue::Dangling` が膨らむ。
///
/// 規模の名前（`workload:<slug>`）は接頭辞が `workload` で、領域も番号も持たない。
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct Id {
    raw: String,
    prefix: String,
    area: Option<String>,
    number: String,
}

impl Id {
    /// 元の表記のまま。
    pub(crate) fn as_str(&self) -> &str {
        &self.raw
    }
}

// 接頭辞・領域・番号を個別に引く口。 今の唯一の消費者（`check-profile`）は
// `as_str` の突き合わせしか要らないので、ここはまだ試験だけが呼ぶ。
// `snapshot::KnowledgeSnapshot` を引く次の消費者（X05 のグラフ構築、X06 の
// migration、D00 の legacy adapter）は接頭辞や領域で絞り込みたくなるはずで、
// その口を今のうちに用意しておく。
#[allow(dead_code)]
impl Id {
    pub(crate) fn prefix(&self) -> &str {
        &self.prefix
    }

    pub(crate) fn area(&self) -> Option<&str> {
        self.area.as_deref()
    }

    /// 先頭 0 を含めた、そのままの番号。 目標の形と規模の名前では空。
    pub(crate) fn number(&self) -> &str {
        if self.is_target() { "" } else { &self.number }
    }

    /// 目標の形（`PREFIX-OPAQUE`）の opaque。 今の形では `None`。
    pub(crate) fn opaque(&self) -> Option<&str> {
        self.is_target().then_some(self.number.as_str())
    }

    /// 目標の形か。 領域か番号を持つ形（`TR-fix-01`）と区別する。
    ///
    /// 目標の接頭辞で、領域が無く、`number` が Crockford Base32 の6文字。 今の形の読みは
    /// その並びにならない（`from_str` が目標の形を先に見るので、当たるものは必ず目標の形）。
    pub(crate) fn is_target(&self) -> bool {
        self.area.is_none()
            && TARGET_PREFIXES.contains(&self.prefix.as_str())
            && self.number.len() == OPAQUE_LEN
            && self.number.bytes().all(is_crockford)
    }

    /// 規模の名前（`workload:<slug>`）か。
    pub(crate) fn is_workload(&self) -> bool {
        self.raw.starts_with(WORKLOAD_SCHEME)
    }
}

impl fmt::Display for Id {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.raw)
    }
}

/// [`Id::from_str`] が拒んだときの理由。 文言は固定で、渡した文字列だけを持つ
/// （`rust-conventions` の「パス・入力値を差し込まない」は `Display` に限った縛りで、
/// これは検査の途中経過を人が読むためのものなので、ここでは元の文字列を持たせる）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ParseIdError(String);

impl fmt::Display for ParseIdError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "`{}` は ID の形をしていない", self.0)
    }
}

impl std::error::Error for ParseIdError {}

impl FromStr for Id {
    type Err = ParseIdError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let reject = || ParseIdError(s.to_owned());

        // 目標の形を先に見る。 領域か番号を持つ今の形は、この形に当たらない。
        if let Some((prefix, token)) = s.split_once('-')
            && TARGET_PREFIXES.contains(&prefix)
            && token.len() == OPAQUE_LEN
            && token.bytes().all(is_crockford)
        {
            return Ok(Self {
                raw: s.to_owned(),
                prefix: prefix.to_owned(),
                area: None,
                number: token.to_owned(),
            });
        }

        if let Some(slug) = s.strip_prefix(WORKLOAD_SCHEME) {
            if !is_slug(slug) {
                return Err(reject());
            }
            return Ok(Self {
                raw: s.to_owned(),
                prefix: WORKLOAD_SCHEME.trim_end_matches(':').to_owned(),
                area: None,
                number: String::new(),
            });
        }

        let prefix_len = s.bytes().take_while(u8::is_ascii_uppercase).count();
        if prefix_len == 0 {
            return Err(reject());
        }
        let (prefix, rest) = s.split_at(prefix_len);
        let rest = rest.strip_prefix('-').ok_or_else(reject)?;
        if rest.is_empty() {
            return Err(reject());
        }

        // 領域は大文字小文字を問わない。 大文字だけに絞る意味は無い——実在する ID は
        // すべて大文字だが、それは自由文からの拾い上げ（`refs.rs` の `id_spans`）が
        // 誤検知を避けるための線であって、ここは構造化された `id` 欄の値を読むだけ。
        let area_len = rest.bytes().take_while(u8::is_ascii_alphabetic).count();
        let (area, tail) = rest.split_at(area_len);

        let (area, number) = if area.is_empty() {
            // 領域を持たない形（`CMP-<番号>`）。
            (None, tail)
        } else if let Some(number) = tail.strip_prefix('-') {
            (Some(area), number)
        } else if HYPHENLESS_AREA.contains(&prefix) {
            (Some(area), tail)
        } else {
            return Err(reject());
        };

        if number.is_empty() || !number.bytes().all(|b| b.is_ascii_digit()) {
            return Err(reject());
        }

        Ok(Self {
            raw: s.to_owned(),
            prefix: prefix.to_owned(),
            area: area.map(str::to_owned),
            number: number.to_owned(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 大文字にする。 実在する ID を大文字のまま書くと、付け直しがこの試験の中身まで書き換える。
    fn up(s: &str) -> String {
        s.to_ascii_uppercase()
    }

    /// 実在する3つの形をすべて通す。
    #[test]
    fn 実在する形は通る() {
        let id: Id = up("TR-fix-07").parse().expect("PREFIX-AREA-NUMBER");
        assert_eq!(
            (id.prefix(), id.area(), id.number()),
            ("TR", Some("FIX"), "07")
        );
        assert_eq!(id.as_str(), up("TR-fix-07"));

        let id: Id = up("DEC-fix-041").parse().expect("3桁の番号");
        assert_eq!(
            (id.prefix(), id.area(), id.number()),
            ("DEC", Some("FIX"), "041")
        );

        let id: Id = up("SUITE-fix-004").parse().expect("複数文字の接頭辞");
        assert_eq!(
            (id.prefix(), id.area(), id.number()),
            ("SUITE", Some("FIX"), "004")
        );

        let id: Id = up("cmp-081").parse().expect("PREFIX-NUMBER");
        assert_eq!((id.prefix(), id.area(), id.number()), ("CMP", None, "081"));

        let id: Id = "PROFILE-M2".parse().expect("PREFIX-AREANUMBER");
        assert_eq!(
            (id.prefix(), id.area(), id.number()),
            ("PROFILE", Some("M"), "2")
        );

        let id: Id = up("BUDGET-latency-001").parse().expect("複数文字の領域");
        assert_eq!(
            (id.prefix(), id.area(), id.number()),
            ("BUDGET", Some("LATENCY"), "001")
        );

        // 試験の fixture が使う小文字の領域（`TR-fix-01` のような形。`tests/commands.rs`
        // と同じ流儀）も、構造化された `id` 欄の値としては読める。 小文字を弾いているのは
        // 自由文からの拾い上げ側（`refs.rs`）で、ここではない。
        let id: Id = "TR-fix-01".parse().expect("小文字の領域");
        assert_eq!(
            (id.prefix(), id.area(), id.number()),
            ("TR", Some("fix"), "01")
        );
    }

    /// 桁を保つ。 `01` を数値に畳むと `1` になり、元の表記へ書き戻せなくなる。
    #[test]
    fn 表示は元の桁を保つ() {
        for raw in ["TR-fix-01", "DEC-fix-042"] {
            assert_eq!(raw.parse::<Id>().unwrap().to_string(), raw);
        }
    }

    /// `PROFILE` 以外でハイフンを省いた形は、実在する ID ではなく打ち間違いとして拒む。
    ///
    /// `TR-fix01` を許すと、`TR-fix-01` の打ち間違いが実在する ID に化ける。
    #[test]
    fn hyphenless_area_は_profile_だけ() {
        assert!("TR-REC02".parse::<Id>().is_err());
        assert!("PROFILE-M2".parse::<Id>().is_ok());
    }

    #[test]
    fn 形の崩れたものは拒む() {
        for bad in [
            "",
            "no-prefix-here",
            "TR",
            "TR-",
            "TR-ALN-",
            "TR-ALN-abc",
            "123-ALN-01",
            "tr-aln-01",
        ] {
            assert!(bad.parse::<Id>().is_err(), "{bad} を通してしまった");
        }
    }

    /// 目標の形。 接頭辞は目標の語彙だけ、opaque は Crockford Base32 の6文字固定。
    #[test]
    fn 目標の形は_opaque_を持つ() {
        for raw in [
            "Q-4K7DP2",
            "HYP-91MTWX",
            "EVID-2V8JRF",
            "DEC-6CQ3NA",
            "REQ-5H8NQ2",
            "OBL-4K7DP2",
            "INV-4K7DP2",
            "FB-4K7DP2",
            "ACC-4K7DP2",
            "PROBE-4K7DP2",
            // 数字だけ・先頭が0でも opaque。
            "DEC-123456",
            "DEC-000000",
        ] {
            let id: Id = raw.parse().unwrap_or_else(|_| panic!("{raw}"));
            assert!(id.is_target(), "{raw}");
            assert_eq!(id.as_str(), raw);
            assert_eq!(id.to_string(), raw);
            assert_eq!(id.area(), None);
            assert_eq!(id.number(), "");
            assert_eq!(Some(id.prefix()), raw.split('-').next());
            assert_eq!(id.opaque(), raw.split('-').nth(1));
        }
    }

    /// 小文字、I・L・O・U、長さ違い、目標の語彙に無い接頭辞は、目標の形として読まない。
    /// 今の形としても読めないので、今と同じく拒む。
    #[test]
    fn 目標の形でないものは今と同じく拒む() {
        // 崩れた形は接頭辞を離して書く。 続けて書くと、付け直したあとの `check-references` が
        // 打ち間違いとして拾う。
        for (prefix, rest) in [
            ("DEC", "6cq3na"),
            ("DEC", "6CQ3NI"),
            ("DEC", "6CQ3NL"),
            ("DEC", "6CQ3NO"),
            ("DEC", "6CQ3NU"),
            ("DEC", "6CQ3N"),
            ("DEC", "6CQ3NAA"),
            ("DEC", "6CQ3NA-"),
            ("DEC", "6CQ 3N"),
            // 接頭辞が目標の語彙に無い。
            ("TR", "4K7DP2"),
            ("CMP", "4K7DP2"),
            // 領域だけで番号が無い。 今の形でもない。
            ("DEC", "ABCDEFG"),
            ("DEC", "fixfoo"),
        ] {
            let bad = format!("{prefix}-{rest}");
            assert!(bad.parse::<Id>().is_err(), "{bad} を通してしまった");
        }
    }

    /// 規模の名前は、番号も opaque も持たない。 使えない字の入った名前は拒む。
    #[test]
    fn 規模の名前は_id_として読める() {
        let id: Id = "workload:continuous-8mora-3pitch".parse().expect("名前");
        assert_eq!(id.to_string(), "workload:continuous-8mora-3pitch");
        assert_eq!(
            (id.prefix(), id.area(), id.number()),
            ("workload", None, "")
        );
        assert!(!id.is_target());
        for bad in ["workload:", "workload:Upper", "workload:a_b", "workload:音"] {
            assert!(bad.parse::<Id>().is_err(), "{bad} を通してしまった");
        }
    }

    /// 今の形は1つも読みが変わらない。 目標の形には当たらない。
    #[test]
    fn 今の形の読みは変わらない() {
        for (raw, prefix, area, number) in [
            ("DEC-fix-001", "DEC", Some("fix"), "001"),
            ("REQ-fix-101", "REQ", Some("fix"), "101"),
            ("INV-fix-001", "INV", Some("fix"), "001"),
            ("FB-fix-001", "FB", Some("fix"), "001"),
            ("Q-fix-001", "Q", Some("fix"), "001"),
            (up("cmp-081").as_str(), "CMP", None, "081"),
            ("PROFILE-M2", "PROFILE", Some("M"), "2"),
            // 目標の接頭辞で、番号が6桁より短い。
            ("DEC-001", "DEC", None, "001"),
            ("REQ-1", "REQ", None, "1"),
        ] {
            let id: Id = raw.parse().unwrap_or_else(|_| panic!("{raw}"));
            assert!(!id.is_target(), "{raw}");
            assert_eq!(id.opaque(), None);
            assert_eq!(
                (id.prefix(), id.area(), id.number()),
                (prefix, area, number),
                "{raw}"
            );
        }
    }

    /// 今の形と目標の形は、同じ文字列にならない別の ID。
    #[test]
    fn 今の形と目標の形は別の_id() {
        let legacy: Id = "DEC-fix-001".parse().unwrap();
        let target: Id = "DEC-6CQ3NA".parse().unwrap();
        assert_ne!(legacy, target);
        assert!(legacy < target || target < legacy);
    }

    /// 順序は `raw` の文字列順に一致する。 既存の `BTreeMap<String, _>` を
    /// 型つきの索引へ置き換えても、並びが変わらないようにするため。
    #[test]
    fn 順序は文字列と同じ() {
        let a: Id = "DEC-fix-001".parse().unwrap();
        let b: Id = "DEC-fix-010".parse().unwrap();
        assert!(a < b);
        assert_eq!(a < b, a.as_str() < b.as_str());
    }

    #[test]
    fn 例示の_opaque_は決まった一覧と規則だけ() {
        for sample in ["4K7DP2", "000000", "E00001", "S00099"] {
            assert!(is_sample_opaque(sample), "{sample}");
        }
        for other in ["B2C3D4", "E00100", "00001E", "e00001", "E0001"] {
            assert!(!is_sample_opaque(other), "{other}");
        }
    }

    /// `HYP` や `PROBE` が先に加わっても、番号の付け直しは始まっていない。
    #[test]
    fn 付け直しの始まりは_番号を持っていた種類で決まる() {
        assert!(!is_renumbered(["TR-fix-01", "HYP-91MTWX", "PROBE-P00001"]));
        assert!(is_renumbered(["TR-fix-01", "DEC-6CQ3NA"]));
        assert!(is_renumbered(["OBL-4K7DP2"]));
    }
}
