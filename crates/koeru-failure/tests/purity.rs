//! `koeru-failure` が tracing だけを引くことを確かめる（`DEC-PN82FW`）。
//!
//! どの crate もここを引く。 1つ足すと、`koeru-model` を含む全部に入る。

#[path = "../../koeru-model/tests/purity/manifest.rs"]
mod manifest;

use std::path::Path;

#[test]
fn tracing_だけを引く() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml");
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("{} を読めない: {e}", path.display()));
    assert_eq!(manifest::dependencies(&text), ["tracing"]);
}
