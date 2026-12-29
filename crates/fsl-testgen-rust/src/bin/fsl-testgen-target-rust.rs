//! `fsl-testgen` のプラグイン。 標準入力の要求1つに、標準出力で応答1つを返す。

use std::io::{self, Read, Write};
use std::process::ExitCode;

fn main() -> ExitCode {
    match answer() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            // 失敗の理由は標準エラーに書く約束で、 `fsl-testgen` がそれを引用する。
            // 文言は値を持たないので、値は `Debug` で添える。
            let _ = writeln!(io::stderr(), "fsl-testgen-target-rust: {e}: {e:?}");
            ExitCode::FAILURE
        }
    }
}

fn answer() -> Result<(), Box<dyn std::error::Error>> {
    let mut request = String::new();
    io::stdin().read_to_string(&mut request)?;
    let response = fsl_testgen_rust::render::respond(&request)?;
    let mut out = io::stdout().lock();
    serde_json::to_writer(&mut out, &response)?;
    out.write_all(b"\n")?;
    out.flush()?;
    Ok(())
}
