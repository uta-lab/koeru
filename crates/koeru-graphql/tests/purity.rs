//! resolver が保存とファイルに直接触らないことを確かめる（`DEC-PN82FW`、`DEC-NWRM7M`）。
//!
//! `koeru-core` と SQLite を引かないことは `deny-boundaries.toml` が見る。 ここが見るのは、
//! 引いてよい `koeru-runtime` を通って台帳へ届く口と、標準ライブラリの入出力。

#[path = "../../koeru-model/tests/purity/source.rs"]
mod source;

use std::path::Path;

use source::{product_lines, walk};

/// 本体のコードが触ってはいけない口。
///
/// `.writer(` と `with_ledger` は `koeru-runtime` が `koeru-app` のために開けている。
/// resolver が使うと、業務の規則がここに書かれ始める。 要るものは `koeru-runtime` に
/// 名前の付いた入口を足す。
///
/// 時計は入れない。 実行に掛かった時間を測る。
const FORBIDDEN: [&str; 9] = [
    "std::fs",
    "std::io",
    "std::net",
    "std::process",
    "std::thread",
    "std::env",
    ".writer(",
    "WriterGuard",
    "with_ledger",
];

fn touched(text: &str) -> Vec<(usize, &'static str)> {
    let mut out = Vec::new();
    for (i, line) in product_lines(text).enumerate() {
        let code = line.split("//").next().unwrap_or_default();
        for name in FORBIDDEN {
            if code.contains(name) {
                out.push((i + 1, name));
            }
        }
    }
    out
}

#[test]
fn resolver_が保存とファイルに直接触らない() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut found = Vec::new();
    let mut files = 0_usize;
    walk(&src, &mut |path, text| {
        files += 1;
        for (line, name) in touched(text) {
            found.push(format!("{}:{line}: {name}", path.display()));
        }
    });
    assert!(files >= 20, "走査したファイルが少なすぎる: {files}");
    assert!(
        found.is_empty(),
        "resolver は `koeru-runtime` の入口だけを呼ぶ: {found:?}"
    );
}

/// 検査そのものを検査する（`DEC-60V7MK`）。 読み方が壊れると、上の検査は黙って通る。
#[test]
fn 台帳へ届く書き方を拾う() {
    for (text, want) in [
        ("use std::{fs, sync::Arc};", "std::fs"),
        ("let db = runtime.writer(&lease)?;", ".writer("),
        ("session.with_ledger(|l| l.takes())", "with_ledger"),
    ] {
        assert_eq!(touched(text), [(1, want)], "{text}");
    }
    assert_eq!(touched("use std::sync::Arc; // std::fs は使わない"), []);
}
