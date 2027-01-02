//! ID を引いている製品のコードを拾う（`DEC-GR0QPN` の写し方の7）。
//!
//! 引用は、満たしていることの証明ではない。 「まだ満たしていない」と書くための引用も数に入る。

use std::collections::{BTreeMap, BTreeSet};

use super::refs::{IdForms, id_tokens, scanned_files};
use crate::repo::RepoView;

/// 製品のコードの置き場所。 `xtask` と `talks` は要件を例として引くので、数えない。
const CODE_ROOT: &str = "crates";

/// 試験の組み立てでしか成り立たない cfg。 `test-hooks` は、試験へ口を開けるためだけの feature。
const TEST_CFGS: &[&str] = &["test", "feature = \"test-hooks\""];

/// 製品のコードにある引用。
#[derive(Debug, Default)]
pub(crate) struct CodeCitations {
    files: BTreeMap<String, BTreeSet<String>>,
    /// 読めなかったファイルとディレクトリ、その理由。 空でなければ、引用は欠けている。
    pub(crate) unreadable: Vec<String>,
}

impl CodeCitations {
    /// 見るファイルは `check-references` と同じ集合（[`scanned_files`]）から選ぶ。 自前で走査すると、
    /// 片方の範囲だけが動いたときに気づけない。 実体の無い ID も拾う——落とすのは `check-references`。
    pub(crate) fn scan(view: &RepoView, forms: IdForms) -> Self {
        let rels: Vec<String> = scanned_files(view, forms.into())
            .into_iter()
            .filter(|rel| is_product_code(rel))
            .collect();
        let mut out = Self {
            files: BTreeMap::new(),
            unreadable: view.unreadable_dirs(CODE_ROOT),
        };
        let mut cited: Vec<(&String, Vec<String>)> = Vec::new();
        let mut test_modules: Vec<String> = Vec::new();
        for (rel, text) in rels.iter().zip(view.read_many(&rels)) {
            let text = match text {
                Ok(Some(text)) => text,
                Ok(None) => {
                    out.unreadable.push(format!("{rel}: 一覧にあるのに無い"));
                    continue;
                }
                Err(e) => {
                    out.unreadable.push(format!("{rel}: {e}"));
                    continue;
                }
            };
            let lines = if rel.ends_with(".rs") {
                let (lines, modules) = product_lines(&text);
                test_modules.extend(modules.iter().map(|name| module_path(rel, name)));
                lines
            } else {
                text.lines().collect()
            };
            let ids = lines.iter().flat_map(|l| id_tokens(l, forms)).collect();
            cited.push((rel, ids));
        }
        for (rel, ids) in cited {
            if test_modules.iter().any(|m| is_in_module(rel, m)) {
                continue;
            }
            for id in ids {
                out.files.entry(id).or_default().insert(rel.clone());
            }
        }
        out
    }

    /// `id` を引いているファイル（根からの相対）。 重複なし、昇順。
    pub(crate) fn files(&self, id: &str) -> impl Iterator<Item = &String> {
        self.files.get(id).into_iter().flatten()
    }
}

/// 拡張子と置き場所で選ぶ。 設定（`toml` など）の引用は、依存や道具を選んだ理由で、実装ではない。
fn is_product_code(rel: &str) -> bool {
    let mut dirs: Vec<&str> = rel.split('/').collect();
    let name = dirs.pop().unwrap_or_default();
    let placed = match name.rsplit_once('.').map(|(_, ext)| ext) {
        // `src/` の外にあるのは、組み立ての道具（`build.rs`、`vite.config.ts`、`.storybook/`）と試験。
        Some("rs" | "ts" | "tsx" | "css") => dirs.contains(&"src"),
        Some("sql" | "cc" | "h") => true,
        _ => false,
    };
    let is_test = dirs.contains(&"tests")
        || [".story.", ".mock.", ".test."]
            .iter()
            .any(|mark| name.contains(mark));
    dirs.first() == Some(&CODE_ROOT) && placed && !is_test
}

/// `rel` の中の `mod name;` が指す module の場所（拡張子なし）。
fn module_path(rel: &str, name: &str) -> String {
    let stem = rel.strip_suffix(".rs").unwrap_or(rel);
    let base = ["/lib", "/main", "/mod"]
        .iter()
        .find_map(|root| stem.strip_suffix(root))
        .unwrap_or(stem);
    format!("{base}/{name}")
}

fn is_in_module(rel: &str, module: &str) -> bool {
    rel.strip_prefix(module)
        .is_some_and(|rest| rest == ".rs" || rest.starts_with('/'))
}

/// 試験だけの項目（`#[cfg(test)] mod tests { … }` など）を除いた行と、そこで宣言した
/// 別ファイルの module（`#[cfg(test)] mod x;`）の名前。
///
/// 構文は読まず、`rustfmt` が揃える字下げで項目の終わりを決める。 試験の後ろに本体が続く
/// ファイルがあるので、ファイルの終わりまでは捨てない。
///
/// 次は読み違える。 複数行の文字列かブロックコメントの中で、行頭に来た `}`（そこで終わる）。
/// 複数行に分けた `#[cfg(…)]`、属性と同じ行に書いた項目、ファイル先頭の `#![cfg(test)]`
/// （除かない）。
fn product_lines(text: &str) -> (Vec<&str>, Vec<&str>) {
    let mut out: Vec<&str> = Vec::new();
    let mut modules = Vec::new();
    let mut lines = text.lines().peekable();
    while let Some(line) = lines.next() {
        let attribute = line.trim_start();
        if !is_test_cfg(without_comment(attribute)) {
            out.push(line);
            continue;
        }
        let indent = &line[..line.len() - attribute.len()];
        // 属性より前に書いた説明とほかの属性も、同じ項目のもの。
        while out
            .last()
            .and_then(|l| l.strip_prefix(indent))
            .is_some_and(|l| l.starts_with("#[") || (l.starts_with("//") && !l.starts_with("//!")))
        {
            out.pop();
        }
        // 括弧を開いているあいだは、閉じる行でしか終わらない。 複数行の文字列の中身が行頭に来る。
        let mut opened = false;
        // 開いていないのに字下げが浅くなったら、`;` の無い末尾の式が終わっている。
        while let Some(line) = lines.next_if(|l| opened || l.starts_with(indent)) {
            let line = without_comment(line);
            let own = line
                .strip_prefix(indent)
                .filter(|l| !l.starts_with([' ', '\t']) && !l.starts_with("//"));
            let ends = if opened {
                own.is_some_and(closes_item)
            } else {
                line.ends_with(';') || own.is_some_and(|l| l.ends_with(['}', ',']))
            };
            if ends {
                modules.extend(own.and_then(declared_module));
                break;
            }
            if let Some(own) = own.filter(|l| !l.starts_with("#[")) {
                // 閉じ括弧と `?` だけの行は、`;` の無い式の終わりかもしれない。 式は字下げの中に
                // しか無い。 行頭の `]` は、文字列に書いた TOML や JSON の配列の終わりに多い。
                let closed =
                    !indent.is_empty() && own.trim_matches([')', ']', '}', '?']).is_empty();
                opened = own.ends_with(['{', '(', '[']) || (opened && !closed);
            }
        }
    }
    (out, modules)
}

/// 開いた括弧を閉じて、項目を終える行か。 `}"#;` のような文字列の終わりは、閉じていない `"` を持つ。
fn closes_item(line: &str) -> bool {
    line.starts_with(['}', ')', ']']) && line.ends_with(['}', ';', ',']) && closes_strings(line)
}

/// 行末のコメントを除く。 文字列の中の `//` は残す。
fn without_comment(line: &str) -> &str {
    line.match_indices(" //")
        .map(|(at, _)| &line[..at])
        .find(|code| closes_strings(code))
        .unwrap_or(line)
        .trim_end()
}

fn closes_strings(code: &str) -> bool {
    code.matches('"').count().is_multiple_of(2)
}

/// `mod x;` の `x`。
fn declared_module(line: &str) -> Option<&str> {
    let (before, name) = line.strip_suffix(';')?.rsplit_once(' ')?;
    (before == "mod" || before.ends_with(" mod")).then_some(name)
}

fn is_test_cfg(attribute: &str) -> bool {
    attribute
        .strip_prefix("#[cfg(")
        .and_then(|rest| rest.strip_suffix(")]"))
        .is_some_and(needs_test)
}

/// 試験の組み立てでしか成り立たない条件か。
fn needs_test(predicate: &str) -> bool {
    let predicate = predicate.trim();
    let inside = |name: &str| {
        predicate
            .strip_prefix(name)?
            .strip_prefix('(')?
            .strip_suffix(')')
    };
    if let Some(list) = inside("all") {
        arguments(list).any(needs_test)
    } else if let Some(list) = inside("any") {
        arguments(list).all(needs_test)
    } else {
        TEST_CFGS.contains(&predicate)
    }
}

/// いちばん外側のカンマで切る。
fn arguments(list: &str) -> impl Iterator<Item = &str> {
    let mut depth = 0usize;
    list.split(move |c| {
        match c {
            '(' => depth += 1,
            ')' => depth = depth.saturating_sub(1),
            _ => {}
        }
        c == ',' && depth == 0
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 残った行を、`|` でつなぐ。
    fn kept(text: &str) -> String {
        product_lines(text).0.join("|")
    }

    #[test]
    fn 試験でしか成り立たない_cfg_を位置によらず見分ける() {
        for yes in [
            "#[cfg(test)]",
            "#[cfg(all(test, loom))]",
            "#[cfg(all(loom, test))]",
            "#[cfg(all(unix, all(loom, test)))]",
            "#[cfg(any(test, feature = \"test-hooks\"))]",
        ] {
            assert!(is_test_cfg(yes), "{yes}");
        }
        for no in [
            "#[cfg(not(test))]",
            "#[cfg(not(all(loom, test)))]",
            "#[cfg(all(unix, not(any(loom, test, windows))))]",
            "#[cfg(any(test, unix))]",
            "#[cfg(target_os = \"macos\")]",
            "#[cfg_attr(test, derive(Debug))]",
            "#[test]",
        ] {
            assert!(!is_test_cfg(no), "{no}");
        }
    }

    #[test]
    fn 試験だけの項目の後ろに続く本体を残す() {
        for item in [
            "#[cfg(test)]\nuse a::{\n    b,\n    c,\n};",
            "#[cfg(test)]\nuse a::b;",
            "#[cfg(test)]\nmod tests;",
            "#[cfg(test)]\nconst A: &str =\n    \"a\";",
            "#[cfg(test)]\n#[allow(\n    dead_code,\n    reason = \"r\"\n)]\nfn a() {\n    b();\n}",
            "#[cfg(test)]\nfn a<T>(\n    t: T,\n) -> T\nwhere\n    T: Copy,\n{\n    t\n}",
            "/// 説明\n#[derive(Debug)]\n#[cfg(test)]\n// 説明\nstruct A {\n    b: u8,\n}",
            "#[cfg(test)]\n#[allow(\n    unused_imports,\n    reason = \"r\"\n)]\nuse a::b;",
            "#[cfg(test)]\nlet a = b(|| {\n    c\n})?;",
            "#[cfg(test)]\nuse a::b; // 説明",
            "#[cfg(test)] // 説明\nuse a::b;",
            "#[cfg(test)]\nmod a {\n    fn b() {}\n} // mod a",
            "#[cfg(test)]\nconst A: &str = \"b // c\";",
        ] {
            assert_eq!(
                kept(&format!("before\n\n{item}\nafter")),
                "before||after",
                "{item}"
            );
        }
        // module の説明は、後ろの項目のものではない。
        assert_eq!(
            kept("//! 説明\n#[cfg(test)]\nmod a;\nafter"),
            "//! 説明|after"
        );
    }

    /// 複数行の文字列の中身と終わりは、字下げに関わらず行頭に来る。
    #[test]
    fn 試験の中の複数行の文字列を項目の終わりと読まない() {
        for string in [
            "r#\"\na;\n\"#",
            "r#\"{\n  \"a\": 1\n}\"#",
            "\"\nb,\n\"",
            "\"\na = [\n  1,\n]\n\"",
        ] {
            let text = format!(
                "#[cfg(test)]\nmod tests {{\n    const A: &str = {string};\n\n    fn b() {{}}\n}}\nafter"
            );
            assert_eq!(kept(&text), "after", "{string}");
        }
    }

    #[test]
    fn セミコロンの無い末尾の式の後ろに続く本体を残す() {
        for tail in [
            "// 説明\n    b.with(|p| *p)",
            "b(\n        c,\n    )",
            "b(|c| {\n        c\n    })",
            "b(|c| {\n        c\n    })?",
            "[\n        b,\n    ]",
            "b([\n        c,\n    ])",
        ] {
            let text = format!(
                "fn a() {{\n    #[cfg(not(test))]\n    b();\n    #[cfg(test)]\n    {tail}\n}}\nafter"
            );
            assert_eq!(
                kept(&text),
                "fn a() {|    #[cfg(not(test))]|    b();|}|after",
                "{tail}"
            );
        }
    }

    #[test]
    fn 字下げした試験だけの項目も除く() {
        let text = "impl A {\n    fn a() {}\n\n    #[cfg(test)]\n    fn b() {\n        c();\n    }\n\n    fn d() {}\n}\n\
                    enum E {\n    #[cfg(any(test, feature = \"test-hooks\"))]\n    F(G),\n    H,\n}";
        assert_eq!(
            kept(text),
            "impl A {|    fn a() {}|||    fn d() {}|}|enum E {|    H,|}"
        );
    }

    #[test]
    fn 試験だけの_module_のファイルを宣言から決める() {
        let (_, modules) = product_lines("#[cfg(test)]\npub(crate) mod guard;\nmod body;\n");
        assert_eq!(modules, ["guard"]);
        for (at, want) in [
            ("crates/x/src/lib.rs", "crates/x/src/guard"),
            ("crates/x/src/a/mod.rs", "crates/x/src/a/guard"),
            ("crates/x/src/a.rs", "crates/x/src/a/guard"),
        ] {
            assert_eq!(module_path(at, "guard"), want);
        }
        assert!(is_in_module("a/guard.rs", "a/guard"));
        assert!(is_in_module("a/guard/b.rs", "a/guard"));
        assert!(!is_in_module("a/guarded.rs", "a/guard"));
    }

    #[test]
    fn 製品のコードを置き場所と名前で選ぶ() {
        for yes in [
            "crates/x/src/a.rs",
            "crates/x/ui/src/a.ts",
            "crates/x/ui/src/a.tsx",
            "crates/x/ui/src/a.css",
            "crates/x/migrations/1/up.sql",
            "crates/x/shim/a.cc",
            "crates/x/shim/a.h",
        ] {
            assert!(is_product_code(yes), "{yes}");
        }
        for no in [
            "crates/x/build.rs",
            "crates/x/ui/vite.config.ts",
            "crates/x/ui/.storybook/preview.tsx",
            "crates/x/ui/scripts/a.ts",
            "crates/x/tests/a.rs",
            "crates/x/tests/data/a.sql",
            "crates/x/ui/src/a.story.tsx",
            "crates/x/ui/src/a.mock.ts",
            "crates/x/ui/src/a.test.ts",
            "crates/x/src/a.toml",
            "crates/x/README.md",
            "xtask/src/a.rs",
        ] {
            assert!(!is_product_code(no), "{no}");
        }
    }
}
