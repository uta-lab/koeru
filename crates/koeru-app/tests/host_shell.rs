//! OS の側で起こす操作（`host_shell`）が、画面と同じ IPC で届き、断りが変わらない。
//!
//! ファイルマネージャを開く手前で断られる場合だけを見る。 開けた場合は本物の窓が出る。

// `Studio::open` は MFA のモデルを読むので、`tests/project_lifecycle.rs` と同じ理由で外す。
#![cfg(all(target_os = "macos", not(koeru_force_unsupported_backend)))]

mod support;

use koeru_app_lib::Studio;
use koeru_app_lib::commands::AppState;
use koeru_core::db::Ledger;
use koeru_core::project::Method;
use koeru_core::release::{NewRelease, Validation};
use serde_json::{Value, json};
use tauri::Manager as _;

const OPEN: &str = "mutation Open($id: ProjectId!) {
  openProject(input: { project: $id }) { outcome { __typename } }
}";

/// 断りのうち、画面が読む欄。
fn refused(answer: Result<Value, Value>) -> [String; 4] {
    let e = answer.expect_err("断られること");
    ["code", "class", "action", "message"].map(|k| e[k].as_str().unwrap_or_default().to_owned())
}

#[test]
fn 見せられないときの断りが_画面まで届く() {
    let root = std::env::temp_dir().join(format!("koeru-host-shell-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let library = root.join("library");
    let mut studio = Studio::open(library.clone()).expect("ライブラリを開ける");
    let id = studio.create_project("秘密の名前").expect("作れる");

    let (app, window) = support::app(&root, &json!({ "h-open": OPEN }));
    app.manage(AppState::new(studio));
    let release = |seq: &str| {
        refused(support::invoke(
            &window,
            "reveal_release",
            json!({ "release": seq }),
        ))
    };

    let no_project = [
        "app.no_project",
        "rejected",
        "meet_condition",
        "プロジェクトを開いていない",
    ];
    assert_eq!(release("1"), no_project);
    assert_eq!(
        refused(support::invoke(&window, "reveal_project", json!({}))),
        no_project
    );

    let opened = support::execute(&window, "h-open", json!({ "id": id.to_string() }))
        .expect("運び口が応答を返すこと");
    assert_eq!(
        opened["data"]["openProject"]["outcome"]["__typename"], "ProjectOpened",
        "{opened}"
    );
    let unknown = [
        "package.unknown_release",
        "conflict",
        "refresh",
        "その書き出しの記録が無い",
    ];
    assert_eq!(release("1"), unknown);

    let mut ledger =
        Ledger::open(library.join(id.to_string()).join("project.db")).expect("台帳を開ける");
    let distribution = ledger.distributions().expect("読める")[0].id;
    let recorded = ledger
        .record_release(
            &NewRelease {
                distribution,
                version: "v1".into(),
                method: Method::Single,
                alias_count: 1,
                validation: Validation::Passed,
                oto_hash: String::new(),
                terms_hash: String::new(),
                released_at: "2026-08-30T12:00:00Z".into(),
            },
            "zip",
        )
        .expect("記録できる");
    drop(ledger);
    assert_eq!(
        release(&recorded.seq.to_string()),
        [
            "package.archive_missing",
            "rejected",
            "meet_condition",
            "その配り物が見つからない",
        ]
    );
    // 読めない識別子は、ある記録のどれにも当てない。
    for seq in ["", "../../秘密の名前"] {
        assert_eq!(release(seq), unknown);
    }
    let _ = std::fs::remove_dir_all(&root);
}
