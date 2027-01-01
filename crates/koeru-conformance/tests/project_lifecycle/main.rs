//! `project-lifecycle.fsl` から生成した試験を、KOERU の実装で走らせる。
//!
//! 同じアダプタを `fslc drive` にも載せる（`koeru-conformance drive project-lifecycle`）。

mod suite;

use std::path::Path;

use koeru_conformance::project_lifecycle::ProjectLifecycle;

fn work() -> &'static Path {
    Path::new(env!("CARGO_TARGET_TMPDIR"))
}

fn connect() -> ProjectLifecycle {
    ProjectLifecycle::new(work())
}
