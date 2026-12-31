//! 契約の意図を、[`AppState`] の上で当てるときの共通部分。 貸与を照合して、旧コマンドと同じ
//! `Studio` の手を呼ぶ。
//!
//! 照合は `Studio` のロックを取ったあとに行う——開く・閉じるは同じロックを通るので、
//! 照合と実行のあいだに対象が入れ替わらない。 版の照合はここではしない。 台帳の書き手は
//! `Studio` のロックの外にもいるので、書き手の鍵の下で比べる（[`koeru_runtime::host::write_based`]）。

use koeru_failure::{Action, Class, Outcome};
use koeru_runtime::ProjectLease;
use koeru_runtime::host::HostFailure;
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
