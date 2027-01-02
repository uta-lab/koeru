//! 確認と編集の操作。 キューで遷移を判定し、通ったものだけを台帳へ書く。
//!
//! `koeru-app` の `Studio` の手と GraphQL が同じ関数を通る。

use std::collections::HashMap;

use koeru_core::db::{Ledger, LedgerError, OtoEntry, ReviewEntryRow, ReviewStateRow};
use koeru_failure::{Action, Class, Failure, Outcome};
use koeru_formats::wav::MASTER_RATE_HZ;
use koeru_model::oto::{Oto, Violation};
use koeru_model::review::{Entry, ReviewError, ReviewMode, ReviewQueue, Slot};
use koeru_model::validate;

use super::{EntryKey, load};
use crate::ProjectLease;
use crate::host::{Applied, Based, HostFailure};

/// 確認の操作が通らなかった理由。
#[derive(Debug, thiserror::Error)]
pub enum ReviewOpError {
    /// 状態機械の遷移の条件を満たしていない。
    #[error(transparent)]
    Refused(#[from] ReviewError),

    /// 台帳を読めないか書けない。
    #[error(transparent)]
    Ledger(#[from] LedgerError),
}

impl Failure for ReviewOpError {
    fn code(&self) -> &'static str {
        match self {
            Self::Refused(e) => e.code(),
            Self::Ledger(e) => e.code(),
        }
    }

    fn class(&self) -> Class {
        match self {
            Self::Refused(e) => e.class(),
            Self::Ledger(e) => e.class(),
        }
    }

    fn action(&self) -> Action {
        match self {
            Self::Refused(e) => e.action(),
            Self::Ledger(e) => e.action(),
        }
    }

    fn outcome(&self) -> Outcome {
        match self {
            Self::Refused(e) => e.outcome(),
            Self::Ledger(e) => e.outcome(),
        }
    }
}

/// 断りを値に分ける。 [`crate::host::write`] へ渡す形。
///
/// # Errors
///
/// 台帳の失敗。
pub fn denied<T>(done: Result<T, ReviewOpError>) -> Result<Result<T, ReviewError>, LedgerError> {
    match done {
        Ok(value) => Ok(Ok(value)),
        Err(ReviewOpError::Refused(e)) => Ok(Err(e)),
        Err(ReviewOpError::Ledger(e)) => Err(e),
    }
}

/// エントリ1件への操作。
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum EntryChange {
    /// 確かめて確定する（`OBL-ACQ1GX`）。
    Confirm,
    /// 値を直さずに録り直す（`OBL-8XMT2S`）。
    Rerecord,
    /// 値を `oto.ini` と同じ相対のミリ秒で入れる。 左ブランクを入れると、ほかの値の位置も動く。
    SetValue { slot: Slot, value_ms: f64 },
    /// 境界をテイク先頭からの標本位置へ動かす。 ほかの値の位置は変わらない（`DEC-VGD9QK`）。
    Move { slot: Slot, position: i64 },
    /// 固定を解く（`OBL-1KF4J4`）。 自動の値に戻すのは、呼び側の推定し直し。
    Revert { slot: Slot },
}

/// エントリ1件を動かして、結果を台帳へ書く。 返るのは、[`EntryChange::Move`] のあとの値に残る
/// 制約違反（`REQ-0SYJPZ`。 違反があっても受け取る）。 ほかの操作では空。
///
/// `handle` は [`EntryKey::handle`]。 `take` を渡すと、採用しているテイクがそれでなければ
/// 「無い」と断る。 非採用のテイクを指したのに、同じ綴りの別のテイクを書き換えない。
///
/// # Errors
///
/// 遷移の条件を満たしていない、台帳を読めないか書けない。
pub fn change_entry(
    ledger: &mut Ledger,
    handle: &str,
    take: Option<i32>,
    change: EntryChange,
) -> Result<Vec<Violation>, ReviewOpError> {
    let (mut q, takes) = load(ledger)?;
    let owner = takes.get(handle).copied();
    if take.is_some() && take != owner {
        return Err(ReviewError::NoSuchEntry.into());
    }
    let mut file_len_ms = None;
    match change {
        EntryChange::Confirm => q.confirm(handle)?,
        EntryChange::Rerecord => q.rerecord(handle)?,
        EntryChange::SetValue { slot, value_ms } => q.human_edit(handle, slot, value_ms)?,
        EntryChange::Move { slot, position } => {
            let frames = match owner {
                Some(t) => ledger.take(t)?.map_or(0, |t| t.frames),
                None => 0,
            };
            let len_ms = ms_of(frames);
            file_len_ms = Some(len_ms);
            // 左ブランクは標本の間にもある。 同じ標本へ置いた値は同じ位置にする。 端数だけ手前に
            // 置くと負の値になり、見た目は重なっているのに書き出しの前の検証が止める。
            let offset_ms = q
                .get(handle)
                .map(|e| e.oto)
                .filter(|oto| slot != Slot::Offset && at_sample(oto.offset_ms) == position)
                .map(|oto| oto.offset_ms);
            let at_ms = offset_ms.unwrap_or_else(|| ms_of(position));
            q.human_move(handle, slot, at_ms, len_ms)?;
        }
        EntryChange::Revert { slot } => q.revert_to_auto(handle, slot)?,
    }
    let (Some(owner), Some(key), Some(entry)) = (owner, EntryKey::parse(handle), q.get(handle))
    else {
        return Err(ReviewError::NoSuchEntry.into());
    };
    save_entry(ledger, owner, key.alias(), entry)?;
    Ok(file_len_ms.map_or_else(Vec::new, |len| entry.oto.violations(len)))
}

/// マスターの標本の番号を、ファイル先頭からのミリ秒へ。
#[must_use]
pub fn ms_of(samples: i64) -> f64 {
    samples as f64 * 1000.0 / f64::from(MASTER_RATE_HZ)
}

/// [`ms_of`] の逆。 いちばん近い標本の番号。
fn at_sample(ms: f64) -> i64 {
    (ms * f64::from(MASTER_RATE_HZ) / 1000.0).round() as i64
}

/// 確認待ちをまとめて確定する（`OBL-2D74VR`）。 返るのは確定した件数。
///
/// 全件を1つのトランザクションで書く。 1件ずつ流すと、途中で落ちたときに
/// 「半分だけ確認済み」の台帳が残る。
///
/// # Errors
///
/// まとめて確認モードでない、書き出し済み、台帳を読めないか書けない。
pub fn confirm_pending(ledger: &mut Ledger) -> Result<usize, ReviewOpError> {
    let (mut q, takes) = load(ledger)?;
    let confirmed = q.confirm_all()?;
    let rows: Vec<ReviewEntryRow> = q
        .all()
        .filter_map(|(key, e)| {
            Some(ReviewEntryRow {
                take_id: *takes.get(key)?,
                alias: EntryKey::parse(key)?.alias,
                oto: e.oto,
                state: e.state.as_str().to_owned(),
                pinned: e.pins(),
            })
        })
        .collect();
    ledger.put_review_entries(&rows)?;
    save_mode(ledger, &q, q.mode() != ReviewMode::Individual)?;
    Ok(confirmed)
}

/// 個別確認をやめる（`OBL-2D74VR`, `INV-PA4P17`）。 個別確認へは戻れない。
///
/// # Errors
///
/// 上限を超えていない、書き出し済み、`to` が個別確認、台帳を読めないか書けない。
pub fn switch_mode(ledger: &mut Ledger, to: ReviewMode) -> Result<(), ReviewOpError> {
    let (mut q, _) = load(ledger)?;
    match to {
        ReviewMode::Batch => q.switch_to_batch()?,
        ReviewMode::SuggestRerecord => q.switch_to_rerecord()?,
        ReviewMode::Individual => return Err(ReviewError::WrongState.into()),
    }
    save_mode(ledger, &q, true)?;
    Ok(())
}

/// エントリ1件の状態と固定を台帳へ書く。
///
/// 3つを1つのトランザクションで書く（[`Ledger::put_review_entry`]）。
/// 途中で失敗すると、固定の無い人の値が残って次の再推定に消される。
///
/// # Errors
///
/// 台帳を書けない。
pub fn save_entry(
    ledger: &mut Ledger,
    take_id: i32,
    alias: &str,
    entry: &Entry,
) -> Result<(), LedgerError> {
    ledger.put_review_entry(
        take_id,
        alias,
        &entry.oto,
        entry.state.as_str(),
        entry.pins(),
    )
}

/// キュー全体の進み方を台帳へ書く。
///
/// # Errors
///
/// 台帳を書けない。
pub fn save_mode(
    ledger: &mut Ledger,
    q: &ReviewQueue,
    over_budget: bool,
) -> Result<(), LedgerError> {
    ledger.put_review_state(&ReviewStateRow {
        mode: q.mode().as_str().to_owned(),
        over_budget,
        exported: q.is_exported(),
    })
}

/// 書き出し前の検証（`REQ-JM8TNV`）で見た1件。 台帳はまだ変えていない。
#[derive(Debug)]
pub struct OtoCheck {
    pub entry: OtoEntry,
    /// 直したあとの5値。 直すところが無ければ、元のまま。
    pub repaired: Oto,
    /// 直しきれず、書き出しを止めるか。
    pub unrepairable: bool,
}

/// 採用テイクの5値を検証し、どう直すかを出す（`REQ-JM8TNV`）。 台帳は読むだけ。
///
/// # Errors
///
/// 台帳を読めない。
pub fn check_otos(ledger: &mut Ledger) -> Result<Vec<OtoCheck>, LedgerError> {
    let entries = ledger.adopted_otos()?;
    // 重複は WAV ごとに見る（`REQ-JM8TNV` (6)）。
    //
    // **全テイクのエイリアスを平らにして渡していた。** 別の WAV が同じ
    // エイリアスを持つのは重複ではないのに、両方を修復不能として止めていた。
    let mut by_take: HashMap<i32, Vec<&str>> = HashMap::new();
    for e in &entries {
        by_take.entry(e.take_id).or_default().push(&e.alias);
    }
    let duplicated: HashMap<i32, Vec<String>> = by_take
        .into_iter()
        .map(|(take, aliases)| {
            let found = validate::find_duplicate_aliases(&aliases);
            (take, found.into_iter().map(str::to_owned).collect())
        })
        .collect();

    Ok(entries
        .into_iter()
        .map(|entry| {
            // 長さは台帳が一緒に返す。1件ずつ引き直さない。
            let len_ms = ms_of(entry.frames);
            let twice = duplicated
                .get(&entry.take_id)
                .is_some_and(|v| v.contains(&entry.alias));
            let r = validate::repair(&entry.oto, len_ms, twice);

            // 固定した値は直さない（`REQ-SPXC84`, `INV-7GK2P2`）。
            //
            // **修復結果をそのまま書き戻していた。** 固定の印は残るので、
            // 画面は機械が動かした値を「手で決めました」と出していた。
            // 人が決めた値は人のもので、自動修復もそこには手を出せない。
            let mut repaired = entry.oto;
            let mut touches_pinned = false;
            for (i, slot) in Slot::ALL.into_iter().enumerate() {
                if entry.pinned[i] {
                    // 直したい値と違うなら、固定があるせいで直せていない。
                    touches_pinned |=
                        (slot.get(&r.oto) - slot.get(&entry.oto)).abs() > f64::EPSILON;
                } else {
                    slot.set(&mut repaired, slot.get(&r.oto));
                }
            }
            OtoCheck {
                entry,
                repaired,
                // 固定を避けたせいで違反が残るものも止める。 直せていないのに
                // 通すと、`REQ-JM8TNV` が塞いだはずの形のまま書き出される。
                unrepairable: !r.may_export() || touches_pinned,
            }
        })
        .collect())
}

/// 検証の結果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Validated {
    /// 直した件数。
    pub fixed: usize,
    /// 直せずに書き出しを止めたエントリの `(テイク, 綴り)`。
    pub blocked: Vec<(i32, String)>,
}

/// 書き出し前の検証（`REQ-JM8TNV`）。 直せるものは直して台帳へ書き戻し、直せないものは
/// そのエントリを書き出し阻止へ回す（`OBL-5YMBRK`）。
///
/// # Errors
///
/// 台帳を読めないか書けない、書き出し済みで阻止へ回せない。
pub fn validate_entries(ledger: &mut Ledger) -> Result<Validated, ReviewOpError> {
    let mut done = Validated {
        fixed: 0,
        blocked: Vec::new(),
    };
    // キューの鍵は（音高, 綴り）（[`load`]）。 止めるときは同じ鍵で引く。
    //
    // **素の綴りで引いていた。** 鍵が合わず `review.no_such_entry` になり、それを失敗として
    // 返すので、直せない違反が1件でもあると検証そのものが落ちていた。
    let tones = ledger.row_tones()?;
    let mut blocked_keys = Vec::new();
    for c in check_otos(ledger)? {
        let e = c.entry;
        if c.repaired != e.oto {
            done.fixed += 1;
            ledger.set_oto_value(e.take_id, &e.alias, &c.repaired)?;
        }
        if c.unrepairable {
            let tone = tones.get(&e.row_id).copied().unwrap_or_default();
            blocked_keys.push(EntryKey::new(tone, e.alias.as_str()));
            done.blocked.push((e.take_id, e.alias));
        }
    }

    // 移れるのは自動確定していたものだけ。 まだ確認待ちのものはそのままでも書き出しを
    // 塞いでいる（`INV-4Q5G7H`）ので、`WrongState` は失敗にしない。 それ以外は握り潰さない
    // ——台帳が書けなかったのを「遷移できなかった」と同じ顔で通すと、直せない違反が黙って消える。
    let (mut q, takes) = load(ledger)?;
    for key in &blocked_keys {
        let handle = key.handle();
        match q.validation_unrepairable(&handle) {
            Ok(()) => {}
            Err(ReviewError::WrongState) => continue,
            Err(e) => return Err(e.into()),
        }
        if let (Some(&take), Some(entry)) = (takes.get(&handle), q.get(&handle)) {
            save_entry(ledger, take, key.alias(), entry)?;
        }
    }
    Ok(done)
}

/// 操作が指すエントリ。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EntryTarget {
    pub take_id: i32,
    pub key: EntryKey,
}

/// 持つ側で走らせた意図の答え。
pub type Hosted<T> = Result<Applied<T>, HostFailure>;

/// 版を添える意図の、断りを値にした答え。
pub type Judged<T> = Hosted<Based<Result<T, ReviewError>>>;

/// 確認の意図の口。 実装は収録の状態を持つ側（`koeru-app`）が持つ。 確認キューの写しが
/// そこにあり、読み直さないと次の録音が直した値を引き継げない。
pub trait ReviewHost: Send + Sync + 'static {
    /// [`change_entry`]。 [`EntryChange::Revert`] は、続けてテイクを推定し直す。
    ///
    /// # Errors
    ///
    /// 貸与が切れている、台帳を扱えない。
    fn change_entry(
        &self,
        lease: ProjectLease,
        base: &str,
        entry: &EntryTarget,
        change: EntryChange,
    ) -> Judged<Vec<Violation>>;

    /// [`confirm_pending`]。
    ///
    /// # Errors
    ///
    /// [`Self::change_entry`] と同じ。
    fn confirm_pending(&self, lease: ProjectLease, base: &str) -> Judged<usize>;

    /// [`switch_mode`]。
    ///
    /// # Errors
    ///
    /// [`Self::change_entry`] と同じ。
    fn switch_mode(&self, lease: ProjectLease, to: ReviewMode) -> Hosted<Result<(), ReviewError>>;

    /// [`validate_entries`]。
    ///
    /// # Errors
    ///
    /// [`Self::change_entry`] と同じ。 書き出し済みで、直せないものを止められない。
    fn validate(&self, lease: ProjectLease) -> Hosted<Validated>;
}

#[cfg(test)]
mod tests {
    use koeru_core::db::koeru_oto;
    use koeru_model::review::EntryState;

    use super::super::tests::一件だけ入れた台帳;
    use super::*;

    const ALIAS: &str = "か";

    /// 1秒のテイクに、`state` のエントリを1件置く。 返るのは台帳とテイクと鍵。
    fn 置いた台帳(state: EntryState, consonant_ms: f64) -> (Ledger, i32, String) {
        let (mut l, take, row) = 一件だけ入れた台帳();
        let oto = koeru_oto::Oto {
            offset_ms: 100.0,
            consonant_ms,
            cutoff_ms: -300.0,
            preutterance_ms: 40.0,
            overlap_ms: 10.0,
        };
        l.put_oto(take, ALIAS, &oto, 0.5, None, false)
            .expect("書ける");
        let (q, _) = load(&mut l).expect("組める");
        let tone = l.row_tones().expect("引ける")[&row];
        let handle = EntryKey::new(tone, ALIAS).handle();
        let entry = q.get(&handle).expect("ある");
        l.put_review_entry(take, ALIAS, &entry.oto, state.as_str(), [false; 5])
            .expect("書ける");
        (l, take, handle)
    }

    fn 今の(l: &mut Ledger, handle: &str) -> Entry {
        load(l)
            .expect("組める")
            .0
            .get(handle)
            .expect("ある")
            .clone()
    }

    #[test]
    fn 動かした値だけを固定して台帳に残す() {
        let (mut l, take, handle) = 置いた台帳(EntryState::InQueue, 60.0);
        let before = 今の(&mut l, &handle).oto;
        let to = EntryChange::Move {
            slot: Slot::Offset,
            position: 4_851,
        };
        let left = change_entry(&mut l, &handle, Some(take), to).expect("動かせる");
        assert_eq!(left, []);
        let after = 今の(&mut l, &handle);
        assert_eq!(after.pins(), [true, false, false, false, false]);
        let frames = 44_100;
        let mut want = before.positions(frames, MASTER_RATE_HZ);
        want[0] = 4_851;
        assert_eq!(after.oto.positions(frames, MASTER_RATE_HZ), want);
    }

    /// 左ブランクが標本の間にあっても、同じ標本へ重ねた値は止められない。
    #[test]
    fn 左ブランクと同じ標本へ置いた値は違反にならない() {
        let (mut l, take, handle) = 置いた台帳(EntryState::AutoConfirmed, 60.0);
        let mut oto = 今の(&mut l, &handle).oto;
        // 4414.41 標本目。 4414 標本目は、これより手前。
        oto.offset_ms = 100.1;
        l.put_review_entry(
            take,
            ALIAS,
            &oto,
            EntryState::AutoConfirmed.as_str(),
            [false; 5],
        )
        .expect("書ける");
        let to = EntryChange::Move {
            slot: Slot::Preutterance,
            position: 4_414,
        };
        let left = change_entry(&mut l, &handle, Some(take), to).expect("動かせる");
        assert_eq!(left, []);
        assert_eq!(今の(&mut l, &handle).oto.preutterance_ms, 0.0);
        let done = validate_entries(&mut l).expect("検証できる");
        assert_eq!(done.blocked, []);
    }

    /// 端に置いて固定した右ブランクは、左ブランクを動かしても検証で止まらない。
    #[test]
    fn 末尾に固定した右ブランクは左ブランクを動かしても止まらない() {
        let (mut l, take, handle) = 置いた台帳(EntryState::AutoConfirmed, 60.0);
        let mut moved = |slot, position| {
            let to = EntryChange::Move { slot, position };
            change_entry(&mut l, &handle, Some(take), to).expect("動かせる");
        };
        moved(Slot::Cutoff, 44_100);
        for position in (1..8_000).step_by(401) {
            moved(Slot::Offset, position);
        }
        let done = validate_entries(&mut l).expect("検証できる");
        assert_eq!(done.blocked, []);
    }

    #[test]
    fn 採用しているテイクが違えば触らない() {
        let (mut l, take, handle) = 置いた台帳(EntryState::InQueue, 60.0);
        let before = l.revision().expect("引ける");
        for (handle, take) in [(handle.as_str(), Some(take + 1)), ("鍵ではない", None)] {
            let refused = change_entry(&mut l, handle, take, EntryChange::Confirm);
            assert!(
                matches!(
                    refused,
                    Err(ReviewOpError::Refused(ReviewError::NoSuchEntry))
                ),
                "{refused:?}"
            );
        }
        assert_eq!(l.revision().expect("引ける"), before);
    }

    #[test]
    fn 断りは台帳の失敗と分けて値にする() {
        let (mut l, take, handle) = 置いた台帳(EntryState::AutoConfirmed, 60.0);
        let refused = denied(change_entry(
            &mut l,
            &handle,
            Some(take),
            EntryChange::Confirm,
        ));
        assert_eq!(refused.expect("台帳は読める"), Err(ReviewError::WrongState));
    }

    /// 固定した値は直さず、止める（`REQ-SPXC84`, `INV-7GK2P2`）。
    #[test]
    fn 検証は固定した値を直さず止める() {
        let (mut l, take, handle) = 置いた台帳(EntryState::AutoConfirmed, 10.0);
        let broken = 今の(&mut l, &handle).oto;
        let pins = [false, true, false, false, false];
        let state = EntryState::AutoConfirmed.as_str();
        l.put_review_entry(take, ALIAS, &broken, state, pins)
            .expect("書ける");
        let done = validate_entries(&mut l).expect("検証できる");
        assert_eq!(
            done,
            Validated {
                fixed: 0,
                blocked: vec![(take, ALIAS.to_owned())],
            }
        );
        let after = 今の(&mut l, &handle);
        assert_eq!(after.state, EntryState::Blocked);
        assert_eq!(after.oto, broken);
    }

    #[test]
    fn 検証は固定していない値を直す() {
        let (mut l, _, handle) = 置いた台帳(EntryState::AutoConfirmed, 10.0);
        let done = validate_entries(&mut l).expect("検証できる");
        assert_eq!((done.fixed, done.blocked.len()), (1, 0));
        let after = 今の(&mut l, &handle);
        assert_eq!(after.state, EntryState::AutoConfirmed);
        assert!((after.oto.consonant_ms - 40.0).abs() < 1e-9);
    }
}
