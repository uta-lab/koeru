//! 収録の面の計算。 方式プリセット、録る順、枠の一覧、残り。
//!
//! 台帳は [`RecordingRead`] 越しに読むので、書き手からもスナップショットからも同じ答えになる。
//!
//! # 録る順の自動の移行は、書き手の側だけが書く
//!
//! 曲バンクが空か全曲が完全になったら被覆効率へ移る（`REQ-H7KYYF` の (a)）。 移ったことは
//! 台帳に残す——残さないと、曲を足したときに元の順へ戻る。 読み（[`order`]）は移ったあとの順を
//! 返すが書かない。 書くのは [`settle_mode`] で、テイクを確定したあとのように、条件が
//! 変わりうる書き込みのあとに呼ぶ。

mod intent;
mod space;
mod take;
mod window;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, OnceLock};

use koeru_core::db::subbank::SubbankRecord;
use koeru_core::db::{CaptureIntent, IntentState, Ledger, LedgerError, LedgerRead, RecordingRead};
use koeru_core::guide::GuideTempo;
use koeru_core::inventory::UnitSet;
use koeru_core::order::{self as presentation, Mode};
use koeru_core::pace;
use koeru_core::presamp::{self, Rules};
use koeru_core::preset::{self, MethodPreset};
use koeru_core::project::{Manifest, Method};
use koeru_core::reclist::Row;
use koeru_core::song::{self, SongStatus};
use koeru_model::id::SubbankId;
use koeru_model::subbank::{Cells, ToneRange, VoiceColor, default_ranges};

use crate::error::RuntimeError;
use crate::session::ProjectReadSession;

pub use intent::{Attempt, Done, Request};
pub use space::{SpaceEstimate, required_bytes};
pub use take::{ActiveCapture, Finished, TakeError, TakePort, Written};
pub use window::{MAX_SPECTROGRAM_CELLS, MAX_WAVEFORM_PIXELS, WindowError};

/// [`ProjectRuntime`](crate::ProjectRuntime) が持つ、貸与と同じ寿命の写し。 台帳には無い。
#[derive(Debug, Default)]
pub(crate) struct Held {
    waveforms: window::Waveforms,
    receipts: intent::Receipts,
}

type Result<T> = std::result::Result<T, RuntimeError>;

/// manifest から方式プリセットを引く（`REQ-QSVF0D`）。
///
/// manifest が持つのは識別子だけ。 古いプロジェクトは識別子を持たないので、
/// 方式から引く（`Manifest::preset_id` は後から足した）。
#[must_use]
pub fn preset_of(manifest: &Manifest) -> MethodPreset {
    let multi = matches!(manifest.method, Method::MultiPitchSequential);
    manifest
        .preset_id
        .as_deref()
        .and_then(preset::by_id)
        .unwrap_or_else(|| {
            preset::builtin()
                .into_iter()
                .find(|p| manifest_method(p, multi) == manifest.method)
                .unwrap_or_else(|| {
                    preset::by_id("single")
                        .unwrap_or_else(|| unreachable!("同梱プリセットに single がある"))
                })
        })
}

/// manifest に書く方式（`REQ-QSVF0D`）。
///
/// 多音階かどうかで別の名前になる。 `project::Method` は方式と音階数を
/// 1つの列挙で持っているので、ここで畳む。
#[must_use]
pub const fn manifest_method(p: &MethodPreset, multi_pitch: bool) -> Method {
    use koeru_core::alias::Method as Recording;
    match (p.method, multi_pitch) {
        (Recording::Single, _) => Method::Single,
        (Recording::Cvvc, _) => Method::Cvvc,
        (Recording::Sequential, false) => Method::Sequential,
        (Recording::Sequential, true) => Method::MultiPitchSequential,
    }
}

/// プロジェクトのエイリアス規則（`REQ-7JKQW6`, `DEC-34S7W5`, `DEC-99N2X1`）。
///
/// 台帳の写しから組む。 写しを持たない古いプロジェクトは同梱の既定。
///
/// **音源フォルダの `presamp.ini` を読まない。** あれは本人が中身を見るための控えで、
/// あとから書き換えられうる。台帳の綴りは作ったときの表で書かれている。
///
/// # Errors
///
/// 台帳を読めない。
pub fn rules_of<L: LedgerRead>(ledger: &mut L, set: UnitSet) -> Result<Rules> {
    Ok(ledger.presamp_snapshot()?.map_or_else(
        || Rules::builtin(set),
        |t| presamp::parse(&t).or_builtin(set),
    ))
}

/// 録る順と残りの計算が要る、プロジェクトの作り方。
#[derive(Debug, Clone)]
pub struct Setup {
    pub preset: MethodPreset,
    pub rules: Rules,
}

/// 曲ごとの状態（`REQ-WP18MC`, `REQ-TX88WX`, `REQ-0G4YNG`）。
///
/// # Errors
///
/// 台帳を読めない、録音リストを作れない。
pub fn song_status_of<L: RecordingRead>(
    ledger: &mut L,
    rules: &Rules,
    preset: MethodPreset,
) -> Result<Vec<SongStatus>> {
    // 綴りで突き合わせる（`REQ-63528B`）。 **仮名で引いていた**ので、
    // 連続音や CVVC では必要集合と交わらず、曲が永久に「歌えない」ままだった。
    //
    // 枠ごとに渡す（`REQ-M5YW6F`, `DEC-SN979J`, `DEC-9VVVG0`）。 試唱と同じく、ノートごとに
    // そのノートが使える枠だけで、その枠の方式で解く。
    let cells = ledger.cells()?;
    let covered = ledger.covered_aliases_by_cell()?;
    let songs = ledger.songs_in_bank()?;
    // あと何行かは、フルリストの部分集合として数える（`REQ-3C7JZY`）。
    // 詰め直さないので、ここで渡すのは枠がいま使っている録音リストそのもの。
    let full_lists = full_lists_by_cell(ledger, rules, &cells, preset)?;
    Ok(song::status_of(
        &songs,
        rules,
        &cells,
        cells.default_color(),
        &covered,
        preset.set,
        &full_lists,
    ))
}

/// 枠ごとの方式プリセット（`REQ-QSVF0D`, `DEC-SN979J`）。
///
/// 枠が作られたときのプリセットを引く。 持たない枠（移行前の古い project から作った枠）は
/// project のプリセットへ倒す。 ただし枠の方式と合わないときは、その方式の同梱プリセットを
/// 使う——**方式の違う録音リストで、あと何行かを数えない。**
///
/// # Errors
///
/// 台帳を読めない。
pub fn cell_presets<L: RecordingRead>(
    ledger: &mut L,
    project: MethodPreset,
) -> Result<BTreeMap<SubbankId, MethodPreset>> {
    Ok(ledger
        .subbanks()?
        .into_iter()
        .map(|s| {
            let preset = preset_id_of(&s)
                .filter(|p| p.method == s.method)
                .or_else(|| Some(project).filter(|p| p.method == s.method))
                .or_else(|| preset::builtin().into_iter().find(|p| p.method == s.method))
                .unwrap_or(project);
            (s.id, preset)
        })
        .collect())
}

/// 枠が作られたときのプリセット。 持たない枠は `None`。
fn preset_id_of(s: &SubbankRecord) -> Option<MethodPreset> {
    s.preset_id.as_deref().and_then(preset::by_id)
}

/// 枠ごとの録音リスト（その枠の方式プリセットが作るもの、`REQ-3C7JZY`）。
///
/// # Errors
///
/// 台帳を読めない、録音リストを作れない。
pub fn full_lists_by_cell<L: RecordingRead>(
    ledger: &mut L,
    rules: &Rules,
    cells: &Cells,
    project: MethodPreset,
) -> Result<BTreeMap<SubbankId, Vec<Row>>> {
    let presets = cell_presets(ledger, project)?;
    // 同じプリセットの枠が並ぶ（声色違いなど）。 リストの生成は枠の数だけ繰り返さない。
    let mut made: BTreeMap<&'static str, Vec<Row>> = BTreeMap::new();
    let mut out = BTreeMap::new();
    for cell in cells.as_slice() {
        let preset = presets.get(&cell.id).copied().unwrap_or(project);
        if !made.contains_key(preset.id) {
            made.insert(preset.id, preset.reclist(rules)?);
        }
        if let Some(list) = made.get(preset.id) {
            out.insert(cell.id, list.clone());
        }
    }
    Ok(out)
}

/// いまの録る順と、その並び（`REQ-H7KYYF`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Order {
    pub mode: Mode,
    /// まだ録っていない行を、録る順に。 枠を跨いだ1本で、行の属する枠を添える。
    rows: Vec<(SubbankId, String)>,
}

impl Order {
    /// 枠を指すと、その枠の行だけ（`DEC-SN979J`）。
    ///
    /// 枠で絞るのは、並べたあと。 枠ごとに並べ直すと、曲バンク優先の点が枠をまたいで
    /// 比べられなくなる。
    pub fn rows(&self, subbank: Option<SubbankId>) -> impl Iterator<Item = &str> {
        self.rows
            .iter()
            .filter(move |(cell, _)| subbank.is_none_or(|id| *cell == id))
            .map(|(_, id)| id.as_str())
    }
}

/// 自動の移行を済ませた録る順のモード。 `(台帳の値, いま使う値)`。
fn settled_mode<L: RecordingRead>(ledger: &mut L, setup: &Setup) -> Result<(Mode, Mode)> {
    let (stored, pinned) = ledger.recording_order()?;
    let status = song_status_of(ledger, &setup.rules, setup.preset)?;
    let empty = status.is_empty();
    // 「完全」は必要単位がすべて収録済みのこと（`REQ-H7KYYF` の (a)）。
    //
    // **歌えるかで見ていた。** 歌えるかは音域も含むので、収録音高から遠い曲が
    // 1つでもバンクにあると決して満たされず、自動の切り替えが起きなかった
    // ——その曲の音域は、どの行を録っても変わらない。
    let complete = !empty && status.iter().all(|s| s.missing_units == 0);
    let mode = if pinned || !presentation::auto_switches(empty, complete) {
        stored
    } else {
        Mode::CoverageEfficiency
    };
    Ok((stored, mode))
}

/// 自動の移行が起きていれば、台帳に書く（`REQ-H7KYYF` の (a)）。
///
/// # Errors
///
/// 台帳を読み書きできない、録音リストを作れない。
pub fn settle_mode(ledger: &mut Ledger, setup: &Setup) -> Result<Mode> {
    let (stored, mode) = settled_mode(ledger, setup)?;
    if mode != stored {
        // 自動の移行では `pinned` を立てない。 立てると本人が選んだことになる。
        ledger.set_recording_order(mode, false)?;
    }
    Ok(mode)
}

/// 自動の移行を台帳に書いてから並べる。
///
/// # Errors
///
/// 台帳を読み書きできない、録音リストを作れない。
pub fn settle_order(ledger: &mut Ledger, setup: &Setup) -> Result<Order> {
    let mode = settle_mode(ledger, setup)?;
    present(ledger, setup, mode)
}

/// いまの録る順（`REQ-H7KYYF`）。 台帳は書き換えない。
///
/// # Errors
///
/// 台帳を読めない、録音リストを作れない。
pub fn order<L: RecordingRead>(ledger: &mut L, setup: &Setup) -> Result<Order> {
    let (_, mode) = settled_mode(ledger, setup)?;
    present(ledger, setup, mode)
}

/// 並べる。 決めるのは「次に何を録るか」の並びだけで、録音リストの正準順も
/// 行集合も動かない。
fn present<L: RecordingRead>(ledger: &mut L, setup: &Setup, mode: Mode) -> Result<Order> {
    let Setup { preset, rules } = setup;

    let recorded: BTreeSet<String> = ledger
        .rows_with_takes()?
        .into_iter()
        .filter(|r| r.adopted.is_some())
        .map(|r| r.row_id)
        .collect();
    let cells = ledger.cells()?;
    // 曲が要る綴りは、そのノートを受け持つ枠ごとに（`REQ-VQ3NW7`, `DEC-SN979J`, `DEC-9VVVG0`）。
    let mut song_required: BTreeMap<SubbankId, BTreeSet<String>> = BTreeMap::new();
    for (_, song) in ledger.songs_in_bank()? {
        for (c, a) in song.required_by_cell(rules, preset.set, &cells, cells.default_color()) {
            song_required.entry(c).or_default().insert(a);
        }
    }
    // 並べるのは台帳の行（`REQ-H7KYYF`, `DEC-V4M7BS`）。
    //
    // **プリセットから生成し直したリストを並べていた。** 詰め直した行も、
    // 録った綴りに合わせて組み直した行も一度も並ばず、録り終えた綴りを
    // もう一度読ませるフルリストの行が出続けた。
    let listed = ledger.listed_rows(preset.set)?;

    // 枠ごとに並べ、枠の並びの順に繋ぐ（`REQ-M5YW6F`, `REQ-TWR4K4`）。
    //
    // **音高を跨いで1本で並べていた。** 被覆を和集合で渡したので、1音高を
    // 録り終えると全部の綴りが揃ったことになり、残りの音高ではどの行も
    // 点が 0——モードに関係なく正準順へ戻っていた。
    //
    // 枠の並びは録る順の既定で、移行した音源では収録音高の昇順と同じ。 並べ直すのは、
    // 各枠の中だけ。 点数は枠の方式で数える——方式の違う枠の綴りを混ぜない。
    let by_cell = ledger.covered_aliases_by_cell()?;
    let none = BTreeSet::new();
    let mut rows = Vec::new();
    for cell in cells.as_slice() {
        let here: Vec<Row> = listed
            .iter()
            .filter(|(c, _)| *c == cell.id)
            .map(|(_, r)| r.clone())
            .collect();
        rows.extend(
            presentation::present(
                rules,
                mode,
                cell.method,
                &here,
                &recorded,
                by_cell.get(&cell.id).unwrap_or(&none),
                song_required.get(&cell.id).unwrap_or(&none),
            )
            .into_iter()
            .map(|id| (cell.id, id)),
        );
    }
    Ok(Order { mode, rows })
}

/// 次に録る行の `(行, 読み上げる文字列)`（`REQ-H7KYYF`, `REQ-VCSD03`）。 `None` なら全部の枠から。
///
/// 提示順の先頭。 提示順が空なら正準順へ落ちる——提示は未収録の行だけを並べるので、
/// 除外や再生成で空になっても、録れる行が残っていれば録れる。
///
/// # Errors
///
/// 台帳を読めない。
pub fn next_row(
    ledger: &mut Ledger,
    order: &Order,
    subbank: Option<SubbankId>,
) -> Result<Option<(String, String)>> {
    for id in order.rows(subbank) {
        if let Some(text) = ledger.unrecorded_row_text(id)? {
            return Ok(Some((id.to_owned(), text)));
        }
    }
    Ok(ledger.first_unrecorded_row(subbank)?)
}

/// 画面に出す枠の1つ（SDL の `Subbank`）。
#[derive(Debug, Clone, PartialEq)]
pub struct SubbankSummary {
    pub id: SubbankId,
    /// `None` は声色なし。
    pub voice_color: Option<VoiceColor>,
    pub method: koeru_core::alias::Method,
    /// 作ったときの方式プリセット。 古い project の枠は持たない。
    pub preset_id: Option<String>,
    /// 収録音階（MIDI）。
    pub tone: i32,
    /// 担当音域。 直していなければ floor 割り当ての既定（`REQ-9TS7B7`）。
    pub range: ToneRange,
    /// 本人が直した範囲か。
    pub range_edited: bool,
    pub rows: usize,
    /// 採用テイクのある行。
    pub recorded_rows: usize,
    /// 固定の見積もり（`DEC-7GMPAZ`）。
    pub remaining_seconds: f64,
    /// 確定したテイクの数。 無効にしたものも数える——消すと一緒に消えるので。
    pub takes: usize,
}

/// 枠を並びの順で（SDL の `RecordingFacet.subbanks`）。
///
/// # Errors
///
/// 台帳を読めない。
pub fn subbanks<L: RecordingRead>(
    ledger: &mut L,
    project: MethodPreset,
) -> std::result::Result<Vec<SubbankSummary>, LedgerError> {
    let records = ledger.subbanks()?;
    let keys: Vec<(Option<&VoiceColor>, i32)> = records
        .iter()
        .map(|s| (s.voice_color.as_ref(), s.tone))
        .collect();
    let defaults = default_ranges(&keys);
    let mut out = Vec::with_capacity(records.len());
    for (s, default) in records.iter().zip(defaults) {
        let set = preset_id_of(s).unwrap_or(project).set;
        let left = ledger.unrecorded_rows_of(s.id, set)?;
        out.push(SubbankSummary {
            id: s.id,
            voice_color: s.voice_color.clone(),
            method: s.method,
            preset_id: s.preset_id.clone(),
            tone: s.tone,
            range: s.edited_range.unwrap_or(default),
            range_edited: s.edited_range.is_some(),
            rows: s.rows,
            recorded_rows: s.recorded_rows,
            remaining_seconds: pace::fixed_seconds(s.method, &left, 1),
            takes: s.takes,
        });
    }
    Ok(out)
}

/// 残り（`REQ-859NB4`）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Remaining {
    pub rows: usize,
    pub seconds: f64,
}

/// 残りの行と、固定の見積もり。 実測は採らない（`DEC-7GMPAZ`）。
///
/// 枠ごとに、台帳にある行のうち採用の無いものを、その枠の方式で数える
/// （`REQ-QSVF0D`, `REQ-TWR4K4`, `DEC-SN979J`）。 **作ったときの方式で数える**
/// ——方式の違う枠が並ぶと、音源に1つの方式で全部の枠を数えた残りは、どの枠の残りでも
/// なくなる。 台帳の行そのもので数えるので、行の ID の形（`s001@G3`、枠の番号つき）
/// に依らず、録った行は減り、詰め直した行は数に入る。
///
/// # Errors
///
/// 台帳を読めない。
pub fn remaining<L: RecordingRead>(ledger: &mut L, project: MethodPreset) -> Result<Remaining> {
    let cells = ledger.cells()?;
    let mut out = Remaining {
        rows: 0,
        seconds: 0.0,
    };
    for cell in cells.as_slice() {
        let left = ledger.unrecorded_rows_of(cell.id, project.set)?;
        out.seconds += pace::fixed_seconds(cell.method, &left, 1);
        out.rows += left.len();
    }
    Ok(out)
}

/// 読みセッションが、最初に引かれたときに1回だけ組むもの。
#[derive(Debug, Default)]
pub(crate) struct PlanCache {
    setup: OnceLock<Arc<Setup>>,
    order: OnceLock<Arc<Order>>,
    subbanks: OnceLock<Arc<Vec<SubbankSummary>>>,
}

/// 最初に呼ばれたときだけ組む。 組めなかったら書かず、次に呼んだときにもう一度試す。
fn once<T>(cell: &OnceLock<Arc<T>>, build: impl FnOnce() -> Result<T>) -> Result<Arc<T>> {
    if let Some(v) = cell.get() {
        return Ok(Arc::clone(v));
    }
    let v = Arc::new(build()?);
    Ok(Arc::clone(cell.get_or_init(|| v)))
}

impl ProjectReadSession {
    /// プロジェクトの作り方。 プリセットは manifest から、綴りの表は台帳の写しから。
    fn setup(&self) -> Result<Arc<Setup>> {
        once(&self.plan.setup, || {
            let runtime = self.runtime.upgrade().ok_or(RuntimeError::LeaseExpired)?;
            let preset = preset_of(&runtime.dir().read_manifest()?);
            let rules = self.with_snapshot(|s| rules_of(s, preset.set))?;
            Ok(Setup { preset, rules })
        })
    }

    /// いまの録る順（`REQ-H7KYYF`）。 自動の移行を済ませた順を返すが、台帳には書かない。
    ///
    /// # Errors
    ///
    /// manifest か台帳を読めない、録音リストを作れない。
    pub fn recording_order(&self) -> Result<Arc<Order>> {
        once(&self.plan.order, || {
            let setup = self.setup()?;
            self.with_snapshot(|s| order(s, &setup))
        })
    }

    /// 枠の一覧を、進み具合と担当音域まで組んで。
    ///
    /// # Errors
    ///
    /// manifest か台帳を読めない。
    pub fn subbank_summaries(&self) -> Result<Arc<Vec<SubbankSummary>>> {
        once(&self.plan.subbanks, || {
            let setup = self.setup()?;
            self.with_snapshot(|s| subbanks(s, setup.preset))
        })
    }

    /// 残りの見積もり（`REQ-859NB4`, `DEC-7GMPAZ`）。
    ///
    /// # Errors
    ///
    /// manifest か台帳を読めない。
    pub fn remaining(&self) -> Result<Remaining> {
        let setup = self.setup()?;
        self.with_snapshot(|s| remaining(s, setup.preset))
    }

    /// 音高ごとの `(録り終えた行, その音高の行の総数)`（`REQ-M5YW6F`）。
    ///
    /// # Errors
    ///
    /// 台帳を読めない。
    pub fn progress_by_tone(&self) -> Result<BTreeMap<i32, (usize, usize)>> {
        self.with_snapshot(RecordingRead::progress_by_tone)
    }

    /// まだ採用テイクが無い行の数。 残量の見積もりが使う（`OBL-ZD1SGQ`）。
    ///
    /// # Errors
    ///
    /// 台帳を読めない。
    pub fn rows_without_take(&self) -> Result<u64> {
        self.with_snapshot(RecordingRead::remaining_rows)
    }

    /// この音源で最後に使ったマイク（`REQ-4GQKKD`）。
    ///
    /// # Errors
    ///
    /// 台帳を読めない。
    pub fn chosen_device(&self) -> Result<Option<String>> {
        self.with_snapshot(RecordingRead::last_device)
    }

    /// ガイドのテンポ（`REQ-XED0WY`、`DEC-0XVAY6`）。
    ///
    /// # Errors
    ///
    /// 台帳を読めない。
    pub fn guide_tempo(&self) -> Result<GuideTempo> {
        self.with_snapshot(RecordingRead::guide_tempo)
    }

    /// いま録っている1回の予定。 孤児と書きかけは入らない。
    ///
    /// # Errors
    ///
    /// 台帳を読めない。
    pub fn active_capture(&self) -> Result<Option<CaptureIntent>> {
        Ok(self
            .with_snapshot(RecordingRead::open_intents)?
            .into_iter()
            .find(|i| i.state == IntentState::Open))
    }
}
