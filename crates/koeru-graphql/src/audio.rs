//! 音声の入出力（`audio.graphql`）。
//!
//! 予期できる失敗は、分類から union の型を選ぶ。 union に無い分類は `errors[]` に出る。

use async_graphql::futures_util::stream::{self, Stream, StreamExt as _};
use async_graphql::{
    Context, Enum, InputObject, Object, Result, SimpleObject, Subscription, Union,
};
use koeru_failure::{Class, Outcome};
use koeru_runtime::audio as port;
use koeru_runtime::host::HostFailure;

use crate::Services;
use crate::intent::{Settled, expired, settle, unhandled, unread};
use crate::problem::{
    ActionRejected, CapabilityUnavailable, Details, DeviceUnavailable, EngineFailed,
    InputLeaseEnded, MutationReceipt, OperationIdReused, ProjectLeaseExpired, ReferenceNotFound,
    ResourceBusy, Stated, StorageProblem, Unexpected,
};
use crate::scalars::{
    DeviceId, InputLeaseId, OperationId, PlaybackId, ProjectLease, SampleCount, TakeId,
};
use crate::shared::EnvelopeStep;

/// 予期できる失敗の種類。 union の型に対応する。
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    ProjectLeaseExpired,
    Device,
    Busy,
    Unsupported,
    Rejected,
    NotFound,
    Engine,
    Storage,
}

fn kind(e: &HostFailure) -> Option<Kind> {
    if expired(e) {
        return Some(Kind::ProjectLeaseExpired);
    }
    // 台帳に無いテイク。 分類は衝突だが、契約では指したものが無いと返す。
    if e.code == "ledger.unknown_take" {
        return Some(Kind::NotFound);
    }
    // 合成器の失敗。 分類は直し方（oto を直す、素材を取り戻す）を言うので、code で見分ける。
    if e.code.starts_with("synth.") {
        return Some(Kind::Engine);
    }
    Some(match e.class {
        Class::DeviceUnavailable => Kind::Device,
        Class::Busy => Kind::Busy,
        Class::Unsupported => Kind::Unsupported,
        Class::Rejected => Kind::Rejected,
        Class::EngineFailed => Kind::Engine,
        // 分け方は `intent::storage` と同じ。
        Class::Storage | Class::TransientIo | Class::Corrupt => Kind::Storage,
        _ => return None,
    })
}

/// 失敗を union の型へ写す。 `pick` が `None` を返す種類は、その union に無い。
fn refused<T>(
    e: &HostFailure,
    phase: &'static str,
    pick: impl Fn(Kind) -> Option<fn(Details) -> T>,
) -> std::result::Result<T, Unexpected> {
    match kind(e).and_then(pick) {
        Some(make) => Ok(make(Details::expected(e, e.outcome, phase)?)),
        None => Err(unhandled(e, phase)),
    }
}

/// 入力への貸与が切れている答え。 何も触らずに断っている。
fn ended(phase: &'static str) -> std::result::Result<InputLeaseEnded, Unexpected> {
    Ok(InputLeaseEnded::new(Details::expected(
        &port::InputLeaseEnded,
        Outcome::NotCommitted,
        phase,
    )?))
}

fn millis(duration_ms: i32) -> u64 {
    u64::try_from(duration_ms).unwrap_or(0)
}

/// 測らずに無音と読むと、届いているストリームを落とす。 consumer の欠陥なので、結果ではなく
/// 要求の誤りとして断る（`DEC-F4THVT`）。
fn probe_millis(duration_ms: i32, phase: &'static str) -> std::result::Result<u64, Unexpected> {
    u64::try_from(duration_ms)
        .ok()
        .filter(|ms| *ms > 0)
        .ok_or_else(|| {
            let e = Stated {
                code: "audio.invalid_duration",
                class: Class::InvalidInput,
                message: "測る長さが正でない",
            };
            Unexpected::of(&e, Outcome::NotStarted, phase)
        })
}

/// 台帳の識別子として読めない値は、どのテイクも指さない番号にする。
fn take_number(take: &TakeId) -> i32 {
    take.0.parse().unwrap_or(-1)
}

/// 読めない識別子は、開いているどの入力も指さない。
fn on_input<T>(
    input: &InputLeaseId,
    run: impl FnOnce(port::InputLeaseId) -> std::result::Result<port::InputAnswer<T>, HostFailure>,
) -> std::result::Result<port::InputAnswer<T>, HostFailure> {
    input.0.parse().map_or(Ok(Err(port::InputLeaseEnded)), run)
}

/// 受領証を返さない操作の、project への貸与の確かめ。
fn project(
    services: &Services,
    lease: &ProjectLease,
) -> std::result::Result<koeru_runtime::ProjectLease, HostFailure> {
    Ok(services.project(&lease.0)?.1)
}

// ## 読み

#[derive(Enum, Clone, Copy, Debug, PartialEq, Eq)]
enum OutputRoute {
    Headphones,
    Speakers,
    Unknown,
}

#[derive(SimpleObject)]
struct InputDevice {
    id: DeviceId,
    name: String,
    is_default: bool,
    native_sample_rate: i32,
    channel_count: i32,
}

#[derive(SimpleObject)]
struct AudioEnvironment {
    input_devices: Vec<InputDevice>,
    output_route: OutputRoute,
}

impl From<port::AudioEnvironment> for AudioEnvironment {
    fn from(a: port::AudioEnvironment) -> Self {
        Self {
            input_devices: a
                .input_devices
                .into_iter()
                .map(|d| InputDevice {
                    id: DeviceId(d.id),
                    name: d.name,
                    is_default: d.is_default,
                    native_sample_rate: i32::try_from(d.native_sample_rate_hz).unwrap_or(i32::MAX),
                    channel_count: i32::from(d.channel_count),
                })
                .collect(),
            output_route: match a.output_route {
                port::OutputRoute::Headphones => OutputRoute::Headphones,
                port::OutputRoute::Speakers => OutputRoute::Speakers,
                port::OutputRoute::Unknown => OutputRoute::Unknown,
            },
        }
    }
}

#[derive(Union)]
enum AudioEnvironmentResult {
    AudioEnvironment(AudioEnvironment),
    CapabilityUnavailable(CapabilityUnavailable),
    DeviceUnavailable(DeviceUnavailable),
}

#[derive(Debug, Default)]
pub(crate) struct AudioQuery;

#[Object]
impl AudioQuery {
    async fn audio(&self, ctx: &Context<'_>) -> Result<AudioEnvironmentResult> {
        Ok(match ctx.data::<Services>()?.audio.environment() {
            Ok(environment) => AudioEnvironmentResult::AudioEnvironment(environment.into()),
            Err(e) => refused(&e, "audio.environment", |k| match k {
                Kind::Unsupported => Some(|d| {
                    AudioEnvironmentResult::CapabilityUnavailable(CapabilityUnavailable::new(d))
                }),
                Kind::Device => Some(|d| {
                    AudioEnvironmentResult::DeviceUnavailable(DeviceUnavailable::new(d, None))
                }),
                _ => None,
            })?,
        })
    }
}

// ## 意図の値

#[derive(Enum, Clone, Copy, Debug, PartialEq, Eq)]
enum MicProcessing {
    Standard,
    VoiceIsolation,
    WideSpectrum,
    Unknown,
}

#[derive(Enum, Clone, Copy, Debug, PartialEq, Eq)]
enum GainControl {
    Hardware,
    Software,
    Unavailable,
}

impl From<port::GainControl> for GainControl {
    fn from(g: port::GainControl) -> Self {
        match g {
            port::GainControl::Hardware => Self::Hardware,
            port::GainControl::Software => Self::Software,
            port::GainControl::Unavailable => Self::Unavailable,
        }
    }
}

#[derive(SimpleObject)]
struct GainDrift {
    saved_gain: f64,
    current_gain: f64,
}

#[derive(SimpleObject)]
struct ChannelSource {
    mixed: bool,
    channel: Option<i32>,
    may_mix: bool,
}

impl From<port::ChannelSource> for ChannelSource {
    fn from(c: port::ChannelSource) -> Self {
        Self {
            mixed: c.mixed,
            channel: c.channel.map(|n| i32::try_from(n).unwrap_or(i32::MAX)),
            may_mix: c.may_mix,
        }
    }
}

#[derive(SimpleObject, Clone)]
struct GuideLeakCheck {
    correlation: f64,
    lag_ms: f64,
    leaking: bool,
}

impl From<koeru_model::leak::LeakCheck> for GuideLeakCheck {
    fn from(c: koeru_model::leak::LeakCheck) -> Self {
        Self {
            correlation: c.correlation,
            lag_ms: c.lag_ms,
            leaking: c.leaking,
        }
    }
}

/// 開いた入力。
#[derive(SimpleObject)]
pub(crate) struct InputLease {
    id: InputLeaseId,
    device: DeviceId,
    processing: MicProcessing,
    gain_control: GainControl,
    gain_drift: Option<GainDrift>,
    channels: ChannelSource,
    last_guide_leak_check: Option<GuideLeakCheck>,
}

impl From<port::InputLease> for InputLease {
    fn from(i: port::InputLease) -> Self {
        Self {
            id: InputLeaseId(i.id.to_string()),
            device: DeviceId(i.device),
            processing: match i.processing {
                port::MicProcessing::Standard => MicProcessing::Standard,
                port::MicProcessing::VoiceIsolation => MicProcessing::VoiceIsolation,
                port::MicProcessing::WideSpectrum => MicProcessing::WideSpectrum,
                port::MicProcessing::Unknown => MicProcessing::Unknown,
            },
            gain_control: i.gain_control.into(),
            gain_drift: i.gain_drift.map(|(saved, current)| GainDrift {
                saved_gain: f64::from(saved),
                current_gain: f64::from(current),
            }),
            channels: i.channels.into(),
            last_guide_leak_check: i.last_leak.map(Into::into),
        }
    }
}

#[derive(InputObject)]
struct ArmInputInput {
    lease: ProjectLease,
    operation_id: OperationId,
    device: DeviceId,
}

#[derive(SimpleObject)]
struct ArmInputPayload {
    receipt: MutationReceipt,
    outcome: ArmInputOutcome,
}

#[derive(Union)]
enum ArmInputOutcome {
    InputArmed(InputArmed),
    DeviceUnavailable(DeviceUnavailable),
    ResourceBusy(ResourceBusy),
    CapabilityUnavailable(CapabilityUnavailable),
    StorageProblem(StorageProblem),
    ProjectLeaseExpired(ProjectLeaseExpired),
    OperationIdReused(OperationIdReused),
}

#[derive(SimpleObject)]
struct InputArmed {
    input: InputLease,
}

#[derive(InputObject)]
struct ProbeInputInput {
    input: InputLeaseId,
    duration_ms: i32,
}

#[derive(SimpleObject)]
struct ProbeInputPayload {
    outcome: ProbeInputOutcome,
}

#[derive(Union)]
enum ProbeInputOutcome {
    InputProbed(InputProbed),
    InputLeaseEnded(InputLeaseEnded),
    DeviceUnavailable(DeviceUnavailable),
}

#[derive(SimpleObject)]
struct InputProbed {
    peak: f64,
    alive: bool,
}

#[derive(InputObject)]
struct CalibrateInputInput {
    lease: ProjectLease,
    operation_id: OperationId,
    input: InputLeaseId,
    duration_ms: i32,
}

#[derive(SimpleObject)]
struct CalibrateInputPayload {
    receipt: MutationReceipt,
    outcome: CalibrateInputOutcome,
}

#[derive(Union)]
enum CalibrateInputOutcome {
    InputCalibrated(InputCalibrated),
    ActionRejected(ActionRejected),
    InputLeaseEnded(InputLeaseEnded),
    DeviceUnavailable(DeviceUnavailable),
    StorageProblem(StorageProblem),
    ProjectLeaseExpired(ProjectLeaseExpired),
    OperationIdReused(OperationIdReused),
}

#[derive(SimpleObject)]
struct InputCalibrated {
    gain: Option<f64>,
    control: GainControl,
    peak_dbfs: Option<f64>,
    settled: bool,
}

#[derive(InputObject)]
struct RestoreSavedGainInput {
    input: InputLeaseId,
}

#[derive(SimpleObject)]
struct RestoreSavedGainPayload {
    outcome: RestoreSavedGainOutcome,
}

#[derive(Union)]
enum RestoreSavedGainOutcome {
    SavedGainRestored(SavedGainRestored),
    ActionRejected(ActionRejected),
    InputLeaseEnded(InputLeaseEnded),
    DeviceUnavailable(DeviceUnavailable),
}

#[derive(SimpleObject)]
struct SavedGainRestored {
    gain: f64,
}

#[derive(InputObject)]
struct MixInputChannelsInput {
    lease: ProjectLease,
    operation_id: OperationId,
    input: InputLeaseId,
}

#[derive(SimpleObject)]
struct MixInputChannelsPayload {
    receipt: MutationReceipt,
    outcome: MixInputChannelsOutcome,
}

#[derive(Union)]
enum MixInputChannelsOutcome {
    InputChannelsMixed(InputChannelsMixed),
    ActionRejected(ActionRejected),
    InputLeaseEnded(InputLeaseEnded),
    StorageProblem(StorageProblem),
    ProjectLeaseExpired(ProjectLeaseExpired),
    OperationIdReused(OperationIdReused),
}

#[derive(SimpleObject)]
struct InputChannelsMixed {
    channels: ChannelSource,
}

#[derive(InputObject)]
struct CheckGuideLeakInput {
    input: InputLeaseId,
    tone: i32,
}

#[derive(SimpleObject)]
struct CheckGuideLeakPayload {
    outcome: CheckGuideLeakOutcome,
}

#[derive(Union)]
enum CheckGuideLeakOutcome {
    GuideLeakChecked(GuideLeakChecked),
    ActionRejected(ActionRejected),
    InputLeaseEnded(InputLeaseEnded),
    DeviceUnavailable(DeviceUnavailable),
}

#[derive(SimpleObject)]
struct GuideLeakChecked {
    check: GuideLeakCheck,
}

#[derive(InputObject)]
struct PlayGuidePitchInput {
    input: InputLeaseId,
    tone: i32,
}

#[derive(SimpleObject)]
struct PlayGuidePitchPayload {
    outcome: PlayGuidePitchOutcome,
}

#[derive(Union)]
enum PlayGuidePitchOutcome {
    PlaybackStarted(PlaybackStarted),
    ActionRejected(ActionRejected),
    InputLeaseEnded(InputLeaseEnded),
    DeviceUnavailable(DeviceUnavailable),
}

#[derive(SimpleObject)]
struct PlaybackStarted {
    playback: PlaybackId,
    duration_ms: f64,
}

impl From<port::Started> for PlaybackStarted {
    fn from(s: port::Started) -> Self {
        Self {
            playback: PlaybackId(s.id.to_string()),
            duration_ms: s.duration_ms,
        }
    }
}

#[derive(InputObject)]
struct PlayTakeInput {
    lease: ProjectLease,
    take: TakeId,
}

#[derive(SimpleObject)]
struct PlayTakePayload {
    outcome: PlayTakeOutcome,
}

#[derive(Union)]
enum PlayTakeOutcome {
    PlaybackStarted(PlaybackStarted),
    ReferenceNotFound(ReferenceNotFound),
    DeviceUnavailable(DeviceUnavailable),
    ProjectLeaseExpired(ProjectLeaseExpired),
}

#[derive(InputObject)]
struct AuditionTakeInput {
    lease: ProjectLease,
    take: TakeId,
    tone: i32,
    length_ms: f64,
}

#[derive(SimpleObject)]
struct AuditionTakePayload {
    outcome: AuditionTakeOutcome,
}

#[derive(Union)]
enum AuditionTakeOutcome {
    PlaybackStarted(PlaybackStarted),
    ReferenceNotFound(ReferenceNotFound),
    ActionRejected(ActionRejected),
    EngineFailed(EngineFailed),
    DeviceUnavailable(DeviceUnavailable),
    ProjectLeaseExpired(ProjectLeaseExpired),
}

#[derive(InputObject)]
struct StopPlaybackInput {
    playback: Option<PlaybackId>,
}

#[derive(SimpleObject)]
struct StopPlaybackPayload {
    outcome: StopPlaybackOutcome,
}

#[derive(Union)]
enum StopPlaybackOutcome {
    PlaybackStopped(PlaybackStopped),
    PlaybackAlreadyEnded(PlaybackAlreadyEnded),
    NothingPlaying(NothingPlaying),
}

#[derive(SimpleObject)]
struct PlaybackStopped {
    playback: PlaybackId,
}

#[derive(SimpleObject)]
struct PlaybackAlreadyEnded {
    playback: PlaybackId,
}

#[derive(SimpleObject)]
struct NothingPlaying {
    last_playback: Option<PlaybackId>,
}

impl From<port::CurrentStopped> for StopPlaybackOutcome {
    fn from(stopped: port::CurrentStopped) -> Self {
        match stopped {
            port::CurrentStopped::Stopped(id) => Self::PlaybackStopped(PlaybackStopped {
                playback: PlaybackId(id.to_string()),
            }),
            port::CurrentStopped::Nothing { last } => Self::NothingPlaying(NothingPlaying {
                last_playback: last.map(|id| PlaybackId(id.to_string())),
            }),
        }
    }
}

// ## 意図

fn arm_refusal(k: Kind) -> Option<fn(Details) -> ArmInputOutcome> {
    Some(match k {
        // 収録の途中は選び直せない。 union では混んでいると返す。
        Kind::Busy | Kind::Rejected => |d| ArmInputOutcome::ResourceBusy(ResourceBusy::new(d)),
        Kind::Unsupported => {
            |d| ArmInputOutcome::CapabilityUnavailable(CapabilityUnavailable::new(d))
        }
        Kind::Storage => |d| ArmInputOutcome::StorageProblem(StorageProblem::new(d)),
        // `Device` は選んだデバイスを添えるので、呼ぶ側が写す。
        Kind::Device | Kind::ProjectLeaseExpired | Kind::NotFound | Kind::Engine => return None,
    })
}

#[derive(Debug, Default)]
pub(crate) struct AudioMutation;

#[Object]
impl AudioMutation {
    async fn arm_input(&self, ctx: &Context<'_>, input: ArmInputInput) -> Result<ArmInputPayload> {
        const PHASE: &str = "audio.arm";
        let services = ctx.data::<Services>()?;
        let settled = settle(
            services,
            &input.lease.0,
            input.operation_id,
            PHASE,
            port::ArmRequest {
                device: input.device.0.clone(),
            },
            |lease, r| services.audio.arm(lease, r),
        )?;
        let (receipt, outcome) = match settled {
            Settled::Answered(opened, receipt) => (
                receipt,
                ArmInputOutcome::InputArmed(InputArmed {
                    input: opened.into(),
                }),
            ),
            Settled::Reused(p, receipt) => (receipt, ArmInputOutcome::OperationIdReused(p)),
            Settled::Expired(p, receipt) => (receipt, ArmInputOutcome::ProjectLeaseExpired(p)),
            Settled::Failed(e, receipt) if kind(&e) == Some(Kind::Device) => {
                let details = Details::expected(&e, e.outcome, PHASE)?;
                let p = DeviceUnavailable::new(details, Some(input.device));
                (receipt, ArmInputOutcome::DeviceUnavailable(p))
            }
            Settled::Failed(e, receipt) => (receipt, refused(&e, PHASE, arm_refusal)?),
        };
        Ok(ArmInputPayload { receipt, outcome })
    }

    async fn probe_input(
        &self,
        ctx: &Context<'_>,
        input: ProbeInputInput,
    ) -> Result<ProbeInputPayload> {
        const PHASE: &str = "audio.probe";
        let audio = &ctx.data::<Services>()?.audio;
        let duration_ms = probe_millis(input.duration_ms, PHASE)?;
        let probed = on_input(&input.input, |id| audio.probe(id, duration_ms));
        let outcome = match probed {
            Ok(Ok(p)) => ProbeInputOutcome::InputProbed(InputProbed {
                peak: f64::from(p.peak),
                alive: p.alive,
            }),
            Ok(Err(port::InputLeaseEnded)) => ProbeInputOutcome::InputLeaseEnded(ended(PHASE)?),
            Err(e) => refused(&e, PHASE, |k| match k {
                Kind::Device | Kind::Unsupported => {
                    Some(|d| ProbeInputOutcome::DeviceUnavailable(DeviceUnavailable::new(d, None)))
                }
                _ => None,
            })?,
        };
        Ok(ProbeInputPayload { outcome })
    }

    async fn calibrate_input(
        &self,
        ctx: &Context<'_>,
        input: CalibrateInputInput,
    ) -> Result<CalibrateInputPayload> {
        const PHASE: &str = "audio.calibrate";
        let services = ctx.data::<Services>()?;
        let request = input.input.0.parse().ok().map(|id| port::CalibrateRequest {
            input: id,
            duration_ms: millis(input.duration_ms),
        });
        let settled = settle(
            services,
            &input.lease.0,
            input.operation_id,
            PHASE,
            request,
            |lease, r| match r {
                Some(r) => services.audio.calibrate(lease, r),
                None => Ok(unread(services, lease, Err(port::InputLeaseEnded))),
            },
        )?;
        let (receipt, outcome) = match settled {
            Settled::Answered(Ok(c), receipt) => (
                receipt,
                CalibrateInputOutcome::InputCalibrated(InputCalibrated {
                    gain: c.gain.map(f64::from),
                    control: c.control.into(),
                    peak_dbfs: c.peak_dbfs,
                    settled: c.settled,
                }),
            ),
            Settled::Answered(Err(port::InputLeaseEnded), receipt) => (
                receipt,
                CalibrateInputOutcome::InputLeaseEnded(ended(PHASE)?),
            ),
            Settled::Reused(p, receipt) => (receipt, CalibrateInputOutcome::OperationIdReused(p)),
            Settled::Expired(p, receipt) => {
                (receipt, CalibrateInputOutcome::ProjectLeaseExpired(p))
            }
            Settled::Failed(e, receipt) => (
                receipt,
                refused(&e, PHASE, |k| match k {
                    Kind::Device | Kind::Unsupported => Some(|d| {
                        CalibrateInputOutcome::DeviceUnavailable(DeviceUnavailable::new(d, None))
                    }),
                    Kind::Rejected => {
                        Some(|d| CalibrateInputOutcome::ActionRejected(ActionRejected::new(d)))
                    }
                    Kind::Storage => {
                        Some(|d| CalibrateInputOutcome::StorageProblem(StorageProblem::new(d)))
                    }
                    _ => None,
                })?,
            ),
        };
        Ok(CalibrateInputPayload { receipt, outcome })
    }

    async fn restore_saved_gain(
        &self,
        ctx: &Context<'_>,
        input: RestoreSavedGainInput,
    ) -> Result<RestoreSavedGainPayload> {
        const PHASE: &str = "audio.restore_gain";
        let audio = &ctx.data::<Services>()?.audio;
        let outcome = match on_input(&input.input, |id| audio.restore_saved_gain(id)) {
            Ok(Ok(gain)) => RestoreSavedGainOutcome::SavedGainRestored(SavedGainRestored {
                gain: f64::from(gain),
            }),
            Ok(Err(port::InputLeaseEnded)) => {
                RestoreSavedGainOutcome::InputLeaseEnded(ended(PHASE)?)
            }
            Err(e) => refused(&e, PHASE, |k| match k {
                Kind::Rejected => {
                    Some(|d| RestoreSavedGainOutcome::ActionRejected(ActionRejected::new(d)))
                }
                Kind::Device | Kind::Unsupported => Some(|d| {
                    RestoreSavedGainOutcome::DeviceUnavailable(DeviceUnavailable::new(d, None))
                }),
                _ => None,
            })?,
        };
        Ok(RestoreSavedGainPayload { outcome })
    }

    async fn mix_input_channels(
        &self,
        ctx: &Context<'_>,
        input: MixInputChannelsInput,
    ) -> Result<MixInputChannelsPayload> {
        const PHASE: &str = "audio.mix";
        let services = ctx.data::<Services>()?;
        let request = input
            .input
            .0
            .parse()
            .ok()
            .map(|id| port::MixRequest { input: id });
        let settled = settle(
            services,
            &input.lease.0,
            input.operation_id,
            PHASE,
            request,
            |lease, r| match r {
                Some(r) => services.audio.mix_channels(lease, r),
                None => Ok(unread(services, lease, Err(port::InputLeaseEnded))),
            },
        )?;
        let (receipt, outcome) = match settled {
            Settled::Answered(Ok(channels), receipt) => (
                receipt,
                MixInputChannelsOutcome::InputChannelsMixed(InputChannelsMixed {
                    channels: channels.into(),
                }),
            ),
            Settled::Answered(Err(port::InputLeaseEnded), receipt) => (
                receipt,
                MixInputChannelsOutcome::InputLeaseEnded(ended(PHASE)?),
            ),
            Settled::Reused(p, receipt) => (receipt, MixInputChannelsOutcome::OperationIdReused(p)),
            Settled::Expired(p, receipt) => {
                (receipt, MixInputChannelsOutcome::ProjectLeaseExpired(p))
            }
            Settled::Failed(e, receipt) => (
                receipt,
                refused(&e, PHASE, |k| match k {
                    Kind::Rejected => {
                        Some(|d| MixInputChannelsOutcome::ActionRejected(ActionRejected::new(d)))
                    }
                    Kind::Storage => {
                        Some(|d| MixInputChannelsOutcome::StorageProblem(StorageProblem::new(d)))
                    }
                    _ => None,
                })?,
            ),
        };
        Ok(MixInputChannelsPayload { receipt, outcome })
    }

    async fn check_guide_leak(
        &self,
        ctx: &Context<'_>,
        input: CheckGuideLeakInput,
    ) -> Result<CheckGuideLeakPayload> {
        const PHASE: &str = "audio.guide_leak";
        let audio = &ctx.data::<Services>()?.audio;
        let outcome = match on_input(&input.input, |id| audio.check_guide_leak(id, input.tone)) {
            Ok(Ok(check)) => CheckGuideLeakOutcome::GuideLeakChecked(GuideLeakChecked {
                check: check.into(),
            }),
            Ok(Err(port::InputLeaseEnded)) => CheckGuideLeakOutcome::InputLeaseEnded(ended(PHASE)?),
            Err(e) => refused(&e, PHASE, |k| match k {
                Kind::Device | Kind::Unsupported => Some(|d| {
                    CheckGuideLeakOutcome::DeviceUnavailable(DeviceUnavailable::new(d, None))
                }),
                Kind::Rejected => {
                    Some(|d| CheckGuideLeakOutcome::ActionRejected(ActionRejected::new(d)))
                }
                _ => None,
            })?,
        };
        Ok(CheckGuideLeakPayload { outcome })
    }

    async fn play_guide_pitch(
        &self,
        ctx: &Context<'_>,
        input: PlayGuidePitchInput,
    ) -> Result<PlayGuidePitchPayload> {
        const PHASE: &str = "audio.play_pitch";
        let audio = &ctx.data::<Services>()?.audio;
        let outcome = match on_input(&input.input, |id| audio.play_guide_pitch(id, input.tone)) {
            Ok(Ok(s)) => PlayGuidePitchOutcome::PlaybackStarted(s.into()),
            Ok(Err(port::InputLeaseEnded)) => PlayGuidePitchOutcome::InputLeaseEnded(ended(PHASE)?),
            Err(e) => refused(&e, PHASE, |k| match k {
                Kind::Rejected => {
                    Some(|d| PlayGuidePitchOutcome::ActionRejected(ActionRejected::new(d)))
                }
                Kind::Device | Kind::Unsupported => Some(|d| {
                    PlayGuidePitchOutcome::DeviceUnavailable(DeviceUnavailable::new(d, None))
                }),
                _ => None,
            })?,
        };
        Ok(PlayGuidePitchPayload { outcome })
    }

    async fn play_take(&self, ctx: &Context<'_>, input: PlayTakeInput) -> Result<PlayTakePayload> {
        let services = ctx.data::<Services>()?;
        let played = project(services, &input.lease)
            .and_then(|lease| services.audio.play_take(lease, take_number(&input.take)));
        let outcome = match played {
            Ok(s) => PlayTakeOutcome::PlaybackStarted(s.into()),
            Err(e) => refused(&e, "audio.play_take", |k| match k {
                Kind::NotFound => {
                    Some(|d| PlayTakeOutcome::ReferenceNotFound(ReferenceNotFound::new(d)))
                }
                Kind::Device | Kind::Unsupported => {
                    Some(|d| PlayTakeOutcome::DeviceUnavailable(DeviceUnavailable::new(d, None)))
                }
                Kind::ProjectLeaseExpired => {
                    Some(|d| PlayTakeOutcome::ProjectLeaseExpired(ProjectLeaseExpired::new(d)))
                }
                _ => None,
            })?,
        };
        Ok(PlayTakePayload { outcome })
    }

    async fn audition_take(
        &self,
        ctx: &Context<'_>,
        input: AuditionTakeInput,
    ) -> Result<AuditionTakePayload> {
        let services = ctx.data::<Services>()?;
        let played = project(services, &input.lease).and_then(|lease| {
            services.audio.audition_take(
                lease,
                take_number(&input.take),
                input.tone,
                input.length_ms,
            )
        });
        let outcome = match played {
            Ok(s) => AuditionTakeOutcome::PlaybackStarted(s.into()),
            Err(e) => refused(&e, "audio.audition", |k| match k {
                Kind::NotFound => {
                    Some(|d| AuditionTakeOutcome::ReferenceNotFound(ReferenceNotFound::new(d)))
                }
                Kind::Rejected => {
                    Some(|d| AuditionTakeOutcome::ActionRejected(ActionRejected::new(d)))
                }
                Kind::Engine => Some(|d| AuditionTakeOutcome::EngineFailed(EngineFailed::new(d))),
                Kind::Device | Kind::Unsupported => Some(|d| {
                    AuditionTakeOutcome::DeviceUnavailable(DeviceUnavailable::new(d, None))
                }),
                Kind::ProjectLeaseExpired => {
                    Some(|d| AuditionTakeOutcome::ProjectLeaseExpired(ProjectLeaseExpired::new(d)))
                }
                Kind::Busy | Kind::Storage => None,
            })?,
        };
        Ok(AuditionTakePayload { outcome })
    }

    async fn stop_playback(
        &self,
        ctx: &Context<'_>,
        input: StopPlaybackInput,
    ) -> Result<StopPlaybackPayload> {
        let audio = &ctx.data::<Services>()?.audio;
        let Some(playback) = input.playback else {
            let stopped = audio
                .stop_current_playback()
                .map_err(|e| unhandled(&e, "audio.stop"))?;
            return Ok(StopPlaybackPayload {
                outcome: stopped.into(),
            });
        };
        // 読めない識別子は、鳴っていないものと同じ。
        let stopped = match playback.0.parse() {
            Ok(id) => audio
                .stop_playback(id)
                .map_err(|e| unhandled(&e, "audio.stop"))?,
            Err(_) => false,
        };
        Ok(StopPlaybackPayload {
            outcome: if stopped {
                StopPlaybackOutcome::PlaybackStopped(PlaybackStopped { playback })
            } else {
                StopPlaybackOutcome::PlaybackAlreadyEnded(PlaybackAlreadyEnded { playback })
            },
        })
    }
}

// ## 観測

#[derive(SimpleObject)]
struct InputEnvelopeFrame {
    position: SampleCount,
    steps: Vec<EnvelopeStep>,
    clipped_runs: i32,
    preroll_ms: f64,
    dropped: i32,
}

impl From<port::InputFrame> for InputEnvelopeFrame {
    fn from(f: port::InputFrame) -> Self {
        Self {
            position: SampleCount(f.position),
            steps: f
                .steps
                .into_iter()
                .map(|(low, high)| EnvelopeStep {
                    low: f64::from(low),
                    high: f64::from(high),
                })
                .collect(),
            clipped_runs: i32::try_from(f.clipped_runs).unwrap_or(i32::MAX),
            preroll_ms: f64::from(u32::try_from(f.preroll_ms).unwrap_or(u32::MAX)),
            dropped: i32::try_from(f.dropped).unwrap_or(i32::MAX),
        }
    }
}

#[derive(Union)]
enum InputEnvelopeEvent {
    InputEnvelopeFrame(InputEnvelopeFrame),
    StorageProblem(StorageProblem),
    InputLeaseEnded(InputLeaseEnded),
}

impl TryFrom<port::InputSeen> for InputEnvelopeEvent {
    type Error = Unexpected;

    fn try_from(seen: port::InputSeen) -> Result<Self, Unexpected> {
        Ok(match seen {
            port::InputSeen::Frame(frame) => Self::InputEnvelopeFrame(frame.into()),
            // 録音の持ち主が記録してある。 見ている数だけ記録しない。
            port::InputSeen::WriteFailed(e) => Self::StorageProblem(StorageProblem::new(
                Details::unrecorded(&e, e.outcome, "audio.envelope")?,
            )),
        })
    }
}

#[derive(SimpleObject)]
struct PlaybackProgress {
    position_ms: f64,
}

#[derive(Enum, Clone, Copy, Debug, PartialEq, Eq)]
enum PlaybackEndReason {
    Completed,
    Stopped,
    /// 契約にはあるが、まだ返さない。 出力の側が、デバイスを失ったことを知らせてこない。
    DeviceLost,
}

#[derive(SimpleObject)]
struct PlaybackEnded {
    reason: PlaybackEndReason,
}

#[derive(Union)]
enum PlaybackEvent {
    PlaybackProgress(PlaybackProgress),
    PlaybackEnded(PlaybackEnded),
}

impl From<port::PlaybackSeen> for PlaybackEvent {
    fn from(seen: port::PlaybackSeen) -> Self {
        match seen {
            port::PlaybackSeen::Progress { position_ms } => {
                Self::PlaybackProgress(PlaybackProgress { position_ms })
            }
            port::PlaybackSeen::Ended(end) => Self::PlaybackEnded(PlaybackEnded {
                reason: match end {
                    port::PlaybackEnd::Completed => PlaybackEndReason::Completed,
                    port::PlaybackEnd::Stopped => PlaybackEndReason::Stopped,
                },
            }),
        }
    }
}

#[derive(Debug, Default)]
pub(crate) struct AudioSubscription;

#[Subscription]
impl AudioSubscription {
    /// 貸与が終わったら、それを1件流して閉じる。 読めない識別子は、終わった貸与と同じ。
    async fn input_envelope(
        &self,
        ctx: &Context<'_>,
        input: InputLeaseId,
    ) -> Result<impl Stream<Item = Result<InputEnvelopeEvent>> + use<>> {
        const PHASE: &str = "audio.envelope";
        let audio = &ctx.data::<Services>()?.audio;
        let seen = match input.0.parse() {
            Ok(id) => audio.input_envelope(id).map_err(|e| unhandled(&e, PHASE))?,
            Err(_) => stream::empty().boxed(),
        };
        // 閉じれば必ず届く正常な終わりなので、記録しない。
        let end = stream::once(async {
            let details =
                Details::unrecorded(&port::InputLeaseEnded, Outcome::NotCommitted, PHASE)?;
            Ok(InputEnvelopeEvent::InputLeaseEnded(InputLeaseEnded::new(
                details,
            )))
        });
        Ok(seen
            .map(|seen| Ok(InputEnvelopeEvent::try_from(seen)?))
            .chain(end))
    }

    /// 読めない識別子は、止まった再生と同じ。
    async fn playback_events(
        &self,
        ctx: &Context<'_>,
        playback: PlaybackId,
    ) -> Result<impl Stream<Item = PlaybackEvent> + use<>> {
        let audio = &ctx.data::<Services>()?.audio;
        let seen = match playback.0.parse() {
            Ok(id) => audio
                .playback_events(id)
                .map_err(|e| unhandled(&e, "audio.playback"))?,
            Err(_) => stream::iter([port::PlaybackSeen::Ended(port::PlaybackEnd::Stopped)]).boxed(),
        };
        Ok(seen.map(PlaybackEvent::from))
    }
}
