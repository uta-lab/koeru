//! 切り替えの前に複製を試す手（`examples/library_backup` の `rehearse`）が、開けるものを通し、
//! 開けないものを通さない（T16）。
//!
//! `Studio::open` は MFA のモデルを読むので、書いていない OS 向けの組み立てでは外す
//! （`tests/project_lifecycle.rs` と同じ）。

#![cfg(all(target_os = "macos", not(koeru_force_unsupported_backend)))]

use std::path::PathBuf;

use koeru_app_lib::Studio;
use koeru_failure::Failure as _;
use koeru_runtime::backup::{self, Counts};

#[path = "../examples/library_backup/rehearse.rs"]
mod rehearse;

use rehearse::{Rehearsal, rehearse};

/// 音源が2つあるライブラリと、その複製。
struct Desk(PathBuf);

impl Desk {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!("koeru-rehearsal-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&root).expect("作れる");
        let desk = Self(root);
        let mut studio = Studio::open(desk.library()).expect("ライブラリを開ける");
        for name in ["1つ目", "2つ目"] {
            studio.create_project(name).expect("音源を作れる");
        }
        desk
    }

    fn library(&self) -> PathBuf {
        self.0.join("library")
    }

    fn take(&self, name: &str) -> PathBuf {
        let to = self.0.join(name);
        backup::take(&self.library(), &to, &mut |_| {}).expect("複製を取れる");
        to
    }
}

impl Drop for Desk {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn 全部開けるときだけ通し_複製は変えない() {
    let desk = Desk::new();
    let sound = desk.take("sound");
    let found = rehearse(&sound).expect("試せる");
    assert_eq!((found.before.projects, found.opened), (2, 2));
    assert!(found.passed(), "{found:?}");
    backup::check(&sound).expect("複製は変わらない");

    // 複製は取れても、開けない音源。
    let broken = std::fs::read_dir(desk.library())
        .expect("読める")
        .filter_map(|entry| Some(entry.ok()?.path().join("manifest.toml")))
        .find(|manifest| manifest.is_file())
        .expect("音源があること");
    std::fs::write(broken, "読めない").expect("書ける");
    let found = rehearse(&desk.take("broken")).expect("試せる");
    assert!(found.opened < 2);
    assert!(!found.passed(), "{found:?}");

    // 全部開けても、開いたらテイクが減っていた。
    let counts = |takes| Counts {
        projects: 1,
        takes,
        ..Counts::default()
    };
    let lost = Rehearsal {
        before: counts(2),
        after: counts(1),
        opened: 1,
    };
    assert!(!lost.passed());

    std::fs::remove_file(sound.join("receipt.json")).expect("消せる");
    let refused = rehearse(&sound).expect_err("取り終えていない複製は試さない");
    assert_eq!(refused.code(), "backup.not_a_backup");
}
