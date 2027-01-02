//! 録っているあいだの購読（`DEC-RM0QCP`）。 見るのをやめても、遅れても、録音は変わらない。

use std::time::Duration;

use koeru_app_lib::commands::AppState;
use koeru_audio::DeviceId;
use serde_json::{Value, json};
use tauri::Manager as _;

use super::Mic;
use super::graphql::{Desk, desk};
use crate::stream::{Watching, subscribe};

fn envelope(d: &Desk, input: &str) -> Result<Watching, Value> {
    subscribe(&d.window, "envelope", json!({ "input": input }))
}

fn event(message: &Value) -> &Value {
    assert_eq!(message["type"], "next", "{message}");
    assert_eq!(message["payload"].get("errors"), None, "{message}");
    &message["payload"]["data"]["inputEnvelope"]
}

fn number(frame: &Value, field: &str) -> u64 {
    frame[field].as_u64().expect("数であること")
}

/// 貸与の終わりまで読み、閉じることを見る。
fn read_to_end(watching: &mut Watching) {
    loop {
        let message = watching.next();
        if event(&message)["__typename"] == "InputLeaseEnded" {
            break;
        }
    }
    assert_eq!(watching.next(), json!({ "type": "complete" }));
}

/// テイクの確定は `Studio` のロックを数秒握る。 そのあいだも波形を止めない。
#[test]
fn 包絡は_studio_のロックの外から流れ_遅れた画面には最新だけが届く() {
    let d = desk("observe-lock");
    let state = d.app.state::<AppState>();
    let held = state.test_lock_studio();
    let mut watching = envelope(&d, &d.input.to_string()).expect("始められること");
    let first = watching.next();
    assert_eq!(event(&first)["__typename"], "InputEnvelopeFrame");
    assert!(!event(&first)["steps"].as_array().expect("配列").is_empty());

    // 受け取ったと言わずにいると、4件で止まる。
    let mut last = 0;
    for _ in 0..4 {
        let message = watching.read();
        let position = number(event(&message), "position");
        assert!(position > last, "位置が進むこと");
        last = position;
    }
    // 飛ばす1枚と、そのあとの1枚が出たことを、遅れない画面で見る。 時間で待つと、音を流す側か
    // 排出が進まないあいだは1枚も飛ばない。 **踏んだ。**
    let mut live = envelope(&d, &d.input.to_string()).expect("始められること");
    let mut passed = 0;
    while passed < 2 {
        let position = number(event(&live.next()), "position");
        passed += usize::from(position > last);
    }
    assert!(watching.is_quiet(Duration::from_millis(500)));
    watching.ack();
    let caught_up = watching.next();
    let frame = event(&caught_up);
    assert!(number(frame, "dropped") > 0, "{}", frame["dropped"]);
    assert!(number(frame, "position") > last);
    drop(held);
}

#[test]
fn 録っている途中で見るのをやめても_遅れても_テイクは有効に確定する() {
    let d = desk("observe-take");
    let input = d.input.to_string();
    let capture = d.start();
    // 1件も受け取ったと言わない画面。
    let stuck = envelope(&d, &input).expect("始められること");
    // 同時に続けられる数（64）より多く付け外しする。 外したものが残れば、途中で断られる。
    for n in 0..100 {
        let mut watching = envelope(&d, &input).expect("外したぶんは空いていること");
        if n % 10 == 0 {
            watching.next();
        }
        watching.unsubscribe();
    }
    let done = d.send("finish", json!({ "capture": capture }));
    assert_eq!(done["outcome"]["take"]["validity"], "VALID", "{done}");
    stuck.unsubscribe();
}

/// 保存先が埋まったことにする・戻す。
fn fill(d: &Desk, full: bool) {
    let state = d.app.state::<AppState>();
    state.test_lock_studio().test_fill_disk(full);
}

/// 波形でないものが届くまで読む。
fn problem(watching: &mut Watching) -> Value {
    (0..100)
        .map(|_| event(&watching.next()).clone())
        .find(|e| e["__typename"] != "InputEnvelopeFrame")
        .expect("失敗が届くこと")
}

/// 空き容量が尽きたことを、歌い終えてから知ると録り直しになる。
#[test]
fn 録っている途中で書けなくなると_止める前に画面へ届き_止めても同じ失敗が返る() {
    let d = desk("observe-full");
    let capture = d.start();
    let mut watching = envelope(&d, &d.input.to_string()).expect("始められること");
    watching.next();
    fill(&d, true);
    let want = json!({
        "__typename": "StorageProblem", "code": "wav.io_failed", "commit": "NOT_COMMITTED",
    });
    assert_eq!(problem(&mut watching), want);
    assert_eq!(
        event(&watching.next())["__typename"],
        "InputEnvelopeFrame",
        "入力は開いたままなので、流れは続く"
    );

    let done = d.send("finish", json!({ "capture": capture }));
    assert_eq!(done["outcome"], want, "{done}");
    fill(&d, false);
    let next = d.send("finish", json!({ "capture": d.start() }));
    assert_eq!(next["outcome"]["take"]["validity"], "VALID", "{next}");
}

/// 書けなくなった知らせには、どの録音のものかが載らない。 録音ごとに購読を付け直し、
/// そのときの `capture` で止める画面なら、次の録音を巻き添えにしない。
#[test]
fn 次の録音で付け直した購読に前の失敗は届かず_前の_capture_では次を止められない() {
    let d = desk("observe-next");
    let input = d.input.to_string();
    let failed = d.start();
    let mut before = envelope(&d, &input).expect("始められること");
    fill(&d, true);
    assert_eq!(problem(&mut before)["code"], "wav.io_failed");
    d.send("finish", json!({ "capture": failed }));
    fill(&d, false);

    let next = d.start();
    let mut after = envelope(&d, &input).expect("始められること");
    for _ in 0..3 {
        assert_eq!(
            event(&after.next())["__typename"],
            "InputEnvelopeFrame",
            "前の録音の失敗"
        );
    }
    let stale = d.send("finish", json!({ "capture": failed }));
    assert_eq!(
        stale["outcome"]["__typename"], "RecoveryRequired",
        "{stale}"
    );
    let done = d.send("finish", json!({ "capture": next }));
    assert_eq!(done["outcome"]["take"]["validity"], "VALID", "{done}");
}

#[test]
fn 続けられる購読には上限があり_外すと空く() {
    let d = desk("observe-limit");
    let input = d.input.to_string();
    let open: Vec<_> = (0..64)
        .map(|_| envelope(&d, &input).expect("上限までは始められること"))
        .collect();
    let refused = envelope(&d, &input).err().expect("断ること");
    assert_eq!(refused["code"], "graphql.too_many_subscriptions");
    open[0].unsubscribe();
    envelope(&d, &input).expect("空いたこと");
}

#[test]
fn プロジェクトを閉じると終わりが届き_次の入力は新しく購読できる() {
    let d = desk("observe-switch");
    let old = d.input.to_string();
    let mut watching = envelope(&d, &old).expect("始められること");
    watching.next();
    let state = d.app.state::<AppState>();
    let id = state
        .project_runtime()
        .expect("開いていること")
        .project_id();
    state.close_project().expect("閉じられること");
    read_to_end(&mut watching);

    state.open_project(id).expect("開けること");
    let (_mic, new) = {
        let mut studio = state.test_lock_studio();
        let opened = studio.test_open_input(&DeviceId::new("次のマイク"));
        let mic = Mic::start(opened.expect("入力を開けること"));
        state.follow_stream(&studio);
        (mic, studio.test_input_id().expect("開いていること"))
    };
    let mut next = envelope(&d, &new.to_string()).expect("始められること");
    assert_eq!(event(&next.next())["__typename"], "InputEnvelopeFrame");
    // 終わった貸与は、あとから見ても終わりだけが届く。
    let mut late = envelope(&d, &old).expect("始められること");
    assert_eq!(event(&late.next())["__typename"], "InputLeaseEnded");
    assert_eq!(late.next(), json!({ "type": "complete" }));
}

#[test]
fn 変更と待ちの数も_studio_のロックの外から流れ_閉じると終わりが届く() {
    let d = desk("observe-project");
    let state = d.app.state::<AppState>();
    let watch = |operation: &str| {
        subscribe(&d.window, operation, json!({ "lease": d.lease })).expect("始められること")
    };
    let data = |watching: &mut Watching, field: &str| {
        let message = watching.next();
        assert_eq!(message["payload"].get("errors"), None, "{message}");
        message["payload"]["data"][field].clone()
    };

    let held = state.test_lock_studio();
    let (mut changes, mut queue) = (watch("changes"), watch("queue"));
    let changed =
        |revision: String| json!({ "__typename": "ProjectChanged", "revision": revision });
    assert_eq!(data(&mut changes, "projectEvents"), changed(d.revision()));
    assert_eq!(
        data(&mut queue, "jobQueue"),
        json!({ "__typename": "JobQueueCounts", "pending": 0, "running": 0 })
    );
    d.ledger(|l| {
        let review = l.review_state().expect("読めること");
        l.put_review_state(&review).expect("書けること");
    });
    assert_eq!(data(&mut changes, "projectEvents"), changed(d.revision()));
    drop(held);

    state.close_project().expect("閉じられること");
    for (watching, field) in [(&mut changes, "projectEvents"), (&mut queue, "jobQueue")] {
        assert_eq!(data(watching, field)["__typename"], "ProjectLeaseExpired");
        assert_eq!(watching.next(), json!({ "type": "complete" }));
    }
}

#[test]
fn 知らない再生は_止まったものとして終わる() {
    let d = desk("observe-playback");
    let unknown = json!({ "playback": "5f0c9a52-7b0e-4d0a-9f0e-2d6a5b1c3e4f" });
    let mut watching = subscribe(&d.window, "playback", unknown).expect("始められること");
    assert_eq!(
        watching.next()["payload"]["data"]["playbackEvents"],
        json!({ "__typename": "PlaybackEnded", "reason": "STOPPED" })
    );
    assert_eq!(watching.next(), json!({ "type": "complete" }));
}
