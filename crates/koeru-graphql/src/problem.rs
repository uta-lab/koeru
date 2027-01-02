//! 失敗の写し方と、領域をまたいで使う語彙（`shared.graphql`、`DEC-F4THVT`）。
//!
//! 予期できる失敗は [`Details::expected`] で payload の型に写し、そこで1回だけ記録する。
//! 想定外の失敗は [`Unexpected`] で `errors[]` に出し、記録は
//! [`Executor`](crate::Executor) が1回だけする。

use std::fmt;

use async_graphql::{Enum, Interface, SimpleObject};
use koeru_failure::{Action, Class, Failure, Outcome};
use koeru_runtime::RuntimeError;
use koeru_runtime::jobs::JobFailure;

use crate::distribution::ExportReadiness;
use crate::scalars::{
    DateTime, DeviceId, DistributionId, JobId, OperationId, ProjectId, Revision, SubbankId,
};

#[derive(Enum, Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CallerAction {
    FixInput,
    MeetCondition,
    Refresh,
    Nothing,
    ShowReceipt,
    Wait,
    Reconnect,
    Grant,
    RetrySame,
    FreeSpace,
    Recover,
    UseAvailable,
    Rebuild,
    Report,
}

impl From<Action> for CallerAction {
    fn from(a: Action) -> Self {
        match a {
            Action::FixInput => Self::FixInput,
            Action::MeetCondition => Self::MeetCondition,
            Action::Refresh => Self::Refresh,
            Action::Nothing => Self::Nothing,
            Action::ShowReceipt => Self::ShowReceipt,
            Action::Wait => Self::Wait,
            Action::Reconnect => Self::Reconnect,
            Action::Grant => Self::Grant,
            Action::RetrySame => Self::RetrySame,
            Action::FreeSpace => Self::FreeSpace,
            Action::Recover => Self::Recover,
            Action::UseAvailable => Self::UseAvailable,
            Action::Rebuild => Self::Rebuild,
            Action::Report => Self::Report,
        }
    }
}

#[derive(Enum, Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FailureClass {
    InvalidInput,
    Rejected,
    Conflict,
    Cancelled,
    AlreadyCommitted,
    Busy,
    DeviceUnavailable,
    TransientIo,
    Storage,
    Corrupt,
    Unsupported,
    EngineFailed,
}

impl FailureClass {
    /// 内部の不変条件の破れは契約に無い（`None`）。 `errors[]` に出す。
    const fn of(c: Class) -> Option<Self> {
        Some(match c {
            Class::InvalidInput => Self::InvalidInput,
            Class::Rejected => Self::Rejected,
            Class::Conflict => Self::Conflict,
            Class::Cancelled => Self::Cancelled,
            Class::AlreadyCommitted => Self::AlreadyCommitted,
            Class::Busy => Self::Busy,
            Class::DeviceUnavailable => Self::DeviceUnavailable,
            Class::TransientIo => Self::TransientIo,
            Class::Storage => Self::Storage,
            Class::Corrupt => Self::Corrupt,
            Class::Unsupported => Self::Unsupported,
            Class::EngineFailed => Self::EngineFailed,
            Class::Internal => return None,
        })
    }
}

#[derive(Enum, Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CommitState {
    NotStarted,
    NotCommitted,
    Committed,
    Unknown,
}

impl From<Outcome> for CommitState {
    fn from(o: Outcome) -> Self {
        match o {
            Outcome::NotStarted => Self::NotStarted,
            Outcome::NotCommitted => Self::NotCommitted,
            Outcome::Committed => Self::Committed,
            Outcome::Unknown => Self::Unknown,
        }
    }
}

/// どの `Problem` も持つ欄。
#[derive(Debug, Clone)]
pub(crate) struct Details {
    code: String,
    class: FailureClass,
    commit: CommitState,
    actions: Vec<CallerAction>,
    message: String,
}

impl Details {
    /// 予期できる失敗を写し、記録する。
    ///
    /// `commit` は持ち主が知っている確定の状態で、分類から推し量らない。
    ///
    /// # Errors
    ///
    /// 分類が内部の不変条件の破れなら、`errors[]` へ出す失敗を返す。
    pub(crate) fn expected<E: Failure + ?Sized>(
        e: &E,
        commit: Outcome,
        phase: &'static str,
    ) -> Result<Self, Unexpected> {
        let details = Self::unrecorded(e, commit, phase)?;
        koeru_failure::record_failure(e, commit, phase);
        Ok(details)
    }

    /// 写すだけで、記録しない。 操作の失敗ではなく、読みの中身の1つとして返すもの。
    ///
    /// # Errors
    ///
    /// [`Self::expected`] と同じ。
    pub(crate) fn unrecorded<E: Failure + ?Sized>(
        e: &E,
        commit: Outcome,
        phase: &'static str,
    ) -> Result<Self, Unexpected> {
        let Some(class) = FailureClass::of(e.class()) else {
            return Err(Unexpected::of(e, commit, phase));
        };
        Ok(Self {
            code: e.code().to_owned(),
            class,
            commit: commit.into(),
            actions: vec![e.action().into()],
            message: e.to_string(),
        })
    }

    /// 終わった仕事の失敗を写す。 仕事の持ち主が記録してあるので、見ている数だけ記録しない。
    ///
    /// 仕事が異常終了したことは、読みの中では事実の1つで、読みの失敗ではない。 `errors[]` へ
    /// 出すと、保存済みのテイクの読みごと消える。 次の手は外部エンジンの失敗と同じなので、
    /// 契約に無い分類はそこへ写す。 code は変えない。
    pub(crate) fn of_job(failure: &JobFailure) -> Self {
        let (class, action) = FailureClass::of(failure.class).map_or(
            (FailureClass::EngineFailed, Class::EngineFailed.action()),
            |class| (class, failure.action()),
        );
        Self {
            code: failure.code.to_owned(),
            class,
            commit: failure.outcome.into(),
            actions: vec![action.into()],
            message: failure.message.clone(),
        }
    }
}

/// `Problem` を実装する型。 `$extra` は型ごとの追加の欄。
macro_rules! problem_types {
    ($($name:ident { $($extra:ident: $ty:ty),* })*) => {$(
        #[derive(SimpleObject, Debug, Clone)]
        pub(crate) struct $name {
            code: String,
            class: FailureClass,
            commit: CommitState,
            actions: Vec<CallerAction>,
            message: String,
            $($extra: $ty,)*
        }

        impl $name {
            pub(crate) fn new(d: Details $(, $extra: $ty)*) -> Self {
                Self {
                    code: d.code,
                    class: d.class,
                    commit: d.commit,
                    actions: d.actions,
                    message: d.message,
                    $($extra,)*
                }
            }
        }
    )*};
}

/// 入力の中の、通らなかった1か所（`InputViolation`）。
#[derive(SimpleObject, Debug, Clone)]
pub(crate) struct InputViolation {
    pub(crate) field: String,
    pub(crate) code: String,
}

// 実装した outcome が使う型だけを並べる。 [`Problem`] の列挙にも足す。
problem_types! {
    ProjectLeaseExpired {}
    StorageProblem {}
    OperationIdReused { operation_id: OperationId }
    InvalidRequest { violations: Vec<InputViolation> }
    RevisionConflict { expected: Revision, actual: Revision }
    ActionRejected {}
    ReferenceNotFound {}
    ResourceBusy {}
    RecoveryRequired {}
    CapabilityUnavailable {}
    SubbankConflict { existing: SubbankId }
    UnreadableProject { id: ProjectId, display_name: Option<String> }
    DistributionConflict { existing: DistributionId }
    ExportBlocked { readiness: ExportReadiness }
    InputLeaseEnded {}
    EditingSessionEnded {}
    DeviceUnavailable { device: Option<DeviceId> }
    EngineFailed {}
    JobFailed { finished_at: DateTime }
    AnalysisFailed { job: JobId }
    AnalysisUnavailable {}
}

/// 足し忘れた型は `implements Problem` が実行時の SDL から消え、契約の試験が落ちる。
// clippy は欄ごとの `ty = "&String"` を重複した属性と読む。
#[allow(clippy::duplicated_attributes)]
#[derive(Interface, Debug, Clone)]
#[graphql(
    field(name = "code", ty = "&String"),
    field(name = "class", ty = "&FailureClass"),
    field(name = "commit", ty = "&CommitState"),
    field(name = "actions", ty = "&Vec<CallerAction>"),
    field(name = "message", ty = "&String")
)]
pub(crate) enum Problem {
    ProjectLeaseExpired(ProjectLeaseExpired),
    StorageProblem(StorageProblem),
    OperationIdReused(OperationIdReused),
    InvalidRequest(InvalidRequest),
    RevisionConflict(RevisionConflict),
    ActionRejected(ActionRejected),
    ReferenceNotFound(ReferenceNotFound),
    ResourceBusy(ResourceBusy),
    RecoveryRequired(RecoveryRequired),
    CapabilityUnavailable(CapabilityUnavailable),
    SubbankConflict(SubbankConflict),
    UnreadableProject(UnreadableProject),
    DistributionConflict(DistributionConflict),
    ExportBlocked(ExportBlocked),
    InputLeaseEnded(InputLeaseEnded),
    EditingSessionEnded(EditingSessionEnded),
    DeviceUnavailable(DeviceUnavailable),
    EngineFailed(EngineFailed),
    JobFailed(JobFailed),
    AnalysisFailed(AnalysisFailed),
    AnalysisUnavailable(AnalysisUnavailable),
}

/// 断りや入力の誤りの失敗の形。 runtime は値で返すので、code と文はここで付ける。
#[derive(Debug)]
pub(crate) struct Stated {
    pub(crate) code: &'static str,
    pub(crate) class: Class,
    pub(crate) message: &'static str,
}

impl std::fmt::Display for Stated {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.message)
    }
}

impl std::error::Error for Stated {}

impl Failure for Stated {
    fn code(&self) -> &'static str {
        self.code
    }

    fn class(&self) -> Class {
        self.class
    }
}

impl Details {
    /// 何も書かずに断ったもの。 確定の状態は分類の既定で、旧いコマンドの答えと揃う。
    ///
    /// # Errors
    ///
    /// 分類が内部の不変条件の破れなら、`errors[]` へ出す失敗を返す。
    pub(crate) fn stated(
        code: &'static str,
        class: Class,
        message: &'static str,
        phase: &'static str,
    ) -> Result<Self, Unexpected> {
        Self::expected(
            &Stated {
                code,
                class,
                message,
            },
            class.outcome(),
            phase,
        )
    }
}

/// 同じ操作の識別子で、違う要求が来た。 runtime は値で返すので、失敗の形はここで付ける。
#[derive(Debug, thiserror::Error)]
#[error("この操作は、別の内容でもう受け付けています。画面を読み込み直してください。")]
pub(crate) struct ReusedOperation;

impl Failure for ReusedOperation {
    fn code(&self) -> &'static str {
        "graphql.operation_id_reused"
    }

    fn class(&self) -> Class {
        Class::Conflict
    }
}

/// 確定を伴う意図の受領証。
#[derive(SimpleObject, Debug, Clone)]
pub(crate) struct MutationReceipt {
    pub(crate) operation_id: OperationId,
    pub(crate) commit: CommitState,
    pub(crate) revision: Revision,
    pub(crate) replayed: bool,
}

/// `errors[]` に出す失敗。 resolver は `?` で返す。
#[derive(Debug, Clone, Copy)]
pub(crate) struct Unexpected {
    pub(crate) code: &'static str,
    pub(crate) class: Class,
    pub(crate) outcome: Outcome,
    pub(crate) action: Action,
    pub(crate) phase: &'static str,
    /// 持ち主がもう記録したか。 [`Executor`](crate::Executor) は重ねて記録しない。
    pub(crate) recorded: bool,
}

impl Unexpected {
    pub(crate) fn of<E: Failure + ?Sized>(e: &E, outcome: Outcome, phase: &'static str) -> Self {
        Self {
            code: e.code(),
            class: e.class(),
            outcome,
            action: e.action(),
            phase,
            recorded: e.recorded(),
        }
    }
}

// `Failure` の文言は載せない。 枝に分けていない失敗の説明は、利用者に見せる文とは限らない。
// 本人に次の手があるものだけを、分類で選んで伝える。
impl fmt::Display for Unexpected {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if matches!(self.code, "runtime.lease_expired" | "app.no_project") {
            return RuntimeError::LeaseExpired.fmt(f);
        }
        f.write_str(match self.class {
            Class::Storage => koeru_failure::STORAGE_MESSAGE,
            Class::TransientIo => koeru_failure::TRANSIENT_IO_MESSAGE,
            Class::Corrupt => koeru_failure::CORRUPT_MESSAGE,
            Class::Conflict => "中身が変わっています。画面を読み込み直してください。",
            _ => koeru_failure::UNEXPECTED_MESSAGE,
        })
    }
}
