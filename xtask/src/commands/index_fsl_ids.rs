//! `cargo xtask index-fsl-ids`

use std::fs;
use std::path::Path;
use std::process::ExitCode;

use crate::diagnostic::Report;
use crate::knowledge::{UNREADABLE, id_policy};
use crate::repo::RepoView;

/// `fslc lint` に渡す ID 規約を、FSL の宣言から作り直す。
///
/// 付け直したあとは、FSL に ID を足すたびに要る。 古いままなら `check-meta` が落とす。
///
/// 読めないものがあれば書かない。 それが仕様なら、そこにある ID を規約から落とすことになる。
pub(crate) fn index_fsl_ids(root: &Path, mut rep: Report) -> ExitCode {
    if rep.diagnostics().iter().any(|d| d.code == UNREADABLE) {
        return rep.finish("index-fsl-ids");
    }
    match id_policy(&RepoView::working_tree(root)) {
        Some((path, text)) => match fs::write(root.join(&path), text) {
            Ok(()) => rep.note(format!("{path} を作り直した")),
            Err(e) => rep.error(format!("{path} を書けない: {e}")),
        },
        None => rep.error("付け直した FSL の ID が無い。 付け直す前は `fslc` の既定の規約を使う"),
    }
    rep.finish("index-fsl-ids")
}
