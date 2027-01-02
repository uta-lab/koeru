//! canonical SDL と実行時の schema がずれていないことを見る（`DEC-NWRM7M`、`DEC-TNRJ1G`）。
//!
//! 未実装の欄は `pending.txt` に並べる。 欄を実装したら、一覧を作り直す。
//!
//! ```bash
//! KOERU_WRITE_PENDING=1 cargo test -p koeru-graphql --test contract
//! ```
//!
//! 実装した欄を落としたまま作り直すと、その欄が一覧に戻る。 一覧の差分は、増えた行を見る。

mod coordinates;
mod documents;
mod evolution;

use std::path::{Path, PathBuf};

use coordinates::{Coordinates, coordinates, drift, parse, parse_dir, pending_list, unimplemented};

const HEADER: &str = "\
# canonical SDL にあって、まだ実装していない欄。手で書かない。
#
# 作り直す: KOERU_WRITE_PENDING=1 cargo test -p koeru-graphql --test contract
#
# 型ごと届かないものは並ばない。 親の欄を実装すると、その型の欄が新しく並ぶ。
";

fn crate_dir() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

fn pending_path() -> PathBuf {
    crate_dir().join("pending.txt")
}

#[test]
fn 実行時の_sdl_は_canonical_から未実装の一覧を引いた残りと一致する() {
    let canonical = coordinates(&parse_dir(
        &crate_dir().join("../../meta/specs/application/schema"),
    ));
    let runtime = coordinates(&parse(&koeru_graphql::runtime_sdl()));

    if std::env::var_os("KOERU_WRITE_PENDING").is_some() {
        let mut text = HEADER.to_owned();
        for name in unimplemented(&canonical, &runtime) {
            text.push_str(&name);
            text.push('\n');
        }
        std::fs::write(pending_path(), text).expect("一覧を書けること");
    }

    let text = std::fs::read_to_string(pending_path()).expect("一覧を読めること");
    let problems = drift(&canonical, &runtime, &pending_list(&text));
    assert!(
        problems.is_empty(),
        "契約と実装がずれている:\n  {}",
        problems.join("\n  ")
    );
}

// ## 検査そのものの検査（`DEC-60V7MK`）
//
// 比べ方が壊れると、上の試験は黙って通る。 小さな SDL を1か所ずつ壊し、落とすことを見る。

const SMALL: &str = "
type Query { privacy: Settings! project(lease: String!, window: Window): Result! }
input Window { from: Position! width: Int = 10 }
scalar Position
type Settings { usage: State! lastSentAt: String notices: [Notice!]! }
enum State { ON OFF }
interface Notice { text: String! }
type Restored implements Notice { text: String! }
interface Problem { code: String! }
type Expired implements Problem { code: String! }
type NotYetReturned implements Problem { code: String! }
union Result = Project | Expired
type Project { id: String! songs: [Song!]! }
type Song { id: String! }
";

/// `SMALL` の `Project.songs` を実装していない実装。 どの欄からも返らない
/// `NotYetReturned` も無い。
const PARTIAL: &str = "
type Query { privacy: Settings! project(lease: String!, window: Window): Result! }
input Window { from: Position! width: Int = 10 }
scalar Position
type Settings { usage: State! lastSentAt: String notices: [Notice!]! }
enum State { ON OFF }
interface Notice { text: String! }
type Restored implements Notice { text: String! }
interface Problem { code: String! }
type Expired implements Problem { code: String! }
union Result = Project | Expired
type Project { id: String! }
";

fn table(sdl: &str) -> Coordinates {
    coordinates(&parse(sdl))
}

/// `PARTIAL` の `from` を `to` へ変えた実装を、一覧 `pending` で比べる。
fn check(from: &str, to: &str, pending: &str) -> Vec<String> {
    let broken = PARTIAL.replacen(from, to, 1);
    assert!(from == to || broken != PARTIAL, "壊れていない: {from}");
    drift(&table(SMALL), &table(&broken), &pending_list(pending))
}

#[test]
fn 一覧と実装が合っていれば通る() {
    assert_eq!(check("", "", "# 注記\n\nProject.songs\n"), [""; 0]);
    assert_eq!(
        unimplemented(&table(SMALL), &table(PARTIAL)),
        ["Project.songs"]
    );
}

#[test]
fn 実装の側だけを壊すと落ちる() {
    for (from, to, want) in [
        // 実装済みの欄を消す。
        (
            " lastSentAt: String",
            "",
            "実装にも一覧にも無い: Settings.lastSentAt",
        ),
        // 欄の型を変える。
        (
            "usage: State!",
            "usage: State",
            "形が違う: Settings.usage: SDL は `State!`、実装は `State`",
        ),
        (
            "lastSentAt: String",
            "lastSentAt: String note: String",
            "実装にだけある: Settings.note",
        ),
        (
            "lease: String!",
            "lease: String",
            "形が違う: Query.project(lease)",
        ),
        // 入力型の欄を消す、型を変える、既定値を変える。
        (" width: Int = 10", "", "実装にも一覧にも無い: Window.width"),
        (
            "from: Position!",
            "from: Position",
            "形が違う: Window.from: SDL は `Position!`、実装は `Position`",
        ),
        (
            "= 10",
            "= 20",
            "形が違う: Window.width: SDL は `Int = 10`、実装は `Int = 20`",
        ),
        // scalar の仕様を変える。
        (
            "scalar Position",
            r#"scalar Position @specifiedBy(url: "https://example.com/")"#,
            "形が違う: Position",
        ),
        ("ON OFF", "ON", "実装にも一覧にも無い: State.OFF"),
        (
            "Project | Expired",
            "Project",
            "実装にも一覧にも無い: Result|Expired",
        ),
        (
            "Expired implements Problem",
            "Expired",
            "実装にも一覧にも無い: Expired&Problem",
        ),
        // interface を返す欄だけから届く型を消す。
        (
            "type Restored implements Notice { text: String! }",
            "",
            "実装にも一覧にも無い: Restored",
        ),
    ] {
        let problems = check(from, to, "Project.songs");
        assert!(
            problems.iter().any(|p| p.starts_with(want)),
            "`{from}` → `{to}`: {want} が出ない: {problems:?}"
        );
    }
}

#[test]
fn 一覧の側だけを壊すと落ちる() {
    for (pending, want) in [
        // 未実装なのに一覧に無い。
        ("", "実装にも一覧にも無い: Project.songs"),
        // 実装したのに一覧に残っている。
        (
            "Project.songs\nSettings.usage",
            "実装したのに一覧に残っている: Settings.usage",
        ),
        (
            "Project.songs\nProject.gone",
            "一覧にあるのに SDL に無い: Project.gone",
        ),
        (
            "Project.songs\nState.OFF",
            "一覧に書けるのは型の欄だけ: State.OFF",
        ),
    ] {
        let problems = check("", "", pending);
        assert!(
            problems.iter().any(|p| p.starts_with(want)),
            "{pending:?}: {want} が出ない: {problems:?}"
        );
    }
}
