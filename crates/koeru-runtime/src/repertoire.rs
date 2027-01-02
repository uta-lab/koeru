//! 曲（`Project.repertoire`）。 曲ごとの状態、あと録る行、題とキーとバンクの出し入れ、
//! 曲に合わせた録音リストの詰め直し。
//!
//! 読みは版を固定した [`ProjectReadSession`] から組み、書き込みは書き手の [`Ledger`] に当てる。
//! 歌わせるのは出力と合成を持つ側の仕事なので、口（[`SongHost`]）だけをここに置く。

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use koeru_core::db::{Ledger, LedgerError, RowOrigin, RowTakes};
use koeru_core::presamp::Rules;
use koeru_core::preset::{MethodPreset, PresetError};
use koeru_core::project::ProjectDir;
use koeru_core::reclist::{self, Row};
use koeru_core::song::{Song, SongStatus};
use koeru_failure::{Class, Failure};
use koeru_model::id::SubbankId;
use koeru_model::subbank::Cells;

use crate::audio::PlaybackId;
use crate::error::RuntimeError;
use crate::host::{self, Applied, HostFailure};
use crate::importing::Rejection;
use crate::lease::ProjectLease;
use crate::recording::follow_order;
use crate::runtime::ProjectRuntime;
use crate::session::ProjectReadSession;
use crate::subbank::preset_of;
use crate::voice::{cell_presets, full_lists_by_cell, rules_of, status_of_songs};

/// 曲への意図を断った理由。 どれも台帳は変わっていない。
///
/// 文は画面がそのまま出す。 差し込むのは何番目のノートかだけで、歌詞と題は載せない。
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum SongRefusal {
    /// 指した曲がバンクに無い。 読んだ一覧が古い。
    #[error("その曲はバンクに無い")]
    NotInBank,
    #[error("題が空")]
    EmptyTitle,
    #[error("移調は1オクターブの上下まで")]
    TransposeOutOfRange,
    #[error("題の数が曲の数と合わない")]
    TitleCount,
    /// `index` は 1 始まり。
    #[error("{index} 番目のノートの音高が、MIDI の範囲（0〜127）の外にある")]
    NoteOutOfRange { index: usize },
    /// 取り込むファイルの歌詞を読めない。
    #[error("歌詞を読めないノートがある。仮名で書かれた UST / USTX を取り込む")]
    UnreadableNote,
    /// 台帳にある曲の歌詞を、歌わせるときに読めない。
    #[error("この曲の歌詞を読めない")]
    UnreadableSong,
    #[error("そのノートはその曲に無い")]
    UnknownNote,
    #[error("範囲の始まりが終わりより後にある")]
    ReversedSpan,
    #[error(
        "{index} 番目のノートに、1音ぶんではない歌詞が入っている。1ノートに1音（「きゃ」「ー」「っ」は1音）で書かれた UST / USTX を取り込む"
    )]
    NoteNotOneMora { index: usize },
}

impl Failure for SongRefusal {
    fn code(&self) -> &'static str {
        match self {
            Self::NotInBank => "app.unknown_song",
            Self::EmptyTitle => "app.empty_title",
            Self::TransposeOutOfRange => "song.transpose_out_of_range",
            Self::TitleCount => "song.title_count",
            Self::NoteOutOfRange { .. } => "song.note_out_of_range",
            Self::UnreadableNote | Self::UnreadableSong => "app.unreadable_lyrics",
            Self::NoteNotOneMora { .. } => "song.note_not_one_mora",
            Self::UnknownNote => "song.unknown_note",
            Self::ReversedSpan => "song.reversed_span",
        }
    }

    fn class(&self) -> Class {
        match self {
            Self::NotInBank | Self::UnknownNote => Class::Conflict,
            _ => Class::InvalidInput,
        }
    }
}

impl From<Rejection> for SongRefusal {
    fn from(r: Rejection) -> Self {
        use crate::importing::Problem;
        match r {
            Rejection::TitleCount => Self::TitleCount,
            Rejection::EmptyTitle => Self::EmptyTitle,
            Rejection::Unimportable(d) => match d.problem {
                Problem::NoteOutOfRange { note } => Self::NoteOutOfRange { index: note + 1 },
                Problem::UnreadableLyrics => Self::UnreadableNote,
                Problem::NoteNotOneMora { note } => Self::NoteNotOneMora { index: note + 1 },
            },
        }
    }
}

// ## ノートの識別子

/// ノートの識別子（`NoteId`）。 中身は consumer に解釈させない。
///
/// 台帳のノートは（曲、順番）が主キーで、取り込んだ曲のノートを後から並べ替える経路は無い。
#[must_use]
pub fn note_id(song: &str, index: usize) -> String {
    format!("{song}#{index}")
}

/// [`note_id`] の逆。 その曲のノートを指していなければ `None`。
#[must_use]
pub fn note_index(song: &str, id: &str) -> Option<usize> {
    id.strip_prefix(song)?.strip_prefix('#')?.parse().ok()
}

// ## 読み

/// 1つの版の曲の状態。 曲ごとに台帳を読み直さないように、要るものをまとめて持つ。
#[derive(Debug)]
pub struct SongBoard {
    preset: MethodPreset,
    rules: Rules,
    cells: Cells,
    covered: BTreeMap<SubbankId, BTreeSet<String>>,
    full_lists: BTreeMap<SubbankId, Vec<Row>>,
    statuses: Vec<SongStatus>,
}

/// その曲を歌うために、あと録る行（`REQ-3C7JZY`, `REQ-WP18MC`）。
#[derive(Debug, Clone, PartialEq)]
pub struct SongPlan {
    /// 台帳の行 ID。 枠ごとに別の行になる。
    pub rows: Vec<String>,
    pub covers: usize,
    pub unreachable: usize,
    pub seconds: f64,
}

impl SongBoard {
    /// 取り込んだ曲すべての状態。 手が届く順（`REQ-WP18MC`）。
    #[must_use]
    pub fn statuses(&self) -> &[SongStatus] {
        &self.statuses
    }

    #[must_use]
    pub fn status(&self, id: &str) -> Option<&SongStatus> {
        self.statuses.iter().find(|s| s.id == id)
    }

    /// フルリストの行のうち、台帳に無いものがあるか。 組み直し（`DEC-V4M7BS`）で消える。
    fn is_rebuilt(&self, ledger_rows: &[RowTakes]) -> bool {
        let on_ledger: BTreeSet<(SubbankId, &str)> = ledger_rows
            .iter()
            .map(|r| (r.subbank, r.text.as_str()))
            .collect();
        self.full_lists
            .iter()
            .any(|(cell, list)| list.iter().any(|r| !on_ledger.contains(&(*cell, &r.text))))
    }

    /// フルリストの部分集合として選ぶ。 詰め直さない——必要単位専用の行を作り直すと、
    /// 「曲のために録った分」がフルリストのどこにも当たらなくなり、同じ声をもう一度録る
    /// ことになる。
    ///
    /// 返すのは台帳の行。 フルリストの行の ID をそのまま返すと、多音階（行 ID に音高名が
    /// 付く）と、組み直したあとの台帳で、どの行も指さない。
    #[must_use]
    pub fn plan(&self, song: &Song, ledger_rows: &[RowTakes]) -> SongPlan {
        // 足りない綴りを、受け持つ枠ごとにまとめる。 状態（`status_of_songs`）と同じ必要集合。
        let mut missing: BTreeMap<SubbankId, BTreeSet<String>> = BTreeMap::new();
        for (cell, alias) in song.required_by_cell(
            &self.rules,
            self.preset.set,
            &self.cells,
            self.cells.default_color(),
        ) {
            if !self.covered.get(&cell).is_some_and(|s| s.contains(&alias)) {
                missing.entry(cell).or_default().insert(alias);
            }
        }

        let mut plan = SongPlan {
            rows: Vec::new(),
            covers: 0,
            unreachable: 0,
            seconds: 0.0,
        };
        let mut unreachable = BTreeSet::new();
        // 枠ごとに、その枠の方式と録音リストで選ぶ。 録る行は足し合わせる。
        for (cell, want) in &missing {
            let (Some(here), Some(list)) = (self.cells.get(*cell), self.full_lists.get(cell))
            else {
                continue;
            };
            let part = koeru_core::plan::rows_to_cover(&self.rules, here.method, want, list);
            let on_ledger: Vec<&RowTakes> =
                ledger_rows.iter().filter(|r| r.subbank == *cell).collect();
            let mut chosen: Vec<&RowTakes> = Vec::new();
            // フルリストの行が台帳に無い分。
            let mut left: BTreeSet<String> = BTreeSet::new();
            for row in &part.rows {
                match on_ledger.iter().find(|r| r.text == row.text) {
                    Some(found) => chosen.push(found),
                    None => left.extend(
                        reclist::row_aliases(&self.rules, here.method, &row.units)
                            .into_iter()
                            .filter(|a| want.contains(a)),
                    ),
                }
            }
            // 組み直した行（`DEC-V4M7BS`）から拾う。 多く埋まる行、同数なら台帳の並びで先。
            while !left.is_empty() {
                let gain = |r: &RowTakes| r.aliases.iter().filter(|a| left.contains(*a)).count();
                let mut best: Option<(usize, &RowTakes)> = None;
                for row in &on_ledger {
                    let n = gain(row);
                    if n > best.map_or(0, |(n, _)| n) {
                        best = Some((n, row));
                    }
                }
                let Some((_, row)) = best else { break };
                for a in &row.aliases {
                    left.remove(a);
                }
                chosen.push(row);
            }
            for row in chosen {
                if !plan.rows.contains(&row.row_id) {
                    plan.rows.push(row.row_id.clone());
                }
            }
            plan.covers += part.covers;
            unreachable.extend(part.unreachable);
            plan.seconds += part.seconds;
        }
        plan.unreachable = unreachable.len();
        plan
    }
}

impl ProjectReadSession {
    /// 曲の状態。 初めて呼んだときだけ組み立てる。
    ///
    /// # Errors
    ///
    /// manifest かスナップショットを読めない。 実行時が閉じている。
    pub fn song_board(&self) -> Result<Arc<SongBoard>, RuntimeError> {
        if let Some(board) = self.board.get() {
            return Ok(Arc::clone(board));
        }
        let preset = preset_of(&self.dir()?.read_manifest()?);
        let songs: Vec<(String, Song)> = self
            .repertoire()?
            .songs()
            .iter()
            .map(|s| (s.id.clone(), s.song.clone()))
            .collect();
        let mut board = self.with_snapshot(|s| {
            let rules = rules_of(s, preset.set)?;
            let cells = s.cells()?;
            let covered = s.covered_aliases_by_cell()?;
            let full_lists = full_lists_by_cell(s, &rules, &cells, preset)?;
            let statuses = status_of_songs(s, &songs, &rules, preset)?;
            Ok::<_, RuntimeError>(SongBoard {
                preset,
                rules,
                cells,
                covered,
                full_lists,
                statuses,
            })
        })?;
        let ledger_rows = self.recording()?;
        if board.is_rebuilt(ledger_rows.rows()) {
            // 状態はフルリストで数えるので、曲の計画が並べる行の数とずれる。
            let rows: BTreeMap<&str, usize> = songs
                .iter()
                .map(|(id, song)| (id.as_str(), board.plan(song, ledger_rows.rows()).rows.len()))
                .collect();
            for status in &mut board.statuses {
                if let Some(&n) = rows.get(status.id.as_str()) {
                    status.missing_rows = n;
                }
            }
        }
        Ok(Arc::clone(self.board.get_or_init(|| Arc::new(board))))
    }
}

// ## 意図

/// 書き手を取って `run` を当てる。 書く前後の版は同じ鍵の中で読む（[`host::write`]）。
///
/// # Errors
///
/// 貸与が失効している、台帳を読み書きできない。
pub fn write<T, D, E>(
    runtime: &ProjectRuntime,
    lease: &ProjectLease,
    run: impl FnOnce(&mut Ledger) -> Result<Result<T, D>, E>,
) -> Result<Applied<Result<T, D>>, HostFailure>
where
    E: Failure + Send + Sync + 'static,
{
    host::write(&mut *runtime.writer(lease)?, run)
}

/// [`repack`] が落ちた理由。
#[derive(Debug, thiserror::Error)]
pub enum RepertoireError {
    #[error(transparent)]
    Ledger(#[from] LedgerError),
    #[error(transparent)]
    Preset(#[from] PresetError),
    #[error(transparent)]
    Runtime(#[from] RuntimeError),
}

impl Failure for RepertoireError {
    fn code(&self) -> &'static str {
        match self {
            Self::Ledger(e) => e.code(),
            Self::Preset(e) => e.code(),
            Self::Runtime(e) => e.code(),
        }
    }

    fn class(&self) -> Class {
        match self {
            Self::Ledger(e) => e.class(),
            Self::Preset(e) => e.class(),
            Self::Runtime(e) => e.class(),
        }
    }
}

/// 外側はファイルや台帳の失敗、内側は断り。
pub type Attempt<T, E = LedgerError> = Result<Result<T, SongRefusal>, E>;

/// 無い曲への書き込みは、台帳では黙って通る。
fn known(ledger: &mut Ledger, id: &str) -> Result<bool, LedgerError> {
    Ok(ledger.all_songs()?.iter().any(|(sid, _, _)| sid == id))
}

/// 曲の題を変える（`REQ-HY9FJS`）。
///
/// 題はファイル名から採るので、そのままでは一覧に並べられないことがある
/// （`New Project`、`テスト2_final`）。
///
/// # Errors
///
/// 台帳を読み書きできない。
pub fn rename(ledger: &mut Ledger, id: &str, title: &str) -> Attempt<()> {
    let title = title.trim();
    if title.is_empty() {
        return Ok(Err(SongRefusal::EmptyTitle));
    }
    if !known(ledger, id)? {
        return Ok(Err(SongRefusal::NotInBank));
    }
    ledger.rename_song(id, title)?;
    Ok(Ok(()))
}

/// 移調できる幅（半音）。 これを超える移調は、元の曲と別の曲になる。
pub const TRANSPOSE_LIMIT: i32 = 12;

/// 曲のキーを決める（`REQ-111XHB`, `DEC-0578FF`）。 自動では動かさない。
///
/// 移調すると、ノートを受け持つ枠が変わり、要る綴りが揃うことがある。 揃ったら録る順の
/// 移行を台帳に残す（[`follow_order`]）。
///
/// # Errors
///
/// 台帳を読み書きできない。
pub fn transpose(ledger: &mut Ledger, dir: &ProjectDir, id: &str, semitones: i32) -> Attempt<()> {
    if !(-TRANSPOSE_LIMIT..=TRANSPOSE_LIMIT).contains(&semitones) {
        return Ok(Err(SongRefusal::TransposeOutOfRange));
    }
    if !known(ledger, id)? {
        return Ok(Err(SongRefusal::NotInBank));
    }
    ledger.set_song_transpose(id, semitones)?;
    follow_order(ledger, dir);
    Ok(Ok(()))
}

/// 曲をバンクから外す／戻す（`REQ-HY9FJS`）。 曲そのものは消さない。
///
/// 外すと、残りの曲に要る音が揃うことがある。 揃ったら録る順の移行を台帳に残す
/// （[`follow_order`]）。
///
/// # Errors
///
/// 台帳を読み書きできない。
pub fn set_in_bank(ledger: &mut Ledger, dir: &ProjectDir, id: &str, in_bank: bool) -> Attempt<()> {
    if !known(ledger, id)? {
        return Ok(Err(SongRefusal::NotInBank));
    }
    ledger.set_song_in_bank(id, in_bank)?;
    follow_order(ledger, dir);
    Ok(Ok(()))
}

/// 1曲ぶんの選択。 `ranges` はノートの位置の `[開始, 終了)` で、空なら曲全体。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Selection {
    pub song: String,
    pub ranges: Vec<(usize, usize)>,
}

/// [`note_id`] の範囲（両端を含む）で選んだぶん。
///
/// # Errors
///
/// その曲のノートを指さない、始まりが終わりより後にある。
pub fn selection(song: &str, spans: &[(String, String)]) -> Result<Selection, SongRefusal> {
    let index = |id: &str| note_index(song, id).ok_or(SongRefusal::UnknownNote);
    let ranges = spans
        .iter()
        .map(|(first, last)| {
            let (first, last) = (index(first)?, index(last)?);
            if first > last {
                return Err(SongRefusal::ReversedSpan);
            }
            Ok((first, last.saturating_add(1)))
        })
        .collect::<Result<_, _>>()?;
    Ok(Selection {
        song: song.to_owned(),
        ranges,
    })
}

/// 開いている project の方式と規則で [`repack`] する。
///
/// # Errors
///
/// manifest か台帳を読み書きできない、リストを作れない。
pub fn repack_open(
    ledger: &mut Ledger,
    dir: &ProjectDir,
    selections: &[Selection],
) -> Attempt<usize, RepertoireError> {
    let preset = preset_of(&dir.read_manifest().map_err(RuntimeError::from)?);
    let rules = rules_of(ledger, preset.set)?;
    repack(ledger, &rules, preset, selections)
}

/// 選んだノート群から録音リストを詰め直す（`REQ-3C7JZY`, `DEC-1PBZ93`）。
///
/// フルリストの部分集合に限らない。 選択が要求するエイリアスだけを覆う行を作るので、行の途中を
/// 読まされない。 詰め直した行が生む綴りはフルリストと同じなので、録った分はそのままフル方式の
/// 被覆に効く。 台帳へは足すだけで、既にある行は消さない。
///
/// 返すのは台帳に実際に入った行の数。
///
/// # Errors
///
/// 台帳を読み書きできない、リストを作れない。
pub fn repack(
    ledger: &mut Ledger,
    rules: &Rules,
    preset: MethodPreset,
    selections: &[Selection],
) -> Attempt<usize, RepertoireError> {
    // 収録音高・声色・方式は枠が持つ（`REQ-QSVF0D`, `DEC-SN979J`）。
    let tones = ledger.recording_tones()?;
    let cells = ledger.cells()?;
    let presets = cell_presets(ledger, preset)?;
    let songs = ledger.songs_in_bank()?;
    // 要るものは（枠, 綴り）の組（`REQ-VQ3NW7`）。 ノートを受け持つ枠でだけ、その枠の
    // 方式の綴りが要る。
    //
    // **全部の音高に同じ行を入れていた。** 低い曲を選んでも、使わない高い
    // 区画の行まで読ませることになる。
    let mut required: BTreeSet<(SubbankId, String)> = BTreeSet::new();
    for selection in selections {
        let Some((_, song)) = songs.iter().find(|(sid, _)| *sid == selection.song) else {
            return Ok(Err(SongRefusal::NotInBank));
        };
        if selection
            .ranges
            .iter()
            .any(|&(_, to)| to > song.notes.len())
        {
            return Ok(Err(SongRefusal::UnknownNote));
        }
        let part = if selection.ranges.is_empty() {
            song.clone()
        } else {
            song.select(&selection.ranges)
        };
        required.extend(part.required_by_cell(rules, preset.set, &cells, cells.default_color()));
    }

    // 一度録った綴りは読ませない（`DEC-V4M7BS`）。 まだ録っていない詰め直しの
    // 行が既に作る綴りも除く——選び直すたびに同じ綴りを別の行でもう一度読ませない。
    let covered = ledger.covered_aliases_by_cell()?;
    let suffixed = tones.len() > 1;
    let mut added = 0;
    for cell in cells.as_slice() {
        // 被覆は枠で数える。 声色や方式の違う枠が同じ音階にあっても、混ぜない。
        let waiting: BTreeSet<String> = ledger
            .untaken_rows(cell.id, RowOrigin::Repack)?
            .into_iter()
            .flat_map(|(_, a)| a)
            .collect();
        let want: BTreeSet<String> = required
            .iter()
            .filter(|(c, a)| {
                *c == cell.id
                    && !waiting.contains(a)
                    && !covered.get(c).is_some_and(|s| s.contains(a))
            })
            .map(|(_, a)| a.clone())
            .collect();
        if want.is_empty() {
            continue;
        }
        // 行はその枠の方式プリセットが作る。 方式の違う枠へ、別の方式の行を入れない。
        let here = presets.get(&cell.id).copied().unwrap_or(preset);
        let rows = here.reclist_for(rules, &want)?;
        added += ledger.install_rows(
            &rows,
            rules,
            cell.method,
            cell.id,
            suffixed,
            RowOrigin::Repack,
        )?;
    }
    tracing::info!(count = added, "選択から録音リストを詰め直した");
    Ok(Ok(added))
}

// ## 持つ側の口

/// 区画が切り替わった1箇所（`REQ-1MVSM3`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PitchSwitch {
    /// 切り替わったノートの位置。 ここから新しい区画になる。
    pub note_index: usize,
    /// 直前まで使っていた収録音高（MIDI）。
    pub from: Option<i32>,
    pub to: Option<i32>,
}

/// 歌わせ始めた結果（`REQ-0QA00K`）。
#[derive(Debug, Clone, PartialEq)]
pub struct Singing {
    pub playback: PlaybackId,
    pub phrases: usize,
    /// 鳴らせないので落としたフレーズの数（`REQ-0QA00K` (2)）。
    pub dropped_phrases: usize,
    pub duration_ms: f64,
    pub switches: Vec<PitchSwitch>,
}

/// 試唱の待ち時間を測る場面（`REQ-JB00FB`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LatencyCase {
    First,
    Warm,
    Incremental,
    Replay,
}

/// 場面ごとの実測（`REQ-JB00FB`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreviewLatency {
    pub case: LatencyCase,
    pub count: usize,
    pub median_ms: Option<u32>,
    pub budget_ms: u32,
    /// 目標に収まっているか。 回数が少ないうちは `None`。
    pub meets: Option<bool>,
}

/// 出力と合成を持つ側で走る操作。
pub trait SongHost: Send + Sync {
    /// 曲を歌わせる。 先頭のフレーズができた時点で鳴りはじめる。
    ///
    /// # Errors
    ///
    /// 貸与が失効している、曲がバンクに無い、鳴らせる長さが足りない、出力を開けない。
    fn sing(&self, lease: ProjectLease, song: &str) -> Result<Singing, HostFailure>;

    /// 待ち時間の実測。 収録の状態の鍵を取らずに読む。
    fn preview_latency(&self) -> Vec<PreviewLatency>;
}

#[cfg(test)]
mod tests {
    use koeru_core::db::{FinalizedTake, OperationId, SessionSnapshot};
    use koeru_core::preset::by_id;
    use koeru_core::project::{Library, Manifest, Method};

    use super::*;

    /// 詰め直した行を録って組み直したあとは、フルリストの行が台帳に無い。 計画はそのときも
    /// 台帳の行だけを返し、それを全部録れば、リストで届く音が揃う（`DEC-V4M7BS`）。
    #[test]
    fn 組み直した台帳でも_計画は台帳の行だけで要る音を覆う() {
        const WANTED: &str = "と も だ ち ひ み つ ほ し";
        for (preset, method) in [
            ("single", Method::Single),
            ("sequential", Method::Sequential),
        ] {
            let root = std::env::temp_dir().join(format!(
                "koeru-runtime-repertoire-{}-{preset}",
                std::process::id()
            ));
            let _ = std::fs::remove_dir_all(&root);
            let dir = Library::open(&root)
                .expect("開ける")
                .create(&Manifest {
                    display_name: "試験".to_owned(),
                    method,
                    item_count: 0,
                    derived_from: None,
                    preset_id: Some(preset.to_owned()),
                    inventory_version: None,
                })
                .expect("作れる");
            Ledger::open(dir.db_path()).expect("台帳を作れる");
            let runtime = ProjectRuntime::open(dir).expect("開ける");
            let lease = *runtime.lease();
            let import = |lyrics: &str| {
                let notes: String = lyrics
                    .split(' ')
                    .enumerate()
                    .map(|(i, l)| format!("[#{i:04}]\nLength=480\nLyric={l}\nNoteNum=60\n"))
                    .collect();
                let ust = format!(
                    "[#VERSION]\nUST Version1.2\n[#SETTING]\nTempo=150.00\n{notes}[#TRACKEND]\n"
                );
                let plan = crate::importing::prepare(ust.as_bytes(), "試験.ust").expect("読める");
                let op = OperationId::generate();
                match crate::importing::commit(&runtime, &lease, &op, &plan, &["試験".to_owned()])
                {
                    Ok(crate::importing::Outcome::Imported(songs)) => songs[0].0.clone(),
                    other => panic!("取り込めること: {other:?}"),
                }
            };
            let recorded = import("さ く ら");
            let wanted = import(WANTED);

            let preset = by_id(preset).expect("同梱");
            {
                let ledger = &mut *runtime.writer(&lease).expect("書ける");
                let rules = rules_of(ledger, preset.set).expect("読める");
                let full = preset.reclist(&rules).expect("作れる");
                ledger
                    .install_reclist_for_tones(&full, &rules, preset.method, Some(preset.id), &[60])
                    .expect("入る");
                repack(
                    ledger,
                    &rules,
                    preset,
                    &[Selection {
                        song: recorded,
                        ranges: Vec::new(),
                    }],
                )
                .expect("書ける")
                .expect("詰め直せる");
                record_all(ledger, RowOrigin::Repack);
                // `Studio` がテイクの確定のあとにする組み直し。
                let cell = ledger.cells().expect("読める").as_slice()[0].id;
                let covered = ledger.covered_aliases_by_cell().expect("読める");
                let want = ledger
                    .untaken_rows(cell, RowOrigin::Preset)
                    .expect("読める")
                    .into_iter()
                    .flat_map(|(_, aliases)| aliases)
                    .filter(|a| !covered[&cell].contains(a))
                    .collect();
                let rows = preset.reclist_for(&rules, &want).expect("作れる");
                ledger
                    .replace_untaken_rows(
                        &rows,
                        &rules,
                        preset.method,
                        cell,
                        false,
                        RowOrigin::Preset,
                    )
                    .expect("入れ替わる");
            }

            let plan_now = || {
                let session = runtime.read(&lease).expect("読める");
                let songs = session.repertoire().expect("読める");
                let song = songs.songs().iter().find(|s| s.id == wanted).expect("ある");
                let ledger_rows = session.recording().expect("読める");
                let board = session.song_board().expect("読める");
                let plan = board.plan(&song.song, ledger_rows.rows());
                for id in &plan.rows {
                    assert!(ledger_rows.row(id).is_some(), "台帳に無い行: {id}");
                }
                // 曲の一覧が言う「あと何行」と、計画が並べる行は同じ数になる。
                let status = board.status(&wanted).expect("ある");
                assert_eq!(status.missing_rows, plan.rows.len());
                plan
            };
            let plan = plan_now();
            assert_eq!(plan.unreachable, 0, "{}: 前提", preset.id);
            assert!(!plan.rows.is_empty(), "{}", preset.id);
            {
                let ledger = &mut *runtime.writer(&lease).expect("書ける");
                record(ledger, &plan.rows);
            }
            assert_eq!(plan_now().covers, 0, "{}: 録り残しが無い", preset.id);
            let _ = std::fs::remove_dir_all(&root);
        }
    }

    fn record_all(ledger: &mut Ledger, origin: RowOrigin) {
        let cell = ledger.cells().expect("読める").as_slice()[0].id;
        let rows: Vec<String> = ledger
            .untaken_rows(cell, origin)
            .expect("読める")
            .into_iter()
            .map(|(id, _)| id)
            .collect();
        record(ledger, &rows);
    }

    fn record(ledger: &mut Ledger, rows: &[String]) {
        let session_id = ledger
            .start_session(&SessionSnapshot {
                started_at: "2026-12-31T00:00:00Z".into(),
                device_id: "test".into(),
                sample_rate_hz: 48_000,
                channels: 1,
                effects_state: "clean".into(),
                route: "test".into(),
                source_channel: 0,
                master_rate_hz: 44_100,
                resampler: "test".into(),
                upstream_conversion: "unknown".into(),
            })
            .expect("始められる");
        for row in rows {
            let take = ledger
                .commit_take(&FinalizedTake {
                    row_id: row.clone(),
                    session_id,
                    rel_path: format!("audio/{row}_1.wav"),
                    frames: 44_100,
                    recorded_at: "2026-12-31T00:00:01Z".into(),
                })
                .expect("確定できる");
            ledger.adopt_take(row, take).expect("採用できる");
        }
    }
}
