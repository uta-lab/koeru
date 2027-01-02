//! 原音設定の確認と編集。確認キュー、5値の固定と推定し直し、検証、`oto.ini`。

use std::collections::{BTreeSet, HashMap};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use koeru_align::review::{EntryState, ReviewError, ReviewMode, Slot};
use koeru_align::{ini, ledger};
use koeru_audio::wav::{self, MASTER_RATE_HZ};
use koeru_core::db::{Ledger, koeru_oto};
use koeru_core::oto::Oto;
use koeru_core::text::TextEncoding;
use koeru_failure::{Class, Failure, Outcome};
use koeru_model::oto::Violation;
use koeru_model::retake::{self, Anchor, Onsets, Pins};
use koeru_runtime::distribution::export::SettingsFile;
use koeru_runtime::host::{self, Applied, Based, HostFailure};
use koeru_runtime::jobs::{
    self, CoalesceKey, ComputeError, JobError, JobKind, JobSpec, JobTarget, OverflowPolicy,
    Priority, PublishError,
};
use koeru_runtime::review::{
    self as runtime_review, EntryChange, EntryTarget, Hosted, Judged, ReviewCause, ReviewOpError,
    Validated,
};

use super::{ReviewItem, ReviewSummary, Studio, review_error, unknown_slot, unknown_take};
use crate::error::{AppError, Result};
use crate::graphql_export::refused;
use crate::graphql_host::failure;
use crate::review::slot_of;
use crate::take_analysis::{self, Populations, ReEstimateInput, Stop, consistency_reading};

/// 書き出す原音設定のファイルの名前。
const OTO_INI: &str = "oto.ini";

/// 推定し直した5値と、固定した値の混ぜ方。 左ブランクが人の値か、いま固定を解いた値のときだけ
/// 結果が違う。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mix {
    /// 相対の数のまま混ぜる（`ReviewQueue::re_estimate`）。 旧いコマンドはこちら。
    Values,
    /// 位置を保って混ぜる（`ReviewQueue::re_estimate_in_place`）。
    Positions,
}

fn op_error(e: ReviewOpError) -> AppError {
    match e {
        ReviewOpError::Refused(e) => review_error(e),
        ReviewOpError::Ledger(e) => e.into(),
    }
}

impl Studio {
    /// 確認キューを台帳から組み直す。
    ///
    /// テイクを確定したときと、採用を切り替えたときに呼ぶ。 どちらも
    /// 「どのテイクのエントリが書き出しに出るか」が変わるので、
    /// キューの中身も変わる。モードは台帳から読み直すので落ちない。
    pub(super) fn refresh_review(&mut self) -> Result<()> {
        let open = self.opened_mut()?;
        let (review, takes) = crate::review::load(&mut *open.writer()?)?;
        open.review = review;
        open.review_takes = takes;
        Ok(())
    }

    /// そのテイクの原音設定を、エイリアスごとに引く（`REQ-N1HMCP`）。
    ///
    /// 音素ごとの集団（`REQ-V4H976`）。1テイクの確定につき1度だけ作る。
    ///
    /// **モーラごとに作り直さない。** 作り直すと、8モーラの行で `adopted_otos` を
    /// 8回引く。集団は行の中で変わらない。
    ///
    /// 集団は同一音素で取る（`REQ-V4H976` (b)）。 単独音では同一エイリアスの
    /// 集団（(a)）が1件しか集まらない——1行1エイリアスで、採用テイクは1つだから。
    ///
    /// 音高は鍵に入れていない。 いまは1音階しか録らないので、
    /// 入れても全部同じ値になる（`REQ-7PAXA8` は多音階で効く）。
    pub(super) fn populations(&mut self) -> Result<Populations> {
        let mut out = Populations::default();
        let here = self.current_preset()?;
        let rules = self.current_rules()?;
        let tones = self.writer()?.row_tones()?;
        // 行ごとに「綴り → 仮名」を1度だけ組む。 エントリは行の数より多い。
        let mut readings: HashMap<String, HashMap<String, &'static str>> = HashMap::new();
        // 先に取り出す。 `for` の式に書くと guard が繰り返しのあいだ生き、本体の `writer()` が
        // 自分自身を待つ。
        let adopted = self.writer()?.adopted_otos()?;
        for e in adopted {
            if !readings.contains_key(&e.row_id) {
                let line = self.writer()?.row_units_of(&e.row_id, here.set)?;
                let map = koeru_core::reclist::row_entries(&rules, here.method, &line)
                    .into_iter()
                    .filter_map(|(a, slot)| Some((a, consistency_reading(slot, &line)?)))
                    .collect();
                readings.insert(e.row_id.clone(), map);
            }
            // CV の枠だけが集団に入る（`consistency_reading`）。
            let Some(kana) = readings.get(&e.row_id).and_then(|m| m.get(&e.alias)) else {
                continue;
            };
            let tone = tones.get(&e.row_id).copied().unwrap_or_default();
            #[allow(
                clippy::cast_precision_loss,
                reason = "収録の長さは 2^53 フレームに届かない"
            )]
            let len_ms = e.frames as f64 * 1000.0 / f64::from(MASTER_RATE_HZ);
            out.push(tone, kana, &e.oto, len_ms);
        }
        Ok(out)
    }

    /// 確定したテイクのエントリを確認キューへ入れる（`OBL-SC0NM9`）。
    ///
    /// 全件キューへ入れる。 確信度に絶対閾値を置かない（`REQ-585TAP` の
    /// 「確信度の閾値は絶対値で固定せず、確認キューの運用で切る」）。
    /// どこまで見るかは合計所要時間の上限が決める（`DEC-KQJG7M`）。
    ///
    /// 固定した値は引き継ぐ（`OBL-Y26XVS`）。 録り直しは新しいテイクの行を作るので、
    /// 引き継がないと、人が直した値が自動の値で上書きされる（`INV-7GK2P2`）。
    ///
    /// 左ブランクは発声の始まりに合わせて写す（`DEC-RQXXA9`）。 揃えられなければ
    /// 絶対位置のまま写し、どちらも確認キューに入る。
    pub(super) fn enqueue_take(&mut self, take_id: i32) -> Result<()> {
        // 録り足したものを書き出せるようにする（`REQ-DVG4ZR`）。
        self.start_new_export_generation()?;
        let aliases: Vec<String> = self
            .writer()?
            .otos_of(take_id)?
            .into_iter()
            .map(|(a, _)| a)
            .collect();
        // キューは（音高, 綴り）で持つ（`crate::review::load`）。 前の世代は
        // 同じ行なので同じ音高。引き方は `load` と揃える——行の音高が引けなければ 0。
        //
        // **素の綴りで引いていた。** 鍵が合わず一度も当たらないので、
        // 録り直すたびに人が直した値が自動の値で上書きされていた（`INV-7GK2P2`）。
        let row_id = self
            .writer()?
            .take(take_id)?
            .map(|t| t.row_id)
            .unwrap_or_default();
        let tone = self
            .writer()?
            .row_tones()?
            .get(&row_id)
            .copied()
            .unwrap_or_default();

        // 発声の始まりはテイクごとに1度だけ引く。 前の世代は綴りごとに別のテイクでありうる。
        let mut onsets_by_take: HashMap<i32, std::collections::BTreeMap<String, f64>> =
            HashMap::new();
        let (mut shifted, mut absolute) = (0_usize, 0_usize);
        for alias in &aliases {
            // 前の世代に固定があったものだけ運ぶ。
            let key = crate::review::EntryKey::new(tone, alias.as_str()).handle();
            let Some((prev, pins, which)) = self
                .opened()?
                .review
                .get(&key)
                .filter(|e| e.pins().iter().any(|p| *p))
                .map(|e| {
                    let which = Pins {
                        offset: e.is_pinned(Slot::Offset),
                        consonant: e.is_pinned(Slot::Consonant),
                        cutoff: e.is_pinned(Slot::Cutoff),
                        preutterance: e.is_pinned(Slot::Preutterance),
                        overlap: e.is_pinned(Slot::Overlap),
                    };
                    (e.oto, e.pins(), which)
                })
            else {
                continue;
            };
            let Some(fresh) = self.writer()?.oto_of(take_id, alias)? else {
                continue;
            };
            let prev_take = self.opened()?.review_takes.get(&key).copied();
            let mut onset_in = |take: Option<i32>| -> Result<Option<f64>> {
                let Some(take) = take else { return Ok(None) };
                if let std::collections::hash_map::Entry::Vacant(slot) = onsets_by_take.entry(take)
                {
                    slot.insert(self.onsets_of_take(take)?);
                }
                Ok(onsets_by_take
                    .get(&take)
                    .and_then(|m| m.get(alias))
                    .copied())
            };
            let onsets = Onsets {
                previous: onset_in(prev_take)?,
                next: onset_in(Some(take_id))?,
            };
            let carried = retake::carry(&prev, &fresh, which, onsets);
            match carried.anchor {
                Anchor::NotPinned => {}
                Anchor::Shifted { .. } => shifted += 1,
                Anchor::Absolute(why) => {
                    absolute += 1;
                    tracing::info!(
                        reason = why.as_str(),
                        "固定した左ブランクを当て直せなかった"
                    );
                }
            }
            // 値と固定を一度に書く。 別々に流すと、固定だけ落ちたときに
            // 「人の値なのに固定が無い」行が残り、次の録音で上書きされる。
            let open = self.opened_mut()?;
            open.writer()?.put_review_entry(
                take_id,
                alias,
                &carried.oto,
                EntryState::InQueue.as_str(),
                pins,
            )?;
        }
        if shifted + absolute > 0 {
            tracing::info!(shifted, absolute, "固定した左ブランクを写した");
        }

        self.refresh_review()
    }

    /// そのテイクで、綴りごとに乗るモーラの発声の始まり（`DEC-RQXXA9`）。
    ///
    /// 境界を残していないテイクなら空。
    pub(super) fn onsets_of_take(
        &mut self,
        take_id: i32,
    ) -> Result<std::collections::BTreeMap<String, f64>> {
        let Some(row_id) = self.writer()?.take(take_id)?.map(|t| t.row_id) else {
            return Ok(std::collections::BTreeMap::new());
        };
        let here = self.current_preset()?;
        let rules = self.current_rules()?;
        let line = self.writer()?.row_units_of(&row_id, here.set)?;
        let entries = koeru_core::reclist::row_entries(&rules, here.method, &line);
        let saved = self.writer()?.boundaries_for_take(take_id)?;
        Ok(retake::onsets(&entries, &saved))
    }

    /// 確認の進み具合（`REQ-585TAP`, `REQ-V30392`）。
    ///
    /// # Errors
    ///
    /// プロジェクトを開いていない。
    pub fn review_summary(&mut self) -> Result<ReviewSummary> {
        let method = self.opened()?.dir().read_manifest()?.method;
        let missing = self.writer()?.adopted_rows_without_oto()?.len();
        let conflicting = self.writer()?.adopted_conflicting_aliases()?.len();
        let s = runtime_review::summarize(&self.opened()?.review, method, missing, conflicting);
        Ok(ReviewSummary {
            mode: s.mode.as_str().to_owned(),
            pending: s.pending,
            blocked: s.blocked,
            estimated_seconds: s.estimated_seconds,
            budget_seconds: s.budget_seconds,
            exceeds_budget: s.exceeds_budget,
            missing: s.missing,
            conflicting: s.conflicting,
            unestimated: s.unestimated,
            may_export: s.may_export,
            allows_skipping: s.allows_skipping,
            reach: s.reach.to_owned(),
            exported: s.exported,
        })
    }

    /// 採用テイクのエントリ全部を、手が届く順に（[`runtime_review::ordered_keys`]）。
    ///
    /// # Errors
    ///
    /// プロジェクトを開いていない、台帳を読めない。
    pub fn review_queue(&mut self) -> Result<Vec<ReviewItem>> {
        // 行 ID はキューが持っていない。 鍵は（音高, 綴り）なので、台帳から引く
        // ——画面は「確認待ちの行」で一覧を絞る（`DEC-M2SG2E`）。
        //
        // **綴りで引いていた。** 多音階では同じ綴りが音高の数だけあるので、
        // 表が1つに潰れ、全部の音高の項目が同じ行を指していた。
        let tones = self.writer()?.row_tones()?;
        let rows: HashMap<String, String> = self
            .writer()?
            .adopted_otos()?
            .into_iter()
            .map(|e| {
                let tone = tones.get(&e.row_id).copied().unwrap_or_default();
                (
                    crate::review::EntryKey::new(tone, e.alias).handle(),
                    e.row_id,
                )
            })
            .collect();
        let q = &self.opened()?.review;
        let item = |key: &str, e: &koeru_align::review::Entry| ReviewItem {
            row_id: rows.get(key).cloned().unwrap_or_default(),
            // 画面に出すのは綴りだけ。 鍵の形は画面の関心事ではない。
            alias: crate::review::EntryKey::parse(key)
                .map_or_else(|| key.to_owned(), |k| k.alias().to_owned()),
            key: key.to_owned(),
            oto: e.oto,
            cause: ReviewCause::of(e).map(|c| c.kind().to_owned()),
            confidence: e.confidence.map_or(0.0, |c| c.score()),
            state: e.state.as_str().to_owned(),
            pinned: e.pins(),
        };

        Ok(runtime_review::ordered_keys(q)
            .into_iter()
            .filter_map(|key| Some(item(key, q.get(key)?)))
            .collect())
    }

    /// 1件ずつ確認して確定させる（`OBL-ACQ1GX`）。
    ///
    /// # Errors
    ///
    /// プロジェクトを開いていない、個別確認モードでない、キューに入っていない。
    // 読みはトレースに載せない（AGENTS.md #3）。鍵は綴りを含む。
    #[tracing::instrument(skip(self, key))]
    pub fn confirm_entry(&mut self, key: &str) -> Result<()> {
        self.change_entry(key, EntryChange::Confirm)
    }

    /// まとめて確認する（`OBL-2D74VR`）。
    ///
    /// # Errors
    ///
    /// プロジェクトを開いていない、まとめて確認モードでない。
    #[tracing::instrument(skip(self))]
    pub fn confirm_all_entries(&mut self) -> Result<usize> {
        self.review_op(runtime_review::confirm_pending)
    }

    /// 個別確認をやめる（`OBL-2D74VR`, `INV-PA4P17`）。
    ///
    /// 通るのは上限を超えているときだけ。
    ///
    /// # Errors
    ///
    /// プロジェクトを開いていない、上限を超えていない、知らないモード。
    // `to` は境界から来た文字列。 固定の語彙のつもりでも、
    // 検査する前にスパンへ載るので通さない。
    #[tracing::instrument(skip(self, to))]
    pub fn switch_review_mode(&mut self, to: &str) -> Result<()> {
        self.opened()?;
        let to = match to {
            "batch" => ReviewMode::Batch,
            "suggest_rerecord" => ReviewMode::SuggestRerecord,
            _ => {
                return Err(AppError::new(
                    "review.unknown_mode",
                    Class::InvalidInput,
                    "知らない確認の進め方",
                ));
            }
        };
        self.review_op(|ledger| runtime_review::switch_mode(ledger, to))
    }

    /// 5値のどれかを人が直す。その値だけを固定する（`OBL-53EWQ2`, `REQ-SPXC84`）。
    ///
    /// # Errors
    ///
    /// プロジェクトを開いていない、知らない値の名前、まだ推定していない。
    #[tracing::instrument(skip(self, key, slot))]
    pub fn edit_oto_value(&mut self, key: &str, slot: &str, value: f64) -> Result<()> {
        let slot = slot_of(slot).ok_or_else(unknown_slot)?;
        let change = EntryChange::SetValue {
            slot,
            value_ms: value,
        };
        self.change_entry(key, change)
    }

    /// 固定を解いて自動へ戻す（`OBL-1KF4J4`）。
    ///
    /// # Errors
    ///
    /// プロジェクトを開いていない、知らない値の名前、固定されていない。
    #[tracing::instrument(skip(self, key, slot))]
    pub fn revert_oto_value(&mut self, key: &str, slot: &str) -> Result<()> {
        let slot = slot_of(slot).ok_or_else(unknown_slot)?;
        self.change_entry(key, EntryChange::Revert { slot })?;
        if let Some(take_id) = self.opened()?.review_takes.get(key).copied() {
            self.back_to_estimate(take_id, Mix::Values);
        }
        Ok(())
    }

    /// 固定を解いたあと、自動の値へ戻す（`ACC-12H7J2`）。
    ///
    /// **解くだけでは戻らない。** `revert_to_auto` は印を外すだけなので、
    /// 人が入れた数はそのまま残り、そのまま書き出される
    /// ——「自動に戻す」を押したのに自動の値にならない。
    ///
    /// 失敗しても解いた事実は残す。 再推定できない理由（WAV が読めない、
    /// アライメントが通らない）は解くことと関係がなく、
    /// 巻き戻すと押した操作が黙って消える。
    fn back_to_estimate(&mut self, take_id: i32, mix: Mix) {
        if let Err(e) = self.re_estimate_mixing(take_id, mix) {
            // 固定を解いたことは確定している。 記録するのは再推定の失敗だけ。
            e.with_outcome(Outcome::Committed)
                .record("review.revert.re_estimate");
        }
    }

    /// そのテイクの oto を作り直す（`OBL-Y26XVS`, `REQ-75FAYQ`）。
    ///
    /// 固定されていない値だけを書き換える（`INV-7GK2P2`）。固定はキューが守る
    /// （`ReviewQueue::re_estimate`）ので、ここは新しい推定を渡すだけ。
    ///
    /// 入力を集める → 計算する → キューと台帳へ受理する、の3段。 同じスレッドで続けて走らせる。
    ///
    /// # Errors
    ///
    /// プロジェクトを開いていない、WAV を読めない、読みを音素へ写せない、
    /// 発声を見つけられない。
    #[tracing::instrument(skip(self))]
    pub fn re_estimate_take(&mut self, take_id: i32) -> Result<()> {
        self.re_estimate_mixing(take_id, Mix::Values)
    }

    fn re_estimate_mixing(&mut self, take_id: i32, mix: Mix) -> Result<()> {
        let input = self.collect_re_estimate(take_id)?;
        let lease = self.opened()?.lease;
        let (row_id, rel_path) = (input.row_id.clone(), input.rel_path.clone());
        let (based_on, bytes) = (input.based_on(), input.input_bytes());

        // 計算の失敗（読みを読めない・揃えられない）は、画面へ返す元の失敗をそのまま返す。
        // 仕事の状態は source と確定の状態を持ち運ばないので、全体は脇の持ち手で運ぶ。
        let failed: Arc<Mutex<Option<AppError>>> = Arc::new(Mutex::new(None));
        let carried = Arc::clone(&failed);
        // 背景の lane に載る（`REQ-2BNB31`）。 同じテイクの再推定は積み重ならない。
        // 期限は解析と同じ仮の値（`Q-6JSSKP`）。
        let spec = JobSpec::new(
            lease,
            JobKind::Analysis,
            Priority::Reestimate,
            move |probe| {
                take_analysis::re_estimate(&input, &|| probe.check()).map_err(|stop| match stop {
                    Stop::Cancelled(cancelled) => ComputeError::from(cancelled),
                    Stop::Failed(e) => {
                        let failed = ComputeError::failed(&e);
                        if let Ok(mut slot) = carried.lock() {
                            *slot = Some(e);
                        }
                        failed
                    }
                })
            },
        )
        .target(JobTarget::Take(take_id))
        .overflow(OverflowPolicy::Coalesce(CoalesceKey::new(format!(
            "re_estimate:{take_id}"
        ))))
        .input_bytes(bytes)
        .deadline(self.deadline())
        .based_on(based_on);

        // 仕事の失敗は、何も書いていない。
        let not_committed = |e: AppError| e.with_outcome(koeru_failure::Outcome::NotCommitted);
        let runtime = Arc::clone(&self.jobs);
        let completed = match runtime.submit(spec).and_then(jobs::JobTicket::wait) {
            Ok(completed) => completed,
            Err(JobError::ComputeFailed(failure)) => {
                let original = failed.lock().ok().and_then(|mut slot| slot.take());
                return Err(original.unwrap_or_else(|| {
                    not_committed(AppError::from_failure(JobError::ComputeFailed(failure)))
                }));
            }
            Err(e) => return Err(not_committed(AppError::from_failure(e))),
        };

        let current = self.current_re_estimate_based_on(take_id, &row_id, &rel_path);
        let receipt = jobs::Receipt::new(u64::try_from(take_id).unwrap_or_default());
        // `admit` の中から `JobRuntime` の API を呼ばない（公開中の取消は公開の終わりを待つ）。
        match runtime.publish(completed, &current, |done| {
            self.admit_re_estimate_job(done, receipt, mix)
        }) {
            Ok(_) => Ok(()),
            Err(PublishError::Refused(reason)) => {
                Err(not_committed(AppError::from_failure(reason)))
            }
            Err(PublishError::Admit(e)) => Err(e),
        }
    }

    /// `JobRuntime::publish` の `admit`。 貸与が生きているかを `ProjectRuntime::writer` で
    /// 確かめてから、キューと台帳へ受理する。
    fn admit_re_estimate_job(
        &mut self,
        done: jobs::Completed<take_analysis::ReEstimation>,
        receipt: jobs::Receipt,
        mix: Mix,
    ) -> Result<((), jobs::Receipt)> {
        self.opened()?.runtime.writer(done.lease()).map(drop)?;
        self.admit_re_estimate(done.into_value(), mix)?;
        Ok(((), receipt))
    }

    /// 受理の直前の、推定し直しが読んだ入力の今の値（[`take_analysis::re_estimate_based_on`]）。
    fn current_re_estimate_based_on(
        &mut self,
        take_id: i32,
        row_id: &str,
        rel_path: &str,
    ) -> jobs::BasedOn {
        let wav = self.master_stamp(take_id, rel_path);
        let row = self.read_row(row_id);
        take_analysis::re_estimate_based_on(take_id, &wav, &row)
    }

    /// 推定し直しの入力を集める。 台帳と WAV を読むだけで、何も書かない。
    fn collect_re_estimate(&mut self, take_id: i32) -> Result<ReEstimateInput> {
        let root = self.opened()?.dir().root().to_path_buf();
        let take = self.writer()?.take(take_id)?.ok_or_else(unknown_take)?;
        let w = wav::read(root.join(&take.rel_path))?;
        Ok(ReEstimateInput {
            take_id,
            wav: self.master_stamp(take_id, &take.rel_path),
            rel_path: take.rel_path.clone(),
            rate: w.rate_hz,
            samples: Arc::new(w.samples),
            row: self.read_row(&take.row_id),
            row_id: take.row_id.clone(),
            aligner: self.aligner.clone(),
        })
    }

    /// 推定し直した結果を、キューと台帳へ受理する。
    fn admit_re_estimate(
        &mut self,
        estimation: take_analysis::ReEstimation,
        mix: Mix,
    ) -> Result<()> {
        let take_analysis::ReEstimation {
            take_id,
            tone,
            entries,
            mismatches,
        } = estimation;
        let frames = self.writer()?.take(take_id)?.map_or(0, |t| t.frames);
        let file_len_ms = runtime_review::ms_of(frames);
        let mut next = self.opened()?.review.clone();
        let mut rows = Vec::new();
        for e in &entries {
            // キューの鍵は（音高, 綴り）（`REQ-7PAXA8`）。
            let key = crate::review::EntryKey::new(tone, e.alias.as_str()).handle();
            // 固定されていない値だけが動く（`INV-7GK2P2`）。
            match mix {
                Mix::Values => next.re_estimate(&key, e.oto, e.confidence),
                Mix::Positions => next.re_estimate_in_place(&key, e.oto, e.confidence, file_len_ms),
            }
            .map_err(review_error)?;
            let Some(entry) = next.get(&key) else {
                continue;
            };
            rows.push(koeru_core::db::ReviewEntryRow {
                take_id,
                alias: e.alias.clone(),
                oto: entry.oto,
                state: entry.state.as_str().to_owned(),
                pinned: entry.pins(),
            });
        }

        let open = self.opened_mut()?;
        open.writer()?.put_review_entries(&rows)?;
        // 値はもう台帳にある。 ここから落ちたものを「確定していない」と言わない。
        self.mark_mismatches(&rows, &mismatches)
            .map_err(|e| e.with_outcome(Outcome::Unknown))
    }

    /// 置いた値の印を書き、台帳から載せ直す。 キューの写しは遷移しか運ばない。
    fn mark_mismatches(
        &mut self,
        rows: &[koeru_core::db::ReviewEntryRow],
        mismatches: &BTreeSet<String>,
    ) -> Result<()> {
        let open = self.opened_mut()?;
        for r in rows {
            open.writer()?.set_branch_mismatch(
                r.take_id,
                &r.alias,
                mismatches.contains(&r.alias),
            )?;
        }
        self.refresh_review()
    }

    /// oto を直すのではなく録り直す（`OBL-8XMT2S`, `REQ-1ZH3EF`）。
    ///
    /// エントリを未推定へ戻すだけ。 実際の収録は収録画面が行う。
    ///
    /// # Errors
    ///
    /// プロジェクトを開いていない、確認待ちでない。
    #[tracing::instrument(skip(self, key))]
    pub fn rerecord_entry(&mut self, key: &str) -> Result<()> {
        self.change_entry(key, EntryChange::Rerecord)
    }

    /// 書き出し前の検証（`REQ-JM8TNV`）。
    ///
    /// 直せるものは直して台帳へ書き戻し、直せないものはそのエントリを
    /// 書き出し阻止へ回す。返るのは `(直した件数, 止めたエイリアス)`。
    ///
    /// # Errors
    ///
    /// プロジェクトを開いていない、台帳を読めない。
    #[tracing::instrument(skip(self))]
    pub fn validate_otos(&mut self) -> Result<(usize, Vec<String>)> {
        let done = self.review_op(runtime_review::validate_entries)?;
        let blocked = done.blocked.into_iter().map(|(_, alias)| alias).collect();
        Ok((done.fixed, blocked))
    }

    /// 原音設定を外へ出してよい状態か（`INV-4Q5G7H`）。
    ///
    /// `oto.ini` 単体でも配布パッケージでも、同じ関門を通す。
    /// 片方だけが緩いと、確認の済んでいない切り出しが配布物に入る。
    ///
    /// **「もう書き出したか」はここで見ない。** それは `oto.ini` の書き出しに
    /// 固有の状態で、一度出したからといって配布パッケージを止める理由が無い。
    #[tracing::instrument(skip(self))]
    pub(super) fn ensure_otos_ready(&mut self) -> Result<()> {
        self.validate_otos()?;
        let open = self.opened()?;
        crate::review::require_reviewed(&mut *open.writer()?, &open.review)
    }

    /// `oto.ini` を書き出す（`REQ-6H4HS6`, `OBL-0XZ1G3`）。
    ///
    /// 先に検証を通し、確認が残っていれば止まる（`INV-4Q5G7H`）。
    /// 返るのは書いた先。
    ///
    /// 文字コードを選べる（`REQ-6H4HS6`）。 既定は CP932 で、UTF-8（BOM なし）も
    /// 選べる。**固定にすると、CP932 で表せない名前が1つあるだけで
    /// 書き出す手段が無くなる。**
    ///
    /// **単音階だけ。** 多音階は配布パッケージの側から出す（`REQ-7PAXA8`）。
    ///
    /// # Errors
    ///
    /// プロジェクトを開いていない、多音階である、確認が残っている、
    /// 選んだ文字コードで書けない文字がある。
    #[tracing::instrument(skip(self, encoding))]
    pub fn export_otos(&mut self, encoding: TextEncoding) -> Result<PathBuf> {
        Ok(self.write_otos(encoding)?.0)
    }

    /// `oto.ini` を書き出す（SDL の `exportSettingsFile`）。 在り処は渡さない（`REQ-KW0AR4`）。
    ///
    /// 途中で5値の直しと確認キューの読み直しが台帳を何度も取るので、書き手の鍵を通しで
    /// 握れない（[`koeru_runtime::host::write`] を使えない）。 断ったときも、検証が5値を直して
    /// いれば台帳は進んでいる。 そのときも確定したと答える。
    pub(crate) fn host_export_settings_file(
        &mut self,
        encoding: TextEncoding,
    ) -> std::result::Result<Applied<std::result::Result<SettingsFile, HostFailure>>, HostFailure>
    {
        let before = self.ledger_revision().map_err(failure)?.to_string();
        let written = self.write_otos(encoding);
        let revision = self.ledger_revision().map(|r| r.to_string());
        let value = match written {
            Ok((_, entry_count)) => Ok(SettingsFile {
                file_name: OTO_INI.to_owned(),
                entry_count,
            }),
            Err(e) if refused(e.class()) => Err(failure(e)),
            Err(e) => return Err(failure(e).at(revision.ok())),
        };
        let revision = revision.map_err(|e| {
            failure(e.with_outcome(if value.is_ok() {
                Outcome::Committed
            } else {
                Outcome::Unknown
            }))
        })?;
        Ok(Applied {
            committed: value.is_ok() || revision != before,
            value,
            revision,
        })
    }

    /// 返るのは、書いた先と、書いたエントリの数。
    fn write_otos(&mut self, encoding: TextEncoding) -> Result<(PathBuf, usize)> {
        // 「もう出した」を先に言う。 共通の関門（[`Self::ensure_otos_ready`]）は
        // ここを見ない——配布パッケージの側は、`oto.ini` を一度出したことで
        // 止まってはいけない。順序を変えると、断る理由の言い方が入れ替わる。
        if self.opened()?.review.is_exported() {
            return Err(review_error(ReviewError::AlreadyExported));
        }
        // 多音階はここから出さない（`REQ-7PAXA8`）。 書く先は WAV が平らに並ぶ
        // `audio/` で、音高ごとに分ける先が無い。平らなまま出すと同じ綴りが
        // 音階の数だけ並び、受け取った UTAU は1つしか見ない
        // ——**音域を広げるために録った音階が、まるごと鳴らない。**
        // 音高ごとに分かれた `oto.ini` は配布パッケージが出す（`REQ-49912V`）。
        //
        // 数えるのは音階ではなく枠（`DEC-SN979J`）。 同じ高さに声色や方式の違う枠が並んでも、
        // 平らな `oto.ini` では同じ綴りが重なる。
        if self.writer()?.cells()?.as_slice().len() > 1 {
            return Err(AppError::new(
                "review.multi_pitch_oto_ini",
                Class::Rejected,
                "多音階の oto.ini は、配布パッケージの書き出しから出す",
            ));
        }
        self.ensure_otos_ready()?;
        // 関門はキューが持つ。 ここで件数を数え直さない（`INV-4Q5G7H`）。
        //
        // **状態は動かさずに訊く。** 先に `export` を呼ぶと、符号化や書き込みが
        // 失敗しても「書き出し済み」になり、その回は編集も再試行も断られる
        // ——台帳には書き出していないと書いてあるので、開き直すまで戻らない。
        self.opened()?.review.may_export().map_err(review_error)?;

        // 先に集めてから書く。 `take_file_name` が台帳を引くので、
        // キューを借りたまま回すと同じ `Open` を可変と不変で同時に持つことになる。
        let rows: Vec<(String, i32, Oto)> = {
            let open = self.opened()?;
            open.review
                .all()
                .filter_map(|(key, e)| {
                    let id = open.review_takes.get(key).copied()?;
                    let alias = crate::review::EntryKey::parse(key)?.alias().to_owned();
                    Some((alias, id, e.oto))
                })
                .collect()
        };
        let mut entries = Vec::new();
        for (alias, take_id, oto) in rows {
            let file = self.take_file_name(take_id)?;
            entries.push(ini::IniEntry { file, alias, oto });
        }
        // 既定は CP932（`REQ-26D5TW`, `DEC-GAY6PX`）。UTAU 本体が読める形で出す。
        let bytes = ini::write(&entries, encoding)
            .map_err(|e| AppError::from_failure(e).saying("oto.ini を書けない"))?;
        // WAV と同じディレクトリへ置く。 `oto.ini` の左辺はファイル名だけなので、
        // 別の階層に置くと**全部の参照が解決しない**。UTAU が読む形も、
        // wav と oto.ini が同じ場所に並んだ形。
        //
        // 作業ファイルにはしない（`REQ-KRMEA8`）。 正本は台帳で、これは派生物。
        // 読み戻して真とすることはない。外部フォルダへ一式を出す経路は
        // `koeru_core::handoff`（`PROFILE-M4`）。
        let path = self.opened()?.dir().audio_dir().join(OTO_INI);
        std::fs::write(&path, bytes)?;

        // ここまで来て初めて確定させる。関門はもう一度キューが見る。
        let mut next = self.opened()?.review.clone();
        next.export().map_err(review_error)?;
        let over = next.mode() != ReviewMode::Individual;
        let open = self.opened_mut()?;
        crate::review::save_mode(&mut *open.writer()?, &next, over)?;
        open.review = next;
        Ok((path, entries.len()))
    }

    /// いまのモデルで作られたと確かめられない推定を持つ行（[`runtime_review::outdated_rows`]）。
    ///
    /// # Errors
    ///
    /// プロジェクトを開いていない、台帳を読めない。
    pub fn stale_takes(&mut self) -> Result<Vec<String>> {
        let now = self.aligner.identity().to_owned();
        Ok(runtime_review::outdated_rows(
            &mut *self.writer()?,
            Some(&now),
        )?)
    }

    /// 同梱しているモデルのライセンス表記（`REQ-PK0Y62`）。
    ///
    /// # Errors
    ///
    /// 台帳が読めない、判断記録の無い未確認モデルが載っている。
    pub fn model_notice() -> Result<String> {
        let models = ledger::models()
            .map_err(|e| AppError::from_failure(e).saying("モデルの台帳を読めない"))?;
        ledger::check(&models)
            .map_err(|e| AppError::from_failure(e).saying("モデルの台帳が規律を満たさない"))?;
        Ok(ledger::notice(&models))
    }

    /// 鍵の指すエントリを動かす。 どのテイクを指すかは見ない（旧いコマンドは鍵しか持たない）。
    fn change_entry(&mut self, key: &str, change: EntryChange) -> Result<()> {
        self.review_op(|ledger| runtime_review::change_entry(ledger, key, None, change))?;
        Ok(())
    }

    /// 確認の操作を台帳に当てて、キューの写しを揃える。
    ///
    /// 写しを先に進めない。 正本は台帳なので（`REQ-KRMEA8`）、書き込みが落ちたときに
    /// 画面だけが先へ行く——開き直すまで、確認したはずのものが戻ってくる。
    fn review_op<T>(
        &mut self,
        op: impl FnOnce(&mut Ledger) -> std::result::Result<T, ReviewOpError>,
    ) -> Result<T> {
        let done = op(&mut *self.writer()?);
        // 落ちたときも読み直す。 検証は、途中まで直してから落ちることがある。
        let refreshed = self.refresh_review();
        let value = done.map_err(op_error)?;
        refreshed.map_err(|e| e.with_outcome(Outcome::Committed))?;
        Ok(value)
    }

    /// エントリ1件を動かす（SDL の `confirmEntry`、`requestRetake`、`moveBoundary`、
    /// `revertBoundary`）。
    ///
    /// 固定を解いたあとの推定し直しは台帳を何度も取るので、書き手の鍵を通しで握れない。
    /// 版は推定し直したあとのものを返す。
    pub(crate) fn host_change_entry(
        &mut self,
        base: &str,
        target: &EntryTarget,
        change: EntryChange,
    ) -> Judged<Vec<Violation>> {
        let done = self.judge(base, |ledger| {
            let handle = target.key.handle();
            runtime_review::change_entry(ledger, &handle, Some(target.take_id), change)
        })?;
        if !matches!(
            (&done.value, change),
            (Based::Ran(Ok(_)), EntryChange::Revert { .. })
        ) {
            return Ok(done);
        }
        self.back_to_estimate(target.take_id, Mix::Positions);
        let revision = self
            .ledger_revision()
            .map_err(|e| failure(e.with_outcome(Outcome::Committed)))?;
        Ok(Applied {
            revision: revision.to_string(),
            ..done
        })
    }

    /// 確認待ちをまとめて確定する（SDL の `confirmPendingEntries`）。
    pub(crate) fn host_confirm_pending(&mut self, base: &str) -> Judged<usize> {
        self.judge(base, runtime_review::confirm_pending)
    }

    /// 個別確認をやめる（SDL の `switchReviewMode`）。
    pub(crate) fn host_switch_review_mode(
        &mut self,
        to: ReviewMode,
    ) -> Hosted<std::result::Result<(), ReviewError>> {
        let done = {
            let open = self.opened().map_err(failure)?;
            let mut ledger = open.writer().map_err(failure)?;
            host::write(&mut ledger, |l| {
                runtime_review::denied(runtime_review::switch_mode(l, to))
            })
        };
        self.refreshed(done)
    }

    /// 書き出し前の検証（SDL の `validateEntries`）。
    pub(crate) fn host_validate_entries(&mut self) -> Hosted<Validated> {
        let done = {
            let open = self.opened().map_err(failure)?;
            let mut ledger = open.writer().map_err(failure)?;
            host::commit(&mut ledger, runtime_review::validate_entries)
        };
        self.refreshed(done)
    }

    fn judge<T>(
        &mut self,
        base: &str,
        op: impl FnOnce(&mut Ledger) -> std::result::Result<T, ReviewOpError>,
    ) -> Judged<T> {
        let done = {
            let open = self.opened().map_err(failure)?;
            let mut ledger = open.writer().map_err(failure)?;
            host::write_based(&mut ledger, Some(base), |l| runtime_review::denied(op(l)))
        };
        self.refreshed(done)
    }

    /// 台帳へ当てたあと、キューの写しを読み直す。 落ちたときも読み直す理由は
    /// [`Self::review_op`] と同じ。
    fn refreshed<T>(&mut self, done: Hosted<T>) -> Hosted<T> {
        let refreshed = self.refresh_review();
        let done = done?;
        refreshed.map_err(|e| {
            let outcome = if done.committed {
                Outcome::Committed
            } else {
                Outcome::NotCommitted
            };
            failure(e.with_outcome(outcome)).at(Some(done.revision.clone()))
        })?;
        Ok(done)
    }

    /// そのテイクの WAV のファイル名。`oto.ini` の左辺に出る。
    fn take_file_name(&mut self, take_id: i32) -> Result<String> {
        let take = self.writer()?.take(take_id)?.ok_or_else(unknown_take)?;
        Ok(std::path::Path::new(&take.rel_path)
            .file_name()
            .map_or_else(
                || take.rel_path.clone(),
                |s| s.to_string_lossy().into_owned(),
            ))
    }

    /// 自動原音設定が波形のどこを指したかを見せるための口。
    /// 数字だけ出しても、それが発声と重なっているかは分からない
    /// ——4モーラが 100ms に潰れていても「確信度 30%」としか出なかった。
    ///
    /// # Errors
    ///
    /// プロジェクトを開いていない、台帳を読めない。
    #[tracing::instrument(skip(self))]
    pub fn otos_of_take(&mut self, take_id: i32) -> Result<Vec<(String, koeru_oto::Oto)>> {
        Ok(self.writer()?.otos_of(take_id)?)
    }
}

#[cfg(test)]
mod tests {
    use super::ledger;

    /// 台帳の id と、それを配布物へ入れる `resources` の元。
    const SHIPPED_FROM: [(&str, &str); 1] = [(
        "mfa-japanese-acoustic",
        "../koeru-align/models/japanese_mfa/acoustic",
    )];

    /// ライセンス表記に出るものは、配布物へ入るものだけ（`REQ-PK0Y62`）。
    #[test]
    fn 台帳のモデルは配布物に入る() {
        let conf: serde_json::Value =
            serde_json::from_str(include_str!("../../tauri.conf.json")).expect("設定を読める");
        let resources = conf["bundle"]["resources"].as_object().expect("ある");
        for model in ledger::models().expect("台帳を読める") {
            let from = SHIPPED_FROM.iter().find(|(id, _)| *id == model.id);
            assert!(
                from.is_some_and(|(_, source)| resources.contains_key(*source)),
                "{} が配布物に入らない",
                model.id
            );
        }
    }
}
