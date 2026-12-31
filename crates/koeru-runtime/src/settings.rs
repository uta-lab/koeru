//! 開いた project への、本人の小さな意図。 色を選ぶ、知らせを下ろす。
//!
//! どれも `operationId` で1回だけ効く（[`Ledger::apply_once`]、`DEC-NWRM7M`）。 録った
//! ものにも収録の区間にも触らないので、録っている途中でも呼べる。

use koeru_core::db::operation::Applied;
use koeru_core::db::{LedgerError, OperationId};
use koeru_model::image_color::ImageColor;

use crate::error::RuntimeError;
use crate::lease::ProjectLease;
use crate::runtime::ProjectRuntime;

/// イメージカラーを選ぶ。 `None` は選んでいない状態へ戻す（`DEC-DE1SN0`）。
///
/// # Errors
///
/// 貸与が閉じている、台帳を書けない。
#[tracing::instrument(skip_all)]
pub fn choose_image_color(
    runtime: &ProjectRuntime,
    lease: &ProjectLease,
    operation: &OperationId,
    color: Option<ImageColor>,
) -> Result<Applied, RuntimeError> {
    let request = format!(
        "choose_image_color:{}",
        color.map_or("none", ImageColor::as_str)
    );
    runtime
        .writer(lease)?
        .apply_once(operation, &request, |ledger| {
            ledger.choose_image_color(color)?;
            Ok::<_, LedgerError>(String::new())
        })
        .map_err(RuntimeError::from)
}

/// 綴りの表を戻した知らせを下ろす（`DEC-99N2X1`）。
///
/// # Errors
///
/// 貸与が閉じている、受領証を書けない。
#[tracing::instrument(skip_all)]
pub fn dismiss_rules_notice(
    runtime: &ProjectRuntime,
    lease: &ProjectLease,
    operation: &OperationId,
) -> Result<Applied, RuntimeError> {
    let applied = runtime
        .writer(lease)?
        .apply_once(operation, "dismiss_rules_notice", |_| {
            Ok::<_, LedgerError>(String::new())
        })?;
    if matches!(applied, Applied::Done(_)) {
        runtime.dismiss_rules_notice();
    }
    Ok(applied)
}
