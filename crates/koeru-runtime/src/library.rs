//! ライブラリ。 project を挙げる・作る・名前を変える。
//!
//! # 作ると改名の受領証
//!
//! どちらも開いていない project に対する意図なので、受領証は台帳ではなくライブラリの
//! 根の1つのファイルに置く（`DEC-NWRM7M` の `operationId`）。 **古い順に捨てない。**
//! 捨てた操作の送り直しは新しい操作に見え、project がもう1つ増える。
//!
//! 作る project の識別子は `operationId` にする。 受領証を書く前に落ちても、送り直しが
//! 2つ目の project を作らない。

use std::fs;
use std::io;
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard};

use koeru_core::db::{Ledger, LedgerError, OperationId};
use koeru_core::preset::PresetError;
use koeru_core::project::{Library, Manifest, ProjectDir, ProjectError};
use koeru_core::tone::ToneError;
use koeru_core::ust;
use koeru_failure::{Class, Failure, Outcome};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::error::RuntimeError;
use crate::time::now_rfc3339;
use crate::voice::{VoiceState, manifest_method, preset_of, rules_of, voice_state};

/// 受領証のファイルの名前。 ライブラリの根に置く。 一覧はディレクトリだけを読む。
const RECEIPTS_FILE: &str = "operations.json";

/// ライブラリへの意図が失敗した理由。 本人の入力は文に差し込まない（`DEC-F4THVT`）。
#[derive(Debug, thiserror::Error)]
pub enum LibraryError {
    #[error("知らない方式プリセット")]
    UnknownPreset,

    #[error(transparent)]
    Tones(#[from] ToneError),

    #[error("presamp.ini を読めない。UTF-8 か Shift_JIS で保存してほしい")]
    UnreadableRules,

    #[error("名前を空にはできない。1文字以上入れてほしい")]
    EmptyName,

    /// 同じ操作の前の試みが、途中で止まっている。
    #[error("作りかけの音源が残っている")]
    Unfinished,

    #[error("ライブラリの記録を読めない")]
    ReadReceipts(#[source] io::Error),

    #[error("ライブラリの記録が壊れている")]
    CorruptReceipts(#[source] serde_json::Error),

    #[error("入出力に失敗した")]
    Io(#[from] io::Error),

    #[error(transparent)]
    Project(#[from] ProjectError),

    #[error(transparent)]
    Ledger(#[from] LedgerError),

    #[error(transparent)]
    Reclist(#[from] PresetError),

    #[error(transparent)]
    Voice(#[from] RuntimeError),
}

impl Failure for LibraryError {
    fn code(&self) -> &'static str {
        match self {
            Self::UnknownPreset => "preset.unknown",
            Self::Tones(e) => e.code(),
            Self::UnreadableRules => "presamp.unreadable",
            Self::EmptyName => "app.empty_name",
            Self::Unfinished => "project.create_incomplete",
            Self::ReadReceipts(_) => "library.receipts_unreadable",
            Self::CorruptReceipts(_) => "library.receipts_corrupt",
            Self::Io(_) => "library.io",
            Self::Project(e) => e.code(),
            Self::Ledger(e) => e.code(),
            Self::Reclist(e) => e.code(),
            Self::Voice(e) => e.code(),
        }
    }

    fn class(&self) -> Class {
        match self {
            Self::UnknownPreset | Self::UnreadableRules | Self::EmptyName => Class::InvalidInput,
            Self::Tones(e) => e.class(),
            Self::Unfinished | Self::CorruptReceipts(_) => Class::Corrupt,
            Self::ReadReceipts(e) | Self::Io(e) => koeru_failure::io_class(e),
            Self::Project(e) => e.class(),
            Self::Ledger(e) => e.class(),
            Self::Reclist(e) => e.class(),
            Self::Voice(e) => e.class(),
        }
    }
}

/// ライブラリに並ぶ音源1つ分（`DEC-M2SG2E` の声の並び）。
///
/// 名前と数だけでは足りない。 一覧に環と色を出すので、音源ごとに台帳を読む
/// （`Q-N5K70M`）。読めない音源も落とさず、読めたところまでを返す。
#[derive(Debug, Clone, PartialEq)]
pub struct LibraryEntry {
    pub id: Uuid,
    /// manifest が読めなければ `None`。
    pub manifest: Option<Manifest>,
    /// 台帳から読めた到達度。読めなければ `None`。 `migration` が `Current`
    /// でないときは読まない——一覧は読み取り専用で開き、台帳を移行しない。
    pub state: Option<VoiceState>,
    /// 台帳の migration の状態（`DEC-32RA06`）。
    pub migration: LibraryMigrationState,
}

/// 一覧の行の中身（名前と到達度）を出せない理由。
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum Unreadable {
    #[error("音源の情報を読めない")]
    Manifest,

    #[error("音源を開くと、記録が新しい形に移る")]
    Pending,

    #[error("新しい版の KOERU で作られた音源")]
    Newer,

    #[error("音源の記録を移せなかった")]
    Failed,

    #[error("音源の記録を読めない")]
    Ledger,
}

impl Failure for Unreadable {
    fn code(&self) -> &'static str {
        match self {
            Self::Manifest => "project.manifest_unreadable",
            Self::Pending => "project.migration_pending",
            Self::Newer => "project.newer_version",
            Self::Failed => "project.migration_failed",
            Self::Ledger => "project.ledger_unreadable",
        }
    }

    fn class(&self) -> Class {
        match self {
            Self::Pending => Class::Rejected,
            Self::Newer => Class::Unsupported,
            Self::Manifest | Self::Failed | Self::Ledger => Class::Corrupt,
        }
    }
}

impl LibraryEntry {
    /// 名前と到達度の両方が読めていれば、その2つ。 読めなければ理由。
    ///
    /// # Errors
    ///
    /// manifest か台帳が読めない（[`Unreadable`]）。
    pub fn readable(&self) -> Result<(&Manifest, &VoiceState), Unreadable> {
        let manifest = self.manifest.as_ref().ok_or(Unreadable::Manifest)?;
        match (&self.migration, &self.state) {
            (_, Some(state)) => Ok((manifest, state)),
            (LibraryMigrationState::Pending, None) => Err(Unreadable::Pending),
            (LibraryMigrationState::Newer, None) => Err(Unreadable::Newer),
            (LibraryMigrationState::Failed { .. }, None) => Err(Unreadable::Failed),
            (_, None) => Err(Unreadable::Ledger),
        }
    }
}

/// 一覧に出す、台帳の migration の状態。 読み取り専用で開いて分かる範囲だけ。
///
/// 一覧はここで移行しない（`open_project` が移行する）。 `Current` のときだけ
/// [`LibraryEntry::state`] を読む。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LibraryMigrationState {
    /// 今の版（または台帳がまだ無い新規）。
    Current,
    /// バイナリの知っている版のうち、まだ当たっていないものがある。 開けば移行する。
    Pending,
    /// バイナリの知らない版で作られている。 このビルドでは開けない。
    Newer,
    /// 前回の移行が失敗した記録が残っている。 `project.db` は移行前のまま。
    Failed { code: String },
    /// 台帳の状態を読めなかった（開けない、壊れている）。
    Unknown,
}

/// ライブラリの一覧に出す migration の状態（`DEC-32RA06`）。
///
/// 前回の移行が失敗した記録があれば、それを優先して出す
/// ——台帳は移行前のままなので、状態を読んでも `Pending` にしかならない。
fn migration_state(dir: &koeru_core::project::ProjectDir) -> LibraryMigrationState {
    if let Some(failure) = dir.migration_failure() {
        return LibraryMigrationState::Failed { code: failure.code };
    }
    match koeru_core::db::migration_state(&dir.db_path()) {
        Ok(koeru_core::db::MigrationState::Fresh | koeru_core::db::MigrationState::Current) => {
            LibraryMigrationState::Current
        }
        Ok(koeru_core::db::MigrationState::Pending) => LibraryMigrationState::Pending,
        Ok(koeru_core::db::MigrationState::Newer) => LibraryMigrationState::Newer,
        Err(_) => LibraryMigrationState::Unknown,
    }
}

/// project 1つぶんの一覧の行。
///
/// **ここで移行しない。** 一覧を開いただけで全部の project が書き換わらないように、
/// 台帳が今の版のときだけ読む。 移行するのは開くとき。
fn entry(dir: &ProjectDir, manifest: Option<Manifest>) -> LibraryEntry {
    // manifest が読めなければ作り方も分からない。 単独音として読む
    // ——一覧に出す数が少し違うだけで、台帳は書き換えない。
    let preset = manifest.as_ref().map_or_else(
        || {
            koeru_core::preset::by_id("single")
                .unwrap_or_else(|| unreachable!("同梱プリセットに single がある"))
        },
        preset_of,
    );
    let name = manifest.as_ref().map_or("", |m| m.display_name.as_str());
    let migration = migration_state(dir);
    // 綴りはその音源のものを使う（`REQ-7JKQW6`）。 台帳の写しから読む（`DEC-99N2X1`）。
    // フォルダの控えは読まない——書き換えられたままの表で数えると、開いたときと数が変わる。
    let state = matches!(migration, LibraryMigrationState::Current)
        .then(|| Ledger::open(dir.db_path()).ok())
        .flatten()
        .and_then(|mut l| {
            let rules = rules_of(&mut l, preset.set).ok()?;
            voice_state(&mut l, &rules, preset, name).ok()
        });
    LibraryEntry {
        id: dir.id(),
        manifest,
        state,
        migration,
    }
}

/// ライブラリを、環と色まで含めて挙げる。 識別子の順。
///
/// 読めない project も落とさない。 manifest が壊れていても席は残す。
///
/// # Errors
///
/// ライブラリのディレクトリを読めない。 個々の project の失敗では返らない。
#[tracing::instrument(skip(library))]
pub fn entries(library: &Library) -> Result<Vec<LibraryEntry>, LibraryError> {
    Ok(library
        .list()?
        .into_iter()
        .map(|(dir, manifest)| entry(&dir, manifest.ok()))
        .collect())
}

/// 作る project の中身。
#[derive(Debug, Clone, Copy)]
pub struct NewProject<'a> {
    pub display_name: &'a str,
    /// 方式プリセットの識別子（`REQ-QSVF0D`）。
    pub preset_id: &'a str,
    /// 収録音高（MIDI）。
    pub tones: &'a [i32],
    /// 本人が選んだ `presamp.ini` の中身。 `None` は同梱の既定（`DEC-99N2X1`）。
    pub presamp: Option<&'a [u8]>,
}

/// project を作り、録音リストを入れる。
///
/// 空の project を作って別の操作でリストを入れると、その間の状態が意味を持たない。
/// 多音階では音高ごとのサブディレクトリを作る（`REQ-8KSMYN`）。 収録開始の時点で構成を
/// 確定させ、あとからファイルを移さない。
///
/// # Errors
///
/// プリセットが無い、音高か `presamp.ini` を受け取れない、ライブラリか台帳を書けない。
// 画面から来た識別子はスパンに載せない。 固定の語彙のつもりでも、検査する前に載る。
#[tracing::instrument(skip(library, new), fields(tones = new.tones.len(), presamp = new.presamp.is_some()))]
pub fn create(library: &Library, id: Uuid, new: NewProject<'_>) -> Result<(), LibraryError> {
    let preset = koeru_core::preset::by_id(new.preset_id).ok_or(LibraryError::UnknownPreset)?;
    // 本数も音高も本人が決める（`REQ-QSVF0D`）。弾くのは鳴らせないものだけ。
    let tones = koeru_core::tone::normalize(new.tones)?;
    // 綴りの表（`REQ-7JKQW6`）。 書いていない節は既定で埋める——テンプレートだけ
    // 差し替えた表でも、所属表が空のまま録音リストを作らない。
    let rules = match new.presamp {
        None => koeru_core::presamp::Rules::builtin(preset.set),
        Some(bytes) => {
            let text = koeru_core::text::decode(bytes, koeru_core::text::TextEncoding::Utf8)
                .or_else(|_| koeru_core::text::decode(bytes, koeru_core::text::TextEncoding::Cp932))
                .map_err(|_| LibraryError::UnreadableRules)?;
            koeru_core::presamp::parse(&text).or_builtin(preset.set)
        }
    };
    // 写しは表そのものではなく、書き直した形で持つ。 開いたときに突き合わせる控え
    // （`ProjectDir::restore_presamp`）と同じ文字列になる。改行は配布する `presamp.ini` と
    // 揃える。
    let snapshot = koeru_core::presamp::write(&rules, koeru_package::profile::NEWLINE);
    let list = preset.reclist(&rules)?;
    let dir = library.create_with_id(
        id,
        &Manifest {
            // 外から入る文字列は境界で NFC へ（`REQ-N4GQGY`）。 分解形のまま持つと、
            // 配布物の全ファイルがそれを引き継ぐ。
            display_name: koeru_core::text::to_nfc(new.display_name),
            method: manifest_method(&preset, tones.len() > 1),
            item_count: u32::try_from(list.len() * tones.len()).unwrap_or(0),
            derived_from: None,
            preset_id: Some(preset.id.to_owned()),
            inventory_version: Some(preset.inventory_version),
        },
    )?;

    // 音高ごとのサブディレクトリ。 ASCII の英語音名。
    if tones.len() > 1 {
        for t in &tones {
            fs::create_dir_all(dir.audio_dir().join(koeru_core::tone::name(*t)))?;
        }
    }

    let mut ledger = Ledger::open(dir.db_path())?;
    ledger.put_presamp_snapshot(&snapshot)?;
    dir.write_presamp(&snapshot)?;
    ledger.install_reclist_for_tones(&list, &rules, preset.method, Some(preset.id), &tones)?;

    // 初回のとっかかりに要る最小限だけ入れる（`REQ-HY9FJS`）。 本人が外せる。
    let at = now_rfc3339();
    for (i, song) in ust::bundled_songs().iter().enumerate() {
        ledger.put_song(&format!("bundled-{i}"), song, true, &at)?;
    }
    Ok(())
}

/// 表示名を変える（`DEC-DC5MGR`）。
///
/// 動くのは表示名だけ。 ディレクトリ名は不変の UUID なので（`REQ-KBGD0X`）、改名で
/// パスは動かず、録れたものも原音設定も触らない。
///
/// 空にはできない。 表示名は完成の条件（`REQ-993MGY`）なので、空へ改名できると、
/// 完成していた音源を後から未完成に落とせてしまう。
///
/// # Errors
///
/// 名前が空、project が無い、manifest を読み書きできない。
#[tracing::instrument(skip(library, display_name))]
pub fn rename(library: &Library, id: Uuid, display_name: &str) -> Result<(), LibraryError> {
    let name = display_name.trim();
    if name.is_empty() {
        return Err(LibraryError::EmptyName);
    }
    let dir = library.open_project(id)?;
    let manifest = Manifest {
        display_name: koeru_core::text::to_nfc(name),
        ..dir.read_manifest()?
    };
    dir.write_manifest(&manifest)?;
    Ok(())
}

/// ライブラリへの意図の受領証。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LibraryReceipt {
    /// 意図が指した、または作った project。
    pub project: Uuid,
}

/// [`LibraryStore`] の意図の結果。 どれも失敗ではない（`DEC-F4THVT`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LibraryChange {
    /// この要求で書いた。
    Done(LibraryReceipt),
    /// 同じ操作の送り直し。 何も書いていない。
    Replayed(LibraryReceipt),
    /// 同じ識別子で別の要求が来た。 何も書いていない。 受領証は先の操作のもの。
    Reused(LibraryReceipt),
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Receipts {
    operations: Vec<StoredOperation>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct StoredOperation {
    id: String,
    request: String,
    project: String,
}

/// 作ると改名の要求。 文字列にして受領証に残し、送り直しと突き合わせる。
#[derive(Serialize)]
enum Request<'a> {
    Create {
        name: &'a str,
        preset: &'a str,
        tones: &'a [i32],
        presamp: Option<&'a [u8]>,
    },
    Rename {
        project: &'a str,
        name: &'a str,
    },
}

/// 受領証を持つライブラリの入口。
#[derive(Debug)]
pub struct LibraryStore {
    root: PathBuf,
    /// 受領証を読んでから書くまで、別の意図を待たせる。 中身を持たないので毒は無視する。
    writing: Mutex<()>,
}

impl LibraryStore {
    /// `root` のライブラリを使う。 ここでは読まず、作らない。
    #[must_use]
    pub fn at(root: impl Into<PathBuf>) -> Self {
        Self {
            root: root.into(),
            writing: Mutex::new(()),
        }
    }

    /// ライブラリの中身（[`entries`]）。
    ///
    /// # Errors
    ///
    /// ライブラリのディレクトリを読めない。
    pub fn entries(&self) -> Result<Vec<LibraryEntry>, LibraryError> {
        entries(&self.library()?)
    }

    /// project 1つの一覧の行。
    ///
    /// # Errors
    ///
    /// その project が無い。
    pub fn entry(&self, project: Uuid) -> Result<LibraryEntry, LibraryError> {
        let dir = self.library()?.open_project(project)?;
        let manifest = dir.read_manifest().ok();
        Ok(entry(&dir, manifest))
    }

    /// project を1回だけ作る。 識別子は `operation` の値。
    ///
    /// # Errors
    ///
    /// [`create`] の失敗。 受領証を読めない。 前の試みが途中で止まっている
    /// （[`LibraryError::Unfinished`]）。
    pub fn create_once(
        &self,
        operation: &OperationId,
        new: NewProject<'_>,
    ) -> Result<LibraryChange, LibraryError> {
        let id = Uuid::parse_str(operation.as_str())
            .unwrap_or_else(|_| unreachable!("OperationId は UUID"));
        let request = Request::Create {
            name: new.display_name,
            preset: new.preset_id,
            tones: new.tones,
            presamp: new.presamp,
        };
        self.once(operation, &request, id, |library| {
            if library.open_project(id).is_ok() {
                return Err(LibraryError::Unfinished);
            }
            create(library, id, new)
        })
    }

    /// 表示名を1回だけ変える。
    ///
    /// # Errors
    ///
    /// [`rename`] の失敗。 受領証を読めない。
    pub fn rename_once(
        &self,
        operation: &OperationId,
        project: Uuid,
        display_name: &str,
    ) -> Result<LibraryChange, LibraryError> {
        let id = project.to_string();
        let request = Request::Rename {
            project: &id,
            name: display_name,
        };
        self.once(operation, &request, project, |library| {
            rename(library, project, display_name)
        })
    }

    fn library(&self) -> Result<Library, LibraryError> {
        Ok(Library::open(&self.root)?)
    }

    fn lock(&self) -> MutexGuard<'_, ()> {
        self.writing
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn once(
        &self,
        operation: &OperationId,
        request: &Request<'_>,
        project: Uuid,
        apply: impl FnOnce(&Library) -> Result<(), LibraryError>,
    ) -> Result<LibraryChange, LibraryError> {
        let _writing = self.lock();
        let library = self.library()?;
        let request = serde_json::to_string(request).map_err(LibraryError::CorruptReceipts)?;
        let mut receipts = self.read()?;
        if let Some(done) = receipts
            .operations
            .iter()
            .find(|o| o.id == operation.as_str())
        {
            let receipt = LibraryReceipt {
                project: Uuid::parse_str(&done.project).unwrap_or_default(),
            };
            return Ok(if done.request == request {
                LibraryChange::Replayed(receipt)
            } else {
                LibraryChange::Reused(receipt)
            });
        }
        apply(&library)?;
        receipts.operations.push(StoredOperation {
            id: operation.as_str().to_owned(),
            request,
            project: project.to_string(),
        });
        // 意図はもう書き終えている。 受領証だけ残せなくても、失敗とは返さない。
        if let Err(e) = self.save(&receipts) {
            koeru_failure::record_failure(
                &LibraryError::Io(e),
                Outcome::Committed,
                "library.receipt",
            );
        }
        Ok(LibraryChange::Done(LibraryReceipt { project }))
    }

    /// 壊れていたら空として読む。 作ると改名を止めるほうが、送り直しの照合を失うより重い。
    fn read(&self) -> Result<Receipts, LibraryError> {
        let bytes = match fs::read(self.root.join(RECEIPTS_FILE)) {
            Ok(b) => b,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Receipts::default()),
            Err(e) => return Err(LibraryError::ReadReceipts(e)),
        };
        Ok(serde_json::from_slice(&bytes).unwrap_or_else(|e| {
            koeru_failure::record_failure(
                &LibraryError::CorruptReceipts(e),
                Outcome::NotCommitted,
                "library.receipts",
            );
            Receipts::default()
        }))
    }

    /// 一時ファイルへ書いてから置き換える。
    fn save(&self, receipts: &Receipts) -> io::Result<()> {
        use io::Write as _;
        let text = serde_json::to_vec_pretty(receipts).map_err(io::Error::other)?;
        let path = self.root.join(RECEIPTS_FILE);
        let tmp = path.with_extension("json.tmp");
        let written = fs::File::create(&tmp)
            .and_then(|mut f| f.write_all(&text).and_then(|()| f.sync_all()))
            .and_then(|()| fs::rename(&tmp, &path));
        written.inspect_err(|_| {
            let _ = fs::remove_file(&tmp);
        })
    }
}
