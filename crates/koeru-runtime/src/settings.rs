//! 開いた project への、本人の小さな意図。 色を選ぶ、知らせを下ろす。
//!
//! 録ったものにも収録の区間にも触らないので、録っている途中でも呼べる。 収録の状態の側を
//! 通さず、書き手だけを取る。 `operationId` の照合は呼ぶ側が行う（[`crate::host::Receipts`]）。

use koeru_core::db::LedgerError;
use koeru_failure::Outcome;
use koeru_model::image_color::ImageColor;

use crate::host::{self, Applied, HostFailure};
use crate::lease::ProjectLease;
use crate::runtime::ProjectRuntime;

/// イメージカラーを選び、選んだあとの色を返す。 `None` は選んでいない状態へ戻す
/// （`DEC-DE1SN0`）。
///
/// # Errors
///
/// 貸与が切れている、台帳を書けない。
#[tracing::instrument(skip_all)]
pub fn choose_image_color(
    runtime: &ProjectRuntime,
    lease: &ProjectLease,
    color: Option<ImageColor>,
) -> Result<Applied<Option<ImageColor>>, HostFailure> {
    let chosen = host::write(&mut *runtime.writer(lease)?, |ledger| {
        ledger.choose_image_color(color)?;
        Ok::<_, LedgerError>(Ok::<_, std::convert::Infallible>(color))
    })?;
    Ok(chosen.map(|Ok(color)| color))
}

/// 綴りの表を戻した知らせを下ろす（`DEC-99N2X1`）。
///
/// 下ろしたものは戻らない。 台帳には書かないが、確定したものとして数える。
///
/// # Errors
///
/// 貸与が切れている、台帳の版を読めない。
#[tracing::instrument(skip_all)]
pub fn dismiss_rules_notice(
    runtime: &ProjectRuntime,
    lease: &ProjectLease,
) -> Result<Applied<()>, HostFailure> {
    // 版を先に読む。 下ろしたあとで落ちると、下ろしたことを伝えられない。
    let revision = runtime
        .writer(lease)?
        .revision()
        .map_err(|e| HostFailure::of(e, Outcome::NotStarted))?;
    Ok(Applied {
        value: (),
        revision: revision.to_string(),
        committed: runtime.dismiss_rules_notice(),
    })
}
