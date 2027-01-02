//! 確定を伴う Mutation のうち、控え（[`koeru_runtime::host::Receipts`]）を通るものの共通部分。
//!
//! 貸与を確かめ、控えを通し、受領証を組む。 答えを union の枝へ写すのは領域の側。

use std::sync::Arc;

use async_graphql::Context;
use koeru_failure::{Class, Outcome};
use koeru_runtime::host::{Answer, Applied, HostFailure, Scope, UNKNOWN_REVISION};
use koeru_runtime::{ProjectLease, ProjectReadSession, RuntimeError};

use crate::Services;
use crate::problem::{
    CommitState, Details, InputViolation, InvalidRequest, MutationReceipt, OperationIdReused,
    ProjectLeaseExpired, ReusedOperation, RevisionConflict, StorageProblem, Unexpected,
};
use crate::scalars::{self, OperationId, Revision};

/// 控えを通した意図の行き先。
pub(crate) enum Settled<T> {
    Answered(T, MutationReceipt),
    Reused(OperationIdReused, MutationReceipt),
    Expired(ProjectLeaseExpired, MutationReceipt),
    /// 持つ側が扱えなかった。 union の枝に写すのは [`storage`]。
    Failed(HostFailure, MutationReceipt),
}

fn receipt(
    operation_id: OperationId,
    commit: CommitState,
    revision: String,
    replayed: bool,
) -> MutationReceipt {
    MutationReceipt {
        operation_id,
        commit,
        revision: Revision(revision),
        replayed,
    }
}

/// 持つ側へ届かせずに断る答え。 指したものが読めないときに、[`settle`] の `apply` が返す。
///
/// [`settle`] の外で断らない。 使い回した `operationId` の衝突より先に答えてしまう。
pub(crate) fn unread<T>(services: &Services, lease: ProjectLease, value: T) -> Applied<T> {
    Applied {
        value,
        revision: revision(services, lease).unwrap_or_else(|| UNKNOWN_REVISION.to_owned()),
        committed: false,
    }
}

/// [`unread`] の、断りを失敗で返す意図のもの。
pub(crate) fn unread_as(services: &Services, lease: ProjectLease, e: HostFailure) -> HostFailure {
    e.at(revision(services, lease))
}

fn revision(services: &Services, lease: ProjectLease) -> Option<String> {
    let runtime = services.projects.current()?;
    Some(runtime.read(&lease).ok()?.revision().to_string())
}

/// 確定したあとの版の読み。 結果の中の欄が、引かれたときに開く。
///
/// # Errors
///
/// 貸与が切れた、台帳を読めない。
pub(crate) fn reread(
    ctx: &Context<'_>,
    lease: &scalars::ProjectLease,
    phase: &'static str,
) -> async_graphql::Result<Arc<ProjectReadSession>> {
    let session = ctx
        .data::<Services>()?
        .project(&lease.0)
        .and_then(|(runtime, lease)| runtime.read(&lease))
        .map_err(|e| Unexpected::of(&e, Outcome::Unknown, phase))?;
    Ok(Arc::new(session))
}

/// 見ているあいだに貸与が終わった答え。 見ているだけなので、何も書いていない。
///
/// 閉じれば必ず届く正常な終わりなので、記録しない。
///
/// # Errors
///
/// 断りの形を組めない。
pub(crate) fn lease_expired(phase: &'static str) -> Result<ProjectLeaseExpired, Unexpected> {
    let details = Details::unrecorded(&RuntimeError::LeaseExpired, Outcome::NotCommitted, phase)?;
    Ok(ProjectLeaseExpired::new(details))
}

/// 貸与が切れた失敗か。 開いていないことも、生きている貸与が無いことに当たる。
pub(crate) fn expired(e: &HostFailure) -> bool {
    matches!(e.code, "runtime.lease_expired" | "app.no_project")
}

/// 貸与を確かめ、控えを通して、持つ側で走らせる。
///
/// # Errors
///
/// 貸与の確かめが、失効でない理由で落ちた。
pub(crate) fn settle<R, T>(
    services: &Services,
    lease: &str,
    operation_id: OperationId,
    phase: &'static str,
    request: R,
    apply: impl FnOnce(ProjectLease, &R) -> Result<Applied<T>, HostFailure>,
) -> Result<Settled<T>, Unexpected>
where
    R: PartialEq + Send + 'static,
    T: Clone + Send + 'static,
{
    let operation = operation_id.0.clone();
    let answered = match services.project(lease) {
        Ok((_, lease)) => services
            .receipts
            .run(Scope::Lease(lease), &operation, request, |r| {
                apply(lease, r)
            }),
        Err(e @ RuntimeError::LeaseExpired) => Err(HostFailure::from(e)),
        Err(e) => return Err(Unexpected::of(&e, Outcome::NotStarted, phase)),
    };
    conclude(operation_id, phase, answered)
}

/// 控えの答えから、受領証と行き先を組む。
///
/// 貸与を取らない意図は、[`Scope::Library`] で [`koeru_runtime::host::Receipts::run`] を
/// 呼んだ答えをここへ渡す。 その場合は [`Settled::Expired`] にならない。
///
/// # Errors
///
/// 断りの形を組めない。
pub(crate) fn conclude<T>(
    operation_id: OperationId,
    phase: &'static str,
    answered: Result<Answer<T>, HostFailure>,
) -> Result<Settled<T>, Unexpected> {
    Ok(match answered {
        Ok(Answer::Done {
            value,
            revision,
            committed,
            replayed,
        }) => {
            let commit = if committed {
                CommitState::Committed
            } else {
                CommitState::NotCommitted
            };
            Settled::Answered(value, receipt(operation_id, commit, revision, replayed))
        }
        Ok(Answer::Failed { failure, replayed }) => failed(operation_id, failure, replayed),
        Ok(Answer::OperationIdReused { revision }) => {
            let (problem, receipt) = reused(operation_id, revision, phase)?;
            Settled::Reused(problem, receipt)
        }
        Err(e) if expired(&e) => Settled::Expired(
            ProjectLeaseExpired::new(Details::expected(&e, Outcome::NotStarted, phase)?),
            receipt(
                operation_id,
                CommitState::NotStarted,
                UNKNOWN_REVISION.to_owned(),
                false,
            ),
        ),
        Err(e) => failed(operation_id, e, false),
    })
}

fn failed<T>(operation_id: OperationId, e: HostFailure, replayed: bool) -> Settled<T> {
    let commit = e.outcome.into();
    let revision = e
        .revision
        .clone()
        .unwrap_or_else(|| UNKNOWN_REVISION.to_owned());
    Settled::Failed(e, receipt(operation_id, commit, revision, replayed))
}

/// 使い回した `operationId` への答え。
///
/// 受領証は先に処理した意図のもの。 この要求は何も書いていないので、失敗の側の確定の状態は
/// 受領証と食い違う。
///
/// # Errors
///
/// 断りの形を組めない。
pub(crate) fn reused(
    operation_id: OperationId,
    revision: Option<String>,
    phase: &'static str,
) -> Result<(OperationIdReused, MutationReceipt), Unexpected> {
    Ok((
        OperationIdReused::new(
            Details::expected(&ReusedOperation, Outcome::NotCommitted, phase)?,
            operation_id.clone(),
        ),
        receipt(
            operation_id,
            CommitState::Committed,
            revision.unwrap_or_else(|| UNKNOWN_REVISION.to_owned()),
            true,
        ),
    ))
}

/// 台帳やファイルを扱えなかった失敗を、`StorageProblem` の枝へ写す。
///
/// # Errors
///
/// それ以外の分類。 `errors[]` に出す。
pub(crate) fn storage(e: &HostFailure, phase: &'static str) -> Result<StorageProblem, Unexpected> {
    match e.class {
        Class::Storage | Class::TransientIo | Class::Corrupt => {
            Ok(StorageProblem::new(Details::expected(e, e.outcome, phase)?))
        }
        _ => Err(unhandled(e, phase)),
    }
}

/// union に枝の無い失敗。
pub(crate) fn unhandled(e: &HostFailure, phase: &'static str) -> Unexpected {
    Unexpected::of(e, e.outcome, phase)
}

/// 画面が読んでいた版と、今の版が違う。
pub(crate) fn stale(
    code: &'static str,
    message: &'static str,
    expected: String,
    actual: String,
    phase: &'static str,
) -> Result<RevisionConflict, Unexpected> {
    Ok(RevisionConflict::new(
        Details::stated(code, Class::Conflict, message, phase)?,
        Revision(expected),
        Revision(actual),
    ))
}

/// 入力の誤り。
pub(crate) fn invalid(
    code: &'static str,
    field: &str,
    violation: &str,
    phase: &'static str,
) -> Result<InvalidRequest, Unexpected> {
    Ok(InvalidRequest::new(
        Details::stated(
            code,
            Class::InvalidInput,
            "この内容では受け付けられません。入力を確かめてください。",
            phase,
        )?,
        vec![InputViolation {
            field: field.to_owned(),
            code: violation.to_owned(),
        }],
    ))
}
