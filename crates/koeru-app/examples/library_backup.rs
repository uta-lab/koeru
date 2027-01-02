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
//! 出すのは件数と合否だけ。 音源の名前もパスも出さない。

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use koeru_app_lib::Studio;
use koeru_failure::Failure as _;
use koeru_runtime::backup::{self, BackupError, Counts, Step};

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
    let done = match (command.as_str(), paths) {
        ("take", [library, dest]) => backup::take(library, dest, &mut |step| match step {
            Step::Copied => tracing::info!("写し終えた。元が変わっていないかを見る"),
            Step::Compared => tracing::info!("元は変わっていない。台帳を調べる"),
        })
        .map(|made| made.counts),
        ("check", [backup]) => backup::check(backup).map(|made| made.counts),
        ("restore", [backup, dest]) => backup::restore(backup, dest).map(|made| made.counts),
        ("rehearse", [backup]) => return rehearse(backup),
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

fn failed(e: &BackupError) -> ExitCode {
    tracing::error!(code = e.code(), "{e}");
    ExitCode::FAILURE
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
            missing_takes = counts.missing_takes,
            altered_takes = counts.altered_takes,
            unfinished_captures = counts.unfinished_captures,
            "人が見て決めることがある"
        );
    }
}

/// 複製を捨ててよい場所へ戻し、この版のアプリと同じ口で全部の音源を開く。 複製は変えない。
fn rehearse(from: &Path) -> ExitCode {
    let root = std::env::temp_dir().join(format!("koeru-rehearse-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let passed = match open_all(from, &root) {
        Ok(passed) => passed,
        Err(e) => {
            let _ = std::fs::remove_dir_all(&root);
            return failed(&e);
        }
    };
    let _ = std::fs::remove_dir_all(&root);
    if passed {
        tracing::info!("この版で全部開けた");
        ExitCode::SUCCESS
    } else {
        tracing::error!("この版で開けないか、開くと減るものがある");
        ExitCode::FAILURE
    }
}

fn open_all(from: &Path, root: &Path) -> Result<bool, BackupError> {
    std::fs::create_dir(root)?;
    let library = root.join("library");
    let before = backup::restore(from, &library)?.counts;

    let mut opened = 0;
    let mut refused = 0;
    match Studio::open(library.clone()) {
        Ok(mut studio) => match studio.library() {
            Ok(entries) => {
                for entry in entries {
                    match studio.open_project(entry.id) {
                        Ok(()) => opened += 1,
                        Err(e) => {
                            refused += 1;
                            tracing::error!(code = e.code, "開けない音源がある");
                        }
                    }
                }
            }
            Err(e) => tracing::error!(code = e.code, "一覧を出せない"),
        },
        Err(e) => tracing::error!(code = e.code, "ライブラリを開けない"),
    }

    let after = backup::examine(&library)?;
    tracing::info!(opened, refused, "開いた");
    report(&after);
    Ok(refused == 0
        && opened == before.projects
        && after.takes == before.takes
        && after.missing_takes == before.missing_takes
        && after.altered_takes == before.altered_takes)
}
