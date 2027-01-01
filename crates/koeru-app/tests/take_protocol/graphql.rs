//! 録音の意図を、画面と同じ IPC から本物の排出スレッドと台帳へ当てる（`DEC-NWRM7M`）。
//!
//! 答えを契約の枝へ分けるところは `koeru-graphql` の試験が見る。 ここは、`Studio` を通った
//! あとに台帳とファイルに何が残るかを見る。

use std::path::PathBuf;
use std::time::{Duration, Instant};

use koeru_app_lib::Studio;
use koeru_app_lib::commands::AppState;
use koeru_app_lib::pump::PREROLL_MS;
use koeru_audio::DeviceId;
use koeru_core::db::Ledger;
use koeru_runtime::OperationId;
use koeru_runtime::audio::InputLeaseId;
use serde_json::{Value, json};
use tauri::test::MockRuntime;
use tauri::{App, Manager as _, WebviewWindow};

use super::Mic;
use crate::support;

fn operations() -> Value {
    let mutation = |name: &str, field: &str, receipt: &str, ok: &str| {
        format!(
            "mutation M($input: {name}Input!) {{ r: {field}(input: $input) {{ {receipt}
              outcome {{ __typename {ok} ... on Problem {{ code commit }} }} }} }}"
        )
    };
    let receipt = "receipt { commit revision replayed }";
    json!({
        "start": mutation("StartTake", "startTake", "",
            "... on TakeStarted { capture { id row } }"),
        "finish": mutation("FinishTake", "finishTake", receipt,
            "... on TakeCommitted { take { id row generation validity } }"),
        "adopt": mutation("AdoptTake", "adoptTake", receipt,
            "... on TakeAdopted { row { adoptedTake } }"),
        "tempo": mutation("SetGuideTempo", "setGuideTempo", receipt,
            "... on GuideTempoSet { tempo { bpm } }"),
        "envelope": "subscription Envelope($input: InputLeaseId!) {
            inputEnvelope(input: $input) {
              __typename
              ... on InputEnvelopeFrame { position steps { low high } dropped }
              ... on Problem { code commit }
            }
          }",
        "playback": "subscription Playback($playback: PlaybackId!) {
            playbackEvents(playback: $playback) {
              __typename
              ... on PlaybackEnded { reason }
            }
          }",
        "changes": "subscription Changes($lease: ProjectLease!) {
            projectEvents(lease: $lease) { __typename ... on ProjectChanged { revision } }
          }",
        "queue": "subscription Queue($lease: ProjectLease!) {
            jobQueue(lease: $lease) { __typename ... on JobQueueCounts { pending running } }
          }",
    })
}

pub(super) struct Desk {
    root: PathBuf,
    pub(super) app: App<MockRuntime>,
    pub(super) window: WebviewWindow<MockRuntime>,
    mic: Mic,
    pub(super) lease: String,
    pub(super) input: InputLeaseId,
    row: String,
}

pub(super) fn desk(tag: &str) -> Desk {
    let root =
        std::env::temp_dir().join(format!("koeru-take-graphql-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let mut studio = Studio::open(root.join("library")).expect("ライブラリを開けること");
    let id = studio.create_project("収録の試験").expect("作れること");
    let (app, window) = support::app(&root, &operations());
    app.manage(AppState::new(studio));
    let state = app.state::<AppState>();
    state.open_project(id).expect("開けること");
    let runtime = state.project_runtime().expect("開いていること");
    let mut studio = state.test_lock_studio();
    let row = studio.rows_with_takes().expect("行を引けること")[0]
        .row_id
        .clone();
    let mic = Mic::start(
        studio
            .test_open_input(&DeviceId::new("試験のマイク"))
            .expect("入力を開けること"),
    );
    let deadline = Instant::now() + Duration::from_secs(30);
    while studio.preroll_ms() < PREROLL_MS {
        assert!(Instant::now() < deadline, "プリロールが溜まらない");
        std::thread::sleep(Duration::from_millis(1));
    }
    let input = studio.test_input_id().expect("開いていること");
    state.follow_stream(&studio);
    drop(studio);
    Desk {
        root,
        app,
        window,
        mic,
        lease: runtime.lease().to_string(),
        input,
        row,
    }
}

impl Desk {
    pub(super) fn send(&self, operation: &str, mut input: Value) -> Value {
        input["lease"] = json!(self.lease);
        if operation != "start" && input.get("operationId").is_none() {
            input["operationId"] = json!(OperationId::generate().as_str());
        }
        let response = support::execute(&self.window, operation, json!({ "input": input }))
            .expect("応答が返ること");
        assert_eq!(response.get("errors"), None, "{response}");
        response["data"]["r"].clone()
    }

    pub(super) fn start(&self) -> String {
        let started = self.send(
            "start",
            json!({ "input": self.input.to_string(), "row": self.row }),
        );
        let capture = &started["outcome"]["capture"];
        assert_eq!(capture["row"], self.row, "{started}");
        capture["id"].as_str().expect("識別子").to_owned()
    }

    fn take(&self) -> String {
        let done = self.send("finish", json!({ "capture": self.start() }));
        let take = &done["outcome"]["take"]["id"];
        take.as_str().expect("確定すること").to_owned()
    }

    pub(super) fn ledger<T>(&self, run: impl FnOnce(&mut Ledger) -> T) -> T {
        let state = self.app.state::<AppState>();
        let runtime = state.project_runtime().expect("開いていること");
        run(&mut runtime.writer(runtime.lease()).expect("書き手を取れること"))
    }

    pub(super) fn revision(&self) -> String {
        self.ledger(|l| l.revision().expect("読めること").to_string())
    }
}

impl Drop for Desk {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

#[test]
fn 画面から録って確定し_送り直しでテイクは増えない() {
    let d = desk("finish");
    let capture = d.start();
    let request = json!({
        "capture": capture, "operationId": OperationId::generate().as_str(),
    });
    let done = d.send("finish", request.clone());
    let take = &done["outcome"]["take"];
    assert_eq!(take["row"], d.row, "{done}");
    assert_eq!(take["generation"], 1);
    assert_eq!(take["validity"], "VALID");
    // 受領証の版は、解析まで書いたあとのもの。 続けて送る意図の `baseRevision` に使える。
    assert_eq!(done["receipt"]["revision"], d.revision());

    let again = d.send("finish", request);
    assert_eq!(again["receipt"]["replayed"], true);
    assert_eq!(again["outcome"], done["outcome"]);
    let row = d.row.clone();
    let takes = d.ledger(|l| l.takes_of(&row).expect("読めること"));
    assert_eq!(takes.len(), 1);
}

#[test]
fn 取りこぼしたテイクは_無効と返る() {
    let d = desk("dropout");
    let capture = d.start();
    d.mic.source.drop_out();
    let done = d.send("finish", json!({ "capture": capture }));
    assert_eq!(
        done["outcome"]["take"]["validity"], "INVALIDATED_BY_DROPOUT",
        "{done}"
    );
}

#[test]
fn 開き直す前の入力と_無い枠では_始めない() {
    let d = desk("input");
    let old = d.input.to_string();
    let missing = json!({ "input": old, "subbank": "9999" });
    assert_eq!(
        d.send("start", missing)["outcome"]["__typename"],
        "ReferenceNotFound"
    );
    let other = InputLeaseId::generate().to_string();
    let ended = d.send("start", json!({ "input": other }));
    assert_eq!(ended["outcome"]["__typename"], "InputLeaseEnded", "{ended}");
    assert!(d.ledger(|l| l.intents().expect("読めること").is_empty()));
}

#[test]
fn 採用を戻すと_書き出し済みの印も同じ版で下りる() {
    let d = desk("adopt");
    let first = d.take();
    d.take();
    d.ledger(|l| {
        let mut state = l.review_state().expect("読めること");
        state.exported = true;
        l.put_review_state(&state).expect("書けること");
    });
    let adopted = d.send(
        "adopt",
        json!({ "baseRevision": d.revision(), "row": d.row, "take": first }),
    );
    assert_eq!(
        adopted["outcome"]["row"]["adoptedTake"],
        json!(first),
        "{adopted}"
    );
    assert_eq!(adopted["receipt"]["revision"], d.revision());
    assert!(!d.ledger(|l| l.review_state().expect("読めること").exported));
}

#[test]
fn テンポを変えると収録セッションを始め直し_録っている途中は断る() {
    let d = desk("tempo");
    let session = || {
        let state = d.app.state::<AppState>();
        let id = state.test_lock_studio().test_session_id();
        id.expect("読めること")
    };
    let before = session();
    let set = |bpm: i32| d.send("tempo", json!({ "bpm": bpm }));
    assert_eq!(set(90)["outcome"]["tempo"]["bpm"], 90);
    let after = session();
    assert_ne!(after, before);
    d.start();
    let refused = set(120);
    assert_eq!(
        refused["outcome"]["code"], "recording.guide_tempo_while_recording",
        "{refused}"
    );
    assert_eq!(session(), after);
}
