//! 複製を捨ててよい場所へ戻し、この版のアプリと同じ口で全部の音源を開く。
//!
//! `tests/library_rehearsal.rs` も同じファイルを読む。 `Studio` を使うので、`Studio` を消すときは
//! （T16）、その時点で音源を開く口へ移すか、切り替えが済んでいれば試験ごと消す。

use std::path::{Path, PathBuf};

use koeru_app_lib::Studio;
use koeru_runtime::backup::{self, BackupError, Counts};
use uuid::Uuid;

/// 開く前と後。
#[derive(Debug)]
pub(crate) struct Rehearsal {
    pub(crate) before: Counts,
    pub(crate) after: Counts,
    pub(crate) opened: usize,
}

impl Rehearsal {
    /// 全部開けて、テイクが減りも変わりもしていない。
    pub(crate) const fn passed(&self) -> bool {
        self.opened == self.before.projects
            && self.after.takes == self.before.takes
            && self.after.missing_takes == self.before.missing_takes
            && self.after.altered_takes == self.before.altered_takes
    }
}

/// 試す。 複製は変えない。
pub(crate) fn rehearse(backup: &Path) -> Result<Rehearsal, BackupError> {
    let place = Disposable::new()?;
    let library = place.0.join("library");
    let before = backup::restore(backup, &library, &mut |_| {})?.counts;
    let opened = open_all(&library);
    let after = backup::examine(&library)?;
    Ok(Rehearsal {
        before,
        after,
        opened,
    })
}

/// 開けた音源の数。
fn open_all(library: &Path) -> usize {
    let (mut studio, entries) = match Studio::open(library.to_path_buf())
        .and_then(|studio| studio.library().map(|entries| (studio, entries)))
    {
        Ok(found) => found,
        Err(e) => {
            tracing::error!(code = e.code, "一覧を出せない");
            return 0;
        }
    };
    let mut opened = 0;
    for entry in entries {
        match studio.open_project(entry.id) {
            Ok(()) => opened += 1,
            Err(e) => tracing::error!(code = e.code, "開けない音源がある"),
        }
    }
    opened
}

/// 終われば消す置き場所。
struct Disposable(PathBuf);

impl Disposable {
    fn new() -> std::io::Result<Self> {
        let path = std::env::temp_dir().join(format!("koeru-rehearse-{}", Uuid::new_v4()));
        std::fs::create_dir(&path)?;
        Ok(Self(path))
    }
}

impl Drop for Disposable {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
