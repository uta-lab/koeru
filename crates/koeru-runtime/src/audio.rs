//! 音声の入出力の口（`meta/specs/application/schema/audio.graphql`）。
//!
//! この crate は音声の engine を引かない（`tests/purity.rs`、`DEC-PN82FW`）。 デバイスを
//! 開く処理は [`AudioHost`] の実装が持ち、ここは consumer から見える値だけを持つ。

use std::fmt;
use std::str::FromStr;

use koeru_failure::{Class, Failure};
use koeru_model::leak::LeakCheck;
use uuid::Uuid;

use crate::ProjectLease;
pub use crate::feed::Watch;
use crate::host::{Applied, HostFailure};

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

/// 名指しせずに止めた結果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CurrentStopped {
    Stopped(PlaybackId),
    /// 何も鳴っていなかった。 `last` は最後に鳴らして鳴り終わったもの。
    Nothing {
        last: Option<PlaybackId>,
    },
}

/// いま流れている音の包絡の1枚（`REQ-H6C037`）。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct InputFrame {
    /// 排出しはじめてからの通算の標本数（マスターの時間軸）。 1枚ごとに増える。
    pub position: u64,
    /// 目盛りごとの最小と最大。 古いものが先頭。
    pub steps: Vec<(f32, f32)>,
    /// ストリームを開いてからフルスケールに達した回数（`REQ-XBTGR5`）。
    pub clipped_runs: u64,
    pub preroll_ms: u64,
    /// この受け手が前に受け取った1枚から、受け取らずに置き換わった枚数。
    pub dropped: u64,
}

/// 入力の経過。
#[derive(Debug, Clone)]
pub enum InputSeen {
    Frame(InputFrame),
    /// 録っている途中で書けなくなり、録音がそこで終わった。 入力は開いたままで、流れも続く。
    WriteFailed(HostFailure),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlaybackEnd {
    Completed,
    Stopped,
}

/// 再生の経過。 `Ended` が最後の1件。
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PlaybackSeen {
    Progress { position_ms: f64 },
    Ended(PlaybackEnd),
}

/// 入力への貸与が生きていない。 選び直した、外れた、project を閉じた。
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("マイクが切り替わったか、外れています。つながっているか確かめて、もう一度押してください。")]
pub struct InputLeaseEnded;

impl InputLeaseEnded {
    pub const CODE: &'static str = "audio.input_lease_ended";
}

impl Failure for InputLeaseEnded {
    fn code(&self) -> &'static str {
        Self::CODE
    }

    fn class(&self) -> Class {
        Class::Conflict
    }
}

/// 開いた入力を指す操作の答え。
pub type InputAnswer<T> = Result<T, InputLeaseEnded>;

/// `armInput` の要求。
#[derive(Clone, PartialEq, Eq)]
pub struct ArmRequest {
    /// デバイスの識別子。 記録に載せない。
    pub device: String,
}

impl fmt::Debug for ArmRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ArmRequest").finish_non_exhaustive()
    }
}

/// `calibrateInput` の要求。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CalibrateRequest {
    pub input: InputLeaseId,
    pub duration_ms: u64,
}

/// `mixInputChannels` の要求。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MixRequest {
    pub input: InputLeaseId,
}

/// 音声の入出力を持つ側。
///
/// `environment` は収録の状態のロックを取らない。 テイクの確定はそのロックを数秒握る。
///
/// [`Applied`] を返す3つは、受け入れたら確定と言う。 開いたストリームやゲインは台帳に
/// 載らないが、送り直しで走らせ直すと2回当たる。
///
/// どの操作も、`Err` は project への貸与が切れている、デバイスや台帳を扱えない、
/// いまの状態では受けられない、のどれか。
pub trait AudioHost: Send + Sync + 'static {
    fn environment(&self) -> Result<AudioEnvironment, HostFailure>;
    /// いま開いている入力。 開いていなければ `None`。 開きも閉じもしない。
    fn current_input(&self, project: ProjectLease) -> Result<Option<InputLease>, HostFailure>;
    fn arm(
        &self,
        project: ProjectLease,
        request: &ArmRequest,
    ) -> Result<Applied<InputLease>, HostFailure>;
    fn probe(
        &self,
        input: InputLeaseId,
        duration_ms: u64,
    ) -> Result<InputAnswer<Probe>, HostFailure>;
    fn calibrate(
        &self,
        project: ProjectLease,
        request: &CalibrateRequest,
    ) -> Result<Applied<InputAnswer<Calibrated>>, HostFailure>;
    /// 返すのは戻したゲイン。
    fn restore_saved_gain(&self, input: InputLeaseId) -> Result<InputAnswer<f32>, HostFailure>;
    fn mix_channels(
        &self,
        project: ProjectLease,
        request: &MixRequest,
    ) -> Result<Applied<InputAnswer<ChannelSource>>, HostFailure>;
    fn check_guide_leak(
        &self,
        input: InputLeaseId,
        tone: i32,
    ) -> Result<InputAnswer<LeakCheck>, HostFailure>;
    fn play_guide_pitch(
        &self,
        input: InputLeaseId,
        tone: i32,
    ) -> Result<InputAnswer<Started>, HostFailure>;
    fn play_take(&self, project: ProjectLease, take: i32) -> Result<Started, HostFailure>;
    fn audition_take(
        &self,
        project: ProjectLease,
        take: i32,
        tone: i32,
        length_ms: f64,
    ) -> Result<Started, HostFailure>;
    /// 止めたら `true`。 もう鳴り終わっていたら `false`。
    fn stop_playback(&self, playback: PlaybackId) -> Result<bool, HostFailure>;
    /// 鳴っている音を、名前を知らないまま止める。 名前があるときは [`Self::stop_playback`] を使う
    /// ——こちらは、待つあいだに鳴らし始めた別の音も止めてしまう。
    fn stop_current_playback(&self) -> Result<CurrentStopped, HostFailure>;
    /// 入力の包絡。 最初の1枚はいまの状態で、貸与が終わると流れも終わる。
    ///
    /// 収録の状態のロックを取らない。 詰まった受け手には、古いものを捨てて最新だけを渡す。
    /// 書き込みの失敗は捨てない。 録音を止めるか次を始めるまで、あとから見ても届く。
    fn input_envelope(&self, input: InputLeaseId) -> Result<Watch<InputSeen>, HostFailure>;
    /// 再生の経過。 終わりを1件流して閉じる。 覚えていない再生は、止まったものとして答える。
    ///
    /// 収録の状態のロックを取らない。 位置は引かれたときに読むので、詰まっても溜まらない。
    fn playback_events(&self, playback: PlaybackId) -> Result<Watch<PlaybackSeen>, HostFailure>;
}
