//! 端末内のログのファイル。 書き足し、区切り、古いものから捨てる（`DEC-BNKG6C`）。
//!
//! 捨てるのは、ログの置き場所の直下にあって、ここが付けた形の名前を持つ、ふつうのファイルだけ。
//! symlink はたどらず、ほかの名前には触れない。

use std::fs::{self, File};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use koeru_failure::Outcome;

/// 置いておく量と期間。
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// 1ファイルの上限（バイト）。 超える前に次のファイルへ移る。
    pub file_bytes: u64,
    /// 置き場所にあるログの合計の上限（バイト）。 書いている途中のファイルも数える。
    pub total_bytes: u64,
    /// 始めてからこれだけ経ったファイルは捨てる。
    pub keep: Duration,
    /// 1ファイルに書き続ける長さ。 起動したままでも、古い行が `keep` を大きく超えて残らない。
    pub file_age: Duration,
    /// 書けなかったあと、次に試すまで待つ長さ。
    pub retry: Duration,
}

impl Limits {
    /// 製品の値。 理由と選ばなかった値は `DEC-BNKG6C`。
    pub const PRODUCT: Self = Self {
        file_bytes: 1024 * 1024,
        total_bytes: 10 * 1024 * 1024,
        keep: Duration::from_secs(14 * 24 * 60 * 60),
        file_age: Duration::from_secs(24 * 60 * 60),
        retry: Duration::from_secs(60),
    };
}

/// 書いている途中のファイル。
#[derive(Debug)]
struct Current {
    file: File,
    started: SystemTime,
    bytes: u64,
}

/// ログの置き場所。 書くスレッドが1つだけ持つ。
#[derive(Debug)]
pub struct LogFiles {
    dir: PathBuf,
    limits: Limits,
    current: Option<Current>,
    /// この process で始めたファイルの数。 同じミリ秒に2つ始めても名前が重ならない。
    started: u32,
    failed_at: Option<SystemTime>,
}

impl LogFiles {
    #[must_use]
    pub const fn at(dir: PathBuf, limits: Limits) -> Self {
        Self {
            dir,
            limits,
            current: None,
            started: 0,
            failed_at: None,
        }
    }

    /// 1行を書き足す。 書けなければ `false`。
    ///
    /// 失敗を返さない。 ログが書けないことで、起動も録音も止めない。
    /// `line` は [`Limits::file_bytes`] より短いこと。 長い行は、そのまま1ファイルになる。
    pub fn append(&mut self, line: &[u8], now: SystemTime) -> bool {
        if self
            .failed_at
            .is_some_and(|at| apart(at, now) < self.limits.retry)
        {
            return false;
        }
        match self.try_append(line, now) {
            Ok(()) => {
                self.failed_at = None;
                true
            }
            Err(e) => {
                // 途中まで書いた行が残っていることがある。 続きは次のファイルに書く。
                self.current = None;
                if self.failed_at.replace(now).is_none() {
                    koeru_failure::record(
                        "local_log.unwritable",
                        koeru_failure::io_class(&e),
                        Outcome::NotCommitted,
                        "local_log.append",
                    );
                }
                false
            }
        }
    }

    fn try_append(&mut self, line: &[u8], now: SystemTime) -> io::Result<()> {
        let len = line.len() as u64;
        let mut current = match self.current.take() {
            Some(c)
                if c.bytes + len <= self.limits.file_bytes
                    && apart(c.started, now) < self.limits.file_age =>
            {
                c
            }
            _ => self.start(now)?,
        };
        current.file.write_all(line)?;
        current.bytes += len;
        self.current = Some(current);
        Ok(())
    }

    /// 次のファイルを始める。 先に古いものを捨て、上限に収まるときだけ作る。
    fn start(&mut self, now: SystemTime) -> io::Result<Current> {
        prepare(&self.dir)?;
        let now_ms = unix_ms(now);
        if !prune(&self.dir, &self.limits, now_ms)? {
            return Err(io::ErrorKind::QuotaExceeded.into());
        }
        let name = format!(
            "{PREFIX}{now_ms:013}-{}-{}{SUFFIX}",
            std::process::id(),
            self.started
        );
        self.started = self.started.wrapping_add(1);
        Ok(Current {
            file: create(&self.dir.join(name))?,
            started: now,
            bytes: 0,
        })
    }
}

const PREFIX: &str = "koeru-";
const SUFFIX: &str = ".jsonl";

/// ログのファイル名なら、始めた時刻（1970年からのミリ秒）。 名前の形は [`LogFiles::start`] が決める。
///
/// 更新時刻を使わない。 複製や復元で変わり、古いファイルが新しく見える。
#[must_use]
pub fn started_ms(name: &str) -> Option<u64> {
    let middle = name.strip_prefix(PREFIX)?.strip_suffix(SUFFIX)?;
    let parts: Vec<&str> = middle.split('-').collect();
    let [ms, process, number] = parts.as_slice() else {
        return None;
    };
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    (ms.len() == 13 && digits(ms) && digits(process) && digits(number))
        .then(|| ms.parse().ok())
        .flatten()
}

/// `dir` の直下にあるログ。 始めた時刻、場所、大きさ。 順は決めない。
pub(super) fn logs_in(dir: &Path) -> io::Result<Vec<(u64, PathBuf, u64)>> {
    let mut found = Vec::new();
    for entry in fs::read_dir(dir)?.flatten() {
        let Some(ms) = entry.file_name().to_str().and_then(started_ms) else {
            continue;
        };
        // `DirEntry::metadata` は symlink をたどらない。 中身を読めないファイルでも引ける。
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if meta.is_file() {
            found.push((ms, entry.path(), meta.len()));
        }
    }
    Ok(found)
}

/// 古いログを捨てる。 次の1ファイルを足しても合計の上限に収まるなら `true`。
///
/// 消せないファイルは飛ばして次へ進む。 1つが消せないだけで、残りまで溜め続けない。
fn prune(dir: &Path, limits: &Limits, now_ms: u64) -> io::Result<bool> {
    let mut found = logs_in(dir)?;
    found.sort();

    let keep_ms = u64::try_from(limits.keep.as_millis()).unwrap_or(u64::MAX);
    let room = limits.total_bytes.saturating_sub(limits.file_bytes);
    let mut total: u64 = found.iter().map(|(_, _, len)| len).sum();
    for (ms, path, len) in found {
        // 時計が戻ると、先の時刻の名前が残る。 離れていれば、そちらも捨てる。
        let stale = now_ms.abs_diff(ms) >= keep_ms;
        if (stale || total > room) && fs::remove_file(&path).is_ok() {
            total -= len;
        }
    }
    Ok(total <= room)
}

/// 置き場所を作る。 置き場所そのものが symlink なら断る。 指す先がログの場所とは限らない。
pub(super) fn prepare(dir: &Path) -> io::Result<()> {
    if let Some(parent) = dir.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    match builder.create(dir) {
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
        made => return made,
    }
    if fs::symlink_metadata(dir)?.is_dir() {
        Ok(())
    } else {
        Err(io::ErrorKind::NotADirectory.into())
    }
}

/// 本人だけが読めるファイルを新しく作る。 既にあるものと symlink には書かない。
pub(super) fn create(path: &Path) -> io::Result<File> {
    let mut options = File::options();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path)
}

fn unix_ms(at: SystemTime) -> u64 {
    u64::try_from(apart(at, UNIX_EPOCH).as_millis()).unwrap_or(u64::MAX)
}

/// 2つの時刻の隔たり。 時計が戻っても負にならない。
fn apart(a: SystemTime, b: SystemTime) -> Duration {
    a.duration_since(b).unwrap_or_else(|e| e.duration())
}
