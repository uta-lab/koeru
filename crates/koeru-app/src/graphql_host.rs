//! 契約の意図を、[`AppState`] の上で当てるときの共通部分。 貸与と版の照合をして、
//! 旧コマンドと同じ `Studio` の手を呼ぶ。
//!
//! 照合は `Studio` のロックを取ったあとに行う——開く・閉じるは同じロックを通るので、
//! 照合と実行のあいだに対象が入れ替わらない。

use koeru_core::db::Revision;
use koeru_failure::{Action, Class, Outcome};
use koeru_runtime::ProjectLease;
use koeru_runtime::host::{Applied, Based, HostFailure};
use tauri::{AppHandle, Manager, Runtime};

use crate::commands::AppState;
use crate::error::{AppError, FailureAction};
use crate::studio::Studio;

/// 旧コマンドの答え（`Problem`）が運ぶのと同じ、次の手。
const fn action(a: FailureAction) -> Action {
    match a {
        FailureAction::FixInput => Action::FixInput,
        FailureAction::MeetCondition => Action::MeetCondition,
        FailureAction::Refresh => Action::Refresh,
        FailureAction::Nothing => Action::Nothing,
        FailureAction::ShowReceipt => Action::ShowReceipt,
        FailureAction::Wait => Action::Wait,
        FailureAction::Reconnect => Action::Reconnect,
        FailureAction::Grant => Action::Grant,
        FailureAction::RetrySame => Action::RetrySame,
        FailureAction::FreeSpace => Action::FreeSpace,
        FailureAction::Recover => Action::Recover,
        FailureAction::UseAvailable => Action::UseAvailable,
        FailureAction::Rebuild => Action::Rebuild,
        FailureAction::Report => Action::Report,
    }
}

/// `AppError` は Tauri の側の型なので、値に写して渡す。
pub(crate) fn failure(e: AppError) -> HostFailure {
    let (next, outcome) = (action(e.action), e.outcome.into());
    let mut failed = HostFailure::of(e, outcome);
    failed.action = next;
    failed
}

fn revision_of(studio: &mut Studio) -> Result<Revision, HostFailure> {
    studio.ledger_revision().map_err(failure)
}

/// `run` を回し、受け入れて、台帳の版も進んだときに、書いたと言う。
///
/// 版だけでは決めない。 `Studio` のロックの外にも台帳の書き手はいて、同時に版を進めると、
/// 断ったものまで確定として控えてしまう。
pub(crate) fn applied<T, D>(
    studio: &mut Studio,
    run: impl FnOnce(&mut Studio) -> crate::error::Result<Result<T, D>>,
) -> Result<Applied<Result<T, D>>, HostFailure> {
    let before = revision_of(studio)?;
    let value = run(studio).map_err(|e| {
        // 台帳へ書いたあとで落ちることがある。 版が進んでいれば、確定している。
        let mut failed = failure(e);
        if revision_of(studio).is_ok_and(|after| after != before) {
            failed.outcome = Outcome::Committed;
        }
        failed
    })?;
    let revision = revision_of(studio)?;
    Ok(Applied {
        committed: value.is_ok() && revision != before,
        value,
        revision: revision.as_i64().to_string(),
    })
}

/// 画面が読んだ版のままなら `run` を回す。
pub(crate) fn based<T, D>(
    studio: &mut Studio,
    base: &str,
    run: impl FnOnce(&mut Studio) -> crate::error::Result<Result<T, D>>,
) -> Result<Applied<Based<Result<T, D>>>, HostFailure> {
    let now = revision_of(studio)?;
    if base != now.as_i64().to_string() {
        return Ok(Applied {
            value: Based::Stale {
                expected: base.to_owned(),
                actual: now,
            },
            revision: now.as_i64().to_string(),
            committed: false,
        });
    }
    let ran = applied(studio, run)?;
    Ok(Applied {
        value: Based::Ran(ran.value),
        revision: ran.revision,
        committed: ran.committed,
    })
}

/// `Studio` のロックを取り、貸与を確かめてから `run` を回す。
pub(crate) fn in_project<R: Runtime, T>(
    app: &AppHandle<R>,
    lease: ProjectLease,
    run: impl FnOnce(&mut Studio) -> Result<T, HostFailure>,
) -> Result<T, HostFailure> {
    let state = app.try_state::<AppState>().ok_or_else(|| {
        failure(
            AppError::new(
                "app.state_unavailable",
                Class::Internal,
                "アプリの状態がまだ無い",
            )
            .with_outcome(Outcome::NotStarted),
        )
    })?;
    let mut studio = crate::commands::lock(&state).map_err(failure)?;
    if studio.runtime().map(|r| *r.lease()) != Some(lease) {
        return Err(koeru_runtime::RuntimeError::LeaseExpired.into());
    }
    run(&mut studio)
}

// `Studio::open` は MFA のモデルを読むので、書いていない OS では開けない。
#[cfg(all(test, target_os = "macos", not(koeru_force_unsupported_backend)))]
mod tests {
    use koeru_runtime::subbank::AddSubbank;

    use super::*;

    #[test]
    fn 断ったものは_台帳の版が進んでいても確定に数えない() {
        let root = std::env::temp_dir().join(format!("koeru-graphql-host-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let mut studio = Studio::open(root.clone()).expect("ライブラリを開ける");
        let id = studio.create_project("音源").expect("作れる");
        studio.open_project(id).expect("開ける");
        let mut add = |tone: i32, answer: Result<(), ()>| {
            applied(&mut studio, |s| {
                let added = s.add_subbank(&AddSubbank {
                    voice_color: Some("強"),
                    preset: "single",
                    tone,
                    after: None,
                })?;
                assert!(added.is_ok(), "{added:?}");
                Ok(answer)
            })
            .expect("台帳を書ける")
        };
        assert!(add(60, Ok(())).committed);
        assert!(!add(62, Err(())).committed);
        let _ = std::fs::remove_dir_all(&root);
    }
}
