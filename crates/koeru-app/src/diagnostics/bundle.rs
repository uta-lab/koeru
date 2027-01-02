//! 診断の控え。 本人が中身を見てから、自分の端末に1つだけ残す（`REQ-VJPVP3`、`DEC-BNKG6C`）。
//!
//! どこにも送らない。 入れるのは、外へ出してよい欄だけに絞った端末内のログと、アプリの版、
//! 契約の hash、OS の名前だけ。
//!
//! 見せた文字列を覚えておき、保存はそれをそのまま書く。 保存のときに作り直すと、見ている
//! あいだに増えた行が、見ていないまま入る。

use std::ffi::OsString;
use std::fs;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use koeru_failure::{Class, Failure, Outcome};
use koeru_runtime::application::DiagnosticsDraft;
use koeru_runtime::host::HostFailure;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use super::{LocalLog, fields, files};
use crate::error::AppError;

/// 控えに入れるログの上限（バイト）。 新しい側から入れ、入らなかった行は数だけを書く。
const MAX_LOG_BYTES: usize = 1024 * 1024;

/// 控えのファイル名。 1つだけ置き、次の保存で置き換える。
const FILE_NAME: &str = "koeru-diagnostics.txt";

#[derive(Debug, thiserror::Error)]
enum BundleError {
    #[error("端末内の記録を読めない")]
    Read(#[source] io::Error),
    #[error("診断の控えを保存できない")]
    Write(#[source] io::Error),
}

impl Failure for BundleError {
    fn code(&self) -> &'static str {
        match self {
            Self::Read(_) => "diagnostics.unreadable",
            Self::Write(_) => "diagnostics.unwritable",
        }
    }

    fn class(&self) -> Class {
        match self {
            Self::Read(e) | Self::Write(e) => koeru_failure::io_class(e),
        }
    }
}

/// 控えを作る側。 アプリに1つ。
#[derive(Debug)]
pub struct Bundles {
    log: LocalLog,
    /// ログの置き場所。 OS から引けなければ `None` で、控えは作れない。
    logs: Option<PathBuf>,
    /// 最後に見せたもの。 保存できるのはこれだけ。
    shown: Mutex<Option<DiagnosticsDraft>>,
}

impl Bundles {
    #[must_use]
    pub const fn new(log: LocalLog, logs: Option<PathBuf>) -> Self {
        Self {
            log,
            logs,
            shown: Mutex::new(None),
        }
    }

    /// 今のログから控えを組み、見せるものとして覚える。 ファイルには書かない。
    ///
    /// # Errors
    ///
    /// ログの置き場所を読めない。
    pub fn draft(&self) -> Result<DiagnosticsDraft, HostFailure> {
        // 待ち行列に残る行まで入れる。
        self.log.flush();
        let text = self
            .logs()
            .and_then(compose)
            .map_err(|e| HostFailure::of(BundleError::Read(e), Outcome::NotCommitted))?;
        let draft = DiagnosticsDraft {
            id: uuid::Uuid::new_v4().to_string(),
            text,
        };
        *self.shown.lock().unwrap_or_else(PoisonError::into_inner) = Some(draft.clone());
        Ok(draft)
    }

    /// 見せたものを、見せたバイトのまま書く。 前の控えは置き換える。
    ///
    /// 返すのはファイル名。 `id` が最後に見せたものでなければ、書かずに `None`。
    ///
    /// # Errors
    ///
    /// 書けない。 前の控えはそのまま残る。
    pub fn save(&self, id: &str) -> Result<Option<String>, HostFailure> {
        // 書き終えるまで離さない。 2つの保存が同じ一時ファイルを使う。
        let shown = self.shown.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(draft) = shown.as_ref().filter(|d| d.id == id) else {
            return Ok(None);
        };
        self.logs()
            .and_then(|logs| replace(&beside(logs), draft.text.as_bytes()))
            .map_err(|e| HostFailure::of(BundleError::Write(e), Outcome::NotCommitted))?;
        Ok(Some(FILE_NAME.to_owned()))
    }

    /// 保存した控えを、OS のファイルマネージャで見せる。 場所は画面へ返さない（`REQ-KW0AR4`）。
    ///
    /// # Errors
    ///
    /// 保存したものが無い、OS が開けない。
    pub(crate) fn reveal(&self) -> Result<(), AppError> {
        let saved = self.logs().map(|logs| beside(logs).join(FILE_NAME));
        let Some(saved) = saved.ok().filter(|path| path.is_file()) else {
            // 本人が動かした、消したこともありうる。
            return Err(AppError::new(
                "diagnostics.not_saved",
                Class::Rejected,
                "保存した控えが見つからない",
            ));
        };
        // OS の失敗の中身はパスを含みうるので捨てる。
        tauri_plugin_opener::reveal_item_in_dir(&saved).map_err(|_| {
            AppError::new(
                "diagnostics.reveal_failed",
                Class::Unsupported,
                "控えの置き場所を開けない",
            )
        })
    }

    fn logs(&self) -> io::Result<&Path> {
        self.logs
            .as_deref()
            .ok_or_else(|| io::ErrorKind::Unsupported.into())
    }
}

/// 控えの置き場所。 ログと同じ親の、別のフォルダ。 古いログを捨てる処理はここを見ない。
///
/// macOS では親が `~/Library/Logs` で、ほかのアプリと並ぶ。 ログのフォルダの名前を頭に付ける。
fn beside(logs: &Path) -> PathBuf {
    let mut name = logs.file_name().map_or_else(OsString::new, OsString::from);
    name.push("-diagnostics");
    logs.with_file_name(name)
}

/// 控えの1行目。
#[derive(Serialize)]
struct Head {
    version: &'static str,
    contract_hash: &'static str,
    os: &'static str,
    /// 形になっておらず、入れられなかった行。 書いている途中で切れたものなど。
    unreadable_lines: usize,
    unreadable_files: usize,
    /// 上限を超えたので入れなかった、古い側の行。
    omitted_lines: usize,
}

/// 端末内のログの1行。 ここに無い鍵は落ちる。
#[derive(Serialize, Deserialize)]
struct Line {
    at: String,
    level: String,
    target: String,
    message: String,
    fields: Map<String, Value>,
    spans: Vec<Span>,
}

#[derive(Serialize, Deserialize)]
struct Span {
    name: String,
    fields: Map<String, Value>,
}

impl Line {
    /// 端末の外へ出してよい欄だけにする。
    fn shareable(mut self) -> Self {
        let spans = self.spans.iter_mut().map(|s| &mut s.fields);
        for kept in spans.chain([&mut self.fields]) {
            kept.retain(|name, _| fields::ALLOWED.contains(&name.as_str()));
        }
        self
    }
}

fn compose(logs: &Path) -> io::Result<String> {
    let mut head = Head {
        version: env!("CARGO_PKG_VERSION"),
        contract_hash: koeru_graphql::contract_hash(),
        os: std::env::consts::OS,
        unreadable_lines: 0,
        unreadable_files: 0,
        omitted_lines: 0,
    };
    let mut found = match files::logs_in(logs) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Vec::new(),
        found => found?,
    };
    found.sort();

    // 新しい側から詰め、最後に古い順へ戻す。
    let (mut kept, mut bytes) = (Vec::new(), 0);
    for (_, path, _) in found.iter().rev() {
        let Ok(text) = fs::read(path) else {
            head.unreadable_files += 1;
            continue;
        };
        for raw in text.split(|b| *b == b'\n').rev().filter(|l| !l.is_empty()) {
            if head.omitted_lines > 0 {
                head.omitted_lines += 1;
                continue;
            }
            let Ok(line) = serde_json::from_slice::<Line>(raw) else {
                head.unreadable_lines += 1;
                continue;
            };
            let line = serde_json::to_string(&line.shareable())?;
            if bytes + line.len() >= MAX_LOG_BYTES {
                head.omitted_lines += 1;
                continue;
            }
            bytes += line.len() + 1;
            kept.push(line);
        }
    }
    kept.push(serde_json::to_string(&head)?);
    kept.reverse();
    let mut text = kept.join("\n");
    text.push('\n');
    Ok(text)
}

/// `dir` の控えを置き換える。 途中で落ちても、前の控えか新しい控えのどちらかが丸ごと残る。
fn replace(dir: &Path, text: &[u8]) -> io::Result<()> {
    files::prepare(dir)?;
    let (to, writing) = (dir.join(FILE_NAME), dir.join(format!("{FILE_NAME}.tmp")));
    // 前に途中で止まった残り。
    match fs::remove_file(&writing) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    let written = files::create(&writing)
        .and_then(|mut file| {
            file.write_all(text)?;
            file.sync_all()
        })
        .and_then(|()| fs::rename(&writing, &to));
    if written.is_err() {
        let _ = fs::remove_file(&writing);
    }
    written
}
