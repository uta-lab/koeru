//! 音源一式の複製を取る、確かめる、戻す、開けるかを試す。
//!
//! アプリの版を切り替える前に、アプリを終了してから人が走らせる。 順序は
//! `docs/reports/cutover-backup.md`。
//!
//! ```bash
//! cargo run -p koeru-app --example library_backup -- take     <音源の置き場所> <複製>
//! cargo run -p koeru-app --example library_backup -- check    <複製>
//! cargo run -p koeru-app --example library_backup -- rehearse <複製>
//! cargo run -p koeru-app --example library_backup -- restore  <複製> <戻す先>
//! ```
//!
//! 記録（`tracing`）に出すのは件数と合否だけ。 複製の中身が違うときだけ、違うものの名前を、
//! 記録を通さずに画面へ書く。 どれを消せばよいかを、走らせた人が決められない。

mod rehearse;

use std::io::Write as _;
use std::path::PathBuf;
use std::process::ExitCode;

use koeru_failure::Failure as _;
use koeru_runtime::backup::{self, BackupError, Counts, Difference, Differences, Step};

fn main() -> ExitCode {
    tracing_subscriber::fmt()
        .with_env_filter("library_backup=info,error")
        .without_time()
        .with_target(false)
        .init();

    let args: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    let (command, paths) = match args.split_first() {
        Some((command, paths)) => (command.to_string_lossy().into_owned(), paths),
        None => (String::new(), &args[..]),
    };
    let mut on_step = |step| match step {
        Step::Copied => tracing::info!("写し終えた。読み直して比べる"),
        Step::Compared => tracing::info!("同じだった"),
    };
    let done = match (command.as_str(), paths) {
        ("take", [library, dest]) => {
            backup::take(library, dest, &mut on_step).map(|made| made.counts)
        }
        ("check", [backup]) => backup::check(backup).map(|made| made.counts),
        ("restore", [backup, dest]) => {
            backup::restore(backup, dest, &mut on_step).map(|made| made.counts)
        }
        ("rehearse", [backup]) => {
            return match rehearse::rehearse(backup) {
                Ok(found) => rehearsed(&found),
                Err(e) => failed(&e),
            };
        }
        _ => {
            tracing::error!(
                "使い方: take <音源の置き場所> <複製> / check <複製> / rehearse <複製> / restore <複製> <戻す先>"
            );
            return ExitCode::FAILURE;
        }
    };
    match done {
        Ok(counts) => {
            report(&counts);
            tracing::info!("できた");
            ExitCode::SUCCESS
        }
        Err(e) => failed(&e),
    }
}

fn rehearsed(found: &rehearse::Rehearsal) -> ExitCode {
    tracing::info!(
        projects = found.before.projects,
        opened = found.opened,
        "開いた"
    );
    report(&found.after);
    if found.passed() {
        tracing::info!("この版で全部開けた");
        ExitCode::SUCCESS
    } else {
        tracing::error!("この版で開けないか、開くと減るものがある");
        ExitCode::FAILURE
    }
}

fn failed(e: &BackupError) -> ExitCode {
    tracing::error!(code = e.code(), "{e}");
    if let BackupError::BackupAltered(found) | BackupError::CopyDiffers(found) = e {
        show(found);
    }
    ExitCode::FAILURE
}

/// 違うものの名前を画面へ書く。 名前に音源の中身が入るので、`tracing` を通さない。
fn show(found: &Differences) {
    let mut screen = std::io::stderr().lock();
    for (how, name) in found.iter() {
        let how = match how {
            Difference::Added => "増えた",
            Difference::Missing => "無い",
            Difference::Changed => "中身が違う",
        };
        let _ = writeln!(screen, "  {how}: {name}");
    }
}

fn report(counts: &Counts) {
    tracing::info!(
        projects = counts.projects,
        files = counts.files,
        bytes = counts.bytes,
        ledgers = counts.ledgers,
        takes = counts.takes,
        "中身"
    );
    if !counts.is_clean() {
        tracing::warn!(
            missing_ledgers = counts.missing_ledgers,
            missing_takes = counts.missing_takes,
            altered_takes = counts.altered_takes,
            unfinished_captures = counts.unfinished_captures,
            "人が見て決めることがある"
        );
    }
}
