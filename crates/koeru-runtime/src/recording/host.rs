//! 録音の意図（`recording.graphql` の Mutation）。
//!
//! マイクと録音中かどうかは、収録の状態を持つ側にある。 そこを通る意図は [`RecordingHost`] で
//! 呼ぶ。 台帳だけで済む意図（録る順、テイクの名前）はここで当てる。 収録の状態の鍵を取らないので、
//! テイクを確定しているあいだも待たない。

use std::path::Path;

use koeru_core::db::{Answer, CaptureId, CaptureIntent, LedgerError, OperationId};
use koeru_core::guide::GuideTempo;
use koeru_core::order::Mode;
use koeru_failure::Failure as _;
use koeru_model::id::SubbankId;

use crate::audio::InputLeaseId;
use crate::host::{self, Applied, Based, HostFailure};
use crate::lease::ProjectLease;
use crate::runtime::ProjectRuntime;

/// `startTake` の要求。 `row` も `subbank` も無ければ、録る順の先頭。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StartRequest {
    pub input: InputLeaseId,
    pub row: Option<String>,
    /// `row` を省いたときに、録る順をこの枠に絞る。
    pub subbank: Option<SubbankId>,
}

/// `adoptTake` の要求。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdoptRequest {
    pub base_revision: String,
    pub row: String,
    pub take: i32,
}

/// 録り終えたことへの答え。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FinishAnswer {
    Committed {
        take: i32,
        /// 台帳の受領証で答えた。 起動し直したあとの送り直しは、メモリの控えに無い。
        replayed: bool,
    },
    /// 台帳の受領証が、同じ識別子で別の録音を指している。
    OperationIdReused,
    /// テイクになったか捨てたかで、もう閉じている。
    CaptureClosed,
    /// 落ちたあとに残った録音。 復旧の側で採るか捨てる。
    RecoveryRequired,
}

impl FinishAnswer {
    /// 答えた時点の版を添える。 台帳の受領証で答えたものも、確定したと数える。
    #[must_use]
    pub const fn at(self, revision: String) -> Applied<Self> {
        Applied {
            committed: matches!(self, Self::Committed { .. }),
            value: self,
            revision,
        }
    }
}

impl From<Answer> for FinishAnswer {
    fn from(answer: Answer) -> Self {
        match answer {
            Answer::Replayed(receipt) => Self::Committed {
                take: receipt.take_id,
                replayed: true,
            },
            Answer::OperationIdReused(_) => Self::OperationIdReused,
            Answer::CaptureClosed(_) => Self::CaptureClosed,
        }
    }
}

/// 録音の意図を、収録の状態を持つ側で走らせる口。
///
/// 実装は貸与を確かめ、収録の状態の鍵の下で走らせる。
pub trait RecordingHost: Send + Sync + 'static {
    /// # Errors
    ///
    /// 貸与が切れている、行か枠が無い、もう録っている、マイクか保存先を使えない。
    fn start(
        &self,
        lease: ProjectLease,
        request: &StartRequest,
    ) -> Result<CaptureIntent, HostFailure>;

    /// 確定したあとの解析で落ちても、答えは [`FinishAnswer::Committed`]。
    ///
    /// # Errors
    ///
    /// 貸与が切れている、予定が無い、確定する前に落ちた。
    fn finish(
        &self,
        lease: ProjectLease,
        operation: &OperationId,
        capture: &CaptureId,
    ) -> Result<Applied<FinishAnswer>, HostFailure>;

    /// # Errors
    ///
    /// 貸与が切れている、その行にそのテイクが無い、テイクが無効、録っている途中、台帳を書けない。
    fn adopt(
        &self,
        lease: ProjectLease,
        request: &AdoptRequest,
    ) -> Result<Applied<Based<()>>, HostFailure>;

    /// # Errors
    ///
    /// 貸与が切れている、録っている途中、台帳を書けない。
    fn set_guide_tempo(
        &self,
        lease: ProjectLease,
        tempo: GuideTempo,
    ) -> Result<Applied<()>, HostFailure>;

    /// 保存先の空き（バイト）。 引けなければ `None`。
    fn available_bytes(&self, root: &Path) -> Option<u64>;
}

fn refused(e: LedgerError) -> HostFailure {
    let outcome = e.class().outcome();
    HostFailure::of(e, outcome)
}

/// 指したテイクが無い失敗。
#[must_use]
pub fn unknown_take() -> HostFailure {
    refused(LedgerError::UnknownTake)
}

/// 指した録音が無い失敗。
#[must_use]
pub fn unknown_capture() -> HostFailure {
    refused(LedgerError::UnknownCapture)
}

/// 録る順を本人の操作で切り替える（`REQ-H7KYYF` の (b)）。 自動の移行は、もうこれを動かさない。
///
/// # Errors
///
/// 貸与が切れている、台帳を書けない。
pub fn choose_order(
    runtime: &ProjectRuntime,
    lease: &ProjectLease,
    mode: Mode,
) -> Result<Applied<()>, HostFailure> {
    host::commit(&mut *runtime.writer(lease)?, |l| {
        l.set_recording_order(mode, true)
    })
}

/// テイクに名前を付ける・変える・消す。 前後の空白を除いて空なら消す。
///
/// # Errors
///
/// 貸与が切れている、テイクが無い（[`LedgerError::UnknownTake`]）、台帳を書けない。
pub fn rename_take(
    runtime: &ProjectRuntime,
    lease: &ProjectLease,
    take: i32,
    label: Option<&str>,
) -> Result<Applied<()>, HostFailure> {
    let label = label.map(str::trim).filter(|l| !l.is_empty());
    host::commit(&mut *runtime.writer(lease)?, |l| {
        l.set_take_label(take, label)?
            .map(|_| ())
            .ok_or(LedgerError::UnknownTake)
    })
}
