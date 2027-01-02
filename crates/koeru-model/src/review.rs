//! 確認キューと、人の編集の扱い（`REQ-585TAP`、`REQ-2MGP75`、`REQ-1ZH3EF`, `REQ-SPXC84`）。
//!
//! [`meta/specs/requirements/align-review.fsl`] の写し。 状態・遷移・不変条件は
//! あちらが正本で、ここはその Rust 実装。片方だけ直さない。
//!
//! # 何を守っているか
//!
//! - 人が直した値を、自動が上書きしない（`INV-7GK2P2`）。固定は
//!   エントリ単位ではなく値単位（`REQ-SPXC84`）——「オフセットだけ直した」が表せる
//! - 固定されている値は、人が入れた値である（`INV-A5TE05`）
//! - 確認が残っているうちは書き出せない（`INV-4Q5G7H`, `OBL-0XZ1G3`）
//! - 個別確認をやめるのは、上限を超えたときだけ（`INV-PA4P17`）
//!
//! # 上限は件数ではなく時間
//!
//! `REQ-585TAP` が「切り方を件数から確認の合計所要時間の上限に変える」と定め、
//! `DEC-KQJG7M` が通常モードを合計5分とした。方式ごとに件数を持たずに済み、
//! 多音階で上限が膨らむ問題が消える。
//!
//! 1件あたりの確認時間は未実測。 [`ReviewQueue::new`] に
//! 見積もりを渡す形にして、実測が出たら呼び出し側だけ直せばよいようにしてある。
//!
//! [`meta/specs/requirements/align-review.fsl`]: https://github.com/uta-lab/koeru/blob/main/meta/specs/requirements/align-review.fsl

use std::collections::BTreeMap;
use std::time::Duration;

use crate::oto::Oto;

use crate::confidence::{Cause, Confidence};

/// 通常モードで人に確認させる合計時間の上限（`DEC-KQJG7M`, `REQ-585TAP`）。
pub const REVIEW_BUDGET: Duration = Duration::from_secs(5 * 60);

/// 5値のどれか。固定は値単位で持つ（`REQ-SPXC84`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Slot {
    /// 左ブランク。
    Offset,
    /// 子音部（固定範囲）。
    Consonant,
    /// 右ブランク。
    Cutoff,
    /// 先行発声。
    Preutterance,
    /// オーバーラップ。
    Overlap,
}

impl Slot {
    /// 5値すべて。並びは常に同じ（`REQ-75FAYQ` の決定性）。
    pub const ALL: [Self; 5] = [
        Self::Offset,
        Self::Consonant,
        Self::Cutoff,
        Self::Preutterance,
        Self::Overlap,
    ];

    /// 送信してよい固定文字列。
    #[must_use]
    pub const fn kind(self) -> &'static str {
        match self {
            Self::Offset => "slot.offset",
            Self::Consonant => "slot.consonant",
            Self::Cutoff => "slot.cutoff",
            Self::Preutterance => "slot.preutterance",
            Self::Overlap => "slot.overlap",
        }
    }

    /// `oto` からこのスロットの値を取る。
    #[must_use]
    pub const fn get(self, oto: &Oto) -> f64 {
        match self {
            Self::Offset => oto.offset_ms,
            Self::Consonant => oto.consonant_ms,
            Self::Cutoff => oto.cutoff_ms,
            Self::Preutterance => oto.preutterance_ms,
            Self::Overlap => oto.overlap_ms,
        }
    }

    /// `oto` のこのスロットへ書く。
    pub const fn set(self, oto: &mut Oto, v: f64) {
        match self {
            Self::Offset => oto.offset_ms = v,
            Self::Consonant => oto.consonant_ms = v,
            Self::Cutoff => oto.cutoff_ms = v,
            Self::Preutterance => oto.preutterance_ms = v,
            Self::Overlap => oto.overlap_ms = v,
        }
    }
}

/// エントリの状態（`align-review.fsl` の `EntryState`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryState {
    /// まだ推定していない。録り直した直後もここへ戻る。
    NotEstimated,
    /// 自動で確定した。
    AutoConfirmed,
    /// 確認キューに入っている。
    InQueue,
    /// 書き出しを塞いでいる。検証で修復できない違反があった（`REQ-JM8TNV`）。
    Blocked,
}

impl EntryState {
    /// 台帳へ書く名前。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::NotEstimated => "not_estimated",
            Self::AutoConfirmed => "auto_confirmed",
            Self::InQueue => "in_queue",
            Self::Blocked => "blocked",
        }
    }

    /// 台帳から戻す。 知らない値は確認待ちに倒す。
    ///
    /// 自動確定へ倒さない。 読めなかった状態を「確認済み」と読むと、
    /// 誰も見ていないものが `INV-4Q5G7H` をすり抜けて書き出される。
    #[must_use]
    pub fn parse(s: &str) -> Self {
        match s {
            "not_estimated" => Self::NotEstimated,
            "auto_confirmed" => Self::AutoConfirmed,
            "blocked" => Self::Blocked,
            _ => Self::InQueue,
        }
    }
}

/// 確認のさせ方（`align-review.fsl` の `ReviewMode`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReviewMode {
    /// 1件ずつ確認させる。既定。
    Individual,
    /// まとめて確認させる。
    Batch,
    /// 録り直しを提案する。
    SuggestRerecord,
}

impl ReviewMode {
    /// 台帳へ書く名前。送信してよい固定文字列でもある。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Individual => "individual",
            Self::Batch => "batch",
            Self::SuggestRerecord => "suggest_rerecord",
        }
    }

    /// 台帳から戻す。 知らない値は個別確認に倒す。
    ///
    /// 個別確認が既定で、そこから離れるには上限超過が要る（`INV-PA4P17`）。
    /// 読めなかった値を `Batch` と読むと、超えていない上限を超えたことにできる。
    #[must_use]
    pub fn parse(s: &str) -> Self {
        match s {
            "batch" => Self::Batch,
            "suggest_rerecord" => Self::SuggestRerecord,
            _ => Self::Individual,
        }
    }
}

/// 1エントリ。
#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub state: EntryState,
    pub oto: Oto,
    /// 値ごとの固定（`REQ-SPXC84`）。`Slot::ALL` と同じ並び。
    pinned: [bool; 5],
    /// 確信度。推定していなければ `None`。
    pub confidence: Option<Confidence>,
    /// 無声破裂音の分岐不一致（`REQ-6J5W2S`, `REQ-5AMRFW`, `DEC-TBV1Q1`）。
    ///
    /// 状態ではない。 推定の結果として台帳が持ち、キューは並べ方にだけ使う
    /// （[`ReviewQueue::queued`]）。`align-review.fsl` の遷移は変えない。
    pub branch_mismatch: bool,
}

impl Entry {
    /// 未推定のエントリ。
    #[must_use]
    pub const fn new(oto: Oto) -> Self {
        Self {
            state: EntryState::NotEstimated,
            oto,
            pinned: [false; 5],
            confidence: None,
            branch_mismatch: false,
        }
    }

    /// 台帳に書いてあった状態から組み直す。
    ///
    /// 遷移を通さない。 台帳が持っているのは遷移の結果で、開き直すたびに
    /// `estimate_*` からやり直すと、確認し終えたものが未推定へ戻る。
    /// ここが増やしているのは状態でも遷移でもなく、復元の口だけ
    /// （`align-review.fsl` は変えていない）。
    #[must_use]
    pub const fn restored(
        oto: Oto,
        state: EntryState,
        confidence: Option<Confidence>,
        pinned: [bool; 5],
    ) -> Self {
        Self {
            state,
            oto,
            pinned,
            confidence,
            branch_mismatch: false,
        }
    }

    /// 分岐不一致の印を載せる（`DEC-TBV1Q1`）。 台帳から組み直すときに使う。
    #[must_use]
    pub const fn with_branch_mismatch(mut self, mismatch: bool) -> Self {
        self.branch_mismatch = mismatch;
        self
    }

    /// 値ごとの固定（`REQ-SPXC84`）。並びは `Slot::ALL` と同じ。
    #[must_use]
    pub const fn pins(&self) -> [bool; 5] {
        self.pinned
    }

    /// その値が固定されているか（`REQ-SPXC84`）。
    #[must_use]
    pub fn is_pinned(&self, s: Slot) -> bool {
        self.pinned[Self::index(s)]
    }

    /// 固定されている値の数。
    #[must_use]
    pub fn pinned_count(&self) -> usize {
        self.pinned.iter().filter(|p| **p).count()
    }

    fn index(s: Slot) -> usize {
        Slot::ALL.iter().position(|x| *x == s).unwrap_or(0)
    }
}

/// キューへの操作が通らなかった理由。
///
/// 状態機械の遷移条件を満たしていないだけで、異常ではない。
/// 画面は押せないボタンとして出せばよい。
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum ReviewError {
    /// そのエントリが無い。
    #[error("そのエントリが無い")]
    NoSuchEntry,

    /// 書き出し済みなので、もう触れない。
    #[error("書き出し済み")]
    AlreadyExported,

    /// いまの状態からは行えない遷移。
    #[error("いまの状態からは行えない")]
    WrongState,

    /// 個別確認モードでないのに、1件ずつ確認しようとした（`OBL-ACQ1GX`）。
    #[error("個別確認モードではない")]
    NotIndividualMode,

    /// 上限を超えていないのに、個別確認をやめようとした（`INV-PA4P17`）。
    #[error("確認の上限を超えていない")]
    BudgetNotExceeded,

    /// 確認が残っているのに書き出そうとした（`INV-4Q5G7H`）。
    #[error("確認が残っている")]
    ReviewPending,

    /// 固定されていない値の固定を解こうとした（`OBL-1KF4J4`）。
    #[error("固定されていない")]
    NotPinned,

    /// 固定した値を、外で直した値で置き換えようとした（`DEC-HG48ZN`）。
    #[error("固定した値がある")]
    Pinned,
}

impl koeru_failure::Failure for ReviewError {
    fn class(&self) -> koeru_failure::Class {
        match self {
            // 指したエントリが無いのは、読んだ確認キューが古い。
            Self::NoSuchEntry => koeru_failure::Class::Conflict,
            Self::AlreadyExported
            | Self::WrongState
            | Self::NotIndividualMode
            | Self::BudgetNotExceeded
            | Self::ReviewPending
            | Self::NotPinned
            | Self::Pinned => koeru_failure::Class::Rejected,
        }
    }

    fn code(&self) -> &'static str {
        match self {
            Self::NoSuchEntry => "review.no_such_entry",
            Self::AlreadyExported => "review.already_exported",
            Self::WrongState => "review.wrong_state",
            Self::NotIndividualMode => "review.not_individual_mode",
            Self::BudgetNotExceeded => "review.budget_not_exceeded",
            Self::ReviewPending => "review.review_pending",
            Self::NotPinned => "review.not_pinned",
            Self::Pinned => "review.pinned",
        }
    }
}

type Result<T> = std::result::Result<T, ReviewError>;

/// 1プロジェクトの確認キュー。
///
/// `align-review.fsl` の状態そのもの。 追加した状態は無い。
#[derive(Debug, Clone)]
pub struct ReviewQueue {
    entries: BTreeMap<String, Entry>,
    mode: ReviewMode,
    over_budget: bool,
    exported: bool,
    /// 1件あたりの確認にかかる見積もり時間。未実測。
    per_item: Duration,
    /// 合計時間の上限（`DEC-KQJG7M`）。
    budget: Duration,
}

impl ReviewQueue {
    /// 空のキュー。
    ///
    /// `per_item` は1件あたりの確認時間の見積もり。実測に置き換わるまでは仮の値。
    #[must_use]
    pub fn new(per_item: Duration) -> Self {
        Self {
            entries: BTreeMap::new(),
            mode: ReviewMode::Individual,
            over_budget: false,
            exported: false,
            per_item,
            budget: REVIEW_BUDGET,
        }
    }

    /// 台帳に書いてあった進み方から組み直す。
    ///
    /// [`Self::new`] と違うのは、モードと上限超過と書き出し済みを受け取るところだけ。
    /// 個別確認をやめた事実は台帳にしか無く、開き直すたびに既定へ戻すと
    /// `INV-PA4P17`（やめるのは上限を超えたときだけ）が回数制限を失う。
    #[must_use]
    pub fn restored(
        per_item: Duration,
        mode: ReviewMode,
        over_budget: bool,
        exported: bool,
    ) -> Self {
        Self {
            entries: BTreeMap::new(),
            mode,
            over_budget,
            exported,
            per_item,
            budget: REVIEW_BUDGET,
        }
    }

    /// エントリを足す。同じ鍵なら差し替える。
    pub fn insert(&mut self, id: impl Into<String>, entry: Entry) {
        self.entries.insert(id.into(), entry);
    }

    /// エントリを引く。
    #[must_use]
    pub fn get(&self, id: &str) -> Option<&Entry> {
        self.entries.get(id)
    }

    /// 全エントリ。並びは鍵の順で常に同じ（`REQ-75FAYQ`）。
    ///
    /// 書き出しはこれを読む。 [`Self::queued`] は確認待ちしか返さないので、
    /// 自動確定したものが `oto.ini` から落ちる。
    pub fn all(&self) -> impl Iterator<Item = (&str, &Entry)> {
        self.entries.iter().map(|(k, e)| (k.as_str(), e))
    }

    /// いまのモード。
    #[must_use]
    pub const fn mode(&self) -> ReviewMode {
        self.mode
    }

    /// 書き出し済みか。
    #[must_use]
    pub const fn is_exported(&self) -> bool {
        self.exported
    }

    /// 確認待ちの件数。
    #[must_use]
    pub fn pending_count(&self) -> usize {
        self.entries
            .values()
            .filter(|e| matches!(e.state, EntryState::InQueue | EntryState::Blocked))
            .count()
    }

    /// 確認にかかる見積もりの合計（`REQ-585TAP`）。
    #[must_use]
    pub fn estimated_review_time(&self) -> Duration {
        self.per_item * u32::try_from(self.pending_count()).unwrap_or(u32::MAX)
    }

    /// 上限を超えているか（`REQ-585TAP`, `DEC-KQJG7M`）。
    #[must_use]
    pub fn exceeds_budget(&self) -> bool {
        self.estimated_review_time() > self.budget
    }

    /// 確認が残っているか（`align-review.fsl` の `needs_review`）。
    #[must_use]
    pub fn needs_review(&self) -> bool {
        self.pending_count() > 0
    }

    /// 確認キューの中身を、手が届く順に返す（`REQ-2MGP75`）。
    ///
    /// 分岐不一致（`DEC-TBV1Q1`）を先に、そのあと確信度の低い順。
    /// 同点なら鍵の順で、並びは常に同じ（`REQ-75FAYQ`）。
    ///
    /// 分岐不一致を確信度より前に置く。 閉鎖の無音を前提にした切り方が
    /// 声の途中で切れているので、確信度が高くても聴けば分かる誤りになる。
    /// 確認は合計時間の上限で切る（`DEC-KQJG7M`）ので、後ろに並ぶと見られない。
    #[must_use]
    pub fn queued(&self) -> Vec<(&str, &Entry)> {
        let mut v: Vec<(&str, &Entry)> = self
            .entries
            .iter()
            .filter(|(_, e)| matches!(e.state, EntryState::InQueue | EntryState::Blocked))
            .map(|(k, e)| (k.as_str(), e))
            .collect();
        v.sort_by(|(ka, a), (kb, b)| {
            let sa = a.confidence.map_or(0.0, |c| c.score());
            let sb = b.confidence.map_or(0.0, |c| c.score());
            b.branch_mismatch
                .cmp(&a.branch_mismatch)
                .then_with(|| sa.total_cmp(&sb))
                .then_with(|| ka.cmp(kb))
        });
        v
    }

    /// 確信度が足りていたので、自動で確定させる（`OBL-WD7MQG`）。
    ///
    /// # Errors
    ///
    /// エントリが無い、書き出し済み、未推定でない。
    pub fn estimate_confident(&mut self, id: &str, c: Confidence) -> Result<()> {
        self.estimate(id, c, EntryState::AutoConfirmed)
    }

    /// 確信度が足りないので、確認キューへ回す（`OBL-SC0NM9`）。
    ///
    /// # Errors
    ///
    /// エントリが無い、書き出し済み、未推定でない。
    pub fn estimate_low_confidence(&mut self, id: &str, c: Confidence) -> Result<()> {
        self.estimate(id, c, EntryState::InQueue)
    }

    /// テキスト逸脱なので、oto を自動確定させず確認キューへ回す（`OBL-JCJA18`, `REQ-5T4R8Q`）。
    ///
    /// # Errors
    ///
    /// エントリが無い、書き出し済み、未推定でない。
    pub fn text_deviation(&mut self, id: &str) -> Result<()> {
        let e = self.editable(id)?;
        if e.state != EntryState::NotEstimated {
            return Err(ReviewError::WrongState);
        }
        e.state = EntryState::InQueue;
        Ok(())
    }

    fn estimate(&mut self, id: &str, c: Confidence, to: EntryState) -> Result<()> {
        let e = self.editable(id)?;
        if e.state != EntryState::NotEstimated {
            return Err(ReviewError::WrongState);
        }
        e.confidence = Some(c);
        e.state = to;
        Ok(())
    }

    /// 検証で修復できない違反があったので、書き出しを止める（`OBL-5YMBRK`, `REQ-JM8TNV`）。
    ///
    /// # Errors
    ///
    /// エントリが無い、書き出し済み、自動確定していない。
    pub fn validation_unrepairable(&mut self, id: &str) -> Result<()> {
        let e = self.editable(id)?;
        if e.state != EntryState::AutoConfirmed {
            return Err(ReviewError::WrongState);
        }
        e.state = EntryState::Blocked;
        Ok(())
    }

    /// 人が値を編集した。その値だけを固定する（`OBL-53EWQ2`, `REQ-SPXC84`）。
    ///
    /// # Errors
    ///
    /// エントリが無い、書き出し済み、まだ推定していない。
    pub fn human_edit(&mut self, id: &str, slot: Slot, value: f64) -> Result<()> {
        let e = self.editable(id)?;
        if e.state == EntryState::NotEstimated {
            return Err(ReviewError::WrongState);
        }
        slot.set(&mut e.oto, value);
        e.pinned[Entry::index(slot)] = true;
        Ok(())
    }

    /// 人が境界を `at_ms`（ファイル先頭から）へ動かした。 その値だけを固定し、ほかの値の指す
    /// 位置は変えない（[`Oto::moved`]）。 遷移の条件は [`Self::human_edit`] と同じ。
    ///
    /// # Errors
    ///
    /// エントリが無い、書き出し済み、まだ推定していない。
    pub fn human_move(
        &mut self,
        id: &str,
        slot: Slot,
        at_ms: f64,
        file_len_ms: f64,
    ) -> Result<()> {
        let e = self.editable(id)?;
        if e.state == EntryState::NotEstimated {
            return Err(ReviewError::WrongState);
        }
        e.oto = e.oto.moved(slot, at_ms, file_len_ms);
        e.pinned[Entry::index(slot)] = true;
        Ok(())
    }

    /// 外部ツールで変わった値を、固定として取り込む（`OBL-53EWQ2`, `REQ-SPXC84`）。
    ///
    /// すでに固定した値は残す（`DEC-HG48ZN`）。 外の値を使うには、先に
    /// [`Self::revert_to_auto`] で固定を解く。
    ///
    /// # Errors
    ///
    /// エントリが無い、書き出し済み、もう固定されている（[`ReviewError::Pinned`]）。
    pub fn import_external_edit(&mut self, id: &str, slot: Slot, value: f64) -> Result<()> {
        let e = self.editable(id)?;
        if e.is_pinned(slot) {
            return Err(ReviewError::Pinned);
        }
        slot.set(&mut e.oto, value);
        e.pinned[Entry::index(slot)] = true;
        Ok(())
    }

    /// 固定を解く。本人が明示的に「自動に戻す」を選んだときだけ（`OBL-1KF4J4`）。
    ///
    /// # Errors
    ///
    /// エントリが無い、書き出し済み、固定されていない。
    pub fn revert_to_auto(&mut self, id: &str, slot: Slot) -> Result<()> {
        let e = self.editable(id)?;
        if !e.pinned[Entry::index(slot)] {
            return Err(ReviewError::NotPinned);
        }
        e.pinned[Entry::index(slot)] = false;
        Ok(())
    }

    /// 再推定する。固定されていない値だけを書き換える（`OBL-Y26XVS`, `INV-7GK2P2`）。
    ///
    /// # Errors
    ///
    /// エントリが無い、書き出し済み、まだ推定していない。
    pub fn re_estimate(&mut self, id: &str, fresh: Oto, c: Confidence) -> Result<()> {
        let e = self.editable(id)?;
        if e.state == EntryState::NotEstimated {
            return Err(ReviewError::WrongState);
        }
        for s in Slot::ALL {
            if !e.pinned[Entry::index(s)] {
                s.set(&mut e.oto, s.get(&fresh));
            }
        }
        e.confidence = Some(c);
        Ok(())
    }

    /// 再推定して、固定していない値を新しい推定の位置へ置く。 固定した値の位置は変えない。
    ///
    /// [`Self::re_estimate`] は相対の数のまま混ぜるので、左ブランクだけが人の値だと、残りは
    /// 推定した位置から左ブランクのずれだけ離れる。 左ブランクの固定を解いたときは、固定した
    /// ほかの値が逆に動く。 [`Self::human_move`] で動かしたエントリにはこちらを使う。
    ///
    /// # Errors
    ///
    /// [`Self::re_estimate`] と同じ。
    pub fn re_estimate_in_place(
        &mut self,
        id: &str,
        fresh: Oto,
        c: Confidence,
        file_len_ms: f64,
    ) -> Result<()> {
        let e = self.editable(id)?;
        if e.state == EntryState::NotEstimated {
            return Err(ReviewError::WrongState);
        }
        let offset_ms = if e.is_pinned(Slot::Offset) {
            e.oto.offset_ms
        } else {
            fresh.offset_ms
        };
        // 左ブランクを先に揃える。 揃えば、残りの4値は数のまま混ぜても位置が変わらない。
        let kept = e.oto.moved(Slot::Offset, offset_ms, file_len_ms);
        let mut next = fresh.moved(Slot::Offset, offset_ms, file_len_ms);
        for s in Slot::ALL.into_iter().filter(|s| e.is_pinned(*s)) {
            s.set(&mut next, s.get(&kept));
        }
        e.oto = next;
        e.confidence = Some(c);
        Ok(())
    }

    /// 1件ずつ確認して確定させる（`OBL-ACQ1GX`）。
    ///
    /// # Errors
    ///
    /// エントリが無い、書き出し済み、個別確認モードでない、キューに入っていない。
    pub fn confirm(&mut self, id: &str) -> Result<()> {
        if self.mode != ReviewMode::Individual {
            return Err(ReviewError::NotIndividualMode);
        }
        let e = self.editable(id)?;
        if e.state != EntryState::InQueue {
            return Err(ReviewError::WrongState);
        }
        e.state = EntryState::AutoConfirmed;
        Ok(())
    }

    /// まとめて確認する。個別確認をやめたあとだけ（`OBL-2D74VR`）。
    ///
    /// # Errors
    ///
    /// 書き出し済み、まとめて確認モードでない。
    pub fn confirm_all(&mut self) -> Result<usize> {
        if self.exported {
            return Err(ReviewError::AlreadyExported);
        }
        if self.mode != ReviewMode::Batch {
            return Err(ReviewError::WrongState);
        }
        let mut n = 0;
        for e in self.entries.values_mut() {
            if e.state == EntryState::InQueue {
                e.state = EntryState::AutoConfirmed;
                n += 1;
            }
        }
        Ok(n)
    }

    /// oto を直すのではなく録り直す（`OBL-8XMT2S`, `REQ-1ZH3EF`）。
    ///
    /// 固定した値は残る（`OBL-Y26XVS`）。録り直しても、人が決めた値は人のもの。
    ///
    /// # Errors
    ///
    /// エントリが無い、書き出し済み、確認待ちでない。
    pub fn rerecord(&mut self, id: &str) -> Result<()> {
        let e = self.editable(id)?;
        if !matches!(e.state, EntryState::InQueue | EntryState::Blocked) {
            return Err(ReviewError::WrongState);
        }
        e.state = EntryState::NotEstimated;
        e.confidence = None;
        Ok(())
    }

    /// 上限を超えたので、個別確認をやめてまとめて確認へ切り替える（`OBL-2D74VR`）。
    ///
    /// # Errors
    ///
    /// 書き出し済み、既に切り替え済み、上限を超えていない、確認が残っていない。
    pub fn switch_to_batch(&mut self) -> Result<()> {
        self.switch(ReviewMode::Batch)
    }

    /// 上限を超えたので、録り直し提案へ切り替える（`OBL-2D74VR`）。
    ///
    /// # Errors
    ///
    /// 書き出し済み、既に切り替え済み、上限を超えていない、確認が残っていない。
    pub fn switch_to_rerecord(&mut self) -> Result<()> {
        self.switch(ReviewMode::SuggestRerecord)
    }

    fn switch(&mut self, to: ReviewMode) -> Result<()> {
        if self.exported {
            return Err(ReviewError::AlreadyExported);
        }
        if self.over_budget || !self.needs_review() {
            return Err(ReviewError::WrongState);
        }
        // 個別確認をやめるのは、上限を超えたときだけ（INV-PA4P17）。
        if !self.exceeds_budget() {
            return Err(ReviewError::BudgetNotExceeded);
        }
        self.over_budget = true;
        self.mode = to;
        Ok(())
    }

    /// 書き出してよいか（`OBL-0XZ1G3`, `INV-4Q5G7H`）。状態は動かさない。
    ///
    /// [`Self::export`] の前半をそのまま切り出したもの。 **呼び出し側が
    /// 件数を数え直さないためにある**——関門を2箇所に書くと、片方だけが
    /// `INV-4Q5G7H` を守る形になる（`AGENTS.md` の禁止事項6）。
    ///
    /// 書き出しは、失敗しうる用意（符号化・ファイル書き込み）を挟む。
    /// 先に [`Self::export`] を呼ぶと、書けなかったのに書き出し済みになる。
    ///
    /// # Errors
    ///
    /// 書き出し済み、確認が残っている、自動確定していないエントリがある。
    pub fn may_export(&self) -> Result<()> {
        if self.exported {
            return Err(ReviewError::AlreadyExported);
        }
        if !self.all_confirmed() {
            return Err(ReviewError::ReviewPending);
        }
        Ok(())
    }

    /// 確認が1件も残っていないか（`INV-4Q5G7H`）。
    ///
    /// **「もう書き出したか」は見ない。** `oto.ini` を一度出したことは、
    /// 配布パッケージを出せない理由にならない——あちらは音源ルート一式を
    /// 別の場所へ作るもので、キューの状態を進めない（`PROFILE-M4`）。
    #[must_use]
    pub fn all_confirmed(&self) -> bool {
        self.entries
            .values()
            .all(|e| e.state == EntryState::AutoConfirmed)
    }

    /// 書き出す。確認が残っている間は通らない（`OBL-0XZ1G3`, `INV-4Q5G7H`）。
    ///
    /// # Errors
    ///
    /// [`Self::may_export`] と同じ。
    pub fn export(&mut self) -> Result<()> {
        self.may_export()?;
        self.exported = true;
        Ok(())
    }

    /// 低確信度の主因（`REQ-2MGP75` (3)）。
    #[must_use]
    pub fn cause(&self, id: &str, threshold: f64) -> Option<Cause> {
        self.entries.get(id)?.confidence?.cause(threshold)
    }

    fn editable(&mut self, id: &str) -> Result<&mut Entry> {
        if self.exported {
            return Err(ReviewError::AlreadyExported);
        }
        self.entries.get_mut(id).ok_or(ReviewError::NoSuchEntry)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ITEM: Duration = Duration::from_secs(30);

    fn oto(v: f64) -> Oto {
        Oto {
            offset_ms: v,
            consonant_ms: v,
            cutoff_ms: -v,
            preutterance_ms: v,
            overlap_ms: v,
        }
    }

    fn queue(n: usize) -> ReviewQueue {
        let mut q = ReviewQueue::new(ITEM);
        for i in 0..n {
            q.insert(format!("e{i:03}"), Entry::new(oto(1.0)));
        }
        q
    }

    #[test]
    fn 確信度が足りていれば自動で確定する() {
        let mut q = queue(1);
        q.estimate_confident("e000", Confidence::full()).unwrap();
        assert_eq!(q.get("e000").unwrap().state, EntryState::AutoConfirmed);
        assert!(!q.needs_review());
    }

    #[test]
    fn 確信度が足りなければ確認キューへ回る() {
        let mut q = queue(1);
        let low = Confidence {
            sharpness: 0.1,
            ..Confidence::full()
        };
        q.estimate_low_confidence("e000", low).unwrap();
        assert_eq!(q.get("e000").unwrap().state, EntryState::InQueue);
        assert!(q.needs_review());
    }

    /// テキスト逸脱は oto を自動確定させない（`OBL-JCJA18`, `REQ-5T4R8Q`）。
    #[test]
    fn テキスト逸脱は確認キューへ回る() {
        let mut q = queue(1);
        q.text_deviation("e000").unwrap();
        assert_eq!(q.get("e000").unwrap().state, EntryState::InQueue);
    }

    /// INV-7GK2P2。 ここが破れると、人が直した値が自動で消える。
    #[test]
    fn 再推定は固定した値に触れない() {
        let mut q = queue(1);
        q.estimate_confident("e000", Confidence::full()).unwrap();
        q.human_edit("e000", Slot::Offset, 42.0).unwrap();

        q.re_estimate("e000", oto(9.0), Confidence::full()).unwrap();

        let e = q.get("e000").unwrap();
        assert_eq!(e.oto.offset_ms, 42.0, "固定した値は残る");
        assert_eq!(e.oto.consonant_ms, 9.0, "固定していない値は書き換わる");
    }

    /// 固定は値単位（`REQ-SPXC84`）。エントリ単位だと、
    /// オフセットを直しただけで他の4値も自動から外れてしまう。
    #[test]
    fn 固定は値ごとに持つ() {
        let mut q = queue(1);
        q.estimate_confident("e000", Confidence::full()).unwrap();
        q.human_edit("e000", Slot::Overlap, -3.0).unwrap();

        let e = q.get("e000").unwrap();
        assert!(e.is_pinned(Slot::Overlap));
        assert!(!e.is_pinned(Slot::Offset));
        assert_eq!(e.pinned_count(), 1);
    }

    /// `OBL-1KF4J4`。 固定が解けるのは明示的な操作だけ。
    #[test]
    fn 自動に戻すまで固定は解けない() {
        let mut q = queue(1);
        q.estimate_confident("e000", Confidence::full()).unwrap();
        q.human_edit("e000", Slot::Offset, 42.0).unwrap();

        assert_eq!(
            q.revert_to_auto("e000", Slot::Consonant),
            Err(ReviewError::NotPinned),
            "固定していない値は解けない"
        );

        q.revert_to_auto("e000", Slot::Offset).unwrap();
        q.re_estimate("e000", oto(9.0), Confidence::full()).unwrap();
        assert_eq!(q.get("e000").unwrap().oto.offset_ms, 9.0);
    }

    /// 外部ツールの変更は固定として取り込む（`REQ-SPXC84`）。
    #[test]
    fn 外部の編集も固定になる() {
        let mut q = queue(1);
        q.estimate_confident("e000", Confidence::full()).unwrap();
        q.import_external_edit("e000", Slot::Cutoff, -700.0)
            .unwrap();

        q.re_estimate("e000", oto(9.0), Confidence::full()).unwrap();
        assert_eq!(q.get("e000").unwrap().oto.cutoff_ms, -700.0);
    }

    /// 固定した値は、外で直した値に勝つ（`DEC-HG48ZN`）。 固定は値ごとなので、隣の値は取り込む。
    #[test]
    fn 固定した値は_外部の編集で変わらない() {
        let mut q = queue(1);
        q.estimate_confident("e000", Confidence::full()).unwrap();
        q.human_edit("e000", Slot::Offset, 42.0).unwrap();

        assert_eq!(
            q.import_external_edit("e000", Slot::Offset, 7.0),
            Err(ReviewError::Pinned)
        );
        assert_eq!(q.get("e000").unwrap().oto.offset_ms, 42.0);
        q.import_external_edit("e000", Slot::Cutoff, -700.0)
            .unwrap();

        // 固定を解けば、外の値も入る。
        q.revert_to_auto("e000", Slot::Offset).unwrap();
        q.import_external_edit("e000", Slot::Offset, 7.0).unwrap();
        let e = q.get("e000").unwrap();
        assert_eq!((e.oto.offset_ms, e.oto.cutoff_ms), (7.0, -700.0));
        assert!(e.is_pinned(Slot::Offset));
    }

    /// 録り直しても固定した値は残る（`OBL-Y26XVS`, `OBL-8XMT2S`）。
    #[test]
    fn 録り直しても固定は残る() {
        let mut q = queue(1);
        q.estimate_low_confidence("e000", Confidence::full())
            .unwrap();
        q.human_edit("e000", Slot::Offset, 42.0).unwrap();
        q.rerecord("e000").unwrap();

        let e = q.get("e000").unwrap();
        assert_eq!(e.state, EntryState::NotEstimated);
        assert!(e.is_pinned(Slot::Offset));
        assert_eq!(e.oto.offset_ms, 42.0);
    }

    const RATE: u32 = 44_100;

    /// 標本の番号に丸めるとちょうどにならない5値。
    const ESTIMATED: Oto = Oto {
        offset_ms: 80.123,
        consonant_ms: 100.456,
        cutoff_ms: -520.789,
        preutterance_ms: 70.012,
        overlap_ms: -23.345,
    };

    fn estimated() -> ReviewQueue {
        let mut q = ReviewQueue::new(ITEM);
        q.insert("e", Entry::new(ESTIMATED));
        q.estimate_confident("e", Confidence::full()).unwrap();
        q
    }

    fn positions(q: &ReviewQueue) -> [i64; 5] {
        q.get("e").unwrap().oto.positions(u64::from(RATE), RATE)
    }

    fn at_ms(sample: i64) -> f64 {
        sample as f64 * 1000.0 / f64::from(RATE)
    }

    /// 人が固定した値も、左ブランクを動かしたときに位置を保つ（`DEC-VGD9QK`, `INV-A5TE05`）。
    /// 固定の印は動かした値にだけ付く。
    #[test]
    fn 左ブランクを動かしても固定した値は人が決めた位置を指す() {
        let mut q = estimated();
        q.human_move("e", Slot::Consonant, at_ms(9_000), 1000.0)
            .unwrap();
        let mut want = positions(&q);
        assert_eq!(want[1], 9_000);

        q.human_move("e", Slot::Offset, at_ms(4_410), 1000.0)
            .unwrap();
        want[0] = 4_410;
        assert_eq!(positions(&q), want);
        let pins = q.get("e").unwrap().pins();
        assert_eq!(pins, [true, true, false, false, false]);
    }

    /// 動かした左ブランクを推定へ戻しても、固定した子音部は人が決めた位置に残る。
    #[test]
    fn 左ブランクの固定を解いても固定した値の位置は残る() {
        let mut q = estimated();
        let mut want = positions(&q);
        q.human_move("e", Slot::Offset, at_ms(4_410), 1000.0)
            .unwrap();
        q.human_move("e", Slot::Consonant, at_ms(9_000), 1000.0)
            .unwrap();
        want[1] = 9_000;

        q.revert_to_auto("e", Slot::Offset).unwrap();
        q.re_estimate_in_place("e", ESTIMATED, Confidence::full(), 1000.0)
            .unwrap();
        assert_eq!(positions(&q), want);
        assert_eq!(q.get("e").unwrap().oto.offset_ms, ESTIMATED.offset_ms);
    }

    /// 左ブランクが固定のまま推定し直しても、固定していない値は推定した位置へ戻る。
    #[test]
    fn 左ブランクが人の値でも推定した値は推定の位置に置く() {
        let mut q = estimated();
        let mut want = positions(&q);
        q.human_move("e", Slot::Offset, at_ms(4_410), 1000.0)
            .unwrap();
        want[0] = 4_410;
        q.re_estimate_in_place("e", ESTIMATED, Confidence::full(), 1000.0)
            .unwrap();
        assert_eq!(positions(&q), want);
    }

    /// 左ブランクが動いていなければ、2つの再推定は同じビットを書く。
    #[test]
    fn 左ブランクが同じなら再推定の結果は変わらない() {
        for slot in Slot::ALL.into_iter().filter(|s| *s != Slot::Offset) {
            let mut by_value = estimated();
            by_value.human_edit("e", slot, 33.3).unwrap();
            let mut by_place = by_value.clone();
            by_value
                .re_estimate("e", ESTIMATED, Confidence::full())
                .unwrap();
            by_place
                .re_estimate_in_place("e", ESTIMATED, Confidence::full(), 1000.0)
                .unwrap();
            assert_eq!(by_place.get("e"), by_value.get("e"), "{slot:?}");
        }
    }

    /// まだ推定していないエントリと、書き出したあとは動かせない。 [`ReviewQueue::human_edit`] と同じ。
    #[test]
    fn 境界を動かせない状態では断る() {
        let mut q = queue(1);
        assert_eq!(
            q.human_move("e000", Slot::Offset, 10.0, 1000.0),
            Err(ReviewError::WrongState)
        );
        let mut q = estimated();
        q.export().unwrap();
        assert_eq!(
            q.human_move("e", Slot::Offset, 10.0, 1000.0),
            Err(ReviewError::AlreadyExported)
        );
    }

    /// INV-PA4P17。 上限を超えていないのに個別確認をやめられない。
    #[test]
    fn 上限を超えるまで個別確認をやめられない() {
        let mut q = queue(2);
        for i in 0..2 {
            q.estimate_low_confidence(&format!("e{i:03}"), Confidence::full())
                .unwrap();
        }
        // 30秒 × 2件 = 1分。5分の上限内。
        assert!(!q.exceeds_budget());
        assert_eq!(q.switch_to_batch(), Err(ReviewError::BudgetNotExceeded));
        assert_eq!(q.mode(), ReviewMode::Individual);
    }

    /// 上限を超えたら、まとめて確認か録り直し提案へ切り替えられる（`REQ-585TAP`）。
    #[test]
    fn 上限を超えたらまとめて確認へ切り替わる() {
        let mut q = queue(11); // 30秒 × 11件 = 5分30秒 > 5分
        for i in 0..11 {
            q.estimate_low_confidence(&format!("e{i:03}"), Confidence::full())
                .unwrap();
        }
        assert!(q.exceeds_budget());

        // 個別確認は、切り替える前しかできない（`OBL-ACQ1GX`）。
        q.switch_to_batch().unwrap();
        assert_eq!(q.mode(), ReviewMode::Batch);
        assert_eq!(q.confirm("e000"), Err(ReviewError::NotIndividualMode));

        assert_eq!(q.confirm_all().unwrap(), 11);
        assert!(!q.needs_review());
    }

    #[test]
    fn 上限を超えたら録り直し提案へも切り替えられる() {
        let mut q = queue(11);
        for i in 0..11 {
            q.estimate_low_confidence(&format!("e{i:03}"), Confidence::full())
                .unwrap();
        }
        q.switch_to_rerecord().unwrap();
        assert_eq!(q.mode(), ReviewMode::SuggestRerecord);
    }

    /// INV-4Q5G7H / `OBL-0XZ1G3`。 確認が残っている間は書き出せない。
    #[test]
    fn 確認が残っているうちは書き出せない() {
        let mut q = queue(2);
        q.estimate_confident("e000", Confidence::full()).unwrap();
        q.estimate_low_confidence("e001", Confidence::full())
            .unwrap();

        assert_eq!(q.export(), Err(ReviewError::ReviewPending));

        q.confirm("e001").unwrap();
        q.export().unwrap();
        assert!(q.is_exported());
    }

    /// 修復できない違反は書き出しを塞ぐ（`OBL-5YMBRK`, `REQ-JM8TNV`）。
    #[test]
    fn 修復できない違反は書き出しを塞ぐ() {
        let mut q = queue(1);
        q.estimate_confident("e000", Confidence::full()).unwrap();
        q.validation_unrepairable("e000").unwrap();

        assert_eq!(q.get("e000").unwrap().state, EntryState::Blocked);
        assert_eq!(q.export(), Err(ReviewError::ReviewPending));
        // Blocked は個別確認では抜けられない。 直すか録り直すか。
        assert_eq!(q.confirm("e000"), Err(ReviewError::WrongState));
        q.rerecord("e000").unwrap();
    }

    /// 書き出したら、もう触れない。
    #[test]
    fn 書き出したあとは触れない() {
        let mut q = queue(1);
        q.estimate_confident("e000", Confidence::full()).unwrap();
        q.export().unwrap();

        assert_eq!(
            q.human_edit("e000", Slot::Offset, 1.0),
            Err(ReviewError::AlreadyExported)
        );
        assert_eq!(q.export(), Err(ReviewError::AlreadyExported));
    }

    /// 並びは常に同じ（`REQ-75FAYQ`）。確信度の低い順、同点なら鍵の順。
    #[test]
    fn 確認キューは確信度の低い順に並ぶ() {
        let mut q = queue(3);
        let c = |v: f64| Confidence {
            sharpness: v,
            ..Confidence::full()
        };
        q.estimate_low_confidence("e000", c(0.8)).unwrap();
        q.estimate_low_confidence("e001", c(0.2)).unwrap();
        q.estimate_low_confidence("e002", c(0.5)).unwrap();

        let ids: Vec<&str> = q.queued().iter().map(|(k, _)| *k).collect();
        assert_eq!(ids, ["e001", "e002", "e000"]);
    }

    /// 分岐不一致は確信度より先に並ぶ（`DEC-TBV1Q1`）。
    #[test]
    fn 分岐不一致は確認キューの先頭に並ぶ() {
        let mut q = queue(0);
        let c = |v: f64| Confidence {
            sharpness: v,
            ..Confidence::full()
        };
        q.insert("low", Entry::new(oto(1.0)));
        q.insert("mismatch", Entry::new(oto(1.0)).with_branch_mismatch(true));
        q.estimate_low_confidence("low", c(0.2)).unwrap();
        q.estimate_low_confidence("mismatch", c(0.9)).unwrap();

        let ids: Vec<&str> = q.queued().iter().map(|(k, _)| *k).collect();
        assert_eq!(ids, ["mismatch", "low"], "確信度が高くても先に見せる");
    }

    #[test]
    fn 見積もり時間は件数に比例する() {
        let mut q = queue(3);
        for i in 0..3 {
            q.estimate_low_confidence(&format!("e{i:03}"), Confidence::full())
                .unwrap();
        }
        assert_eq!(q.estimated_review_time(), Duration::from_secs(90));
    }

    #[test]
    fn 主因を引ける() {
        let mut q = queue(1);
        q.estimate_low_confidence(
            "e000",
            Confidence {
                acoustic: 0.1,
                ..Confidence::full()
            },
        )
        .unwrap();
        assert_eq!(q.cause("e000", 0.6), Some(Cause::Acoustic));
    }

    #[test]
    fn 失敗の種別は固定文字列() {
        for e in [
            ReviewError::NoSuchEntry,
            ReviewError::AlreadyExported,
            ReviewError::WrongState,
            ReviewError::NotIndividualMode,
            ReviewError::BudgetNotExceeded,
            ReviewError::ReviewPending,
            ReviewError::NotPinned,
        ] {
            let code = koeru_failure::Failure::code(&e);
            assert!(code.starts_with("review."), "{code}");
        }
    }
}
