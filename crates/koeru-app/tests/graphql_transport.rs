//! GraphQL の運び口が、IPC から契約の実行まで届く（`DEC-NWRM7M`）。
//!
//! resolver の中身は `koeru-graphql` の `tests/execute.rs` が見る。 ここが見るのは、
//! 要求と応答が運び口を通っても形を変えないことだけ。

// Windows では走らせない。 Tauri のランタイムへのリンクが、読み込みの時点で解決できない
// （`tests/bindings.rs` と同じ）。
#![cfg(not(windows))]

#[path = "support/stream.rs"]
mod stream;
mod support;

use std::time::Duration;

use serde_json::{Value, json};

fn operations() -> Value {
    json!({
        "h-privacy": "query Privacy { privacy { usage } }",
        "h-choose": "mutation Choose($id: OperationId!) {
            choosePrivacyConsent(input: { operationId: $id, subject: USAGE, granted: true }) {
                outcome { __typename }
            }
        }",
    })
}

fn dir(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("koeru-transport-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("作れること");
    dir
}

#[test]
fn 画面から送った選択が保存され_次の読みに出る() {
    let dir = dir("roundtrip");
    let (_app, window) = support::app(&dir, &operations());
    assert_eq!(
        support::execute(&window, "h-privacy", Value::Null),
        Ok(json!({ "data": { "privacy": { "usage": "NOT_ASKED" } } }))
    );
    assert_eq!(
        support::execute(
            &window,
            "h-choose",
            json!({ "id": "5f0c9a52-7b0e-4d0a-9f0e-2d6a5b1c3e4f" })
        ),
        Ok(json!({
            "data": {
                "choosePrivacyConsent": { "outcome": { "__typename": "PrivacyConsentChosen" } }
            }
        }))
    );
    assert_eq!(
        support::execute(&window, "h-privacy", Value::Null),
        Ok(json!({ "data": { "privacy": { "usage": "GRANTED" } } }))
    );
    assert!(dir.join("privacy.json").is_file());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn 一覧に無いものは_文書を送っても実行しない() {
    let dir = dir("unknown");
    let (_app, window) = support::app(&dir, &operations());
    let response = support::execute(&window, "query Q { privacy { usage } }", Value::Null)
        .expect("応答の中で断ること");
    assert_eq!(response["data"], Value::Null);
    assert_eq!(
        response["errors"][0]["extensions"]["code"],
        "graphql.unknown_operation"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// 購読の口でも一覧だけを通す。 断りは1件目の応答で届き、そのまま閉じる。
#[test]
fn 購読できないものは_理由を1件流して閉じる() {
    let dir = dir("subscribe");
    let (_app, window) = support::app(&dir, &operations());
    for (operation, code) in [
        (
            "subscription S { playbackEvents(playback: \"x\") { __typename } }",
            "graphql.unknown_operation",
        ),
        ("h-privacy", "graphql.not_a_subscription"),
    ] {
        let mut watching =
            stream::subscribe(&window, operation, Value::Null).expect("始められること");
        let refused = watching.next();
        assert_eq!(refused["type"], "next", "{refused}");
        assert_eq!(
            refused["payload"]["errors"][0]["extensions"]["code"], code,
            "{refused}"
        );
        assert_eq!(watching.next(), json!({ "type": "complete" }));
        // 終わったものをやめても、断られない。
        watching.unsubscribe();
        assert!(watching.is_quiet(Duration::from_millis(50)));
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn 埋め込んだ一覧を読める() {
    koeru_app_lib::graphql::operations().expect("一覧を読めること");
}
