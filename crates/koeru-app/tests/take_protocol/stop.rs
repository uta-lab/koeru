//! 画面が名前を持たない音を、録音に触らずに止める（`DEC-7E2BE7`、`REQ-E923SW`）。

use koeru_app_lib::commands::AppState;
use serde_json::{Value, json};
use tauri::Manager as _;

use super::graphql::{Desk, desk, desk_of};
use crate::support;

pub(super) const STOP: &str = "mutation Stop($playback: PlaybackId) {
  r: stopPlayback(input: { playback: $playback }) {
    outcome {
      __typename
      ... on PlaybackStopped { playback }
      ... on PlaybackAlreadyEnded { playback }
      ... on NothingPlaying { lastPlayback }
    }
  }
}";

pub(super) const PLAY: &str = "mutation Play($lease: ProjectLease!, $take: TakeId!) {
  r: playTake(input: { lease: $lease, take: $take }) {
    outcome { __typename ... on PlaybackStarted { playback } ... on Problem { code } }
  }
}";

pub(super) const SING: &str = "mutation Sing($lease: ProjectLease!, $song: SongId!) {
  r: singSong(input: { lease: $lease, song: $song }) {
    outcome {
      __typename
      ... on SongPlaybackStarted { playback durationMs }
      ... on Problem { code message }
    }
  }
}";

/// 試験のあいだに鳴り終わらない長さ。
const LONG_MS: f64 = 600_000.0;

fn outcome(d: &Desk, operation: &str, variables: Value) -> Value {
    let response = support::execute(&d.window, operation, variables).expect("応答が返ること");
    assert_eq!(response.get("errors"), None, "{response}");
    response["data"]["r"]["outcome"].clone()
}

fn nothing() -> Value {
    json!({ "__typename": "NothingPlaying", "lastPlayback": null })
}

/// 多音階では、録り始めに Rust が基準音を鳴らす（`REQ-RBX08S`）。 `startTake` の答えに名前は無い。
#[test]
fn 収録の始めの基準音だけが止まり_録音は続いてテイクが残る() {
    let d = desk_of("stop-tone", |studio| {
        studio
            .create_project_with("多音階の試験", "sequential", &[55, 62])
            .expect("作れること")
    });
    d.app
        .state::<AppState>()
        .test_lock_studio()
        .test_silence_output(LONG_MS);
    let first = d.take();
    let played = outcome(&d, "play", json!({ "lease": d.lease, "take": first }));
    let named = &played["playback"];
    assert!(named.is_string(), "{played}");

    let capture = d.start();
    // 基準音は、前に鳴らしたものと差し替わっている。 前の名前を指しても、基準音は止めない。
    assert_eq!(
        outcome(&d, "stop", json!({ "playback": named })),
        json!({ "__typename": "PlaybackAlreadyEnded", "playback": named })
    );
    let stopped = outcome(&d, "stop", json!({}));
    assert_eq!(stopped["__typename"], "PlaybackStopped", "{stopped}");
    assert_ne!(&stopped["playback"], named);
    assert_eq!(outcome(&d, "stop", json!({})), nothing());

    let done = d.send("finish", json!({ "capture": capture }));
    assert_eq!(done["outcome"]["take"]["validity"], "VALID", "{done}");
    let takes = d.ledger(|l| l.takes_of(&d.row).expect("読めること"));
    assert_eq!(takes.len(), 2);
    let state = d.app.state::<AppState>();
    let runtime = state.project_runtime().expect("開いていること");
    for take in takes {
        let wav = runtime.dir().root().join(&take.rel_path);
        let read = koeru_audio::wav::read(&wav).expect("読めること");
        assert!(!read.samples.is_empty());
    }
}

#[test]
fn 鳴り終わったあとは_止めたと言わず_最後に鳴らしたものの名前を返す() {
    let d = desk("stop-ended");
    let take = d.take();
    d.app
        .state::<AppState>()
        .test_lock_studio()
        .test_silence_output(20.0);
    let played = outcome(&d, "play", json!({ "lease": d.lease, "take": take }));
    assert_eq!(played["__typename"], "PlaybackStarted", "{played}");
    std::thread::sleep(std::time::Duration::from_millis(60));

    assert_eq!(
        outcome(&d, "stop", json!({})),
        json!({ "__typename": "NothingPlaying", "lastPlayback": played["playback"] })
    );
    assert_eq!(outcome(&d, "stop", json!({})), nothing());
}

/// 画面を読み込み直すと、曲の名前は失われる。 Rust の側では鳴り続けている。
///
/// 出力は本物を開く。 曲は継ぎ足しながら鳴らすので、長さだけを決めて代わりにはできない。
#[test]
fn 名前を失った曲も止まる() {
    let d = desk("stop-song");
    let state = d.app.state::<AppState>();
    let song = {
        let mut studio = state.test_lock_studio();
        let rows = studio.rows_with_takes().expect("読めること");
        for row in rows {
            studio
                .seed_material_for_test(&row.row_id)
                .expect("素材を置けること");
        }
        d.ledger(|l| l.songs_in_bank().expect("読めること")[0].0.clone())
    };
    let sung = outcome(&d, "sing", json!({ "lease": d.lease, "song": song }));
    assert_eq!(sung["__typename"], "SongPlaybackStarted", "{sung}");

    let stopped = outcome(&d, "stop", json!({}));
    assert_eq!(
        stopped,
        json!({ "__typename": "PlaybackStopped", "playback": sung["playback"] })
    );
    assert_eq!(outcome(&d, "stop", json!({})), nothing());
}
