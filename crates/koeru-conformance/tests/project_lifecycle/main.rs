//! `project-lifecycle.fsl` から生成した試験を、KOERU の実装で走らせる。
//!
//! 同じアダプタを `fslc drive` にも載せる（`koeru-conformance drive project-lifecycle`）。

mod suite;

use std::path::Path;

use fsl_testgen_rust::{Adapter, Object, Outcome};
use koeru_conformance::project_lifecycle::{ProjectLifecycle, exclusions};

fn connect() -> ProjectLifecycle {
    ProjectLifecycle::new(Path::new(env!("CARGO_TARGET_TMPDIR")))
}

/// 除いてある手順が、いまもその手で断られる。 断られなくなったら、一覧から消す。
#[test]
fn the_refusal_after_a_part_file_still_happens() {
    let known = exclusions::REFUSED_AFTER_PART_FILE;
    let mut adapter = connect().leaving_part_file();
    adapter.reset().expect("初期状態にできる");
    let mut step = |(action, item): (&str, Option<u64>)| {
        let params = Object::from_iter(item.map(|i| ("i".to_owned(), i.into())));
        adapter.step(action, &params).expect("答えが出る")
    };
    for call in known.setup {
        assert_eq!(step(*call), Outcome::Accepted, "{call:?}");
    }
    assert!(
        matches!(step(known.refused), Outcome::Rejected(_)),
        "{} は直っている。 一覧から消す",
        known.id
    );
}
