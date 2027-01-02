//! 音源一式の複製。 取る、確かめる、戻す。
//!
//! アプリの版を切り替える前に、人が走らせる（`crates/koeru-app/examples/library_backup.rs`）。
//! 画面からは呼ばない。 製品の機能としてのアーカイブは `REQ-7HGJNY` で、これではない。
//!
//! # 元に触らない
//!
//! 元の台帳を SQLite で開かない。 読むだけで開いても `-shm` ができることがある。 `project.db` と
//! `-wal` をバイトのまま写し、中身は写しのさらに写しで確かめる。 `-shm` は写さない。 `-wal` から
//! 作り直せる索引で、正本ではない。
//!
//! # 書き込みの途中を「取れた」と言わない
//!
//! 全部を写し終えてから、元をもう一度並べて指紋を取り直す。 どのファイルも写したときの中身の
//! ままなら、写し終えた時点に、元は全部その中身でそろっていた。 1つでも違えば断る。 台帳と `-wal` も
//! 同じ時点の組になるので、SQLite から見ると、その瞬間に電源が落ちたものと同じ。
//!
//! # 出来かけを完成品と見分ける
//!
//! `<先>.part` に組み立て、確かめ終えてから名前を付け替える。 途中で失敗したら消す。 受領証は
//! 確かめたあとの最後に書くので、落ちて残った出来かけには無く、[`check`] も [`restore`] も断る。

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};

use koeru_core::db::inspect::{Inspection, inspect};
use koeru_core::db::{LedgerError, MigrationState};
use koeru_core::fingerprint::Digest;
use koeru_core::master::digest_file;
use koeru_core::project::sync_dir;
use koeru_failure::{Class, Failure, Outcome};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::time::now_rfc3339;

/// 受領証の名前。 これがある複製だけが、取り終えたもの。
const RECEIPT: &str = "receipt.json";
/// 複製の中で、音源一式を置く所。
const LIBRARY: &str = "library";
/// 受領証の形。 変えたら版を上げる。
const FORMAT: &str = "koeru-library-backup/1";
const STAGING_SUFFIX: &str = ".part";

/// 複製の操作が失敗した理由。 文と `Debug` は、どのファイルかを言わない。 名前に音源の中身が入る。
/// 違うものの名前は [`Differences`] が持ち、走らせた人の画面にだけ出す。
#[derive(Debug, thiserror::Error)]
pub enum BackupError {
    #[error(fmt = koeru_failure::fmt_io)]
    Io(#[from] io::Error),

    /// 音源を1つも持たないフォルダを指している。
    #[error("音源が1つも無い。音源の置き場所を指しているか確かめてほしい")]
    NoProjects,

    /// 先が元の中にある。
    #[error("先が元の中にある")]
    Nested,

    #[error("先が既にある。上書きしない")]
    DestinationExists,

    /// `<先>.part` がある。 落ちた前の回の出来かけか、いま動いている別の回。
    #[error("先の出来かけ（.part）が残っている")]
    StagingExists,

    /// symlink など、写しても同じものにならないものがある。 KOERU は作らない。
    #[error("ファイルでもフォルダでもないものが混ざっている")]
    UnexpectedEntry,

    /// 名前を受領証に書けない。
    #[error("UTF-8 で書けない名前がある")]
    UnreadableName,

    /// 巻き戻しの途中の台帳（`-journal`）がある。
    #[error("台帳の書き込みが途中で止まっている。いまの版のアプリで一度開いてから閉じてほしい")]
    RollbackPending,

    /// 移行の控えの書きかけ（`migration-backup.part`）がある。 次に開いたときに片付く
    /// （`DEC-32RA06`）。
    #[error("台帳の移行が途中で止まっている。いまの版のアプリで一度開いてから閉じてほしい")]
    InterruptedMigration,

    /// 写しているあいだに元が変わった。
    #[error("写しているあいだに音源が変わった。アプリを終了してから、やり直してほしい")]
    Changed,

    /// 書いたものを読み直すと、元と違う。
    #[error("書いたものを読み直すと、元と違う")]
    CopyDiffers(Differences),

    /// 拡張属性を持てないディスク（exFAT など）に、macOS が `._*` を作り足した。
    #[error(
        "先のディスクに、macOS が余計なファイル（._ で始まるもの）を作った。APFS のディスクを先にしてほしい"
    )]
    ForeignSidecars,

    /// 確かめ終えて名前も付け替えたのに、その付け替えを fsync できない。 先はできている。
    #[error(
        "先はできたが、ディスクに書き切れたかを確かめられない。消さずに、先をもう一度確かめてほしい"
    )]
    NotDurable(#[source] io::Error),

    #[error("台帳が壊れている")]
    LedgerBroken,

    /// この版が知らない migration が当たっている。
    #[error("新しい版の KOERU で作られた音源がある")]
    LedgerNewer,

    #[error(transparent)]
    Ledger(#[from] LedgerError),

    /// 受領証が無い、読めない、知らない形。
    #[error("取り終えた複製ではない")]
    NotABackup,

    /// 受領証と中身が違う。 ファイルは同じで、受領証の件数だけが違うときは、名前が1つも無い。
    #[error("複製の中身が、取ったときと違う")]
    BackupAltered(Differences),
}

impl Failure for BackupError {
    fn code(&self) -> &'static str {
        match self {
            Self::Io(_) => "backup.io",
            Self::NoProjects => "backup.no_projects",
            Self::Nested => "backup.nested",
            Self::DestinationExists => "backup.destination_exists",
            Self::StagingExists => "backup.staging_exists",
            Self::UnexpectedEntry => "backup.unexpected_entry",
            Self::UnreadableName => "backup.unreadable_name",
            Self::RollbackPending => "backup.rollback_pending",
            Self::InterruptedMigration => "backup.interrupted_migration",
            Self::Changed => "backup.changed",
            Self::CopyDiffers(_) => "backup.copy_differs",
            Self::ForeignSidecars => "backup.foreign_sidecars",
            Self::NotDurable(_) => "backup.not_durable",
            Self::LedgerBroken => "backup.ledger_broken",
            Self::LedgerNewer => "backup.ledger_newer",
            Self::Ledger(e) => e.code(),
            Self::NotABackup => "backup.not_a_backup",
            Self::BackupAltered(_) => "backup.altered",
        }
    }

    fn class(&self) -> Class {
        match self {
            Self::Io(e) | Self::NotDurable(e) => koeru_failure::io_class(e),
            Self::NoProjects | Self::Nested | Self::NotABackup => Class::InvalidInput,
            Self::DestinationExists
            | Self::StagingExists
            | Self::UnexpectedEntry
            | Self::UnreadableName
            | Self::RollbackPending
            | Self::InterruptedMigration
            | Self::ForeignSidecars
            | Self::LedgerNewer => Class::Rejected,
            Self::Changed => Class::Conflict,
            Self::CopyDiffers(_) | Self::LedgerBroken | Self::BackupAltered(_) => Class::Corrupt,
            Self::Ledger(e) => e.class(),
        }
    }

    fn outcome(&self) -> Outcome {
        match self {
            // 先はある。 電源が落ちても残るかが分からない。
            Self::NotDurable(_) => Outcome::Unknown,
            _ => self.class().outcome(),
        }
    }
}

pub type Result<T> = std::result::Result<T, BackupError>;

/// 2つの中身で違うものの名前。 場所は音源一式の根からで、外のパスは含まない。
///
/// 名前に音源の中身が入るので、`Debug` は数しか出さない。 記録に載せない。
#[derive(Clone, PartialEq, Eq)]
pub struct Differences(Vec<(Difference, String)>);

/// 違い方。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Difference {
    Added,
    Missing,
    Changed,
}

impl std::fmt::Debug for Differences {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Differences({})", self.0.len())
    }
}

impl Differences {
    pub fn iter(&self) -> impl Iterator<Item = (Difference, &str)> {
        self.0.iter().map(|(how, name)| (*how, name.as_str()))
    }

    /// 同じなら `None`。
    fn between(expected: &Survey, found: &Survey) -> Option<Self> {
        if expected == found {
            return None;
        }
        let missing = (expected.directories.difference(&found.directories))
            .chain((expected.files.keys()).filter(|name| !found.files.contains_key(name.as_str())))
            .map(|name| (Difference::Missing, name.clone()));
        let added = (found.directories.difference(&expected.directories))
            .chain((found.files.keys()).filter(|name| !expected.files.contains_key(name.as_str())))
            .map(|name| (Difference::Added, name.clone()));
        let changed = (expected.files.iter())
            .filter(|(name, entry)| found.files.get(*name).is_some_and(|now| now != *entry))
            .map(|(name, _)| (Difference::Changed, name.clone()));
        Some(Self(missing.chain(added).chain(changed).collect()))
    }

    /// 増えたのが、macOS の作る `._*` だけ。
    fn only_sidecars(&self) -> bool {
        self.iter().all(|(how, name)| {
            let file = name.rsplit_once('/').map_or(name, |(_, file)| file);
            how == Difference::Added && file.starts_with("._")
        })
    }
}

/// 数だけのまとめ。 名前を持たないので、そのまま人に見せてよい。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Counts {
    pub projects: usize,
    pub files: usize,
    pub bytes: u64,
    /// 確かめた台帳。 移行の控えに入っているものも数える。
    pub ledgers: usize,
    /// 台帳（`project.db`）の無い音源。
    pub missing_ledgers: usize,
    pub takes: usize,
    /// 台帳が指すのに、WAV が無いテイク。 元から無いものも、ここに出る。
    pub missing_takes: usize,
    /// 台帳に置いた指紋と、WAV の中身が違うテイク。
    pub altered_takes: usize,
    /// 閉じていない録音の予定。
    pub unfinished_captures: usize,
}

impl Counts {
    /// 人が見て決めることが1つも無い。
    #[must_use]
    pub const fn is_clean(&self) -> bool {
        self.missing_ledgers == 0
            && self.missing_takes == 0
            && self.altered_takes == 0
            && self.unfinished_captures == 0
    }
}

/// 複製に付ける受領証。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Receipt {
    pub format: String,
    pub made_at: String,
    pub counts: Counts,
    #[serde(flatten)]
    contents: Survey,
}

impl Receipt {
    fn matches(&self, found: &Survey) -> Result<()> {
        Differences::between(&self.contents, found)
            .map_or(Ok(()), |found| Err(BackupError::BackupAltered(found)))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct FileEntry {
    bytes: u64,
    sha256: String,
}

/// 取る・戻す手の区切り。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// 全部を写し終えた。 元が変わっていないかも、写しが同じ中身かも、まだ見ていない。
    Copied,
    /// 元が変わっていないことと、写しが同じ中身であることを確かめた。
    Compared,
}

/// 音源一式の複製を `dest` に取る。
///
/// `dest` は無い場所で、入れ物のフォルダはあること。 `on_step` は区切りごとに呼ぶ。
///
/// # Errors
///
/// 先が既にある、写しているあいだに元が変わった、台帳が壊れている、など。 失敗したら `dest` は
/// できず、組み立て途中のものも残らない。 [`BackupError::NotDurable`] だけは、`dest` ができている。
pub fn take(library: &Path, dest: &Path, on_step: &mut dyn FnMut(Step)) -> Result<Receipt> {
    let library = library.canonicalize()?;
    let listing = list(&library)?;
    if project_count(&library, &listing) == 0 {
        return Err(BackupError::NoProjects);
    }
    let staging = Staging::beside(&library, dest)?;
    let copied = copy_all(&library, &listing, &staging.path.join(LIBRARY))?;
    on_step(Step::Copied);

    match survey(&library) {
        Ok(now) if now == copied => {}
        Ok(_) => return Err(BackupError::Changed),
        // 並べてから読むまでに消えた。
        Err(BackupError::Io(e)) if e.kind() == io::ErrorKind::NotFound => {
            return Err(BackupError::Changed);
        }
        Err(e) => return Err(e),
    }
    let copy = staging.path.join(LIBRARY);
    reread(&copy, &copied)?;
    on_step(Step::Compared);

    let receipt = Receipt {
        format: FORMAT.to_owned(),
        made_at: now_rfc3339(),
        counts: count(&copy, &copied)?,
        contents: copied,
    };
    let text = serde_json::to_vec_pretty(&receipt).map_err(io::Error::from)?;
    write_synced(&staging.path.join(RECEIPT), &text)?;
    staging.publish()?;
    Ok(receipt)
}

/// 複製が、取ったときのままで、台帳も開けるかを確かめる。 複製は変えない。
///
/// # Errors
///
/// 取り終えた複製ではない、中身が変わっている、台帳が壊れている。
pub fn check(backup: &Path) -> Result<Receipt> {
    let text = match fs::read(backup.join(RECEIPT)) {
        Ok(text) => text,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Err(BackupError::NotABackup),
        Err(e) => return Err(e.into()),
    };
    let receipt: Receipt = serde_json::from_slice(&text).map_err(|_| BackupError::NotABackup)?;
    if receipt.format != FORMAT {
        return Err(BackupError::NotABackup);
    }
    let library = backup.join(LIBRARY);
    let found = survey(&library)?;
    receipt.matches(&found)?;
    if count(&library, &found)? != receipt.counts {
        return Err(BackupError::BackupAltered(Differences(Vec::new())));
    }
    Ok(receipt)
}

/// 複製を `dest` へ戻す。
///
/// `dest` は無い場所に限る。 いまの音源は、人が先に別の名前へ動かす。
///
/// # Errors
///
/// [`check`] が通らない、先が既にある、書いたものが複製と違う。 失敗したら `dest` はできない。
/// [`BackupError::NotDurable`] だけは、`dest` ができている。
pub fn restore(backup: &Path, dest: &Path, on_step: &mut dyn FnMut(Step)) -> Result<Receipt> {
    let backup = backup.canonicalize()?;
    let receipt = check(&backup)?;
    let staging = Staging::beside(&backup, dest)?;
    let library = backup.join(LIBRARY);
    let copied = copy_all(&library, &list(&library)?, &staging.path)?;
    on_step(Step::Copied);
    receipt.matches(&copied)?;
    reread(&staging.path, &copied)?;
    on_step(Step::Compared);
    staging.publish()?;
    Ok(receipt)
}

/// 書いたものを読み直し、写したときの中身と同じかを見る。
fn reread(copy: &Path, copied: &Survey) -> Result<()> {
    match Differences::between(copied, &survey(copy)?) {
        None => Ok(()),
        Some(found) if found.only_sidecars() => Err(BackupError::ForeignSidecars),
        Some(found) => Err(BackupError::CopyDiffers(found)),
    }
}

/// 音源一式を数える。 台帳は写して調べるので、元を変えない。
///
/// # Errors
///
/// 読めないファイルがある、台帳が壊れている。
pub fn examine(library: &Path) -> Result<Counts> {
    count(library, &survey(library)?)
}

/// 中にあるもの。 場所は根からの `/` 区切り。
#[derive(Debug, Default, PartialEq, Eq)]
struct Listing {
    directories: BTreeSet<String>,
    files: BTreeSet<String>,
}

/// 中にあるものと、その指紋。 [`Differences`] と同じく、`Debug` は数しか出さない。
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Survey {
    /// 空のものも戻せるように持つ。
    directories: BTreeSet<String>,
    files: BTreeMap<String, FileEntry>,
}

impl std::fmt::Debug for Survey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Survey")
            .field("directories", &self.directories.len())
            .field("files", &self.files.len())
            .finish()
    }
}

fn list(root: &Path) -> Result<Listing> {
    fn walk(dir: &Path, prefix: &str, out: &mut Listing) -> Result<()> {
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            let name = entry
                .file_name()
                .into_string()
                .map_err(|_| BackupError::UnreadableName)?;
            let rel = format!("{prefix}{name}");
            let kind = entry.file_type()?;
            if kind.is_dir() {
                walk(&entry.path(), &format!("{rel}/"), out)?;
                out.directories.insert(rel);
            } else if !kind.is_file() {
                return Err(BackupError::UnexpectedEntry);
            } else if name.ends_with(".db-journal") {
                return Err(BackupError::RollbackPending);
            } else if !name.ends_with(".db-shm") {
                out.files.insert(rel);
            }
        }
        Ok(())
    }
    let mut out = Listing::default();
    walk(root, "", &mut out)?;
    Ok(out)
}

fn survey(root: &Path) -> Result<Survey> {
    let listing = list(root)?;
    let mut files = BTreeMap::new();
    for rel in listing.files {
        let path = root.join(&rel);
        let entry = FileEntry {
            bytes: fs::metadata(&path)?.len(),
            sha256: digest_file(&path)?.to_hex(),
        };
        files.insert(rel, entry);
    }
    Ok(Survey {
        directories: listing.directories,
        files,
    })
}

/// `listing` のものを `to` へ写し、読んだ中身の指紋を返す。
fn copy_all(from: &Path, listing: &Listing, to: &Path) -> Result<Survey> {
    fs::create_dir_all(to)?;
    for rel in &listing.directories {
        fs::create_dir_all(to.join(rel))?;
    }
    let mut files = BTreeMap::new();
    for rel in &listing.files {
        let bytes = match fs::read(from.join(rel)) {
            Ok(bytes) => bytes,
            // 並べたあとで消えた。
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Err(BackupError::Changed),
            Err(e) => return Err(e.into()),
        };
        write_synced(&to.join(rel), &bytes)?;
        let entry = FileEntry {
            bytes: bytes.len() as u64,
            sha256: Digest::of(&bytes).to_hex(),
        };
        files.insert(rel.clone(), entry);
    }
    for rel in &listing.directories {
        sync_dir(&to.join(rel))?;
    }
    sync_dir(to)?;
    Ok(Survey {
        directories: listing.directories.clone(),
        files,
    })
}

/// 新しく作って書き、fsync する。 既にあれば失敗する。
fn write_synced(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut file = fs::File::create_new(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

/// 直下の、UUID の名前を持つフォルダ。
fn projects(listing: &BTreeSet<String>) -> impl Iterator<Item = &str> {
    listing
        .iter()
        .map(String::as_str)
        .filter(|rel| Uuid::parse_str(rel).is_ok())
}

fn project_count(root: &Path, listing: &Listing) -> usize {
    projects(&listing.directories)
        .filter(|id| root.join(id).join("manifest.toml").is_file())
        .count()
}

/// 台帳を1つずつ調べて数える。
fn count(root: &Path, found: &Survey) -> Result<Counts> {
    let scratch = Scratch::new()?;
    let mut counts = Counts {
        projects: projects(&found.directories).count(),
        files: found.files.len(),
        bytes: found.files.values().map(|f| f.bytes).sum(),
        missing_ledgers: projects(&found.directories)
            .filter(|id| !found.files.contains_key(&format!("{id}/project.db")))
            .count(),
        ..Counts::default()
    };
    for rel in found.files.keys().filter(|rel| rel.ends_with(".db")) {
        let ledger = match inspect_copy(&root.join(rel), &scratch.0) {
            Ok(ledger) if ledger.intact => ledger,
            Ok(_) | Err(BackupError::Ledger(_)) if rel.contains("/migration-backup.part/") => {
                return Err(BackupError::InterruptedMigration);
            }
            Ok(_) => return Err(BackupError::LedgerBroken),
            Err(e) => return Err(e),
        };
        if ledger.migration == MigrationState::Newer {
            return Err(BackupError::LedgerNewer);
        }
        counts.ledgers += 1;
        // 移行の控えにある台帳は、いまの WAV を指すとは限らない。
        let Some(project) = rel
            .strip_suffix("/project.db")
            .filter(|dir| Uuid::parse_str(dir).is_ok())
        else {
            continue;
        };
        counts.unfinished_captures += ledger.unfinished_captures;
        counts.takes += ledger.takes.len();
        for take in &ledger.takes {
            let wav = root.join(project).join(&take.rel_path);
            if !wav.try_exists()? {
                counts.missing_takes += 1;
            } else if let Some(recorded) = &take.master_sha256
                && digest_file(&wav)?.to_hex() != *recorded
            {
                counts.altered_takes += 1;
            }
        }
    }
    Ok(counts)
}

/// 台帳と `-wal` を `scratch` へ写して調べる。 渡した台帳は開かない。
fn inspect_copy(ledger: &Path, scratch: &Path) -> Result<Inspection> {
    let dir = scratch.join(Uuid::new_v4().to_string());
    fs::create_dir(&dir)?;
    let copy = dir.join("project.db");
    fs::copy(ledger, &copy)?;
    let wal = with_suffix(ledger, "-wal");
    if wal.try_exists()? {
        fs::copy(&wal, with_suffix(&copy, "-wal"))?;
    }
    let found = inspect(&copy)?;
    fs::remove_dir_all(&dir)?;
    Ok(found)
}

fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    PathBuf::from(name)
}

/// 組み立て中の `<先>.part`。 [`Self::publish`] まで行かなければ、落とすときに消す。
struct Staging {
    path: PathBuf,
    dest: PathBuf,
    published: bool,
}

impl Staging {
    /// `source` は正規化してあること。
    fn beside(source: &Path, dest: &Path) -> Result<Self> {
        let (Some(parent), Some(name)) = (dest.parent(), dest.file_name()) else {
            return Err(BackupError::DestinationExists);
        };
        let parent = if parent.as_os_str().is_empty() {
            Path::new(".")
        } else {
            parent
        };
        let parent = parent.canonicalize()?;
        for above in parent.ancestors() {
            if same_directory(above, source)? {
                return Err(BackupError::Nested);
            }
        }
        let dest = parent.join(name);
        refuse_existing(&dest)?;
        let path = with_suffix(&dest, STAGING_SUFFIX);
        // 自分が作れたときだけ、自分のものとして消す。
        match fs::create_dir(&path) {
            Ok(()) => Ok(Self {
                path,
                dest,
                published: false,
            }),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => Err(BackupError::StagingExists),
            Err(e) => Err(e.into()),
        }
    }

    /// 名前を付け替える。 付け替えたあとの fsync だけが失敗したら、先は確かめ終えた中身なので
    /// 消さず、[`BackupError::NotDurable`] で知らせる。
    fn publish(mut self) -> Result<()> {
        sync_dir(&self.path)?;
        // 空のフォルダへの rename は、黙って置き換わる。
        refuse_existing(&self.dest)?;
        fs::rename(&self.path, &self.dest)?;
        self.published = true;
        if let Some(parent) = self.dest.parent() {
            sync_dir(parent).map_err(BackupError::NotDurable)?;
        }
        Ok(())
    }
}

impl Drop for Staging {
    fn drop(&mut self) {
        if !self.published {
            let _ = fs::remove_dir_all(&self.path);
        }
    }
}

/// 同じフォルダか。 macOS は同じ場所を2通りのパス（`/Users` と `/System/Volumes/Data/Users`）で
/// 呼べて、`canonicalize` はそろえないので、実体で比べる。
fn same_directory(a: &Path, b: &Path) -> io::Result<bool> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        let (a, b) = (fs::metadata(a)?, fs::metadata(b)?);
        Ok((a.dev(), a.ino()) == (b.dev(), b.ino()))
    }
    #[cfg(not(unix))]
    {
        Ok(a == b)
    }
}

/// 切れた symlink も「ある」に数える。
fn refuse_existing(path: &Path) -> Result<()> {
    match fs::symlink_metadata(path) {
        Ok(_) => Err(BackupError::DestinationExists),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e.into()),
    }
}

/// 台帳を調べるあいだだけの置き場所。
struct Scratch(PathBuf);

impl Scratch {
    fn new() -> io::Result<Self> {
        let path = std::env::temp_dir().join(format!("koeru-backup-{}", Uuid::new_v4()));
        fs::create_dir(&path)?;
        Ok(Self(path))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
