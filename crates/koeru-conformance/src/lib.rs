//! KOERU の実装を、`meta/specs/` の仕様につなぐ（`DEC-3Q4MW2`）。
//!
//! 仕様1本につきモジュールを1つ持つ。 中身はどれも同じ組で、
//!
//! - アダプタ。 仕様の action を実装の呼び出しに、実装の状態を仕様の欄に写す
//! - 除いた場面の一覧（`exclusions`）
//! - 生成した仕様の公開面（`spec`）
//!
//! 生成した試験は `tests/<仕様>/suite.rs`、固定した到達例はその隣の `witnesses.json`。
//! 作り直すのは `generate.sh`。
//!
//! 仕様を足すときは、モジュールと `tests/<仕様>/` を置き、[`ALL`] と `generate.sh` に1行ずつ足す。

use std::io::{self, BufRead, Write};
use std::path::Path;

use fsl_testgen_rust::Spec;
use fsl_testgen_rust::drive::Exclusion;

use procedure::Procedure;

pub mod align_review;
pub mod procedure;
mod project;
pub mod project_lifecycle;
pub mod project_storage;
pub mod recording_input;

/// つないだ仕様1本。 `koeru-conformance` の `wire` と `drive` が使う。
#[derive(Debug)]
pub struct Conformance {
    /// 引数で指す名前。
    pub name: &'static str,
    /// 生成した公開面。
    pub spec: &'static Spec,
    /// 仕様の場所。 リポジトリの根からの相対。
    pub spec_path: &'static str,
    /// 除いた場面の記録の場所。 リポジトリの根からの相対。
    pub excluded_path: &'static str,
    /// `fslc drive` の計画の深さ。 `fslc` の既定は 4。
    pub depth: u8,
    pub exclusions: &'static [Exclusion],
    pub procedures: &'static [Procedure],
    /// `fslc drive` の相手方として応答する。 1つ目は作業場所。
    pub serve: fn(&Path, &mut dyn BufRead, &mut dyn Write) -> io::Result<()>,
}

/// つないだ仕様のすべて。
pub const ALL: &[Conformance] = &[
    align_review::CONFORMANCE,
    project_lifecycle::CONFORMANCE,
    project_storage::CONFORMANCE,
    recording_input::CONFORMANCE,
];

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::ALL;

    /// つないだのに `generate.sh` へ足し忘れると、仕様を変えても作り直し忘れが落ちない。
    #[test]
    fn every_connected_spec_is_regenerated() {
        let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("generate.sh");
        let script = std::fs::read_to_string(script).expect("generate.sh を読める");
        for c in ALL {
            assert!(
                script
                    .lines()
                    .any(|l| l.starts_with("generate ") && l.contains(c.spec_path)),
                "{} が generate.sh に無い",
                c.spec_path
            );
        }
    }

    /// 試験のための crate を、製品が引かない（`DEC-3Q4MW2`）。
    #[test]
    fn no_product_crate_depends_on_the_test_crates() {
        let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let mut seen = 0;
        for entry in std::fs::read_dir(crates).expect("crates/ を読める") {
            let dir = entry.expect("crates/ を読める").path();
            let Ok(manifest) = std::fs::read_to_string(dir.join("Cargo.toml")) else {
                continue;
            };
            let name = dir.file_name().unwrap_or_default().to_string_lossy();
            if name == "koeru-conformance" || name == "fsl-testgen-rust" {
                continue;
            }
            seen += 1;
            for test_only in ["koeru-conformance", "fsl-testgen-rust"] {
                assert!(
                    !manifest.contains(test_only),
                    "{name} が {test_only} を引いている"
                );
            }
        }
        assert!(seen > 0, "製品の crate が1つも見つからない");
    }
}
