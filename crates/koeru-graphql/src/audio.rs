//! 音声の入出力（`audio.graphql`）。
//!
//! 予期できる失敗は、分類から union の型を選ぶ。 union に無い分類は `errors[]` に出る。

use async_graphql::{Context, Enum, InputObject, Object, Result, SimpleObject, Union};
use koeru_failure::{Class, Failure};
use koeru_runtime::audio::{self as port, Answer, Answered, AudioError, AudioReceipt};

use crate::Services;
use crate::problem::{
    ActionRejected, CapabilityUnavailable, CommitState, Details, DeviceUnavailable, EngineFailed,
    InputLeaseEnded, MutationReceipt, OperationIdReused, ProjectLeaseExpired, ReferenceNotFound,
    ResourceBusy, ReusedOperation, Unexpected,
};
use crate::scalars::{
    DeviceId, InputLeaseId, OperationId, PlaybackId, ProjectLease, Revision, TakeId,
};

/// 予期できる失敗の種類。 union の型に対応する。
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    ProjectLeaseExpired,
    InputLeaseEnded,
    Device,
    Busy,
    Unsupported,
    Rejected,
    NotFound,
    Engine,
}

fn kind(e: &AudioError) -> Option<Kind> {
    Some(match e {
        AudioError::ProjectLeaseExpired => Kind::ProjectLeaseExpired,
        AudioError::InputLeaseEnded => Kind::InputLeaseEnded,
        // 台帳に無いテイク。 分類は衝突だが、契約では指したものが無いと返す。
        AudioError::Host(f) if f.code == "ledger.unknown_take" => Kind::NotFound,
        AudioError::Host(_) => match e.class() {
            Class::DeviceUnavailable => Kind::Device,
            Class::Busy => Kind::Busy,
            Class::Unsupported => Kind::Unsupported,
            Class::Rejected => Kind::Rejected,
            Class::EngineFailed => Kind::Engine,
            _ => return None,
        },
    })
}

/// 失敗を union の型へ写す。 `pick` が `None` を返す種類は、その union に無い。
fn refused<T>(
    e: &AudioError,
    phase: &'static str,
    pick: impl Fn(Kind) -> Option<fn(Details) -> T>,
) -> std::result::Result<T, Unexpected> {
    match kind(e).and_then(pick) {
        Some(make) => Ok(make(Details::expected(e, e.outcome(), phase)?)),
        None => Err(Unexpected::of(e, e.outcome(), phase)),
    }
}

fn millis(duration_ms: i32) -> u64 {
    u64::try_from(duration_ms).unwrap_or(0)
}

/// 台帳の識別子として読めない値は、どのテイクも指さない番号にする。
fn take_number(take: &TakeId) -> i32 {
    take.0.parse().unwrap_or(-1)
}

fn input_id(input: &InputLeaseId) -> std::result::Result<port::InputLeaseId, AudioError> {
    input.0.parse().map_err(|_| AudioError::InputLeaseEnded)
}

fn project(
    services: &Services,
    lease: &ProjectLease,
) -> std::result::Result<koeru_runtime::ProjectLease, AudioError> {
    services
        .project(&lease.0)
        .map(|(_, lease)| lease)
        .map_err(|_| AudioError::ProjectLeaseExpired)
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
        Ok(match ctx.data::<Services>()?.audio.host().environment() {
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
    InputLeaseEnded(InputLeaseEnded),
    DeviceUnavailable(DeviceUnavailable),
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
    playback: PlaybackId,
}

#[derive(SimpleObject)]
struct StopPlaybackPayload {
    outcome: StopPlaybackOutcome,
}

#[derive(Union)]
enum StopPlaybackOutcome {
    PlaybackStopped(PlaybackStopped),
    PlaybackAlreadyEnded(PlaybackAlreadyEnded),
}

#[derive(SimpleObject)]
struct PlaybackStopped {
    playback: PlaybackId,
}

#[derive(SimpleObject)]
struct PlaybackAlreadyEnded {
    playback: PlaybackId,
}

// ## 意図

fn receipt(r: AudioReceipt, commit: CommitState) -> MutationReceipt {
    MutationReceipt {
        operation_id: OperationId(r.operation),
        commit,
        revision: Revision(r.revision),
        replayed: r.replayed,
    }
}

/// 受領証を持つ意図の答えを、受領証と outcome に写す。
fn answered<T, O>(
    answered: Answered<T>,
    phase: &'static str,
    done: impl FnOnce(T) -> O,
    reused: impl FnOnce(OperationIdReused) -> O,
    failed: impl Fn(Kind) -> Option<fn(Details) -> O>,
) -> std::result::Result<(MutationReceipt, O), Unexpected> {
    let Answered { receipt: r, result } = answered;
    Ok(match result {
        Answer::Done(value) => (receipt(r, CommitState::Committed), done(value)),
        // 受領証は先に処理した操作のもの。 この要求は何も書いていない。
        Answer::OperationIdReused => {
            let details = Details::expected(
                &ReusedOperation,
                koeru_failure::Outcome::NotCommitted,
                phase,
            )?;
            let operation = OperationId(r.operation.clone());
            (
                receipt(r, CommitState::Committed),
                reused(OperationIdReused::new(details, operation)),
            )
        }
        Answer::Failed(e) => (receipt(r, e.outcome().into()), refused(&e, phase, failed)?),
    })
}

fn poisoned(e: &koeru_runtime::RuntimeError, phase: &'static str) -> Unexpected {
    Unexpected::of(e, koeru_failure::Outcome::Unknown, phase)
}

/// 受領証を持つ意図で、host を呼ぶ前に断る失敗。
fn not_run<O>(
    services: &Services,
    operation: OperationId,
    e: &AudioError,
    phase: &'static str,
    failed: impl Fn(Kind) -> Option<fn(Details) -> O>,
) -> std::result::Result<(MutationReceipt, O), Unexpected> {
    let revision = services
        .projects
        .current()
        .and_then(|p| services.audio.host().revision(p.lease()))
        .unwrap_or_else(|| "unknown".to_owned());
    Ok((
        MutationReceipt {
            operation_id: operation,
            commit: CommitState::NotCommitted,
            revision: Revision(revision),
            replayed: false,
        },
        refused(e, phase, failed)?,
    ))
}

fn arm_refusal(k: Kind) -> Option<fn(Details) -> ArmInputOutcome> {
    Some(match k {
        Kind::Device => |d| ArmInputOutcome::DeviceUnavailable(DeviceUnavailable::new(d, None)),
        // 収録の途中は選び直せない。 union では混んでいると返す。
        Kind::Busy | Kind::Rejected => |d| ArmInputOutcome::ResourceBusy(ResourceBusy::new(d)),
        Kind::Unsupported => {
            |d| ArmInputOutcome::CapabilityUnavailable(CapabilityUnavailable::new(d))
        }
        Kind::ProjectLeaseExpired => {
            |d| ArmInputOutcome::ProjectLeaseExpired(ProjectLeaseExpired::new(d))
        }
        Kind::InputLeaseEnded | Kind::NotFound | Kind::Engine => return None,
    })
}

fn calibrate_refusal(k: Kind) -> Option<fn(Details) -> CalibrateInputOutcome> {
    Some(match k {
        Kind::Device | Kind::Unsupported => {
            |d| CalibrateInputOutcome::DeviceUnavailable(DeviceUnavailable::new(d, None))
        }
        Kind::InputLeaseEnded => {
            |d| CalibrateInputOutcome::InputLeaseEnded(InputLeaseEnded::new(d))
        }
        Kind::ProjectLeaseExpired => {
            |d| CalibrateInputOutcome::ProjectLeaseExpired(ProjectLeaseExpired::new(d))
        }
        _ => return None,
    })
}

fn mix_refusal(k: Kind) -> Option<fn(Details) -> MixInputChannelsOutcome> {
    Some(match k {
        Kind::Rejected => |d| MixInputChannelsOutcome::ActionRejected(ActionRejected::new(d)),
        Kind::InputLeaseEnded => {
            |d| MixInputChannelsOutcome::InputLeaseEnded(InputLeaseEnded::new(d))
        }
        Kind::ProjectLeaseExpired => {
            |d| MixInputChannelsOutcome::ProjectLeaseExpired(ProjectLeaseExpired::new(d))
        }
        _ => return None,
    })
}

#[derive(Debug, Default)]
pub(crate) struct AudioMutation;

#[Object]
impl AudioMutation {
    async fn arm_input(&self, ctx: &Context<'_>, input: ArmInputInput) -> Result<ArmInputPayload> {
        const PHASE: &str = "audio.arm";
        let services = ctx.data::<Services>()?;
        let (receipt, outcome) = match project(services, &input.lease) {
            Ok(lease) => {
                let done = services
                    .audio
                    .arm(&input.operation_id.0, lease, &input.device.0)
                    .map_err(|e| poisoned(&e, PHASE))?;
                answered(
                    done,
                    PHASE,
                    |i| ArmInputOutcome::InputArmed(InputArmed { input: i.into() }),
                    ArmInputOutcome::OperationIdReused,
                    arm_refusal,
                )?
            }
            Err(e) => not_run(services, input.operation_id, &e, PHASE, arm_refusal)?,
        };
        Ok(ArmInputPayload { receipt, outcome })
    }

    async fn probe_input(
        &self,
        ctx: &Context<'_>,
        input: ProbeInputInput,
    ) -> Result<ProbeInputPayload> {
        let host = ctx.data::<Services>()?.audio.host();
        let probed =
            input_id(&input.input).and_then(|id| host.probe(id, millis(input.duration_ms)));
        let outcome = match probed {
            Ok(p) => ProbeInputOutcome::InputProbed(InputProbed {
                peak: f64::from(p.peak),
                alive: p.alive,
            }),
            Err(e) => refused(&e, "audio.probe", |k| match k {
                Kind::InputLeaseEnded => {
                    Some(|d| ProbeInputOutcome::InputLeaseEnded(InputLeaseEnded::new(d)))
                }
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
        let ids =
            project(services, &input.lease).and_then(|lease| Ok((lease, input_id(&input.input)?)));
        let (receipt, outcome) = match ids {
            Ok((lease, id)) => {
                let done = services
                    .audio
                    .calibrate(&input.operation_id.0, lease, id, millis(input.duration_ms))
                    .map_err(|e| poisoned(&e, PHASE))?;
                answered(
                    done,
                    PHASE,
                    |c| {
                        CalibrateInputOutcome::InputCalibrated(InputCalibrated {
                            gain: c.gain.map(f64::from),
                            control: c.control.into(),
                            peak_dbfs: c.peak_dbfs,
                            settled: c.settled,
                        })
                    },
                    CalibrateInputOutcome::OperationIdReused,
                    calibrate_refusal,
                )?
            }
            Err(e) => not_run(services, input.operation_id, &e, PHASE, calibrate_refusal)?,
        };
        Ok(CalibrateInputPayload { receipt, outcome })
    }

    async fn restore_saved_gain(
        &self,
        ctx: &Context<'_>,
        input: RestoreSavedGainInput,
    ) -> Result<RestoreSavedGainPayload> {
        let host = ctx.data::<Services>()?.audio.host();
        let restored = input_id(&input.input).and_then(|id| host.restore_saved_gain(id));
        let outcome = match restored {
            Ok(gain) => RestoreSavedGainOutcome::SavedGainRestored(SavedGainRestored {
                gain: f64::from(gain),
            }),
            Err(e) => refused(&e, "audio.restore_gain", |k| match k {
                Kind::Rejected => {
                    Some(|d| RestoreSavedGainOutcome::ActionRejected(ActionRejected::new(d)))
                }
                Kind::InputLeaseEnded => {
                    Some(|d| RestoreSavedGainOutcome::InputLeaseEnded(InputLeaseEnded::new(d)))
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
        let ids =
            project(services, &input.lease).and_then(|lease| Ok((lease, input_id(&input.input)?)));
        let (receipt, outcome) = match ids {
            Ok((lease, id)) => {
                let done = services
                    .audio
                    .mix_channels(&input.operation_id.0, lease, id)
                    .map_err(|e| poisoned(&e, PHASE))?;
                answered(
                    done,
                    PHASE,
                    |c| {
                        MixInputChannelsOutcome::InputChannelsMixed(InputChannelsMixed {
                            channels: c.into(),
                        })
                    },
                    MixInputChannelsOutcome::OperationIdReused,
                    mix_refusal,
                )?
            }
            Err(e) => not_run(services, input.operation_id, &e, PHASE, mix_refusal)?,
        };
        Ok(MixInputChannelsPayload { receipt, outcome })
    }

    async fn check_guide_leak(
        &self,
        ctx: &Context<'_>,
        input: CheckGuideLeakInput,
    ) -> Result<CheckGuideLeakPayload> {
        let host = ctx.data::<Services>()?.audio.host();
        let checked = input_id(&input.input).and_then(|id| host.check_guide_leak(id, input.tone));
        let outcome = match checked {
            Ok(check) => CheckGuideLeakOutcome::GuideLeakChecked(GuideLeakChecked {
                check: check.into(),
            }),
            Err(e) => refused(&e, "audio.guide_leak", |k| match k {
                Kind::InputLeaseEnded => {
                    Some(|d| CheckGuideLeakOutcome::InputLeaseEnded(InputLeaseEnded::new(d)))
                }
                Kind::Device | Kind::Unsupported => Some(|d| {
                    CheckGuideLeakOutcome::DeviceUnavailable(DeviceUnavailable::new(d, None))
                }),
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
        let host = ctx.data::<Services>()?.audio.host();
        let played = input_id(&input.input).and_then(|id| host.play_guide_pitch(id, input.tone));
        let outcome = match played {
            Ok(s) => PlayGuidePitchOutcome::PlaybackStarted(s.into()),
            Err(e) => refused(&e, "audio.play_pitch", |k| match k {
                Kind::Rejected => {
                    Some(|d| PlayGuidePitchOutcome::ActionRejected(ActionRejected::new(d)))
                }
                Kind::InputLeaseEnded => {
                    Some(|d| PlayGuidePitchOutcome::InputLeaseEnded(InputLeaseEnded::new(d)))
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
        let played = project(services, &input.lease).and_then(|lease| {
            services
                .audio
                .host()
                .play_take(&lease, take_number(&input.take))
        });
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
            services.audio.host().audition_take(
                &lease,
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
                _ => None,
            })?,
        };
        Ok(AuditionTakePayload { outcome })
    }

    async fn stop_playback(
        &self,
        ctx: &Context<'_>,
        input: StopPlaybackInput,
    ) -> Result<StopPlaybackPayload> {
        const PHASE: &str = "audio.stop";
        let host = ctx.data::<Services>()?.audio.host();
        // 読めない識別子は、鳴っていないものと同じ。
        let stopped = match input.playback.0.parse() {
            Ok(id) => host
                .stop_playback(id)
                .map_err(|e| Unexpected::of(&e, e.outcome(), PHASE))?,
            Err(_) => false,
        };
        let playback = input.playback;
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
