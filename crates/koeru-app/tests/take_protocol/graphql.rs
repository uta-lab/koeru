//! 録音の意図を、画面と同じ IPC から本物の排出スレッドと台帳へ当てる（`DEC-NWRM7M`）。
//!
//! 答えを契約の枝へ分けるところは `koeru-graphql` の試験が見る。 ここは、`Studio` を通った
//! あとに台帳とファイルに何が残るかを見る。

use std::path::PathBuf;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use koeru_app_lib::Studio;
use koeru_app_lib::commands::AppState;
use koeru_app_lib::pump::PREROLL_MS;
use koeru_app_lib::studio::{AddSubbank, Finish, TakeResult};
use koeru_audio::DeviceId;
use koeru_core::db::{CaptureId, InvalidReason, Ledger};
use koeru_core::order::Mode;
use koeru_model::id::SubbankId;
use koeru_runtime::OperationId;
use koeru_runtime::audio::InputLeaseId;
use koeru_runtime::jobs::{JobKind, JobSpec, Priority};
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
            "... on TakeStarted { capture { id row } } ... on Problem { commit }"),
        "finish": mutation("FinishTake", "finishTake", receipt,
            "... on TakeCommitted { take { id row generation validity } }"),
        "adopt": mutation("AdoptTake", "adoptTake", receipt,
            "... on TakeAdopted { row { adoptedTake } }"),
        "tempo": mutation("SetGuideTempo", "setGuideTempo", receipt,
            "... on GuideTempoSet { tempo { bpm } }"),
        "order": mutation("ChooseRecordingOrder", "chooseRecordingOrder", receipt,
            "... on RecordingOrderChosen { order { mode } }"),
        "rename": mutation("RenameTake", "renameTake", receipt,
            "... on TakeRenamed { take { id label } }"),
        "reads": READS,
        "report": "query C($lease: ProjectLease!, $take: TakeId!) {
            r: project(lease: $lease) { ... on Project { recording { take(id: $take) {
              validity durationMs analysis { ... on AnalysisFailed { message } }
              capture {
                prerollMs discontinuities peakDbfs clippedRuns
                leadingMarginMs trailingMarginMs hasRequiredMargins
              } } } } } }",
        "wave": "query W($input: WaveformWindowInput!) { r: waveformWindow(input: $input) {
            __typename ... on WaveformWindow { columns { low high } }
            ... on Problem { code message } } }",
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

/// 録音の画面が読むもの全部。
const READS: &str = "query R($lease: ProjectLease!, $subbank: SubbankId, $take: TakeId!) {
  r: project(lease: $lease) { ... on Project {
    voice { covered required }
    recording {
      order { mode upcoming(window: { offset: 0, limit: 1000 }, subbank: $subbank) {
        items { id prompt } } }
      rows(window: { offset: 0, limit: 1000 }) { total items {
        id subbank prompt state unitCount moraCount hardMoraCount adoptedTake
        targets { renderedAlias }
        takes(window: { offset: 0, limit: 1000 }) { items {
          id row generation recordedAt durationMs validity label } } } }
      remaining { seconds rows }
      subbanks { id tone { midi } progress { recordedRows rows } }
      space { remainingRows sufficient requiredBytes }
      autoAdvanceMs
      guideTempo { bpm beatMs }
      take(id: $take) { pitch { hop hz } }
    } } } }";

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

/// 途中でやめた1回（`REQ-9CQ937`）は、音と受領証を残すだけ。 行は未収録のままで、前の採用も
/// 録る順も動かず、次を録れる。
#[test]
fn 途中でやめた録音は残るが_採用も進み具合も動かさず_次を録れる() {
    let d = desk("interrupted");
    let root = {
        let state = d.app.state::<AppState>();
        let runtime = state.project_runtime().expect("開いていること");
        runtime.dir().root().to_path_buf()
    };
    let takes = || d.ledger(|l| l.takes_of(&d.row).expect("読めること"));
    // 読みのうち、録れたことになると動くもの。
    let seen = || {
        let r = d.recording("9999");
        let rows = r["rows"]["items"].as_array().expect("並び");
        let row = rows.iter().find(|r| r["id"] == d.row).expect("ある行");
        json!([
            row["state"],
            row["adoptedTake"],
            r["order"],
            r["remaining"],
            r["subbanks"],
        ])
    };
    let interrupt = |dropout: bool| {
        let (before, held) = (seen(), takes().len());
        let capture = d.start();
        if dropout {
            d.mic.source.drop_out();
        }
        let request = json!({
            "capture": capture, "interrupted": true,
            "operationId": OperationId::generate().as_str(),
        });
        let done = d.send("finish", request.clone());
        let take = &done["outcome"]["take"];
        assert_eq!(take["validity"], "INTERRUPTED", "{done}");
        let again = d.send("finish", request);
        assert_eq!(again["receipt"]["replayed"], true);
        assert_eq!(again["outcome"], done["outcome"]);

        let takes = takes();
        assert_eq!(takes.len(), held + 1, "送り直しで増えない");
        let last = takes.last().expect("載ること");
        assert!(root.join(&last.rel_path).is_file(), "音が残ること");
        assert!(last.frames > 0);
        assert_eq!(seen(), before);
        // 契約は途中でやめたほうだけを答える。 取りこぼしたことは、理由と位置の両方に残る。
        let gaps = d.ledger(|l| l.take_gaps_of(last.id).expect("読めること"));
        let reason = if dropout {
            InvalidReason::InterruptedWithDropout
        } else {
            InvalidReason::Interrupted
        };
        assert_eq!(
            (last.invalid_reason, gaps.len()),
            (Some(reason), usize::from(dropout))
        );
    };

    assert_eq!(seen()[0], "UNRECORDED");
    interrupt(false);
    interrupt(true);

    let adopted = d.take();
    assert_eq!(
        (&seen()[0], &seen()[1]),
        (&json!("RECORDED"), &json!(adopted))
    );
    interrupt(false);
    assert_eq!(seen()[1], json!(adopted));
    assert!(
        d.ledger(|l| l.open_intents().expect("読めること"))
            .is_empty()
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

/// 「確定したか分からない」と返すと、画面は残った予定を見て、録っていないのに録音中と出す。
#[test]
fn 書きかけを開けずに始められなければ_始まっていないと返る() {
    let d = desk("refused-open");
    let audio = d.app.state::<AppState>();
    let audio = audio
        .project_runtime()
        .expect("開いていること")
        .dir()
        .audio_dir();
    std::fs::create_dir_all(&audio).expect("作れること");
    super::writable(&audio, false);
    let refused = d.send(
        "start",
        json!({ "input": d.input.to_string(), "row": d.row }),
    );
    super::writable(&audio, true);
    assert_eq!(
        refused["outcome"],
        json!({ "__typename": "StorageProblem", "code": "wav.io_failed", "commit": "NOT_COMMITTED" })
    );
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

/// 倍音のある音。 無音だと音高の記録が無声だけになり、比べたことにならない。
fn hum(moras: usize) -> Vec<f32> {
    let rate = f64::from(koeru_audio::wav::MASTER_RATE_HZ);
    let frames = (rate * (0.4 * moras as f64 + 0.8)) as usize;
    (0..frames)
        .map(|i| {
            let phase = std::f64::consts::TAU * 220.0 * i as f64 / rate;
            (1..=6)
                .map(|h| (phase * f64::from(h)).sin() / f64::from(h) * 0.2)
                .sum::<f64>() as f32
        })
        .collect()
}

/// `Studio` が返すものを、[`READS`] の応答と同じ形に並べる。
fn reads_of(studio: &mut Studio, subbank: Option<SubbankId>, take: i32) -> Value {
    let progress = studio.progress().expect("読めること");
    let (mode, upcoming) = studio.recording_order_in(subbank).expect("読めること");
    let rows = studio.rows_with_takes().expect("読めること");
    let prompt = |id: &String| &rows.iter().find(|r| &r.row_id == id).expect("ある行").text;
    let space = studio.estimate_space().expect("読めること");
    let tempo = studio.guide_tempo().expect("読めること");
    let pitch = studio.take_pitch(take).expect("読めること").map(|p| {
        let hz = p.f0.into_iter().map(|v| (v > 0.0).then_some(v));
        json!({ "hop": p.hop, "hz": hz.collect::<Vec<_>>() })
    });
    let items = rows.iter().map(|r| {
        let reading = koeru_core::pace::reading(&r.text);
        let takes = r.takes.iter().map(|t| {
            json!({
                "id": t.id.to_string(), "row": t.row_id, "generation": t.generation,
                "recordedAt": t.recorded_at, "label": t.label,
                "durationMs":
                    t.frames as f64 * 1000.0 / f64::from(koeru_audio::wav::MASTER_RATE_HZ),
                "validity": if t.invalid { "INVALIDATED_BY_DROPOUT" } else { "VALID" },
            })
        });
        let targets = r.aliases.iter().map(|a| json!({ "renderedAlias": a }));
        json!({
            "id": r.row_id, "subbank": r.subbank.to_string(), "prompt": r.text,
            "state": r.state.as_str().to_uppercase(), "unitCount": r.units,
            "moraCount": reading.moras, "hardMoraCount": reading.hard,
            "adoptedTake": r.adopted.map(|t| t.to_string()),
            "targets": targets.collect::<Vec<_>>(),
            "takes": { "items": takes.collect::<Vec<_>>() },
        })
    });
    json!({
        "voice": { "covered": progress.covered, "required": progress.required },
        "recording": {
            "order": {
                "mode": match mode {
                    Mode::SongBankFirst => "SONG_BANK_FIRST",
                    Mode::CoverageEfficiency => "COVERAGE_EFFICIENCY",
                },
                "upcoming": { "items": upcoming.iter()
                    .map(|id| json!({ "id": id, "prompt": prompt(id) })).collect::<Vec<_>>() },
            },
            "rows": { "total": rows.len(), "items": items.collect::<Vec<_>>() },
            "remaining": {
                "seconds": progress.remaining_seconds as u32, "rows": progress.remaining_rows,
            },
            "space": {
                "remainingRows": space.remaining_rows, "sufficient": space.is_sufficient(),
                "requiredBytes": space.required_bytes,
            },
            "autoAdvanceMs": koeru_core::guide::AUTO_ADVANCE_MS,
            "guideTempo": { "bpm": tempo.bpm(), "beatMs": tempo.beat_ms() },
            "take": { "pitch": pitch },
        },
    })
}

/// 小数を 1e-9 で丸める。 試験が応答の JSON を読むときに、末尾の1桁が動くことがある。
fn rounded(v: Value) -> Value {
    match v {
        Value::Array(items) => items.into_iter().map(rounded).collect(),
        Value::Object(fields) => fields.into_iter().map(|(k, v)| (k, rounded(v))).collect(),
        Value::Number(n) if n.is_f64() => {
            json!((n.as_f64().expect("小数") * 1e9).round() / 1e9)
        }
        v => v,
    }
}

#[test]
fn 録音の画面が読むものは_旧いコマンドが返していたものと同じ() {
    let d = desk("reads");
    d.take();
    d.mic.source.drop_out();
    d.take();
    let (sung, second) = {
        let state = d.app.state::<AppState>();
        let mut studio = state.test_lock_studio();
        let ust = "[#VERSION]\nUST Version1.2\n[#SETTING]\nTempo=150.00\n[#0000]\nLength=480\n\
                   Lyric=な\nNoteNum=62\n[#0001]\nLength=480\nLyric=に\nNoteNum=64\n[#TRACKEND]\n";
        studio
            .import_songs(ust.as_bytes(), "試験.ust", &["試験".to_owned()])
            .expect("取り込めること");
        let second = studio
            .add_subbank(&AddSubbank {
                voice_color: Some("別の声色"),
                preset: "cvvc",
                tone: 67,
                after: None,
            })
            .expect("書けること")
            .expect("足せること")
            .id;
        let row = studio.rows_with_takes().expect("読めること")[2]
            .row_id
            .clone();
        let sung = studio.test_derive_take(&row, hum).expect("確定できること");
        (sung, second)
    };
    let same = |subbank: Option<SubbankId>| {
        let mut new = support::execute(
            &d.window,
            "reads",
            json!({
                "lease": d.lease, "subbank": subbank.map(|s| s.to_string()),
                "take": sung.take_id.to_string(),
            }),
        )
        .expect("応答が返ること");
        assert_eq!(new.get("errors"), None, "{new}");
        let mut new = new["data"]["r"].take();
        // 音高ごとの消化率は、枠ごとの数を音高で足したもの。
        let subbanks = new["recording"]
            .as_object_mut()
            .expect("読めること")
            .remove("subbanks")
            .expect("読めること");
        let mut by_tone = std::collections::BTreeMap::new();
        for s in subbanks.as_array().expect("並び") {
            let count = |v: &Value| v.as_u64().expect("数") as usize;
            let sum = by_tone
                .entry(s["tone"]["midi"].as_i64().expect("数") as i32)
                .or_insert((0, 0));
            sum.0 += count(&s["progress"]["recordedRows"]);
            sum.1 += count(&s["progress"]["rows"]);
        }
        let state = d.app.state::<AppState>();
        let mut studio = state.test_lock_studio();
        let old = studio.progress().expect("読めること");
        let by_tone: Vec<_> = by_tone.into_iter().map(|(t, (a, b))| (t, a, b)).collect();
        assert_eq!(by_tone, old.by_tone);
        // 次の行は、録る順の先頭。
        if subbank.is_none() {
            let next = &new["recording"]["order"]["upcoming"]["items"][0];
            let (id, text) = old.next_row.expect("残っていること");
            assert_eq!(next, &json!({ "id": id, "prompt": text }));
        }
        let new = rounded(new);
        assert_eq!(new, rounded(reads_of(&mut studio, subbank, sung.take_id)));
        new
    };
    let first = same(None);
    let hz = first["recording"]["take"]["pitch"]["hz"]
        .as_array()
        .expect("並び")
        .clone();
    assert!(hz.iter().any(Value::is_number), "有声の所があること");
    same(Some(second));
    d.send("order", json!({ "mode": "COVERAGE_EFFICIENCY" }));
    let switched = same(None);
    assert_ne!(switched["recording"]["order"], first["recording"]["order"]);
    same(Some(second));
}

/// テイクを録ったときの記録。
fn report_of(d: &Desk, take: i32) -> Value {
    let variables = json!({ "lease": d.lease, "take": take.to_string() });
    let response = support::execute(&d.window, "report", variables).expect("応答が返ること");
    assert_eq!(response.get("errors"), None, "{response}");
    response["data"]["r"]["recording"]["take"].clone()
}

/// 確定が測った値を、`report` の応答と同じ形に並べる。 無音なら `peak_dbfs` は null になる。
fn report_from(old: &TakeResult) -> Value {
    let m = &old.metrics;
    json!({
        "validity": if old.invalidated { "INVALIDATED_BY_DROPOUT" } else { "VALID" },
        "durationMs": old.duration_ms,
        // 落ちた工程の文。 画面は「保存はできています」に添える。
        "analysis": old.followup.as_ref().map_or(Value::Null, |e| json!({ "message": e.message })),
        "capture": {
            "prerollMs": old.preroll_ms, "discontinuities": old.discontinuities,
            "peakDbfs": m.peak_dbfs, "clippedRuns": m.full_scale_runs,
            "leadingMarginMs": m.leading_margin_ms,
            "trailingMarginMs": m.trailing_margin_ms,
            "hasRequiredMargins": m.has_required_margins(),
        },
    })
}

#[test]
fn 録ったときの記録は_確定が測った値と同じ() {
    let d = desk("report");
    let state = d.app.state::<AppState>();
    let finish = || {
        let capture = CaptureId::parse(&d.start()).expect("UUID");
        d.mic.source.drop_out();
        let done = state
            .test_lock_studio()
            .finish_capture(&OperationId::generate(), &capture)
            .expect("確定できること");
        let Finish::Committed { result, .. } = done else {
            panic!("確定すること: {done:?}");
        };
        *result
    };
    let compared = |result: TakeResult| {
        let new = report_of(&d, result.take_id);
        assert_eq!(rounded(new), rounded(report_from(&result)));
    };
    let analyzed = finish();
    assert!(analyzed.preroll_ms > 0.0, "遡れていること");
    compared(analyzed);

    let row = d.row.clone();
    let hummed = state.test_lock_studio().test_derive_take(&row, hum);
    compared(hummed.expect("確定できること"));

    // 解析の作業スレッドを塞ぎ、待ちのうちに期限を迎えさせる。 確定のときに分かっていた
    // ことは残る。
    let (release, hold) = mpsc::channel::<()>();
    {
        let lease = *state.project_runtime().expect("開いていること").lease();
        let mut studio = state.test_lock_studio();
        studio.test_set_analysis_deadline(Duration::from_millis(50));
        let wait = move |_: &_| {
            let _ = hold.recv();
            Ok(())
        };
        studio
            .jobs()
            .submit(JobSpec::new(
                lease,
                JobKind::Analysis,
                Priority::PostRecording,
                wait,
            ))
            .expect("受け付けること");
    }
    let late = finish();
    let failed = late.followup.as_ref().expect("期限切れが載る").code;
    assert_eq!(failed, "jobs.deadline_exceeded");
    assert!(late.preroll_ms > 0.0, "遡れていること");
    compared(late);
    drop(release);
}

/// 1音の曲を取り込み、その識別子を返す。
fn import_note(studio: &mut Studio, lyric: &str, midi: i32) -> String {
    let ust = format!(
        "[#VERSION]\nUST Version1.2\n[#SETTING]\nTempo=150.00\n[#0000]\nLength=480\n\
         Lyric={lyric}\nNoteNum={midi}\n[#TRACKEND]\n"
    );
    studio
        .import_songs(ust.as_bytes(), "試験.ust", &["試験".to_owned()])
        .expect("取り込めること")
        .remove(0)
        .0
}

impl Desk {
    /// 録音の画面の読み。 `take` は音高を見るテイク。
    fn recording(&self, take: &str) -> Value {
        let variables = json!({ "lease": self.lease, "subbank": null, "take": take });
        let response = support::execute(&self.window, "reads", variables).expect("応答が返ること");
        response["data"]["r"]["recording"].clone()
    }
}

/// 枠ごとにまとめ、枠の中は台帳へ入れた順（`REQ-TWR4K4`）。 旧いコマンドは、詰め直した
/// 行を枠をまたいで入れた順に並べていた。
#[test]
fn 詰め直した行は_枠ごとに入れた順で並び_ほかは旧いコマンドと同じ() {
    let d = desk("repack");
    let take = d.take();
    let old = {
        let state = d.app.state::<AppState>();
        let mut studio = state.test_lock_studio();
        studio
            .add_subbank(&AddSubbank {
                voice_color: None,
                preset: "single",
                tone: 72,
                after: None,
            })
            .expect("書けること")
            .expect("足せること");
        // 後ろの枠の行を先に入れる。
        for (lyric, midi) in [("か", 72), ("さ", 60)] {
            let song = import_note(&mut studio, lyric, midi);
            let added = studio.repack_for_selection(&[(song, Vec::new())]);
            assert!(added.expect("詰め直せること") > 0, "{lyric}");
        }
        reads_of(&mut studio, None, take.parse().expect("番号"))["recording"].take()
    };
    let new = d.recording(&take);

    let subbanks: Vec<Value> = new["subbanks"]
        .as_array()
        .expect("並び")
        .iter()
        .map(|s| s["id"].clone())
        .collect();
    let ledger = old["rows"]["items"].as_array().expect("並び").clone();
    let mut grouped = ledger.clone();
    grouped.sort_by_key(|row| subbanks.iter().position(|id| *id == row["subbank"]));
    assert_ne!(ledger, grouped, "前提: 入れた順では枠が混ざる");
    assert_eq!(
        rounded(new["rows"]["items"].clone()),
        rounded(json!(grouped))
    );
    assert_eq!(new["order"], old["order"]);
}

/// 曲に要る音を録り終えると被覆効率へ移り、そのあと曲を足しても戻らない（`REQ-H7KYYF`）。
/// 読みは台帳に書かないので、移ったことは確定が残す。
#[test]
fn 曲に要る音を録り終えたら_そのあと曲を足しても録る順は戻らない() {
    let d = desk("order-after-take");
    let state = d.app.state::<AppState>();
    {
        // 1行目は「あ い う え お」。 バンクをこの1曲だけにする。
        let mut studio = state.test_lock_studio();
        let short = import_note(&mut studio, "い", 60);
        for (id, _, _) in studio.all_songs().expect("読めること") {
            if id != short {
                studio.set_song_in_bank(&id, false).expect("外せること");
            }
        }
    }
    let mode = |take: &str| d.recording(take)["order"]["mode"].clone();
    assert_eq!(mode("9999"), "SONG_BANK_FIRST");
    let take = d.take();
    assert_eq!(mode(&take), "COVERAGE_EFFICIENCY");
    let next = d.recording(&take)["order"]["upcoming"].clone();

    import_note(&mut state.test_lock_studio(), "ん", 60);
    assert_eq!(mode(&take), "COVERAGE_EFFICIENCY");
    assert_eq!(d.recording(&take)["order"]["upcoming"], next);
}

#[test]
fn 波形は旧いコマンドが返していたものと同じ() {
    let d = desk("wave");
    let take = d.take();
    let read = |take: &str| {
        let input = json!({
            "lease": d.lease, "take": take, "fromMs": 0.0, "toMs": 400.0, "pixels": 64,
        });
        let r = support::execute(&d.window, "wave", json!({ "input": input })).expect("返ること");
        r["data"]["r"].clone()
    };
    let new = read(&take);
    let state = d.app.state::<AppState>();
    let old = state
        .test_lock_studio()
        .waveform_window(take.parse().expect("番号"), 0.0, 400.0, 64)
        .expect("読めること");
    let old: Vec<_> = old
        .into_iter()
        .map(|(low, high)| json!({ "low": f64::from(low), "high": f64::from(high) }))
        .collect();
    assert_eq!(new["columns"], json!(old));

    // 画面は大きさを全長の列から測る。 台帳のピークと食い違わない。
    let row = d.row.clone();
    let stored = d.ledger(|l| l.takes_of(&row).expect("読めること").remove(0));
    let whole = stored.frames as f64 * 1000.0 / f64::from(koeru_audio::wav::MASTER_RATE_HZ);
    let loudest = state
        .test_lock_studio()
        .waveform_window(stored.id, 0.0, whole, 64)
        .expect("読めること")
        .into_iter()
        .fold(0.0_f32, |top, (low, high)| top.max(-low).max(high));
    assert_eq!(Some(loudest), stored.peak);
    assert!(loudest > 0.0, "音があること");

    let missing = state
        .test_lock_studio()
        .waveform_window(9999, 0.0, 400.0, 64)
        .expect_err("無いテイク");
    assert_eq!(read("9999")["message"], json!(missing.message));
}

#[test]
fn 名前と順とテンポと採用は_旧いコマンドと同じ結果になる() {
    let d = desk("writes");
    let take = d.take();
    let id: i32 = take.parse().expect("番号");
    let state = d.app.state::<AppState>();
    let label = || {
        let row = d.row.clone();
        d.ledger(|l| l.takes_of(&row).expect("読めること")[0].label.clone())
    };
    for name in [Some("  明るめ "), Some("  "), None] {
        d.send("rename", json!({ "take": take, "label": "前の名前" }));
        let new = d.send("rename", json!({ "take": take, "label": name }));
        let written = label();
        assert_eq!(new["outcome"]["take"]["label"], json!(written), "{new}");
        d.send("rename", json!({ "take": take, "label": "前の名前" }));
        state
            .test_lock_studio()
            .rename_take(id, name)
            .expect("書けること");
        assert_eq!(written, label());
    }
    let missing = d.send("rename", json!({ "take": "9999", "label": "無い" }));
    assert_eq!(missing["outcome"]["__typename"], "ReferenceNotFound");

    for (name, mode) in [
        ("COVERAGE_EFFICIENCY", Mode::CoverageEfficiency),
        ("SONG_BANK_FIRST", Mode::SongBankFirst),
    ] {
        d.send("order", json!({ "mode": name }));
        let (now, _) = state
            .test_lock_studio()
            .recording_order()
            .expect("読めること");
        assert_eq!(now, mode);
    }

    d.send("tempo", json!({ "bpm": 90 }));
    let now = state.test_lock_studio().guide_tempo().expect("読めること");
    assert_eq!(now.bpm(), 90);
    let outside = d.send("tempo", json!({ "bpm": 91 }));
    assert_eq!(outside["outcome"]["__typename"], "InvalidRequest");

    let refused = d.send(
        "adopt",
        json!({ "baseRevision": d.revision(), "row": d.row, "take": "9999" }),
    );
    let old = state
        .test_lock_studio()
        .adopt_take(&d.row, 9999)
        .expect_err("無いテイク");
    assert_eq!(refused["outcome"]["code"], old.code, "{refused}");
}
