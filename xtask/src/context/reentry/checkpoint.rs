//! 手元に保存する基準点。 形の持ち主（D05）。
//!
//! ```json
//! { "schema": "reentry-checkpoint", "version": 1, "commit": "<完全な SHA>", "roots": ["DEC-…"] }
//! ```
//!
//! 持つのはこの4欄だけ。 人の名前、理解の度合い、手元のパス、日時は持たない。 知らない欄があれば
//! 壊れているとして読まない——欄を黙って増やせる形にしない。
//!
//! 置き場所は git の共通ディレクトリの下。 git の管理ディレクトリの中なので commit に入らず、
//! worktree を消しても残る。 worktree を分けても、保存は1つ。

use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::knowledge::Id;
use crate::repo;

const SCHEMA: &str = "reentry-checkpoint";

/// 保存の形の版。 欄を変えるときに上げる。
pub(super) const VERSION: u64 = 1;

/// git の共通ディレクトリから見た置き場所。 出力にも、この相対の形だけを出す。
pub(super) const LOCATION: &str = "koeru/checkpoint.json";

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Checkpoint {
    /// 基準点の commit の完全な SHA。 ブランチ名は、指す先が動くので持たない。
    pub(super) commit: String,
    /// 見ていた root。 1件以上。
    pub(super) roots: Vec<Id>,
}

/// 保存を読んだ結果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Loaded {
    Missing,
    /// 読めない、または形が違う。 理由は固定の文で、保存されていた値は含めない。
    Broken(&'static str),
    /// この xtask が知らない版。
    UnsupportedVersion(u64),
    Ok(Checkpoint),
}

/// 保存するファイルの場所。
///
/// # Errors
///
/// git のリポジトリではない。
pub(super) fn path(root: &Path) -> Result<PathBuf, String> {
    let common = repo::git(root, &["rev-parse", "--git-common-dir"])?;
    Ok(root.join(common.trim_end_matches('\n')).join(LOCATION))
}

pub(super) fn load(path: &Path) -> Loaded {
    match fs::read_to_string(path) {
        Ok(text) => parse(&text),
        Err(e) if e.kind() == ErrorKind::NotFound => Loaded::Missing,
        Err(_) => Loaded::Broken("ファイルを読めない"),
    }
}

fn parse(text: &str) -> Loaded {
    let Ok(Value::Object(table)) = serde_json::from_str::<Value>(text) else {
        return Loaded::Broken("JSON の object として読めない");
    };
    if table.get("schema").and_then(Value::as_str) != Some(SCHEMA) {
        return Loaded::Broken("`schema` が `reentry-checkpoint` ではない");
    }
    // 版を先に見る。 知らない版の欄は、壊れていると言わない。
    let Some(version) = table.get("version").and_then(Value::as_u64) else {
        return Loaded::Broken("`version` が無いか、整数ではない");
    };
    if version != VERSION {
        return Loaded::UnsupportedVersion(version);
    }
    if table
        .keys()
        .any(|k| !matches!(k.as_str(), "schema" | "version" | "commit" | "roots"))
    {
        return Loaded::Broken("知らない欄がある");
    }
    let Some(commit) = table
        .get("commit")
        .and_then(Value::as_str)
        .filter(|c| is_full_sha(c))
    else {
        return Loaded::Broken("`commit` が完全な SHA ではない");
    };
    let roots: Option<Vec<Id>> = table
        .get("roots")
        .and_then(Value::as_array)
        .and_then(|a| a.iter().map(|v| v.as_str()?.parse().ok()).collect());
    match roots {
        Some(roots) if !roots.is_empty() => Loaded::Ok(Checkpoint {
            commit: commit.to_owned(),
            roots,
        }),
        _ => Loaded::Broken("`roots` が ID の並びではないか、空"),
    }
}

/// SHA-1 か SHA-256 の、省略していない object 名。
fn is_full_sha(text: &str) -> bool {
    matches!(text.len(), 40 | 64) && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// 書いてから差し替える。 途中で止まっても、前の保存が半端な内容にならない。
///
/// # Errors
///
/// ディレクトリを作れない、書けない、差し替えられない。
pub(super) fn save(path: &Path, checkpoint: &Checkpoint) -> std::io::Result<()> {
    let value = json!({
        "schema": SCHEMA,
        "version": VERSION,
        "commit": checkpoint.commit,
        "roots": checkpoint.roots.iter().map(Id::as_str).collect::<Vec<_>>(),
    });
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let staged = path.with_extension("json.tmp");
    fs::write(&staged, format!("{value:#}\n"))?;
    fs::rename(&staged, path)
}
