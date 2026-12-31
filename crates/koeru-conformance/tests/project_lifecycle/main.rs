//! `project-lifecycle.fsl` から生成した試験を、KOERU の実装で走らせる。
//!
//! 同じアダプタを `fslc drive` にも載せる（`koeru-conformance drive project-lifecycle`）。

mod suite;

use std::path::Path;

use koeru_conformance::procedure::Side;
use koeru_conformance::project_lifecycle::ProjectLifecycle;
use koeru_conformance::project_lifecycle::exclusions::PROCEDURES;

fn work() -> &'static Path {
    Path::new(env!("CARGO_TARGET_TMPDIR"))
}

fn connect() -> ProjectLifecycle {
    ProjectLifecycle::new(work())
}

/// 除いてある手順は、いまも最後の手で仕様と違う答えになる。 仕様の側の答えは、
/// `koeru-conformance drive` が `fslc replay` で確かめる。
#[test]
fn the_excluded_procedures_still_drift() {
    for procedure in PROCEDURES {
        let ran = procedure.run(work()).expect("答えが出る");
        assert_eq!(
            ran.accepted,
            procedure.accepted_by == Side::Implementation,
            "{} は直っている。 一覧から消す",
            procedure.id
        );
    }
}
