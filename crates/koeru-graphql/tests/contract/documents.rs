//! 画面がアプリに埋め込む operation の全部が、実行時の schema で通ることを見る。
//!
//! 画面の型は canonical SDL から作るので、未実装の欄を選んでも型検査は通り、動かして
//! 初めて失敗する（`DEC-TNRJ1G`）。

use std::collections::{BTreeMap, BTreeSet};

use apollo_compiler::validation::Valid;
use apollo_compiler::{ExecutableDocument, Schema, ast};

use crate::coordinates::{parse, pending_list};
use crate::{PARTIAL, crate_dir, pending_path};

/// graphql-codegen が作る、hash → 文書の一覧。
const DOCUMENTS: &str = "../koeru-app/ui/src/gql/persisted-documents.json";

fn operation_name(text: &str) -> String {
    ast::Document::parse(text, "operation.graphql")
        .unwrap_or_else(|e| e.partial)
        .definitions
        .iter()
        .find_map(|d| match d {
            ast::Definition::OperationDefinition(op) => op.name.as_ref().map(ToString::to_string),
            _ => None,
        })
        // 名前が無ければ、どの文書かは中身で言う。
        .unwrap_or_else(|| text.to_owned())
}

/// 文書が通らない理由を、1件1行で返す。 通れば空。
fn rejections(schema: &Valid<Schema>, pending: &BTreeSet<String>, text: &str) -> Vec<String> {
    let Err(failed) = ExecutableDocument::parse_and_validate(schema, text, "operation.graphql")
    else {
        return Vec::new();
    };
    let name = operation_name(text);
    failed
        .errors
        .iter()
        .map(|diagnostic| {
            let reason = diagnostic.error.to_string();
            let waiting = pending.iter().find(|coordinate| {
                coordinate.split_once('.').is_some_and(|(ty, field)| {
                    reason == format!("type `{ty}` does not have a field `{field}`")
                })
            });
            match waiting {
                Some(coordinate) => {
                    format!("{name}: `{coordinate}` はまだ実装していない（pending.txt にある）")
                }
                None => format!("{name}: {reason}"),
            }
        })
        .collect()
}

/// 画面がアプリに埋め込む文書の全部。 1件も無ければ落とす。
pub(crate) fn documents() -> BTreeMap<String, String> {
    let json =
        std::fs::read_to_string(crate_dir().join(DOCUMENTS)).expect("operation の一覧を読めること");
    let documents: BTreeMap<String, String> =
        serde_json::from_str(&json).expect("operation の一覧が hash → 文書の形であること");
    assert!(!documents.is_empty(), "operation が1件も無い: {DOCUMENTS}");
    documents
}

#[test]
fn 画面の_operation_はすべて実行時の_schema_で通る() {
    let documents = documents();
    let schema = parse(&koeru_graphql::runtime_sdl());
    let pending = pending_list(&std::fs::read_to_string(pending_path()).expect("一覧を読めること"));
    let problems: Vec<String> = documents
        .values()
        .flat_map(|text| rejections(&schema, &pending, text))
        .collect();
    assert!(
        problems.is_empty(),
        "画面の operation が、実行時の schema で通らない:\n  {}",
        problems.join("\n  ")
    );
}

/// 検査そのものの検査（`DEC-60V7MK`）。 診断の文面が変わると「まだ実装していない」が
/// 黙って出なくなるので、ここで落とす。
#[test]
fn 通らない文書は_operation_の名前と欄を言う() {
    let schema = parse(PARTIAL);
    let pending = pending_list("Project.songs");
    let of = |text| rejections(&schema, &pending, text);

    assert_eq!(
        of(r#"query Q { project(lease: "l") { ... on Project { id } } }"#),
        [""; 0]
    );
    assert_eq!(
        of(r#"query Q { project(lease: "l") { ... on Project { songs { id } } } }"#),
        ["Q: `Project.songs` はまだ実装していない（pending.txt にある）"]
    );
    assert_eq!(
        of("fragment F on Settings { usgae } query Typo { privacy { ...F } }"),
        ["Typo: type `Settings` does not have a field `usgae`"]
    );
}
