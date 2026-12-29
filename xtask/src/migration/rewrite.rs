//! 書き換えの transaction。 作業ツリーを中途半端な状態で残さない。
//!
//! 1. 根に印（[`MARKER`]）を置く。 終わったら消す
//! 2. 新しい本文を、同じディレクトリの一時ファイルへ全部書く
//! 3. 元のファイルを退避の名前へ、一時ファイルを本来の名前へ、rename で差し替える
//! 4. 読み直して、書くはずだった本文と比べる
//! 5. 退避と、空になったディレクトリと、印を消す
//!
//! 途中で失敗すれば、差し替えた分を退避から戻す。 プロセスごと止められると戻せないが、印が残るので、
//! 次の実行が断って戻し方を言う。 作業ツリーに未コミットの変更が無いことを呼び側が確かめてから
//! 始めるので、いつでも git で戻せる。

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// 書き換えの途中であることの印。 `.gitignore` に載せない——残っていれば `git status` に出る。
pub(super) const MARKER: &str = ".xtask-migrate.lock";

/// 途中で止まった木を、始める前へ戻す手順。 始める前は未コミットの変更が無かったので、消えるのは
/// 書き換えが作ったものだけ。
pub(super) const RECOVERY: &str = "`git reset --hard && git clean -fd` で、始める前へ戻る";

/// 1ファイル分の書き換え。
pub(super) struct Change {
    /// 根からの相対パス。
    pub(super) path: String,
    /// 書く前の本文。 新しく作るなら `None`。
    pub(super) before: Option<String>,
    /// 書いたあとの本文。 消すなら `None`。
    pub(super) after: Option<String>,
    /// 移してきた元のパス。 実行の権限を引き継ぐ。
    pub(super) from: Option<String>,
}

/// 書き換えが成立しなかった理由。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum RewriteError {
    /// 前の実行が途中で止まっている。
    Interrupted,
    /// 読んだあとに、ファイルが変わっている。
    Stale { path: String },
    /// 新しく作る場所に、追跡していないファイルがある。
    Occupied { path: String },
    /// ファイル操作に失敗した。 `restored` は、書く前へ戻せたか。
    Io { message: String, restored: bool },
}

impl std::fmt::Display for RewriteError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Interrupted => write!(
                f,
                "前の `migrate` が途中で止まっている（{MARKER} がある）。 {RECOVERY}"
            ),
            Self::Stale { path } => write!(f, "{path} が、読んだあとに変わった。 やり直す"),
            Self::Occupied { path } => write!(
                f,
                "{path} に、追跡していないファイルがある。 退けてからやり直す"
            ),
            Self::Io {
                message,
                restored: true,
            } => write!(f, "{message}（書く前へ戻した）"),
            Self::Io { message, .. } => {
                write!(f, "{message}（書く前へ戻せていない。 {RECOVERY}）")
            }
        }
    }
}

impl std::error::Error for RewriteError {}

pub(super) fn is_interrupted(root: &Path) -> bool {
    root.join(MARKER).exists()
}

/// `changes` をディスクへ書く。
pub(super) fn apply(root: &Path, changes: &[Change]) -> Result<(), RewriteError> {
    if is_interrupted(root) {
        return Err(RewriteError::Interrupted);
    }
    for c in changes {
        match (fs::read(root.join(&c.path)), &c.before) {
            (Ok(bytes), Some(text)) if bytes == text.as_bytes() => {}
            (Err(e), None) if e.kind() == io::ErrorKind::NotFound => {}
            (Ok(_), None) => {
                return Err(RewriteError::Occupied {
                    path: c.path.clone(),
                });
            }
            _ => {
                return Err(RewriteError::Stale {
                    path: c.path.clone(),
                });
            }
        }
    }

    let marker = root.join(MARKER);
    let text = format!("`cargo xtask migrate` が書き換えている途中。 {RECOVERY}\n");
    if let Err(e) = fs::write(&marker, text) {
        return Err(RewriteError::Io {
            message: format!("{MARKER}: {e}"),
            restored: true,
        });
    }
    let mut undo = Undo::default();
    if let Err(message) = replace(root, changes, &mut undo) {
        let restored = undo.run().is_ok() && fs::remove_file(&marker).is_ok();
        return Err(RewriteError::Io { message, restored });
    }
    // ここから先は、書き終えた木の片付け。
    finish(root, changes)
        .and_then(|()| fs::remove_file(&marker))
        .map_err(|e| RewriteError::Io {
            message: format!("書き終えたが、片付けられない: {e}"),
            restored: false,
        })
}

/// 差し替えを取り消すための記録。
#[derive(Default)]
struct Undo {
    created_dirs: Vec<PathBuf>,
    /// 書いたファイル。 一時ファイルも、差し替えたあとのものも。
    written: BTreeSet<PathBuf>,
    /// 退避 → 元の場所。
    backups: BTreeMap<PathBuf, PathBuf>,
}

impl Undo {
    fn run(self) -> io::Result<()> {
        for path in &self.written {
            match fs::remove_file(path) {
                Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
                _ => {}
            }
        }
        for (backup, original) in &self.backups {
            fs::rename(backup, original)?;
        }
        for dir in self.created_dirs.iter().rev() {
            fs::remove_dir(dir)?;
        }
        Ok(())
    }
}

fn replace(root: &Path, changes: &[Change], undo: &mut Undo) -> Result<(), String> {
    let named = |path: &str, e: &dyn std::fmt::Display| format!("{path}: {e}");
    for c in changes {
        let Some(after) = &c.after else { continue };
        let target = root.join(&c.path);
        create_parents(root, &target, undo).map_err(|e| named(&c.path, &e))?;
        let temp = beside(&target, "tmp");
        undo.written.insert(temp.clone());
        fs::write(&temp, after).map_err(|e| named(&c.path, &e))?;
        // rename は一時ファイルの権限を持ち込む。 写さないと、`.sh` が実行できなくなる。
        let source = c.from.as_ref().map(|from| root.join(from));
        let source = source.or_else(|| c.before.as_ref().map(|_| target.clone()));
        if let Some(source) = source {
            fs::metadata(source)
                .and_then(|m| fs::set_permissions(&temp, m.permissions()))
                .map_err(|e| named(&c.path, &e))?;
        }
    }
    // 元を全部退けてから置く。 名前が入れ替わっても、書いたばかりのものを消さない。
    let mut steps = 0;
    for c in changes.iter().filter(|c| c.before.is_some()) {
        let original = root.join(&c.path);
        let backup = beside(&original, "bak");
        rename(&mut steps, &original, &backup).map_err(|e| named(&c.path, &e))?;
        undo.backups.insert(backup, original);
    }
    for c in changes.iter().filter(|c| c.after.is_some()) {
        let target = root.join(&c.path);
        rename(&mut steps, &beside(&target, "tmp"), &target).map_err(|e| named(&c.path, &e))?;
        undo.written.insert(target);
    }
    for c in changes {
        let now = fs::read(root.join(&c.path)).ok();
        if now.as_deref() != c.after.as_ref().map(String::as_bytes) {
            return Err(format!("{}: 読み直した中身が、書いたものと違う", c.path));
        }
    }
    Ok(())
}

fn finish(root: &Path, changes: &[Change]) -> io::Result<()> {
    for c in changes.iter().filter(|c| c.before.is_some()) {
        fs::remove_file(beside(&root.join(&c.path), "bak"))?;
    }
    // 空でなければ残る。 `.DS_Store` のような追跡していないものがあるディレクトリは消さない。
    for c in changes.iter().filter(|c| c.after.is_none()) {
        let mut dir = root.join(&c.path);
        while dir.pop() && dir != root && fs::remove_dir(&dir).is_ok() {}
    }
    Ok(())
}

fn create_parents(root: &Path, target: &Path, undo: &mut Undo) -> io::Result<()> {
    let mut missing = Vec::new();
    let mut dir = target.to_path_buf();
    while dir.pop() && dir != root && !dir.exists() {
        missing.push(dir.clone());
    }
    for dir in missing.into_iter().rev() {
        fs::create_dir(&dir)?;
        undo.created_dirs.push(dir);
    }
    Ok(())
}

/// 同じディレクトリの `.<name>.xtask-migrate.<ext>`。 rename を同じ filesystem の中で終わらせる。
fn beside(path: &Path, ext: &str) -> PathBuf {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    path.with_file_name(format!(".{name}.xtask-migrate.{ext}"))
}

#[cfg(test)]
thread_local! {
    /// 何番目の rename を落とすか。 ディレクトリを読み取り専用にして落とす方法は OS で挙動が
    /// 違うので、順番で落とす。
    static FAIL_AT: std::cell::Cell<Option<usize>> = const { std::cell::Cell::new(None) };
}

fn rename(steps: &mut usize, from: &Path, to: &Path) -> io::Result<()> {
    #[cfg(test)]
    if FAIL_AT.with(std::cell::Cell::get) == Some(*steps) {
        return Err(io::Error::other("試験が注入した失敗"));
    }
    *steps += 1;
    fs::rename(from, to)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `std::env::temp_dir()` の下に作る——`CARGO_TARGET_TMPDIR` は lib の試験では定義されない。
    fn dir(name: &str) -> PathBuf {
        let root = std::env::temp_dir()
            .join("xtask-migration-tests")
            .join(format!("{name}-{}", std::process::id()));
        if root.exists() {
            fs::remove_dir_all(&root).expect("前の実行の一時ディレクトリを消せる");
        }
        for (rel, text) in [
            ("a/old.toml", "old"),
            ("b/keep.md", "keep"),
            ("run.sh", "sh"),
        ] {
            let path = root.join(rel);
            fs::create_dir_all(path.parent().expect("親がある")).expect("親を作れる");
            fs::write(path, text).expect("書ける");
        }
        root
    }

    fn change(path: &str, before: Option<&str>, after: Option<&str>, from: Option<&str>) -> Change {
        Change {
            path: path.to_owned(),
            before: before.map(str::to_owned),
            after: after.map(str::to_owned),
            from: from.map(str::to_owned),
        }
    }

    /// 移す、直す、新しく作る。
    fn changes() -> Vec<Change> {
        vec![
            change("a/old.toml", Some("old"), None, None),
            change("c/d/new.toml", None, Some("new"), Some("a/old.toml")),
            change("b/keep.md", Some("keep"), Some("kept"), None),
            change("run.sh", Some("sh"), Some("sh2"), None),
            change("c/list.toml", None, Some("list"), None),
        ]
    }

    /// ディスクの全ファイルと本文。 空のディレクトリも数える。
    fn tree(root: &Path) -> BTreeMap<String, Option<String>> {
        let mut out = BTreeMap::new();
        let mut stack = vec![root.to_path_buf()];
        while let Some(dir) = stack.pop() {
            for e in fs::read_dir(dir).expect("読める") {
                let path = e.expect("読める").path();
                let rel = path.strip_prefix(root).expect("根の下");
                let rel = rel.to_string_lossy().replace('\\', "/");
                if path.is_dir() {
                    out.insert(rel, None);
                    stack.push(path);
                } else {
                    out.insert(rel, Some(fs::read_to_string(&path).expect("読める")));
                }
            }
        }
        out
    }

    #[test]
    fn 書き終えた木に印も退避も空のディレクトリも残らない() {
        let root = dir("apply");
        apply(&root, &changes()).expect("書ける");
        let files: Vec<(String, String)> = tree(&root)
            .into_iter()
            .filter_map(|(rel, text)| Some((rel, text?)))
            .collect();
        assert_eq!(
            files,
            [
                ("b/keep.md", "kept"),
                ("c/d/new.toml", "new"),
                ("c/list.toml", "list"),
                ("run.sh", "sh2")
            ]
            .map(|(a, b)| (a.to_owned(), b.to_owned()))
        );
        assert!(!root.join("a").exists());
    }

    /// どの rename で失敗しても、書く前と1つも違わない。
    #[test]
    fn 途中で失敗すれば書く前へ戻る() {
        let root = dir("rollback");
        let before = tree(&root);
        let mut failed = 0;
        loop {
            FAIL_AT.with(|c| c.set(Some(failed)));
            let got = apply(&root, &changes());
            FAIL_AT.with(|c| c.set(None));
            match got {
                Err(RewriteError::Io { restored, .. }) => assert!(restored, "{failed}"),
                Err(e) => panic!("{failed}: {e}"),
                Ok(()) => break,
            }
            assert_eq!(tree(&root), before, "{failed} 番目で失敗したあと");
            failed += 1;
        }
        // 退ける3つと、置く4つ。
        assert_eq!(failed, 7);
    }

    #[test]
    fn 途中で止まった印があれば断って_戻し方を言う() {
        let root = dir("interrupted");
        fs::write(root.join(MARKER), "").expect("書ける");
        let before = tree(&root);
        let err = apply(&root, &changes()).expect_err("断る");
        assert_eq!(err, RewriteError::Interrupted);
        assert!(err.to_string().contains("git reset --hard"));
        assert_eq!(tree(&root), before);
    }

    #[test]
    fn 読んだあとに変わったファイルと_塞がった場所には書かない() {
        let root = dir("stale");
        fs::write(root.join("b/keep.md"), "changed").expect("書ける");
        assert_eq!(
            apply(&root, &changes()),
            Err(RewriteError::Stale {
                path: "b/keep.md".to_owned()
            })
        );
        fs::write(root.join("b/keep.md"), "keep").expect("書ける");
        fs::create_dir_all(root.join("c")).expect("作れる");
        fs::write(root.join("c/list.toml"), "mine").expect("書ける");
        let before = tree(&root);
        assert_eq!(
            apply(&root, &changes()),
            Err(RewriteError::Occupied {
                path: "c/list.toml".to_owned()
            })
        );
        assert_eq!(tree(&root), before);
    }

    #[cfg(unix)]
    #[test]
    fn 実行の権限を保つ() {
        use std::os::unix::fs::PermissionsExt as _;
        let root = dir("mode");
        for rel in ["run.sh", "a/old.toml"] {
            fs::set_permissions(root.join(rel), fs::Permissions::from_mode(0o755)).expect("変える");
        }
        apply(&root, &changes()).expect("書ける");
        for rel in ["run.sh", "c/d/new.toml"] {
            let mode = fs::metadata(root.join(rel)).expect("ある").permissions();
            assert_eq!(mode.mode() & 0o777, 0o755, "{rel}");
        }
    }
}
