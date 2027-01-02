//! 収録。残量の見積もり、録る順、ガイドと音高の提示、テイクの開始と確定、採用と名前。

use std::path::{Path, PathBuf};
use std::sync::Arc;

use koeru_audio::backend::current as mac;
use koeru_audio::wav::MASTER_RATE_HZ;
use koeru_core::db::{CaptureId, OperationId};
use koeru_core::guide::{self, GuideSpec, GuideTempo};
use koeru_failure::Class;
use koeru_model::id::SubbankId;
use koeru_runtime::recording::{self, Finished, Setup, SpaceEstimate, TakePort, Written};
use koeru_runtime::time::now_rfc3339;

use super::{ActiveCapture, Finish, GuideTempoChange, Studio, TakeResult, no_stream};
use crate::capture_lease::{TakeGaps, TakeGuard};
use crate::error::{AppError, Result};
use crate::pump::PREROLL_MS;
use crate::storage;
use crate::take_analysis::TakeFacts;

impl Studio {
    /// 残り全部を録り切れるかを見積もる（`OBL-ZD1SGQ`, `REQ-GF2NTS`）。
    ///
    /// 判定は状態機械が一度だけ行い、選ばせない。
    #[tracing::instrument(skip(self))]
    pub fn estimate_space(&mut self) -> Result<SpaceEstimate> {
        let open = self.opened()?;
        let available = self.available_bytes(open.dir().root());
        let estimate = SpaceEstimate::of(open.writer()?.remaining_rows()?, available);
        self.session
            .estimate_space(estimate.required_bytes, available.unwrap_or(u64::MAX))?;
        Ok(estimate)
    }

    fn available_bytes(&self, root: &Path) -> Option<u64> {
        #[cfg(any(test, feature = "test-hooks"))]
        if self.test_available_bytes.is_some() {
            return self.test_available_bytes;
        }
        storage::available_bytes(root)
    }

    /// 音高を鳴らす（`REQ-XED0WY` の音高提示）。
    ///
    /// 回り込みが確かめられていなければ鳴らさない（`REQ-6BHMK8`）。
    /// 鳴らしたものが全テイクに混じる。
    #[tracing::instrument(skip(self))]
    pub fn play_pitch(&mut self, midi: i32) -> Result<()> {
        match self.leak {
            None => {
                // 収録セッションの前提と同じ（`INV-05B33B`）。 code を2つ名乗らない。
                return Err(AppError::from(koeru_audio::SessionError::LeakNotChecked)
                    .saying("先に回り込みを確かめてほしい"));
            }
            Some(l) if l.leaking => {
                return Err(AppError::new(
                    "recording.guide_leaks",
                    Class::Rejected,
                    "ガイドが録音へ回り込むので鳴らさない",
                ));
            }
            Some(_) => {}
        }
        self.require_stream()?;
        let rate = MASTER_RATE_HZ;
        let pcm = guide::render(&GuideSpec::pitch_reference(), midi, rate);
        // 先に止める。 単一の出力枠を取り合う（`DEC-7E2BE7`）ので、
        // 曲の試唱が鳴っていればここで止まる。
        self.output.stop();
        let ms = crate::playback_lease::clip_ms(pcm.len(), rate);
        self.output.set_clip(mac::play(pcm, rate)?, ms);
        Ok(())
    }

    /// いま録るべき行の収録を始める。
    ///
    /// 押した瞬間より前へ遡って書きはじめる（`REQ-GDEXJ3`）。
    /// 人は「録音」を押してから息を吸わない。指示の時点から書くと語頭が欠ける。
    #[tracing::instrument(skip(self))]
    pub fn start_take(&mut self) -> Result<String> {
        self.start_take_in(None)
    }

    /// 枠を指して、その枠で次に録る行の収録を始める（`DEC-SN979J`）。 `None` なら
    /// 全部の枠を通した録る順の先頭から（[`Studio::start_take`]）。
    ///
    /// # Errors
    ///
    /// その枠に録る行がもう無い、収録を始められない。
    #[tracing::instrument(skip(self, subbank))]
    pub fn start_take_in(&mut self, subbank: Option<SubbankId>) -> Result<String> {
        // 録るのは提示順の先頭（`REQ-H7KYYF`）。 **正準順で引いていた**
        // ——曲バンク優先を選んでも、録り始めるのは常に ordinal の最小だった。
        let row_id = self
            .next_row_in(subbank)?
            .ok_or_else(|| {
                AppError::new(
                    "app.nothing_to_record",
                    Class::Rejected,
                    "録るべき行がもう無い",
                )
            })?
            .0;
        self.start_take_for(&row_id)
    }

    /// 次に録る行を、提示順の先頭から引く（`REQ-H7KYYF`, `REQ-VCSD03`）。
    ///
    /// `REQ-H7KYYF` は「変わるのは『次に何を録るか』の並びだけ」と定めている。
    /// **一覧の並び替えだけに使っていた。** 次のフレーズの札も録音の開始も
    /// 台帳の正準順（`Ledger::next_row`）で引いていたので、モードを
    /// 切り替えても録る順は動かなかった。
    pub(super) fn next_presented_row(&mut self) -> Result<Option<(String, String)>> {
        self.next_row_in(None)
    }

    /// 枠の中で次に録る行（`REQ-H7KYYF`, `DEC-SN979J`）。 `None` なら全部の枠から。
    ///
    /// 提示順の先頭で、空なら枠の正準順へ落ちる。 画面が「次の行」に出す
    /// [`Studio::recording_order_in`] の先頭と同じ行を返す。
    ///
    /// # Errors
    ///
    /// プロジェクトを開いていない、台帳を読めない。
    pub fn next_row_in(&mut self, subbank: Option<SubbankId>) -> Result<Option<(String, String)>> {
        let setup = self.setup()?;
        let ledger = &mut *self.writer()?;
        let order = recording::settle_order(ledger, &setup)?;
        Ok(recording::next_row(ledger, &order, subbank)?)
    }

    /// 録る順と残りの計算が要る、いま開いている音源の作り方。
    fn setup(&mut self) -> Result<Setup> {
        Ok(Setup {
            preset: self.current_preset()?,
            rules: self.current_rules()?,
        })
    }

    /// 全部の行と、そのテイク（`REQ-TZ67WK`, `REQ-XZ0PTZ`）。
    ///
    /// 録り直しの一覧。 採用を戻すのにも使う。
    ///
    /// # Errors
    ///
    /// プロジェクトを開いていない、台帳を読めない。
    #[tracing::instrument(skip(self))]
    pub fn rows_with_takes(&mut self) -> Result<Vec<koeru_core::db::RowTakes>> {
        Ok(self.writer()?.rows_with_takes()?)
    }

    /// 対象音高の基準音を鳴らす（`REQ-RBX08S`）。
    ///
    /// > フレーズの収録開始前に対象音高の基準音を必ず鳴らす
    /// > （既定 1000 ms、正弦波またはガイド音源の該当音階ファイル）
    ///
    /// 回り込みが分かっているときは鳴らさない（`REQ-6BHMK8`）。 スピーカから
    /// 出すと、そのままマイクへ入って収録に混ざる。
    ///
    /// # Errors
    ///
    /// 出力を開けないとき。**鳴らせないことは収録を止める理由にしない**——
    /// 記録して進む。
    #[tracing::instrument(skip(self))]
    pub fn play_tone_reference(&mut self, midi: i32) -> Result<()> {
        if Self::output_kind().definitely_speakers() || self.leak.is_some_and(|l| l.leaking) {
            tracing::info!(midi, "回り込むので基準音を鳴らさない");
            return Ok(());
        }
        let spec = koeru_core::guide::GuideSpec::tone_reference();
        let pcm = koeru_core::guide::render(&spec, midi, MASTER_RATE_HZ);
        self.output.stop();
        let ms = crate::playback_lease::clip_ms(pcm.len(), MASTER_RATE_HZ);
        self.output.set_clip(mac::play(pcm, MASTER_RATE_HZ)?, ms);
        Ok(())
    }

    /// いまの録る順と、その並び（`REQ-H7KYYF`）。
    ///
    /// 台帳は書き換えない。 返すのは「次に何を録るか」の並びだけで、
    /// 録音リストの正準順も行集合も動かない。
    ///
    /// 曲バンクが空か、全曲が完全になったら被覆効率へ移る。 ただし本人が
    /// 明示的に選んでいれば動かさない（`REQ-H7KYYF` の (b)）。
    ///
    /// # Errors
    ///
    /// プロジェクトを開いていない、台帳を読めない。
    #[tracing::instrument(skip(self))]
    pub fn recording_order(&mut self) -> Result<(koeru_core::order::Mode, Vec<String>)> {
        self.recording_order_in(None)
    }

    /// 枠の中の録る順（`REQ-H7KYYF`, `DEC-SN979J`）。 `None` なら全部の枠を通した順。
    ///
    /// # Errors
    ///
    /// プロジェクトを開いていない、台帳を読めない。
    #[tracing::instrument(skip(self, subbank))]
    pub fn recording_order_in(
        &mut self,
        subbank: Option<SubbankId>,
    ) -> Result<(koeru_core::order::Mode, Vec<String>)> {
        let setup = self.setup()?;
        let order = recording::settle_order(&mut *self.writer()?, &setup)?;
        let rows = order.rows(subbank).map(str::to_owned).collect();
        Ok((order.mode, rows))
    }

    /// 録る順を本人の操作で切り替える（`REQ-H7KYYF` の (b)）。
    ///
    /// 可逆。 被覆効率から曲バンク優先へも戻せる。
    ///
    /// # Errors
    ///
    /// プロジェクトを開いていない、台帳を書けない。
    #[tracing::instrument(skip(self), fields(mode = mode.as_str()))]
    pub fn set_recording_order(&mut self, mode: koeru_core::order::Mode) -> Result<()> {
        Ok(self.writer()?.set_recording_order(mode, true)?)
    }

    /// ガイドのテンポ（`REQ-XED0WY`、`DEC-0XVAY6`）。 本人が変えていなければ既定。
    ///
    /// # Errors
    ///
    /// プロジェクトを開いていない、台帳を読めない。
    #[tracing::instrument(skip(self))]
    pub fn guide_tempo(&self) -> Result<GuideTempo> {
        Ok(self.writer()?.guide_tempo()?)
    }

    /// ガイドのテンポを変える（`DEC-0XVAY6`）。 録ったテイクは変えない。
    ///
    /// 収録セッションを始めていれば切って始め直す（`REQ-RJ3JMN`）。 テイクは属する
    /// セッションのテンポで録られたことになるので、1つのセッションの中でテンポを変えない。
    /// 録っている途中は変えない——そのテイクは録り始めたセッションに属する。
    ///
    /// # Errors
    ///
    /// プロジェクトを開いていない、台帳を書けない。
    #[tracing::instrument(skip(self, tempo))]
    pub fn set_guide_tempo(&mut self, tempo: GuideTempo) -> Result<GuideTempoChange> {
        if self.recording.is_some() {
            return Ok(GuideTempoChange::Recording);
        }
        let open = self.opened_mut()?;
        let session = (open.session_id != 0).then_some(open.session_id);
        let started = open
            .writer()?
            .set_guide_tempo(tempo, session, &now_rfc3339())?;
        if let Some(started) = started {
            open.session_id = started;
        }
        Ok(GuideTempoChange::Set(tempo))
    }

    /// 1フレーズぶんのガイド。 テンポは台帳にある本人の値（`REQ-XED0WY`）。
    ///
    /// # Errors
    ///
    /// プロジェクトを開いていない、台帳を読めない。
    pub fn phrase_guide(&self, moras: u32) -> Result<GuideSpec> {
        Ok(GuideSpec::phrase(self.guide_tempo()?, moras))
    }

    /// 採用テイクを切り替える（`REQ-XZ0PTZ`）。
    ///
    /// カバレッジは変わらない。 行が生む単位は行が持っていて、テイクに依らない。
    /// 変わるのは原音設定の値だけ。だから再アライメントも要らない——
    /// oto はテイクごとに導出済みで、切り替えれば付いてくる。
    ///
    /// # Errors
    ///
    /// プロジェクトを開いていない、その行にそのテイクが無い。
    #[tracing::instrument(skip(self))]
    pub fn adopt_take(&mut self, row_id: &str, take_id: i32) -> Result<()> {
        self.writer()?.adopt_take(row_id, take_id)?;
        // 書き出したあとに採用を動かしたなら、次の書き出しへ進める。
        self.start_new_export_generation()?;
        self.follow_adoption()
    }

    /// 採用が動いたあとに、台帳の外の写しを揃える。
    pub(super) fn follow_adoption(&mut self) -> Result<()> {
        // 書き出しに出るエントリが変わったので、キューを組み直す。
        //
        // **忘れると、確認も編集も書き出しも、採用していない世代の行へ向く。**
        // `review_takes` は採用したテイクを指しているので、切り替えたあとも
        // 古い世代を握ったままになる。組み直すと、その世代が自分で持っている
        // 状態と固定が載る——世代ごとに別の人の手が入っていることがある。
        self.refresh_review()?;
        // 試唱のキャッシュは消さなくてよい。 鍵に素材の内容ハッシュが
        // 入っているので、テイクが変われば別の鍵になり、古い結果は使われない。
        self.prerender_songs();
        Ok(())
    }

    /// 行を指定して録る。録り直しの入口（`REQ-TZ67WK`, `REQ-XZ0PTZ`, `REQ-1ZH3EF`）。
    ///
    /// 既存のテイクを消さない。 世代を1つ足して積み、
    /// `finish_take` が採用を新しい方へ切り替える。過去のテイクは非採用として残り、
    /// [`Self::adopt_take`] でいつでも戻せる。
    ///
    /// 書く順は [`koeru_runtime::ProjectRuntime::start_take`]。
    ///
    /// # Errors
    ///
    /// 収録中、ストリームが開いていない、その行が無い、残量が足りない、
    /// 落ちたときの予定に印を付けられずに残っている。
    #[tracing::instrument(skip(self))]
    pub fn start_take_for(&mut self, row_id: &str) -> Result<String> {
        let open = self.opened()?;
        let (runtime, lease, session) = (Arc::clone(&open.runtime), open.lease, open.session_id);
        runtime.start_take(&lease, self, session, row_id)?;
        Ok(row_id.to_owned())
    }

    /// 収録を止めて、テイクを確定させる。
    ///
    /// 順序は、ファイル確定 → DB コミット（`DEC-HJJJT1`）。
    /// 逆にすると、ファイルの無い行が DB に残る。
    ///
    /// 取りこぼしがあったテイクは、確定と同じ一手で無効として載せる（`REQ-H70YXC`）。
    /// 採用は動かさないので、同じフレーズがもう一度出てくる。
    ///
    /// 確定のあと、その場で解析と `.frq` と oto の導出まで済ませる
    /// （`REQ-BZ2WHV`, `REQ-NM3H6P`）。 **そこで落ちても失敗を返さない。**
    /// テイクは確定しているので、派生物の失敗は [`TakeResult::followup`] に入れて返す
    /// （`DEC-F4THVT`）。 一度は失敗として返していて、保存済みの録音が
    /// 「録れなかった」と見え、録り直すと同じ行に2本残った。
    ///
    /// 今の画面は操作の識別子を送ってこないので、ここで振る（[`Self::finish_capture`]）。
    ///
    /// # Errors
    ///
    /// 確定の前に落ちたとき。 ファイルの確定より後・台帳より前に落ちたら、
    /// 確定した WAV は孤児として残る（`OBL-1Z8DAG`）。消さない。
    #[tracing::instrument(skip(self))]
    pub fn finish_take(&mut self) -> Result<TakeResult> {
        let capture = self
            .recording
            .as_ref()
            .map(|r| r.capture.clone())
            .ok_or_else(|| AppError::new("app.not_recording", Class::Rejected, "収録していない"))?;
        match self.finish_capture(&OperationId::generate(), &capture)? {
            Finish::Committed { result, .. } => Ok(*result),
            // 振ったばかりの識別子と録音中の予定なので、受領証も孤児も無い。
            Finish::Answered(_) | Finish::RecoveryRequired => Err(AppError::new(
                "app.capture_not_committed",
                Class::Internal,
                "録音を確定できなかった",
            )),
        }
    }

    /// 操作の識別子を付けて、録音を止めてテイクを確定させる（`DEC-NWRM7M`）。
    ///
    /// 同じ識別子の送り直しには、録音がもう止まっていても受領証で答え、テイクを増やさない
    /// （`project-storage.fsl` の `retry_commit`）。 同じ識別子で別の録音を指したら、
    /// 先の受領証を返して何もしない。
    ///
    /// 録音していない予定を指したら、落ちたあとに残った録音なので [`Finish::RecoveryRequired`]。
    /// 確定の途中で失敗したら、予定に場所を見て印を付けてから失敗を返す——孤児になった
    /// WAV は次の検証を待たずに予定と結びつき、次の録音も始められる。
    ///
    /// # Errors
    ///
    /// 予定が無い、確定の前に落ちた（[`Self::finish_take`] と同じ）。
    #[tracing::instrument(skip(self, operation, capture))]
    pub fn finish_capture(
        &mut self,
        operation: &OperationId,
        capture: &CaptureId,
    ) -> Result<Finish> {
        let open = self.opened()?;
        let (runtime, lease) = (Arc::clone(&open.runtime), open.lease);
        let (receipt, row_id, written) =
            match runtime.finish_take(&lease, self, operation, capture)? {
                Finished::Committed {
                    receipt,
                    row_id,
                    written,
                } => (receipt, row_id, written),
                Finished::Answered(answer) => return Ok(Finish::Answered(answer)),
                Finished::RecoveryRequired => return Ok(Finish::RecoveryRequired),
            };
        let take_id = receipt.take_id;
        self.seal_master_digest(take_id);

        // ## ここから先は派生物。落ちてもテイクは確定している
        //
        // 入力を集める → 計算する → 受理して書く、の順。 計算は `JobRuntime` の作業スレッドで
        // 走り、応答は解析を待つ（`DEC-BB77KC`。待たずに応答する形は T09 / T12）。
        let Stopped {
            finished,
            gaps,
            guide_offset,
        } = written.facts;
        let discontinuities = gaps.discontinuities;
        let duration_ms = written.frames as f64 * 1000.0 / f64::from(MASTER_RATE_HZ);
        let preroll_ms = finished.preroll_frames as f64 * 1000.0 / f64::from(MASTER_RATE_HZ);
        let facts = TakeFacts {
            counts: koeru_core::db::TakeGapCounts {
                discontinuities,
                dropped: gaps.dropped,
                render_errors: gaps.render_errors,
                overflowed: gaps.overflowed,
            },
            gaps: gaps.entries.clone(),
            guide_offset,
            preroll_frames: finished.preroll_frames,
            duration_ms,
        };
        let derived = self.derive_take(take_id, &row_id, finished, facts);
        // 記録は画面へ渡すときに1回だけ（`crate::error::AppError` の直列化）。
        // `JobRuntime` が仕事の状態の遷移を記録しているが、それは失敗の記録（`record`）とは別の
        // 行で、ここで重ねて `record` はしない。
        let followup = derived.failure.map(AppError::after_take);

        // ## 背後で前処理を進める（`REQ-A6W13F`, `REQ-2BNB31`）
        //
        // 完了期限は「次の録音項目まで」ではなく「試唱押下まで」。
        // 3時間の収録の途中で、次のフレーズを出すのを待たせない。
        //
        // いま録ったものを含むフレーズを、操作を待たずに合成しておく（`REQ-A6W13F`）。
        // 押されたときには、もう出来ている。
        self.prerender_songs();

        let result = TakeResult {
            take_id,
            row_id,
            duration_ms,
            peak: derived.peak,
            thumbnail: derived.thumbnail,
            oto: derived.oto,
            confidence: derived.confidence,
            discontinuities,
            dropped: gaps.dropped,
            render_errors: gaps.render_errors,
            invalidated: !written.valid,
            metrics: derived.metrics,
            preroll_ms,
            followup,
        };
        Ok(Finish::Committed {
            result: Box::new(result),
            receipt,
        })
    }

    /// テイクに名前を付ける・変える・消す（収録の画面のテイクの切り替え）。
    ///
    /// 前後の空白を除いて空なら消し、画面は既定の表示（何本目か）へ戻る。 長さも字も
    /// 制限しない——曲の題（[`Self::rename_song`]）と同じで、表示のためだけの文字列。
    /// 録音もエントリも触らない。
    ///
    /// 付け直したテイクを返す。 そのテイクが無ければ `None`。
    ///
    /// # Errors
    ///
    /// プロジェクトを開いていない、台帳を書けない。
    #[tracing::instrument(skip(self, label))]
    pub fn rename_take(
        &mut self,
        take_id: i32,
        label: Option<&str>,
    ) -> Result<Option<koeru_core::db::Take>> {
        let label = label.map(str::trim).filter(|l| !l.is_empty());
        Ok(self.writer()?.set_take_label(take_id, label)?)
    }
}

impl Studio {
    /// 始められなかった・書けなくなった録音のあと、状態機械を録音中から戻す。
    ///
    /// 録音中のまま残すと、入力を開き直すまで次を始められない。 呼び出し側の失敗を
    /// そのまま返させるため、ここの失敗は記録だけする。
    fn leave_take(&mut self) {
        if let Err(e) = self.session.finish_take() {
            koeru_failure::record_failure(
                &e,
                koeru_failure::Outcome::NotCommitted,
                "recording.settle",
            );
        }
    }
}

/// 止めた録音から、確定のあとの解析へ渡すもの。
#[derive(Debug)]
pub struct Stopped {
    finished: crate::pump::Finished,
    gaps: TakeGaps,
    guide_offset: Option<i64>,
}

impl TakePort for Studio {
    type Guard = TakeGuard;
    type Facts = Stopped;
    type Error = AppError;

    fn active(&self) -> Option<&ActiveCapture> {
        self.recording.as_ref()
    }

    fn mark(&mut self) -> Result<u64> {
        if self.recording.is_some() {
            return Err(AppError::new(
                "app.already_recording",
                Class::Rejected,
                "すでに収録中",
            ));
        }
        // ストリームが開いていることだけ確かめる。 レートは持ち回さない——
        // マスターは常に 44100 で、変換は pump が1回だけ行う（`REQ-GV2THK`）。
        self.require_stream()?;
        Ok(self.pump().ok_or_else(no_stream)?.position())
    }

    fn play_tone_reference(&mut self, tone: i32) -> Result<()> {
        Self::play_tone_reference(self, tone)
    }

    fn ensure_room(&mut self) -> Result<()> {
        // 引けない環境では止めない。
        let short = self
            .available_bytes(self.opened()?.dir().root())
            .is_some_and(|available| available < recording::required_bytes(1));
        if short {
            // 収録セッションの前提と同じ（`REQ-GF2NTS`）。 code を2つ名乗らない。
            return Err(AppError::from(koeru_audio::SessionError::NotEnoughSpace)
                .saying("保存先の残量が1テイクぶんを割った"));
        }
        // 見積もりはマイクを開いたときのもの。 **そのとき足りなければ、あとで空けても、
        // 開き直すまで断り続けた。** 足りていたなら見積もり直さない。 録り進めた先で残り全部に
        // 足りなくなっても、1テイクぶんがあれば次は録れる（`REQ-GF2NTS`）。
        if !self.session.has_space() {
            self.estimate_space()?;
            if !self.session.has_space() {
                return Err(koeru_audio::SessionError::NotEnoughSpace.into());
            }
        }

        // 遡れる分が足りないことは止める理由にしない。 記録して進む。
        // 収録画面に入った直後は、まだプリロールが溜まりきっていない。
        let held = self.preroll_ms();
        if held < PREROLL_MS {
            tracing::warn!(
                held_ms = held,
                want_ms = PREROLL_MS,
                "プリロールが溜まりきっていない"
            );
        }
        Ok(())
    }

    /// このテイクの基準（`TakeGuard`）を、書きかけを開く直前に取る。 `from` は取り直さない。
    fn begin(&mut self, path: PathBuf, from: u64) -> Result<TakeGuard> {
        let lease = self.lease.as_ref().ok_or_else(no_stream)?;
        self.session.start_take()?;
        let guard = TakeGuard::begin(lease, from);
        if let Err(e) = lease.pump().start_take(path, from) {
            self.leave_take();
            return Err(e.into());
        }
        Ok(guard)
    }

    fn hold(&mut self, active: ActiveCapture) {
        self.recording = Some(active);
    }

    fn ensure_open(&self) -> Result<()> {
        self.lease.as_ref().map(|_| ()).ok_or_else(no_stream)
    }

    fn finalize(&mut self) -> Result<Written<Stopped>> {
        let guard = self.recording.take().map(|a| a.guard).unwrap_or_default();
        let guide_offset = self.guide_offset_at_start.take();
        let lease = self.lease.as_ref().ok_or_else(no_stream)?;

        // 指示のあとも `TAIL_MS` ぶん書く（`REQ-GDEXJ3`）。ここで待つ。
        let finished = match lease.pump().finish_take() {
            Ok(finished) => finished,
            Err(e) => {
                self.leave_take();
                return Err(e.into());
            }
        };
        // このテイクの中で増えたぶんの3つの数と、範囲に入った欠落の位置（`REQ-H70YXC`）。
        let gaps = guard.finish(lease);

        // 無効化は、取りこぼし・不連続・レンダの失敗のどれかが増えたら（人が決めた）。
        let invalidated = gaps.invalidates_take();
        if invalidated {
            tracing::warn!(
                dropped = gaps.dropped,
                discontinuities = gaps.discontinuities,
                render_errors = gaps.render_errors,
                "取りこぼしたテイクを無効として載せる"
            );
        }
        Ok(Written {
            frames: finished.samples.len(),
            valid: !invalidated,
            facts: Stopped {
                finished,
                gaps,
                guide_offset,
            },
        })
    }

    fn settle(&mut self) -> Result<()> {
        Ok(self.session.finish_take()?)
    }

    fn not_committed(e: AppError) -> AppError {
        e.with_outcome(koeru_failure::Outcome::NotCommitted)
    }
}
