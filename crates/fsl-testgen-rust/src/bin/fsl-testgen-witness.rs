//! 到達例を固定した `testgen-input.v1` を作る。 確かめるのに `fslc` を使う。
//!
//! 作り直した入力と固定したファイルを読み、`<出力先>/input.json` と `<出力先>/witnesses.json`
//! を書く。 固定した列を使えなければ作り直した列を使い、理由を標準エラーに書く。

use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use fsl_testgen_rust::witness::{Fslc, settle};

type Failure = Box<dyn std::error::Error>;

fn main() -> ExitCode {
    let args: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    let result = match args.as_slice() {
        [spec, fresh, pinned, out] => pin(spec, fresh, pinned, out),
        _ => Err(
            "使い方: fsl-testgen-witness <仕様> <testgen-input> <固定したファイル> <出力先>".into(),
        ),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            // 文言は値を持たないので、値は `Debug` で添える。
            let _ = writeln!(io::stderr(), "fsl-testgen-witness: {e}: {e:?}");
            ExitCode::FAILURE
        }
    }
}

fn pin(spec: &Path, fresh: &Path, pinned: &Path, out: &Path) -> Result<(), Failure> {
    let fresh = std::fs::read_to_string(fresh)?;
    let committed = match std::fs::read(pinned) {
        // 文字として読めないものは、JSON としても読めない。
        Ok(bytes) => Some(String::from_utf8_lossy(&bytes).into_owned()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        Err(e) => return Err(e.into()),
    };
    let mut fslc = Fslc {
        spec: spec.to_owned(),
        work: out.to_owned(),
    };
    let settled = settle(&fresh, committed.as_deref(), &mut fslc)?;
    if let Some(stale) = &settled.stale {
        writeln!(
            io::stderr(),
            "{}: {stale}。 作り直した到達例を使う",
            pinned.display()
        )?;
    }
    std::fs::write(out.join("input.json"), settled.input)?;
    std::fs::write(out.join("witnesses.json"), settled.witnesses)?;
    Ok(())
}
