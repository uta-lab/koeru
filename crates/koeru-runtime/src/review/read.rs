//! 確認の読み（SDL の `Project.review`）。

use std::collections::HashMap;

use koeru_core::db::{Ledger, LedgerError};
use koeru_core::project::Method as ProjectMethod;
use koeru_model::alias::Method;
use koeru_model::confidence::Cause;
use koeru_model::reach;
use koeru_model::review::{Entry, EntryState, REVIEW_BUDGET, ReviewMode, ReviewQueue};

use super::{CAUSE_THRESHOLD, EntryKey, EntryTarget};
use crate::error::RuntimeError;
use crate::recording::TakeEntry;
use crate::session::ProjectReadSession;

/// 画面に出す順の鍵。 確認待ちが先（[`ReviewQueue::queued`]）、済んだものが後ろに鍵の順。
///
/// 確認待ちだけにしない。 固定は確認が済んだあとも残り、あとの世代へ引き継がれる
/// （`OBL-Y26XVS`）ので、確定したエントリを落とすと「どの値を人が決めたか」と
/// 「自動に戻す」が画面から消える（`REQ-2MGP75`、`REQ-75FAYQ`）。
#[must_use]
pub fn ordered_keys(q: &ReviewQueue) -> Vec<&str> {
    let queued = q.queued().into_iter().map(|(key, _)| key);
    let done = q
        .all()
        .filter(|(_, e)| !matches!(e.state, EntryState::InQueue | EntryState::Blocked))
        .map(|(key, _)| key);
    queued.chain(done).collect()
}

/// 確認の進み具合（`REQ-585TAP`, `REQ-V30392`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReviewSummary {
    pub mode: ReviewMode,
    pub pending: usize,
    /// 検証で止まっている件数（`REQ-JM8TNV`）。
    pub blocked: usize,
    pub estimated_seconds: u64,
    pub budget_seconds: u64,
    pub exceeds_budget: bool,
    /// 切り出しが1つも取れていない行の数。
    pub missing: usize,
    /// テイクをまたいで重なっている綴りの数。
    pub conflicting: usize,
    pub unestimated: usize,
    pub may_export: bool,
    /// 確認を飛ばせる経路を必ず出す方式か（`REQ-V30392`）。
    pub allows_skipping: bool,
    pub reach: &'static str,
    pub exported: bool,
}

/// キューと、台帳から数えた2つから、進み具合を組む。
#[must_use]
pub fn summarize(
    q: &ReviewQueue,
    method: ProjectMethod,
    missing: usize,
    conflicting: usize,
) -> ReviewSummary {
    // 多音階連続音は、到達水準の上では連続音と同じ扱い
    // （`REQ-V30392` が音階数で分けていない）。
    let reach = reach::of(match method {
        ProjectMethod::Single => Method::Single,
        ProjectMethod::Cvvc => Method::Cvvc,
        ProjectMethod::Sequential | ProjectMethod::MultiPitchSequential => Method::Sequential,
    });
    let count = |state: EntryState| q.all().filter(|(_, e)| e.state == state).count();
    ReviewSummary {
        mode: q.mode(),
        pending: q.pending_count(),
        blocked: count(EntryState::Blocked),
        estimated_seconds: q.estimated_review_time().as_secs(),
        budget_seconds: REVIEW_BUDGET.as_secs(),
        exceeds_budget: q.exceeds_budget(),
        missing,
        conflicting,
        unestimated: count(EntryState::NotEstimated),
        may_export: missing == 0 && conflicting == 0 && q.may_export().is_ok(),
        allows_skipping: reach.allows_skipping_review(),
        reach: reach.kind(),
        exported: q.is_exported(),
    }
}

/// いまのモデルで作られたと確かめられない推定を持つ行（`REQ-75FAYQ`）。 行の識別子の順。
///
/// 自動で作り直さない。 作り直すか録り直すかは本人が選ぶ。
///
/// 指紋が無いものも入れる。 指紋の無いことを「今のモデルで作られた」と読むと、指紋が
/// 暴くはずだったモデル版の食い違いを、指紋の不在が隠す。 `current` が `None`（エンジンが
/// 無い）なら、どの推定も確かめられない。
///
/// # Errors
///
/// 台帳を読めない。
pub fn outdated_rows(
    ledger: &mut Ledger,
    current: Option<&str>,
) -> Result<Vec<String>, LedgerError> {
    let mut out = Vec::new();
    for e in ledger.adopted_otos()? {
        // 入力が変わったものは本人が動かしたものなので、ここには出さない
        // （黙って作り直してよい）。見るのはアライナだけ。
        let fingerprint = ledger.fingerprint_of(e.take_id)?;
        let unsure = fingerprint.is_none_or(|f| Some(f.aligner.as_str()) != current);
        if unsure && !out.contains(&e.row_id) {
            out.push(e.row_id);
        }
    }
    out.sort_unstable();
    Ok(out)
}

/// 確信度が低い主因（`REQ-2MGP75` (3)）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReviewCause {
    /// 分岐不一致（`REQ-6J5W2S`, `DEC-TBV1Q1`）。
    ///
    /// 確信度の成分より先に名指す。 キューの先頭に並べた理由がこれなので
    /// （[`ReviewQueue::queued`]）、成分の主因を出すと並べた理由と食い違う。
    BranchMismatch,
    Component(Cause),
}

impl ReviewCause {
    /// 成分の内訳を持たないエントリと、どの成分も低くないエントリには無い。
    #[must_use]
    pub fn of(entry: &Entry) -> Option<Self> {
        if entry.branch_mismatch {
            return Some(Self::BranchMismatch);
        }
        let cause = entry.confidence?.cause(CAUSE_THRESHOLD)?;
        Some(Self::Component(cause))
    }

    /// 送信してよい固定文字列。
    #[must_use]
    pub const fn kind(self) -> &'static str {
        match self {
            Self::BranchMismatch => "branch.mismatch",
            Self::Component(cause) => cause.kind(),
        }
    }
}

/// 確認の列の1件（SDL の `ReviewItem`）。
#[derive(Debug, Clone, PartialEq)]
pub struct ReviewItem {
    pub take_id: i32,
    pub row_id: String,
    pub entry: TakeEntry,
    /// キューが持つ状態・確信度・分岐不一致の印。
    pub queued: Entry,
}

impl ProjectReadSession {
    /// 確認の進み具合。
    ///
    /// # Errors
    ///
    /// manifest か台帳を読めない。
    pub fn review_summary(&self) -> Result<ReviewSummary, RuntimeError> {
        let method = self.dir()?.read_manifest()?.method;
        let facet = self.review()?;
        let (missing, conflicting) = self.with_ledger(|l| {
            Ok::<_, RuntimeError>((
                l.adopted_rows_without_oto()?.len(),
                l.adopted_conflicting_aliases()?.len(),
            ))
        })?;
        Ok(summarize(&facet.queue, method, missing, conflicting))
    }

    /// [`outdated_rows`] を、固定した版で引く。
    ///
    /// # Errors
    ///
    /// 台帳を読めない。
    pub fn outdated_rows(&self, aligner: Option<&str>) -> Result<Vec<String>, RuntimeError> {
        self.with_ledger(|l| outdated_rows(l, aligner).map_err(RuntimeError::from))
    }

    /// `keys`（[`ordered_keys`] の一部）のエントリを、同じ順で。
    ///
    /// # Errors
    ///
    /// manifest か台帳を読めない。 行が生まない綴りが台帳にある。
    pub fn review_items(&self, keys: &[&str]) -> Result<Vec<ReviewItem>, RuntimeError> {
        let facet = self.review()?;
        // 同じテイクのエントリは行の数だけ並ぶ。 テイクごとに1度だけ引く。
        let mut takes: HashMap<i32, (String, Vec<TakeEntry>)> = HashMap::new();
        let mut items = Vec::with_capacity(keys.len());
        for &key in keys {
            let (Some(&take_id), Some(queued), Some(parsed)) = (
                facet.takes.get(key),
                facet.queue.get(key),
                EntryKey::parse(key),
            ) else {
                return Err(RuntimeError::UnmappedEntry);
            };
            if let std::collections::hash_map::Entry::Vacant(slot) = takes.entry(take_id) {
                let row_id = self.take(take_id)?.map(|t| t.row_id).unwrap_or_default();
                slot.insert((row_id, self.take_entries(take_id)?));
            }
            let found = takes.get(&take_id).and_then(|(row_id, entries)| {
                let entry = entries.iter().find(|e| e.alias == parsed.alias())?;
                Some((row_id.clone(), entry.clone()))
            });
            let (row_id, entry) = found.ok_or(RuntimeError::UnmappedEntry)?;
            items.push(ReviewItem {
                take_id,
                row_id,
                entry,
                queued: queued.clone(),
            });
        }
        Ok(items)
    }

    /// 構造の鍵で指したエントリが、確認キューのどれか。 採用していないテイクのエントリは
    /// キューに無いので `None`。
    ///
    /// # Errors
    ///
    /// [`Self::review_items`] と同じ。
    pub fn entry_target(
        &self,
        take_id: i32,
        is_it: impl Fn(&TakeEntry) -> bool,
    ) -> Result<Option<EntryTarget>, RuntimeError> {
        let Some(entry) = self.take_entries(take_id)?.into_iter().find(is_it) else {
            return Ok(None);
        };
        let facet = self.review()?;
        Ok(facet
            .takes
            .iter()
            .filter(|&(_, take)| *take == take_id)
            .filter_map(|(handle, _)| EntryKey::parse(handle))
            .find(|key| key.alias() == entry.alias)
            .map(|key| EntryTarget { take_id, key }))
    }
}
