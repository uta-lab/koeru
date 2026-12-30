//! リポジトリそのもの。 根の見つけ方、走査から外す場所、git の呼び出し。
//!
//! 作業ツリーと任意の版を同じ口で読むのは [`view::RepoView`]（X02）。
//! 外部コマンドの起動そのものは [`process`] に1つに寄せてあり、`git` はそれを使う。

use std::path::{Path, PathBuf};

mod baseline;
mod process;
mod view;

pub(crate) use baseline::{Baseline, resolve as resolve_baseline};
pub(crate) use view::{Rename, RepoView, RevisionRef, ViewError, diff_files};

pub(crate) const META_DIR: &str = "meta";
pub(crate) const SPEC_DIR: &str = "specs";
/// D08 で `specs/` が移る先（`DEC-PLT-050`）。
pub(crate) const MOVED_SPEC_DIR: &str = "meta/specs";
/// 付け直した ID の一覧。 付け直しの PR にだけある（`knowledge::Renames`）。
pub(crate) const RENAMES_PATH: &str = "meta/id-renames.toml";

/// この版の FSL と SDL の置き場所。 移す前の版と移した後の版を比べるので、版ごとに決める。
///
/// 両方に中身があるときは、読み込み（`knowledge::load_view`）が落とす。
pub(crate) fn spec_dir(view: &RepoView) -> &'static str {
    if has_spec_sources(view, MOVED_SPEC_DIR) {
        MOVED_SPEC_DIR
    } else {
        SPEC_DIR
    }
}

/// `dir` の下に、xtask が読む仕様のファイルがあるか。 移したあとに残る空のディレクトリや
/// `.DS_Store` を、置き場所と取り違えない。
pub(crate) fn has_spec_sources(view: &RepoView, dir: &str) -> bool {
    view.walk(dir).iter().any(|rel| {
        Path::new(rel)
            .extension()
            .is_some_and(|x| x == "fsl" || x == "toml" || x == "graphql")
    })
}

/// `rel` が meta の記録のファイルか。
///
/// `meta/specs/` へ移った FSL の manifest（`fsl-*.toml`）、ID 規約（`knowledge::ID_POLICY_FILE`）、
/// 能力の表は、meta の記録ではない。
/// それ以外の TOML が `meta/specs/` にあれば記録として読む——置き間違えた記録を、
/// 読まないまま通さないため。
pub(crate) fn is_meta_record(rel: &str) -> bool {
    let Some(inside) = rel.strip_prefix("meta/") else {
        return false;
    };
    let is_manifest = inside.strip_prefix("specs/").is_some_and(|name| {
        matches!(name, "application/capabilities.toml" | "id-policy.toml")
            || (name.starts_with("fsl-") && !name.contains('/'))
    });
    rel.ends_with(".toml") && !is_manifest && rel != RENAMES_PATH
}

/// ID の正本が無いディレクトリ。走査からも変更の集計からも外す。
///
/// 生成物と調達物には ID の正本が無い。`.claude` を外す理由だけが違う。
/// あの下には Claude Code がワークツリー——このリポジトリの別チェックアウト——を
/// 生やす。ID の正本はそこにも在るが、それは別の版の正本で、いま読んだ `meta/` とは
/// 揃わない。片方にしか無い ID が「実体が無い」として出る。見るのは手元の1本だけにする。
///
/// skill は落ちない。 `.claude/skills/` の中身は `.agents/skills/` への symlink で、
/// 実体のほうは走査に残る。外すことで、同じ本文を2度数えていたのをやめることにもなる。
pub(crate) const SKIPPED_DIRS: &[&str] = &[
    ".git",
    ".claude",
    // nix-direnv が張る store への symlink 置き場（`DEC-PLT-033`）。
    ".direnv",
    "target",
    "node_modules",
    "vendor",
    "models",
    "dist",
    "generated",
    // `dek ref` が取ってくる他人のデッキ（`talks/refs/`）。見本として読むだけで、
    // 中の ID らしい文字列は KOERU のものではない。
    "refs",
];

pub(crate) fn repo_root() -> Result<PathBuf, String> {
    let mut dir = std::env::current_dir().map_err(|e| e.to_string())?;
    loop {
        let has_specs = [SPEC_DIR, MOVED_SPEC_DIR]
            .iter()
            .any(|specs| dir.join(specs).is_dir());
        if dir.join(META_DIR).is_dir() && has_specs {
            return Ok(dir);
        }
        if !dir.pop() {
            return Err(format!("{META_DIR}/ と {SPEC_DIR}/ を持つ親が無い"));
        }
    }
}

pub(crate) fn git(root: &Path, args: &[&str]) -> Result<String, String> {
    // 非 ASCII のパスを C 形式で引用させない。 引用されたまま使うと、
    // 差分の見出しともファイル名とも一致せず、そのファイルが黙って落ちる。
    let mut full: Vec<&str> = vec!["-c", "core.quotePath=false"];
    full.extend_from_slice(args);
    match process::run_text(root, "git", &full) {
        Ok(s) => Ok(s),
        Err(process::ProcessError::Spawn(e)) => Err(format!("git を起動できない: {e}")),
        Err(process::ProcessError::ExitStatus { stderr }) => {
            Err(format!("git {} が失敗した: {stderr}", args.join(" ")))
        }
        Err(process::ProcessError::NotUtf8(e)) => Err(format!("git の出力が UTF-8 ではない: {e}")),
    }
}

/// NUL 区切りで返ってきたパスの並び。
///
/// 改行区切りで受けると、改行を含むパスで崩れる。 引用させない設定と
/// 合わせて、Git が持っているとおりの名前をそのまま受け取る。
pub(crate) fn nul_paths(out: &str) -> impl Iterator<Item = String> + '_ {
    out.split('\0').filter(|s| !s.is_empty()).map(str::to_owned)
}
