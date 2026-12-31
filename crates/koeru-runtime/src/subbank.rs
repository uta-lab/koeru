//! サブバンクの枠（`DEC-SN979J`）。 一覧・足す・付け替える・並べ替える・担当音域・消す。
//!
//! **どれも収録セッションを始め直さない**（`REQ-RJ3JMN`）。 開いている台帳の書き手だけを
//! 使う。 枠を足しても消しても、録っている途中のセッションはそのまま続く。
//!
//! 録っている途中かどうかは収録の状態が持つので、呼ぶ側が見る。 画面が読み直す確認キューも
//! 同じ。 GraphQL からは [`SubbankHost`] を通って、その側へ届く。
//!
//! 断る理由は値で返す（`DEC-F4THVT`）。 [`SubbankError`] になるのは台帳やファイルを扱えない
//! ときだけ。

use std::path::Path;

pub use koeru_core::db::subbank::SubbankRefusal;
use koeru_core::db::subbank::{NewSubbank, PresetChange, SubbankRecord, SubbankRevision};
use koeru_core::db::{Ledger, LedgerError};
use koeru_core::presamp::Rules;
use koeru_core::preset::{MethodPreset, PresetError};
use koeru_core::project::{Manifest, Method, ProjectDir, ProjectError};
use koeru_failure::{Class, Failure};
use koeru_model::id::SubbankId;
use koeru_model::subbank::{ToneRange, ToneRangeError, VoiceColor, default_ranges};

use crate::host::{Applied, Based, HostFailure};
use crate::lease::ProjectLease;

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

/// 入力のどこが通らなかったか（SDL の `InputViolation`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Violation {
    /// 入力の中の場所。 SDL の欄の名前。
    pub field: &'static str,
    pub code: &'static str,
}

/// 枠の操作を断った理由。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SubbankDenied {
    /// 台帳が断った。
    Refused(SubbankRefusal),
    /// 入力が通らない。 直さずに送り直しても同じになる。
    Invalid(Violation),
}

impl From<SubbankRefusal> for SubbankDenied {
    fn from(r: SubbankRefusal) -> Self {
        Self::Refused(r)
    }
}

/// 枠の操作の答え。
pub type SubbankAnswer<T> = Result<T, SubbankDenied>;

/// 枠の操作が、台帳やファイルを扱えなかった。
#[derive(Debug, thiserror::Error)]
pub enum SubbankError {
    #[error(transparent)]
    Ledger(#[from] LedgerError),

    #[error(transparent)]
    Project(#[from] ProjectError),

    #[error(transparent)]
    Preset(#[from] PresetError),

    /// パスは載せない。
    #[error("ファイルの読み書きが失敗した")]
    Io(#[from] std::io::Error),
}

impl Failure for SubbankError {
    fn code(&self) -> &'static str {
        match self {
            Self::Ledger(e) => e.code(),
            Self::Project(e) => e.code(),
            Self::Preset(e) => e.code(),
            Self::Io(_) => "subbank.io",
        }
    }

    fn class(&self) -> Class {
        match self {
            Self::Ledger(e) => e.class(),
            Self::Project(e) => e.class(),
            Self::Preset(e) => e.class(),
            Self::Io(e) => koeru_failure::io_class(e),
        }
    }
}

/// 断りは中の値、扱えなかったことは外の失敗。
type Attempt<T> = Result<SubbankAnswer<T>, SubbankError>;

/// 足す枠（SDL の `AddSubbankInput`）。
#[derive(Debug, Clone, Copy)]
pub struct AddSubbank<'a> {
    /// `None` は声色なし。
    pub voice_color: Option<&'a str>,
    pub preset: &'a str,
    pub tone: i32,
    /// この枠の後ろに置く。 `None` は末尾。
    pub after: Option<SubbankId>,
}

/// 付け替え（SDL の `ReviseSubbankInput`）。 `None` の欄は変えない。
#[derive(Debug, Clone, Copy, Default)]
pub struct ReviseSubbank<'a> {
    pub voice_color: Option<&'a str>,
    /// 声色なしへ戻す。 `voice_color` と同時には指せない。
    pub clear_voice_color: bool,
    pub tone: Option<i32>,
    pub preset: Option<&'a str>,
}

/// 入力を確かめ終えた付け替え。
#[derive(Debug, Clone)]
pub struct CheckedRevision {
    voice_color: Option<VoiceColor>,
    clear_voice_color: bool,
    tone: Option<i32>,
    preset: Option<MethodPreset>,
}

impl CheckedRevision {
    /// 収録音階か方式を変えるか。 変えるものは、録っている途中には当てない
    /// ——録っている行の音高が確定の前に変わると、テイクが置かれる場所と行の音高が
    /// 食い違う。
    #[must_use]
    pub const fn moves_takes(&self) -> bool {
        self.tone.is_some() || self.preset.is_some()
    }
}

/// 消した結果（SDL の `SubbankRemoved`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SubbankRemoval {
    pub subbank: SubbankId,
    pub removed_takes: usize,
}

fn invalid(field: &'static str, code: &'static str) -> SubbankDenied {
    SubbankDenied::Invalid(Violation { field, code })
}

/// 声色の綴り。 空の綴りは声色なしと区別できないので通さない。
fn voice_color(field: &'static str, name: &str) -> SubbankAnswer<VoiceColor> {
    VoiceColor::parse(name).ok_or_else(|| invalid(field, "subbank.empty_voice_color"))
}

fn tone(field: &'static str, midi: i32) -> SubbankAnswer<i32> {
    if koeru_model::subbank::is_recordable_tone(midi) {
        Ok(midi)
    } else {
        Err(invalid(field, "subbank.tone_out_of_range"))
    }
}

fn preset(field: &'static str, id: &str) -> SubbankAnswer<MethodPreset> {
    koeru_core::preset::by_id(id).ok_or_else(|| invalid(field, "preset.unknown"))
}

/// 担当音域の誤りを、入力の場所と code へ。
#[must_use]
pub const fn range_violation(e: ToneRangeError) -> Violation {
    let code = match e {
        ToneRangeError::OutOfRange => "subbank.tone_range_out_of_range",
        ToneRangeError::Inverted => "subbank.tone_range_inverted",
    };
    Violation {
        field: "range",
        code,
    }
}

/// manifest の方式プリセット（`REQ-QSVF0D`）。
///
/// 開いている音源に紐づけない。 ライブラリの一覧は、開いていない音源の manifest からも引く。
///
/// id を持たない古いプロジェクトは、`method` から引く。
#[must_use]
pub fn preset_of(manifest: &Manifest) -> MethodPreset {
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
pub fn manifest_method(p: &MethodPreset, multi_pitch: bool) -> Method {
    match (p.method, multi_pitch) {
        (koeru_core::alias::Method::Single, _) => Method::Single,
        (koeru_core::alias::Method::Cvvc, _) => Method::Cvvc,
        (koeru_core::alias::Method::Sequential, false) => Method::Sequential,
        (koeru_core::alias::Method::Sequential, true) => Method::MultiPitchSequential,
    }
}

/// 枠を並びの順で（SDL の `RecordingFacet.subbanks`）。
///
/// # Errors
///
/// 台帳を読めない。
pub fn list(ledger: &mut Ledger, manifest: &Manifest) -> Result<Vec<SubbankSummary>, LedgerError> {
    let project = preset_of(manifest);
    let records = ledger.subbanks()?;
    let keys: Vec<(Option<&VoiceColor>, i32)> = records
        .iter()
        .map(|s| (s.voice_color.as_ref(), s.tone))
        .collect();
    let defaults = default_ranges(&keys);
    let mut out = Vec::with_capacity(records.len());
    for (s, default) in records.iter().zip(defaults) {
        let set = s
            .preset_id
            .as_deref()
            .and_then(koeru_core::preset::by_id)
            .unwrap_or(project)
            .set;
        let left = ledger.unrecorded_rows_of(s.id, set)?;
        out.push(summary(s, default, &left));
    }
    Ok(out)
}

fn all(ledger: &mut Ledger, dir: &ProjectDir) -> Result<Vec<SubbankSummary>, SubbankError> {
    Ok(list(ledger, &dir.read_manifest()?)?)
}

/// 1つの枠を、一覧と同じ形で。 足した・付け替えた直後に返す。
fn one(ledger: &mut Ledger, dir: &ProjectDir, id: SubbankId) -> Attempt<SubbankSummary> {
    Ok(all(ledger, dir)?
        .into_iter()
        .find(|s| s.id == id)
        .ok_or_else(|| SubbankRefusal::UnknownSubbank.into()))
}

/// 指した枠が無い失敗。 旧い口と GraphQL が同じ code を返す。
#[must_use]
pub fn unknown_subbank() -> HostFailure {
    let e = LedgerError::UnknownSubbank;
    let outcome = e.class().outcome();
    HostFailure::of(e, outcome)
}

/// 枠を足す（SDL の `addSubbank`、`REQ-TWR4K4`）。 足した枠は未収録から始まる。
///
/// # Errors
///
/// 録音リストを作れない、台帳かディレクトリを書けない。
pub fn add(
    ledger: &mut Ledger,
    dir: &ProjectDir,
    rules: &Rules,
    input: &AddSubbank<'_>,
) -> Attempt<SubbankSummary> {
    let color = match input.voice_color.map(|c| voice_color("voiceColor", c)) {
        None => None,
        Some(Ok(c)) => Some(c),
        Some(Err(d)) => return Ok(Err(d)),
    };
    let (preset, tone) = match (preset("preset", input.preset), tone("tone", input.tone)) {
        (Ok(p), Ok(t)) => (p, t),
        (Err(d), _) | (_, Err(d)) => return Ok(Err(d)),
    };
    let list = preset.reclist(rules)?;
    let added = ledger.add_subbank(&NewSubbank {
        voice_color: color.as_ref(),
        method: preset.method,
        preset_id: preset.id,
        tone,
        after: input.after,
        list: &list,
        rules,
    })?;
    let id = match added {
        Ok(id) => id,
        Err(r) => return Ok(Err(r.into())),
    };
    ensure_tone_dirs(ledger, dir)?;
    one(ledger, dir, id)
}

/// 付け替えの入力を確かめる。
///
/// # Errors
///
/// 入力が通らない。
pub fn check_revision(input: &ReviseSubbank<'_>) -> SubbankAnswer<CheckedRevision> {
    if input.clear_voice_color && input.voice_color.is_some() {
        return Err(invalid("clearVoiceColor", "subbank.voice_color_and_clear"));
    }
    Ok(CheckedRevision {
        voice_color: input
            .voice_color
            .map(|c| voice_color("voiceColor", c))
            .transpose()?,
        clear_voice_color: input.clear_voice_color,
        tone: input.tone.map(|t| tone("tone", t)).transpose()?,
        preset: input.preset.map(|p| preset("preset", p)).transpose()?,
    })
}

/// 枠の声色・収録音階・方式プリセットを付け替える（SDL の `reviseSubbank`、`REQ-8HS7D5`）。
///
/// 録っている途中に [`CheckedRevision::moves_takes`] のものを当てないのは、呼ぶ側の持ち分。
///
/// # Errors
///
/// 録音リストを作れない、台帳かディレクトリを書けない。
pub fn revise(
    ledger: &mut Ledger,
    dir: &ProjectDir,
    rules: &Rules,
    id: SubbankId,
    revision: &CheckedRevision,
) -> Attempt<SubbankSummary> {
    let list = match revision.preset {
        Some(p) => Some(p.reclist(rules)?),
        None => None,
    };
    let change = SubbankRevision {
        voice_color: if revision.clear_voice_color {
            Some(None)
        } else {
            revision.voice_color.as_ref().map(Some)
        },
        tone: revision.tone,
        preset: revision
            .preset
            .zip(list.as_deref())
            .map(|(p, list)| PresetChange {
                preset_id: p.id,
                method: p.method,
                list,
                rules,
            }),
    };
    if let Err(r) = ledger.revise_subbank(id, &change)? {
        return Ok(Err(r.into()));
    }
    ensure_tone_dirs(ledger, dir)?;
    one(ledger, dir, id)
}

/// 枠を並べ替える（SDL の `reorderSubbanks`）。 `order` はすべての枠を1回ずつ。
///
/// # Errors
///
/// 台帳を書けない。
pub fn reorder(
    ledger: &mut Ledger,
    dir: &ProjectDir,
    order: &[SubbankId],
) -> Attempt<Vec<SubbankSummary>> {
    if let Err(r) = ledger.reorder_subbanks(order)? {
        return Ok(Err(r.into()));
    }
    Ok(Ok(all(ledger, dir)?))
}

/// 枠の担当音域を直す（SDL の `setSubbankToneRange`、`REQ-9TS7B7`）。 `None` で既定へ戻す。
///
/// 返すのは、直した枠と、同じ声色で担当音域が動いた枠。 重なりも隙間も弾かない
/// （`Q-JE4KDK`）。
///
/// # Errors
///
/// 台帳を書けない。
pub fn set_tone_range(
    ledger: &mut Ledger,
    dir: &ProjectDir,
    id: SubbankId,
    range: Option<(i32, i32)>,
) -> Attempt<Vec<SubbankSummary>> {
    let range = match range
        .map(|(low, high)| ToneRange::edited(low, high))
        .transpose()
    {
        Ok(r) => r,
        Err(e) => return Ok(Err(SubbankDenied::Invalid(range_violation(e)))),
    };
    let before = all(ledger, dir)?;
    if let Err(r) = ledger.set_subbank_tone_range(id, range)? {
        return Ok(Err(r.into()));
    }
    let Some(color) = before
        .iter()
        .find(|s| s.id == id)
        .map(|s| s.voice_color.clone())
    else {
        return Ok(Err(SubbankRefusal::UnknownSubbank.into()));
    };
    Ok(Ok(all(ledger, dir)?
        .into_iter()
        .filter(|s| {
            s.id == id
                || (s.voice_color == color
                    && before.iter().any(|b| {
                        b.id == s.id && (b.range, b.range_edited) != (s.range, s.range_edited)
                    }))
        })
        .collect()))
}

/// 消した枠。 テイクのファイルは、台帳の書き手を手放してから [`delete_files`] で消す。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Removed {
    pub removal: SubbankRemoval,
    files: Vec<String>,
}

/// 枠を消す（SDL の `removeSubbank`、`REQ-H6WX9Q`）。 その枠の行とテイクと音声が消え、
/// ほかの枠は変わらない（`INV-SS117D`）。
///
/// 録っている途中に消さないのと、確認キューを読み直すのは、呼ぶ側の持ち分。
///
/// # Errors
///
/// 台帳を書けない。
pub fn remove(ledger: &mut Ledger, id: SubbankId, acknowledged_takes: usize) -> Attempt<Removed> {
    let removed = match ledger.remove_subbank(id, acknowledged_takes)? {
        Ok(r) => r,
        Err(r) => return Ok(Err(r.into())),
    };
    Ok(Ok(Removed {
        removal: SubbankRemoval {
            subbank: id,
            removed_takes: removed.takes,
        },
        files: removed.files,
    }))
}

/// 消した枠のテイクのファイルを消す。 無ければそれでよい。
///
/// 消せなくても続ける。 台帳はもう確定しているので、残ったファイルは次回の起動時検証
/// （`REQ-BH5TQ4`）に孤児として出る。
pub fn delete_files(dir: &ProjectDir, removed: &Removed) {
    for rel in &removed.files {
        let wav = dir.root().join(rel);
        if let Ok(frq) = koeru_core::frq::frq_path(&wav) {
            delete_take_file(&frq);
        }
        delete_take_file(&wav);
    }
}

/// 多音階になったら、音高ごとのサブディレクトリを揃える（`REQ-8KSMYN`）。
///
/// 枠を足して音階が2つになると、それまでの音階のテイクも次からはサブディレクトリへ
/// 置く。 作るときと同じく、録る前に全部作っておく。
fn ensure_tone_dirs(ledger: &mut Ledger, dir: &ProjectDir) -> Result<(), SubbankError> {
    let tones = ledger.recording_tones()?;
    if tones.len() > 1 {
        let audio = dir.audio_dir();
        for t in &tones {
            std::fs::create_dir_all(audio.join(koeru_core::tone::name(*t)))?;
        }
    }
    Ok(())
}

fn summary(
    s: &SubbankRecord,
    default: ToneRange,
    left: &[koeru_core::reclist::Row],
) -> SubbankSummary {
    SubbankSummary {
        id: s.id,
        voice_color: s.voice_color.clone(),
        method: s.method,
        preset_id: s.preset_id.clone(),
        tone: s.tone,
        range: s.edited_range.unwrap_or(default),
        range_edited: s.edited_range.is_some(),
        rows: s.rows,
        recorded_rows: s.recorded_rows,
        remaining_seconds: koeru_core::pace::fixed_seconds(s.method, left, 1),
        takes: s.takes,
    }
}

fn delete_take_file(path: &Path) {
    match std::fs::remove_file(path) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => {
            // パスは載せない（トレースのホワイトリスト方針、`AGENTS.md` の禁止事項3）。
            koeru_failure::record(
                "subbank.delete_file_failed",
                koeru_failure::io_class(&e),
                koeru_failure::Outcome::Committed,
                "subbank.delete_file",
            );
        }
    }
}

// ## 持つ側の口

/// `addSubbank` の要求。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AddRequest {
    pub voice_color: Option<String>,
    pub preset: String,
    pub tone: i32,
    pub after: Option<SubbankId>,
}

/// `reviseSubbank` の要求。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReviseRequest {
    pub base_revision: String,
    pub subbank: SubbankId,
    pub voice_color: Option<String>,
    pub clear_voice_color: bool,
    pub tone: Option<i32>,
    pub preset: Option<String>,
}

/// `reorderSubbanks` の要求。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReorderRequest {
    pub base_revision: String,
    pub order: Vec<SubbankId>,
}

/// `setSubbankToneRange` の要求。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToneRangeRequest {
    pub base_revision: String,
    pub subbank: SubbankId,
    /// `(下端, 上端)` の MIDI。 省くと既定へ戻す。
    pub range: Option<(i32, i32)>,
}

/// `removeSubbank` の要求。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoveRequest {
    pub base_revision: String,
    pub subbank: SubbankId,
    /// 本人に示した、消えるテイクの数。
    pub acknowledged_takes: usize,
}

/// 持つ側の答え。
pub type Hosted<T> = Result<Applied<T>, HostFailure>;

/// 枠の意図を、収録の状態を持つ側で走らせる口。
///
/// 実装は貸与を確かめ、収録の状態の鍵の下で走らせる。 台帳へは [`crate::host::write`] か
/// [`crate::host::write_based`] で当てる。
pub trait SubbankHost: Send + Sync + 'static {
    /// # Errors
    ///
    /// 貸与が切れている、台帳やファイルを扱えない。
    fn add(
        &self,
        lease: ProjectLease,
        request: &AddRequest,
    ) -> Hosted<SubbankAnswer<SubbankSummary>>;

    /// # Errors
    ///
    /// 貸与が切れている、台帳やファイルを扱えない。
    fn revise(
        &self,
        lease: ProjectLease,
        request: &ReviseRequest,
    ) -> Hosted<Based<SubbankAnswer<SubbankSummary>>>;

    /// # Errors
    ///
    /// 貸与が切れている、台帳やファイルを扱えない。
    fn reorder(
        &self,
        lease: ProjectLease,
        request: &ReorderRequest,
    ) -> Hosted<Based<SubbankAnswer<Vec<SubbankSummary>>>>;

    /// # Errors
    ///
    /// 貸与が切れている、台帳やファイルを扱えない。
    fn set_tone_range(
        &self,
        lease: ProjectLease,
        request: &ToneRangeRequest,
    ) -> Hosted<Based<SubbankAnswer<Vec<SubbankSummary>>>>;

    /// # Errors
    ///
    /// 貸与が切れている、台帳やファイルを扱えない。
    fn remove(
        &self,
        lease: ProjectLease,
        request: &RemoveRequest,
    ) -> Hosted<Based<SubbankAnswer<SubbankRemoval>>>;
}
