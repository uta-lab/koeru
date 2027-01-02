//! 確認（`Project.review`）と、原音設定の1件と5値の形（`review.graphql`）。
//!
//! 遷移の規則は [`koeru_runtime::review`] が持つ。 `ReviewItem` の根拠（`boundaries`）と
//! 勧める手（`recommendation`）は製品がまだ計算していないので、実装していない。

use std::sync::Arc;

use async_graphql::{Context, Enum, InputObject, Object, Result, SimpleObject, Union};
use koeru_failure::{Failure, Outcome};
use koeru_model::confidence::{Cause, Confidence};
use koeru_model::oto::Violation;
use koeru_model::review::{self as stored, ReviewError, Slot};
use koeru_runtime::host::{Applied, Based, HostFailure};
use koeru_runtime::recording::TakeEntry;
use koeru_runtime::review::{self as runtime_review, EntryChange, ReviewCause};
use koeru_runtime::{ProjectLease as Lease, ProjectReadSession};

use crate::Services;
use crate::editor::{ended, in_session};
use crate::intent::{Settled, reread, settle, stale, unhandled};
use crate::problem::{
    ActionRejected, Details, EditingSessionEnded, MutationReceipt, OperationIdReused,
    ProjectLeaseExpired, ReferenceNotFound, RevisionConflict, Unexpected,
};
use crate::recording::RecordingRow;
use crate::scalars::{
    EditingSessionId, EntryId, OperationId, ProjectLease, Revision, RowId, SamplePosition, TakeId,
};
use crate::shared::{WindowInput, int};
use crate::target::{RecordingTarget, shape_of};

type Mapped<T> = std::result::Result<T, Unexpected>;

const REREAD: &str = "review.reread";

fn unreadable(e: &(impl Failure + ?Sized)) -> Unexpected {
    Unexpected::of(e, Outcome::NotCommitted, "review.read")
}

// ## 読み

/// 確認の面。 この版のキューは、最初に引かれたときに組む。
#[derive(Debug)]
pub(crate) struct ReviewFacet(pub(crate) Arc<ProjectReadSession>);

#[Object]
impl ReviewFacet {
    async fn mode(&self) -> Result<ReviewMode> {
        let facet = self.0.review().map_err(|e| unreadable(&e))?;
        Ok(facet.queue.mode().into())
    }

    async fn summary(&self) -> Result<ReviewSummary> {
        let s = self.0.review_summary().map_err(|e| unreadable(&e))?;
        Ok(ReviewSummary {
            pending: int(s.pending),
            blocked: int(s.blocked),
            estimated_seconds: int(s.estimated_seconds),
            budget_seconds: int(s.budget_seconds),
            exceeds_budget: s.exceeds_budget,
            missing: int(s.missing),
            conflicting: int(s.conflicting),
            unestimated: int(s.unestimated),
            allows_skipping: s.allows_skipping,
            reach: s.reach.to_owned(),
            may_export: s.may_export,
        })
    }

    async fn queue(&self, window: WindowInput) -> Result<ReviewPage> {
        let facet = self.0.review().map_err(|e| unreadable(&e))?;
        let keys = runtime_review::ordered_keys(&facet.queue);
        // 位置の計算は窓の中だけ。
        let range = window.range(keys.len())?;
        let (total, offset) = (int(keys.len()), int(range.start));
        let items = self
            .0
            .review_items(&keys[range])
            .map_err(|e| unreadable(&e))?;
        Ok(ReviewPage {
            total,
            offset,
            items: items.iter().map(ReviewItem::of).collect(),
        })
    }

    async fn outdated_rows(&self, ctx: &Context<'_>) -> Result<Vec<RowId>> {
        let aligner = ctx.data::<Services>()?.projects.aligner_identity();
        let rows = self
            .0
            .outdated_rows(aligner.as_deref())
            .map_err(|e| unreadable(&e))?;
        Ok(rows.into_iter().map(RowId).collect())
    }
}

#[derive(Enum, Clone, Copy, Debug, PartialEq, Eq)]
#[graphql(remote = "stored::ReviewMode")]
enum ReviewMode {
    Individual,
    Batch,
    SuggestRerecord,
}

#[derive(SimpleObject, Debug)]
struct ReviewSummary {
    pending: i32,
    blocked: i32,
    estimated_seconds: i32,
    budget_seconds: i32,
    exceeds_budget: bool,
    missing: i32,
    conflicting: i32,
    unestimated: i32,
    allows_skipping: bool,
    reach: String,
    may_export: bool,
}

#[derive(SimpleObject, Debug)]
struct ReviewPage {
    total: i32,
    offset: i32,
    items: Vec<ReviewItem>,
}

#[derive(SimpleObject, Debug)]
struct ReviewItem {
    entry: SettingEntry,
    state: ReviewState,
    confidence: Option<f64>,
    components: Option<ConfidenceComponents>,
    cause: Option<ConfidenceCause>,
}

impl ReviewItem {
    fn of(item: &runtime_review::ReviewItem) -> Self {
        let confidence = item.queued.confidence;
        Self {
            entry: SettingEntry::of(item.take_id, &item.row_id, &item.entry),
            state: item.queued.state.into(),
            confidence: confidence.map(|c| c.score()),
            components: confidence.map(ConfidenceComponents::of),
            cause: ReviewCause::of(&item.queued).map(Into::into),
        }
    }
}

/// 確信度の4成分（`REQ-K17FQ5`）。
#[derive(SimpleObject, Debug)]
struct ConfidenceComponents {
    alignment: Option<f64>,
    sharpness: f64,
    prior: f64,
    acoustic: f64,
}

impl ConfidenceComponents {
    const fn of(c: Confidence) -> Self {
        Self {
            alignment: c.path,
            sharpness: c.sharpness,
            prior: c.prior,
            acoustic: c.acoustic,
        }
    }
}

#[derive(Enum, Clone, Copy, Debug, PartialEq, Eq)]
enum ConfidenceCause {
    BranchMismatch,
    Alignment,
    Sharpness,
    Prior,
    Acoustic,
}

impl From<ReviewCause> for ConfidenceCause {
    fn from(c: ReviewCause) -> Self {
        match c {
            ReviewCause::BranchMismatch => Self::BranchMismatch,
            ReviewCause::Component(Cause::Path) => Self::Alignment,
            ReviewCause::Component(Cause::Sharpness) => Self::Sharpness,
            ReviewCause::Component(Cause::Prior) => Self::Prior,
            ReviewCause::Component(Cause::Acoustic) => Self::Acoustic,
        }
    }
}

#[derive(Enum, Clone, Copy, Debug, PartialEq, Eq)]
#[graphql(remote = "stored::EntryState")]
enum ReviewState {
    NotEstimated,
    AutoConfirmed,
    InQueue,
    Blocked,
}

#[derive(Enum, Clone, Copy, Debug, PartialEq, Eq)]
#[graphql(remote = "Slot")]
pub(crate) enum BoundarySlot {
    Offset,
    Consonant,
    Cutoff,
    Preutterance,
    Overlap,
}

/// エントリ（原音設定の1件）。 エイリアスは表現で、鍵ではない（`DEC-TCD2G5`）。
#[derive(SimpleObject, Debug, Clone)]
pub(crate) struct SettingEntry {
    id: EntryId,
    alias: String,
    target: RecordingTarget,
    take: TakeId,
    row: RowId,
    boundaries: EntryBoundaries,
}

/// 識別子はテイクと構造の鍵から作る。 綴りも、並びの番号も混ぜない。
fn entry_id(take_id: i32, entry: &TakeEntry) -> EntryId {
    EntryId(format!("{take_id}/{}", shape_of(&entry.key.target)))
}

/// 識別子が名指すテイク。 読めなければ、どのエントリも指さない。
fn take_of(id: &EntryId) -> Option<i32> {
    id.0.split_once('/')?.0.parse().ok()
}

impl SettingEntry {
    pub(crate) fn of(take_id: i32, row_id: &str, entry: &TakeEntry) -> Self {
        let [offset, consonant, cutoff, preutterance, overlap] =
            std::array::from_fn(|at| Boundary {
                position: SamplePosition(entry.positions[at]),
                pinned: entry.pinned[at],
            });
        Self {
            id: entry_id(take_id, entry),
            alias: entry.alias.clone(),
            target: RecordingTarget::of(entry.key, &entry.alias),
            take: TakeId(take_id.to_string()),
            row: RowId(row_id.to_owned()),
            boundaries: EntryBoundaries {
                offset,
                consonant,
                cutoff,
                preutterance,
                overlap,
            },
        }
    }
}

/// 5値。 どれもテイクの先頭からの標本位置（`REQ-A90CFX`）。
#[derive(SimpleObject, Debug, Clone)]
struct EntryBoundaries {
    offset: Boundary,
    consonant: Boundary,
    cutoff: Boundary,
    preutterance: Boundary,
    overlap: Boundary,
}

#[derive(SimpleObject, Debug, Clone)]
struct Boundary {
    /// 負もありうる。 オーバーラップは左ブランクより前に置ける。
    position: SamplePosition,
    /// 人が固定した（`INV-A5TE05`）。
    pinned: bool,
}

// ## 意図の共通部分

/// 確定したエントリを、確定したあとの版から読む。
pub(crate) fn reread_entry(
    ctx: &Context<'_>,
    lease: &ProjectLease,
    id: &EntryId,
) -> Result<SettingEntry> {
    Ok(find_entry(&*reread(ctx, lease, REREAD)?, id)?)
}

fn find_entry(session: &ProjectReadSession, id: &EntryId) -> Mapped<SettingEntry> {
    let unread = |e: &dyn Failure| Unexpected::of(e, Outcome::Unknown, REREAD);
    let vanished = || unread(&ReviewError::NoSuchEntry);
    let take_id = take_of(id).ok_or_else(vanished)?;
    let take = session
        .take(take_id)
        .map_err(|e| unread(&e))?
        .ok_or_else(vanished)?;
    let entries = session.take_entries(take_id).map_err(|e| unread(&e))?;
    let entry = entries
        .iter()
        .find(|e| entry_id(take_id, e) == *id)
        .ok_or_else(vanished)?;
    Ok(SettingEntry::of(take_id, &take.row_id, entry))
}

/// エントリを動かした。
#[derive(Debug, Clone)]
pub(crate) struct Changed {
    pub(crate) violations: Vec<Violation>,
}

/// 版の照合と、確認の規則を通した答え。
pub(crate) type Judged<T> = Based<std::result::Result<T, ReviewError>>;

/// 識別子からエントリを引いて、持つ側で動かす。
///
/// 引くのは今の版で、当てるのは画面が読んだ版のままのときだけ。 引けないとき、版が進んで
/// いれば古い版として、進んでいなければ指した先が無いものとして断る。
pub(crate) fn change(
    services: &Services,
    lease: Lease,
    base: &Revision,
    id: &EntryId,
    change: EntryChange,
) -> std::result::Result<Applied<Judged<Changed>>, HostFailure> {
    let session = services.opened(&lease)?.read(&lease)?;
    let target = match take_of(id) {
        Some(take) => session.entry_target(take, |e| entry_id(take, e) == *id)?,
        None => None,
    };
    let Some(target) = target else {
        let now = session.revision();
        let value = if base.0 == now.to_string() {
            Based::Ran(Err(ReviewError::NoSuchEntry))
        } else {
            Based::Stale {
                expected: base.0.clone(),
                actual: now,
            }
        };
        return Ok(Applied {
            value,
            revision: now.to_string(),
            committed: false,
        });
    };
    // 持つ側は数秒かかることがある。 読みの版をそのあいだ留めない。
    drop(session);
    let done = services
        .reviews
        .change_entry(lease, &base.0, &target, change)?;
    Ok(done.map(|based| based.map(|ran| ran.map(|violations| Changed { violations }))))
}

/// 版を添える確認の意図が、どれも持つ断り。
#[derive(Union, Debug)]
pub(crate) enum EntryDenied {
    ActionRejected(ActionRejected),
    RevisionConflict(RevisionConflict),
    ProjectLeaseExpired(ProjectLeaseExpired),
    OperationIdReused(OperationIdReused),
}

/// 控えの答えを、受領証と、値か断りに分ける。 台帳を扱えなかったことを表す枝は無い。
fn arrived<T>(
    settled: Settled<T>,
    phase: &'static str,
) -> Mapped<(MutationReceipt, std::result::Result<T, EntryDenied>)> {
    Ok(match settled {
        Settled::Answered(value, receipt) => (receipt, Ok(value)),
        Settled::Reused(p, receipt) => (receipt, Err(EntryDenied::OperationIdReused(p))),
        Settled::Expired(p, receipt) => (receipt, Err(EntryDenied::ProjectLeaseExpired(p))),
        Settled::Failed(e, _) => return Err(unhandled(&e, phase)),
    })
}

fn judged<T>(
    answer: Judged<T>,
    phase: &'static str,
) -> Mapped<std::result::Result<T, EntryDenied>> {
    Ok(match answer {
        Based::Ran(Ok(value)) => Ok(value),
        Based::Ran(Err(e)) => Err(EntryDenied::ActionRejected(rejected(e, phase)?)),
        Based::Stale { expected, actual } => Err(EntryDenied::RevisionConflict(stale(
            "project.revision_conflict",
            "読んだあとに中身が変わった。読み直してほしい",
            expected,
            actual.to_string(),
            phase,
        )?)),
    })
}

fn rejected(e: ReviewError, phase: &'static str) -> Mapped<ActionRejected> {
    Ok(ActionRejected::new(Details::expected(
        &e,
        Outcome::NotCommitted,
        phase,
    )?))
}

fn missing(phase: &'static str) -> Mapped<ReferenceNotFound> {
    let e = ReviewError::NoSuchEntry;
    Ok(ReferenceNotFound::new(Details::expected(
        &e,
        Outcome::NotCommitted,
        phase,
    )?))
}

/// 編集の区間の中でエントリを動かす意図の行き先。
pub(crate) enum EntryOutcome {
    Done(Changed),
    Missing(ReferenceNotFound),
    Ended(EditingSessionEnded),
    Denied(EntryDenied),
}

/// 控えの答えを、受領証と行き先に分ける。 `None` は区間が閉じていたもの。
pub(crate) fn concluded(
    settled: Settled<Option<Judged<Changed>>>,
    phase: &'static str,
) -> Mapped<(MutationReceipt, EntryOutcome)> {
    let (receipt, answer) = arrived(settled, phase)?;
    let outcome = match answer {
        Err(p) => EntryOutcome::Denied(p),
        Ok(None) => EntryOutcome::Ended(ended(phase)?),
        Ok(Some(Based::Ran(Err(ReviewError::NoSuchEntry)))) => {
            EntryOutcome::Missing(missing(phase)?)
        }
        Ok(Some(answer)) => match judged(answer, phase)? {
            Ok(changed) => EntryOutcome::Done(changed),
            Err(p) => EntryOutcome::Denied(p),
        },
    };
    Ok((receipt, outcome))
}

// ## 1件を確定する

#[derive(InputObject, Debug)]
struct ConfirmEntryInput {
    lease: ProjectLease,
    session: EditingSessionId,
    operation_id: OperationId,
    base_revision: Revision,
    entry: EntryId,
}

#[derive(SimpleObject, Debug)]
struct ConfirmEntryPayload {
    receipt: MutationReceipt,
    outcome: ConfirmEntryOutcome,
}

#[derive(Union, Debug)]
enum ConfirmEntryOutcome {
    EntryConfirmed(EntryConfirmed),
    ReferenceNotFound(ReferenceNotFound),
    EditingSessionEnded(EditingSessionEnded),
    #[graphql(flatten)]
    Denied(EntryDenied),
}

#[derive(Debug)]
struct EntryConfirmed {
    lease: ProjectLease,
    entry: EntryId,
}

#[Object]
impl EntryConfirmed {
    async fn entry(&self, ctx: &Context<'_>) -> Result<SettingEntry> {
        reread_entry(ctx, &self.lease, &self.entry)
    }
}

// ## まとめて確定する

#[derive(InputObject, Debug)]
struct ConfirmPendingEntriesInput {
    lease: ProjectLease,
    session: EditingSessionId,
    operation_id: OperationId,
    base_revision: Revision,
}

#[derive(SimpleObject, Debug)]
struct ConfirmPendingEntriesPayload {
    receipt: MutationReceipt,
    outcome: ConfirmPendingEntriesOutcome,
}

#[derive(Union, Debug)]
enum ConfirmPendingEntriesOutcome {
    PendingEntriesConfirmed(PendingEntriesConfirmed),
    EditingSessionEnded(EditingSessionEnded),
    #[graphql(flatten)]
    Denied(EntryDenied),
}

#[derive(SimpleObject, Debug)]
struct PendingEntriesConfirmed {
    confirmed: i32,
}

// ## 個別確認をやめる

#[derive(InputObject, Debug)]
struct SwitchReviewModeInput {
    lease: ProjectLease,
    operation_id: OperationId,
    mode: ReviewMode,
}

#[derive(SimpleObject, Debug)]
struct SwitchReviewModePayload {
    receipt: MutationReceipt,
    outcome: SwitchReviewModeOutcome,
}

#[derive(Union, Debug)]
enum SwitchReviewModeOutcome {
    ReviewModeSwitched(ReviewModeSwitched),
    ActionRejected(ActionRejected),
    ProjectLeaseExpired(ProjectLeaseExpired),
    OperationIdReused(OperationIdReused),
}

#[derive(SimpleObject, Debug)]
struct ReviewModeSwitched {
    mode: ReviewMode,
}

// ## 録り直す

#[derive(InputObject, Debug)]
struct RequestRetakeInput {
    lease: ProjectLease,
    operation_id: OperationId,
    base_revision: Revision,
    entry: EntryId,
}

#[derive(SimpleObject, Debug)]
struct RequestRetakePayload {
    receipt: MutationReceipt,
    outcome: RequestRetakeOutcome,
}

#[derive(Union, Debug)]
enum RequestRetakeOutcome {
    RetakeRequested(RetakeRequested),
    ReferenceNotFound(ReferenceNotFound),
    #[graphql(flatten)]
    Denied(EntryDenied),
}

#[derive(Debug)]
struct RetakeRequested {
    lease: ProjectLease,
    entry: EntryId,
}

#[Object]
impl RetakeRequested {
    async fn row(&self, ctx: &Context<'_>) -> Result<RecordingRow> {
        let session = reread(ctx, &self.lease, REREAD)?;
        let entry = find_entry(&session, &self.entry)?;
        RecordingRow::find(&session, &entry.row.0)?.ok_or_else(|| {
            Unexpected::of(&ReviewError::NoSuchEntry, Outcome::Unknown, REREAD).into()
        })
    }
}

// ## 書き出し前の検証

#[derive(InputObject, Debug)]
struct ValidateEntriesInput {
    lease: ProjectLease,
    operation_id: OperationId,
}

#[derive(SimpleObject, Debug)]
struct ValidateEntriesPayload {
    receipt: MutationReceipt,
    outcome: ValidateEntriesOutcome,
}

#[derive(Union, Debug)]
enum ValidateEntriesOutcome {
    EntriesValidated(EntriesValidated),
    ProjectLeaseExpired(ProjectLeaseExpired),
    OperationIdReused(OperationIdReused),
}

#[derive(Debug)]
struct EntriesValidated {
    lease: ProjectLease,
    done: runtime_review::Validated,
}

#[Object]
impl EntriesValidated {
    async fn repaired(&self) -> i32 {
        int(self.done.fixed)
    }

    async fn blocked(&self, ctx: &Context<'_>) -> Result<Vec<EntryId>> {
        // 台帳はテイクと綴りで持つ。 綴りから識別子は作れないので、読んで突き合わせる。
        let session = reread(ctx, &self.lease, REREAD)?;
        let mut ids = Vec::with_capacity(self.done.blocked.len());
        for (take, alias) in &self.done.blocked {
            let entries = session
                .take_entries(*take)
                .map_err(|e| Unexpected::of(&e, Outcome::Unknown, REREAD))?;
            let entry = entries.iter().find(|e| e.alias == *alias).ok_or_else(|| {
                Unexpected::of(&ReviewError::NoSuchEntry, Outcome::Unknown, REREAD)
            })?;
            ids.push(entry_id(*take, entry));
        }
        Ok(ids)
    }
}

// ## 控えに載せる要求

#[derive(Debug, PartialEq)]
struct Confirm {
    session: EditingSessionId,
    base: Revision,
    entry: EntryId,
}

#[derive(Debug, PartialEq)]
struct ConfirmPending {
    session: EditingSessionId,
    base: Revision,
}

#[derive(Debug, PartialEq)]
struct SwitchMode(ReviewMode);

#[derive(Debug, PartialEq)]
struct Retake {
    base: Revision,
    entry: EntryId,
}

#[derive(Debug, PartialEq)]
struct Validate;

#[derive(Debug, Default)]
pub(crate) struct ReviewMutation;

#[Object]
impl ReviewMutation {
    async fn confirm_entry(
        &self,
        ctx: &Context<'_>,
        input: ConfirmEntryInput,
    ) -> Result<ConfirmEntryPayload> {
        const PHASE: &str = "review.confirm_entry";
        let services = ctx.data::<Services>()?;
        let entry = input.entry.clone();
        let settled = settle(
            services,
            &input.lease.0,
            input.operation_id,
            PHASE,
            Confirm {
                session: input.session,
                base: input.base_revision,
                entry: input.entry,
            },
            |lease, r| {
                in_session(services, lease, &r.session, || {
                    change(services, lease, &r.base, &r.entry, EntryChange::Confirm)
                })
            },
        )?;
        let (receipt, outcome) = concluded(settled, PHASE)?;
        let outcome = match outcome {
            EntryOutcome::Done(_) => ConfirmEntryOutcome::EntryConfirmed(EntryConfirmed {
                lease: input.lease,
                entry,
            }),
            EntryOutcome::Missing(p) => ConfirmEntryOutcome::ReferenceNotFound(p),
            EntryOutcome::Ended(p) => ConfirmEntryOutcome::EditingSessionEnded(p),
            EntryOutcome::Denied(p) => ConfirmEntryOutcome::Denied(p),
        };
        Ok(ConfirmEntryPayload { receipt, outcome })
    }

    async fn confirm_pending_entries(
        &self,
        ctx: &Context<'_>,
        input: ConfirmPendingEntriesInput,
    ) -> Result<ConfirmPendingEntriesPayload> {
        const PHASE: &str = "review.confirm_pending";
        let services = ctx.data::<Services>()?;
        let settled = settle(
            services,
            &input.lease.0,
            input.operation_id,
            PHASE,
            ConfirmPending {
                session: input.session,
                base: input.base_revision,
            },
            |lease, r| {
                in_session(services, lease, &r.session, || {
                    services.reviews.confirm_pending(lease, &r.base.0)
                })
            },
        )?;
        let (receipt, answer) = arrived(settled, PHASE)?;
        let outcome = match answer {
            Err(p) => ConfirmPendingEntriesOutcome::Denied(p),
            Ok(None) => ConfirmPendingEntriesOutcome::EditingSessionEnded(ended(PHASE)?),
            Ok(Some(answer)) => match judged(answer, PHASE)? {
                Ok(confirmed) => {
                    ConfirmPendingEntriesOutcome::PendingEntriesConfirmed(PendingEntriesConfirmed {
                        confirmed: int(confirmed),
                    })
                }
                Err(p) => ConfirmPendingEntriesOutcome::Denied(p),
            },
        };
        Ok(ConfirmPendingEntriesPayload { receipt, outcome })
    }

    async fn switch_review_mode(
        &self,
        ctx: &Context<'_>,
        input: SwitchReviewModeInput,
    ) -> Result<SwitchReviewModePayload> {
        const PHASE: &str = "review.switch_mode";
        let services = ctx.data::<Services>()?;
        let mode = input.mode;
        let settled = settle(
            services,
            &input.lease.0,
            input.operation_id,
            PHASE,
            SwitchMode(mode),
            |lease, SwitchMode(mode)| services.reviews.switch_mode(lease, (*mode).into()),
        )?;
        let (receipt, outcome) = match settled {
            Settled::Answered(Ok(()), receipt) => (
                receipt,
                SwitchReviewModeOutcome::ReviewModeSwitched(ReviewModeSwitched { mode }),
            ),
            Settled::Answered(Err(e), receipt) => (
                receipt,
                SwitchReviewModeOutcome::ActionRejected(rejected(e, PHASE)?),
            ),
            Settled::Reused(p, receipt) => (receipt, SwitchReviewModeOutcome::OperationIdReused(p)),
            Settled::Expired(p, receipt) => {
                (receipt, SwitchReviewModeOutcome::ProjectLeaseExpired(p))
            }
            Settled::Failed(e, _) => return Err(unhandled(&e, PHASE).into()),
        };
        Ok(SwitchReviewModePayload { receipt, outcome })
    }

    async fn request_retake(
        &self,
        ctx: &Context<'_>,
        input: RequestRetakeInput,
    ) -> Result<RequestRetakePayload> {
        const PHASE: &str = "review.request_retake";
        let services = ctx.data::<Services>()?;
        let entry = input.entry.clone();
        let settled = settle(
            services,
            &input.lease.0,
            input.operation_id,
            PHASE,
            Retake {
                base: input.base_revision,
                entry: input.entry,
            },
            |lease, r| change(services, lease, &r.base, &r.entry, EntryChange::Rerecord),
        )?;
        let (receipt, answer) = arrived(settled, PHASE)?;
        let outcome = match answer {
            Err(p) => RequestRetakeOutcome::Denied(p),
            Ok(Based::Ran(Err(ReviewError::NoSuchEntry))) => {
                RequestRetakeOutcome::ReferenceNotFound(missing(PHASE)?)
            }
            Ok(answer) => match judged(answer, PHASE)? {
                Ok(_) => RequestRetakeOutcome::RetakeRequested(RetakeRequested {
                    lease: input.lease,
                    entry,
                }),
                Err(p) => RequestRetakeOutcome::Denied(p),
            },
        };
        Ok(RequestRetakePayload { receipt, outcome })
    }

    async fn validate_entries(
        &self,
        ctx: &Context<'_>,
        input: ValidateEntriesInput,
    ) -> Result<ValidateEntriesPayload> {
        const PHASE: &str = "review.validate_entries";
        let services = ctx.data::<Services>()?;
        let settled = settle(
            services,
            &input.lease.0,
            input.operation_id,
            PHASE,
            Validate,
            |lease, Validate| services.reviews.validate(lease),
        )?;
        let (receipt, outcome) = match settled {
            Settled::Answered(done, receipt) => (
                receipt,
                ValidateEntriesOutcome::EntriesValidated(EntriesValidated {
                    lease: input.lease,
                    done,
                }),
            ),
            Settled::Reused(p, receipt) => (receipt, ValidateEntriesOutcome::OperationIdReused(p)),
            Settled::Expired(p, receipt) => {
                (receipt, ValidateEntriesOutcome::ProjectLeaseExpired(p))
            }
            // 書き出し済みで止められなかったことを表す枝は無い。
            Settled::Failed(e, _) => return Err(unhandled(&e, PHASE).into()),
        };
        Ok(ValidateEntriesPayload { receipt, outcome })
    }
}
