//! 本文から ID と引用を拾う。

use std::fs;
use std::path::Path;

use super::ids::{Id, OPAQUE_LEN, RENUMBERING, TARGET_PREFIXES, is_renumbered, is_sample_opaque};
use crate::repo::{RENAMES_PATH, RepoView, SKIPPED_DIRS};

/// 本文の中で ID として拾う形。 その版が ID を付け直したかで決める（[`IdForms::of`]）。
///
/// 目標の形（`<接頭辞>-<opaque>`）を無条件に拾わない。 ID を付け直す前の版には、設計文書と
/// 試験の fixture にしか現れず、どれも実体を持たない例示だから。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum IdForms {
    /// 領域と番号を持つ今の形と、初めから opaque を持つ名前空間（[`BORN_OPAQUE`]）。
    Legacy,
    /// 今の形と目標の形。 付け直しで残った今の形も、拾って「実体が無い」と言えるように残す。
    Both,
}

impl IdForms {
    /// 付け直しを始めた版なら、両方を拾う。 `HYP` と `PROBE` があるだけでは始めたと見なさない
    /// ——1件足しただけで見るファイルが増え、最後の1件を消すと引用が見えなくなる。
    pub(crate) fn of<'a>(known: impl IntoIterator<Item = &'a str>) -> Self {
        if is_renumbered(known) {
            Self::Both
        } else {
            Self::Legacy
        }
    }
}

/// 付け直しを待たずに opaque の ID を持つ名前空間。 記録が1件も無くても引用を拾う
/// ——最後の1件を消したあとに残った引用を、実体が無いと言えるように。
const BORN_OPAQUE: &[&str] = &["HYP", "PROBE"];

/// ID を引きうる本文の拡張子。
///
/// `nix` が入っているのは `flake.nix` が判断記録を引くから（`DEC-EPMMM5`）。
/// 入れないと、あの中の `DEC-*` と `TR-*` だけが検査されないまま残る
/// ——参照できないものは検査できない（`meta/README.md`）。 `graphql` も同じで、
/// canonical SDL の description は規則を写さずに ID で引く（`DEC-NWRM7M`）。
const SCANNED_EXT: &[&str] = &["md", "rs", "ts", "tsx", "nix", "graphql"];

/// ID を付け直した版でだけ、足して見る拡張子（`DEC-GR0QPN`）。
///
/// 付け直しが書き残した今の形の ID は、ここを見ないと誰にも見つからない。 付け直す前から
/// 見ないのは、`check-references` の件数と判定をそのままに保つため。
const SCANNED_EXT_ALL: &[&str] = &[
    "sql", "toml", "yml", "yaml", "json", "css", "cc", "h", "sh", "ps1", "tsv", "fsl", "html",
];

/// 本文を見るファイルの範囲。 拾う形（[`IdForms`]）とは別に選ぶ——付け直す前の版でも、
/// 付け直しは広いほうを見ないと、書き残しができる。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ScanScope {
    /// 付け直す前から `check-references` が見ているもの（[`SCANNED_EXT`]）。
    Prose,
    /// 付け直した版で見るもの。 移行エンジン（`migration`）が書き換えるのも、この集合。
    All,
}

impl From<IdForms> for ScanScope {
    fn from(forms: IdForms) -> Self {
        match forms {
            IdForms::Legacy => Self::Prose,
            IdForms::Both => Self::All,
        }
    }
}

/// ID を引きうるファイルを、パスの順に返す。 `check-references` と、切り替えの比較と、
/// 移行エンジンが共有する。 別々に決めると、書き換えなかったファイルを誰も見ない。
pub(crate) fn scanned_files(view: &RepoView, scope: ScanScope) -> Vec<String> {
    let on_disk = matches!(view, RepoView::WorkingTree { .. });
    view.walk("")
        .into_iter()
        .filter(|rel| is_scanned(rel, scope))
        // symlink は辿らない。`CLAUDE.md` は `AGENTS.md` を指しているので、
        // 辿ると同じ行を二度報告することになる。
        .filter(|rel| {
            !on_disk
                || !fs::symlink_metadata(view.root().join(rel))
                    .is_ok_and(|m| m.file_type().is_symlink())
        })
        .collect()
}

/// `rel`（根からの相対、`/` 区切り）を見るか。 生成物（`.gen.ts`）と、正本の無いディレクトリ
/// （[`SKIPPED_DIRS`]）は見ない。
fn is_scanned(rel: &str, scope: ScanScope) -> bool {
    let (dir, name) = rel.rsplit_once('/').unwrap_or(("", rel));
    // 改名の一覧は、付け直す前の ID を実体の無いまま持つ。
    if name.ends_with(".gen.ts")
        || rel == RENAMES_PATH
        || dir.split('/').any(|d| SKIPPED_DIRS.contains(&d))
    {
        return false;
    }
    let all = scope == ScanScope::All;
    if all && name == ".gitignore" {
        return true;
    }
    Path::new(name).extension().is_some_and(|x| {
        let x = x.to_string_lossy();
        SCANNED_EXT.contains(&x.as_ref()) || (all && SCANNED_EXT_ALL.contains(&x.as_ref()))
    })
}

/// `ID の「…」` を原文と突き合わせて、合わなければ落とすファイルか。 付け直す前から見ているもの
/// だけ。 付け直しで足したファイル（meta の TOML など）には、逐語でない引用がもとからある。
pub(crate) fn checks_quotes(path: &Path) -> bool {
    path.extension()
        .is_some_and(|x| SCANNED_EXT.contains(&x.to_string_lossy().as_ref()))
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
/// 逐語で引けないものは `（`REQ-Q7K7RG`。…）` の形で言い換える。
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

/// 範囲の両端のあいだに書く字。
const RANGE_MARKS: &[char] = &['〜', '～', '–', '—', '~', '-'];
/// 続き番号のあいだに書く字。 文の区切りには使わない。
const JOIN_MARKS: &[char] = &['/', '／', '·', '・'];
/// 続き番号にも、文の区切りにも使う字。
const COMMA_MARKS: &[char] = &['、', '，', ','];

/// 数のすぐ後ろにあれば、番号ではなく数量だと分かる字。
const COUNTERS: &str = "件個本行秒分時日月年人回枚種歳歩倍台章節点段字語例箇ヶ条桁層曲音拍半世代度割円位番週名冊組匹通か所つ以約%％‰°";

/// 1つの略記。 位置は行の中のバイト位置。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Abbreviation {
    pub(crate) start: usize,
    pub(crate) end: usize,
    /// 先頭の ID。
    pub(crate) head: String,
    /// 先頭の ID の終わり。
    pub(crate) head_end: usize,
    /// 後ろに続くもの。 1つ以上ある。
    pub(crate) tail: Vec<Continuation>,
}

/// 略記の、先頭より後ろの1つ。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Continuation {
    /// 前のものとのあいだを含む範囲か。 `false` なら、これ1つだけを足す。
    pub(crate) range: bool,
    /// 番号だけ（`12`）か、ID の全体。
    pub(crate) text: String,
    pub(crate) start: usize,
    pub(crate) end: usize,
}

/// 目標の形の ID から始まる、範囲や続き番号の略記を拾う（`ID〜12`、`ID / 04 / 20`、`ID`〜`ID`）。
///
/// 番号の並びに意味があった今の形では、略記から全部の ID を復元できた。 opaque には並びが
/// 無いので、付け直しが略記を残すと、先頭（と末尾）以外の引用が消える。 先頭は実在するため、
/// 参照の検査は通ってしまう。
pub(crate) fn abbreviations(line: &str) -> Vec<String> {
    shortened(line, Id::is_target)
        .into_iter()
        .map(|a| line[a.start..a.end].to_owned())
        .collect()
}

/// 付け直す前の ID から始まる略記。 [`abbreviations`] が付け直したあとに落とす形は、全部ここが
/// 先に拾う——解析が同じなので、展開（`migration::expand`）と検査がずれない。
pub(crate) fn legacy_abbreviations(line: &str) -> Vec<Abbreviation> {
    shortened(line, |id| {
        !id.is_target() && RENUMBERING.iter().any(|(old, _)| *old == id.prefix())
    })
}

fn shortened(line: &str, is_head: impl Fn(&Id) -> bool) -> Vec<Abbreviation> {
    let spans = spans(line, IdForms::Both, true);
    let mut out: Vec<Abbreviation> = Vec::new();
    for (id, start, end) in &spans {
        // 前の略記の範囲の相手として、もう読んだ。
        if out.last().is_some_and(|a| *start < a.end) {
            continue;
        }
        if !id.parse::<Id>().is_ok_and(|id| is_head(&id)) {
            continue;
        }
        let mut close = *end;
        let mut tail = Vec::new();
        while let Some(next) = continued(line, close, &spans) {
            close = next.end;
            tail.push(next);
        }
        if !tail.is_empty() {
            out.push(Abbreviation {
                start: *start,
                end: close,
                head: id.clone(),
                head_end: *end,
                tail,
            });
        }
    }
    out
}

/// `from` の後ろにある、範囲の相手か続き番号。
fn continued(line: &str, from: usize, spans: &[(String, usize, usize)]) -> Option<Continuation> {
    let gap = |c: char| c == '`' || c == ' ' || c == '\u{3000}';
    let tail = line[from..].trim_start_matches(gap);
    let mark = tail.chars().next()?;
    let rest = tail[mark.len_utf8()..].trim_start_matches(gap);
    let at = line.len() - rest.len();
    let range = RANGE_MARKS.contains(&mark);
    if range && let Some((id, _, close)) = spans.iter().find(|(_, start, _)| *start == at) {
        return Some(Continuation {
            range,
            text: id.clone(),
            start: at,
            end: *close,
        });
    }
    let comma = COMMA_MARKS.contains(&mark);
    if !(comma || range || JOIN_MARKS.contains(&mark)) {
        return None;
    }
    let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
    let after = &rest[digits..];
    // 読点やダーシのあとの数は、ふつうの文にも来る。 空白を挟んだ数量（`12 件`、`44 kHz`）も外す。
    let unit = if comma || matches!(mark, '—' | '-') {
        after.trim_start()
    } else {
        after
    };
    let quantity = unit.starts_with(|c: char| c.is_ascii_alphanumeric() || COUNTERS.contains(c))
        || after
            .strip_prefix('.')
            .is_some_and(|t| t.starts_with(|c: char| c.is_ascii_digit()));
    ((2..=3).contains(&digits) && !quantity).then(|| Continuation {
        range,
        text: rest[..digits].to_owned(),
        start: at,
        end: at + digits,
    })
}

/// 本文の ID を `to` の返すものに置き換える。 `None` のものは残す。
pub(crate) fn replace_ids(text: &str, to: impl Fn(&str) -> Option<String>) -> String {
    let mut out = String::with_capacity(text.len());
    for line in text.split_inclusive('\n') {
        let mut from = 0;
        for (id, start, end) in id_spans(line, IdForms::Both) {
            if let Some(new) = to(&id) {
                out.push_str(&line[from..start]);
                out.push_str(&new);
                from = end;
            }
        }
        out.push_str(&line[from..]);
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

/// 行から、領域と番号を持つ形（`TR-fix-01` の領域を大文字にしたもの）の ID を拾う。 [`IdForms::Both`] なら目標の形も拾う。
///
/// 前後が英数字・ハイフンでない位置だけを採る。`OBL-4QY0YN` のような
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
    spans(line, forms, false)
}

/// ハイフンで書いた範囲の後ろ半分（`-12`）か。
fn hyphen_range(tail: &str) -> bool {
    tail.strip_prefix('-').is_some_and(|rest| {
        let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
        (2..=3).contains(&digits)
            && !rest[digits..].starts_with(|c: char| c.is_ascii_alphanumeric() || c == '-')
    })
}

/// `ranges` なら、`ID-12` の `ID` も拾う。 引用としては拾わない（打ち間違いと区別できない）が、
/// 略記としては見逃さない。
fn spans(line: &str, forms: IdForms, ranges: bool) -> Vec<(String, usize, usize)> {
    let extra: &[&[&str]] = match forms {
        IdForms::Legacy => &[BORN_OPAQUE],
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
        let len = match forms {
            // 例示は、付け直す前の版では数えない。 設計文書と試験の fixture に多い。
            IdForms::Legacy if BORN_OPAQUE.contains(p) => {
                opaque_len(p, after).filter(|len| !is_sample_opaque(&after[..*len]))
            }
            IdForms::Legacy => numbered_len(p, after),
            IdForms::Both => numbered_len(p, after).or_else(|| opaque_len(p, after)),
        };
        let Some(len) = len else { continue };
        let end = i + p.len() + 1 + len;
        // 末尾もハイフンで切らない。
        //
        // 英数字だけを見ていると `REQ-GV2THK-extra` が `REQ-GV2THK` として通り、
        // 打ち間違いが実在する ID に化ける。前後で同じ規則にする。
        if b.get(end)
            .is_some_and(|c| c.is_ascii_alphanumeric() || *c == b'-')
            && !(ranges && hyphen_range(&line[end..]))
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
     * `TR-fix-01` には在り、`PROFILE-M1` には無い。無い形まで一律に許すと
     * `TR-fix01` のような打ち間違いが実在する ID に化けるので、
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

/// 接頭辞の後ろが opaque か、その打ち間違いなら、その長さ。 番号だけの `CMP-<番号>` もここで拾う。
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
    /// `PROFILE-M1` には区切りが無い。無い形を一律に許すと `TR-fix01` が
    /// `TR-fix-01` に化けるので、許すのはそう名乗っている名前空間だけ。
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
        let line = up("`DEC-a7k2qf`（HYP-91mtwx）と `ACC-000000`、`cmp-081`。");
        assert!(id_tokens(&line, IdForms::Legacy).is_empty());
        assert_eq!(
            id_tokens(&line, IdForms::Both),
            [
                up("DEC-a7k2qf"),
                up("HYP-91mtwx"),
                up("ACC-000000"),
                up("cmp-081")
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
            ("REQ-a7k2qf/04/20", "REQ-a7k2qf/04/20"),
            ("REQ-a7k2qf–30。", "REQ-a7k2qf–30"),
            ("`REQ-a7k2qf`〜`REQ-91mtwx`）", "REQ-a7k2qf`〜`REQ-91mtwx"),
            // 区切りの前後に空白やバッククォートがある形。
            ("REQ-a7k2qf / 55 / 56 に落ちた", "REQ-a7k2qf / 55 / 56"),
            ("`REQ-a7k2qf` / `28` / `29` で", "REQ-a7k2qf` / `28` / `29"),
            ("REQ-a7k2qf 〜 12", "REQ-a7k2qf 〜 12"),
            ("REQ-a7k2qf · 12）", "REQ-a7k2qf · 12"),
            ("REQ-a7k2qf・12", "REQ-a7k2qf・12"),
            ("REQ-a7k2qf-12 を", "REQ-a7k2qf-12"),
            ("REQ-a7k2qf、12 の事後検証", "REQ-a7k2qf、12"),
            ("REQ-a7k2qf, 12", "REQ-a7k2qf, 12"),
            (
                "REQ-a7k2qf/04/20/21/25/43–46 と",
                "REQ-a7k2qf/04/20/21/25/43–46",
            ),
            // 数の後ろの空白を越えて、続く語を数量の単位と読まない。
            ("REQ-a7k2qf〜12 本文", "REQ-a7k2qf〜12"),
        ] {
            assert_eq!(abbreviations(&up(line)), [up(want)], "{line}");
        }
        for line in [
            "REQ-a7k2qf、REQ-91mtwx",
            "REQ-a7k2qf/REQ-91mtwx",
            "REQ-a7k2qf〜2026年",
            "REQ-a7k2qf。12件",
            "REQ-a7k2qf、12件のうち",
            "REQ-a7k2qf、12 件のうち",
            "REQ-a7k2qf-x と REQ-a7k2qf-1200",
            "REQ-a7k2qf、30%",
            "REQ-a7k2qf、44.1 kHz",
            "REQ-a7k2qf, 48 kHz",
            "REQ-a7k2qf、20以上",
            "REQ-a7k2qf — 30 分",
            "REQ-a7k2qf - 30 分",
            "`REQ-a7k2qf`、24px",
            "`REQ-a7k2qf` (2)(5)",
            "REQ-a7k2qf の 12.0 秒",
            // 今の形は番号の並びから復元できる。
            "TR-fix-08〜12",
        ] {
            assert!(abbreviations(&up(line)).is_empty(), "{line}");
        }
    }

    #[test]
    fn 拾う形は_持っている_id_で決まる() {
        assert_eq!(
            IdForms::of(["TR-fix-01", up("cmp-081").as_str()]),
            IdForms::Legacy
        );
        assert_eq!(IdForms::of([]), IdForms::Legacy);
        assert_eq!(
            IdForms::of(["TR-fix-01", up("DEC-a7k2qf").as_str()]),
            IdForms::Both
        );
        // 初めから opaque を持つ種類は、付け直しの印にならない。
        for born in ["HYP-a7k2qf", "PROBE-a7k2qf"] {
            assert_eq!(
                IdForms::of(["TR-fix-01", up(born).as_str()]),
                IdForms::Legacy
            );
        }
    }

    /// 記録が1件も無くても拾う。 例示だけは、付け直す前の版では数えない。
    #[test]
    fn 初めから_opaque_の名前空間は付け直す前でも拾う() {
        let line = up("HYP-b8m3rd と PROBE-b8m3r、例示の HYP-91mtwx、DEC-b8m3rd");
        assert_eq!(
            id_tokens(&line, IdForms::Legacy),
            [up("HYP-b8m3rd"), up("PROBE-b8m3r")]
        );
        assert_eq!(id_tokens(&line, IdForms::Both).len(), 4);
    }

    #[test]
    fn 置き換えは同時に当て_長い_id_の一部を変えない() {
        let line = up("TR-fix-01、TR-fix-02、TR-fix-012\nTR-fix-01");
        let got = replace_ids(&line, |id| match id {
            id if id == up("TR-fix-01") => Some(up("TR-fix-02")),
            id if id == up("TR-fix-02") => Some(up("REQ-a7k2qf")),
            _ => None,
        });
        assert_eq!(got, up("TR-fix-02、REQ-a7k2qf、TR-fix-012\nTR-fix-02"));
    }

    #[test]
    fn 付け直した版では見るファイルが増える() {
        let seen = |p: &str, f: IdForms| is_scanned(p, f.into());
        for p in ["AGENTS.md", "a/b.rs", "flake.nix"] {
            assert!(seen(p, IdForms::Legacy) && seen(p, IdForms::Both), "{p}");
        }
        // 期待する一覧は、実装の一覧から作らずに書く。 1つ外すと、その種類のファイルに残った
        // 古い ID を誰も見なくなる。
        for p in [
            "m/up.sql",
            "meta/knowledge/decisions/a.toml",
            ".github/ci.yml",
            "pnpm.yaml",
            "a.json",
            "a.css",
            "shim/a.cc",
            "shim/a.h",
            "a.sh",
            "a.ps1",
            "a.tsv",
            "meta/specs/a.fsl",
            "a.html",
            ".gitignore",
        ] {
            assert!(!seen(p, IdForms::Legacy) && seen(p, IdForms::Both), "{p}");
        }
        for p in [
            "ui/x.gen.ts",
            "a.png",
            "LICENSE",
            "meta/id-renames.toml",
            "talks/a/dist/a.html",
        ] {
            assert!(!seen(p, IdForms::Legacy) && !seen(p, IdForms::Both), "{p}");
        }
    }
}
