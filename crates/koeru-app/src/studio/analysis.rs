//! テイクを確定したあとの解析と派生物。`JobRuntime` への出し入れ、音域、素材の指紋。

use std::path::PathBuf;
use std::sync::Arc;

use koeru_audio::wav::MASTER_RATE_HZ;
use koeru_core::analysis::{TakeAnalysis, TakeMetrics};
use koeru_core::fingerprint::Digest;
use koeru_core::frq;
use koeru_failure::Outcome;
// 背後の仕事（`DEC-BB77KC`）。 `Receipt` は台帳の受領証（`koeru_core::db::Receipt`）が
// 名乗っているので、仕事の受領証は `jobs::Receipt` と書く。
use koeru_runtime::jobs::{
    self, ComputeError, JobKind, JobSpec, JobTarget, OverflowPolicy, Priority, PublishError,
};
use koeru_synth::f0;

use super::{DerivedTake, Studio, TakePitch, Unfinished, unknown_take};
use crate::error::{AppError, Result};
use crate::take_analysis::{
    self, ANALYSIS_DEADLINE, Measured, RowReads, Setup, Step, TakeAnalysisInput,
    TakeAnalysisOutput, TakeFacts,
};

impl Studio {
    /// 確定したマスターの内容の指紋を、台帳へ1度だけ記録する（`DEC-TTHX27`）。
    ///
    /// ファイルは確定のあとに読む。 台帳の行と同じトランザクションには入れられない。
    /// **落ちても録音は確定している**ので、失敗は返さず記録だけ残す——空のまま残った指紋は、
    /// 要るときに [`Self::master_digest`] が計算して置く。
    pub(super) fn seal_master_digest(&mut self, take_id: i32) {
        let rel_path = self
            .writer()
            .and_then(|mut w| w.take(take_id).map_err(AppError::from))
            .and_then(|t| t.ok_or_else(unknown_take))
            .map(|t| t.rel_path);
        let sealed = rel_path.and_then(|rel| self.master_digest(take_id, &rel));
        if let Err(e) = sealed {
            e.with_outcome(koeru_failure::Outcome::Committed)
                .record("capture.master_digest");
        }
    }

    /// 録ったときの事実（計測値・欠落・遡れた長さ）を、解析を待たずに台帳へ置く。
    ///
    /// **解析が取り消されるか落ちると、どこにも残らなかった。** 計測を置くのは解析の途中の
    /// 工程（[`Step::Measured`]）だけだった。 前後の無音は境界が要るので、ここでは 0。
    /// 揃えられれば、解析が測り直した値で置き換える。
    ///
    /// 落ちても録音は確定しているので、失敗は返さず記録だけ残す。 画面へ返すのは
    /// 解析の側の失敗で、ここの失敗では置き換えない。
    fn record_take_facts(&mut self, take_id: i32, samples: &[f32], facts: &TakeFacts) {
        let metrics = TakeMetrics::measure(samples, MASTER_RATE_HZ, None, None);
        if let Err(e) = self.put_measured(take_id, &facts.measured(metrics)) {
            e.with_outcome(Outcome::Committed).record("capture.facts");
        }
    }

    /// テイクの派生物を作る。 確定のときの事実を置いてから、入力を集め、`JobRuntime` で計算し、
    /// 受理して置く。
    ///
    /// 失敗を返さない（テイクは確定している）。 落ちた工程の失敗は [`DerivedTake::failure`]
    /// に入れ、画面へ返す値（波形の要約・計測）は、手元の標本から作れるぶんを必ず返す。
    pub(super) fn derive_take(
        &mut self,
        take_id: i32,
        row_id: &str,
        finished: crate::pump::Finished,
        facts: TakeFacts,
    ) -> DerivedTake {
        self.record_take_facts(take_id, &finished.samples, &facts);
        let discontinuities = facts.counts.discontinuities;
        let input = self.collect_take_analysis(take_id, row_id, finished, facts);
        let mut derived = self.analyze_through_jobs(input);
        // 録れた綴りを、もう片方の出どころで二度読ませない（`DEC-V4M7BS`）。
        // 原音設定を作れなくても、解析が取り消されても、録れてはいる。 解析の受理とは
        // 別に、確定した事実から導く。
        let reconciled = if discontinuities == 0 {
            self.reconcile_other_origin(row_id)
        } else {
            Ok(())
        };
        // 落ちた工程の失敗が先。 組み直しの失敗はその次（以前と同じ並び）。
        derived.failure = derived.failure.take().or_else(|| reconciled.err());
        derived
    }

    /// 解析を `JobRuntime` に積み、結果を待って、受理する（`DEC-BB77KC`）。
    ///
    /// テイクの確定の応答は当面、解析を待つ（T09 / T12 で待たない形を決める）。 待つ間も
    /// 状態ロックは握ったまま——ほかの操作は待たされる。 以前の同期の解析と同じ。
    ///
    /// 保存済みのテイクの解析は、上限に当たっても失敗にしない（`OverflowPolicy::Defer`）。
    /// 期限を過ぎたら失敗として返し、自動でやり直さない。
    ///
    /// **失敗は、テイクを取り消さない。** 取り消し・期限切れ・公開の拒否・上限は、
    /// `DerivedTake::failure` に `jobs.*` の code で載り、`TakeResult::followup` に
    /// 確定済みとして出る。 解析の値は無いので、画面へ返す値は手元の標本から作る。
    fn analyze_through_jobs(&mut self, input: TakeAnalysisInput) -> DerivedTake {
        let (take_id, row_id) = (input.take_id, input.row_id.clone());
        // 計算の値が無いときの、画面へ返す値の元。 持ち出すのは持ち手だけ。
        let samples = Arc::clone(&input.samples);
        let rate = input.rate;
        let degraded = move |failure: AppError| DerivedTake::from_samples(&samples, rate, failure);

        let lease = match self.opened() {
            Ok(open) => open.lease,
            Err(e) => return degraded(e),
        };
        let (based_on, bytes, deadline) = (input.based_on(), input.input_bytes(), self.deadline());
        // 計算の closure が受け取るのは取消の合図だけ。 台帳の書き手も `Studio` も持ち込まない。
        let spec = JobSpec::new(
            lease,
            JobKind::Analysis,
            Priority::PostRecording,
            move |probe| {
                take_analysis::analyze_take(&input, &|| probe.check()).map_err(ComputeError::from)
            },
        )
        .target(JobTarget::Take(take_id))
        .overflow(OverflowPolicy::Defer)
        .input_bytes(bytes)
        .deadline(deadline)
        .based_on(based_on);

        let runtime = Arc::clone(&self.jobs);
        let completed = match runtime.submit(spec).and_then(jobs::JobTicket::wait) {
            Ok(completed) => completed,
            Err(e) => return degraded(AppError::from_failure(e)),
        };

        // 受理の直前に、計算が読んだ入力の今の値を同じ名前で作り直す。 いまは状態ロックを
        // 握ったまま待つので変わらないが、待たない形（T09 / T12）にすると効く。
        let current = self.current_analysis_based_on(take_id, &row_id);
        let receipt = jobs::Receipt::new(u64::try_from(take_id).unwrap_or_default());
        // `admit` の中から `JobRuntime` の API を呼ばない（公開中の取消は公開の終わりを待つ）。
        match runtime.publish(completed, &current, |done| {
            self.admit_take_analysis_job(done, receipt)
        }) {
            Ok(published) => published.value,
            // 公開しなかった。 エンジンの失敗ではない（古い・取り消された・置き換えられた・貸与が閉じた）。
            Err(PublishError::Refused(reason)) => degraded(AppError::from_failure(reason)),
            // 置けたところまでは置いてある。 仕事は `Failed` で、結果は画面へ返す。
            Err(PublishError::Admit(mut unfinished)) => {
                unfinished.derived.failure = Some(unfinished.failure);
                *unfinished.derived
            }
        }
    }

    /// 解析の期限。 試験は短くできる。
    pub(super) fn deadline(&self) -> std::time::Duration {
        #[cfg(any(test, feature = "test-hooks"))]
        if let Some(deadline) = self.test_analysis_deadline {
            return deadline;
        }
        ANALYSIS_DEADLINE
    }

    /// `JobRuntime::publish` の `admit`。 計算の出力を受理して、台帳とファイルへ置く。
    ///
    /// 貸与が生きているかの最終確認は、まず `ProjectRuntime::writer` が担う
    /// （`RuntimeError::LeaseExpired`）。 通ったら [`Self::admit_take_analysis`] が置く。
    ///
    /// **仕事の状態は、置けたかで決める。** 全部置けたら `Succeeded`（受領証はテイクの ID）。
    /// 途中の工程が落ちたら `Failed`——失敗の code と分類は落ちた工程のもの。 確定の状態は、
    /// 置きはじめる前なら「確定していない」、置きはじめていれば「分からない」。 工程は
    /// 1つずつ確定するので一部だけ残りうるが、契約の `CommitState` は一部を言えない。
    /// 画面へ返す `followup` は確定済みで出す。
    ///
    /// 文は、仕事に載せる前に [`AppError::after_take`] で言い直す。 仕事の記録から読む画面も
    /// 「保存はできています」に続けて出すので、`followup` と同じ文にする。
    fn admit_take_analysis_job(
        &mut self,
        done: jobs::Completed<TakeAnalysisOutput>,
        receipt: jobs::Receipt,
    ) -> std::result::Result<(DerivedTake, jobs::Receipt), Unfinished> {
        let alive = self.opened().and_then(|open| {
            open.runtime
                .writer(done.lease())
                .map(drop)
                .map_err(AppError::from)
        });
        let output = done.into_value();
        if let Err(failure) = alive {
            return Err(Unfinished {
                derived: Box::new(DerivedTake::unplaced(&output)),
                failure: failure.after_take(),
                outcome: Outcome::NotCommitted,
            });
        }
        let outcome = if output.steps.is_empty() {
            Outcome::NotCommitted
        } else {
            Outcome::Unknown
        };
        let mut derived = self.admit_take_analysis(output);
        match derived.failure.take() {
            None => Ok((derived, receipt)),
            Some(failure) => Err(Unfinished {
                derived: Box::new(derived),
                failure: failure.after_take(),
                outcome,
            }),
        }
    }

    /// 受理の直前の、計算が読んだ入力の今の値（[`take_analysis::analysis_based_on`]）。
    pub(super) fn current_analysis_based_on(
        &mut self,
        take_id: i32,
        row_id: &str,
    ) -> jobs::BasedOn {
        let (purpose, floor) = self.f0_conditions();
        let row = self.read_row(row_id);
        take_analysis::analysis_based_on(take_id, purpose, floor, &row)
    }

    /// F0 の条件。 音域を集めた数から決める（`REQ-KVA8A7`）。
    ///
    /// 音域は開いているプロジェクトのもの（`ProjectCaches`）。 開いていなければ
    /// 溜めるものが無いので、初めのテイクと同じ DIO の条件で推定する。
    pub(super) fn f0_conditions(&self) -> (f0::Purpose, Option<f64>) {
        let (observed, floor) = self.open.as_ref().map_or((0, None), |o| {
            (o.caches.observed_f0.len(), o.caches.f0_floor)
        });
        let purpose = if observed >= f0::RANGE_SAMPLE_TAKES {
            f0::Purpose::Distribution
        } else {
            f0::Purpose::Preview
        };
        (purpose, floor)
    }

    /// 入力を集める。 台帳から読むだけで、何も書かない。
    ///
    /// 読めなかったものは失敗ごと入力に持つ（[`take_analysis`] の冒頭）。 計算は
    /// その読みを要る段に着いたときに出力へ移す。
    pub(super) fn collect_take_analysis(
        &mut self,
        take_id: i32,
        row_id: &str,
        finished: crate::pump::Finished,
        facts: TakeFacts,
    ) -> TakeAnalysisInput {
        let (purpose, floor) = self.f0_conditions();
        TakeAnalysisInput {
            take_id,
            row_id: row_id.to_owned(),
            wav_path: finished.path,
            // 複写しない。 持ち出すのは持ち手だけ。
            samples: Arc::new(finished.samples),
            rate: MASTER_RATE_HZ,
            f0_purpose: purpose,
            f0_floor: floor,
            facts,
            row: self.read_row(row_id),
            aligner: self.aligner.clone(),
        }
    }

    /// 行についての事実を台帳から読む。 読みの失敗は値で持つ。
    ///
    /// どれも、テイクの解析値・計測・境界の書き込みに左右されない（持ち主にも集団にも
    /// 効かない）。 だから以前のように書き込みのあいだではなく、計算の前にまとめて読める。
    pub(super) fn read_row(&mut self, row_id: &str) -> RowReads {
        let setup = self.current_preset().and_then(|preset| {
            Ok(Setup {
                method: preset.method,
                set: preset.set,
                rules: self.current_rules()?,
            })
        });
        let kana = self
            .writer()
            .and_then(|mut w| w.units_of(row_id).map_err(AppError::from));
        let line = match &setup {
            Ok(s) => self
                .writer()
                .and_then(|mut w| w.row_units_of(row_id, s.set).map_err(AppError::from)),
            Err(e) => Err(e.clone()),
        };
        let populations = self.populations();
        let tone = self
            .writer()
            .and_then(|mut w| Ok(w.row_tones()?.get(row_id).copied().unwrap_or_default()));
        let owned = self
            .writer()
            .and_then(|mut w| w.owned_aliases_of_row(row_id).map_err(AppError::from));
        RowReads {
            setup,
            kana,
            line,
            populations,
            tone,
            owned,
        }
    }

    /// 計算の出力を受理して、台帳とファイルへ置く。 解析・`.frq`・計測・境界・oto・確認キュー。
    ///
    /// 失敗を返さない。 最初に落ちた工程の失敗を [`DerivedTake::failure`] に入れ、
    /// そこまでに置けたものを返す。 計測と波形の要約は台帳に置けなくても画面へ返す
    /// ——測るのは手元の標本だけで済む。
    ///
    /// もう片方の出どころの組み直し（`reconcile_other_origin`）はここに含めない。 解析が
    /// 取り消されても、確定した事実から導けるので、[`Self::derive_take`] が別に呼ぶ。
    pub(super) fn admit_take_analysis(&mut self, output: TakeAnalysisOutput) -> DerivedTake {
        let TakeAnalysisOutput {
            take_id,
            wav_path,
            f0,
            analysis,
            measured,
            steps,
            failure,
        } = output;

        self.note_f0_range(f0);

        let mut out = DerivedTake::unplaced_from(&analysis, measured);
        out.failure = self
            .place_steps(take_id, &wav_path, &analysis, steps, &mut out)
            // 計算が途中で落ちていたら、置けた分の次がその失敗。
            .and_then(|()| failure.map_or(Ok(()), Err))
            .err();
        out
    }

    /// 音域を溜めて、集まったら下限を引き上げる（`REQ-KVA8A7`）。
    ///
    /// このテイクの推定は更新前の値で済んでいる。 変わるのは次のテイクの条件だけ。
    fn note_f0_range(&mut self, f0: Vec<f64>) {
        if let Some(open) = self.open.as_mut() {
            let caches = &mut open.caches;
            caches.observed_f0.push(f0);
            if caches.f0_floor.is_none()
                && let Some(floor) = f0::tighten_floor(&caches.observed_f0)
            {
                tracing::info!(floor_hz = floor, "話者音域から探索の下限を上げた");
                caches.f0_floor = Some(floor);
            }
        }
    }

    /// [`Self::admit_take_analysis`] のうち、台帳とファイルへ置く工程。
    /// 上から順に置き、最初に落ちた工程で止まる。 作れた順に `out` を埋める。
    fn place_steps(
        &mut self,
        take_id: i32,
        wav_path: &std::path::Path,
        analysis: &TakeAnalysis,
        steps: Vec<Step>,
        out: &mut DerivedTake,
    ) -> Result<()> {
        for step in steps {
            match step {
                Step::Analysis => {
                    self.writer()?.put_analysis(take_id, analysis)?;
                    frq::write(&analysis.frq, &frq::frq_path(wav_path)?)?;
                }
                Step::AlignmentFailed(e) => {
                    e.with_outcome(koeru_failure::Outcome::Committed)
                        .record("take.align");
                }
                Step::Measured(m) => {
                    self.put_measured(take_id, &m)?;
                    out.metrics = m.metrics;
                }
                Step::Boundaries(saved) => {
                    self.writer()?.put_boundaries(take_id, &saved)?;
                }
                Step::Entries(e) => {
                    let e = *e;
                    for row in &e.rows {
                        self.writer()?.put_oto(
                            take_id,
                            &row.alias,
                            &row.oto,
                            row.score,
                            Some(&row.parts),
                            false,
                        )?;
                        self.writer()?
                            .set_branch_mismatch(take_id, &row.alias, row.mismatch)?;
                    }
                    self.writer()?.put_fingerprint(take_id, &e.fingerprint)?;
                    out.oto = e.first.map(|(oto, _)| oto);
                    out.confidence = e.first.map(|(_, score)| score);
                }
                Step::Enqueue => self.enqueue_take(take_id)?,
            }
        }
        Ok(())
    }

    fn put_measured(&mut self, take_id: i32, m: &Measured) -> Result<()> {
        self.writer()?.put_metrics(
            take_id,
            &m.metrics,
            m.counts,
            m.preroll_frames,
            m.guide_offset,
        )?;
        Ok(self.writer()?.put_take_gaps(take_id, &m.gaps)?)
    }

    /// テイクの WAV の指紋の印（`DEC-TTHX27`）。 開いていなければ空（読んだ標本が無いので、
    /// 突き合わせは別の入力が断る）。 読めなかったことも入力の一部で、読めた印とは別になる。
    pub(super) fn master_stamp(&mut self, take_id: i32, rel_path: &str) -> String {
        if self.open.is_none() {
            return String::new();
        }
        match self.master_digest(take_id, rel_path) {
            Ok(digest) => digest.to_hex(),
            Err(e) => format!("unreadable:{}", e.code),
        }
    }

    /// マスターの内容の指紋。 台帳に記録してあればそれを返し、無ければ（この列を足す前に録った
    /// テイク、確定の直後に落ちたテイク）ファイルから計算して記録する（`DEC-TTHX27`）。
    ///
    /// 記録したあとはファイルを読み直さない。 マスターは確定したら変えない
    /// （`REQ-TZ67WK`）ので、台帳の値を信じる。 ファイルが後から変わっていても気づかない——
    /// それを見るのは、マスターと台帳の整合を確かめる側（T04 の manifest）。
    pub(super) fn master_digest(&mut self, take_id: i32, rel_path: &str) -> Result<Digest> {
        if let Some(digest) = self.writer()?.master_digest_of(take_id)? {
            return Ok(digest);
        }
        let path = self.opened()?.dir().root().join(rel_path);
        let digest = koeru_core::master::digest_file(&path)?;
        Ok(self.writer()?.record_master_digest(take_id, &digest)?)
    }

    /// 素材（採用テイクの WAV）の内容の指紋。 試唱の合成結果の鍵に混ぜる（`REQ-0QA9JC`）。
    ///
    /// パスと更新時刻を混ぜない。 同じ中身が別の場所にあれば同じ鍵、同じ場所で中身が変われば
    /// 別の鍵になる。 **以前は場所・大きさ・更新時刻から作っていた**ので、中身が変わっても
    /// 大きさと時刻が同じなら鍵が動かず、古い合成結果が鳴った。
    ///
    /// プロジェクトの外か、台帳に無い場所のファイルは、中身から直接計算する。
    pub(super) fn material_digest(&mut self, path: Option<&PathBuf>) -> Result<Option<Digest>> {
        let Some(path) = path else { return Ok(None) };
        let root = self.opened()?.dir().root().to_path_buf();
        let rel = path
            .strip_prefix(&root)
            .ok()
            .map(|r| r.to_string_lossy().into_owned());
        let take_id = match &rel {
            Some(rel) => self.writer()?.master_digest_at(rel)?.map(|(id, _)| id),
            None => None,
        };
        match (take_id, rel) {
            (Some(take_id), Some(rel)) => self.master_digest(take_id, &rel).map(Some),
            _ => Ok(Some(koeru_core::master::digest_file(path)?)),
        }
    }

    /// 確定のあとの解析が出した音高の記録（`REQ-BZ2WHV`）。
    ///
    /// 周波数表と同じ系列を、テイクの全長で返す。 切り出さない（`DEC-5RXFBS`）。
    /// 解析がまだ置いていなければ `None`——保留・失敗・取消のどれでも同じで、
    /// どれなのかは解析の状態が持つ。 録っている途中には読まない（`DEC-RM0QCP`）。
    ///
    /// # Errors
    ///
    /// プロジェクトを開いていない、そのテイクが無い、台帳を読めない。
    #[tracing::instrument(skip(self))]
    pub fn take_pitch(&mut self, take_id: i32) -> Result<Option<TakePitch>> {
        let mut w = self.writer()?;
        if w.take(take_id)?.is_none() {
            return Err(unknown_take());
        }
        Ok(w.analysis_of(take_id)?.map(|a| TakePitch {
            hop: a.hop_size(),
            f0: a.frq.f0,
        }))
    }
}
