//! 音声デバイス。選ぶ、ストリームを開く・落とす、入力の確認と校正、回り込み、デバイスの消失。

use std::sync::{Arc, Mutex};

use koeru_audio::backend::current as mac;
use koeru_audio::wav::MASTER_RATE_HZ;
use koeru_audio::{Device, DeviceId, Effects, Gain, Session, wav};
// `Outcome` は収録の校正（`calibration::Outcome`）が名乗っているので、確定の状態は
// `koeru_failure::Outcome` と書く。
use koeru_core::calibration::{self, Calibration, Outcome};
use koeru_core::channel::{self, Source};
use koeru_core::db::{CaptureId, SessionSnapshot};
use koeru_core::guide::{self, GuideSpec};
use koeru_core::leak::{self, LeakCheck};
use koeru_failure::Class;
use koeru_runtime::time::now_rfc3339;

use super::{
    DEVICE_RETURN_PROBE_MS, DeviceTransition, Open, RING_SECONDS, SelectionOrigin, Studio,
    delete_capture_file, device_lost, device_transition, no_stream, no_stream_err,
};
use crate::capture_lease::CaptureLease;
use crate::error::{AppError, Result};
use crate::pump::Pump;

impl Studio {
    /// 開いているキャプチャ（`lease` の一部）。
    ///
    /// `lease` を1つのフィールドへ集約する前（T06c より前）は `capture` という
    /// 欄を直接持っていた。 既存の呼び出し側をそのまま読める形にするための口。
    pub(super) fn capture(&self) -> Option<&mac::Capture> {
        self.lease.as_ref().and_then(CaptureLease::capture)
    }

    /// 開いている排出スレッド（`lease` の一部）。
    pub(super) fn pump(&self) -> Option<&Pump> {
        self.lease.as_ref().map(CaptureLease::pump)
    }

    /// デバイス一覧が変わった回数だけを、ロックを取らずに読むための持ち手
    /// （`REQ-6N8YEM`）。 `AppState::follow_stream` が写しを取る。
    ///
    /// デバイスを選んでいなければ `None`。 見失っているあいだは `Some` のまま。
    #[must_use]
    pub fn device_watch_handle(&self) -> Option<mac::DeviceListChangedHandle> {
        self.watch
            .as_ref()
            .map(mac::DeviceWatch::device_list_changed_handle)
    }

    /// 開いているストリームを落とす。
    ///
    /// 落とす順序（排出スレッドが先。Consumer を握ったまま Capture を捨てない）は
    /// `CaptureLease` の `Drop` が型で守る（`arm_device` も同じ）。
    ///
    /// 収録中に呼ばない。 呼び側が先に断る（[`Self::open_project`]）。
    /// 排出スレッドは止められると書きかけを確定させるので、ここで落とすと
    /// 台帳に載らない WAV が残る。
    pub(super) fn disarm(&mut self) {
        self.lease = None;
        // 状態機械も作り直す。 未選択からしか `select_device` へ進めない。
        self.session = Session::new();
        self.device = None;
        self.watch = None;
    }

    /// 入力デバイスを挙げる。
    #[tracing::instrument]
    pub fn devices() -> Result<Vec<koeru_audio::DeviceInfo>> {
        Ok(mac::enumerate_input_devices()?)
    }

    /// この音源で選ばれているマイクと、いま開いているかどうか。
    ///
    /// マイクは音源に固定される（`REQ-4GQKKD`）。 選び直させないために、
    /// 開いていなければ台帳の最後のセッションから引く。
    ///
    /// **画面に state として持たせない。** 画面側の state は経路を移ると消えるので、
    /// テイクの面へ入って戻るだけで選択が失われ、設定の面へ行き直すことになる。
    /// 一度で済むものを毎回やらせないために面を分けた（`DEC-M2SG2E`）ので、
    /// 選択の持ち主はこちら側になる。**踏んだ。**
    #[tracing::instrument(skip(self))]
    pub fn chosen_device(&mut self) -> Result<(Option<String>, bool, bool)> {
        /*
         * 開いているかは、ストリームの実体で見る。
         *
         * `self.device` で判定しない。 `arm_device` は開き直す前に
         * `pump` と `capture` を落とすが、そのあとの手順（校正の読み出し、
         * デバイスを開く、セッションを始める）はどれも失敗しうる。
         * 途中で失敗すると**ストリームが無いのに前のデバイスが残る**ので、
         * 「開いている」と答えてしまい、次の収録が `app.no_stream` で落ちる。
         */
        let armed = self.lease.is_some();
        /*
         * 収録中かも返す。
         *
         * **画面の state だけで持つと、面を移った先で止められなくなる。**
         * 収録中に別の行のテイクを開くと、画面側のフックは作り直されて
         * 「録っていない」から始まるので「止める」が出ない。一方 Rust は
         * 録り続けているので、次に録ろうとすると `app.already_recording` で
         * 断られる——**止めることも録ることもできなくなる。踏んだ。**
         */
        let recording = self.recording.is_some();
        let id = match &self.device {
            Some(d) => Some(d.as_str().to_owned()),
            None => self.writer()?.last_device()?,
        };
        Ok((id, armed, recording))
    }

    /// デバイスを選び、ストリームを開く（`recording-input.fsl` の手順）。
    ///
    /// ストリームはテイクごとに開閉しない（`OBL-FF7RYJ`）。
    /// 収録画面を離れるまで持ち続ける。
    ///
    /// 本人が明示的に選ぶ経路。 選択を必ず作り直す
    /// ——見失っていたデバイスの自動復帰は [`Self::on_device_returned`] が別に持つ。
    #[tracing::instrument(skip(self))]
    pub fn arm_device(&mut self, device: &DeviceId) -> Result<mac::MicrophoneMode> {
        if self.recording.is_some() {
            return Err(AppError::new(
                "app.already_recording",
                Class::Rejected,
                "収録中はマイクを変えられない",
            ));
        }

        // 前のストリームを先に落とす。 2つの AUHAL を同時に回さない。
        // 落とす順序（排出スレッドが先。Consumer を握ったまま Capture を捨てない）は
        // `CaptureLease` の `Drop` が型で守る。
        self.lease = None;
        /*
         * 前のデバイスも忘れる。
         *
         * 残すと、**この先で失敗したときに「前のデバイスが選ばれている」と
         * 答えてしまう。** 画面は新しく選んだほうを出したまま、録る手前の
         * 開き直しが前のデバイスを開く——**別のマイクで録れてしまう。**
         * 開けたときに下で入れ直す。
         *
         * 本人が選び直す経路だからこそ、ここで手放してよい。 見失っていた
         * デバイスの自動復帰（[`Self::on_device_returned`]）はここを通らない
         * ——再オープンに失敗しても選択を手放さない（`OBL-EJS1H4`）。
         */
        self.device = None;
        self.watch = None;

        // 状態機械を作り直す。 `recording-input.fsl` の `select_device` は
        // 未選択からしか進めない（`proved`）。マイクの選び直しは、その機械から見れば
        // 「収録画面を出て入り直す」ことなので、機械ごと新しくするのが忠実な読み。
        // 既存の機械を無理に巻き戻さない。 巻き戻す遷移は仕様に無い。
        self.session = Session::new();

        self.open_armed_stream(device, SelectionOrigin::Fresh)
    }

    /// 実際にストリームを開き、`CaptureLease` を組み立てる（`arm_device` の本体）。
    ///
    /// 呼び出し側が、ここへ入る前にデバイスの選択（`session` を `Selected` へ
    /// 進める段取り）を済ませていることは要らない——その FSL の遷移
    /// （`select_device` か `same_device_returned` か）は [`SelectionOrigin`] で
    /// 指定し、ここが `mac::open` の成否を確かめたあとに行う。
    ///
    /// **この順序が要る。** `mac::open` は失敗しうる（実機が無い、抜けたままなど）。
    /// 先に FSL の遷移を済ませてしまうと、失敗したときに「選択したのに開けて
    /// いない」半端な状態が残る。 自動復帰（[`SelectionOrigin::Returned`]）は
    /// これに頼っている——失敗しても `Lost` のまま、`self.device` も保つので、
    /// 次にデバイス一覧が動いたときにまた試せる（`OBL-EJS1H4`）。
    fn open_armed_stream(
        &mut self,
        device: &DeviceId,
        origin: SelectionOrigin,
    ) -> Result<mac::MicrophoneMode> {
        let open = self.opened_mut()?;
        // 前に決めたチャンネルを引き継ぐ（`REQ-9FWDSQ`）。テイクごとに違う経路から
        // 録った素材が混ざると、合成したときに音色が揃わない。
        let saved_channel = open
            .writer()?
            .calibration_of(device.as_str())?
            .map_or(0, |c| c.source_channel);

        // セッションは録音条件のスナップショット（`REQ-RJ3JMN`）。
        // ここで失敗しても、呼び出し側の状態はまだ何も変えていない。
        let (cap, consumer) = mac::open(device, 48_000 * RING_SECONDS)?;
        let format = cap.format();
        let mode = mac::active_microphone_mode();

        let session_id = open.writer()?.start_session(&SessionSnapshot {
            started_at: now_rfc3339(),
            device_id: device.as_str().to_owned(),
            sample_rate_hz: i32::try_from(format.sample_rate_hz).unwrap_or(0),
            channels: i32::from(format.channels),
            effects_state: if mode.is_clean() {
                "clean"
            } else {
                "processed"
            }
            .to_owned(),
            route: "coreaudio-halinput".to_owned(),
            // 前に選んだチャンネルがあれば引き継ぐ（`REQ-9FWDSQ` の「プロジェクトに固定」）。
            source_channel: saved_channel,
            // キャプチャからマスターまでの変換を残す（`REQ-GV2THK`）。
            // `sample_rate_hz` はネイティブレート。**両方あって初めて、
            // 変換したかどうかが後から分かる。**
            master_rate_hz: i32::try_from(wav::MASTER_RATE_HZ).unwrap_or(0),
            resampler: koeru_audio::resample::IDENTIFIER.to_owned(),
            // 上流の変換は確かめられない（`REQ-GV2THK` の [Unknown]）。
            // ドライバと APO が何をしたかは、アプリからは見えない。
            upstream_conversion: "unknown".to_owned(),
        })?;
        open.session_id = session_id;

        // 状態機械を手順どおりに進める。 ここまで来れば `mac::open` は成功している
        // ので、FSL の遷移を踏んでよい。
        advance_opened(&mut self.session, device, origin, mode.is_clean())?;

        // アプリが触る前のゲインを覚えておく（`REQ-8MDQTW`）。
        // 終了時にここへ戻す。戻せないと、利用者のマイクの設定を勝手に変えたままになる。
        if self.gain_before.as_ref().is_none_or(|(d, _)| d != device)
            && let Some(g) = mac::read_gain(device)
        {
            self.gain_before = Some((device.clone(), g));
        }
        self.device = Some(device.clone());

        if saved_channel < 0 {
            cap.set_source_mix();
        } else {
            cap.set_source_channel(usize::try_from(saved_channel).unwrap_or(0));
        }

        // 収録画面に入った時点から止めない（`OBL-FF7RYJ`、`REQ-GDEXJ3`）。
        // ここから排出が回り、プリロールが溜まりはじめる。
        cap.arm();
        let pump = Pump::start(consumer, format.sample_rate_hz);
        self.lease = Some(CaptureLease::new(cap, pump));
        // 戻ったデバイスも見張り直す。 過負荷の通知は挿し直す前の実体に付いている。
        self.watch = Some(mac::watch(device));
        self.estimate_space()?;
        Ok(mode)
    }

    /// 入力が届いているかを確かめる（`REQ-FW99Z9`）。
    ///
    /// 権限が無いと macOS は無音を返す。 成否ではなく中身を見る。
    /// 届いていなければストリームを落とし、選ぶ前へ戻す（`OBL-RVQ1MV`）。
    ///
    /// ストリームは開いたまま測る。止めて測ると、そのぶんプリロールが途切れる
    /// （`REQ-GDEXJ3`）。
    #[tracing::instrument(skip(self))]
    pub fn probe_input(&mut self, ms: u64) -> Result<f32> {
        self.require_stream()?;
        {
            // 直前の残りを捨ててから測る。「今」の入力だけを見る。
            let pump = self.pump().ok_or_else(no_stream)?;
            let _ = pump.take_peak();
        }
        std::thread::sleep(std::time::Duration::from_millis(ms));
        let peak = self.pump().ok_or_else(no_stream)?.take_peak();

        settle_liveness(&mut self.session, &mut self.lease, peak > 1e-6)?;
        if self.lease.is_none() {
            // 次に開くマイクは台帳から引ける（[`Self::chosen_device`]）。
            self.device = None;
            self.watch = None;
        }
        Ok(peak)
    }

    /// プリロールがどれだけ溜まっているか（ミリ秒、`REQ-GDEXJ3`）。
    ///
    /// `PREROLL_MS` に足りていなければ、遡れるのはその長さまで。
    #[must_use]
    pub fn preroll_ms(&self) -> u64 {
        self.pump().map_or(0, Pump::preroll_ms)
    }

    /// 出力がどこへ出ているらしいか（`REQ-6BHMK8`）。
    ///
    /// これは一次の足切りでしかない。 `TransportType` も `DataSource` も
    /// ドライバの自己申告で、Unknown が正規値として存在する。
    /// 実際の回り込みは [`Studio::check_guide_leak`] が録った音で確かめる。
    #[must_use]
    pub fn output_kind() -> mac::OutputKind {
        mac::default_output_kind()
    }

    /// ガイドを鳴らしながら録って、回り込みを確かめる（`REQ-6BHMK8`）。
    ///
    /// 出力経路の判定だけでは足りない。 ヘッドホンと申告していても、
    /// 装着されている保証はない。回り込みは録音側でしか確認できない。
    ///
    /// これを置かないと、全テイクにガイドが混入した音源が完成に到達しうる。
    ///
    /// 既知の再生信号との相関を取るだけなので、声質の評価を一切含まない
    /// （`REQ-FW99Z9` と同じ性質の静的な経路検査）。
    #[tracing::instrument(skip(self))]
    pub fn check_guide_leak(&mut self, midi: i32) -> Result<LeakCheck> {
        self.capture().ok_or_else(no_stream)?;
        // 鳴らす前に断る。 録っている途中に鳴らすと、ガイドがテイクに混じる。
        if self.session.is_recording() {
            self.session.check_guide_leak()?;
        }
        let rate = MASTER_RATE_HZ;

        // スピーカと分かっているなら、鳴らすまでもなく漏れる。
        if Self::output_kind().definitely_speakers() {
            let found = LeakCheck {
                correlation: 1.0,
                lag_ms: 0.0,
                leaking: true,
            };
            self.leak = Some(found);
            self.session.check_guide_leak()?;
            return Ok(found);
        }

        // 1秒ぶんのガイドを鳴らしながら録る。
        let spec = GuideSpec {
            moras: 2,
            lead_in_ms: 0.0,
            tail_ms: 0.0,
            ..GuideSpec::default()
        };
        let played = guide::render(&spec, midi, rate);
        let captured = self.play_and_capture(&played, rate)?;

        let found = leak::detect(&played, &captured, rate);
        tracing::info!(
            correlation = found.correlation,
            lag_ms = found.lag_ms,
            leaking = found.leaking,
            "回り込みを確かめた"
        );
        self.leak = Some(found);
        self.session.check_guide_leak()?;
        Ok(found)
    }

    /// 鳴らしながら録る。回り込みの検査にだけ使う。
    fn play_and_capture(&mut self, played: &[f32], rate: u32) -> Result<Vec<f32>> {
        // 曲が鳴っている最中に検査すると、測るものに混じって歪む
        // （`DEC-7E2BE7`）。 単一の出力枠を先に空ける。
        self.output.stop();
        let pump = self.pump().ok_or_else(no_stream)?;
        pump.begin_probe();
        let handle = mac::play(played.to_vec(), rate)?;

        // 鳴っているあいだ待つ。余裕を持たせる（バッファのぶん遅れる）。
        let ms = (played.len() as u64 * 1000 / u64::from(rate.max(1))) + 200;
        std::thread::sleep(std::time::Duration::from_millis(ms));
        drop(handle);

        Ok(self.pump().ok_or_else(no_stream)?.end_probe())
    }

    /// 全チャンネルを混ぜる（`REQ-9FWDSQ`）。
    ///
    /// 全チャンネルに有意な信号があるときだけ選べる。
    /// 片側にしか信号が無いのに混ぜると 6dB 損をする。
    #[tracing::instrument(skip(self))]
    pub fn use_mixed_channels(&mut self) -> Result<()> {
        if !self.may_mix {
            return Err(AppError::new(
                "recording.mix_unavailable",
                Class::Rejected,
                "有意な信号があるのは一部のチャンネルだけなので、混ぜない",
            ));
        }
        self.capture().ok_or_else(no_stream_err)?.set_source_mix();
        let device = self.device.clone().ok_or_else(no_stream_err)?;
        // 先に値だけ取り出す。 `if let` の式に書くと、書き手の guard が本体のあいだ
        // 生き、下の `writer()` が自分自身を待つ（`Open::writer`）。
        let saved = self.writer()?.calibration_of(device.as_str())?;
        if let Some(mut c) = saved {
            c.source_channel = -1;
            let at = now_rfc3339();
            self.writer()?.put_calibration(&c, &at)?;
        }
        Ok(())
    }

    /// 保存してある校正と、いまのゲインを突き合わせる（`REQ-8MDQTW`）。
    ///
    /// 勝手に戻さない。 差があることを返すだけで、戻すかどうかは本人が決める。
    #[tracing::instrument(skip(self))]
    pub fn gain_drift(&mut self) -> Result<Option<(f32, f32)>> {
        let Some(device) = self.device.clone() else {
            return Ok(None);
        };
        let saved = self
            .writer()?
            .calibration_of(device.as_str())?
            .and_then(|c| c.gain);
        let (Some(saved), Some(now)) = (saved, mac::read_gain(&device)) else {
            return Ok(None);
        };
        // 1% 未満の差は動いていないものとして扱う。OS 側の丸めで毎回出す意味は無い。
        if (saved - now).abs() < 0.01 {
            Ok(None)
        } else {
            Ok(Some((saved, now)))
        }
    }

    /// 保存してあるゲインへ戻す（`REQ-8MDQTW`）。本人が選んだときだけ呼ぶ。
    #[tracing::instrument(skip(self))]
    pub fn restore_saved_gain(&mut self) -> Result<Option<f32>> {
        let Some(device) = self.device.clone() else {
            return Err(no_stream_err());
        };
        let saved = self
            .writer()?
            .calibration_of(device.as_str())?
            .and_then(|c| c.gain);
        if let Some(g) = saved {
            mac::write_gain(&device, g)?;
        }
        Ok(saved)
    }

    /// 入力レベルを校正する（`REQ-XT9T78`）。
    ///
    /// そのプロジェクトで最も高い音高の全力発声を数秒録って、
    /// ピークが -12〜-6 dBFS に入っていれば校正完了。範囲外なら OS の入力ゲインを動かす。
    ///
    /// 関門にしない。 収束しなくても収録に進める。3時間の収録の前に、
    /// レベル合わせで止められる方がよほど困る。
    ///
    /// 収録中は呼ばない（`REQ-8MDQTW`）。
    #[tracing::instrument(skip(self))]
    pub fn calibrate(&mut self, seconds: f64) -> Result<Calibration> {
        if self.recording.is_some() {
            return Err(AppError::new(
                "app.already_recording",
                Class::Rejected,
                "収録中はゲインを変えない",
            ));
        }
        let device = self.device.clone().ok_or_else(no_stream_err)?;
        let control = mac::gain_control(&device);

        let mut attempt = 1;
        let (peak_dbfs, settled) = loop {
            let peak = self.measure_peak(seconds)?;
            let db = if peak > 0.0 {
                20.0 * f64::from(peak).log10()
            } else {
                f64::NEG_INFINITY
            };

            // ソフトウェアのボリュームは校正に使えない（`REQ-XT9T78`）。
            // 値は読めても動かさない。動かしても A/D の手前は変わらない。
            let gain = control
                .is_usable()
                .then(|| mac::read_gain(&device))
                .flatten();

            match calibration::step(db, gain, attempt) {
                Outcome::Settled => break (db, true),
                Outcome::Adjust { next_gain } => {
                    tracing::info!(attempt, next_gain, "ゲインを動かして測り直す");
                    mac::write_gain(&device, next_gain)?;
                    attempt += 1;
                }
                Outcome::GaveUp { reason } => {
                    // ここでも収録には進める。 関門にしない（`REQ-XT9T78`）。
                    // `NoControl` のときは自動調整せず、OS 設定での案内を
                    // 画面側が1回だけ出す（結果の `control` から判断できる）。
                    tracing::info!(reason = reason.as_str(), "校正を切り上げる");
                    break (db, false);
                }
            }
        };

        // ## モノラル化の元を決める（`REQ-9FWDSQ`）
        //
        // L+R の平均を既定にしない。 片側にしか信号が無いインタフェースは珍しくなく、
        // 平均すると 6dB 損をする。全力発声を録ったいま測るのがいちばん確か。
        let rms = self.capture().ok_or_else(no_stream_err)?.channel_rms();
        let choice = channel::choose(&rms);
        let source_channel = match choice.source {
            Source::Channel(n) => i32::try_from(n).unwrap_or(0),
            Source::Mix => -1,
        };
        tracing::info!(
            ?rms,
            source_channel,
            may_mix = choice.may_mix,
            "モノラルの元を決めた"
        );
        if let Some(cap) = self.capture() {
            match choice.source {
                Source::Channel(n) => cap.set_source_channel(n),
                Source::Mix => cap.set_source_mix(),
            }
        }
        self.may_mix = choice.may_mix;

        let result = Calibration {
            gain: control
                .is_usable()
                .then(|| mac::read_gain(&device))
                .flatten(),
            control: control.as_str().to_owned(),
            peak_dbfs,
            settled,
            device_id: device.as_str().to_owned(),
            source_channel,
        };
        let at = now_rfc3339();
        self.writer()?.put_calibration(&result, &at)?;
        // 校正の直後は状態機械の上でも校正済みにする。
        Ok(result)
    }

    /// 指定した秒数のあいだのピークを測る。
    fn measure_peak(&mut self, seconds: f64) -> Result<f32> {
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "秒数は 3.0..=5.0 の想定。clamp してから丸める"
        )]
        let ms = (seconds.clamp(0.5, 30.0) * 1000.0) as u64;
        let pump = self.pump().ok_or_else(no_stream_err)?;
        let _ = pump.take_peak();
        std::thread::sleep(std::time::Duration::from_millis(ms));
        Ok(self.pump().ok_or_else(no_stream_err)?.take_peak())
    }

    /// 包絡の持ち手（`REQ-H6C037`）。状態ロックの外から読むために出す。
    ///
    /// マイクを選ぶ前は無い。
    #[must_use]
    pub fn envelope_handle(&self) -> Option<Arc<Mutex<crate::pump::Envelope>>> {
        self.pump().map(Pump::envelope_handle)
    }

    // ## デバイスの消失（`REQ-6N8YEM`, `OBL-EJS1H4`, `DEC-7E2BE7`）

    /// ストリームが要る操作の前提を確かめる。
    ///
    /// デバイスを見失っている間は専用の code で断る（`recording.device_lost`）。
    /// 見失ってすらいなければ、今までどおり `app.no_stream`
    /// ——一度も選んでいない・まだ開いていないだけのときと区別する理由が無い。
    pub(super) fn require_stream(&self) -> Result<()> {
        if self.session.device() == Device::Lost {
            return Err(device_lost());
        }
        if self.lease.is_none() {
            return Err(no_stream());
        }
        Ok(())
    }

    /// デバイス一覧が変わった通知を受けて、選択中デバイスの生死を確かめ直す。
    ///
    /// 見張りスレッド（`lib.rs`）から、カウンタが動いたときだけ呼ばれる。
    /// RT コールバックの中身ではないので、ここでロックを取ってよい。
    #[tracing::instrument(skip(self))]
    pub fn check_device(&mut self) -> Result<()> {
        let Some(id) = self.device.clone() else {
            // まだ選んでいない。 見るものが無い。
            return Ok(());
        };
        let alive = self.probe_device_alive(&id)?;
        match device_transition(self.session.device(), alive) {
            DeviceTransition::None => Ok(()),
            DeviceTransition::Lost => {
                self.on_device_lost();
                Ok(())
            }
            DeviceTransition::Returned => self.on_device_returned(&id),
        }
    }

    /// 本番の経路。 OS へ生死を問い合わせる。
    #[cfg(not(any(test, feature = "test-hooks")))]
    fn probe_device_alive(&self, id: &DeviceId) -> Result<bool> {
        Ok(mac::is_alive(id)?)
    }

    /// テスト用の経路。 差し込んだ答えがあればそれを使う（`tests/device_loss.rs`）。
    ///
    /// 別の分岐を新設しない——本来 `mac::is_alive` が答える値を、ここで
    /// 差し替えるだけで、そこから先（[`device_transition`] 以降）は本番と共通。
    #[cfg(any(test, feature = "test-hooks"))]
    fn probe_device_alive(&self, id: &DeviceId) -> Result<bool> {
        if let Some(forced) = self.test_device_alive {
            return Ok(forced);
        }
        Ok(mac::is_alive(id)?)
    }

    /// 選択済みデバイスを見失った（`OBL-EJS1H4`）。
    ///
    /// 進行中のテイクがあれば、まずストリームを落とす——排出スレッドは
    /// 止められると書きかけを確定させる（[`Self::disarm`] の doc）ので、
    /// このあと台帳の予定と実ファイルの場所が揃う。 そのあと台帳を
    /// `Discarded` で閉じ、確定した WAV を削除する。
    ///
    /// **これは孤児の自動削除ではない**（`REQ-BH5TQ4` が禁じているのは、
    /// 台帳に載っていない確定済み WAV を見て回るときの自動削除）。
    /// ここで消すのは、アプリ自身がこの瞬間に「この予定はもう有効ではない」と
    /// 決めた録音で、台帳の予定は同じ手続きの中で `Discarded` として閉じて
    /// いる——本人が採るか捨てるかを選ぶ孤児とは別の扱い（`DEC-7E2BE7`）。
    fn on_device_lost(&mut self) {
        tracing::warn!("選択済みデバイスを見失った");
        let active = self.recording.take();
        // 見張り（`self.watch`）は落とさない。 落とすと、戻ってきたことに気づけない。
        self.lease = None;
        if let Some(active) = active {
            self.discard_lost_capture(&active.capture);
        }
        if let Err(e) = self.session.device_lost() {
            koeru_failure::record_failure(&e, koeru_failure::Outcome::Unknown, "device.lost");
        }
    }

    /// 見失ったときの進行中テイクを、台帳の予定ごと破棄する（[`Self::on_device_lost`]）。
    ///
    /// 順序はここが要——台帳を先に閉じてから実ファイルを消す。 逆にすると、
    /// ファイルが無いのに予定だけ開いたまま残る窓ができる。
    fn discard_lost_capture(&mut self, capture: &CaptureId) {
        let at = now_rfc3339();
        // 消す実ファイルの場所は、閉じる前の予定から引く。
        let rel_path = self
            .writer()
            .ok()
            .and_then(|mut w| w.intent(capture).ok().flatten())
            .map(|intent| intent.rel_path);

        // 書き手を取れない（もう閉じている）ときも、予定を閉じられなかったことを
        // 記録して進む。 実ファイルの扱いは、予定が閉じたかどうかとは別。
        match self.open.as_ref().map(Open::writer_raw) {
            Some(Ok(mut w)) => {
                if let Err(e) = w.discard_capture(capture, &at) {
                    koeru_failure::record_failure(
                        &e,
                        koeru_failure::Outcome::NotCommitted,
                        "device_lost.discard",
                    );
                }
            }
            Some(Err(e)) => koeru_failure::record_failure(
                &e,
                koeru_failure::Outcome::NotCommitted,
                "device_lost.discard",
            ),
            None => {}
        }

        if let (Ok(open), Some(rel)) = (self.opened(), rel_path) {
            let root = open.dir().root().to_path_buf();
            delete_capture_file(&root, &rel);
        }
    }

    /// 見失っていた同じデバイスが戻った（`OBL-EJS1H4`）。
    ///
    /// 自動では録音を始めない。 別のデバイスへも自動で切り替えない
    /// ——ここに来るのは同一識別子が生きているときだけ（[`device_transition`]）。
    ///
    /// `arm_device` は呼ばない。 あれは本人が明示的に選ぶ経路で、
    /// 呼んだ時点で選択（`self.device`）を手放す——再オープンが実機の
    /// 都合で失敗しうる自動復帰にそのまま使うと、失敗するたびに選択が
    /// 失われ、二度と自動では拾い直せなくなる（**踏んだ**）。
    ///
    /// 代わりに [`Self::open_armed_stream`] を直接呼ぶ。 `SelectionOrigin::Returned`
    /// を渡すので、`mac::open` が成功するまで `Session::same_device_returned` を
    /// 呼ばない——失敗している間は `self.device` も `Session` の `Lost` も
    /// 崩れないので、次にデバイス一覧が動いたとき（`Studio::check_device`）に
    /// また同じ経路で試せる。 USB の抜き差しでは、一覧に出てから実際に
    /// 開けるようになるまで間があるので、1回目の再オープンが失敗する経路が
    /// 現実にある。
    fn on_device_returned(&mut self, id: &DeviceId) -> Result<()> {
        tracing::info!("見失っていたデバイスが戻ったので、再オープンを試みる");
        if let Err(e) = self.open_armed_stream(id, SelectionOrigin::Returned) {
            // 選択と `Lost` はここでは崩れていない（`open_armed_stream` の doc）。
            // 次にデバイス一覧が動いたとき、また同じ経路で試せる。
            tracing::warn!("再オープンに失敗した。次のデバイス一覧の変化を待つ");
            return Err(e);
        }
        self.probe_input(DEVICE_RETURN_PROBE_MS)?;
        Ok(())
    }
}

/// 開いたストリームのぶん、状態機械を進める。
///
/// 効果の列挙・手順の提示・校正は、機械を作り直すまで1度きり（`recording-input.fsl`）。
/// 見失っていたデバイスが戻ったときは済んでいるので飛ばす。 やり直すと機械が断り、
/// 選択だけが戻ってストリームの無い状態で残る。
fn advance_opened(
    session: &mut Session,
    device: &DeviceId,
    origin: SelectionOrigin,
    clean: bool,
) -> Result<()> {
    match origin {
        SelectionOrigin::Fresh => session.select_device(device.clone())?,
        SelectionOrigin::Returned => session.same_device_returned(device)?,
    }
    session.open_stream()?;
    if session.effects() == Effects::Unknown {
        if clean {
            session.effects_all_disabled()?;
        } else {
            session.effects_some_remain()?;
            // 提示は一度だけ（`REQ-ZW74EH`）。何度も出すと録音の邪魔になる。
            session.show_prompt_once()?;
        }
    }
    if session.gain() == Gain::NotCalibrated {
        session.calibrate_gain()?;
    }
    Ok(())
}

/// 入力が届いていたかを状態機械へ伝える。 届いていなければストリームも手放す。
///
/// 手放さないと、状態機械は未選択なのに `chosen_device` が「開いている」と答える。
/// 画面は開き直さずに録り始め、断られ続ける。
fn settle_liveness<S>(session: &mut Session, stream: &mut Option<S>, alive: bool) -> Result<()> {
    if alive {
        session.input_is_alive()?;
    } else {
        session.input_is_dead()?;
        *stream = None;
    }
    Ok(())
}

/// 実機も台帳も要らない。 書いていない OS 向けの組み立てでも同じ数だけ通る。
#[cfg(test)]
mod tests {
    use super::*;

    /// 選んで開き、入力が届いて、録れるところまで。
    fn ready(clean: bool) -> (Session, DeviceId) {
        let device = DeviceId::new("試験のマイク");
        let mut session = Session::new();
        advance_opened(&mut session, &device, SelectionOrigin::Fresh, clean).expect("開ける");
        session.input_is_alive().expect("届いている");
        session.estimate_space(1, 2).expect("残量がある");
        (session, device)
    }

    #[test]
    fn 挿し直したマイクで続きを録れる() {
        for clean in [true, false] {
            let (mut session, device) = ready(clean);
            session.start_take().expect("録れる");
            session.device_lost().expect("見失う");

            advance_opened(&mut session, &device, SelectionOrigin::Returned, clean)
                .expect("戻ったマイクを開き直せる");
            session.input_is_alive().expect("届いている");
            session.start_take().expect("続きを録れる");
        }
    }

    #[test]
    fn 挿し直しても加工の手順を出し直さない() {
        let (mut session, device) = ready(false);
        assert_eq!(session.prompts_shown(), 1);
        session.device_lost().expect("見失う");
        // 抜いているあいだに加工が切られていても、最初に列挙した結果のまま。
        advance_opened(&mut session, &device, SelectionOrigin::Returned, true)
            .expect("戻ったマイクを開き直せる");
        assert_eq!(session.prompts_shown(), 1);
        assert_eq!(session.effects(), Effects::SomeRemain);
    }

    #[test]
    fn 音が届いていなければストリームを手放す() {
        let device = DeviceId::new("試験のマイク");
        let mut session = Session::new();
        advance_opened(&mut session, &device, SelectionOrigin::Fresh, true).expect("開ける");
        let mut stream = Some(());
        settle_liveness(&mut session, &mut stream, false).expect("確かめられる");
        assert_eq!(session.device(), Device::NotSelected);
        assert_eq!(stream, None, "開いていると答えない");
    }

    #[test]
    fn 音が届いていればストリームを持ち続ける() {
        let device = DeviceId::new("試験のマイク");
        let mut session = Session::new();
        advance_opened(&mut session, &device, SelectionOrigin::Fresh, true).expect("開ける");
        let mut stream = Some(());
        settle_liveness(&mut session, &mut stream, true).expect("確かめられる");
        assert_eq!(session.device(), Device::Selected);
        assert_eq!(stream, Some(()));
    }
}
