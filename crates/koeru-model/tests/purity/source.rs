//! 本体のソースの読み方。 各 crate の `tests/purity.rs` が `#[path]` で読む。

use std::path::Path;

/// 本体の行。 `#[cfg(test)] mod … { … }` の中だけを空行にする。 行の番号は変わらない。
/// 末尾の空行は返さない。
///
/// **試験の module で読むのをやめていた。** その後ろに書いた本体が、丸ごと素通りしていた。
///
/// `use std::{fs, io};` とまとめて書いた形は、`std::fs` を探しても当たらない。 1つずつの
/// 経路に開いて、その行の頭に足す。 **素通りしていた。**
pub(crate) fn product_lines(text: &str) -> impl Iterator<Item = String> {
    let mut lines: Vec<&str> = text.lines().collect();
    let mut at = 0;
    while at + 1 < lines.len() {
        let head = lines[at + 1];
        if lines[at].trim() == "#[cfg(test)]" && head.contains("mod ") && head.contains('{') {
            let end = at + 1 + module_end(&lines[at + 1..]);
            lines[at..=end].fill("");
            at = end;
        }
        at += 1;
    }
    let mut tree = None;
    let mut out: Vec<String> = lines
        .iter()
        .map(|line| {
            let code = line.split("//").next().unwrap_or_default();
            format!("{}{line}", opened(code, &mut tree))
        })
        .collect();
    while out.last().is_some_and(|line| line.trim().is_empty()) {
        out.pop();
    }
    out.into_iter()
}

/// `mod … {` から始まる行の、閉じる行まで。 閉じるのは同じ字下げの `}`。 rustfmt が
/// 揃えている。
fn module_end(lines: &[&str]) -> usize {
    let head = lines[0];
    if head.trim_end().ends_with('}') {
        return 0;
    }
    let close = format!("{}}}", &head[..head.len() - head.trim_start().len()]);
    lines
        .iter()
        .position(|line| *line == close)
        .unwrap_or_else(|| panic!("試験の module が閉じていない: {head}"))
}

/// 読みかけの `use`。
#[derive(Default)]
struct Tree {
    /// 開いている `{` の手前の経路。
    outer: Vec<String>,
    path: String,
}

/// この行で終わった経路。 まとめて書いていない `use` は、行そのものに出ているので返さない。
fn opened(code: &str, tree: &mut Option<Tree>) -> String {
    let mut out = String::new();
    let rest = if tree.is_some() {
        code
    } else {
        let head = code.trim_start();
        let Some(at) = head
            .find("use ")
            .filter(|at| *at == 0 || head.starts_with("pub"))
        else {
            return out;
        };
        *tree = Some(Tree::default());
        &head[at + "use ".len()..]
    };
    for c in rest.chars() {
        let Some(t) = tree.as_mut() else { break };
        if matches!(c, ',' | '}' | ';') {
            let path = std::mem::take(&mut t.path);
            if !t.outer.is_empty() && !path.is_empty() {
                out.push_str(&t.outer.concat());
                out.push_str(&path);
                out.push(' ');
            }
        }
        match c {
            '{' => t.outer.push(std::mem::take(&mut t.path)),
            '}' => drop(t.outer.pop()),
            ';' => *tree = None,
            ',' => {}
            c if c.is_whitespace() => {}
            c => t.path.push(c),
        }
    }
    out
}

/// `dir` の下の `.rs` を全部たどる。 読めなければ落とす。
pub(crate) fn walk(dir: &Path, f: &mut dyn FnMut(&Path, &str)) {
    let entries =
        std::fs::read_dir(dir).unwrap_or_else(|e| panic!("{} を読めない: {e}", dir.display()));
    for entry in entries {
        let path = entry
            .unwrap_or_else(|e| panic!("{} を読めない: {e}", dir.display()))
            .path();
        if path.is_dir() {
            walk(&path, f);
        } else if path.extension().is_some_and(|e| e == "rs") {
            let text = std::fs::read_to_string(&path)
                .unwrap_or_else(|e| panic!("{} を読めない: {e}", path.display()));
            f(&path, &text);
        }
    }
}
