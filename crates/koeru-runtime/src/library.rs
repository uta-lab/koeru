//! ライブラリ。 project を挙げる・作る・名前を変える。
//!
//! 作ると改名は、開いていない project に対する意図で、貸与を取らない
//! （[`Scope::Library`](crate::host::Scope::Library)）。 断る理由は値で返し、
//! [`LibraryError`] になるのはライブラリや台帳を扱えないときだけ（`DEC-F4THVT`）。

use std::fs;
use std::io;
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard};

use koeru_core::db::{Ledger, LedgerError, LedgerSnapshot, OperationId};
use koeru_core::preset::PresetError;
use koeru_core::project::{Library, Manifest, ProjectDir, ProjectError};
use koeru_core::tone::ToneError;
use koeru_core::ust;
use koeru_failure::{Class, Failure, Outcome};
use uuid::Uuid;

use crate::error::RuntimeError;
use crate::host::{Applied, HostFailure, UNKNOWN_REVISION};
use crate::subbank::{manifest_method, preset_of};
use crate::time::now_rfc3339;
use crate::voice::{VoiceState, rules_of, voice_state};

/// ライブラリへの意図を断った理由。 直さずに送り直しても同じになる。
///
/// 文は画面がそのまま出す。 本人の入力は差し込まない（`DEC-F4THVT`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum LibraryDenied {
    #[error("知らない方式プリセット")]
    UnknownPreset,

    #[error(transparent)]
    Tones(#[from] ToneError),

    #[error("presamp.ini を読めない。UTF-8 か Shift_JIS で保存してほしい")]
    UnreadableRules,

    #[error("名前を空にはできない。1文字以上入れてほしい")]
    EmptyName,

    /// 指した project がライブラリに無い。
    #[error("その声が見つからない")]
    UnknownProject,
}

impl Failure for LibraryDenied {
    fn code(&self) -> &'static str {
        match self {
            Self::UnknownPreset => "preset.unknown",
            Self::Tones(e) => e.code(),
            Self::UnreadableRules => "presamp.unreadable",
            Self::EmptyName => "app.empty_name",
            Self::UnknownProject => "project.unknown",
        }
    }

    fn class(&self) -> Class {
        match self {
            Self::UnknownPreset | Self::UnreadableRules | Self::EmptyName => Class::InvalidInput,
            Self::Tones(e) => e.class(),
            Self::UnknownProject => Class::Conflict,
        }
    }
}

/// ライブラリへの意図の答え。
pub type LibraryAnswer<T> = Result<T, LibraryDenied>;

/// ライブラリや台帳を扱えなかった。
#[derive(Debug, thiserror::Error)]
pub enum LibraryError {
    /// 同じ操作の前の試みが、途中で止まっている。
    #[error("作りかけの音源が残っている")]
    Unfinished,

    #[error(fmt = koeru_failure::fmt_io)]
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
            Self::Unfinished => "project.create_incomplete",
            Self::Io(_) => "library.io",
            Self::Project(e) => e.code(),
            Self::Ledger(e) => e.code(),
            Self::Reclist(e) => e.code(),
            Self::Voice(e) => e.code(),
        }
    }

    fn class(&self) -> Class {
        match self {
            Self::Unfinished => Class::Corrupt,
            Self::Io(e) => koeru_failure::io_class(e),
            Self::Project(e) => e.class(),
            Self::Ledger(e) => e.class(),
            Self::Reclist(e) => e.class(),
            Self::Voice(e) => e.class(),
        }
    }
}

/// 断りは中の値、扱えなかったことは外の失敗。
type Attempt<T> = Result<LibraryAnswer<T>, LibraryError>;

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

/// 開いていない project の台帳を、読むだけの接続で開く。 移行は当てない。
fn read_only(dir: &ProjectDir) -> Result<LedgerSnapshot, LedgerError> {
    Ledger::open_reader(dir.db_path())?.snapshot()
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
        .then(|| read_only(dir).ok())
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

/// 作る project の中身。 控えと突き合わせる要求を兼ねる。
#[derive(Clone, PartialEq, Eq)]
pub struct NewProject {
    pub display_name: String,
    /// 方式プリセットの識別子（`REQ-QSVF0D`）。
    pub preset_id: String,
    /// 収録音高（MIDI）。
    pub tones: Vec<i32>,
    /// 本人が選んだ `presamp.ini` の中身。 `None` は同梱の既定（`DEC-99N2X1`）。
    pub presamp: Option<Vec<u8>>,
}

impl std::fmt::Debug for NewProject {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // 本人の付けた名前が入る。
        f.debug_struct("NewProject").finish_non_exhaustive()
    }
}

/// project を作り、録音リストを入れる。
///
/// 空の project を作って別の操作でリストを入れると、その間の状態が意味を持たない。
/// 多音階では音高ごとのサブディレクトリを作る（`REQ-8KSMYN`）。 収録開始の時点で構成を
/// 確定させ、あとからファイルを移さない。
///
/// 作ったあとの台帳の版を返す。
///
/// # Errors
///
/// 録音リストを作れない、ライブラリか台帳を書けない。
// 画面から来た識別子はスパンに載せない。 固定の語彙のつもりでも、検査する前に載る。
#[tracing::instrument(skip(library, new), fields(tones = new.tones.len(), presamp = new.presamp.is_some()))]
pub fn create(library: &Library, id: Uuid, new: &NewProject) -> Attempt<String> {
    let Some(preset) = koeru_core::preset::by_id(&new.preset_id) else {
        return Ok(Err(LibraryDenied::UnknownPreset));
    };
    // 本数も音高も本人が決める（`REQ-QSVF0D`）。弾くのは鳴らせないものだけ。
    let tones = match koeru_core::tone::normalize(&new.tones) {
        Ok(tones) => tones,
        Err(e) => return Ok(Err(e.into())),
    };
    // 綴りの表（`REQ-7JKQW6`）。 書いていない節は既定で埋める——テンプレートだけ
    // 差し替えた表でも、所属表が空のまま録音リストを作らない。
    let rules = match &new.presamp {
        None => koeru_core::presamp::Rules::builtin(preset.set),
        Some(bytes) => {
            let Ok(text) = koeru_core::text::decode(bytes, koeru_core::text::TextEncoding::Utf8)
                .or_else(|_| {
                    koeru_core::text::decode(bytes, koeru_core::text::TextEncoding::Cp932)
                })
            else {
                return Ok(Err(LibraryDenied::UnreadableRules));
            };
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
            display_name: koeru_core::text::to_nfc(&new.display_name),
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
    Ok(Ok(ledger.revision()?.to_string()))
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
/// manifest を読み書きできない。
#[tracing::instrument(skip(library, display_name))]
pub fn rename(library: &Library, id: Uuid, display_name: &str) -> Attempt<()> {
    let name = display_name.trim();
    if name.is_empty() {
        return Ok(Err(LibraryDenied::EmptyName));
    }
    let dir = match library.open_project(id) {
        Ok(dir) => dir,
        Err(ProjectError::NotAProjectDir) => return Ok(Err(LibraryDenied::UnknownProject)),
        Err(e) => return Err(e.into()),
    };
    let manifest = Manifest {
        display_name: koeru_core::text::to_nfc(name),
        ..dir.read_manifest()?
    };
    dir.write_manifest(&manifest)?;
    Ok(Ok(()))
}

/// 何も書かずに断った答え。 まだ無い、または見つからない project なので、版は無い。
fn denied<T>(why: LibraryDenied) -> Applied<LibraryAnswer<T>> {
    Applied {
        value: Err(why),
        revision: UNKNOWN_REVISION.to_owned(),
        committed: false,
    }
}

/// ライブラリの場所と、そこへの意図の入口。 控えは通さない。
/// `operationId` の照合は、呼ぶ側が [`Receipts`](crate::host::Receipts) で行う。
#[derive(Debug)]
pub struct LibraryStore {
    root: PathBuf,
    /// manifest を読んでから書くまで、別の改名を待たせる。 中身を持たないので毒は無視する。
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

    /// project を作り、その識別子を返す。
    ///
    /// 識別子は `operation` の値にする。 途中で落ちた作成は控えに残らず、送り直すと
    /// もう1度走る。 別の識別子で走ると、作りかけの隣に2つ目ができる。
    ///
    /// # Errors
    ///
    /// [`create`] の失敗。 前の試みが途中で止まっている（[`LibraryError::Unfinished`]）。
    /// 作りかけが残ったら、確定したかどうかは分からないと言う。
    pub fn create(
        &self,
        operation: &OperationId,
        new: &NewProject,
    ) -> Result<Applied<LibraryAnswer<Uuid>>, HostFailure> {
        let id = Uuid::parse_str(operation.as_str())
            .unwrap_or_else(|_| unreachable!("OperationId は UUID"));
        let library = self
            .library()
            .map_err(|e| HostFailure::of(e, Outcome::NotStarted))?;
        if library.open_project(id).is_ok() {
            return Err(HostFailure::of(LibraryError::Unfinished, Outcome::Unknown));
        }
        match create(&library, id, new) {
            Ok(Ok(revision)) => Ok(Applied {
                value: Ok(id),
                revision,
                committed: true,
            }),
            Ok(Err(why)) => Ok(denied(why)),
            Err(e) => {
                let outcome = if library.open_project(id).is_ok() {
                    Outcome::Unknown
                } else {
                    Outcome::NotCommitted
                };
                Err(HostFailure::of(e, outcome))
            }
        }
    }

    /// 表示名を変え、変えた project の識別子を返す。
    ///
    /// # Errors
    ///
    /// [`rename`] の失敗。
    pub fn rename(
        &self,
        project: Uuid,
        display_name: &str,
    ) -> Result<Applied<LibraryAnswer<Uuid>>, HostFailure> {
        let _writing = self.lock();
        let library = self
            .library()
            .map_err(|e| HostFailure::of(e, Outcome::NotStarted))?;
        // manifest は一時ファイルから置き換えるので、落ちたら前の名前のまま残る。
        let answer = rename(&library, project, display_name)
            .map_err(|e| HostFailure::of(e, Outcome::NotCommitted))?;
        Ok(match answer {
            // 名前は台帳に入らないので、版は進まない。
            Ok(()) => Applied {
                value: Ok(project),
                revision: library
                    .open_project(project)
                    .ok()
                    .and_then(|dir| read_only(&dir).ok())
                    .map_or_else(|| UNKNOWN_REVISION.to_owned(), |l| l.revision().to_string()),
                committed: true,
            },
            Err(why) => denied(why),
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
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store(tag: &str) -> LibraryStore {
        LibraryStore::at(std::env::temp_dir().join(format!(
            "koeru-library-{tag}-{}",
            OperationId::generate().as_str()
        )))
    }

    fn make(store: &LibraryStore) -> Uuid {
        let new = NewProject {
            display_name: "試験".to_owned(),
            preset_id: "single".to_owned(),
            tones: vec![57],
            presamp: None,
        };
        store
            .create(&OperationId::generate(), &new)
            .expect("書けること")
            .value
            .expect("断られないこと")
    }

    /// 閉じるときの後始末は、ほかの接続を一瞬締め出す。 待たずに読むと、読める音源が
    /// 「読めない」と並ぶ。
    #[test]
    fn 一覧と開く手が重なっても_どちらも読める() {
        let store = store("overlap");
        let project = make(&store);
        let db = store
            .library()
            .and_then(|l| Ok(l.open_project(project)?))
            .expect("開けること")
            .db_path();
        std::thread::scope(|s| {
            for _ in 0..4 {
                s.spawn(|| {
                    for _ in 0..40 {
                        let entries = store.entries().expect("読めること");
                        assert_eq!(entries[0].readable().map(|_| ()), Ok(()));
                    }
                });
            }
            s.spawn(|| {
                for _ in 0..80 {
                    Ledger::open(&db).expect("開けること");
                }
            });
        });
        let _ = fs::remove_dir_all(&store.root);
    }
}
