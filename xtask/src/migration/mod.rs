//! `cargo xtask migrate <expand|move|renumber|split> [--apply]`
//!
//! D08 の切り替え（`DEC-PLT-058`）を、検索置換ではなく機械の書き換えで行う（X06）。 段は PR と
//! 1対1で、どれも「追跡している本文の全部 → 新しい本文の全部」という関数になっている。
//!
//! - [`expand`] — c0。 略記を1件ずつの列挙にする
//! - [`relocate`] — b。 正本の置き場所を移す
//! - [`renumber`] — c1。 ID を付け直す
//! - [`split`] — c2。 技術要件を1件1ファイルに割る
//! - [`rewrite`] — ディスクへ書く transaction。 どこで失敗しても書く前へ戻す
//!
//! 書く前に、書いたあとの版をメモリに作り、`check-meta` の前の版との比較と、`check-references` と
//! 同じ判定を当てる。 新しい誤りが1件でも出れば書かない。 どの段も、やることが無ければ何も書かない
//! ので、2度走らせても結果は変わらない。
//!
//! 書き換えるファイルの集合は、`check-references` と同じ [`crate::knowledge::scanned_files`]。

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::process::ExitCode;

mod expand;
mod relocate;
mod renumber;
mod rewrite;
mod split;
mod tree;

#[cfg(test)]
mod tests;

use rewrite::Change;
use tree::{Step, Tree, view_of};

use crate::checks::{Version, check_references_in, check_transition};
use crate::commands::{decision_index, entropy};
use crate::diagnostic::{Report, Severity};
use crate::knowledge::{Renames, load_view};
use crate::repo;

const USAGE: &str = "使い方: cargo xtask migrate <expand|move|renumber|split> [--apply]
  expand    範囲と続き番号の略記を、1件ずつの列挙にする（c0）
  move      正本を meta/knowledge/ と meta/specs/ へ移す（b）
  renumber  ID を付け直し、一覧を meta/id-renames.toml に書く（c1）
  split     技術要件を1件1ファイルに割り、一覧を消す（c2）
  --apply を付けなければ書かない";

pub(crate) fn migrate(root: &Path, args: &[String], mut rep: Report) -> ExitCode {
    let mut stage = None;
    let mut write = false;
    for a in args {
        match a.as_str() {
            "--apply" => write = true,
            _ if stage.is_none() => stage = Some(a.as_str()),
            _ => stage = Some(""),
        }
    }
    let Some(stage @ ("expand" | "move" | "renumber" | "split")) = stage else {
        eprintln!("{USAGE}");
        return ExitCode::FAILURE;
    };
    // 途中で止まった木は読めない。 何が悪いかより先に、戻し方を言う。
    if rewrite::is_interrupted(root) {
        let mut rep = Report::default();
        rep.error(rewrite::RewriteError::Interrupted.to_string());
        return rep.finish("migrate");
    }
    if rep.has_errors() {
        rep.error("meta を読み切れないので、始めない");
        return rep.finish("migrate");
    }
    run(root, stage, write, &mut rep);
    rep.finish("migrate")
}

fn run(root: &Path, stage: &str, write: bool, rep: &mut Report) {
    if let Err(e) = check_clean(root) {
        if write {
            rep.error(e);
            return;
        }
        rep.note(format!("{e}（--apply は断る）"));
    }
    let tree = match Tree::tracked(root) {
        Ok(tree) => tree,
        Err(e) => {
            rep.error(e);
            return;
        }
    };
    let (mut step, renames) = match stage {
        "expand" => (expand::expand(&tree), None),
        "move" => (relocate::relocate(&tree), None),
        "renumber" => renumber::renumber(&tree, entropy),
        _ => (split::split(&tree), None),
    };
    if step.blockers.is_empty() {
        step.note_conformance(&tree);
        refresh_index(root, &mut step);
        let problems = verify(&tree, &step, renames.as_ref());
        step.blockers = problems;
    }
    for note in &step.notes {
        rep.note(note);
    }
    if !step.blockers.is_empty() {
        for b in &step.blockers {
            rep.error(b);
        }
        rep.note("何も書いていない");
        return;
    }

    let changes = changes(&tree, &step);
    if changes.is_empty() {
        rep.note("書き換えるものは無い");
    } else if write {
        match rewrite::apply(root, &changes) {
            Ok(()) => rep.note(format!("{} ファイルを書き換えた", changes.len())),
            Err(e) => {
                rep.error(e.to_string());
                return;
            }
        }
    } else {
        for line in listing(&changes, &step.moved) {
            rep.note(line);
        }
        rep.note(format!(
            "{} ファイルを書き換える。 まだ書いていない。 --apply で書く",
            changes.len()
        ));
        if stage == "renumber" {
            rep.note("新しい ID は乱数なので、走らせるたびに変わる。 書いたものが一覧に残る");
        }
    }
    for t in &step.todo {
        rep.error(t);
    }
}

/// 書かずに走らせたときに出す、変わるファイル。 移すものは、元と先を1行にする。
fn listing(changes: &[Change], moved: &BTreeMap<String, String>) -> Vec<String> {
    changes
        .iter()
        // 移す元は、移す先の行に出る。
        .filter(|c| c.after.is_some() || !moved.contains_key(&c.path))
        .map(|c| match (&c.from, &c.before, &c.after) {
            (Some(from), _, _) => format!("移す: {from} → {}", c.path),
            (None, None, _) => format!("作る: {}", c.path),
            (None, _, None) => format!("消す: {}", c.path),
            _ => format!("直す: {}", c.path),
        })
        .collect()
}

/// 追跡していないものも含めて、未コミットの変更が無いこと。 途中で止まっても git で戻せるように。
fn check_clean(root: &Path) -> Result<(), String> {
    // `status.showUntrackedFiles=no` の手元では、指定しないと未追跡が出ない。 戻し方の
    // `git clean -fd` はそれを消す。
    let status = repo::git(root, &["status", "--porcelain", "--untracked-files=all"])?;
    match status.lines().count() {
        0 => Ok(()),
        n => Err(format!(
            "未コミットの変更が {n} 件ある。 コミットするか退けてからやり直す"
        )),
    }
}

/// 判断記録の索引を、書き換えたあとの判断から作り直す。 索引を持たない木には足さない。
fn refresh_index(root: &Path, step: &mut Step) {
    let entries = load_view(&view_of(root, &step.files), &mut Report::default());
    if let Some(index) = decision_index(root, &entries)
        && let Some(text) = step.files.get_mut(&index.path)
    {
        *text = index.text;
    }
}

/// 書いたあとの版にだけある誤り。
fn verify(tree: &Tree, step: &Step, renames: Option<&Renames>) -> Vec<String> {
    let (before, after) = (tree.view(), view_of(&tree.root, &step.files));
    let (old, new) = (Version::load(&before), Version::load(&after));
    let mut rep = Report::default();
    check_transition(&old, &new, renames, &BTreeSet::new(), &mut rep);
    // 並行する枝に一覧を置いて走らせると、その枝にはまだ無い ID の対も載っている。
    let reused = tree.files.contains_key(repo::RENAMES_PATH);
    let mut problems: Vec<String> = errors(&rep)
        .filter(|(code, _)| !(reused && *code == "meta.renames-invalid"))
        .map(|(_, message)| message)
        .collect();

    let standing = |v: &Version<'_>, view: &repo::RepoView| -> BTreeSet<String> {
        let mut rep = Report::default();
        check_references_in(view, v.entries(), &mut rep);
        errors(&rep)
            .map(|(_, message)| message)
            .chain(v.problems().iter().cloned())
            .collect()
    };
    let known = standing(&old, &before);
    problems.extend(standing(&new, &after).difference(&known).cloned());
    problems
}

fn errors(rep: &Report) -> impl Iterator<Item = (&'static str, String)> + '_ {
    rep.diagnostics()
        .iter()
        .filter(|d| d.severity == Severity::Error)
        .map(|d| (d.code, d.message.clone()))
}

fn changes(tree: &Tree, step: &Step) -> Vec<Change> {
    let origins: BTreeMap<&String, &String> =
        step.moved.iter().map(|(from, to)| (to, from)).collect();
    let paths: BTreeSet<&String> = tree.files.keys().chain(step.files.keys()).collect();
    paths
        .into_iter()
        .filter(|path| tree.files.get(*path) != step.files.get(*path))
        .map(|path| Change {
            path: path.clone(),
            before: tree.files.get(path).cloned(),
            after: step.files.get(path).cloned(),
            from: origins
                .get(path)
                .filter(|from| **from != path)
                .map(|from| (*from).clone()),
        })
        .collect()
}
