//! 書き換えの入力と結果。

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use crate::knowledge::keeps_legacy_samples;
use crate::repo::{self, RepoView, SKIPPED_DIRS, nul_paths};

/// 追跡しているファイルの本文。
///
/// 追跡していないファイル（手元の設定や生成物）は書き換えない。 symlink は辿らない——辿ると
/// `CLAUDE.md` と `AGENTS.md` を二度書き換え、しかも symlink が実体のファイルに化ける。
pub(super) struct Tree {
    pub(super) root: PathBuf,
    /// 根からの相対パス（`/` 区切り）→ 本文。
    pub(super) files: BTreeMap<String, String>,
    /// UTF-8 として読めないもの。
    pub(super) binary: BTreeSet<String>,
}

impl Tree {
    pub(super) fn tracked(root: &Path) -> Result<Self, String> {
        let listing = repo::git(root, &["ls-files", "-s", "-z"])?;
        let mut files = BTreeMap::new();
        let mut binary = BTreeSet::new();
        for entry in nul_paths(&listing) {
            // `<mode> <oid> <stage>\t<path>`。
            let Some((meta, rel)) = entry.split_once('\t') else {
                return Err(format!("git ls-files の出力を読めない: {entry}"));
            };
            if !meta.ends_with(" 0") {
                return Err(format!("{rel} がマージの途中。 解決してからやり直す"));
            }
            // 120000 は symlink、160000 は submodule。
            if !meta.starts_with("100") {
                continue;
            }
            match std::fs::read(root.join(rel)) {
                Ok(bytes) => match String::from_utf8(bytes) {
                    Ok(text) => {
                        files.insert(rel.to_owned(), text);
                    }
                    Err(_) => {
                        binary.insert(rel.to_owned());
                    }
                },
                Err(e) => return Err(format!("{rel} を読めない: {e}")),
            }
        }
        Ok(Self {
            root: root.to_path_buf(),
            files,
            binary,
        })
    }

    pub(super) fn view(&self) -> RepoView {
        view_of(&self.root, &self.files)
    }
}

pub(super) fn view_of(root: &Path, files: &BTreeMap<String, String>) -> RepoView {
    RepoView::in_memory(root, files.clone())
}

/// 1つの段の結果。 ディスクにはまだ書いていない。
#[derive(Default)]
pub(super) struct Step {
    pub(super) files: BTreeMap<String, String>,
    /// 移したファイル。 元のパス → 先のパス。
    pub(super) moved: BTreeMap<String, String>,
    /// 知らせるだけのもの。
    pub(super) notes: Vec<String>,
    /// 機械では直せない場所。 1件でもあれば、この段は終わっていない。
    pub(super) todo: Vec<String>,
    /// この段を始められない理由。 1件でもあれば何も書かない。
    pub(super) blockers: Vec<String>,
}

impl Step {
    pub(super) fn unchanged(tree: &Tree) -> Self {
        Self {
            files: tree.files.clone(),
            ..Self::default()
        }
    }

    /// 生成物のうち、元の書き換えで古くなるものを知らせる。
    pub(super) fn note_generated(&mut self, tree: &Tree, is_stale: impl Fn(&str) -> bool) {
        for (rel, text) in &tree.files {
            if is_generated(rel) && is_stale(text) {
                self.notes.push(format!("{rel} は生成物。 元から作り直す"));
            }
        }
    }

    /// 仕様から作った試験（`DEC-PLT-066`）は、仕様の digest を持つ。 元の仕様の本文が変わるなら、
    /// ID を書き換えただけでは合わない。
    pub(super) fn note_conformance(&mut self, tree: &Tree) {
        let Some(script) = tree.files.get(CONFORMANCE) else {
            return;
        };
        let is_stale = tree.files.iter().any(|(rel, text)| {
            let to = self.moved.get(rel).unwrap_or(rel);
            rel.ends_with(".fsl") && script.contains(rel) && self.files.get(to) != Some(text)
        });
        if is_stale {
            self.notes.push(format!(
                "仕様から作った試験は生成物。 {CONFORMANCE} で作り直す"
            ));
        }
    }
}

/// 仕様から試験を作り直すスクリプト。 元にする仕様のパスを、この中に書いている。
const CONFORMANCE: &str = "crates/koeru-conformance/generate.sh";

/// 書き換えずに、元から作り直すファイルか。 `bindings.gen.ts` と、発表資料の `dist/` など。
pub(super) fn is_generated(rel: &str) -> bool {
    rel.ends_with(".gen.ts") || rel.split('/').any(|part| SKIPPED_DIRS.contains(&part))
}

/// 判断記録の索引。 判断の側から作り直す（`index-decisions`）。
pub(super) fn is_index(rel: &str) -> bool {
    crate::commands::DECISION_INDEXES.contains(&rel)
}

/// どの段でも手を付けないファイルか。
pub(super) fn is_left_alone(rel: &str) -> bool {
    is_generated(rel) || is_index(rel) || keeps_legacy_samples(rel)
}
