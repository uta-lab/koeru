//! 編集の区間と、境界の編集（`editor.graphql`、`DEC-VGD9QK`）。
//!
//! 製品にあるのは通常モードだけ。 上級モード、一括編集、undo は M6 で、まだ実装していない。

use std::sync::Arc;

use async_graphql::{Context, Enum, InputObject, Object, Result, SimpleObject, Union};
use koeru_failure::{Class, Outcome};
use koeru_model::oto::Violation;
use koeru_runtime::editing;
use koeru_runtime::host::{Applied, HostFailure};
use koeru_runtime::review::EntryChange;
use koeru_runtime::{ProjectLease as Lease, ProjectRuntime, RuntimeError};

use crate::Services;
use crate::intent::{settle, unread};
use crate::problem::{
    Details, EditingSessionEnded, MutationReceipt, ProjectLeaseExpired, ReferenceNotFound,
    Unexpected,
};
use crate::review::{
    BoundarySlot, Changed, EntryDenied, EntryOutcome, SettingEntry, change, concluded, reread_entry,
};
use crate::scalars::{
    EditingSessionId, EntryId, OperationId, ProjectLease, Revision, SamplePosition,
};

/// 編集の面。 区間は版に属さないので、貸与の実行時から引く。
#[derive(Debug)]
pub(crate) struct EditorFacet(pub(crate) Arc<ProjectRuntime>);

#[Object]
impl EditorFacet {
    async fn session(&self, id: EditingSessionId) -> Result<Option<EditingSession>> {
        let Ok(session) = id.0.parse() else {
            return Ok(None);
        };
        let open = self
            .0
            .is_editing(session)
            .map_err(|e| Unexpected::of(&e, Outcome::NotCommitted, "editor.read"))?;
        Ok(open.then(|| EditingSession::of(session)))
    }
}

#[derive(SimpleObject, Debug)]
struct EditingSession {
    id: EditingSessionId,
    mode: EditingMode,
    unconstrained: bool,
}

impl EditingSession {
    fn of(id: editing::EditingSessionId) -> Self {
        Self {
            id: EditingSessionId(id.to_string()),
            mode: EditingMode::Normal,
            unconstrained: false,
        }
    }
}

#[derive(Enum, Clone, Copy, Debug, PartialEq, Eq)]
enum EditingMode {
    Normal,
    Advanced,
}

/// 制約違反（`REQ-0SYJPZ`）。
#[derive(SimpleObject, Debug)]
struct ConstraintViolation {
    code: String,
    slots: Vec<BoundarySlot>,
}

impl ConstraintViolation {
    fn of(v: Violation) -> Self {
        Self {
            code: v.kind().to_owned(),
            slots: v.slots().iter().copied().map(Into::into).collect(),
        }
    }
}

/// 区間が開いているあいだに `run` を走らせる。 閉じていれば `None`。
///
/// 読めない識別子が指す区間は無い。
pub(crate) fn in_session<T>(
    services: &Services,
    lease: Lease,
    session: &EditingSessionId,
    run: impl FnOnce() -> std::result::Result<Applied<T>, HostFailure>,
) -> std::result::Result<Applied<Option<T>>, HostFailure> {
    let ran = match session.0.parse() {
        Ok(id) => services.opened(&lease)?.while_editing(id, run)?,
        Err(_) => None,
    };
    match ran {
        Some(answer) => Ok(answer?.map(Some)),
        None => Ok(unread(services, lease, None)),
    }
}

/// 区間がもう閉じている。
pub(crate) fn ended(phase: &'static str) -> std::result::Result<EditingSessionEnded, Unexpected> {
    Ok(EditingSessionEnded::new(Details::stated(
        "editor.session_ended",
        Class::Conflict,
        "この編集はもう終わっている",
        phase,
    )?))
}

/// 貸与を確かめて、区間の操作を走らせる。 確定を伴わないので、受領証は無い。
fn with_runtime<T>(
    ctx: &Context<'_>,
    lease: &ProjectLease,
    phase: &'static str,
    run: impl FnOnce(&ProjectRuntime) -> std::result::Result<T, RuntimeError>,
) -> Result<std::result::Result<T, ProjectLeaseExpired>> {
    let done = ctx
        .data::<Services>()?
        .project(&lease.0)
        .and_then(|(runtime, _)| run(&runtime));
    match done {
        Ok(value) => Ok(Ok(value)),
        Err(e @ RuntimeError::LeaseExpired) => Ok(Err(ProjectLeaseExpired::new(
            Details::expected(&e, Outcome::NotStarted, phase)?,
        ))),
        Err(e) => Err(Unexpected::of(&e, Outcome::NotStarted, phase).into()),
    }
}

// ## 区間を開く

#[derive(InputObject, Debug)]
struct BeginEditingInput {
    lease: ProjectLease,
}

#[derive(SimpleObject, Debug)]
struct BeginEditingPayload {
    outcome: BeginEditingOutcome,
}

#[derive(Union, Debug)]
enum BeginEditingOutcome {
    EditingBegan(EditingBegan),
    ProjectLeaseExpired(ProjectLeaseExpired),
}

#[derive(SimpleObject, Debug)]
struct EditingBegan {
    session: EditingSession,
}

// ## 区間を閉じる

#[derive(InputObject, Debug)]
struct EndEditingInput {
    lease: ProjectLease,
    session: EditingSessionId,
}

#[derive(SimpleObject, Debug)]
struct EndEditingPayload {
    outcome: EndEditingOutcome,
}

#[derive(Union, Debug)]
enum EndEditingOutcome {
    EditingEnded(EditingEnded),
    EditingSessionEnded(EditingSessionEnded),
    ProjectLeaseExpired(ProjectLeaseExpired),
}

#[derive(SimpleObject, Debug)]
struct EditingEnded {
    session: EditingSessionId,
}

// ## 境界を動かす

/// どの操作で動かしたか。 undo と上級モードが無いので、まだ扱いは変わらない。
#[derive(Enum, Clone, Copy, Debug, PartialEq, Eq)]
enum EditGesture {
    Drag,
    TypedValue,
    KeyAssign,
}

#[derive(InputObject, Debug)]
struct MoveBoundaryInput {
    lease: ProjectLease,
    session: EditingSessionId,
    operation_id: OperationId,
    base_revision: Revision,
    entry: EntryId,
    slot: BoundarySlot,
    position: SamplePosition,
    gesture: EditGesture,
}

#[derive(SimpleObject, Debug)]
struct MoveBoundaryPayload {
    receipt: MutationReceipt,
    outcome: MoveBoundaryOutcome,
}

#[derive(Union, Debug)]
enum MoveBoundaryOutcome {
    BoundaryMoved(BoundaryMoved),
    ReferenceNotFound(ReferenceNotFound),
    EditingSessionEnded(EditingSessionEnded),
    #[graphql(flatten)]
    Denied(EntryDenied),
}

#[derive(Debug)]
struct BoundaryMoved {
    lease: ProjectLease,
    entry: EntryId,
    violations: Vec<Violation>,
}

#[Object]
impl BoundaryMoved {
    async fn entry(&self, ctx: &Context<'_>) -> Result<SettingEntry> {
        reread_entry(ctx, &self.lease, &self.entry)
    }

    async fn violations(&self) -> Vec<ConstraintViolation> {
        self.violations
            .iter()
            .copied()
            .map(ConstraintViolation::of)
            .collect()
    }
}

// ## 推定へ戻す

#[derive(InputObject, Debug)]
struct RevertBoundaryInput {
    lease: ProjectLease,
    session: EditingSessionId,
    operation_id: OperationId,
    base_revision: Revision,
    entry: EntryId,
    slot: BoundarySlot,
}

#[derive(SimpleObject, Debug)]
struct RevertBoundaryPayload {
    receipt: MutationReceipt,
    outcome: RevertBoundaryOutcome,
}

#[derive(Union, Debug)]
enum RevertBoundaryOutcome {
    BoundaryReverted(BoundaryReverted),
    ReferenceNotFound(ReferenceNotFound),
    EditingSessionEnded(EditingSessionEnded),
    #[graphql(flatten)]
    Denied(EntryDenied),
}

#[derive(Debug)]
struct BoundaryReverted {
    lease: ProjectLease,
    entry: EntryId,
}

#[Object]
impl BoundaryReverted {
    async fn entry(&self, ctx: &Context<'_>) -> Result<SettingEntry> {
        reread_entry(ctx, &self.lease, &self.entry)
    }
}

// ## 控えに載せる要求

#[derive(Debug, PartialEq)]
struct Move {
    session: EditingSessionId,
    base: Revision,
    entry: EntryId,
    slot: BoundarySlot,
    position: SamplePosition,
    gesture: EditGesture,
}

#[derive(Debug, PartialEq)]
struct Revert {
    session: EditingSessionId,
    base: Revision,
    entry: EntryId,
    slot: BoundarySlot,
}

#[derive(Debug, Default)]
pub(crate) struct EditorMutation;

#[Object]
impl EditorMutation {
    async fn begin_editing(
        &self,
        ctx: &Context<'_>,
        input: BeginEditingInput,
    ) -> Result<BeginEditingPayload> {
        let began = with_runtime(
            ctx,
            &input.lease,
            "editor.begin",
            ProjectRuntime::begin_editing,
        )?;
        let outcome = match began {
            Ok(id) => BeginEditingOutcome::EditingBegan(EditingBegan {
                session: EditingSession::of(id),
            }),
            Err(p) => BeginEditingOutcome::ProjectLeaseExpired(p),
        };
        Ok(BeginEditingPayload { outcome })
    }

    async fn end_editing(
        &self,
        ctx: &Context<'_>,
        input: EndEditingInput,
    ) -> Result<EndEditingPayload> {
        const PHASE: &str = "editor.end";
        let closed = with_runtime(ctx, &input.lease, PHASE, |runtime| {
            match input.session.0.parse() {
                Ok(id) => runtime.end_editing(id),
                Err(_) => Ok(false),
            }
        })?;
        let outcome = match closed {
            Ok(true) => EndEditingOutcome::EditingEnded(EditingEnded {
                session: input.session,
            }),
            Ok(false) => EndEditingOutcome::EditingSessionEnded(ended(PHASE)?),
            Err(p) => EndEditingOutcome::ProjectLeaseExpired(p),
        };
        Ok(EndEditingPayload { outcome })
    }

    async fn move_boundary(
        &self,
        ctx: &Context<'_>,
        input: MoveBoundaryInput,
    ) -> Result<MoveBoundaryPayload> {
        const PHASE: &str = "editor.move_boundary";
        let services = ctx.data::<Services>()?;
        let entry = input.entry.clone();
        let settled = settle(
            services,
            &input.lease.0,
            input.operation_id,
            PHASE,
            Move {
                session: input.session,
                base: input.base_revision,
                entry: input.entry,
                slot: input.slot,
                position: input.position,
                gesture: input.gesture,
            },
            |lease, r| {
                in_session(services, lease, &r.session, || {
                    let to = EntryChange::Move {
                        slot: r.slot.into(),
                        position: r.position.0,
                    };
                    change(services, lease, &r.base, &r.entry, to)
                })
            },
        )?;
        let (receipt, outcome) = concluded(settled, PHASE)?;
        let outcome = match outcome {
            EntryOutcome::Done(Changed { violations }) => {
                MoveBoundaryOutcome::BoundaryMoved(BoundaryMoved {
                    lease: input.lease,
                    entry,
                    violations,
                })
            }
            EntryOutcome::Missing(p) => MoveBoundaryOutcome::ReferenceNotFound(p),
            EntryOutcome::Ended(p) => MoveBoundaryOutcome::EditingSessionEnded(p),
            EntryOutcome::Denied(p) => MoveBoundaryOutcome::Denied(p),
        };
        Ok(MoveBoundaryPayload { receipt, outcome })
    }

    async fn revert_boundary(
        &self,
        ctx: &Context<'_>,
        input: RevertBoundaryInput,
    ) -> Result<RevertBoundaryPayload> {
        const PHASE: &str = "editor.revert_boundary";
        let services = ctx.data::<Services>()?;
        let entry = input.entry.clone();
        let settled = settle(
            services,
            &input.lease.0,
            input.operation_id,
            PHASE,
            Revert {
                session: input.session,
                base: input.base_revision,
                entry: input.entry,
                slot: input.slot,
            },
            |lease, r| {
                in_session(services, lease, &r.session, || {
                    let to = EntryChange::Revert {
                        slot: r.slot.into(),
                    };
                    change(services, lease, &r.base, &r.entry, to)
                })
            },
        )?;
        let (receipt, outcome) = concluded(settled, PHASE)?;
        let outcome = match outcome {
            EntryOutcome::Done(_) => RevertBoundaryOutcome::BoundaryReverted(BoundaryReverted {
                lease: input.lease,
                entry,
            }),
            EntryOutcome::Missing(p) => RevertBoundaryOutcome::ReferenceNotFound(p),
            EntryOutcome::Ended(p) => RevertBoundaryOutcome::EditingSessionEnded(p),
            EntryOutcome::Denied(p) => RevertBoundaryOutcome::Denied(p),
        };
        Ok(RevertBoundaryPayload { receipt, outcome })
    }
}
