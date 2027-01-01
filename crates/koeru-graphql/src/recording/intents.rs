//! 録音の意図。 貸与と控えは [`crate::intent`]、録り方は [`RecordingHost`] が持つ。
//!
//! 結果に入るテイクや行は、確定したあとの版から、引かれたときに読む。
//!
//! [`RecordingHost`]: koeru_runtime::recording::RecordingHost

use std::sync::Arc;

use async_graphql::{Context, InputObject, Object, Result, SimpleObject, Union};
use koeru_failure::{Class, Outcome};
use koeru_model::guide::GuideTempo as Tempo;
use koeru_model::order::Mode;
use koeru_runtime::ProjectReadSession;
use koeru_runtime::audio::InputLeaseEnded as Ended;
use koeru_runtime::host::{Based, HostFailure};
use koeru_runtime::recording::{
    self as stored, AdoptRequest, FinishAnswer, StartRequest, choose_order, rename_take,
};

use super::{Capture, GuideTempo, RecordingOrder, RecordingOrderMode, RecordingRow, Take, take_id};
use crate::Services;
use crate::intent::{
    Settled, invalid, reused, settle, stale, storage, unhandled, unread, unread_as,
};
use crate::problem::{
    ActionRejected, Details, DeviceUnavailable, InputLeaseEnded, InvalidRequest, MutationReceipt,
    OperationIdReused, ProjectLeaseExpired, RecoveryRequired, ReferenceNotFound, ResourceBusy,
    RevisionConflict, Stated, StorageProblem, Unexpected,
};
use crate::scalars::{
    CaptureId, InputLeaseId, OperationId, ProjectLease, Revision, RowId, SubbankId, TakeId,
};
use crate::subbank::subbank_id;

type Mapped<T> = std::result::Result<T, Unexpected>;

fn details(e: &HostFailure, phase: &'static str) -> Mapped<Details> {
    Details::expected(e, e.outcome, phase)
}

/// 確定したあとの版の読み。 結果の中の欄が、引かれたときに開く。
fn reread(ctx: &Context<'_>, lease: &ProjectLease) -> Result<Arc<ProjectReadSession>> {
    const PHASE: &str = "recording.reread";
    let session = ctx
        .data::<Services>()?
        .project(&lease.0)
        .and_then(|(runtime, lease)| runtime.read(&lease))
        .map_err(|e| Unexpected::of(&e, Outcome::Unknown, PHASE))?;
    Ok(Arc::new(session))
}

/// 確定したものが、読み直した版に無い。
fn vanished() -> Unexpected {
    let e = stored::unknown_take();
    Unexpected::of(&e, Outcome::Unknown, "recording.reread")
}

// ## 録り始める

#[derive(InputObject, Debug)]
struct StartTakeInput {
    lease: ProjectLease,
    input: InputLeaseId,
    row: Option<RowId>,
    subbank: Option<SubbankId>,
}

#[derive(SimpleObject, Debug)]
struct StartTakePayload {
    outcome: StartTakeOutcome,
}

#[derive(SimpleObject, Debug)]
struct TakeStarted {
    capture: Capture,
}

#[derive(Union, Debug)]
enum StartTakeOutcome {
    TakeStarted(TakeStarted),
    ActionRejected(ActionRejected),
    ReferenceNotFound(ReferenceNotFound),
    StorageProblem(StorageProblem),
    ResourceBusy(ResourceBusy),
    DeviceUnavailable(DeviceUnavailable),
    InputLeaseEnded(InputLeaseEnded),
    ProjectLeaseExpired(ProjectLeaseExpired),
}

fn start(
    services: &Services,
    input: &StartTakeInput,
) -> std::result::Result<stored::CaptureIntent, HostFailure> {
    let (_, lease) = services.project(&input.lease.0)?;
    // 形の読めない貸与も、もう生きていない貸与と同じに扱う。
    let ended = |_| HostFailure::of(Ended, Outcome::NotCommitted);
    let request = StartRequest {
        input: input.input.0.parse().map_err(ended)?,
        row: input.row.as_ref().map(|r| r.0.clone()),
        subbank: input
            .subbank
            .as_ref()
            .map(|id| subbank_id(&id.0).ok_or_else(koeru_runtime::subbank::unknown_subbank))
            .transpose()?,
    };
    services.recording.start(lease, &request)
}

/// 録り始められなかった理由を、契約の枝に分ける。
fn not_started(e: &HostFailure, phase: &'static str) -> Mapped<StartTakeOutcome> {
    Ok(match (e.code, e.class) {
        ("runtime.lease_expired" | "app.no_project", _) => {
            StartTakeOutcome::ProjectLeaseExpired(ProjectLeaseExpired::new(details(e, phase)?))
        }
        (Ended::CODE, _) => {
            StartTakeOutcome::InputLeaseEnded(InputLeaseEnded::new(details(e, phase)?))
        }
        ("ledger.unknown_row" | "ledger.unknown_subbank", _) => {
            StartTakeOutcome::ReferenceNotFound(ReferenceNotFound::new(details(e, phase)?))
        }
        ("app.already_recording" | "ledger.capture_already_open", _) | (_, Class::Busy) => {
            StartTakeOutcome::ResourceBusy(ResourceBusy::new(details(e, phase)?))
        }
        (_, Class::DeviceUnavailable) => {
            StartTakeOutcome::DeviceUnavailable(DeviceUnavailable::new(details(e, phase)?, None))
        }
        (_, Class::Rejected) => {
            StartTakeOutcome::ActionRejected(ActionRejected::new(details(e, phase)?))
        }
        _ => StartTakeOutcome::StorageProblem(storage(e, phase)?),
    })
}

// ## 録り終える

#[derive(InputObject, Debug)]
struct FinishTakeInput {
    lease: ProjectLease,
    operation_id: OperationId,
    capture: CaptureId,
}

#[derive(SimpleObject, Debug)]
struct FinishTakePayload {
    receipt: MutationReceipt,
    outcome: FinishTakeOutcome,
}

#[derive(Union, Debug)]
enum FinishTakeOutcome {
    TakeCommitted(TakeCommitted),
    ActionRejected(ActionRejected),
    RecoveryRequired(RecoveryRequired),
    StorageProblem(StorageProblem),
    DeviceUnavailable(DeviceUnavailable),
    ProjectLeaseExpired(ProjectLeaseExpired),
    OperationIdReused(OperationIdReused),
}

#[derive(Debug)]
struct TakeCommitted {
    lease: ProjectLease,
    take: i32,
}

#[Object]
impl TakeCommitted {
    async fn take(&self, ctx: &Context<'_>) -> Result<Take> {
        let session = reread(ctx, &self.lease)?;
        Take::find(&session, self.take)?.ok_or_else(|| vanished().into())
    }
}

fn not_finished(e: &HostFailure, phase: &'static str) -> Mapped<FinishTakeOutcome> {
    Ok(match (e.code, e.class) {
        // 予定が無いことを表す枝は無い。 送り直しても受けられない。
        ("ledger.unknown_capture", _) | (_, Class::Rejected) => {
            FinishTakeOutcome::ActionRejected(ActionRejected::new(details(e, phase)?))
        }
        (_, Class::DeviceUnavailable) => {
            FinishTakeOutcome::DeviceUnavailable(DeviceUnavailable::new(details(e, phase)?, None))
        }
        _ => FinishTakeOutcome::StorageProblem(storage(e, phase)?),
    })
}

// ## 録る順

#[derive(InputObject, Debug)]
struct ChooseRecordingOrderInput {
    lease: ProjectLease,
    operation_id: OperationId,
    mode: RecordingOrderMode,
}

#[derive(SimpleObject, Debug)]
struct ChooseRecordingOrderPayload {
    receipt: MutationReceipt,
    outcome: ChooseRecordingOrderOutcome,
}

#[derive(Union, Debug)]
enum ChooseRecordingOrderOutcome {
    RecordingOrderChosen(RecordingOrderChosen),
    ProjectLeaseExpired(ProjectLeaseExpired),
    OperationIdReused(OperationIdReused),
}

#[derive(Debug)]
struct RecordingOrderChosen {
    lease: ProjectLease,
}

#[Object]
impl RecordingOrderChosen {
    async fn order(&self, ctx: &Context<'_>) -> Result<RecordingOrder> {
        Ok(RecordingOrder(reread(ctx, &self.lease)?))
    }
}

// ## 採用

#[derive(InputObject, Debug)]
struct AdoptTakeInput {
    lease: ProjectLease,
    operation_id: OperationId,
    base_revision: Revision,
    row: RowId,
    take: TakeId,
}

#[derive(SimpleObject, Debug)]
struct AdoptTakePayload {
    receipt: MutationReceipt,
    outcome: AdoptTakeOutcome,
}

#[derive(Union, Debug)]
enum AdoptTakeOutcome {
    TakeAdopted(TakeAdopted),
    RevisionConflict(RevisionConflict),
    ReferenceNotFound(ReferenceNotFound),
    ActionRejected(ActionRejected),
    ProjectLeaseExpired(ProjectLeaseExpired),
    OperationIdReused(OperationIdReused),
}

#[derive(Debug)]
struct TakeAdopted {
    lease: ProjectLease,
    row: RowId,
}

#[Object]
impl TakeAdopted {
    async fn row(&self, ctx: &Context<'_>) -> Result<RecordingRow> {
        let session = reread(ctx, &self.lease)?;
        RecordingRow::find(&session, &self.row.0)?.ok_or_else(|| vanished().into())
    }
}

/// 採用できなかった理由。 書けなかったことを表す枝は無い。
fn not_adopted(e: &HostFailure, phase: &'static str) -> Mapped<AdoptTakeOutcome> {
    Ok(match (e.code, e.class) {
        ("ledger.unknown_take", _) => {
            AdoptTakeOutcome::ReferenceNotFound(ReferenceNotFound::new(details(e, phase)?))
        }
        (_, Class::Rejected) => {
            AdoptTakeOutcome::ActionRejected(ActionRejected::new(details(e, phase)?))
        }
        _ => return Err(unhandled(e, phase)),
    })
}

// ## 名前

#[derive(InputObject, Debug)]
struct RenameTakeInput {
    lease: ProjectLease,
    operation_id: OperationId,
    take: TakeId,
    label: Option<String>,
}

#[derive(SimpleObject, Debug)]
struct RenameTakePayload {
    receipt: MutationReceipt,
    outcome: RenameTakeOutcome,
}

#[derive(Union, Debug)]
enum RenameTakeOutcome {
    TakeRenamed(TakeRenamed),
    ReferenceNotFound(ReferenceNotFound),
    ProjectLeaseExpired(ProjectLeaseExpired),
    OperationIdReused(OperationIdReused),
}

#[derive(Debug)]
struct TakeRenamed {
    lease: ProjectLease,
    take: i32,
}

#[Object]
impl TakeRenamed {
    async fn take(&self, ctx: &Context<'_>) -> Result<Take> {
        let session = reread(ctx, &self.lease)?;
        Take::find(&session, self.take)?.ok_or_else(|| vanished().into())
    }
}

// ## ガイドのテンポ

#[derive(InputObject, Debug)]
struct SetGuideTempoInput {
    lease: ProjectLease,
    operation_id: OperationId,
    bpm: i32,
}

#[derive(SimpleObject, Debug)]
struct SetGuideTempoPayload {
    receipt: MutationReceipt,
    outcome: SetGuideTempoOutcome,
}

#[derive(Union, Debug)]
enum SetGuideTempoOutcome {
    GuideTempoSet(GuideTempoSet),
    InvalidRequest(InvalidRequest),
    ActionRejected(ActionRejected),
    StorageProblem(StorageProblem),
    ProjectLeaseExpired(ProjectLeaseExpired),
    OperationIdReused(OperationIdReused),
}

#[derive(SimpleObject, Debug)]
struct GuideTempoSet {
    tempo: GuideTempo,
}

const OUT_OF_RANGE: &str = "recording.guide_tempo_out_of_range";

// ## 控えに載せる要求
//
// 意図の種類ごとに型を分ける。 同じ識別子を別の意図に使い回したことが、型の違いで分かる。

#[derive(Debug, PartialEq)]
struct Finish(Option<stored::CaptureId>);

#[derive(Debug, PartialEq)]
struct ChooseOrder(Mode);

#[derive(Debug, PartialEq)]
struct Adopt(Option<AdoptRequest>);

#[derive(Debug, PartialEq)]
struct Rename {
    take: Option<i32>,
    label: Option<String>,
}

#[derive(Debug, PartialEq)]
struct SetTempo(i32);

#[derive(Debug, Default)]
pub(crate) struct RecordingMutation;

#[Object]
impl RecordingMutation {
    async fn start_take(
        &self,
        ctx: &Context<'_>,
        input: StartTakeInput,
    ) -> Result<StartTakePayload> {
        let outcome = match start(ctx.data::<Services>()?, &input) {
            Ok(capture) => StartTakeOutcome::TakeStarted(TakeStarted {
                capture: Capture::of(capture),
            }),
            Err(e) => not_started(&e, "recording.start_take")?,
        };
        Ok(StartTakePayload { outcome })
    }

    async fn finish_take(
        &self,
        ctx: &Context<'_>,
        input: FinishTakeInput,
    ) -> Result<FinishTakePayload> {
        const PHASE: &str = "recording.finish_take";
        let services = ctx.data::<Services>()?;
        let operation = input.operation_id.0.clone();
        let settled = settle(
            services,
            &input.lease.0,
            input.operation_id.clone(),
            PHASE,
            Finish(stored::CaptureId::parse(&input.capture.0)),
            |lease, Finish(capture)| match capture {
                Some(capture) => services.recording.finish(lease, &operation, capture),
                // 読めない識別子が指す録音は無い。
                None => Err(unread_as(services, lease, stored::unknown_capture())),
            },
        )?;
        let (receipt, outcome) = match settled {
            Settled::Answered(answer, mut receipt) => {
                let outcome = match answer {
                    FinishAnswer::Committed { take, replayed } => {
                        receipt.replayed |= replayed;
                        FinishTakeOutcome::TakeCommitted(TakeCommitted {
                            lease: input.lease,
                            take,
                        })
                    }
                    FinishAnswer::OperationIdReused => {
                        let (problem, first) =
                            reused(input.operation_id, Some(receipt.revision.0), PHASE)?;
                        receipt = first;
                        FinishTakeOutcome::OperationIdReused(problem)
                    }
                    FinishAnswer::CaptureClosed => {
                        FinishTakeOutcome::ActionRejected(ActionRejected::new(Details::stated(
                            "recording.capture_closed",
                            Class::Rejected,
                            "この録音はもう閉じている",
                            PHASE,
                        )?))
                    }
                    FinishAnswer::RecoveryRequired => {
                        let left = Stated {
                            code: "recording.recovery_required",
                            class: Class::Corrupt,
                            message: "途中で止まった録音が残っている。採るか捨てるかを選んでほしい",
                        };
                        FinishTakeOutcome::RecoveryRequired(RecoveryRequired::new(
                            Details::expected(&left, Outcome::NotCommitted, PHASE)?,
                        ))
                    }
                };
                (receipt, outcome)
            }
            Settled::Reused(p, receipt) => (receipt, FinishTakeOutcome::OperationIdReused(p)),
            Settled::Expired(p, receipt) => (receipt, FinishTakeOutcome::ProjectLeaseExpired(p)),
            Settled::Failed(e, receipt) => (receipt, not_finished(&e, PHASE)?),
        };
        Ok(FinishTakePayload { receipt, outcome })
    }

    async fn choose_recording_order(
        &self,
        ctx: &Context<'_>,
        input: ChooseRecordingOrderInput,
    ) -> Result<ChooseRecordingOrderPayload> {
        const PHASE: &str = "recording.choose_order";
        let services = ctx.data::<Services>()?;
        let settled = settle(
            services,
            &input.lease.0,
            input.operation_id,
            PHASE,
            ChooseOrder(input.mode.into()),
            |_, ChooseOrder(mode)| {
                let (runtime, lease) = services.project(&input.lease.0)?;
                choose_order(&mut *runtime.writer(&lease)?, *mode)
            },
        )?;
        let (receipt, outcome) = match settled {
            Settled::Answered((), receipt) => (
                receipt,
                ChooseRecordingOrderOutcome::RecordingOrderChosen(RecordingOrderChosen {
                    lease: input.lease,
                }),
            ),
            Settled::Reused(p, receipt) => {
                (receipt, ChooseRecordingOrderOutcome::OperationIdReused(p))
            }
            Settled::Expired(p, receipt) => {
                (receipt, ChooseRecordingOrderOutcome::ProjectLeaseExpired(p))
            }
            Settled::Failed(e, _) => return Err(unhandled(&e, PHASE).into()),
        };
        Ok(ChooseRecordingOrderPayload { receipt, outcome })
    }

    async fn adopt_take(
        &self,
        ctx: &Context<'_>,
        input: AdoptTakeInput,
    ) -> Result<AdoptTakePayload> {
        const PHASE: &str = "recording.adopt_take";
        let services = ctx.data::<Services>()?;
        let row = input.row.clone();
        let settled = settle(
            services,
            &input.lease.0,
            input.operation_id,
            PHASE,
            Adopt(take_id(&input.take).map(|take| AdoptRequest {
                base_revision: input.base_revision.0,
                row: input.row.0,
                take,
            })),
            |lease, Adopt(request)| match request {
                Some(request) => services.recording.adopt(lease, request),
                None => Err(unread_as(services, lease, stored::unknown_take())),
            },
        )?;
        let (receipt, outcome) = match settled {
            Settled::Answered(Based::Ran(()), receipt) => (
                receipt,
                AdoptTakeOutcome::TakeAdopted(TakeAdopted {
                    lease: input.lease,
                    row,
                }),
            ),
            Settled::Answered(Based::Stale { expected, actual }, receipt) => (
                receipt,
                AdoptTakeOutcome::RevisionConflict(stale(
                    "project.revision_conflict",
                    "読んだあとに中身が変わった。読み直してほしい",
                    expected,
                    actual.to_string(),
                    PHASE,
                )?),
            ),
            Settled::Reused(p, receipt) => (receipt, AdoptTakeOutcome::OperationIdReused(p)),
            Settled::Expired(p, receipt) => (receipt, AdoptTakeOutcome::ProjectLeaseExpired(p)),
            Settled::Failed(e, receipt) => (receipt, not_adopted(&e, PHASE)?),
        };
        Ok(AdoptTakePayload { receipt, outcome })
    }

    async fn rename_take(
        &self,
        ctx: &Context<'_>,
        input: RenameTakeInput,
    ) -> Result<RenameTakePayload> {
        const PHASE: &str = "recording.rename_take";
        let services = ctx.data::<Services>()?;
        let settled = settle(
            services,
            &input.lease.0,
            input.operation_id,
            PHASE,
            Rename {
                take: take_id(&input.take),
                label: input.label,
            },
            |lease, Rename { take, label }| {
                let Some(take) = *take else {
                    return Err(unread_as(services, lease, stored::unknown_take()));
                };
                let (runtime, lease) = services.project(&input.lease.0)?;
                let renamed = rename_take(&mut *runtime.writer(&lease)?, take, label.as_deref())?;
                Ok(renamed.map(|()| take))
            },
        )?;
        let (receipt, outcome) = match settled {
            Settled::Answered(take, receipt) => (
                receipt,
                RenameTakeOutcome::TakeRenamed(TakeRenamed {
                    lease: input.lease,
                    take,
                }),
            ),
            Settled::Reused(p, receipt) => (receipt, RenameTakeOutcome::OperationIdReused(p)),
            Settled::Expired(p, receipt) => (receipt, RenameTakeOutcome::ProjectLeaseExpired(p)),
            Settled::Failed(e, receipt) if e.code == "ledger.unknown_take" => (
                receipt,
                RenameTakeOutcome::ReferenceNotFound(ReferenceNotFound::new(details(&e, PHASE)?)),
            ),
            Settled::Failed(e, _) => return Err(unhandled(&e, PHASE).into()),
        };
        Ok(RenameTakePayload { receipt, outcome })
    }

    async fn set_guide_tempo(
        &self,
        ctx: &Context<'_>,
        input: SetGuideTempoInput,
    ) -> Result<SetGuideTempoPayload> {
        const PHASE: &str = "recording.set_guide_tempo";
        let services = ctx.data::<Services>()?;
        let settled = settle(
            services,
            &input.lease.0,
            input.operation_id,
            PHASE,
            SetTempo(input.bpm),
            |lease, SetTempo(bpm)| match Tempo::new(*bpm) {
                Some(tempo) => Ok(services
                    .recording
                    .set_guide_tempo(lease, tempo)?
                    .map(|()| Some(tempo))),
                None => Ok(unread(services, lease, None)),
            },
        )?;
        let (receipt, outcome) = match settled {
            Settled::Answered(Some(tempo), receipt) => (
                receipt,
                SetGuideTempoOutcome::GuideTempoSet(GuideTempoSet {
                    tempo: GuideTempo::of(tempo),
                }),
            ),
            Settled::Answered(None, receipt) => (
                receipt,
                SetGuideTempoOutcome::InvalidRequest(invalid(
                    OUT_OF_RANGE,
                    "bpm",
                    OUT_OF_RANGE,
                    PHASE,
                )?),
            ),
            Settled::Reused(p, receipt) => (receipt, SetGuideTempoOutcome::OperationIdReused(p)),
            Settled::Expired(p, receipt) => (receipt, SetGuideTempoOutcome::ProjectLeaseExpired(p)),
            Settled::Failed(e, receipt) if e.class == Class::Rejected => (
                receipt,
                SetGuideTempoOutcome::ActionRejected(ActionRejected::new(details(&e, PHASE)?)),
            ),
            Settled::Failed(e, receipt) => (
                receipt,
                SetGuideTempoOutcome::StorageProblem(storage(&e, PHASE)?),
            ),
        };
        Ok(SetGuideTempoPayload { receipt, outcome })
    }
}
