//! `fslc drive` と、つないだ実装の入口。
//!
//! - `wire project-lifecycle`: `adapter-wire.v1` の相手方。 `fslc drive` が起動する
//! - `drive project-lifecycle`: `fslc drive` を走らせ、除いた場面の一覧と突き合わせる。
//!   `--update` を付けると、ほかに不一致が無いときだけ、除いた場面の記録を書き直す

use std::io::{self, Write};
use std::num::NonZero;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::sync::Mutex;

use fsl_testgen_rust::drive::{self, Slice};
use fsl_testgen_rust::witness::{Fslc, Oracle};
use koeru_conformance::project_lifecycle::exclusions::{EXCLUSIONS, PROCEDURES, Procedure, Side};
use koeru_conformance::project_lifecycle::{self, EXCLUDED_PATH, SPEC_PATH};
use serde_json::{Value, json};

/// 一度に見せる理由の数。
const SHOWN: usize = 20;
/// 並べて走らせる数の上限。 時間のほとんどはファイルの書き込みを待つ時間。
const WORKERS: usize = 6;

type Failure = Box<dyn std::error::Error + Send + Sync>;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let result = match args.as_slice() {
        ["wire", "project-lifecycle"] => wire().map(|()| true),
        ["drive", "project-lifecycle"] => drive(false),
        ["drive", "project-lifecycle", "--update"] => drive(true),
        _ => Err("使い方: koeru-conformance (wire|drive) project-lifecycle [--update]".into()),
    };
    match result {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(e) => {
            // `wire` の標準出力は線なので、理由は標準エラーに書く。
            let _ = writeln!(io::stderr(), "koeru-conformance: {e}");
            ExitCode::FAILURE
        }
    }
}

fn work() -> PathBuf {
    std::env::temp_dir().join("koeru-conformance")
}

fn wire() -> Result<(), Failure> {
    project_lifecycle::serve(&work(), io::stdin().lock(), io::stdout().lock())?;
    Ok(())
}

fn drive(update: bool) -> Result<bool, Failure> {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let spec = root.join(SPEC_PATH);
    let excluded = root.join(EXCLUDED_PATH);
    let recorded = if update {
        None
    } else {
        Some(
            std::fs::read_to_string(&excluded)
                .map_err(|e| format!("{EXCLUDED_PATH} を読めない: {e}"))?,
        )
    };

    let plan = testplan(&spec, &[])?;
    let slices = run_slices(&spec)?;
    let mut summary = drive::judge(&plan, &slices, EXCLUSIONS, recorded.as_deref())
        .map_err(|e| format!("fslc の結果を読めない: {e}"))?;
    summary.problems.extend(run_procedures(&spec)?);

    let mut out = io::stdout().lock();
    writeln!(
        out,
        "{SPEC_PATH}: {} 件を走らせ、{} 件を除いた。 不一致 {} 件",
        summary.run,
        summary.excluded_total,
        summary.problems.len()
    )?;
    for e in EXCLUSIONS {
        let count = summary.excluded.get(e.id).copied().unwrap_or_default();
        writeln!(
            out,
            "  除外 {}（{count} 件、{}）: {}",
            e.id, e.cause, e.reason
        )?;
    }
    for p in PROCEDURES {
        writeln!(
            out,
            "  除外 {}（手順 1 件、{}）: {}",
            p.id, p.cause, p.reason
        )?;
    }
    writeln!(
        out,
        "  除外に無い受理: {} 件（0 件のはず）",
        summary.unlisted
    )?;
    for problem in summary.problems.iter().take(SHOWN) {
        writeln!(out, "  不一致: {problem}")?;
    }
    if summary.problems.len() > SHOWN {
        writeln!(out, "  ほか {} 件", summary.problems.len() - SHOWN)?;
    }
    if update && summary.problems.is_empty() {
        std::fs::write(&excluded, &summary.listing)?;
        writeln!(out, "  {EXCLUDED_PATH} を書き直した")?;
    }
    Ok(summary.problems.is_empty())
}

/// 除いた手順が、いまも最後の手で仕様と違う答えになるかを見る。 合わないものを文で返す。
fn run_procedures(spec: &Path) -> Result<Vec<String>, Failure> {
    let work = work().join(format!("procedures-{}", std::process::id()));
    std::fs::create_dir_all(&work)?;
    let mut fslc = Fslc {
        spec: spec.to_owned(),
        work: work.clone(),
    };
    let mut problems = Vec::new();
    for procedure in PROCEDURES {
        if let Some(problem) = check_procedure(procedure, &work, &mut fslc)? {
            problems.push(format!("除外 {}: {problem}", procedure.id));
        }
    }
    // 片付けに失敗しても、判定は変わらない。
    let _ = std::fs::remove_dir_all(&work);
    Ok(problems)
}

fn check_procedure(
    procedure: &Procedure,
    work: &Path,
    fslc: &mut Fslc,
) -> Result<Option<&'static str>, Failure> {
    let mut calls: Vec<Value> = procedure
        .setup
        .iter()
        .chain([&procedure.last])
        .map(|call| json!({ "action": call.0, "params": project_lifecycle::params_of(call) }))
        .collect();
    let by_spec = fslc.replay(&calls)?.is_some();
    calls.pop();
    let Some(before) = fslc.replay(&calls)? else {
        return Ok(Some("仕様が、最後の手より前で断る"));
    };
    let ran = project_lifecycle::run_procedure(work, procedure).map_err(|e| e.report())?;
    Ok(if before != Value::from(ran.before) {
        Some("最後の手の直前の状態が、仕様と違う")
    } else if by_spec != (procedure.accepted_by == Side::Spec) {
        Some("仕様の答えが、一覧と違う")
    } else if ran.accepted != (procedure.accepted_by == Side::Implementation) {
        Some("実装の答えが、一覧と違う。 直っていれば一覧から消す")
    } else {
        None
    })
}

/// 計画を action ごとに分け、walk と合わせて並べて走らせる。
fn run_slices(spec: &Path) -> Result<Vec<Slice>, Failure> {
    let host = std::env::current_exe()?;
    let mut rest: Vec<Option<&str>> = vec![None];
    rest.extend(project_lifecycle::actions().map(Some));
    let queue = Mutex::new(rest);
    let workers = std::thread::available_parallelism()
        .map_or(1, NonZero::get)
        .min(WORKERS);

    std::thread::scope(|scope| {
        let running: Vec<_> = (0..workers)
            .map(|_| {
                scope.spawn(|| -> Result<Vec<Slice>, Failure> {
                    let mut done = Vec::new();
                    loop {
                        let next = queue.lock().map_err(|e| e.to_string())?.pop();
                        let Some(slice) = next else {
                            return Ok(done);
                        };
                        done.push(run_slice(spec, &host, slice)?);
                    }
                })
            })
            .collect();
        let mut slices = Vec::new();
        for worker in running {
            slices.extend(worker.join().map_err(|_| "走らせる糸が落ちた")??);
        }
        Ok(slices)
    })
}

/// `action` の計画、`None` なら walk。
fn run_slice(spec: &Path, host: &Path, action: Option<&str>) -> Result<Slice, Failure> {
    let focus = action.map_or_else(Vec::new, |a| vec!["--focus-action", a]);
    let plan = action.map(|_| testplan(spec, &focus)).transpose()?;
    // 除いた場面があれば失敗で終わるので、終了コードは見ない。 結果の JSON を一覧と突き合わせる。
    let outcome = Command::new("fslc")
        .arg("drive")
        .arg(spec)
        .args(["--cases", if action.is_some() { "plan" } else { "walk" }])
        .args(&focus)
        .arg("--adapter-cmd")
        .arg(host)
        .args(["wire", "project-lifecycle"])
        .output()?;
    let outcome = String::from_utf8(outcome.stdout)?;
    if !outcome.contains("\"failures\"") {
        return Err(format!("fslc drive が始まらなかった: {outcome}").into());
    }
    Ok(Slice { plan, outcome })
}

fn testplan(spec: &Path, focus: &[&str]) -> Result<String, Failure> {
    let plan = Command::new("fslc")
        .arg("testplan")
        .arg(spec)
        .args(focus)
        .output()?;
    if !plan.status.success() {
        return Err(format!("fslc testplan が失敗した: {}", plan.status).into());
    }
    Ok(String::from_utf8(plan.stdout)?)
}
