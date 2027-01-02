//! `meta/specs/requirements/align-review.fsl` と、確認キューの実装。
//!
//! エントリ `e` は、収録音階で見分ける行1つの採用テイクから切り出した、すべての綴りに当てる。
//! 綴り1つだけに当てると確認の見積もりが上限（`REVIEW_BUDGET`）に届かず、
//! `budget_exceeded_*` を実装が受理できない。 1テイクで上限を超えるだけの綴りを置く（[`cuts`]）。
//! 1つの手は全部の綴りに送り、答えと結果が割れたら故障として落とす。
//!
//! スロットは1エントリに2つで、製品の5値より少ない（ASSUME-4）。 どの2つに当てるかを綴りごとに
//! ずらして、5値のすべてを通す。 当てなかった3つには人が触れないので、固定も人の値も付かない
//! ことを見る。
//!
//! つなぎ先は `ReviewQueue`・`koeru_runtime::review::load`・`koeru_app_lib::review`・台帳。
//! 1手ごとに台帳から組み直すので、書き戻しの漏れも落ちる。 `Studio` は通さない
//! （`DEC-3Q4MW2`）。
//!
//! ## action と、製品でそれを呼ぶところ
//!
//! 「無い」は、遷移は `ReviewQueue` にあるが、製品のどこからも呼んでいないもの。 ここで緑でも、
//! 製品がその振る舞いをするとは言えない。
//!
//! | action | `ReviewQueue` | 製品で呼ぶところ |
//! |---|---|---|
//! | `estimate_confident` | `estimate_confident` | 無い。 推定した値はすべて確認待ちに入る |
//! | `estimate_low_confidence` | `estimate_low_confidence` | 無い。 新しいテイクの行を `put_oto` で足すと、台帳の既定が確認待ちにする（`reset` で見る） |
//! | `text_deviation` | `text_deviation` | 無い。 アライナが断り、エントリそのものを作らない |
//! | `validation_unrepairable` | `validation_unrepairable` | `Studio::validate_otos` |
//! | `human_edit` | `human_edit` | `Studio::edit_oto_value` |
//! | `revert_to_auto` | `revert_to_auto` | `Studio::revert_oto_value`。 続けて推定し直す |
//! | `import_external_edit` | `import_external_edit` | 無い。 外で変わった `oto.ini` を読む口が無い |
//! | `re_estimate` | `re_estimate` | `Studio::re_estimate_take` |
//! | `confirm` | `confirm` | `Studio::confirm_entry` |
//! | `confirm_all` | `confirm_all` | `Studio::confirm_all_entries` |
//! | `rerecord` | `rerecord` | `Studio::rerecord_entry` |
//! | `budget_exceeded_to_batch` | `switch_to_batch` | `Studio::switch_review_mode` |
//! | `budget_exceeded_to_rerecord` | `switch_to_rerecord` | `Studio::switch_review_mode` |
//! | `export` | `export` | `Studio::export_otos` |
//!
//! ## アダプタが数えるもの
//!
//! 残りの欄は台帳から読む。
//!
//! | 欄 | 理由 |
//! |---|---|
//! | `auto_pass` | 直前の手が再推定だったかは、仕様が `INV-7GK2P2` を書くための欄。 実装は持たない |
//!
//! `over_budget` は台帳から読むが、書く値を決めるのは `ReviewQueue` ではなく呼び出し側
//! （製品では `Studio`、ここでは `Fixture::save_mode`）。 `Studio` が書き間違えても、
//! ここでは落ちない。

mod spec;

use std::collections::HashMap;
use std::io::{self, BufRead, Write};
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};

use fsl_testgen_rust::{Adapter, AdapterError, Object, Outcome, Rejection, wire};
use koeru_app_lib::review;
use koeru_core::db::{FinalizedTake, Ledger, ReviewEntryRow, ReviewStateRow, SessionSnapshot};
use koeru_model::alias::Method;
use koeru_model::confidence::Confidence;
use koeru_model::inventory::{UnitSet, units};
use koeru_model::oto::Oto;
use koeru_model::presamp::Rules;
use koeru_model::reclist::Row;
use koeru_model::review::{EntryState, REVIEW_BUDGET, ReviewError, ReviewMode, ReviewQueue, Slot};
use koeru_runtime::review::{EntryKey, PER_ITEM};
use serde_json::{Value, json};

use crate::Conformance;

pub const CONFORMANCE: Conformance = Conformance {
    name: "align-review",
    spec: &spec::SPEC,
    spec_path: "meta/specs/requirements/align-review.fsl",
    excluded_path: "crates/koeru-conformance/src/align_review/excluded.txt",
    depth: 4,
    exclusions: &[],
    procedures: &[],
    serve,
};

/// エントリごとの収録音階（MIDI）。 並びが仕様の `Entry` の番号。 綴りは2つとも同じ。
const TONES: [i32; 2] = [60, 62];
/// 仕様の `VALUES`。
const VALUES: usize = 2;
/// 時刻は判定に使わない。
const AT: &str = "2000-01-01T00:00:00Z";

const REFUSED: Outcome = Outcome::Rejected(Some(Rejection::RequiresFailed));

type Result<T> = std::result::Result<T, AdapterError>;

/// 台帳はファイルに置かないので、作業場所は使わない。
fn serve(_: &Path, input: &mut dyn BufRead, output: &mut dyn Write) -> io::Result<()> {
    let spare = Arc::default();
    let connect = || AlignReview {
        fixture: None,
        spare: Arc::clone(&spare),
        auto_pass: false,
    };
    wire::serve(&spec::SPEC, connect, input, output)
}

/// 仕様の `Val`。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Origin {
    Unset,
    Auto,
    Human,
}

impl Origin {
    const ALL: [Self; 3] = [Self::Unset, Self::Auto, Self::Human];

    const fn as_val(self) -> u64 {
        match self {
            Self::Unset => 0,
            Self::Auto => 1,
            Self::Human => 2,
        }
    }

    /// `slot` に置く数。 スロットごとに違うので、別のスロットへ書いた値は読み戻せない。
    const fn ms(self, slot: Slot) -> f64 {
        let slot = match slot {
            Slot::Offset => 1.0,
            Slot::Consonant => 2.0,
            Slot::Cutoff => 3.0,
            Slot::Preutterance => 4.0,
            Slot::Overlap => 5.0,
        };
        let origin = match self {
            Self::Unset => 0.0,
            Self::Auto => 10.0,
            Self::Human => 20.0,
        };
        origin + slot
    }

    fn oto(self) -> Oto {
        Oto {
            offset_ms: self.ms(Slot::Offset),
            consonant_ms: self.ms(Slot::Consonant),
            cutoff_ms: self.ms(Slot::Cutoff),
            preutterance_ms: self.ms(Slot::Preutterance),
            overlap_ms: self.ms(Slot::Overlap),
        }
    }

    fn read(slot: Slot, oto: &Oto) -> Result<Self> {
        let ms = slot.get(oto);
        Self::ALL
            .into_iter()
            .find(|o| o.ms(slot).total_cmp(&ms).is_eq())
            .ok_or_else(|| AdapterError::caused("置いた覚えの無い値がある", &(slot, ms)))
    }
}

/// 仕様の action を確認キューに送り、台帳の状態を仕様の欄で返す。
#[derive(Default)]
pub struct AlignReview {
    fixture: Option<Fixture>,
    /// 使い終わった台帳。 `reset` のたびに作ると、移行を当てる時間が場面の数だけ積もる。
    spare: Arc<Mutex<Option<Fixture>>>,
    /// 直前に受理した手が再推定か。
    auto_pass: bool,
}

impl std::fmt::Debug for AlignReview {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AlignReview").finish_non_exhaustive()
    }
}

impl Drop for AlignReview {
    fn drop(&mut self) {
        *self.spare.lock().unwrap_or_else(PoisonError::into_inner) = self.fixture.take();
    }
}

impl Adapter for AlignReview {
    fn reset(&mut self) -> Result<()> {
        let spare = self
            .spare
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        let mut fixture = match self.fixture.take().or(spare) {
            Some(f) => f,
            None => Fixture::create()?,
        };
        fixture.rewind()?;
        self.fixture = Some(fixture);
        self.auto_pass = false;
        Ok(())
    }

    fn step(&mut self, action: &str, params: &Object) -> Result<Outcome> {
        let fixture = self
            .fixture
            .as_mut()
            .ok_or_else(|| AdapterError::new("reset が済んでいない"))?;
        let number = |name: &str, below: usize| {
            params
                .get(name)
                .and_then(Value::as_u64)
                .and_then(|n| usize::try_from(n).ok())
                .filter(|n| *n < below)
                .ok_or_else(|| AdapterError::caused("引数が範囲の番号ではない", &params))
        };
        let entry = || number("e", TONES.len());
        let slot = || {
            let s = number("s", TONES.len() * VALUES)?;
            Ok((s / VALUES, s % VALUES))
        };
        let low = Confidence {
            sharpness: 0.0,
            ..Confidence::full()
        };
        let outcome = match action {
            "estimate_confident" => fixture.on_entry(entry()?, |q, cut| {
                q.estimate_confident(&cut.key, Confidence::full())
            }),
            "estimate_low_confidence" => {
                fixture.on_entry(entry()?, |q, cut| q.estimate_low_confidence(&cut.key, low))
            }
            "text_deviation" => fixture.on_entry(entry()?, |q, cut| q.text_deviation(&cut.key)),
            "validation_unrepairable" => {
                fixture.on_entry(entry()?, |q, cut| q.validation_unrepairable(&cut.key))
            }
            "human_edit" => {
                let (e, v) = slot()?;
                fixture.on_entry(e, |q, cut| {
                    let slot = cut.slots[v];
                    q.human_edit(&cut.key, slot, Origin::Human.ms(slot))
                })
            }
            "revert_to_auto" => {
                let (e, v) = slot()?;
                fixture.on_entry(e, |q, cut| q.revert_to_auto(&cut.key, cut.slots[v]))
            }
            "import_external_edit" => {
                let (e, v) = slot()?;
                fixture.on_entry(e, |q, cut| {
                    let slot = cut.slots[v];
                    q.import_external_edit(&cut.key, slot, Origin::Human.ms(slot))
                })
            }
            "re_estimate" => fixture.re_estimate(entry()?),
            "confirm" => fixture.on_entry(entry()?, |q, cut| q.confirm(&cut.key)),
            "confirm_all" => fixture.confirm_all(),
            "rerecord" => fixture.on_entry(entry()?, |q, cut| q.rerecord(&cut.key)),
            "budget_exceeded_to_batch" => fixture.on_queue(ReviewQueue::switch_to_batch),
            "budget_exceeded_to_rerecord" => fixture.on_queue(ReviewQueue::switch_to_rerecord),
            "export" => fixture.on_queue(ReviewQueue::export),
            _ => Err(AdapterError::new("知らない action")),
        }?;
        if outcome == Outcome::Accepted {
            self.auto_pass = action == "re_estimate";
        }
        Ok(outcome)
    }

    fn observe(&mut self) -> Result<Object> {
        let auto_pass = self.auto_pass;
        let mut state = self
            .fixture
            .as_mut()
            .ok_or_else(|| AdapterError::new("reset が済んでいない"))?
            .observe()?;
        state.insert("auto_pass".to_owned(), json!(auto_pass));
        Ok(state)
    }
}

/// 切り出し1つ。
struct Cut {
    key: String,
    /// 仕様のスロットを当てる値。
    slots: [Slot; VALUES],
}

/// 採用テイクが1つずつある2行の台帳。
struct Fixture {
    ledger: Ledger,
    /// エントリごとの切り出し。
    entries: [Vec<Cut>; TONES.len()],
    /// 始まりの行。
    initial: Vec<ReviewEntryRow>,
}

fn fault<E: std::fmt::Debug>(at: &'static str) -> impl FnOnce(E) -> AdapterError {
    move |e| AdapterError::caused(at, &e)
}

/// キューの答え。 指したエントリが無いのは断りではなく、つなぎ方の誤り。
fn answer(result: std::result::Result<(), ReviewError>) -> Result<Outcome> {
    match result {
        Ok(()) => Ok(Outcome::Accepted),
        Err(ReviewError::NoSuchEntry) => Err(AdapterError::new("置いたエントリがキューに無い")),
        Err(
            ReviewError::AlreadyExported
            | ReviewError::WrongState
            | ReviewError::NotIndividualMode
            | ReviewError::BudgetNotExceeded
            | ReviewError::ReviewPending
            | ReviewError::NotPinned
            | ReviewError::Pinned,
        ) => Ok(REFUSED),
    }
}

/// 1テイクに置く綴りの数。 1テイクぶんの確認だけで上限を超える最少の数。
fn cuts() -> usize {
    let within = REVIEW_BUDGET.as_millis() / PER_ITEM.as_millis();
    usize::try_from(within)
        .unwrap_or(usize::MAX)
        .saturating_add(1)
}

impl Fixture {
    fn create() -> Result<Self> {
        let mut units = units(UnitSet::Core);
        if units.len() < cuts() {
            return Err(AdapterError::new("1行の綴りでは、確認の上限を超えられない"));
        }
        units.truncate(cuts());
        let list = [Row {
            id: "all".to_owned(),
            text: "all".to_owned(),
            units,
            file_stem: "all".to_owned(),
        }];
        let mut ledger = Ledger::open_in_memory().map_err(fault("台帳を作る"))?;
        ledger
            .install_reclist_for_tones(
                &list,
                &Rules::builtin(UnitSet::Core),
                Method::Single,
                Some("single"),
                &TONES,
            )
            .map_err(fault("録音リストを入れる"))?;
        let session_id = ledger
            .start_session(&SessionSnapshot {
                started_at: AT.to_owned(),
                device_id: "conformance".to_owned(),
                sample_rate_hz: 44_100,
                channels: 1,
                effects_state: "clean".to_owned(),
                route: "conformance".to_owned(),
                source_channel: 0,
                master_rate_hz: 44_100,
                resampler: "conformance".to_owned(),
                upstream_conversion: "unknown".to_owned(),
            })
            .map_err(fault("収録セッションを始める"))?;

        let rows = ledger.row_tones().map_err(fault("行を読む"))?;
        let mut entries: [Vec<Cut>; TONES.len()] = Default::default();
        let mut initial = Vec::new();
        for (tone, entry) in TONES.into_iter().zip(&mut entries) {
            let (row_id, _) = rows
                .iter()
                .find(|(_, t)| **t == tone)
                .ok_or_else(|| AdapterError::new("作った行が無い"))?;
            let take_id = ledger
                .commit_take(&FinalizedTake {
                    row_id: row_id.clone(),
                    session_id,
                    rel_path: format!("audio/{row_id}.wav"),
                    frames: 44_100,
                    recorded_at: AT.to_owned(),
                })
                .map_err(fault("テイクを確定する"))?;
            ledger
                .adopt_take(row_id, take_id)
                .map_err(fault("テイクを採用する"))?;
            let aliases = ledger
                .owned_aliases_of_row(row_id)
                .map_err(fault("綴りを読む"))?;
            for (i, alias) in aliases.into_iter().enumerate() {
                ledger
                    .put_oto(take_id, &alias, &Origin::Unset.oto(), 1.0, None, false)
                    .map_err(fault("5値を置く"))?;
                entry.push(Cut {
                    key: EntryKey::new(tone, alias.as_str()).handle(),
                    slots: std::array::from_fn(|v| Slot::ALL[(i + v) % Slot::ALL.len()]),
                });
                initial.push(ReviewEntryRow {
                    take_id,
                    alias,
                    oto: Origin::Unset.oto(),
                    state: EntryState::NotEstimated.as_str().to_owned(),
                    pinned: [false; 5],
                });
            }
        }

        let mut fixture = Self {
            ledger,
            entries,
            initial,
        };
        // 製品はここで確認待ちに入る（`OBL-SC0NM9`）。 仕様の始まりへは `rewind` が戻す。
        let (queue, _) = fixture.load()?;
        if queue.all().any(|(_, e)| e.state != EntryState::InQueue) {
            return Err(AdapterError::new(
                "推定した値を置いたのに、確認待ちに入らない",
            ));
        }
        Ok(fixture)
    }

    /// 仕様の始まりへ戻す。 手が触るのは、ここで書く2つの表だけ。
    fn rewind(&mut self) -> Result<()> {
        self.ledger
            .put_review_entries(&self.initial)
            .map_err(fault("エントリを戻す"))?;
        self.ledger
            .put_review_state(&ReviewStateRow {
                mode: ReviewMode::Individual.as_str().to_owned(),
                over_budget: false,
                exported: false,
            })
            .map_err(fault("進み方を戻す"))
    }

    /// 開き直したときと同じ、台帳から組んだキュー。
    fn load(&mut self) -> Result<(ReviewQueue, HashMap<String, i32>)> {
        review::load(&mut self.ledger).map_err(fault("キューを組み直す"))
    }

    /// エントリ `e` の切り出しすべてに同じ手を送る。 断ったら何も書かない。
    fn transition(
        &self,
        queue: &mut ReviewQueue,
        e: usize,
        mut f: impl FnMut(&mut ReviewQueue, &Cut) -> std::result::Result<(), ReviewError>,
    ) -> Result<Outcome> {
        let mut answers = self.entries[e].iter().map(|cut| answer(f(queue, cut)));
        let first = answers
            .next()
            .ok_or_else(|| AdapterError::new("エントリに切り出しが無い"))??;
        for other in answers {
            if other? != first {
                return Err(AdapterError::new("同じ手への答えが、切り出しごとに違う"));
            }
        }
        Ok(first)
    }

    /// 書き方は `koeru_runtime::review::change_entry` と同じで、1件ずつ書く。
    fn on_entry(
        &mut self,
        e: usize,
        f: impl FnMut(&mut ReviewQueue, &Cut) -> std::result::Result<(), ReviewError>,
    ) -> Result<Outcome> {
        let (mut queue, takes) = self.load()?;
        let outcome = self.transition(&mut queue, e, f)?;
        if outcome == Outcome::Accepted {
            for cut in &self.entries[e] {
                let (take_id, alias) = target(&takes, &cut.key)?;
                let entry = queue
                    .get(&cut.key)
                    .ok_or_else(|| AdapterError::new("動かしたエントリがキューに無い"))?;
                review::save_entry(&mut self.ledger, take_id, &alias, entry)
                    .map_err(fault("エントリを書く"))?;
            }
        }
        Ok(outcome)
    }

    /// 書き方は `Studio::admit_re_estimate` と同じで、テイクの全部を一度に書く。
    fn re_estimate(&mut self, e: usize) -> Result<Outcome> {
        let (mut queue, takes) = self.load()?;
        let outcome = self.transition(&mut queue, e, |q, cut| {
            q.re_estimate(&cut.key, Origin::Auto.oto(), Confidence::full())
        })?;
        if outcome == Outcome::Accepted {
            let rows = rows(&queue, &takes, |key| {
                self.entries[e].iter().any(|cut| cut.key == key)
            })?;
            self.save_rows(&rows)?;
        }
        Ok(outcome)
    }

    /// 書き方は `koeru_runtime::review::confirm_pending` と同じ。
    fn confirm_all(&mut self) -> Result<Outcome> {
        let (mut queue, takes) = self.load()?;
        let outcome = answer(queue.confirm_all().map(drop))?;
        if outcome == Outcome::Accepted {
            self.save_rows(&rows(&queue, &takes, |_| true)?)?;
            self.save_mode(&queue)?;
        }
        Ok(outcome)
    }

    /// キュー全体の進み方だけを動かす手。
    fn on_queue(
        &mut self,
        f: impl FnOnce(&mut ReviewQueue) -> std::result::Result<(), ReviewError>,
    ) -> Result<Outcome> {
        let (mut queue, _) = self.load()?;
        let outcome = answer(f(&mut queue))?;
        if outcome == Outcome::Accepted {
            self.save_mode(&queue)?;
        }
        Ok(outcome)
    }

    fn save_rows(&mut self, rows: &[ReviewEntryRow]) -> Result<()> {
        self.ledger
            .put_review_entries(rows)
            .map_err(fault("エントリをまとめて書く"))
    }

    /// 上限を超えたかは、キューから読めない。 `Studio` と同じく、個別確認をやめたかで書く。
    fn save_mode(&mut self, queue: &ReviewQueue) -> Result<()> {
        let over_budget = queue.mode() != ReviewMode::Individual;
        review::save_mode(&mut self.ledger, queue, over_budget).map_err(fault("進み方を書く"))
    }

    fn observe(&mut self) -> Result<Object> {
        let (queue, _) = self.load()?;
        let saved = self.ledger.review_state().map_err(fault("進み方を読む"))?;

        let (mut pinned, mut value, mut entry) = (Object::new(), Object::new(), Object::new());
        for (e, cuts) in self.entries.iter().enumerate() {
            let mut seen = None;
            for cut in cuts {
                let now = Seen::of(&queue, cut)?;
                if *seen.get_or_insert(now) != now {
                    return Err(AdapterError::new("同じテイクの切り出しの状態が揃わない"));
                }
            }
            let seen = seen.ok_or_else(|| AdapterError::new("エントリに切り出しが無い"))?;
            entry.insert(
                e.to_string(),
                json!(match seen.state {
                    EntryState::NotEstimated => "NotEstimated",
                    EntryState::AutoConfirmed => "AutoConfirmed",
                    EntryState::InQueue => "InQueue",
                    EntryState::Blocked => "Blocked",
                }),
            );
            for (v, (pin, origin)) in seen.values.into_iter().enumerate() {
                let s = (e * VALUES + v).to_string();
                pinned.insert(s.clone(), json!(pin));
                value.insert(s, json!(origin.as_val()));
            }
        }
        let mode = match queue.mode() {
            ReviewMode::Individual => "Individual",
            ReviewMode::Batch => "Batch",
            ReviewMode::SuggestRerecord => "SuggestRerecord",
        };
        Ok(Object::from_iter([
            ("pinned".to_owned(), Value::Object(pinned)),
            ("value".to_owned(), Value::Object(value)),
            ("entry".to_owned(), Value::Object(entry)),
            ("mode".to_owned(), json!(mode)),
            ("over_budget".to_owned(), json!(saved.over_budget)),
            ("exported".to_owned(), json!(queue.is_exported())),
        ]))
    }
}

/// 切り出し1つの、仕様に出る状態。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Seen {
    state: EntryState,
    /// 固定されているかと、誰の値か。
    values: [(bool, Origin); VALUES],
}

impl Seen {
    fn of(queue: &ReviewQueue, cut: &Cut) -> Result<Self> {
        let e = queue
            .get(&cut.key)
            .ok_or_else(|| AdapterError::new("置いたエントリがキューに無い"))?;
        for slot in Slot::ALL.into_iter().filter(|s| !cut.slots.contains(s)) {
            if e.is_pinned(slot) || Origin::read(slot, &e.oto)? == Origin::Human {
                return Err(AdapterError::caused("触っていない値が動いた", &slot));
            }
        }
        let mut values = [(false, Origin::Unset); VALUES];
        for (value, slot) in values.iter_mut().zip(cut.slots) {
            *value = (e.is_pinned(slot), Origin::read(slot, &e.oto)?);
        }
        Ok(Self {
            state: e.state,
            values,
        })
    }
}

/// キューのうち、鍵が `wanted` に合うものを台帳の行にする。
fn rows(
    queue: &ReviewQueue,
    takes: &HashMap<String, i32>,
    wanted: impl Fn(&str) -> bool,
) -> Result<Vec<ReviewEntryRow>> {
    queue
        .all()
        .filter(|(key, _)| wanted(key))
        .map(|(key, e)| {
            let (take_id, alias) = target(takes, key)?;
            Ok(ReviewEntryRow {
                take_id,
                alias,
                oto: e.oto,
                state: e.state.as_str().to_owned(),
                pinned: e.pins(),
            })
        })
        .collect()
}

/// 鍵が指す、台帳の行。
fn target(takes: &HashMap<String, i32>, key: &str) -> Result<(i32, String)> {
    let take_id = takes
        .get(key)
        .copied()
        .ok_or_else(|| AdapterError::new("エントリを持つテイクが無い"))?;
    let alias = EntryKey::parse(key)
        .ok_or_else(|| AdapterError::new("鍵を読めない"))?
        .alias()
        .to_owned();
    Ok((take_id, alias))
}
