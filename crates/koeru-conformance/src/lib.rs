//! KOERU の実装を、`meta/specs/` の仕様につなぐ（`DEC-PLT-066`）。
//!
//! 仕様1本につきモジュールを1つ持つ。 中身はどれも同じ組で、
//!
//! - アダプタ。 仕様の action を実装の呼び出しに、実装の状態を仕様の欄に写す
//! - 除いた場面の一覧（`exclusions`）
//! - 生成した仕様の公開面（`spec`）
//!
//! 生成した試験は `tests/<仕様>/suite.rs`、固定した到達例はその隣の `witnesses.json`。
//! 作り直すのは `generate.sh`。

pub mod project_lifecycle;

#[cfg(test)]
mod tests {
    use std::path::Path;

    /// 試験のための crate を、製品が引かない（`DEC-PLT-066`）。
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
