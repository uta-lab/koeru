//! 試験の入口。実機やマイクが無くても、状態を作って確かめられるようにする。

use std::path::PathBuf;

use koeru_audio::backend::current as mac;
use koeru_audio::wav::MASTER_RATE_HZ;
use koeru_audio::{Device, DeviceId, Session};
use koeru_core::db::{CaptureId, FinalizedTake, NewIntent, SessionSnapshot};
use koeru_runtime::time::now_rfc3339;

use super::{ActiveCapture, Studio, TakeResult};
use crate::capture_lease::{CaptureLease, CountedSource, TakeGuard};
use crate::error::{AppError, Result};
use crate::pump::Pump;
use crate::take_analysis::TakeFacts;

impl Studio {
    /// テスト用。 音声デバイス無しで、行を収録済みとして印を付ける。
    ///
    /// 実際の収録は `start_take` → `finish_take` を通る。ここはカバレッジの
    /// 計算だけを確かめたいときの入口。**WAV も原音設定も置かない**ので、
    /// 書き出しまで通す試験は [`Self::seed_material_for_test`] を使う。
    #[cfg(any(test, feature = "test-hooks"))]
    #[tracing::instrument(skip(self))]
    pub fn mark_recorded_for_test(&mut self, row_id: &str) -> Result<()> {
        let session_id = self.test_session()?;
        let take = self.writer()?.commit_take(&FinalizedTake {
            row_id: row_id.to_owned(),
            session_id,
            rel_path: format!("audio/{row_id}_1.wav"),
            frames: 44_100,
            recorded_at: now_rfc3339(),
        })?;
        self.writer()?.adopt_take(row_id, take)?;
        // 本番の確定と同じく、もう片方の出どころを組み直す（`DEC-V4M7BS`）。
        self.reconcile_other_origin(row_id)?;
        Ok(())
    }

    /// テスト用。 実体の WAV と原音設定まで置く。
    ///
    /// 書き出しは素材を実際に開く（`REQ-PE3VX3`）ので、印だけでは通らない。
    /// マスターは 44100 Hz（`REQ-GV2THK`）。
    #[cfg(any(test, feature = "test-hooks"))]
    #[tracing::instrument(skip(self))]
    pub fn seed_material_for_test(&mut self, row_id: &str) -> Result<i32> {
        let session_id = self.test_session()?;
        let root = self.opened()?.dir().root().to_path_buf();
        let rel = format!("audio/{row_id}_1.wav");
        let path = root.join(&rel);
        std::fs::create_dir_all(self.opened()?.dir().audio_dir())?;

        // 1.5 秒の一定振幅。 中身は問わない——見るのは長さとレートだけ。
        //
        // **0.5 秒にしていた。** 1行は最大 8 モーラなので、下位方式の
        // 書き出し（`REQ-Z29XFW`）が境界から5値を作り直すと、後ろのモーラが
        // ファイル末尾を越えて検証で落ちる。
        let samples = vec![0.2_f32; MASTER_RATE_HZ as usize * 3 / 2];
        let mut part = koeru_audio::wav::PartialTake::create(&path, MASTER_RATE_HZ)?;
        part.write(&samples)?;
        part.finalize()?;

        let take = self.writer()?.commit_take(&FinalizedTake {
            row_id: row_id.to_owned(),
            session_id,
            rel_path: rel,
            frames: i64::try_from(samples.len()).unwrap_or(0),
            recorded_at: now_rfc3339(),
        })?;
        self.writer()?.adopt_take(row_id, take)?;

        // エイリアスは台帳が持つものをそのまま使う。 呼ぶ側に渡させない——
        // 台帳と食い違った名前で置けてしまう。
        //
        // **収録単位そのものを置いていた。** 連続音や CVVC では書き出しの
        // 綴りと違う名前になり、被覆が満ちないまま試験が通っていた。
        //
        // 行から導き直さない。 同じ綴りを2つの行が生むとき、持つのは
        // 先に録った1つだけで（`DEC-V4M7BS`）、その取り決めは台帳にしか無い。
        // 導き直すと、本番では作られない5値を試験だけが持つ。
        let here = self.current_preset()?;
        let rules = self.current_rules()?;
        let line = self.writer()?.row_units_of(row_id, here.set)?;
        let aliases = self.writer()?.owned_aliases_of_row(row_id)?;
        // 境界も置く。 下位方式の書き出し（`REQ-Z29XFW`）が引く。
        let saved: Vec<(String, koeru_core::oto::Boundary)> =
            koeru_core::reclist::row_entries(&rules, here.method, &line)
                .into_iter()
                .filter_map(|(a, slot)| match slot {
                    koeru_core::reclist::Slot::Cv { mora } => {
                        // モーラを重ねない。 **母音を 30ms より短くしない**
                        // ——規約プリセットは子音部を「先行発声＋母音定常
                        // マージン 30ms」に置くので、そこに届かないと
                        // `CutoffNotAfterConsonant` で検証に落ちる。
                        #[allow(
                            clippy::cast_precision_loss,
                            reason = "1行のモーラ数は MAX_UNITS_PER_ROW まで"
                        )]
                        let at = mora as f64 * 160.0;
                        Some((
                            a,
                            koeru_core::oto::Boundary {
                                voice_start_ms: 10.0 + at,
                                vowel_start_ms: 25.0 + at,
                                vowel_end_ms: 145.0 + at,
                            },
                        ))
                    }
                    _ => None,
                })
                .collect();
        self.writer()?.put_boundaries(take, &saved)?;
        for alias in &aliases {
            self.writer()?.put_oto(
                take,
                alias,
                &koeru_core::db::koeru_oto::Oto {
                    offset_ms: 50.0,
                    consonant_ms: 60.0,
                    cutoff_ms: -300.0,
                    preutterance_ms: 40.0,
                    overlap_ms: 20.0,
                },
                1.0,
                None,
                false,
            )?;
            // 自動で確定したことにする。 確認が残っていると書き出せない
            // （`INV-4Q5G7H`）ので、ここを飛ばすと書き出しの試験が通らない。
            self.writer()?.set_oto_state(
                take,
                alias,
                koeru_align::review::EntryState::AutoConfirmed.as_str(),
            )?;
        }
        let analysis = koeru_core::analysis::TakeAnalysis::compute(
            &samples,
            MASTER_RATE_HZ,
            &[220.0_f64; 200],
            0.005,
        );
        self.writer()?.put_analysis(take, &analysis)?;
        self.refresh_review()?;
        // 本番の確定と同じく、もう片方の出どころを組み直す（`DEC-V4M7BS`）。
        self.reconcile_other_origin(row_id)?;
        Ok(take)
    }

    /// テスト用の収録セッション。無ければ1つ始める。
    #[cfg(any(test, feature = "test-hooks"))]
    pub(super) fn test_session(&mut self) -> Result<i32> {
        let open = self.opened_mut()?;
        if open.session_id == 0 {
            let started = open.writer()?.start_session(&SessionSnapshot {
                started_at: now_rfc3339(),
                device_id: "test".to_owned(),
                sample_rate_hz: 44_100,
                channels: 1,
                effects_state: "clean".to_owned(),
                route: "test".to_owned(),
                source_channel: 0,
                master_rate_hz: 44_100,
                resampler: koeru_audio::resample::IDENTIFIER.to_owned(),
                upstream_conversion: "unknown".to_owned(),
            })?;
            open.session_id = started;
        }
        Ok(open.session_id)
    }

    // ## テスト用（`tests/device_loss.rs`）
    //
    // 実機・実デバイス無しで、デバイス消失時の破棄と復帰の検知を確かめるための入口。
    // 生死の答えだけを差し込み、判断そのもの（`check_device` 以降）は本番と共通の経路を通す。

    /// 実機無しで、次の [`Self::check_device`] が使う生死の答えを固定する。
    #[cfg(any(test, feature = "test-hooks"))]
    pub fn test_set_device_alive(&mut self, alive: bool) {
        self.test_device_alive = Some(alive);
    }

    /// 以後の単発の音を、OS の出力へ出さずに `ms` ミリ秒鳴っていることにする。
    ///
    /// 出力の向き先によらず、同じ道を通す。 基準音は、スピーカへは鳴らさない（`REQ-6BHMK8`）。
    #[cfg(any(test, feature = "test-hooks"))]
    pub fn test_silence_output(&mut self, ms: f64) {
        self.test_silent_output = Some(ms);
    }

    /// 実機無しで、選択済みデバイスにする（`arm_device` の代わり）。
    ///
    /// `mac::open` を呼ばない。 状態機械だけを `Selected` まで進める
    /// ——`check_device` が見るのはそこだけ。
    #[cfg(any(test, feature = "test-hooks"))]
    pub fn test_select_device(&mut self, id: &DeviceId) -> Result<()> {
        self.session = Session::new();
        self.session.select_device(id.clone())?;
        self.device = Some(id.clone());
        self.watch = Some(mac::watch(id));
        Ok(())
    }

    /// 実機無しで、収録中の予定を作る（`on_device_lost` の破棄を確かめるため）。
    ///
    /// 確定済みの WAV をその場に直接置く。 本番は排出スレッドが `.wav.part`
    /// を確定させて作る（[`Self::disarm`] の doc）が、ここはハードウェアを
    /// 使わないので、同じ場所に同じ形のファイルを直接置く。
    ///
    /// 返すのは予定の識別子と、置いた WAV の実パス（破棄後に消えたかを
    /// 呼び出し側が確かめられるように）。
    #[cfg(any(test, feature = "test-hooks"))]
    pub fn test_begin_capture(&mut self, row_id: &str) -> Result<(CaptureId, PathBuf)> {
        let session_id = self.test_session()?;
        let root = self.opened()?.dir().root().to_path_buf();
        let audio_dir = self.opened()?.dir().audio_dir();
        std::fs::create_dir_all(&audio_dir)?;
        let path =
            koeru_core::capture::free_take_path(&mut *self.writer()?, &root, &audio_dir, row_id, 1)
                .map_err(AppError::from_failure)?;

        // 中身は問わない。 見るのは、破棄したときにファイルが消えるかどうかだけ。
        let samples = vec![0.1_f32; MASTER_RATE_HZ as usize / 10];
        let mut part = koeru_audio::wav::PartialTake::create(&path, MASTER_RATE_HZ)?;
        part.write(&samples)?;
        part.finalize()?;

        let capture = CaptureId::generate();
        self.writer()?.declare_capture(&NewIntent {
            capture: &capture,
            row_id,
            session_id,
            rel_path: &koeru_core::capture::rel_path(&root, &path),
            declared_at: &now_rfc3339(),
        })?;
        self.recording = Some(ActiveCapture {
            row_id: row_id.to_owned(),
            capture: capture.clone(),
            guard: TakeGuard::default(),
        });
        Ok((capture, path))
    }

    // ## テスト用（`tests/take_protocol.rs`）

    /// 実機無しで、録れるところまで進める。 音は、返したリングへ試験が流す。
    ///
    /// 排出スレッド・ファイルの確定・台帳は本物を通す。 代わりを置くのは OS の
    /// ストリームと、コールバックが数えたものだけ。
    #[cfg(any(test, feature = "test-hooks"))]
    pub fn test_open_input(
        &mut self,
        id: &DeviceId,
    ) -> Result<(koeru_audio::ring::Producer, CountedSource)> {
        self.test_session()?;
        self.test_select_device(id)?;
        self.session.open_stream()?;
        self.session.effects_all_disabled()?;
        self.session.calibrate_gain()?;
        self.session.input_is_alive()?;
        // 製品と同じ長さ。 短いと、確定のファイルの同期を待つあいだに溢れ、テイクが無効になる。
        let (tx, rx) = koeru_audio::ring::channel(MASTER_RATE_HZ as usize * super::RING_SECONDS);
        let source = CountedSource::default();
        self.lease = Some(CaptureLease::counted(
            source.clone(),
            Pump::start(rx, MASTER_RATE_HZ),
        ));
        self.estimate_space()?;
        Ok((tx, source))
    }

    /// テスト用。 開いている入力への貸与。
    #[cfg(any(test, feature = "test-hooks"))]
    pub fn test_input_id(&self) -> Option<koeru_runtime::audio::InputLeaseId> {
        self.lease.as_ref().map(CaptureLease::id)
    }

    /// テスト用。 開いている入力の書き込みを、`full` のあいだ空き容量の不足で落とす。
    ///
    /// # Panics
    ///
    /// 入力を開いていない。
    #[cfg(any(test, feature = "test-hooks"))]
    pub fn test_fill_disk(&self, full: bool) {
        self.pump().expect("開いていること").test_fill_disk(full);
    }

    /// テスト用。 状態機械だけを作り直し、録音中だったことを忘れさせる。
    #[cfg(any(test, feature = "test-hooks"))]
    pub fn test_forget_session(&mut self) {
        self.session = Session::new();
    }

    // ## テスト用（`tests/analysis_jobs.rs`）
    //
    // 実機のマイク無しで、確定のあとの派生物（解析・受理）が `JobRuntime` を通ることを確かめる。

    /// テスト用。 解析の期限を差し替える。
    #[cfg(any(test, feature = "test-hooks"))]
    pub fn test_set_analysis_deadline(&mut self, deadline: std::time::Duration) {
        self.test_analysis_deadline = Some(deadline);
    }

    /// テスト用。 `samples` を1テイクとして台帳へ確定し、確定のあとの派生物
    /// （解析・受理・組み直し）を本番と同じ経路で作って、画面へ返す形で返す。
    ///
    /// 本番は排出スレッドが WAV を確定して `finish_capture` が台帳へ載せる。 ここは WAV を
    /// 直接置き、`commit_take` で載せる。 そのあとは `finish_capture` と同じ [`Self::derive_take`]。
    ///
    /// # Errors
    ///
    /// プロジェクトを開いていない、WAV か台帳を書けない。 派生物の失敗は `followup` に載る。
    #[cfg(any(test, feature = "test-hooks"))]
    pub fn test_derive_take(
        &mut self,
        row_id: &str,
        // その行のモーラ数を受け取って、標本を作る。
        voice: impl FnOnce(usize) -> Vec<f32>,
    ) -> Result<TakeResult> {
        let moras = self.writer()?.units_of(row_id)?.len();
        let samples = voice(moras);
        let session_id = self.test_session()?;
        let root = self.opened()?.dir().root().to_path_buf();
        let audio_dir = self.opened()?.dir().audio_dir();
        std::fs::create_dir_all(&audio_dir)?;
        let path =
            koeru_core::capture::free_take_path(&mut *self.writer()?, &root, &audio_dir, row_id, 1)
                .map_err(AppError::from_failure)?;
        let mut part = koeru_audio::wav::PartialTake::create(&path, MASTER_RATE_HZ)?;
        part.write(&samples)?;
        part.finalize()?;
        let take_id = self.writer()?.commit_take(&FinalizedTake {
            row_id: row_id.to_owned(),
            session_id,
            rel_path: koeru_core::capture::rel_path(&root, &path),
            frames: i64::try_from(samples.len()).unwrap_or(0),
            recorded_at: now_rfc3339(),
        })?;
        self.writer()?.adopt_take(row_id, take_id)?;

        let duration_ms = samples.len() as f64 * 1000.0 / f64::from(MASTER_RATE_HZ);
        let facts = TakeFacts {
            counts: koeru_core::db::TakeGapCounts::default(),
            gaps: Vec::new(),
            guide_offset: None,
            preroll_frames: 0,
            duration_ms,
        };
        let finished = crate::pump::Finished {
            path,
            samples,
            preroll_frames: 0,
        };
        let derived = self.derive_take(take_id, row_id, finished, facts);
        Ok(TakeResult {
            take_id,
            row_id: row_id.to_owned(),
            duration_ms,
            peak: derived.peak,
            thumbnail: derived.thumbnail,
            oto: derived.oto,
            confidence: derived.confidence,
            discontinuities: 0,
            dropped: 0,
            render_errors: 0,
            invalidated: false,
            metrics: derived.metrics,
            preroll_ms: 0.0,
            followup: derived.failure.map(AppError::after_take),
        })
    }

    /// テスト用。 予定の状態を読む（`tests/device_loss.rs`）。
    #[cfg(any(test, feature = "test-hooks"))]
    pub fn test_intent_state(&mut self, capture: &CaptureId) -> Result<Option<&'static str>> {
        Ok(self.writer()?.intent(capture)?.map(|i| i.state.as_str()))
    }

    // ## テスト用（`tests/project_lifecycle.rs`）
    //
    // プロジェクトを移る・閉じるとき、寿命がプロジェクトに結びつく写しが
    // 持ち越されないことを、中身を覗かずに確かめるための入口。

    /// テスト用。 開いているプロジェクトの写しの量。
    ///
    /// 返すのは（波形の段の数、集めた F0 系列の数、探索下限が決まっているか）。
    #[cfg(any(test, feature = "test-hooks"))]
    pub fn test_project_caches(&self) -> Result<(usize, usize, bool)> {
        let open = self.opened()?;
        let c = &open.caches;
        Ok((
            open.runtime.cached_waveforms()?,
            c.observed_f0.len(),
            c.f0_floor.is_some(),
        ))
    }

    /// テスト用。 話者音域の写しを埋める。 本番は `derive_take` が溜める。
    #[cfg(any(test, feature = "test-hooks"))]
    pub fn test_observe_f0(&mut self, series: Vec<f64>, floor: f64) -> Result<()> {
        let c = &mut self.opened_mut()?.caches;
        c.observed_f0.push(series);
        c.f0_floor = Some(floor);
        Ok(())
    }

    /// テスト用。 開いている収録セッションの識別子（0 は未開始）。
    #[cfg(any(test, feature = "test-hooks"))]
    pub fn test_session_id(&self) -> Result<i32> {
        Ok(self.opened()?.session_id)
    }

    /// テスト用。 いまの `Device` 状態（`tests/device_loss.rs`）。
    #[cfg(any(test, feature = "test-hooks"))]
    #[must_use]
    pub fn test_device_state(&self) -> &'static str {
        match self.session.device() {
            Device::NotSelected => "not_selected",
            Device::Selected => "selected",
            Device::Lost => "lost",
        }
    }
}
