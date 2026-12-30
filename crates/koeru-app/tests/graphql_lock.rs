//! 画面の読みが、収録の状態（`Studio`）のロックを待たない（`DEC-J1GMM7`）。
//!
//! テイクの確定は `Studio` のロックを数秒握る。 そのあいだに曲の一覧を、画面と同じ
//! IPC から読む。
//!
//! `Studio::open` は MFA のモデルを読むので、`tests/project_lifecycle.rs` と同じ理由で
//! 書いていない OS 向けの組み立てからは外す。

#![cfg(all(target_os = "macos", not(koeru_force_unsupported_backend)))]
#![cfg(feature = "test-hooks")]

mod support;

use std::sync::mpsc;
use std::time::Duration;

use koeru_app_lib::Studio;
use koeru_app_lib::commands::AppState;
use serde_json::json;
use tauri::Manager as _;

/// ロックに依存した読みを、固まったと見なすまで待つ時間。 読みそのものは数十ミリ秒。
const PATIENCE: Duration = Duration::from_secs(20);

const SONGS: &str = "query Songs($lease: ProjectLease!) {
  project(lease: $lease) {
    __typename
    ... on Project { repertoire { songs { id title inBank } } }
  }
}";

#[test]
fn 曲の一覧は_studio_のロックを握ったままでも読める() {
    let root = std::env::temp_dir().join(format!("koeru-graphql-lock-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let mut studio = Studio::open(root.join("library")).expect("ライブラリを開ける");
    let id = studio.create_project("試験").expect("作れる");

    let (app, window) = support::app(&root, &json!({ "h-songs": SONGS }));
    app.manage(AppState::new(studio));
    let state = app.state::<AppState>();
    state.open_project(id).expect("開ける");
    let lease = state
        .project_runtime()
        .expect("開いている")
        .lease()
        .to_string();

    let mut held = state.test_lock_studio();
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(support::execute(
            &window,
            "h-songs",
            json!({ "lease": lease }),
        ));
    });
    // ここで固まらせない。 読みがロックを待っていれば、時間切れで落ちる。
    let response = rx
        .recv_timeout(PATIENCE)
        .expect("Studio のロックを握っているあいだに、曲の一覧が返ること")
        .expect("運び口が応答を返すこと");

    // ロックを握ったまま、同じ台帳の中身と突き合わせる。
    let want: Vec<_> = held
        .all_songs()
        .expect("読める")
        .into_iter()
        .map(|(id, song, _)| (json!(id), json!(song.title)))
        .collect();
    drop(held);
    assert!(!want.is_empty(), "同梱の曲があること");
    let project = &response["data"]["project"];
    assert_eq!(project["__typename"], "Project", "{response}");
    let got: Vec<_> = project["repertoire"]["songs"]
        .as_array()
        .expect("配列であること")
        .iter()
        .map(|s| (s["id"].clone(), s["title"].clone()))
        .collect();
    assert_eq!(got, want);
    let _ = std::fs::remove_dir_all(&root);
}
