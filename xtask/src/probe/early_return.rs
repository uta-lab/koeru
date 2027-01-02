//! 途中で `return` する試験を落とす（`DEC-60V7MK`）。
//!
//! libtest は、前提を欠いて抜けた試験も「通った」と数える。 件数も減らないので、`min_cases` の
//! 下限では見つからない。 走らせた結果からは見分けられないので、書いてある字面で見る。
//!
//! 例外は持たない。 試験の中の閉包や入れ子の関数の `return` も落とす。 外へ出せば済み、
//! 抜けてよい `return` を1つずつ言い訳する口を作ると、そこが次の抜け道になる。
//!
//! 見つけられないもの。
//!
//! - `if let Some(x) = 前提 { 確かめる }` や、0件の一覧を回す `for` のように、`return` を書かずに
//!   飛ばす試験
//! - 試験が呼ぶ関数や、試験の外で定義したマクロの中の `return`
//! - `#[rstest]` のように、`test` という名前で終わらない属性の試験

use std::path::Path;

use crate::diagnostic::{Location, Report};
use crate::repo::RepoView;

/// 試験の中の `return` を全部、誤りとして積む。
pub(super) fn check_early_returns(root: &Path, rep: &mut Report) {
    let view = RepoView::working_tree(root);
    for what in view.unreadable_dirs("") {
        rep.error_code(
            "portfolio.unreadable-code",
            format!("コードを読めない: {what}"),
        );
    }
    let rels: Vec<String> = view
        .walk("")
        .into_iter()
        .filter(|rel| rel.ends_with(".rs"))
        .collect();
    let mut seen = 0usize;
    for (rel, text) in rels.iter().zip(view.read_many(&rels)) {
        let text = match text {
            Ok(Some(text)) => text,
            Ok(None) => continue,
            Err(e) => {
                rep.error_code(
                    "portfolio.unreadable-code",
                    format!("コードを読めない: {rel}: {e}"),
                );
                continue;
            }
        };
        let code = code_only(&text);
        for test in tests_in(&code) {
            seen += 1;
            for line in returns_in(&code, &test) {
                rep.error_at(
                    "portfolio.early-return",
                    Some(Location::new(rel.as_str(), Some(line))),
                    format!(
                        "{rel}:{line}: 試験 `{}` の中に `return` がある。 前提を欠いて抜けた試験は、\
                         通った試験と見分けられない。 前提が無ければ落とし、手で走らせるものは \
                         `#[ignore]` にする",
                        test.name
                    ),
                );
            }
        }
    }
    if seen == 0 {
        rep.error_code(
            "portfolio.no-test-source",
            "試験の関数が1件も見つからない。 走査の範囲を確かめる",
        );
    }
}

/// 試験の関数1つ。 `body` は `{` から `}` まで。
#[derive(Debug, PartialEq, Eq)]
struct TestFn<'a> {
    name: &'a str,
    body: std::ops::Range<usize>,
}

/// `code` は [`code_only`] を通したもの。
fn tests_in(code: &str) -> Vec<TestFn<'_>> {
    code.match_indices("#[")
        .filter_map(|(at, _)| {
            let (attribute, rest) = code[at + 2..].split_once(']')?;
            let path = attribute.split('(').next().unwrap_or_default().trim();
            if path != "test" && !path.ends_with("::test") {
                return None;
            }
            let after = code.len() - rest.len();
            let name_at = after + rest.find("fn ")? + 3;
            let name = code[name_at..]
                .split(|c: char| !(c.is_alphanumeric() || c == '_'))
                .next()?;
            let open = name_at + code[name_at..].find('{')?;
            Some(TestFn {
                name,
                body: open..closing_brace(code, open)?,
            })
        })
        .collect()
}

/// `open` にある `{` と組になる `}` の次の位置。
fn closing_brace(code: &str, open: usize) -> Option<usize> {
    let mut depth = 0usize;
    for (i, b) in code.as_bytes().iter().enumerate().skip(open) {
        match b {
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i + 1);
                }
            }
            _ => {}
        }
    }
    None
}

/// `test` の中で `return` を書いた行（1始まり）。
fn returns_in(code: &str, test: &TestFn<'_>) -> Vec<usize> {
    let is_word = |c: char| c.is_alphanumeric() || c == '_';
    code[test.body.clone()]
        .match_indices("return")
        .map(|(at, word)| (test.body.start + at, word.len()))
        .filter(|(at, len)| {
            !code[..*at].ends_with(is_word) && !code[at + len..].starts_with(is_word)
        })
        .map(|(at, _)| code[..at].matches('\n').count() + 1)
        .collect()
}

/// 文字列・文字・コメントの中身を空白にした、長さと改行が同じ本文。
///
/// 試験が文字列で持つ fixture の中の `}` や `return` を、構文と取り違えないため。
fn code_only(text: &str) -> String {
    let src = text.as_bytes();
    let mut out = src.to_vec();
    let mut i = 0;
    while i < src.len() {
        let end = match src[i] {
            b'/' if src.get(i + 1) == Some(&b'/') => line_end(src, i),
            b'/' if src.get(i + 1) == Some(&b'*') => block_comment_end(src, i),
            b'"' => string_end(src, i),
            b'r' if !is_ident(i.checked_sub(1).map(|p| src[p])) => match raw_string_end(src, i) {
                Some(end) => end,
                None => {
                    i += 1;
                    continue;
                }
            },
            // `br"…"` と `cr"…"` の `r` は、前の1字が識別子に見える。
            b'b' | b'c' if !is_ident(i.checked_sub(1).map(|p| src[p])) => {
                match raw_string_end(src, i + 1) {
                    Some(end) => end,
                    None => {
                        i += 1;
                        continue;
                    }
                }
            }
            b'\'' => match char_end(text, i) {
                Some(end) => end,
                // 寿命の名前。
                None => {
                    i += 1;
                    continue;
                }
            },
            _ => {
                i += 1;
                continue;
            }
        };
        for b in &mut out[i..end] {
            if *b != b'\n' {
                *b = b' ';
            }
        }
        i = end;
    }
    String::from_utf8(out).expect("字の途中では切らない")
}

fn is_ident(b: Option<u8>) -> bool {
    b.is_some_and(|b| b.is_ascii_alphanumeric() || b == b'_' || !b.is_ascii())
}

fn line_end(src: &[u8], from: usize) -> usize {
    src[from..]
        .iter()
        .position(|b| *b == b'\n')
        .map_or(src.len(), |n| from + n)
}

/// ブロックコメントは入れ子にできる。
fn block_comment_end(src: &[u8], from: usize) -> usize {
    let mut depth = 0usize;
    let mut i = from;
    while i < src.len() {
        match src.get(i..i + 2) {
            Some(b"/*") => {
                depth += 1;
                i += 2;
            }
            Some(b"*/") => {
                depth -= 1;
                i += 2;
                if depth == 0 {
                    return i;
                }
            }
            _ => i += 1,
        }
    }
    src.len()
}

fn string_end(src: &[u8], from: usize) -> usize {
    let mut i = from + 1;
    while i < src.len() {
        match src[i] {
            b'\\' => i += 2,
            b'"' => return i + 1,
            _ => i += 1,
        }
    }
    src.len()
}

/// `from` の `r` から始まる生の文字列の終わり。 `r#type` のような識別子なら `None`。
fn raw_string_end(src: &[u8], from: usize) -> Option<usize> {
    if src.get(from) != Some(&b'r') {
        return None;
    }
    let hashes = src[from + 1..].iter().take_while(|b| **b == b'#').count();
    let open = from + 1 + hashes;
    if src.get(open) != Some(&b'"') {
        return None;
    }
    let mut i = open + 1;
    while i < src.len() {
        if src[i] == b'"' && src[i + 1..].iter().take(hashes).all(|b| *b == b'#') {
            return Some((i + 1 + hashes).min(src.len()));
        }
        i += 1;
    }
    Some(src.len())
}

/// `from` の `'` から始まる文字の終わり。 寿命の名前なら `None`。
fn char_end(text: &str, from: usize) -> Option<usize> {
    let mut rest = text[from + 1..].char_indices();
    let (_, first) = rest.next()?;
    if first == '\\' {
        rest.next()?;
        let (n, _) = rest.find(|(_, c)| *c == '\'')?;
        return Some(from + 1 + n + 1);
    }
    let (n, next) = rest.next()?;
    (next == '\'').then_some(from + 1 + n + 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 見つけた `return` の（試験の名前、行）。
    fn found(text: &str) -> Vec<(String, usize)> {
        let code = code_only(text);
        assert_eq!(code.len(), text.len());
        tests_in(&code)
            .iter()
            .flat_map(|t| {
                returns_in(&code, t)
                    .into_iter()
                    .map(|line| (t.name.to_owned(), line))
            })
            .collect()
    }

    fn names(text: &str) -> Vec<String> {
        let code = code_only(text);
        tests_in(&code).iter().map(|t| t.name.to_owned()).collect()
    }

    #[test]
    fn 前提を欠いて抜ける試験を行ごとに拾う() {
        let text = "fn helper() { return; }\n\n#[test]\nfn 声を読む() {\n    let Some(x) = voice() else {\n        return;\n    };\n    assert!(x);\n}\n";
        assert_eq!(found(text), [("声を読む".to_owned(), 6)]);
        // 値を返して抜けるもの、`async` の試験、`#[ignore]` を挟むもの。
        let text = "#[tokio::test(flavor = \"current_thread\")]\n#[ignore = \"実機\"]\nasync fn a() -> Result<(), E> {\n    if no() { return Ok(()); }\n    Ok(())\n}\n";
        assert_eq!(found(text), [("a".to_owned(), 4)]);
    }

    #[test]
    fn 試験の外と_文字列とコメントの中の_return_は拾わない() {
        let text = "#[test]\nfn a() {\n    // return しない\n    let s = \"return; }\";\n    let r = r#\"\n}\n return \"x\" \"#;\n    let c = ['{', '\\'', '}'];\n    let returned = no_return::<'static>();\n}\n\nfn b() { return; }\n";
        assert_eq!(found(text), Vec::new());
        assert_eq!(names(text), ["a"]);
    }

    /// 文字列の中の閉じ括弧で試験の終わりを読み違えると、その後ろの `return` を見落とす。
    #[test]
    fn 文字列の中の括弧の後ろにある_return_も拾う() {
        let text = "#[test]\nfn a() {\n    let fsl = br#\"\n}\n\"#;\n    let q = '\"';\n    /* } /* } */ } */\n    return;\n}\n#[test]\nfn b() {}\n";
        assert_eq!(found(text), [("a".to_owned(), 8)]);
        assert_eq!(names(text), ["a", "b"]);
    }
}
