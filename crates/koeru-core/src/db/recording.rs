//! 収録の面（`meta/specs/application/schema/recording.graphql`）が引く読み。
//!
//! 書き手（[`Ledger`]）と読み取り専用のスナップショット（[`LedgerSnapshot`]）の両方から
//! 同じ手順で読む。 旧コマンドは書き手から、GraphQL の読みはスナップショットから入る。

use std::collections::{BTreeMap, BTreeSet};

use diesel::prelude::*;
use diesel::sqlite::SqliteConnection;
use koeru_model::guide::GuideTempo;
use koeru_model::id::SubbankId;
use koeru_model::subbank::Cells;

use super::intent::CaptureIntent;
use super::subbank::SubbankRecord;
use super::{Ledger, LedgerRead, LedgerSnapshot, Result, RowState, db, guide, intent, subbank};
use crate::inventory::{UnitSet, units};
use crate::order::Mode;
use crate::reclist::Row as ReclistRow;
use crate::schema::{adopted_takes, recording_order, rows, sessions, takes};

/// 録る順と行の並びに要る読み。 [`LedgerRead`] に、収録の面だけが使うものを足す。
pub trait RecordingRead: LedgerRead {
    /// いまの録る順（`REQ-H7KYYF`）。 `(モード, 本人が明示的に選んだか)`。
    ///
    /// # Errors
    ///
    /// 台帳を読めない。
    fn recording_order(&mut self) -> Result<(Mode, bool)>;

    /// 除外していない行を、録音リストの行の形で。 `(枠, 行)` を正準順に。
    ///
    /// # Errors
    ///
    /// 台帳を読めない。
    fn listed_rows(&mut self, set: UnitSet) -> Result<Vec<(SubbankId, ReclistRow)>>;

    /// 枠の、まだ採用テイクの無い行を、録音リストの行の形で。 除外した行は入らない。
    ///
    /// # Errors
    ///
    /// 台帳を読めない。
    fn unrecorded_rows_of(&mut self, id: SubbankId, set: UnitSet) -> Result<Vec<ReclistRow>>;

    /// 未収録の行のうち、正準順で最も早いもの。 枠を指すと、その枠の中だけで。
    ///
    /// # Errors
    ///
    /// 台帳を読めない。
    fn first_unrecorded_row(&mut self, id: Option<SubbankId>) -> Result<Option<(String, String)>>;

    /// 音高ごとの `(録り終えた行, その音高の行の総数)`（`REQ-M5YW6F`）。
    ///
    /// # Errors
    ///
    /// 台帳を読めない。
    fn progress_by_tone(&mut self) -> Result<BTreeMap<i32, (usize, usize)>>;

    /// まだ採用テイクが無い行の数。 除外した行も数える。
    ///
    /// # Errors
    ///
    /// 台帳を読めない。
    fn remaining_rows(&mut self) -> Result<u64>;

    /// 最後に使ったマイク。 まだ一度も開いていなければ `None`。
    ///
    /// # Errors
    ///
    /// 台帳を読めない。
    fn last_device(&mut self) -> Result<Option<String>>;

    /// いまのガイドのテンポ。 本人が変えていなければ既定。
    ///
    /// # Errors
    ///
    /// 台帳を読めない。
    fn guide_tempo(&mut self) -> Result<GuideTempo>;

    /// サブバンクの枠を並びの順で。
    ///
    /// # Errors
    ///
    /// 台帳を読めない、方式の表記を知らない。
    fn subbanks(&mut self) -> Result<Vec<SubbankRecord>>;

    /// 素材を探すときに見る枠の並び。
    ///
    /// # Errors
    ///
    /// 台帳を読めない、方式の表記を知らない。
    fn cells(&mut self) -> Result<Cells>;

    /// 閉じていない予定。 録音中のもの、孤児、書きかけ。
    ///
    /// # Errors
    ///
    /// 台帳を読めない、状態の表記を知らない。
    fn open_intents(&mut self) -> Result<Vec<CaptureIntent>>;
}

macro_rules! recording_read {
    ($ty:ty, |$ledger:ident| $conn:expr) => {
        impl RecordingRead for $ty {
            fn recording_order(&mut self) -> Result<(Mode, bool)> {
                let $ledger = self;
                order($conn)
            }

            fn listed_rows(&mut self, set: UnitSet) -> Result<Vec<(SubbankId, ReclistRow)>> {
                let $ledger = self;
                listed_rows($conn, set)
            }

            fn unrecorded_rows_of(
                &mut self,
                id: SubbankId,
                set: UnitSet,
            ) -> Result<Vec<ReclistRow>> {
                let $ledger = self;
                unrecorded_rows_of($conn, id, set)
            }

            fn first_unrecorded_row(
                &mut self,
                id: Option<SubbankId>,
            ) -> Result<Option<(String, String)>> {
                let $ledger = self;
                first_unrecorded_row($conn, id)
            }

            fn progress_by_tone(&mut self) -> Result<BTreeMap<i32, (usize, usize)>> {
                let $ledger = self;
                progress_by_tone($conn)
            }

            fn remaining_rows(&mut self) -> Result<u64> {
                let $ledger = self;
                remaining_rows($conn)
            }

            fn last_device(&mut self) -> Result<Option<String>> {
                let $ledger = self;
                last_device($conn)
            }

            fn guide_tempo(&mut self) -> Result<GuideTempo> {
                let $ledger = self;
                guide::current_tempo($conn).map_err(db("guide_tempo"))
            }

            fn subbanks(&mut self) -> Result<Vec<SubbankRecord>> {
                let $ledger = self;
                subbank::load($conn)
            }

            fn cells(&mut self) -> Result<Cells> {
                let $ledger = self;
                subbank::cells($conn)
            }

            fn open_intents(&mut self) -> Result<Vec<CaptureIntent>> {
                let $ledger = self;
                intent::load_intents($conn, Some(&intent::OPEN_STATES))
            }
        }
    };
}

recording_read!(Ledger, |ledger| &mut ledger.conn);
recording_read!(LedgerSnapshot, |snapshot| snapshot.conn());

pub(super) fn order(c: &mut SqliteConnection) -> Result<(Mode, bool)> {
    recording_order::table
        .find(1)
        .select((recording_order::mode, recording_order::pinned))
        .first::<(String, i32)>(c)
        .map(|(m, p)| {
            let mode = if m == "coverage_efficiency" {
                Mode::CoverageEfficiency
            } else {
                Mode::SongBankFirst
            };
            (mode, p != 0)
        })
        .map_err(db("recording_order"))
}

/// 台帳の行を、録音リストの行の形にする。 単位は読み上げる文字列から引く。
fn reclist_row(
    table: &[crate::inventory::Unit],
    id: String,
    text: String,
    file_stem: String,
) -> ReclistRow {
    let units = text
        .split_whitespace()
        .filter_map(|k| table.iter().find(|u| u.kana == k).cloned())
        .collect();
    ReclistRow {
        id,
        text,
        units,
        file_stem,
    }
}

pub(super) fn listed_rows(
    c: &mut SqliteConnection,
    set: UnitSet,
) -> Result<Vec<(SubbankId, ReclistRow)>> {
    let table = units(set);
    Ok(rows::table
        .filter(rows::state.ne(RowState::Excluded.as_str()))
        .order(rows::ordinal.asc())
        .select((rows::id, rows::text, rows::file_stem, rows::subbank_id))
        .load::<(String, String, String, i32)>(c)
        .map_err(db("listed_rows"))?
        .into_iter()
        .map(|(id, text, file_stem, subbank)| {
            (
                SubbankId::new(subbank),
                reclist_row(&table, id, text, file_stem),
            )
        })
        .collect())
}

pub(super) fn unrecorded_rows_of(
    c: &mut SqliteConnection,
    id: SubbankId,
    set: UnitSet,
) -> Result<Vec<ReclistRow>> {
    let table = units(set);
    Ok(rows::table
        .filter(rows::subbank_id.eq(id.get()))
        .filter(rows::state.ne(RowState::Excluded.as_str()))
        .filter(diesel::dsl::not(diesel::dsl::exists(
            adopted_takes::table.filter(adopted_takes::row_id.eq(rows::id)),
        )))
        .order(rows::ordinal.asc())
        .select((rows::id, rows::text, rows::file_stem))
        .load::<(String, String, String)>(c)
        .map_err(db("unrecorded_rows_of"))?
        .into_iter()
        .map(|(id, text, file_stem)| reclist_row(&table, id, text, file_stem))
        .collect())
}

pub(super) fn first_unrecorded_row(
    c: &mut SqliteConnection,
    id: Option<SubbankId>,
) -> Result<Option<(String, String)>> {
    let mut q = rows::table
        .filter(rows::state.eq(RowState::Unrecorded.as_str()))
        .order(rows::ordinal.asc())
        .select((rows::id, rows::text))
        .into_boxed();
    if let Some(id) = id {
        q = q.filter(rows::subbank_id.eq(id.get()));
    }
    q.first::<(String, String)>(c)
        .optional()
        .map_err(db("next_row"))
}

pub(super) fn progress_by_tone(c: &mut SqliteConnection) -> Result<BTreeMap<i32, (usize, usize)>> {
    let all: Vec<(i32, String)> = rows::table
        .select((rows::tone, rows::id))
        .load(c)
        .map_err(db("progress_by_tone"))?;
    let done: BTreeSet<String> = adopted_takes::table
        .inner_join(takes::table.on(takes::id.eq(adopted_takes::take_id)))
        .filter(takes::invalid.eq(0))
        .select(adopted_takes::row_id)
        .load::<String>(c)
        .map_err(db("progress_by_tone"))?
        .into_iter()
        .collect();
    let mut out: BTreeMap<i32, (usize, usize)> = BTreeMap::new();
    for (tone, id) in all {
        let e = out.entry(tone).or_insert((0, 0));
        e.1 += 1;
        if done.contains(&id) {
            e.0 += 1;
        }
    }
    Ok(out)
}

pub(super) fn remaining_rows(c: &mut SqliteConnection) -> Result<u64> {
    let n: i64 = rows::table
        .filter(rows::id.ne_all(adopted_takes::table.select(adopted_takes::row_id)))
        .count()
        .get_result(c)
        .map_err(db("remaining_rows"))?;
    Ok(u64::try_from(n).unwrap_or(0))
}

pub(super) fn last_device(c: &mut SqliteConnection) -> Result<Option<String>> {
    sessions::table
        .select(sessions::device_id)
        .order(sessions::id.desc())
        .first::<String>(c)
        .optional()
        .map_err(db("last_device"))
}
