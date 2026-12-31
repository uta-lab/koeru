//! 台帳の受領証（[`Applied`]）を、SDL の受領証へ写す。

use koeru_failure::Outcome;
use koeru_runtime::Applied;

use crate::problem::{
    CommitState, Details, MutationReceipt, OperationIdReused, ReusedOperation, Unexpected,
};
use crate::scalars::{OperationId, Revision, UNKNOWN_REVISION};

/// 受領証と、同じ識別子で別の要求が来たか。
///
/// 別の要求のとき、受領証は先に処理した操作のもの。
pub(crate) fn applied_receipt(
    operation: &OperationId,
    applied: &Applied,
) -> (MutationReceipt, bool) {
    let (receipt, replayed, reused) = match applied {
        Applied::Done(r) => (r, false, false),
        Applied::Replayed(r) => (r, true, false),
        Applied::Reused(r) => (r, true, true),
    };
    (
        MutationReceipt {
            operation_id: operation.clone(),
            commit: CommitState::Committed,
            revision: Revision(receipt.revision.to_string()),
            replayed,
        },
        reused,
    )
}

/// 何も書かなかった意図の受領証。
pub(crate) fn not_committed(operation: &OperationId) -> MutationReceipt {
    MutationReceipt {
        operation_id: operation.clone(),
        commit: CommitState::NotCommitted,
        revision: Revision(UNKNOWN_REVISION.to_owned()),
        replayed: false,
    }
}

/// `OperationIdReused` の中身。
pub(crate) fn reused_problem(
    operation: &OperationId,
    phase: &'static str,
) -> Result<OperationIdReused, Unexpected> {
    Ok(OperationIdReused::new(
        Details::expected(&ReusedOperation, Outcome::NotCommitted, phase)?,
        operation.clone(),
    ))
}
