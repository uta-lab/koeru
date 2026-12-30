//! 契約の音声の口（[`AudioHost`]）を、[`AppState`] の上に実装する。
//!
//! 処理は旧コマンドと同じ `Studio` の手を呼ぶ。 ここが足すのは、貸与の照合と、
//! 結果の読み出しだけ。 照合は `Studio` のロックを取ったあとに行う——開く・閉じる・
//! 選び直すは同じロックを通るので、照合と実行のあいだに対象が入れ替わらない。

use std::sync::MutexGuard;
use std::time::Duration;

use koeru_audio::backend::current as mac;
use koeru_core::leak::LeakCheck;
use koeru_failure::{Class, Failure, Outcome};
use koeru_runtime::ProjectLease;
use koeru_runtime::audio::{
    AudioEnvironment, AudioError, AudioHost, Calibrated, ChannelSource, GainControl, HostFailure,
    InputDevice, InputLease, InputLeaseId, MicProcessing, OutputRoute, PlaybackId, Probe, Started,
};
use tauri::{AppHandle, Manager, Runtime};

use crate::commands::AppState;
use crate::error::AppError;
use crate::studio::Studio;

pub(crate) struct Host<R: Runtime>(pub(crate) AppHandle<R>);

/// 文は運ばない。 `AppError` の文は任意の文字列を受けるので、値が混ざらないと型で言えない。
fn failure(e: AppError) -> AudioError {
    AudioError::Host(HostFailure {
        code: e.code(),
        class: Failure::class(&e),
        action: Failure::action(&e),
        outcome: e.outcome.into(),
    })
}

fn unavailable() -> AudioError {
    failure(AppError::new(
        "app.state_unavailable",
        Class::Internal,
        "アプリの状態がまだ無い",
    ))
}

impl<R: Runtime> Host<R> {
    fn state(&self) -> Result<tauri::State<'_, AppState>, AudioError> {
        self.0.try_state::<AppState>().ok_or_else(unavailable)
    }

    /// `Studio` のロックを取って `run` を回し、ロックの外の持ち手を揃え直す。
    ///
    /// ストリームを落とす操作（開く、入力の確認）は失敗しても落としていることがあるので、
    /// 結果を見ず、操作も選ばずに毎回揃える（[`AppState::follow_stream`]）。
    fn locked<T>(
        &self,
        run: impl FnOnce(&mut MutexGuard<'_, Studio>) -> Result<T, AudioError>,
    ) -> Result<T, AudioError> {
        let state = self.state()?;
        let mut studio = state.lock_studio().map_err(failure)?;
        let result = run(&mut studio);
        state.follow_stream(&studio);
        result
    }

    fn in_project<T>(
        &self,
        project: &ProjectLease,
        run: impl FnOnce(&mut MutexGuard<'_, Studio>) -> Result<T, AudioError>,
    ) -> Result<T, AudioError> {
        self.locked(|studio| {
            if studio.open_lease() != Some(*project) {
                return Err(AudioError::ProjectLeaseExpired);
            }
            run(studio)
        })
    }

    fn on_input<T>(
        &self,
        input: InputLeaseId,
        run: impl FnOnce(&mut MutexGuard<'_, Studio>) -> Result<T, AudioError>,
    ) -> Result<T, AudioError> {
        self.locked(|studio| {
            current_input(studio, input)?;
            run(studio)
        })
    }
}

fn current_input(studio: &Studio, input: InputLeaseId) -> Result<(), AudioError> {
    if studio.input_id() == Some(input) {
        Ok(())
    } else {
        Err(AudioError::InputLeaseEnded)
    }
}

/// 鳴らし始めた直後の再生。
fn started(studio: &Studio) -> Result<Started, AudioError> {
    studio
        .clip()
        .map(|c| Started {
            id: c.id,
            duration_ms: c.duration_ms,
        })
        .ok_or_else(unavailable)
}

fn gain_control(control: &str) -> GainControl {
    match control {
        "hardware" => GainControl::Hardware,
        "software" => GainControl::Software,
        _ => GainControl::Unavailable,
    }
}

fn processing(mode: mac::MicrophoneMode) -> MicProcessing {
    match mode.as_str() {
        "Standard" => MicProcessing::Standard,
        "VoiceIsolation" => MicProcessing::VoiceIsolation,
        "WideSpectrum" => MicProcessing::WideSpectrum,
        _ => MicProcessing::Unknown,
    }
}

impl<R: Runtime> AudioHost for Host<R> {
    fn environment(&self) -> Result<AudioEnvironment, AudioError> {
        let input_devices = Studio::devices()
            .map_err(failure)?
            .into_iter()
            .map(|d| InputDevice {
                id: d.id.as_str().to_owned(),
                name: d.name.expose().to_owned(),
                is_default: d.is_default,
                native_sample_rate_hz: d.native_sample_rate_hz,
                channel_count: d.channels,
            })
            .collect();
        let output_route = match Studio::output_kind().as_str() {
            "headphones" => OutputRoute::Headphones,
            "speakers" => OutputRoute::Speakers,
            _ => OutputRoute::Unknown,
        };
        Ok(AudioEnvironment {
            input_devices,
            output_route,
        })
    }

    fn revision(&self, project: &ProjectLease) -> Option<String> {
        let runtime = self.state().ok()?.project_runtime()?;
        let revision = runtime.writer(project).ok()?.revision().ok()?;
        Some(revision.as_i64().to_string())
    }

    fn arm(&self, project: &ProjectLease, device: &str) -> Result<InputLease, AudioError> {
        self.in_project(project, |studio| {
            let device = koeru_audio::DeviceId::new(device.to_owned());
            let mode = studio.arm_device(&device).map_err(failure)?;
            // ストリームは開いている。 ここから後の失敗は、確定したあとのもの。
            let committed = |e: AppError| failure(e.with_outcome(Outcome::Committed));
            let gain_drift = studio.gain_drift().map_err(committed)?;
            Ok(InputLease {
                id: studio.input_id().ok_or_else(unavailable)?,
                device: device.as_str().to_owned(),
                processing: processing(mode),
                gain_control: gain_control(mac::gain_control(&device).as_str()),
                gain_drift,
                channels: studio.channel_source().ok_or_else(unavailable)?,
                last_leak: studio.last_leak(),
            })
        })
    }

    fn probe(&self, input: InputLeaseId, duration_ms: u64) -> Result<Probe, AudioError> {
        self.on_input(input, |studio| {
            let peak = studio.probe_input(duration_ms).map_err(failure)?;
            Ok(Probe {
                peak,
                alive: studio.input_selected(),
            })
        })
    }

    fn calibrate(
        &self,
        project: &ProjectLease,
        input: InputLeaseId,
        duration_ms: u64,
    ) -> Result<Calibrated, AudioError> {
        self.in_project(project, |studio| {
            current_input(studio, input)?;
            let seconds = Duration::from_millis(duration_ms).as_secs_f64();
            let c = studio.calibrate(seconds).map_err(failure)?;
            Ok(Calibrated {
                gain: c.gain,
                control: gain_control(&c.control),
                peak_dbfs: c.peak_dbfs.is_finite().then_some(c.peak_dbfs),
                settled: c.settled,
            })
        })
    }

    fn restore_saved_gain(&self, input: InputLeaseId) -> Result<f32, AudioError> {
        self.on_input(input, |studio| {
            studio
                .restore_saved_gain()
                .map_err(failure)?
                .ok_or_else(|| {
                    failure(AppError::new(
                        "app.no_saved_gain",
                        Class::Rejected,
                        "戻せるゲインを保存していない",
                    ))
                })
        })
    }

    fn mix_channels(
        &self,
        project: &ProjectLease,
        input: InputLeaseId,
    ) -> Result<ChannelSource, AudioError> {
        self.in_project(project, |studio| {
            current_input(studio, input)?;
            studio.use_mixed_channels().map_err(failure)?;
            studio.channel_source().ok_or_else(unavailable)
        })
    }

    fn check_guide_leak(&self, input: InputLeaseId, tone: i32) -> Result<LeakCheck, AudioError> {
        self.on_input(input, |studio| {
            studio.check_guide_leak(tone).map_err(failure)
        })
    }

    fn play_guide_pitch(&self, input: InputLeaseId, tone: i32) -> Result<Started, AudioError> {
        self.on_input(input, |studio| {
            studio.play_pitch(tone).map_err(failure)?;
            started(studio)
        })
    }

    fn play_take(&self, project: &ProjectLease, take: i32) -> Result<Started, AudioError> {
        self.in_project(project, |studio| {
            studio.play_take(take).map_err(failure)?;
            started(studio)
        })
    }

    fn audition_take(
        &self,
        project: &ProjectLease,
        take: i32,
        tone: i32,
        length_ms: f64,
    ) -> Result<Started, AudioError> {
        self.in_project(project, |studio| {
            studio.preview(take, tone, length_ms).map_err(failure)?;
            started(studio)
        })
    }

    fn stop_playback(&self, playback: PlaybackId) -> Result<bool, AudioError> {
        self.locked(|studio| {
            if studio
                .clip()
                .is_some_and(|c| c.id == playback && c.is_playing())
            {
                studio.stop_preview();
                return Ok(true);
            }
            Ok(false)
        })
    }
}
