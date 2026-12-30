//! 付け直しが書き換える集合と、`check-references` が見る集合の一致。
//!
//! コマンドとして通したときの振る舞いは `xtask/tests/commands.rs` が見る。
//! fixture の ID は小文字で書いて大文字に直す（[`up`]）。 原文に大文字で書くと、この試験自身が
//! `check-references` に拾われる。

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::PathBuf;

use super::renumber::renumber;
use super::tree::Tree;
use crate::knowledge::{ScanScope, scanned_files};
use crate::repo::RepoView;

fn up(s: &str) -> String {
    s.to_ascii_uppercase()
}

/// 付け直しが書き換えるはずのファイル。 実装の一覧から作らずに書く。
const REWRITTEN: &[&str] = &[
    ".github/ci.yml",
    ".gitignore",
    "a/b.rs",
    "a/ci.yaml",
    "a/data.json",
    "a/list.tsv",
    "a/page.html",
    "a/run.ps1",
    "a/run.sh",
    "a/shim.cc",
    "a/shim.h",
    "a/style.css",
    "a/up.sql",
    "a/view.ts",
    "a/view.tsx",
    "docs/note.md",
    "flake.nix",
    "meta/profiles/p.toml",
    "meta/specs/a.fsl",
    "meta/specs/shared.graphql",
];

/// 古い ID を持っていても書き換えないファイル。
const LEFT: &[&str] = &[
    "a/bindings.gen.ts",
    "docs/reports/design-system/implementation-plan.md",
    "talks/decks/a/dist/a.html",
];

const DECISION: &str = "meta/knowledge/decisions/";

fn fixture() -> BTreeMap<String, String> {
    let line = up("dec-fix-001") + " を参照\n";
    let mut files: BTreeMap<String, String> = REWRITTEN
        .iter()
        .chain(LEFT)
        .map(|rel| ((*rel).to_owned(), line.clone()))
        .collect();
    files.insert(
        format!("{DECISION}{}.toml", up("dec-fix-001")),
        format!("schema = 'decision'\nid = '{}'\n", up("dec-fix-001")),
    );
    files.insert(
        "meta/profiles/p.toml".to_owned(),
        format!("schema = 'profile'\n# {line}"),
    );
    files
}

fn tree(files: BTreeMap<String, String>) -> Tree {
    Tree {
        root: PathBuf::from("/fixture"),
        files,
        binary: BTreeSet::new(),
    }
}

/// 1つ外すと、その種類のファイルに残った古い ID を、書き換えも検査もしなくなる。
#[test]
fn 付け直しが書き換える集合は_check_references_が見る集合と同じ() {
    let files = fixture();
    let root = std::env::temp_dir()
        .join("xtask-migration-tests")
        .join(format!("scope-{}", std::process::id()));
    if root.exists() {
        fs::remove_dir_all(&root).expect("前の実行の一時ディレクトリを消せる");
    }
    for (rel, text) in &files {
        let path = root.join(rel);
        fs::create_dir_all(path.parent().expect("親がある")).expect("親を作れる");
        fs::write(path, text).expect("書ける");
    }
    #[cfg(unix)]
    std::os::unix::fs::symlink("docs/note.md", root.join("LINK.md")).expect("張れる");

    let checked: BTreeSet<String> = scanned_files(&RepoView::working_tree(&root), ScanScope::All)
        .into_iter()
        // 例示の文書は、見るが落とさない。 書き換えもしない。
        .filter(|rel| !LEFT.contains(&rel.as_str()))
        .collect();

    let (step, map) = renumber(&tree(files.clone()), || 0x0123_4567);
    assert!(step.blockers.is_empty(), "{:?}", step.blockers);
    let new = map
        .expect("一覧がある")
        .follow(&up("dec-fix-001"))
        .to_owned();
    let rewritten: BTreeSet<String> = files
        .iter()
        .map(|(rel, before)| {
            let to = step.moved.get(rel).unwrap_or(rel);
            (rel, before, &step.files[to])
        })
        .filter(|(_, before, after)| before != after)
        .map(|(rel, _, after)| {
            assert!(
                after.contains(&new) && !after.contains(&up("dec-fix-001")),
                "{rel}"
            );
            rel.clone()
        })
        .collect();
    assert_eq!(rewritten, checked);
    let want: BTreeSet<String> = REWRITTEN
        .iter()
        .map(|rel| (*rel).to_owned())
        .chain([format!("{DECISION}{}.toml", up("dec-fix-001"))])
        .collect();
    assert_eq!(rewritten, want);
    // 生成物は、作り直すように言う。
    for rel in ["a/bindings.gen.ts", "talks/decks/a/dist/a.html"] {
        assert!(
            step.notes
                .iter()
                .any(|n| n.starts_with(&format!("{rel} は生成物"))),
            "{:?}",
            step.notes
        );
    }
}

/// どちらも見ない種類のファイルに ID があれば、黙って残さずに止まる。
#[test]
fn 書き換え方の分からないファイルに_id_があれば始めない() {
    let mut files = fixture();
    files.insert("Makefile".to_owned(), format!("# {}\n", up("dec-fix-001")));
    let (step, map) = renumber(&tree(files), || 0x0123_4567);
    assert!(map.is_none());
    assert_eq!(step.blockers.len(), 1, "{:?}", step.blockers);
    assert!(step.blockers[0].starts_with("Makefile は"));
}
