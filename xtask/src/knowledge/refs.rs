//! 本文から ID と引用を拾う。

use std::path::Path;

use super::ids::{Id, OPAQUE_LEN, TARGET_PREFIXES};

/// 本文の中で ID として拾う形。 その版が持っている ID から決める（[`IdForms::of`]）。
///
/// 目標の形（`<接頭辞>-<opaque>`）を無条件に拾わない。 ID を付け直す前の版には、設計文書と
/// 試験の fixture にしか現れず、どれも実体を持たない例示だから。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum IdForms {
    /// 領域と番号を持つ、今の形だけ。
    Legacy,
    /// 今の形と目標の形。 付け直しで残った今の形も、拾って「実体が無い」と言えるように残す。
    Both,
}

impl IdForms {
    /// 目標の形の ID を1つでも持つ版なら、両方を拾う。
    pub(crate) fn of<'a>(known: impl IntoIterator<Item = &'a str>) -> Self {
        let has_target = known
            .into_iter()
            .any(|id| id.parse::<Id>().is_ok_and(|id| id.is_target()));
        if has_target { Self::Both } else { Self::Legacy }
    }
}

/// ID を引きうる本文の拡張子。
///
/// `nix` が入っているのは `flake.nix` が判断記録を引くから（`DEC-PLT-033`）。
/// 入れないと、あの中の `DEC-*` と `TR-*` だけが検査されないまま残る
/// ——参照できないものは検査できない（`meta/README.md`）。 `graphql` も同じで、
/// canonical SDL の description は規則を写さずに ID で引く（`DEC-PLT-035`）。
const SCANNED_EXT: &[&str] = &["md", "rs", "ts", "tsx", "nix", "graphql"];

/// ID を付け直した版でだけ、足して見る拡張子（`DEC-PLT-058`）。
///
/// 付け直しが書き残した今の形の ID は、ここを見ないと誰にも見つからない。 付け直す前から
/// 見ないのは、`check-references` の件数と判定をそのままに保つため。
const SCANNED_EXT_BOTH: &[&str] = &[
    "sql", "toml", "yml", "yaml", "json", "css", "cc", "h", "sh", "ps1", "tsv", "fsl", "html",
];

/// ID を引きうるファイルか。 生成物（`.gen.ts`）は見ない。 ディレクトリの除外は呼び側が見る。
pub(crate) fn is_scanned(path: &Path, forms: IdForms) -> bool {
    let Some(name) = path.file_name().map(|n| n.to_string_lossy()) else {
        return false;
    };
    if name.ends_with(".gen.ts") {
        return false;
    }
    let both = forms == IdForms::Both;
    if both && name == ".gitignore" {
        return true;
    }
    path.extension().is_some_and(|x| {
        let x = x.to_string_lossy();
        SCANNED_EXT.contains(&x.as_ref()) || (both && SCANNED_EXT_BOTH.contains(&x.as_ref()))
    })
}

/// 今の形の ID を、例として引く文書。 付け直しでも書き換えない。
///
/// 旧い採番の説明や、起案時に仮に置いた番号を持つ。 どれも、もう実体を持たない。
const LEGACY_SAMPLE_DOCS: &[&str] = &[
    "docs/reports/design-system/implementation-plan.md",
    "docs/reports/design-system/koeru_design_system_proposal_full.md",
];

/// `rel`（根からの相対、`/` 区切り）は、今の形の ID を例として持つ文書か。
pub(crate) fn keeps_legacy_samples(rel: &str) -> bool {
    LEGACY_SAMPLE_DOCS.contains(&rel)
}

/// 引用として突き合わせる形は `ID の「…」` だけ。
///
/// 日本語の「」は引用にも強調にも使う。 どちらも検査すると、例示のつもりの
/// 「オフセットだけ直した」まで「原文に無い」と言われる。 そこで
/// 「ID の」を前に置いたときだけ逐語引用とみなす、と決めてある。
/// 逐語で引けないものは `（`TR-SYN-01`。…）` の形で言い換える。
pub(crate) fn citations(line: &str, forms: IdForms) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for (id, _, end) in id_spans(line, forms) {
        // ID の直後の `` ` `` と空白を飛ばして、「の「」が続くかを見る。
        let rest = line[end..].trim_start_matches(['`', ' ', '\u{3000}']);
        let Some(rest) = rest.strip_prefix("の") else {
            continue;
        };
        let rest = rest.trim_start();
        let Some(rest) = rest.strip_prefix('「') else {
            continue;
        };
        let Some(close) = rest.find('」') else {
            continue;
        };
        out.push((id, rest[..close].to_owned()));
    }
    out
}

/// 目標の形の ID から始まる、範囲や続き番号の略記を拾う（`ID〜12`、`ID/04`、`ID`〜`ID`）。
///
/// 番号の並びに意味があった今の形では、略記から全部の ID を復元できた。 opaque には並びが
/// 無いので、付け直しが略記を残すと、先頭（と末尾）以外の引用が消える。 先頭は実在するため、
/// 参照の検査は通ってしまう。
pub(crate) fn abbreviations(line: &str) -> Vec<String> {
    const RANGE: &[char] = &['〜', '～', '–', '—', '~'];
    let spans = id_spans(line, IdForms::Both);
    let mut out = Vec::new();
    for (id, start, end) in &spans {
        if !id.parse::<Id>().is_ok_and(|id| id.is_target()) {
            continue;
        }
        let tail = line[*end..].trim_start_matches('`');
        let Some(mark) = tail.chars().next() else {
            continue;
        };
        let rest = tail[mark.len_utf8()..].trim_start_matches('`');
        let at = line.len() - rest.len();
        let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
        let numbered = (2..=3).contains(&digits)
            && !rest[digits..].starts_with(|c: char| c.is_ascii_alphanumeric());
        let to_id = spans.iter().find(|(_, s, _)| *s == at);
        let close = match (RANGE.contains(&mark), mark == '/', to_id) {
            (true, _, Some((_, _, close))) => *close,
            (true, _, None) | (false, true, _) if numbered => at + digits,
            _ => continue,
        };
        out.push(line[*start..close].to_owned());
    }
    out
}

/// 引用の突き合わせ用に、空白と約物を落とす。
///
/// 原文は改行やカギ括弧を挟んで書かれていることがあり、
/// そのまま比べると「一字違う」だけで落ちる。 意味を変えない字だけ落とす。
pub(crate) fn squash(s: &str) -> String {
    s.chars()
        .filter(|c| {
            !c.is_whitespace()
                && !matches!(
                    c,
                    '、' | '。' | '，' | '．' | ',' | '.' | '「' | '」' | '`' | '\'' | '"'
                )
        })
        .collect()
}

/// 行から `DEC-REC-007` の形の ID を拾う。 [`IdForms::Both`] なら目標の形も拾う。
///
/// 前後が英数字・ハイフンでない位置だけを採る。`REQ-REC-005` のような
/// 別の名前空間も同じ形なので、解決先は呼び側が持つ集合が決める。
pub(crate) fn id_tokens(line: &str, forms: IdForms) -> Vec<String> {
    id_spans(line, forms)
        .into_iter()
        .map(|(id, _, _)| id)
        .collect()
}

/// 領域と番号を持つ名前空間。 FSL と meta が使うものを全部挙げる。
///
/// 挙げ漏らすと、その名前空間の打ち間違いが誰にも見えない
/// ——存在しない `AC-*` を書いても、`AC` を知らなければ ID として拾わない。
const PREFIX: &[&str] = &[
    "DEC", "TR", "Q", "EVID", "REQ", "PROFILE", "BUDGET", "SCALE", "INV", "CMP", "AC", "FB", "TGT",
    "MODEL",
];

/// ID を付け直した版でだけ、足して拾う名前空間。 ほかに [`TARGET_PREFIXES`] も足す
/// ——接頭辞だけ書き換えて番号を残した（`OBL-<領域>-<番号>`）、付け直しの失敗を見逃さないため。
const PREFIX_BOTH: &[&str] = &["SUITE"];

/// [`id_tokens`] と同じものを、行内の位置つきで返す。
///
/// 位置が要るのは引用の検査だけ。`ID の「…」` の形かどうかは、
/// ID がどこで終わるかを知らないと判定できない。
fn id_spans(line: &str, forms: IdForms) -> Vec<(String, usize, usize)> {
    let extra: &[&[&str]] = match forms {
        IdForms::Legacy => &[],
        IdForms::Both => &[PREFIX_BOTH, TARGET_PREFIXES],
    };
    let b = line.as_bytes();
    let mut out = Vec::new();
    for (i, _) in line.char_indices() {
        if i > 0 && (b[i - 1].is_ascii_alphanumeric() || b[i - 1] == b'-') {
            continue;
        }
        let rest = &line[i..];
        let Some(p) = PREFIX
            .iter()
            .chain(extra.iter().copied().flatten())
            .find(|p| rest.starts_with(**p) && rest.as_bytes().get(p.len()) == Some(&b'-'))
        else {
            continue;
        };
        let after = &rest[p.len() + 1..];
        let len = numbered_len(p, after).or_else(|| match forms {
            IdForms::Legacy => None,
            IdForms::Both => opaque_len(p, after),
        });
        let Some(len) = len else { continue };
        let end = i + p.len() + 1 + len;
        // 末尾もハイフンで切らない。
        //
        // 英数字だけを見ていると `TR-REC-02-extra` が `TR-REC-02` として通り、
        // 打ち間違いが実在する ID に化ける。前後で同じ規則にする。
        if b.get(end)
            .is_some_and(|c| c.is_ascii_alphanumeric() || *c == b'-')
        {
            continue;
        }
        out.push((line[i..end].to_owned(), i, end));
    }
    out
}

/// 接頭辞の後ろが `<英大文字>-<数字>` なら、その長さ。
fn numbered_len(prefix: &str, after: &str) -> Option<usize> {
    let area = after.bytes().take_while(u8::is_ascii_uppercase).count();
    if area == 0 {
        return None;
    }
    let tail = &after[area..];
    /*
     * 番号の前のハイフンは、名前空間によって在ったり無かったりする。
     *
     * `TR-REC-02` には在り、`PROFILE-M1` には無い。無い形まで一律に許すと
     * `TR-REC02` のような打ち間違いが実在する ID に化けるので、
     * 無い形を許すのは実際にそう名乗っている名前空間だけにする。
     */
    let (sep, num) = match tail.strip_prefix('-') {
        Some(rest) => (1, rest),
        None if prefix == "PROFILE" => (0, tail),
        None => return None,
    };
    let num = num.bytes().take_while(u8::is_ascii_digit).count();
    (num > 0).then_some(area + sep + num)
}

/// 接頭辞の後ろが opaque か、その打ち間違いなら、その長さ。 部品台帳の `CMP-081` もここで拾う。
///
/// 打ち間違いは、Crockford Base32 に無い字（I・L・O・U）を含むものと、字数が1つ違うもの。
/// 拾わないと、打ち間違えた引用は ID と見なされず、誰にも報告されない。 字数が違うものを
/// 英字と数字の両方を持つものに限るのは、`REQ-DRAFT` のような普通の語を拾わないため
/// （`new-id` が払い出す opaque は、必ず両方を持つ）。
fn opaque_len(prefix: &str, after: &str) -> Option<usize> {
    let run = after
        .bytes()
        .take_while(|c| c.is_ascii_digit() || c.is_ascii_uppercase())
        .count();
    let token = &after.as_bytes()[..run];
    if prefix == "CMP" {
        return (run > 0 && token.iter().all(u8::is_ascii_digit)).then_some(run);
    }
    if !TARGET_PREFIXES.contains(&prefix) {
        return None;
    }
    let off_by_one = run.abs_diff(OPAQUE_LEN) == 1
        && token.iter().any(u8::is_ascii_digit)
        && token.iter().any(u8::is_ascii_uppercase);
    (run == OPAQUE_LEN || off_by_one).then_some(run)
}

/// 文中に現れる `TR-XXX-NN` を拾う。参照先が実在するかを見るために使う。
pub(crate) fn find_tr(text: &str) -> Vec<String> {
    let b: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i + 9 <= b.len() {
        if b[i] == 'T' && b[i + 1] == 'R' && b[i + 2] == '-' {
            let mut j = i + 3;
            let mut alpha = 0;
            while j < b.len() && b[j].is_ascii_uppercase() {
                j += 1;
                alpha += 1;
            }
            if alpha == 3 && j < b.len() && b[j] == '-' {
                let k = j + 1;
                let mut e = k;
                while e < b.len() && b[e].is_ascii_digit() {
                    e += 1;
                }
                if e > k {
                    out.push(b[i..e].iter().collect());
                    i = e;
                    continue;
                }
            }
        }
        i += 1;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 番号の前のハイフンが無い名前空間も拾う。ただし勝手に補わない。
    ///
    /// `PROFILE-M1` には区切りが無い。無い形を一律に許すと `TR-REC02` が
    /// `TR-REC-02` に化けるので、許すのはそう名乗っている名前空間だけ。
    #[test]
    fn 区切りの無い形は名前空間で決まる() {
        for forms in [IdForms::Legacy, IdForms::Both] {
            assert_eq!(
                id_tokens(&up("`PROFILE-m2` が塞いでいる"), forms),
                [up("PROFILE-m2")]
            );
            assert!(id_tokens(&up("TR-fix02 は打ち間違い"), forms).is_empty());
            assert_eq!(
                id_tokens(&up("`TR-fix-02` は実在する"), forms),
                [up("TR-fix-02")]
            );
        }
    }

    /// 大文字にする。 原文に大文字で書くと、この試験自身が `check-references` に拾われる。
    fn up(s: &str) -> String {
        s.to_ascii_uppercase()
    }

    #[test]
    fn 目標の形は_両方を拾う版でだけ拾う() {
        let line = up("`DEC-a7k2qf`（HYP-91mtwx）と `ACC-000000`、`CMP-081`。");
        assert!(id_tokens(&line, IdForms::Legacy).is_empty());
        assert_eq!(
            id_tokens(&line, IdForms::Both),
            [
                up("DEC-a7k2qf"),
                up("HYP-91mtwx"),
                up("ACC-000000"),
                up("CMP-081")
            ]
        );
    }

    /// 崩れた opaque も拾う。 実体が無いので、`check-references` が落とせる。
    #[test]
    fn 崩れた_opaque_は拾い_普通の語は拾わない() {
        // 最後は、1つしか無い数字の `0` を `O` と打ったもの。
        for bad in [
            "DEC-a7k2qo",
            "DEC-a7k2q",
            "DEC-a7k2qff",
            "REQ-l7k2qf",
            "DEC-abcdeo",
        ] {
            assert_eq!(id_tokens(&up(bad), IdForms::Both), [up(bad)], "{bad}");
        }
        for word in [
            "REQ-draft",
            "DEC-a7k2qf-x",
            "xDEC-a7k2qf",
            "TR-a7k2qf",
            "Q-1",
            "DEC-a7k2qfff",
        ] {
            assert!(id_tokens(&up(word), IdForms::Both).is_empty(), "{word}");
        }
        // 小文字の opaque は ID ではない（`Id` も読まない）。
        assert!(id_tokens("DEC-a7k2qf", IdForms::Both).is_empty());
    }

    /// 接頭辞だけ書き換えた付け直しの失敗と、`SUITE` の引用。
    #[test]
    fn 付け直した版では残りの名前空間も拾う() {
        let line = up("OBL-fix-001 と SUITE-fix-004 と PROBE-fix-1");
        assert!(id_tokens(&line, IdForms::Legacy).is_empty());
        assert_eq!(
            id_tokens(&line, IdForms::Both),
            [up("OBL-fix-001"), up("SUITE-fix-004"), up("PROBE-fix-1")]
        );
    }

    #[test]
    fn 目標の形の引用も突き合わせに出す() {
        let line = up("`DEC-a7k2qf` の「本文」");
        assert!(citations(&line, IdForms::Legacy).is_empty());
        assert_eq!(
            citations(&line, IdForms::Both),
            [(up("DEC-a7k2qf"), "本文".to_owned())]
        );
    }

    #[test]
    fn 範囲と続き番号の略記を拾う() {
        for (line, want) in [
            ("REQ-a7k2qf〜12 が要求する", "REQ-a7k2qf〜12"),
            ("`DEC-a7k2qf`〜`037`", "DEC-a7k2qf`〜`037"),
            ("REQ-a7k2qf/04/20", "REQ-a7k2qf/04"),
            ("REQ-a7k2qf–30。", "REQ-a7k2qf–30"),
            ("`REQ-a7k2qf`〜`REQ-91mtwx`）", "REQ-a7k2qf`〜`REQ-91mtwx"),
        ] {
            assert_eq!(abbreviations(&up(line)), [up(want)], "{line}");
        }
        for line in [
            "REQ-a7k2qf、REQ-91mtwx",
            "REQ-a7k2qf/REQ-91mtwx",
            "REQ-a7k2qf 〜 12",
            "REQ-a7k2qf〜2026年",
            "REQ-a7k2qf。12件",
            // 今の形は番号の並びから復元できる。
            "TR-fix-08〜12",
        ] {
            assert!(abbreviations(&up(line)).is_empty(), "{line}");
        }
    }

    #[test]
    fn 拾う形は_持っている_id_で決まる() {
        assert_eq!(IdForms::of(["TR-fix-01", "CMP-081"]), IdForms::Legacy);
        assert_eq!(IdForms::of([]), IdForms::Legacy);
        assert_eq!(
            IdForms::of(["TR-fix-01", up("DEC-a7k2qf").as_str()]),
            IdForms::Both
        );
    }

    #[test]
    fn 付け直した版では見るファイルが増える() {
        let seen = |p: &str, f| is_scanned(Path::new(p), f);
        for p in ["AGENTS.md", "a/b.rs", "flake.nix"] {
            assert!(seen(p, IdForms::Legacy) && seen(p, IdForms::Both), "{p}");
        }
        for p in [
            "m/up.sql",
            ".gitignore",
            ".github/ci.yml",
            "meta/specs/a.fsl",
        ] {
            assert!(!seen(p, IdForms::Legacy) && seen(p, IdForms::Both), "{p}");
        }
        for p in ["ui/x.gen.ts", "a.png", "LICENSE"] {
            assert!(!seen(p, IdForms::Legacy) && !seen(p, IdForms::Both), "{p}");
        }
    }
}
