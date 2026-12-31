//! 音源の姿を台帳から求める。 環と色、歌える曲の数、完成と手渡しの状態。
//!
//! 読みは [`LedgerRead`] 越しなので、書き手からも、版を固定した読みからも同じ値になる。

use koeru_core::db::LedgerRead;
use koeru_core::project::{Manifest, Method};
use koeru_core::song::{self, Song, SongStatus};
use koeru_core::voice::{self, VoiceTint};
use koeru_formats::wav::MASTER_RATE_HZ;
use koeru_model::image_color::ImageColor;

use crate::error::RuntimeError;

/// 完成と手渡しの状態。 [`VoiceState`] が持つ。
pub use koeru_core::project::{CoverageState, HandoffState};

type Result<T> = std::result::Result<T, RuntimeError>;

/// 音源のいまの姿。環と色に要るもの一式。
#[derive(Debug, Clone, PartialEq)]
pub struct VoiceState {
    /// 表示名。ライブラリの一覧では manifest から別に読むので、そこでは空。
    pub display_name: String,
    /// 作り方。同上。
    pub method: String,
    /// 録音リストの行の数。
    pub rows: u32,
    /// サブバンクの枠の数。
    pub subbanks: u32,
    /// 収録済み単位の数。
    pub covered: usize,
    /// 必要な単位の数。
    pub required: usize,
    /// いま歌える曲の数（`REQ-TX88WX`）。
    pub singable_songs: usize,
    /// バンクに入っている曲の数。
    pub songs_in_bank: usize,
    /// 五十音の行ごとの `(収録済み, 全体)`。環1本につき1組（`DEC-ZKQGJ0`）。
    pub rings: Vec<(u32, u32)>,
    /// 声から作った色。1つも録れていなければ `None`（`DEC-V1HS9G`）。
    pub color: Option<VoiceTint>,
    /// 本人が選んだイメージカラー。 選んでいなければ `None`（`DEC-DE1SN0`）。
    /// 選んでいれば、声から作った色に勝つ。
    pub image_color: Option<ImageColor>,
    /// 完成の状態。 書き出しの履歴を見ない（`INV-Y8VPSX`）。
    pub coverage: CoverageState,
    /// 手渡しの状態。 完成の判定はこれを見ない（`REQ-7Z970N`）。
    pub handoff: HandoffState,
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
/// 台帳を読めないとき。
pub fn rules_of(
    ledger: &mut impl LedgerRead,
    set: koeru_core::inventory::UnitSet,
) -> Result<koeru_core::presamp::Rules> {
    Ok(ledger.presamp_snapshot()?.map_or_else(
        || koeru_core::presamp::Rules::builtin(set),
        |t| koeru_core::presamp::parse(&t).or_builtin(set),
    ))
}

/// manifest から方式プリセットを引く（`REQ-QSVF0D`）。
///
/// manifest が持つのは識別子だけ。 古いプロジェクトは識別子を持たないので、
/// 方式から引く（`Manifest::preset_id` は後から足した）。
#[must_use]
pub fn preset_of(manifest: &Manifest) -> koeru_core::preset::MethodPreset {
    let multi = matches!(manifest.method, Method::MultiPitchSequential);
    manifest
        .preset_id
        .as_deref()
        .and_then(koeru_core::preset::by_id)
        .unwrap_or_else(|| {
            koeru_core::preset::builtin()
                .into_iter()
                .find(|p| manifest_method(p, multi) == manifest.method)
                .unwrap_or_else(|| {
                    koeru_core::preset::by_id("single")
                        .unwrap_or_else(|| unreachable!("同梱プリセットに single がある"))
                })
        })
}

/// manifest に書く方式（`REQ-QSVF0D`）。
///
/// 多音階かどうかで別の名前になる。 `project::Method` は方式と音階数を
/// 1つの列挙で持っているので、ここで畳む。
#[must_use]
pub fn manifest_method(p: &koeru_core::preset::MethodPreset, multi_pitch: bool) -> Method {
    match (p.method, multi_pitch) {
        (koeru_core::alias::Method::Single, _) => Method::Single,
        (koeru_core::alias::Method::Cvvc, _) => Method::Cvvc,
        (koeru_core::alias::Method::Sequential, false) => Method::Sequential,
        (koeru_core::alias::Method::Sequential, true) => Method::MultiPitchSequential,
    }
}

/// 曲ごとの状態を、開いた台帳から求める（`REQ-WP18MC`, `REQ-TX88WX`, `REQ-0G4YNG`）。
///
///
/// # Errors
///
/// 台帳を読めないとき。
pub fn song_status_of(
    ledger: &mut impl LedgerRead,
    rules: &koeru_core::presamp::Rules,
    preset: koeru_core::preset::MethodPreset,
) -> Result<Vec<SongStatus>> {
    // 綴りで突き合わせる（`REQ-63528B`）。 **仮名で引いていた**ので、
    // 連続音や CVVC では必要集合と交わらず、曲が永久に「歌えない」ままだった。
    //
    // 枠ごとに渡す（`REQ-M5YW6F`, `DEC-SN979J`, `DEC-9VVVG0`）。 試唱と同じく、ノートごとに
    // そのノートが使える枠だけで、その枠の方式で解く。
    let cells = ledger.cells()?;
    let covered = ledger.covered_aliases_by_cell()?;
    let songs: Vec<(String, Song)> = ledger.songs_in_bank()?;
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
/// 台帳を読めないとき。
pub fn cell_presets(
    ledger: &mut impl LedgerRead,
    project: koeru_core::preset::MethodPreset,
) -> Result<std::collections::BTreeMap<koeru_model::id::SubbankId, koeru_core::preset::MethodPreset>>
{
    Ok(ledger
        .subbanks()?
        .into_iter()
        .map(|s| {
            let preset = s
                .preset_id
                .as_deref()
                .and_then(koeru_core::preset::by_id)
                .filter(|p| p.method == s.method)
                .or_else(|| Some(project).filter(|p| p.method == s.method))
                .or_else(|| {
                    koeru_core::preset::builtin()
                        .into_iter()
                        .find(|p| p.method == s.method)
                })
                .unwrap_or(project);
            (s.id, preset)
        })
        .collect())
}

/// 枠ごとの録音リスト（その枠の方式プリセットが作るもの、`REQ-3C7JZY`）。
///
/// # Errors
///
/// 台帳を読めないとき。
pub fn full_lists_by_cell(
    ledger: &mut impl LedgerRead,
    rules: &koeru_core::presamp::Rules,
    cells: &koeru_model::subbank::Cells,
    project: koeru_core::preset::MethodPreset,
) -> Result<std::collections::BTreeMap<koeru_model::id::SubbankId, Vec<koeru_core::reclist::Row>>> {
    let presets = cell_presets(ledger, project)?;
    // 同じプリセットの枠が並ぶ（声色違いなど）。 リストの生成は枠の数だけ繰り返さない。
    let mut made: std::collections::BTreeMap<&'static str, Vec<koeru_core::reclist::Row>> =
        std::collections::BTreeMap::new();
    let mut out = std::collections::BTreeMap::new();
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

/// 環と色を、開いた台帳から求める（`DEC-ZKQGJ0`, `DEC-V1HS9G`）。
///
/// 分母は環の総和で取る。 [`Progress`] はインベントリの件数を分母にしているが、
/// 環は台帳の録音リストから作るので、別々に数えると一覧の「30 / 144 音」と
/// 環の閉じ具合が食い違いうる。同じ出どころから両方を出す。
///
/// # Errors
///
/// 台帳を読めないとき。
pub fn voice_state(
    ledger: &mut impl LedgerRead,
    rules: &koeru_core::presamp::Rules,
    preset: koeru_core::preset::MethodPreset,
    display_name: &str,
) -> Result<VoiceState> {
    let rings = ledger.coverage_by_kana_row()?;
    let songs = song_status_of(ledger, rules, preset)?;
    let traits = voice::traits_of(&ledger.adopted_voice(MASTER_RATE_HZ)?);
    let required: std::collections::BTreeSet<String> = koeru_core::inventory::units(preset.set)
        .iter()
        .map(|u| u.kana.to_owned())
        .collect();
    // oto の検証はまだ通していない。 全部録れても `AwaitingOto` で止まる。
    let coverage = koeru_core::project::coverage_state(
        &required,
        &ledger.covered_units()?,
        false,
        display_name,
    );
    let handoff = if ledger.has_been_exported()? {
        HandoffState::Exported
    } else {
        HandoffState::NotExported
    };
    Ok(VoiceState {
        coverage,
        handoff,
        display_name: display_name.to_owned(),
        method: String::new(),
        rows: u32::try_from(ledger.rows_with_takes()?.len()).unwrap_or(u32::MAX),
        subbanks: u32::try_from(ledger.subbanks()?.len()).unwrap_or(u32::MAX),
        covered: rings.iter().map(|(c, _)| *c as usize).sum(),
        required: rings.iter().map(|(_, t)| *t as usize).sum(),
        singable_songs: song::singable_count(&songs),
        songs_in_bank: songs.len(),
        rings,
        color: traits.as_ref().map(VoiceTint::from_traits),
        image_color: ledger.image_color()?,
    })
}

/// 枠が作られたときの方式プリセット（`DEC-SN979J`）。 プリセットを持たない枠（移行前の
/// 古い project から作った枠）は `None` で、呼び出し側が project のプリセットへ倒す。
///
/// # Errors
///
/// 台帳を読めないとき。
pub fn subbank_preset(
    ledger: &mut impl LedgerRead,
    subbank: koeru_model::id::SubbankId,
) -> Result<Option<koeru_core::preset::MethodPreset>> {
    Ok(ledger
        .subbanks()?
        .into_iter()
        .find(|s| s.id == subbank)
        .and_then(|s| s.preset_id)
        .and_then(|p| koeru_core::preset::by_id(&p)))
}
