//! 音声の入出力の口（`meta/specs/application/schema/audio.graphql`）。
//!
//! この crate は音声の engine を引かない（`tests/purity.rs`、`DEC-PN82FW`）。 デバイスを
//! 開く処理は [`AudioHost`] の実装が持ち、ここは consumer から見える値と、確定を伴う
//! 意図の受領証を持つ。
//!
//! # 受領証はプロセスの中にだけ持つ
//!
//! 受領証を返す意図はどれも project への貸与を取り、貸与はプロセスを越えない。
//! 起動し直したあとの送り直しは、貸与の失効で断られる。

use std::collections::VecDeque;
use std::fmt;
use std::str::FromStr;
use std::sync::{Arc, Mutex};

use koeru_failure::{Action, Class, Failure, Outcome};
use koeru_model::leak::LeakCheck;
use uuid::Uuid;

use crate::{OperationId, ProjectLease, RuntimeError};

/// 受領証を覚えておく件数。 送り直しは直前の意図に対して来るので、古いものから忘れる。
const REMEMBERED: usize = 64;

/// 版を読めなかったときの受領証の版。
const UNKNOWN_REVISION: &str = "unknown";

/// 読み戻した文字列が UUID の形でない。
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("音声の貸与の形が読めない")]
pub struct ParseIdError;

impl Failure for ParseIdError {
    fn code(&self) -> &'static str {
        "audio.id_parse_failed"
    }

    fn class(&self) -> Class {
        Class::InvalidInput
    }
}

macro_rules! session_id {
    ($(#[$doc:meta])* $name:ident) => {
        $(#[$doc])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub struct $name(Uuid);

        impl $name {
            /// 新しい値を振る。 同じ値を二度と振らない。
            #[must_use]
            pub fn generate() -> Self {
                Self(Uuid::new_v4())
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                fmt::Display::fmt(&self.0, f)
            }
        }

        impl FromStr for $name {
            type Err = ParseIdError;

            fn from_str(s: &str) -> Result<Self, Self::Err> {
                Uuid::parse_str(s).map(Self).map_err(|_| ParseIdError)
            }
        }
    };
}

session_id!(
    /// 開いている入力ストリームへの貸与。 開き直すと別の値になる。
    InputLeaseId
);
session_id!(
    /// 鳴らしている1回。
    PlaybackId
);

/// 選べる入力デバイス。
#[derive(Clone, PartialEq, Eq)]
pub struct InputDevice {
    pub id: String,
    /// 本人が付けた名前を含みうる。 記録に載せない。
    pub name: String,
    pub is_default: bool,
    pub native_sample_rate_hz: u32,
    pub channel_count: u16,
}

impl fmt::Debug for InputDevice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("InputDevice").finish_non_exhaustive()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutputRoute {
    Headphones,
    Speakers,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioEnvironment {
    pub input_devices: Vec<InputDevice>,
    pub output_route: OutputRoute,
}

/// OS 側の音声加工（`REQ-6TJV2S`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MicProcessing {
    Standard,
    VoiceIsolation,
    WideSpectrum,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GainControl {
    Hardware,
    Software,
    Unavailable,
}

/// どこからモノラルを作るか（`REQ-9FWDSQ`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChannelSource {
    pub mixed: bool,
    /// 混ぜていないときに使っている1本。
    pub channel: Option<u32>,
    pub may_mix: bool,
}

/// 開いた入力。
#[derive(Clone, PartialEq)]
pub struct InputLease {
    pub id: InputLeaseId,
    /// デバイスの識別子。 記録に載せない。
    pub device: String,
    pub processing: MicProcessing,
    pub gain_control: GainControl,
    /// 保存してあるゲインと、いまのゲイン。 差が無ければ `None`。
    pub gain_drift: Option<(f32, f32)>,
    pub channels: ChannelSource,
    pub last_leak: Option<LeakCheck>,
}

impl fmt::Debug for InputLease {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("InputLease")
            .field("id", &self.id)
            .finish_non_exhaustive()
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Probe {
    pub peak: f32,
    pub alive: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Calibrated {
    pub gain: Option<f32>,
    pub control: GainControl,
    /// 無音なら `None`。
    pub peak_dbfs: Option<f64>,
    pub settled: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Started {
    pub id: PlaybackId,
    pub duration_ms: f64,
}

/// host の側で起きた失敗。 code・分類・次の手・確定の状態は、起こした層のものを運ぶ。
///
/// 文は運ばない。 host の側の文は任意の文字列で、値が混ざらないと型で言えない
/// （`DEC-F4THVT`）。 consumer は code で分ける。
#[derive(Debug, Clone, thiserror::Error)]
#[error("音声の操作が失敗した")]
pub struct HostFailure {
    pub code: &'static str,
    pub class: Class,
    pub action: Action,
    pub outcome: Outcome,
}

impl Failure for HostFailure {
    fn code(&self) -> &'static str {
        self.code
    }

    fn class(&self) -> Class {
        self.class
    }

    fn action(&self) -> Action {
        self.action
    }
}

/// 音声の操作が失敗した理由。
#[derive(Debug, Clone, thiserror::Error)]
pub enum AudioError {
    /// project への貸与が生きていない。
    #[error("project への貸与がもう生きていない")]
    ProjectLeaseExpired,
    /// 入力への貸与が生きていない。 選び直した、外れた、project を閉じた。
    #[error("入力への貸与がもう生きていない")]
    InputLeaseEnded,
    #[error(transparent)]
    Host(#[from] HostFailure),
}

impl AudioError {
    /// 確定の状態。 貸与の失効は、何も書く前に断る。
    #[must_use]
    pub fn outcome(&self) -> Outcome {
        match self {
            Self::ProjectLeaseExpired | Self::InputLeaseEnded => Outcome::NotCommitted,
            Self::Host(e) => e.outcome,
        }
    }
}

impl Failure for AudioError {
    fn code(&self) -> &'static str {
        match self {
            Self::ProjectLeaseExpired => RuntimeError::LeaseExpired.code(),
            Self::InputLeaseEnded => "audio.input_lease_ended",
            Self::Host(e) => e.code,
        }
    }

    fn class(&self) -> Class {
        match self {
            Self::ProjectLeaseExpired => RuntimeError::LeaseExpired.class(),
            Self::InputLeaseEnded => Class::Conflict,
            Self::Host(e) => e.class,
        }
    }

    fn action(&self) -> Action {
        match self {
            Self::Host(e) => e.action,
            Self::ProjectLeaseExpired | Self::InputLeaseEnded => self.class().action(),
        }
    }
}

/// 音声の入出力を持つ側。
///
/// `environment` は収録の状態のロックを取らない。 テイクの確定はそのロックを数秒握る。
pub trait AudioHost: Send + Sync + 'static {
    fn environment(&self) -> Result<AudioEnvironment, AudioError>;
    /// project の版。 貸与が生きていなければ `None`。
    fn revision(&self, project: &ProjectLease) -> Option<String>;
    fn arm(&self, project: &ProjectLease, device: &str) -> Result<InputLease, AudioError>;
    fn probe(&self, input: InputLeaseId, duration_ms: u64) -> Result<Probe, AudioError>;
    fn calibrate(
        &self,
        project: &ProjectLease,
        input: InputLeaseId,
        duration_ms: u64,
    ) -> Result<Calibrated, AudioError>;
    /// 返すのは戻したゲイン。
    fn restore_saved_gain(&self, input: InputLeaseId) -> Result<f32, AudioError>;
    fn mix_channels(
        &self,
        project: &ProjectLease,
        input: InputLeaseId,
    ) -> Result<ChannelSource, AudioError>;
    fn check_guide_leak(&self, input: InputLeaseId, tone: i32) -> Result<LeakCheck, AudioError>;
    fn play_guide_pitch(&self, input: InputLeaseId, tone: i32) -> Result<Started, AudioError>;
    fn play_take(&self, project: &ProjectLease, take: i32) -> Result<Started, AudioError>;
    fn audition_take(
        &self,
        project: &ProjectLease,
        take: i32,
        tone: i32,
        length_ms: f64,
    ) -> Result<Started, AudioError>;
    /// 止めたら `true`。 もう鳴り終わっていたら `false`。
    fn stop_playback(&self, playback: PlaybackId) -> Result<bool, AudioError>;
}

/// 確定を伴う意図の要求。 同じ識別子の送り直しと突き合わせる。
#[derive(Debug, Clone, PartialEq, Eq)]
enum Request {
    Arm {
        project: ProjectLease,
        device: String,
    },
    Calibrate {
        project: ProjectLease,
        input: InputLeaseId,
        duration_ms: u64,
    },
    Mix {
        project: ProjectLease,
        input: InputLeaseId,
    },
}

#[derive(Debug, Clone)]
enum Done {
    Armed(InputLease),
    Calibrated(Calibrated),
    Mixed(ChannelSource),
}

#[derive(Debug)]
struct Remembered {
    operation: OperationId,
    request: Request,
    done: Done,
    revision: String,
}

/// 確定を伴う意図の受領証。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioReceipt {
    pub operation: OperationId,
    pub revision: String,
    pub replayed: bool,
}

/// 確定を伴う意図の答え。
#[derive(Debug, Clone)]
pub struct Answered<T> {
    pub receipt: AudioReceipt,
    pub result: Answer<T>,
}

#[derive(Debug, Clone)]
pub enum Answer<T> {
    Done(T),
    /// 同じ識別子で違う要求が来た。 受領証は先に処理した操作のもの。
    OperationIdReused,
    Failed(AudioError),
}

/// 音声の意図を受ける入口。 アプリに1つ。
pub struct AudioService {
    host: Arc<dyn AudioHost>,
    remembered: Mutex<VecDeque<Remembered>>,
}

impl fmt::Debug for AudioService {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AudioService").finish_non_exhaustive()
    }
}

impl AudioService {
    #[must_use]
    pub fn new(host: Arc<dyn AudioHost>) -> Self {
        Self {
            host,
            remembered: Mutex::new(VecDeque::new()),
        }
    }

    /// 受領証の要らない操作は、host をそのまま呼ぶ。
    #[must_use]
    pub fn host(&self) -> &dyn AudioHost {
        &*self.host
    }

    /// マイクを選んでストリームを開く。
    ///
    /// # Errors
    ///
    /// 受領証の控えの mutex が毒されている。 操作の失敗は [`Answer::Failed`]。
    pub fn arm(
        &self,
        operation: &OperationId,
        project: ProjectLease,
        device: &str,
    ) -> Result<Answered<InputLease>, RuntimeError> {
        self.once(
            operation,
            Request::Arm {
                project,
                device: device.to_owned(),
            },
            &project,
            || self.host.arm(&project, device),
            Done::Armed,
            |done| match done {
                Done::Armed(v) => Some(v),
                Done::Calibrated(_) | Done::Mixed(_) => None,
            },
        )
    }

    /// 入力レベルを校正する。
    ///
    /// # Errors
    ///
    /// [`Self::arm`] と同じ。
    pub fn calibrate(
        &self,
        operation: &OperationId,
        project: ProjectLease,
        input: InputLeaseId,
        duration_ms: u64,
    ) -> Result<Answered<Calibrated>, RuntimeError> {
        self.once(
            operation,
            Request::Calibrate {
                project,
                input,
                duration_ms,
            },
            &project,
            || self.host.calibrate(&project, input, duration_ms),
            Done::Calibrated,
            |done| match done {
                Done::Calibrated(v) => Some(v),
                Done::Armed(_) | Done::Mixed(_) => None,
            },
        )
    }

    /// 全チャンネルを混ぜる。
    ///
    /// # Errors
    ///
    /// [`Self::arm`] と同じ。
    pub fn mix_channels(
        &self,
        operation: &OperationId,
        project: ProjectLease,
        input: InputLeaseId,
    ) -> Result<Answered<ChannelSource>, RuntimeError> {
        self.once(
            operation,
            Request::Mix { project, input },
            &project,
            || self.host.mix_channels(&project, input),
            Done::Mixed,
            |done| match done {
                Done::Mixed(v) => Some(v),
                Done::Armed(_) | Done::Calibrated(_) => None,
            },
        )
    }

    /// 同じ識別子の意図を1回だけ実行する。 失敗は覚えない——送り直しはもう一度試す。
    fn once<T: Clone>(
        &self,
        operation: &OperationId,
        request: Request,
        project: &ProjectLease,
        run: impl FnOnce() -> Result<T, AudioError>,
        keep: fn(T) -> Done,
        pick: fn(&Done) -> Option<&T>,
    ) -> Result<Answered<T>, RuntimeError> {
        // 実行のあいだも握る。 離すと、同じ識別子の2つが両方とも実行される。
        let mut remembered = self.remembered.lock().map_err(|_| RuntimeError::Poisoned)?;
        let receipt = |revision: String, replayed| AudioReceipt {
            operation: operation.clone(),
            revision,
            replayed,
        };
        if let Some(earlier) = remembered.iter().find(|r| r.operation == *operation) {
            let result = match pick(&earlier.done) {
                Some(value) if earlier.request == request => Answer::Done(value.clone()),
                _ => Answer::OperationIdReused,
            };
            return Ok(Answered {
                receipt: receipt(earlier.revision.clone(), true),
                result,
            });
        }
        let done = run();
        let revision = self
            .host
            .revision(project)
            .unwrap_or_else(|| UNKNOWN_REVISION.to_owned());
        let result = match done {
            Ok(value) => {
                if remembered.len() >= REMEMBERED {
                    remembered.pop_front();
                }
                remembered.push_back(Remembered {
                    operation: operation.clone(),
                    request,
                    done: keep(value.clone()),
                    revision: revision.clone(),
                });
                Answer::Done(value)
            }
            Err(e) => Answer::Failed(e),
        };
        Ok(Answered {
            receipt: receipt(revision, false),
            result,
        })
    }
}
