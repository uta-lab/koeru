//! サブバンクの枠（`recording.graphql` の枠の型と意図、`DEC-SN979J`）。
//!
//! 録音の意図とは別に置く。 断り方は旧いコマンド（`koeru-app` の `commands/subbank.rs`）と同じ。

use async_graphql::{Context, InputObject, Object, Result, SimpleObject, Union};
use koeru_failure::{Class, Outcome};
use koeru_model::id::SubbankId as Id;
use koeru_runtime::host::Based;
use koeru_runtime::subbank::{
    AddRequest, RemoveRequest, ReorderRequest, ReviseRequest, SubbankDenied, SubbankRefusal,
    SubbankRemoval, SubbankSummary, ToneRangeRequest, Violation, unknown_subbank,
};

use crate::Services;
use crate::intent::{Settled, invalid, settle, stale, storage, unapplied};
use crate::problem::{
    ActionRejected, Details, InvalidRequest, MutationReceipt, OperationIdReused,
    ProjectLeaseExpired, ReferenceNotFound, ResourceBusy, RevisionConflict, StorageProblem,
    SubbankConflict, Unexpected,
};
use crate::scalars::{MethodPresetId, OperationId, ProjectLease, Revision, SubbankId};
use crate::shared::{RecordingMethod, Tone};

/// `InvalidRequest` の code。
const INVALID: &str = "subbank.invalid_input";

#[derive(SimpleObject, Debug, Clone)]
pub(crate) struct ToneRange {
    pub(crate) low: Tone,
    pub(crate) high: Tone,
    pub(crate) edited: bool,
}

#[derive(SimpleObject, Debug, Clone)]
struct SubbankProgress {
    recorded_rows: i32,
    rows: i32,
    remaining_seconds: i32,
}

/// 画面に出す枠の1つ。
#[derive(SimpleObject, Debug, Clone)]
pub(crate) struct Subbank {
    id: SubbankId,
    voice_color: Option<String>,
    method: RecordingMethod,
    preset: Option<MethodPresetId>,
    tone: Tone,
    tone_range: ToneRange,
    progress: SubbankProgress,
    has_takes: bool,
}

fn count(n: usize) -> i32 {
    i32::try_from(n).unwrap_or(i32::MAX)
}

impl Subbank {
    pub(crate) fn of(s: &SubbankSummary) -> Self {
        #[allow(
            clippy::cast_possible_truncation,
            reason = "見積もりの秒は i32 に収まる。端数は旧い口と同じく切り捨てる"
        )]
        let remaining_seconds = s.remaining_seconds.max(0.0) as i32;
        Self {
            id: SubbankId(s.id.to_string()),
            voice_color: s.voice_color.as_ref().map(|c| c.as_str().to_owned()),
            method: s.method.into(),
            preset: s.preset_id.clone().map(MethodPresetId),
            tone: Tone::of(s.tone),
            tone_range: ToneRange {
                low: Tone::of(s.range.low),
                high: Tone::of(s.range.high),
                edited: s.range_edited,
            },
            progress: SubbankProgress {
                recorded_rows: count(s.recorded_rows),
                rows: count(s.rows),
                remaining_seconds,
            },
            has_takes: s.takes > 0,
        }
    }
}

fn all(subbanks: &[SubbankSummary]) -> Vec<Subbank> {
    subbanks.iter().map(Subbank::of).collect()
}

/// 指した枠の識別子を読む。 読めない識別子は、この版に無いものとして扱う。
pub(crate) fn subbank_id(s: &str) -> Option<Id> {
    s.parse().ok().map(Id::new)
}

// ## 断りの形

fn not_found(phase: &'static str) -> std::result::Result<ReferenceNotFound, Unexpected> {
    let e = unknown_subbank();
    Ok(ReferenceNotFound::new(Details::expected(
        &e, e.outcome, phase,
    )?))
}

fn conflict(existing: Id, phase: &'static str) -> std::result::Result<SubbankConflict, Unexpected> {
    Ok(SubbankConflict::new(
        Details::stated(
            "subbank.conflict",
            Class::Conflict,
            "同じ声色・方式・収録音階の枠がもうある",
            phase,
        )?,
        SubbankId(existing.to_string()),
    ))
}

fn violation(v: Violation, phase: &'static str) -> std::result::Result<InvalidRequest, Unexpected> {
    invalid(INVALID, v.field, v.code, phase)
}

/// その操作の union に無い断りが来た。 実装の欠陥で、結果ではない（`DEC-F4THVT`）。
fn unexpected(phase: &'static str) -> Unexpected {
    Unexpected::of(
        &crate::problem::Stated {
            code: "subbank.unexpected_refusal",
            class: Class::Internal,
            message: "枠の操作が想定していない理由で断られた",
        },
        Outcome::NotCommitted,
        phase,
    )
}

fn rejected(
    r: &SubbankRefusal,
    phase: &'static str,
) -> std::result::Result<ActionRejected, Unexpected> {
    let (code, message) = match r {
        SubbankRefusal::MethodLocked => {
            ("subbank.method_locked", "録ってある枠の方式は変えられない")
        }
        SubbankRefusal::Recording => (
            "subbank.recording",
            "録っている途中は変えられない。録り終えてからにしてほしい",
        ),
        SubbankRefusal::RecoveryPending => (
            "subbank.recovery_pending",
            "復旧候補が残っている。採るか捨ててからにしてほしい",
        ),
        _ => return Err(unexpected(phase)),
    };
    Ok(ActionRejected::new(Details::stated(
        code,
        Class::Rejected,
        message,
        phase,
    )?))
}

fn stale_revision(
    expected: String,
    actual: String,
    phase: &'static str,
) -> std::result::Result<RevisionConflict, Unexpected> {
    stale(
        "project.revision_conflict",
        "読んだあとに中身が変わった。読み直してほしい",
        expected,
        actual,
        phase,
    )
}

// ## 足す

#[derive(InputObject, Debug)]
struct AddSubbankInput {
    lease: ProjectLease,
    operation_id: OperationId,
    voice_color: Option<String>,
    preset: MethodPresetId,
    tone: i32,
    after: Option<SubbankId>,
}

#[derive(SimpleObject, Debug)]
struct AddSubbankPayload {
    receipt: MutationReceipt,
    outcome: AddSubbankOutcome,
}

#[derive(SimpleObject, Debug)]
struct SubbankAdded {
    subbank: Subbank,
}

#[derive(Union, Debug)]
enum AddSubbankOutcome {
    SubbankAdded(SubbankAdded),
    SubbankConflict(SubbankConflict),
    ReferenceNotFound(ReferenceNotFound),
    InvalidRequest(InvalidRequest),
    StorageProblem(StorageProblem),
    ProjectLeaseExpired(ProjectLeaseExpired),
    OperationIdReused(OperationIdReused),
}

// ## 付け替える

#[derive(InputObject, Debug)]
struct ReviseSubbankInput {
    lease: ProjectLease,
    operation_id: OperationId,
    base_revision: Revision,
    subbank: SubbankId,
    voice_color: Option<String>,
    clear_voice_color: Option<bool>,
    tone: Option<i32>,
    preset: Option<MethodPresetId>,
}

#[derive(SimpleObject, Debug)]
struct ReviseSubbankPayload {
    receipt: MutationReceipt,
    outcome: ReviseSubbankOutcome,
}

#[derive(SimpleObject, Debug)]
struct SubbankRevised {
    subbank: Subbank,
}

#[derive(Union, Debug)]
enum ReviseSubbankOutcome {
    SubbankRevised(SubbankRevised),
    SubbankConflict(SubbankConflict),
    RevisionConflict(RevisionConflict),
    ActionRejected(ActionRejected),
    ReferenceNotFound(ReferenceNotFound),
    InvalidRequest(InvalidRequest),
    StorageProblem(StorageProblem),
    ProjectLeaseExpired(ProjectLeaseExpired),
    OperationIdReused(OperationIdReused),
}

// ## 並べ替える

#[derive(InputObject, Debug)]
struct ReorderSubbanksInput {
    lease: ProjectLease,
    operation_id: OperationId,
    base_revision: Revision,
    order: Vec<SubbankId>,
}

#[derive(SimpleObject, Debug)]
struct ReorderSubbanksPayload {
    receipt: MutationReceipt,
    outcome: ReorderSubbanksOutcome,
}

#[derive(SimpleObject, Debug)]
struct SubbanksReordered {
    subbanks: Vec<Subbank>,
}

#[derive(Union, Debug)]
enum ReorderSubbanksOutcome {
    SubbanksReordered(SubbanksReordered),
    RevisionConflict(RevisionConflict),
    InvalidRequest(InvalidRequest),
    StorageProblem(StorageProblem),
    ProjectLeaseExpired(ProjectLeaseExpired),
    OperationIdReused(OperationIdReused),
}

// ## 担当音域

#[derive(InputObject, Debug, Clone, Copy)]
pub(crate) struct ToneRangeInput {
    pub(crate) low: i32,
    pub(crate) high: i32,
}

#[derive(InputObject, Debug)]
struct SetSubbankToneRangeInput {
    lease: ProjectLease,
    operation_id: OperationId,
    base_revision: Revision,
    subbank: SubbankId,
    range: Option<ToneRangeInput>,
}

#[derive(SimpleObject, Debug)]
struct SetSubbankToneRangePayload {
    receipt: MutationReceipt,
    outcome: SetSubbankToneRangeOutcome,
}

#[derive(SimpleObject, Debug)]
struct SubbankToneRangeSet {
    subbanks: Vec<Subbank>,
}

#[derive(Union, Debug)]
enum SetSubbankToneRangeOutcome {
    SubbankToneRangeSet(SubbankToneRangeSet),
    RevisionConflict(RevisionConflict),
    ActionRejected(ActionRejected),
    ReferenceNotFound(ReferenceNotFound),
    InvalidRequest(InvalidRequest),
    StorageProblem(StorageProblem),
    ProjectLeaseExpired(ProjectLeaseExpired),
    OperationIdReused(OperationIdReused),
}

// ## 消す

#[derive(InputObject, Debug)]
struct RemoveSubbankInput {
    lease: ProjectLease,
    operation_id: OperationId,
    base_revision: Revision,
    subbank: SubbankId,
    acknowledged_takes: i32,
}

#[derive(SimpleObject, Debug)]
struct RemoveSubbankPayload {
    receipt: MutationReceipt,
    outcome: RemoveSubbankOutcome,
}

#[derive(SimpleObject, Debug)]
struct SubbankRemoved {
    subbank: SubbankId,
    removed_takes: i32,
}

#[derive(Union, Debug)]
enum RemoveSubbankOutcome {
    SubbankRemoved(SubbankRemoved),
    RevisionConflict(RevisionConflict),
    ActionRejected(ActionRejected),
    ResourceBusy(ResourceBusy),
    ReferenceNotFound(ReferenceNotFound),
    StorageProblem(StorageProblem),
    ProjectLeaseExpired(ProjectLeaseExpired),
    OperationIdReused(OperationIdReused),
}

#[derive(Debug, Default)]
pub(crate) struct SubbankMutation;

#[Object]
impl SubbankMutation {
    async fn add_subbank(
        &self,
        ctx: &Context<'_>,
        input: AddSubbankInput,
    ) -> Result<AddSubbankPayload> {
        const PHASE: &str = "subbank.add";
        let services = ctx.data::<Services>()?;
        let after = match input.after.as_ref().map(|id| subbank_id(&id.0)) {
            None => None,
            Some(Some(id)) => Some(id),
            Some(None) => {
                return Ok(AddSubbankPayload {
                    receipt: unapplied(services, &input.lease.0, input.operation_id),
                    outcome: AddSubbankOutcome::ReferenceNotFound(not_found(PHASE)?),
                });
            }
        };
        let request = AddRequest {
            voice_color: input.voice_color,
            preset: input.preset.0,
            tone: input.tone,
            after,
        };
        let settled = settle(
            services,
            &input.lease.0,
            input.operation_id,
            PHASE,
            request,
            |lease, r| services.subbanks.add(lease, r),
        )?;
        let (receipt, outcome) = match settled {
            Settled::Answered(answer, receipt) => {
                let outcome = match answer {
                    Ok(s) => AddSubbankOutcome::SubbankAdded(SubbankAdded {
                        subbank: Subbank::of(&s),
                    }),
                    Err(SubbankDenied::Invalid(v)) => {
                        AddSubbankOutcome::InvalidRequest(violation(v, PHASE)?)
                    }
                    Err(SubbankDenied::Refused(SubbankRefusal::Conflict { existing })) => {
                        AddSubbankOutcome::SubbankConflict(conflict(existing, PHASE)?)
                    }
                    Err(SubbankDenied::Refused(SubbankRefusal::UnknownSubbank)) => {
                        AddSubbankOutcome::ReferenceNotFound(not_found(PHASE)?)
                    }
                    Err(SubbankDenied::Refused(_)) => return Err(unexpected(PHASE).into()),
                };
                (receipt, outcome)
            }
            Settled::Reused(p, receipt) => (receipt, AddSubbankOutcome::OperationIdReused(p)),
            Settled::Expired(p, receipt) => (receipt, AddSubbankOutcome::ProjectLeaseExpired(p)),
            Settled::Failed(e, receipt) => (
                receipt,
                AddSubbankOutcome::StorageProblem(storage(&e, PHASE)?),
            ),
        };
        Ok(AddSubbankPayload { receipt, outcome })
    }

    async fn revise_subbank(
        &self,
        ctx: &Context<'_>,
        input: ReviseSubbankInput,
    ) -> Result<ReviseSubbankPayload> {
        const PHASE: &str = "subbank.revise";
        let services = ctx.data::<Services>()?;
        let Some(subbank) = subbank_id(&input.subbank.0) else {
            return Ok(ReviseSubbankPayload {
                receipt: unapplied(services, &input.lease.0, input.operation_id),
                outcome: ReviseSubbankOutcome::ReferenceNotFound(not_found(PHASE)?),
            });
        };
        let request = ReviseRequest {
            base_revision: input.base_revision.0,
            subbank,
            voice_color: input.voice_color,
            clear_voice_color: input.clear_voice_color.unwrap_or(false),
            tone: input.tone,
            preset: input.preset.map(|p| p.0),
        };
        let settled = settle(
            services,
            &input.lease.0,
            input.operation_id,
            PHASE,
            request,
            |lease, r| services.subbanks.revise(lease, r),
        )?;
        let (receipt, outcome) = match settled {
            Settled::Answered(answer, receipt) => {
                let outcome = match answer {
                    Based::Stale { expected, actual } => ReviseSubbankOutcome::RevisionConflict(
                        stale_revision(expected, actual.as_i64().to_string(), PHASE)?,
                    ),
                    Based::Ran(Ok(s)) => ReviseSubbankOutcome::SubbankRevised(SubbankRevised {
                        subbank: Subbank::of(&s),
                    }),
                    Based::Ran(Err(SubbankDenied::Invalid(v))) => {
                        ReviseSubbankOutcome::InvalidRequest(violation(v, PHASE)?)
                    }
                    Based::Ran(Err(SubbankDenied::Refused(r))) => match r {
                        SubbankRefusal::Conflict { existing } => {
                            ReviseSubbankOutcome::SubbankConflict(conflict(existing, PHASE)?)
                        }
                        SubbankRefusal::UnknownSubbank => {
                            ReviseSubbankOutcome::ReferenceNotFound(not_found(PHASE)?)
                        }
                        r => ReviseSubbankOutcome::ActionRejected(rejected(&r, PHASE)?),
                    },
                };
                (receipt, outcome)
            }
            Settled::Reused(p, receipt) => (receipt, ReviseSubbankOutcome::OperationIdReused(p)),
            Settled::Expired(p, receipt) => (receipt, ReviseSubbankOutcome::ProjectLeaseExpired(p)),
            Settled::Failed(e, receipt) => (
                receipt,
                ReviseSubbankOutcome::StorageProblem(storage(&e, PHASE)?),
            ),
        };
        Ok(ReviseSubbankPayload { receipt, outcome })
    }

    async fn reorder_subbanks(
        &self,
        ctx: &Context<'_>,
        input: ReorderSubbanksInput,
    ) -> Result<ReorderSubbanksPayload> {
        const PHASE: &str = "subbank.reorder";
        let services = ctx.data::<Services>()?;
        let bad_order = || invalid(INVALID, "order", "subbank.bad_order", PHASE);
        let Some(order) = input
            .order
            .iter()
            .map(|id| subbank_id(&id.0))
            .collect::<Option<Vec<_>>>()
        else {
            return Ok(ReorderSubbanksPayload {
                receipt: unapplied(services, &input.lease.0, input.operation_id),
                outcome: ReorderSubbanksOutcome::InvalidRequest(bad_order()?),
            });
        };
        let request = ReorderRequest {
            base_revision: input.base_revision.0,
            order,
        };
        let settled = settle(
            services,
            &input.lease.0,
            input.operation_id,
            PHASE,
            request,
            |lease, r| services.subbanks.reorder(lease, r),
        )?;
        let (receipt, outcome) = match settled {
            Settled::Answered(answer, receipt) => {
                let outcome = match answer {
                    Based::Stale { expected, actual } => ReorderSubbanksOutcome::RevisionConflict(
                        stale_revision(expected, actual.as_i64().to_string(), PHASE)?,
                    ),
                    Based::Ran(Ok(s)) => {
                        ReorderSubbanksOutcome::SubbanksReordered(SubbanksReordered {
                            subbanks: all(&s),
                        })
                    }
                    Based::Ran(Err(SubbankDenied::Refused(SubbankRefusal::BadOrder))) => {
                        ReorderSubbanksOutcome::InvalidRequest(bad_order()?)
                    }
                    Based::Ran(Err(SubbankDenied::Invalid(v))) => {
                        ReorderSubbanksOutcome::InvalidRequest(violation(v, PHASE)?)
                    }
                    Based::Ran(Err(SubbankDenied::Refused(_))) => {
                        return Err(unexpected(PHASE).into());
                    }
                };
                (receipt, outcome)
            }
            Settled::Reused(p, receipt) => (receipt, ReorderSubbanksOutcome::OperationIdReused(p)),
            Settled::Expired(p, receipt) => {
                (receipt, ReorderSubbanksOutcome::ProjectLeaseExpired(p))
            }
            Settled::Failed(e, receipt) => (
                receipt,
                ReorderSubbanksOutcome::StorageProblem(storage(&e, PHASE)?),
            ),
        };
        Ok(ReorderSubbanksPayload { receipt, outcome })
    }

    async fn set_subbank_tone_range(
        &self,
        ctx: &Context<'_>,
        input: SetSubbankToneRangeInput,
    ) -> Result<SetSubbankToneRangePayload> {
        const PHASE: &str = "subbank.set_tone_range";
        let services = ctx.data::<Services>()?;
        let Some(subbank) = subbank_id(&input.subbank.0) else {
            return Ok(SetSubbankToneRangePayload {
                receipt: unapplied(services, &input.lease.0, input.operation_id),
                outcome: SetSubbankToneRangeOutcome::ReferenceNotFound(not_found(PHASE)?),
            });
        };
        let request = ToneRangeRequest {
            base_revision: input.base_revision.0,
            subbank,
            range: input.range.map(|r| (r.low, r.high)),
        };
        let settled = settle(
            services,
            &input.lease.0,
            input.operation_id,
            PHASE,
            request,
            |lease, r| services.subbanks.set_tone_range(lease, r),
        )?;
        let (receipt, outcome) = match settled {
            Settled::Answered(answer, receipt) => {
                let outcome = match answer {
                    Based::Stale { expected, actual } => {
                        SetSubbankToneRangeOutcome::RevisionConflict(stale_revision(
                            expected,
                            actual.as_i64().to_string(),
                            PHASE,
                        )?)
                    }
                    Based::Ran(Ok(changed)) => {
                        SetSubbankToneRangeOutcome::SubbankToneRangeSet(SubbankToneRangeSet {
                            subbanks: all(&changed),
                        })
                    }
                    Based::Ran(Err(SubbankDenied::Invalid(v))) => {
                        SetSubbankToneRangeOutcome::InvalidRequest(violation(v, PHASE)?)
                    }
                    Based::Ran(Err(SubbankDenied::Refused(r))) => match r {
                        SubbankRefusal::UnknownSubbank => {
                            SetSubbankToneRangeOutcome::ReferenceNotFound(not_found(PHASE)?)
                        }
                        r => SetSubbankToneRangeOutcome::ActionRejected(rejected(&r, PHASE)?),
                    },
                };
                (receipt, outcome)
            }
            Settled::Reused(p, receipt) => {
                (receipt, SetSubbankToneRangeOutcome::OperationIdReused(p))
            }
            Settled::Expired(p, receipt) => {
                (receipt, SetSubbankToneRangeOutcome::ProjectLeaseExpired(p))
            }
            Settled::Failed(e, receipt) => (
                receipt,
                SetSubbankToneRangeOutcome::StorageProblem(storage(&e, PHASE)?),
            ),
        };
        Ok(SetSubbankToneRangePayload { receipt, outcome })
    }

    async fn remove_subbank(
        &self,
        ctx: &Context<'_>,
        input: RemoveSubbankInput,
    ) -> Result<RemoveSubbankPayload> {
        const PHASE: &str = "subbank.remove";
        let services = ctx.data::<Services>()?;
        let Some(subbank) = subbank_id(&input.subbank.0) else {
            return Ok(RemoveSubbankPayload {
                receipt: unapplied(services, &input.lease.0, input.operation_id),
                outcome: RemoveSubbankOutcome::ReferenceNotFound(not_found(PHASE)?),
            });
        };
        let request = RemoveRequest {
            base_revision: input.base_revision.0,
            subbank,
            // 負の数はどの枠の本数とも合わない。 版を読み直させる。
            acknowledged_takes: usize::try_from(input.acknowledged_takes).unwrap_or(usize::MAX),
        };
        let settled = settle(
            services,
            &input.lease.0,
            input.operation_id,
            PHASE,
            request,
            |lease, r| services.subbanks.remove(lease, r),
        )?;
        let (receipt, outcome) = match settled {
            Settled::Answered(answer, receipt) => {
                let outcome = match answer {
                    Based::Stale { expected, actual } => RemoveSubbankOutcome::RevisionConflict(
                        stale_revision(expected, actual.as_i64().to_string(), PHASE)?,
                    ),
                    Based::Ran(Ok(SubbankRemoval {
                        subbank,
                        removed_takes,
                    })) => RemoveSubbankOutcome::SubbankRemoved(SubbankRemoved {
                        subbank: SubbankId(subbank.to_string()),
                        removed_takes: count(removed_takes),
                    }),
                    Based::Ran(Err(SubbankDenied::Refused(r))) => match r {
                        SubbankRefusal::UnknownSubbank => {
                            RemoveSubbankOutcome::ReferenceNotFound(not_found(PHASE)?)
                        }
                        // 消えるテイクの数が、本人に示した数と違う。 版を読み直させる。
                        SubbankRefusal::TakesChanged { .. } => {
                            let now = receipt.revision.0.clone();
                            RemoveSubbankOutcome::RevisionConflict(stale(
                                "subbank.takes_changed",
                                "消えるテイクの数が変わった。読み直してほしい",
                                now.clone(),
                                now,
                                PHASE,
                            )?)
                        }
                        r => RemoveSubbankOutcome::ActionRejected(rejected(&r, PHASE)?),
                    },
                    Based::Ran(Err(SubbankDenied::Invalid(_))) => {
                        return Err(unexpected(PHASE).into());
                    }
                };
                (receipt, outcome)
            }
            Settled::Reused(p, receipt) => (receipt, RemoveSubbankOutcome::OperationIdReused(p)),
            Settled::Expired(p, receipt) => (receipt, RemoveSubbankOutcome::ProjectLeaseExpired(p)),
            Settled::Failed(e, receipt) if e.class == Class::Busy => (
                receipt,
                RemoveSubbankOutcome::ResourceBusy(ResourceBusy::new(Details::expected(
                    &e, e.outcome, PHASE,
                )?)),
            ),
            Settled::Failed(e, receipt) => (
                receipt,
                RemoveSubbankOutcome::StorageProblem(storage(&e, PHASE)?),
            ),
        };
        Ok(RemoveSubbankPayload { receipt, outcome })
    }
}
