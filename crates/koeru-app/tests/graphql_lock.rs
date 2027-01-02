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

const SONG_FACET: &str = "query SongFacet($lease: ProjectLease!) {
  application { bundledModelNotice }
  project(lease: $lease) {
    ... on Project {
      method
      repertoire {
        bank { singability coverage { missingRows } plan { rows { id prompt } covers } }
        songs { notes(window: { offset: 0, limit: 1 }) { items { id } } }
        previewLatency { case count }
      }
    }
  }
}";

/// 曲の状態と計画、待ち時間の実測も、`Studio` を通らない。
#[test]
fn 曲の状態と計画は_studio_のロックを握ったままでも読める() {
    let root = std::env::temp_dir().join(format!("koeru-graphql-lock-song-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let mut studio = Studio::open(root.join("library")).expect("ライブラリを開ける");
    let id = studio.create_project("試験").expect("作れる");
    let (app, window) = support::app(&root, &json!({ "h-facet": SONG_FACET }));
    app.manage(AppState::new(studio));
    let state = app.state::<AppState>();
    state.open_project(id).expect("開ける");
    let lease = state
        .project_runtime()
        .expect("開いている")
        .lease()
        .to_string();

    let held = state.test_lock_studio();
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(support::execute(
            &window,
            "h-facet",
            json!({ "lease": lease }),
        ));
    });
    let response = rx
        .recv_timeout(PATIENCE)
        .expect("Studio のロックを握っているあいだに返ること")
        .expect("運び口が応答を返すこと");
    drop(held);

    assert!(response.get("errors").is_none(), "{response}");
    let bank = &response["data"]["project"]["repertoire"]["bank"];
    assert!(!bank.as_array().expect("配列であること").is_empty());
    let _ = std::fs::remove_dir_all(&root);
}

const AUDIO: &str = "query Audio {
  audio {
    __typename
    ... on AudioEnvironment { inputDevices { id name } outputRoute }
  }
}";

/// `Studio::devices` と `Studio::output_kind` と同じものが、ロックを握ったままでも返る。
#[test]
fn 音声の環境は_studio_のロックを握ったままでも読める() {
    let root = std::env::temp_dir().join(format!("koeru-graphql-audio-env-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let studio = Studio::open(root.join("library")).expect("ライブラリを開ける");
    let (app, window) = support::app(&root, &json!({ "h-audio": AUDIO }));
    app.manage(AppState::new(studio));
    let state = app.state::<AppState>();

    let held = state.test_lock_studio();
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(support::execute(
            &window,
            "h-audio",
            serde_json::Value::Null,
        ));
    });
    let response = rx
        .recv_timeout(PATIENCE)
        .expect("Studio のロックを握っているあいだに返ること")
        .expect("運び口が応答を返すこと");
    drop(held);

    let audio = &response["data"]["audio"];
    assert_eq!(audio["__typename"], "AudioEnvironment", "{response}");
    let want: Vec<_> = Studio::devices()
        .expect("挙げられる")
        .into_iter()
        .map(|d| json!({ "id": d.id.as_str(), "name": d.name.expose() }))
        .collect();
    assert_eq!(audio["inputDevices"], json!(want));
    assert_eq!(
        audio["outputRoute"],
        Studio::output_kind().as_str().to_uppercase()
    );
    let _ = std::fs::remove_dir_all(&root);
}

const ARM: &str = "mutation Arm($lease: ProjectLease!, $id: OperationId!) {
  armInput(input: { lease: $lease, operationId: $id, device: \"koeru-no-such-device\" }) {
    receipt { commit }
    outcome { __typename ... on Problem { code } }
  }
}";

const PLAY: &str = "mutation Play($lease: ProjectLease!) {
  playTake(input: { lease: $lease, take: \"999999\" }) {
    outcome { __typename ... on Problem { code } }
  }
}";

#[test]
fn 音声の操作の断りは_旧コマンドと同じ_code_になる() {
    let root = std::env::temp_dir().join(format!("koeru-graphql-audio-op-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let mut studio = Studio::open(root.join("library")).expect("ライブラリを開ける");
    let id = studio.create_project("試験").expect("作れる");
    let (app, window) = support::app(&root, &json!({ "h-arm": ARM, "h-play": PLAY }));
    app.manage(AppState::new(studio));
    let state = app.state::<AppState>();
    state.open_project(id).expect("開ける");
    let lease = state
        .project_runtime()
        .expect("開いている")
        .lease()
        .to_string();

    let (arm_code, play_code) = {
        let mut held = state.test_lock_studio();
        let arm = held
            .arm_device(&koeru_audio::DeviceId::new(
                "koeru-no-such-device".to_owned(),
            ))
            .expect_err("無いデバイスは開けない");
        let play = held.play_take(999_999).expect_err("無いテイクは鳴らせない");
        (arm.code, play.code)
    };

    let played = support::execute(&window, "h-play", json!({ "lease": lease }))
        .expect("運び口が応答を返すこと");
    let outcome = &played["data"]["playTake"]["outcome"];
    assert_eq!(outcome["__typename"], "ReferenceNotFound", "{played}");
    assert_eq!(outcome["code"], play_code);

    let armed = support::execute(
        &window,
        "h-arm",
        json!({ "lease": lease, "id": "5f0c9a52-7b0e-4d0a-9f0e-2d6a5b1c3e4f" }),
    )
    .expect("運び口が応答を返すこと");
    let payload = &armed["data"]["armInput"];
    assert_eq!(payload["receipt"]["commit"], "NOT_COMMITTED", "{armed}");
    assert_eq!(
        payload["outcome"]["__typename"], "DeviceUnavailable",
        "{armed}"
    );
    assert_eq!(payload["outcome"]["code"], arm_code, "{armed}");
    let _ = std::fs::remove_dir_all(&root);
}

/// GraphQL の音声の操作は、終わりにロックの外の持ち手を揃え直す。
///
/// `probeInput` は入力が無音だとストリームを落とす。 揃えないと、前のストリームの包絡と
/// 見張りを読み続ける。 `probeInput` は実機の入力が無いとそこまで届かないので、同じ
/// 出入り口を通る `playTake` で見る。
#[test]
fn 音声の操作のあとは_見張りの持ち手が揃っている() {
    let root =
        std::env::temp_dir().join(format!("koeru-graphql-audio-follow-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let mut studio = Studio::open(root.join("library")).expect("ライブラリを開ける");
    let id = studio.create_project("試験").expect("作れる");
    let (app, window) = support::app(&root, &json!({ "h-play": PLAY }));
    app.manage(AppState::new(studio));
    let state = app.state::<AppState>();
    state.open_project(id).expect("開ける");
    let lease = state
        .project_runtime()
        .expect("開いている")
        .lease()
        .to_string();
    {
        let mut held = state.test_lock_studio();
        held.test_select_device(&koeru_audio::DeviceId::new(
            "koeru-no-such-device".to_owned(),
        ))
        .expect("選べる");
        held.test_set_device_alive(true);
    }

    support::execute(&window, "h-play", json!({ "lease": lease })).expect("運び口が応答を返すこと");

    let mut seen = None;
    state.check_device_list(&mut seen).expect("確かめられる");
    assert!(seen.is_some(), "見張りの持ち手がロックの外へ出ていない");
    let _ = std::fs::remove_dir_all(&root);
}

/// `armInput` は開くのに失敗しても、前の入力を手放している。 持ち手も手放す。
///
/// 残すと、見張りが選んでいないデバイスを確かめ続ける。
#[test]
fn 開けなかったら_前の見張りの持ち手を手放す() {
    let root = std::env::temp_dir().join(format!(
        "koeru-graphql-audio-release-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&root);
    let mut studio = Studio::open(root.join("library")).expect("ライブラリを開ける");
    let id = studio.create_project("試験").expect("作れる");
    let (app, window) = support::app(&root, &json!({ "h-arm": ARM }));
    app.manage(AppState::new(studio));
    let state = app.state::<AppState>();
    state.open_project(id).expect("開ける");
    let lease = state
        .project_runtime()
        .expect("開いている")
        .lease()
        .to_string();
    {
        let mut held = state.test_lock_studio();
        held.test_select_device(&koeru_audio::DeviceId::new(
            "koeru-no-such-device".to_owned(),
        ))
        .expect("選べる");
        state.follow_stream(&held);
    }

    let armed = support::execute(
        &window,
        "h-arm",
        json!({ "lease": lease, "id": "5f0c9a52-7b0e-4d0a-9f0e-2d6a5b1c3e4f" }),
    )
    .expect("運び口が応答を返すこと");
    assert_eq!(
        armed["data"]["armInput"]["receipt"]["commit"], "NOT_COMMITTED",
        "{armed}"
    );

    let mut seen = None;
    state.check_device_list(&mut seen).expect("確かめられる");
    assert!(seen.is_none(), "前の見張りの持ち手が残っている");
    let _ = std::fs::remove_dir_all(&root);
}

const RECORDING: &str = "query Recording($lease: ProjectLease!) {
  project(lease: $lease) {
    ... on Project { recording { chosenDevice input { id } activeCapture { row } } }
  }
}";

/// `Studio::chosen_device` が答える3つは、`recording` の3つの欄で読める。
///
/// 開いた入力が引けるところは実機が要るので、`koeru-graphql` の試験が差し替えた host で見る。
#[test]
fn 選んだマイクと収録中かは_旧コマンドと同じに読める() {
    let root =
        std::env::temp_dir().join(format!("koeru-graphql-audio-input-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let mut studio = Studio::open(root.join("library")).expect("ライブラリを開ける");
    let id = studio.create_project("試験").expect("作れる");
    let (app, window) = support::app(&root, &json!({ "h-recording": RECORDING }));
    app.manage(AppState::new(studio));
    let state = app.state::<AppState>();
    state.open_project(id).expect("開ける");
    let lease = state
        .project_runtime()
        .expect("開いている")
        .lease()
        .to_string();
    let read = || {
        let response = support::execute(&window, "h-recording", json!({ "lease": lease }))
            .expect("運び口が応答を返すこと");
        response["data"]["project"]["recording"].clone()
    };

    let old = state.test_lock_studio().chosen_device().expect("読める");
    assert_eq!(old, (None, false, false));
    assert_eq!(
        read(),
        json!({ "chosenDevice": null, "input": null, "activeCapture": null })
    );

    let row = {
        let mut held = state.test_lock_studio();
        // 選択はあるがストリームが無い。 抜けたマイクがこの形になる。 識別子は、下の予定が
        // 台帳に残す区間のものに合わせる——開くと、同じ識別子の区間が残る。
        held.test_select_device(&koeru_audio::DeviceId::new("test".to_owned()))
            .expect("選べる");
        let row = held
            .progress()
            .expect("読める")
            .next_row
            .expect("次の行がある")
            .0;
        held.test_begin_capture(&row).expect("収録を始められる");
        let (chosen, armed, recording) = held.chosen_device().expect("読める");
        assert_eq!(chosen.as_deref(), Some("test"));
        assert!(!armed && recording);
        row
    };
    let now = read();
    assert_eq!(now["chosenDevice"], json!("test"), "{now}");
    assert_eq!(now["input"], json!(null), "{now}");
    assert_eq!(now["activeCapture"]["row"], json!(row), "{now}");
    let _ = std::fs::remove_dir_all(&root);
}
