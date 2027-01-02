//! 契約の音声の口（[`AudioHost`]）を、[`AppState`](crate::commands::AppState) の上に実装する。
//!
//! 処理は旧コマンドと同じ `Studio` の手を呼ぶ。 ここが足すのは、貸与の照合と、
//! 結果の読み出しだけ。 照合は `Studio` のロックを取ったあとに行う——開く・閉じる・
//! 選び直すは同じロックを通るので、照合と実行のあいだに対象が入れ替わらない。

use std::time::Duration;

use koeru_audio::backend::current as mac;
use koeru_core::leak::LeakCheck;
use koeru_failure::{Class, Outcome};
use koeru_runtime::ProjectLease;
use koeru_runtime::audio::{
    ArmRequest, AudioEnvironment, AudioHost, CalibrateRequest, Calibrated, ChannelSource,
    CurrentStopped, GainControl, InputAnswer, InputDevice, InputLease, InputLeaseEnded,
    InputLeaseId, InputSeen, MicProcessing, MixRequest, OutputRoute, PlaybackId, PlaybackSeen,
    Probe, Started, Watch,
};
use koeru_runtime::host::{Applied, HostFailure};
use tauri::{AppHandle, Runtime};

use crate::error::{AppError, Result as AppResult};
use crate::graphql_host::{check_lease, failure, state, unavailable};
use crate::studio::Studio;

pub(crate) struct Audio<R: Runtime>(pub(crate) AppHandle<R>);

impl<R: Runtime> Audio<R> {
    /// `Studio` のロックを取って `run` を回し、ロックの外の持ち手を揃え直す。
    ///
    /// ストリームを落とす操作（開く、入力の確認）は失敗しても落としていることがあるので、
    /// 結果を見ず、操作も選ばずに毎回揃える
    /// （[`crate::commands::AppState::follow_stream`]）。
    fn locked<T>(
        &self,
        run: impl FnOnce(&mut Studio) -> Result<T, HostFailure>,
    ) -> Result<T, HostFailure> {
        let state = state(&self.0)?;
        let mut studio = crate::commands::lock(&state).map_err(failure)?;
        let result = run(&mut studio);
        state.follow_stream(&studio);
        result
    }

    fn in_project<T>(
        &self,
        project: ProjectLease,
        run: impl FnOnce(&mut Studio) -> Result<T, HostFailure>,
    ) -> Result<T, HostFailure> {
        self.locked(|studio| {
            check_lease(studio, project)?;
            run(studio)
        })
    }

    /// 開いている入力の上で `run` を回す。 受領証の要らない操作が使う。
    fn on_input<T>(
        &self,
        input: InputLeaseId,
        run: impl FnOnce(&mut Studio) -> AppResult<T>,
    ) -> Result<InputAnswer<T>, HostFailure> {
        self.locked(|studio| {
            if studio.input_id() != Some(input) {
                return Ok(Err(InputLeaseEnded));
            }
            run(studio).map(Ok).map_err(failure)
        })
    }

    /// [`Self::on_input`] の、受領証を返す形。
    fn settle_input<T>(
        &self,
        project: ProjectLease,
        input: InputLeaseId,
        run: impl FnOnce(&mut Studio) -> AppResult<T>,
    ) -> Result<Applied<InputAnswer<T>>, HostFailure> {
        self.in_project(project, |studio| {
            if studio.input_id() != Some(input) {
                return applied(studio, Err(InputLeaseEnded), false);
            }
            match run(studio) {
                Ok(value) => applied(studio, Ok(value), true),
                Err(e) => Err(failed(studio, e)),
            }
        })
    }
}

/// 処理したあとの版を添えた答え。
///
/// [`koeru_runtime::host::write`] を通さない。 開く・測るには数秒かかり、そのあいだ台帳の
/// 書き手を握ると曲の取り込みなどが止まる。
fn applied<T>(studio: &mut Studio, value: T, committed: bool) -> Result<Applied<T>, HostFailure> {
    let outcome = if committed {
        Outcome::Committed
    } else {
        Outcome::NotCommitted
    };
    let revision = studio
        .ledger_revision()
        .map_err(|e| failure(e.with_outcome(outcome)))?;
    Ok(Applied {
        value,
        revision: revision.to_string(),
        committed,
    })
}

fn failed(studio: &mut Studio, e: AppError) -> HostFailure {
    failure(e).at(studio.ledger_revision().ok().map(|r| r.to_string()))
}

/// 開いている入力の今の姿。
fn opened(
    studio: &mut Studio,
    device: &koeru_audio::DeviceId,
    mode: mac::MicrophoneMode,
) -> AppResult<InputLease> {
    Ok(InputLease {
        id: studio.input_id().ok_or_else(unavailable)?,
        device: device.as_str().to_owned(),
        processing: processing(mode),
        gain_control: gain_control(mac::gain_control(device).as_str()),
        gain_drift: studio.gain_drift()?,
        channels: studio.channel_source().ok_or_else(unavailable)?,
        last_leak: studio.last_leak(),
    })
}

/// 鳴らし始めた直後の再生。
fn started(studio: &Studio) -> AppResult<Started> {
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

fn output_route(kind: &str) -> OutputRoute {
    match kind {
        "headphones" => OutputRoute::Headphones,
        "speakers" => OutputRoute::Speakers,
        _ => OutputRoute::Unknown,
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

impl<R: Runtime> AudioHost for Audio<R> {
    fn environment(&self) -> Result<AudioEnvironment, HostFailure> {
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
        Ok(AudioEnvironment {
            input_devices,
            output_route: output_route(Studio::output_kind().as_str()),
        })
    }

    fn current_input(&self, project: ProjectLease) -> Result<Option<InputLease>, HostFailure> {
        self.in_project(project, |studio| {
            studio
                .open_device()
                .map(|device| opened(studio, &device, mac::active_microphone_mode()))
                .transpose()
                .map_err(failure)
        })
    }

    fn arm(
        &self,
        project: ProjectLease,
        request: &ArmRequest,
    ) -> Result<Applied<InputLease>, HostFailure> {
        self.in_project(project, |studio| {
            let device = koeru_audio::DeviceId::new(request.device.clone());
            let before = studio.input_id();
            let armed = match studio.arm_device(&device) {
                Ok(mode) => opened(studio, &device, mode),
                Err(e) => Err(e),
            };
            match armed {
                Ok(input) => applied(studio, input, true),
                Err(e) => {
                    // 新しいストリームが開いていれば、落ちたのは開いたあと。
                    let now = studio.input_id();
                    let e = if now.is_some() && now != before {
                        e.with_outcome(Outcome::Committed)
                    } else {
                        e
                    };
                    Err(failed(studio, e))
                }
            }
        })
    }

    fn probe(
        &self,
        input: InputLeaseId,
        duration_ms: u64,
    ) -> Result<InputAnswer<Probe>, HostFailure> {
        self.on_input(input, |studio| {
            let peak = studio.probe_input(duration_ms)?;
            Ok(Probe {
                peak,
                alive: studio.input_selected(),
            })
        })
    }

    fn calibrate(
        &self,
        project: ProjectLease,
        request: &CalibrateRequest,
    ) -> Result<Applied<InputAnswer<Calibrated>>, HostFailure> {
        self.settle_input(project, request.input, |studio| {
            let seconds = Duration::from_millis(request.duration_ms).as_secs_f64();
            let c = studio.calibrate(seconds)?;
            Ok(Calibrated {
                gain: c.gain,
                control: gain_control(&c.control),
                peak_dbfs: c.peak_dbfs.is_finite().then_some(c.peak_dbfs),
                settled: c.settled,
            })
        })
    }

    fn restore_saved_gain(&self, input: InputLeaseId) -> Result<InputAnswer<f32>, HostFailure> {
        self.on_input(input, |studio| {
            studio.restore_saved_gain()?.ok_or_else(|| {
                AppError::new(
                    "app.no_saved_gain",
                    Class::Rejected,
                    "戻せるゲインを保存していない",
                )
            })
        })
    }

    fn mix_channels(
        &self,
        project: ProjectLease,
        request: &MixRequest,
    ) -> Result<Applied<InputAnswer<ChannelSource>>, HostFailure> {
        self.settle_input(project, request.input, |studio| {
            studio.use_mixed_channels()?;
            studio.channel_source().ok_or_else(unavailable)
        })
    }

    fn check_guide_leak(
        &self,
        input: InputLeaseId,
        tone: i32,
    ) -> Result<InputAnswer<LeakCheck>, HostFailure> {
        self.on_input(input, |studio| studio.check_guide_leak(tone))
    }

    fn play_guide_pitch(
        &self,
        input: InputLeaseId,
        tone: i32,
    ) -> Result<InputAnswer<Started>, HostFailure> {
        self.on_input(input, |studio| {
            studio.play_pitch(tone)?;
            started(studio)
        })
    }

    fn play_take(&self, project: ProjectLease, take: i32) -> Result<Started, HostFailure> {
        self.in_project(project, |studio| {
            studio.play_take(take).map_err(failure)?;
            started(studio).map_err(failure)
        })
    }

    fn audition_take(
        &self,
        project: ProjectLease,
        take: i32,
        tone: i32,
        length_ms: f64,
    ) -> Result<Started, HostFailure> {
        self.in_project(project, |studio| {
            studio.preview(take, tone, length_ms).map_err(failure)?;
            started(studio).map_err(failure)
        })
    }

    fn stop_playback(&self, playback: PlaybackId) -> Result<bool, HostFailure> {
        self.locked(|studio| {
            let Some(clip) = studio.clip().filter(|c| c.id == playback) else {
                return Ok(false);
            };
            // 鳴り終わりは時刻で数えるので、終わったと言うときも出力の遅れのぶん音が残りうる。
            // 答えがどちらでも止める。
            let playing = clip.is_playing();
            studio.stop_preview();
            Ok(playing)
        })
    }

    fn stop_current_playback(&self) -> Result<CurrentStopped, HostFailure> {
        self.locked(|studio| {
            // 止める前に見る。 止めるのにかかる間に長さを過ぎると、止めたのに鳴っていなかったと答える。
            let answer = match studio.clip() {
                Some(clip) if clip.is_playing() => CurrentStopped::Stopped(clip.id),
                ended => CurrentStopped::Nothing {
                    last: ended.map(|clip| clip.id),
                },
            };
            // 鳴っていなくても止める。 出力の遅れのぶんの音と、積んである前処理が残りうる。
            studio.stop_preview();
            Ok(answer)
        })
    }

    fn input_envelope(&self, input: InputLeaseId) -> Result<Watch<InputSeen>, HostFailure> {
        Ok(state(&self.0)?.watch_input(input))
    }

    fn playback_events(&self, playback: PlaybackId) -> Result<Watch<PlaybackSeen>, HostFailure> {
        Ok(state(&self.0)?.watch_playback(playback))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 境界の enum は、知らない綴りを取りこぼさず既定へ落とす。
    ///
    /// 落とすこと自体は正しい。 落ちたことに気づけるかは
    /// `tests/offline.rs` の `境界のenumがバックエンドの綴りを網羅している` が見る。
    #[test]
    fn 境界のenumが綴りを写す() {
        assert!(matches!(gain_control("software"), GainControl::Software));
        assert!(matches!(
            gain_control("なにか別のもの"),
            GainControl::Unavailable
        ));
        assert!(matches!(
            output_route("headphones"),
            OutputRoute::Headphones
        ));
        assert!(matches!(
            output_route("なにか別のもの"),
            OutputRoute::Unknown
        ));
    }
}
