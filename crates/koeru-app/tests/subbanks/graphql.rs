//! 枠の意図を、[`Studio`] の操作と GraphQL の両方から当てて、同じ結果になることを見る
//! （`DEC-SN979J`、`DEC-NWRM7M`）。
//!
//! 同じ手順で作った音源を2つ置き、片方には `Studio` を、もう片方には画面と同じ IPC で
//! operation を当てる。 1手ごとに、答えの枝と枠の一覧を突き合わせる。 断ったときの code と
//! 文言は、画面がそのまま出すので、ここに書いた値と比べる。

use std::path::PathBuf;

use koeru_app_lib::Studio;
use koeru_app_lib::commands::AppState;
use koeru_app_lib::error::{AppError, Result};
use koeru_app_lib::studio::{
    AddSubbank, ReviseSubbank, SubbankAnswer, SubbankDenied, SubbankSummary,
};
use koeru_audio::DeviceId;
use koeru_core::db::Ledger;
use koeru_core::db::subbank::SubbankRefusal;
use koeru_model::id::SubbankId;
use serde_json::{Value, json};
use tauri::test::MockRuntime;
use tauri::{App, Manager as _, WebviewWindow};

use crate::support;

const SUBBANK: &str = "fragment S on Subbank {
  id voiceColor method preset tone { midi name }
  toneRange { low { midi name } high { midi name } edited }
  progress { recordedRows rows remainingSeconds } hasTakes
}";

const PROBLEM: &str = "... on Problem { code class commit actions message }";
// union に無い型の断片は検証を通らないので、答えの持ち物は operation ごとに選ぶ。
const INVALID: &str = "... on InvalidRequest { violations { field code } }";
const STALE: &str = "... on RevisionConflict { expected actual }";

fn operations() -> Value {
    let receipt = "receipt { operationId commit revision replayed }";
    json!({
        "project": "query P($lease: ProjectLease!) {
            project(lease: $lease) { ... on Project { revision } }
        }",
        "colors": "query C($lease: ProjectLease!) {
            project(lease: $lease) { ... on Project {
              recording { voiceColors { name subbanks { id } } }
            } }
        }",
        "add": format!("mutation Add($input: AddSubbankInput!) {{
            r: addSubbank(input: $input) {{ {receipt} outcome {{ __typename
              ... on SubbankAdded {{ subbank {{ ...S }} }}
              ... on SubbankConflict {{ existing }}
              {PROBLEM} {INVALID} }} }} }} {SUBBANK}"),
        "revise": format!("mutation Revise($input: ReviseSubbankInput!) {{
            r: reviseSubbank(input: $input) {{ {receipt} outcome {{ __typename
              ... on SubbankRevised {{ subbank {{ ...S }} }}
              ... on SubbankConflict {{ existing }}
              {PROBLEM} {INVALID} {STALE} }} }} }} {SUBBANK}"),
        "reorder": format!("mutation Reorder($input: ReorderSubbanksInput!) {{
            r: reorderSubbanks(input: $input) {{ {receipt} outcome {{ __typename
              ... on SubbanksReordered {{ subbanks {{ ...S }} }}
              {PROBLEM} {INVALID} {STALE} }} }} }} {SUBBANK}"),
        "range": format!("mutation Range($input: SetSubbankToneRangeInput!) {{
            r: setSubbankToneRange(input: $input) {{ {receipt} outcome {{ __typename
              ... on SubbankToneRangeSet {{ subbanks {{ ...S }} }}
              {PROBLEM} {INVALID} {STALE} }} }} }} {SUBBANK}"),
        "remove": format!("mutation Remove($input: RemoveSubbankInput!) {{
            r: removeSubbank(input: $input) {{ {receipt} outcome {{ __typename
              ... on SubbankRemoved {{ subbank removedTakes }}
              {PROBLEM} {STALE} }} }} }}"),
    })
}

/// 開いた音源1つと、それを持つアプリ。
struct Side {
    root: PathBuf,
    app: App<MockRuntime>,
    window: WebviewWindow<MockRuntime>,
    lease: String,
}

impl Side {
    fn new(tag: &str) -> Self {
        let root = std::env::temp_dir().join(format!(
            "koeru-graphql-subbanks-{tag}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        let mut studio = Studio::open(root.join("library")).expect("ライブラリを開ける");
        let id = studio.create_project("試験").expect("作れる");
        let (app, window) = support::app(&root, &operations());
        app.manage(AppState::new(studio));
        let state = app.state::<AppState>();
        state.open_project(id).expect("開ける");
        let lease = state
            .project_runtime()
            .expect("開いている")
            .lease()
            .to_string();
        Self {
            root,
            app,
            window,
            lease,
        }
    }

    fn studio<T>(&self, run: impl FnOnce(&mut Studio) -> T) -> T {
        run(&mut self.app.state::<AppState>().test_lock_studio())
    }

    fn subbanks(&self) -> Vec<SubbankSummary> {
        self.studio(|s| s.subbanks().expect("読める"))
    }

    fn revision(&self) -> String {
        let response = support::execute(&self.window, "project", json!({ "lease": self.lease }))
            .expect("応答が返ること");
        response["data"]["project"]["revision"]
            .as_str()
            .expect("版があること")
            .to_owned()
    }

    /// 意図を1つ送る。 貸与と操作の識別子と版は、ここで足す。
    fn send(&self, operation: &str, mut input: Value) -> Value {
        let fields = input.as_object_mut().expect("オブジェクトであること");
        fields.entry("lease").or_insert_with(|| json!(self.lease));
        fields
            .entry("operationId")
            .or_insert_with(|| json!(koeru_runtime::OperationId::generate().as_str()));
        if operation != "add" {
            let revision = self.revision();
            fields.entry("baseRevision").or_insert(json!(revision));
        }
        let response = support::execute(&self.window, operation, json!({ "input": input }))
            .expect("応答が返ること");
        assert_eq!(response.get("errors"), None, "{response}");
        response["data"]["r"].clone()
    }

    fn close(self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// `Studio` と GraphQL の、対になる音源。
struct Pair {
    old: Side,
    new: Side,
}

/// `Studio` の答え。 成功は枝の名前と、その枝が運ぶ値。
struct Said {
    branch: &'static str,
    /// 断ったときの code と文言。
    problem: Option<(String, String)>,
    /// 入力の誤りの、欄と code。
    violation: Option<Value>,
    /// 成功が運ぶ値。 `outcome` の欄の名前で持つ。
    data: Value,
}

impl Said {
    fn refusal(branch: &'static str, code: &str, message: &str) -> Self {
        Self {
            branch,
            problem: Some((code.to_owned(), message.to_owned())),
            violation: None,
            data: json!({}),
        }
    }

    fn unknown_subbank() -> Self {
        let e = AppError::from(koeru_core::db::LedgerError::UnknownSubbank);
        Self::refusal("ReferenceNotFound", e.code, &e.message)
    }

    fn invalid(field: &str, code: &str) -> Self {
        Self {
            violation: Some(json!([{ "field": field, "code": code }])),
            ..Self::refusal(
                "InvalidRequest",
                "subbank.invalid_input",
                "この内容では受け付けられません。入力を確かめてください。",
            )
        }
    }

    fn of<T>(
        branch: &'static str,
        answer: Result<SubbankAnswer<T>>,
        data: impl FnOnce(T) -> Value,
    ) -> Self {
        match answer.expect("扱えること") {
            Ok(value) => Self {
                branch,
                problem: None,
                violation: None,
                data: data(value),
            },
            Err(SubbankDenied::Invalid(v)) => Self::invalid(v.field, v.code),
            Err(SubbankDenied::Refused(r)) => match r {
                SubbankRefusal::Conflict { existing } => Self {
                    data: json!({ "existing": existing.to_string() }),
                    ..Self::refusal(
                        "SubbankConflict",
                        "subbank.conflict",
                        "同じ声色・方式・収録音階の枠がもうある",
                    )
                },
                SubbankRefusal::UnknownSubbank => Self::unknown_subbank(),
                SubbankRefusal::BadOrder => Self::invalid("order", "subbank.bad_order"),
                SubbankRefusal::TakesChanged { .. } => Self::refusal(
                    "RevisionConflict",
                    "subbank.takes_changed",
                    "消えるテイクの数が変わった。読み直してほしい",
                ),
                SubbankRefusal::MethodLocked => Self::refusal(
                    "ActionRejected",
                    "subbank.method_locked",
                    "録ってある枠の方式は変えられない",
                ),
                SubbankRefusal::Recording => Self::refusal(
                    "ActionRejected",
                    "subbank.recording",
                    "録っている途中は変えられない。録り終えてからにしてほしい",
                ),
                other => panic!("想定していない断り: {other:?}"),
            },
        }
    }
}

/// `fragment S` が返す形。
fn wire(s: &SubbankSummary) -> Value {
    let tone = |midi: i32| json!({ "midi": midi, "name": koeru_core::tone::name(midi) });
    let method = match s.method {
        koeru_core::alias::Method::Single => "SINGLE",
        koeru_core::alias::Method::Sequential => "SEQUENTIAL",
        koeru_core::alias::Method::Cvvc => "CVVC",
    };
    json!({
        "id": s.id.to_string(),
        "voiceColor": s.voice_color.as_ref().map(|c| c.as_str()),
        "method": method,
        "preset": s.preset_id,
        "tone": tone(s.tone),
        "toneRange": {
            "low": tone(s.range.low),
            "high": tone(s.range.high),
            "edited": s.range_edited,
        },
        "progress": {
            "recordedRows": s.recorded_rows,
            "rows": s.rows,
            "remainingSeconds": s.remaining_seconds.max(0.0) as u32,
        },
        "hasTakes": s.takes > 0,
    })
}

fn wires(all: &[SubbankSummary]) -> Value {
    all.iter().map(wire).collect()
}

fn subbank_id(s: &str) -> Option<SubbankId> {
    s.parse().ok().map(SubbankId::new)
}

impl Pair {
    /// 1手当てて、答えと、そのあとの枠の一覧が同じことを見る。 答えの枝の名前を返す。
    fn step(&self, operation: &str, input: Value, old: impl FnOnce(&mut Studio) -> Said) -> String {
        let old = self.old.studio(old);
        let new = self.new.send(operation, input.clone());
        let outcome = &new["outcome"];
        let context = format!("{operation} {input}: {outcome}");
        assert_eq!(outcome["__typename"], old.branch, "{context}");
        if let Some((code, message)) = &old.problem {
            assert_eq!(outcome["code"], json!(code), "{context}");
            assert_eq!(outcome["message"], json!(message), "{context}");
        }
        if let Some(violation) = &old.violation {
            assert_eq!(&outcome["violations"], violation, "{context}");
        }
        for (key, value) in old.data.as_object().expect("オブジェクトであること") {
            assert_eq!(&outcome[key], value, "{context}");
        }
        assert_eq!(
            self.new.subbanks(),
            self.old.subbanks(),
            "{operation} {input}"
        );
        old.branch.to_owned()
    }

    fn add(&self, color: Option<&str>, preset: &str, tone: i32, after: Option<&str>) -> String {
        self.step(
            "add",
            json!({ "voiceColor": color, "preset": preset, "tone": tone, "after": after }),
            |s| {
                let after = match after.map(subbank_id) {
                    None => None,
                    Some(Some(id)) => Some(id),
                    Some(None) => return Said::unknown_subbank(),
                };
                let added = s.add_subbank(&AddSubbank {
                    voice_color: color,
                    preset,
                    tone,
                    after,
                });
                Said::of("SubbankAdded", added, |a| json!({ "subbank": wire(&a) }))
            },
        )
    }

    fn revise(
        &self,
        subbank: &str,
        color: Option<&str>,
        clear: Option<bool>,
        tone: Option<i32>,
        preset: Option<&str>,
    ) -> String {
        self.step(
            "revise",
            json!({
                "subbank": subbank, "voiceColor": color, "clearVoiceColor": clear,
                "tone": tone, "preset": preset,
            }),
            |s| {
                let Some(id) = subbank_id(subbank) else {
                    return Said::unknown_subbank();
                };
                let revised = s.revise_subbank(
                    id,
                    &ReviseSubbank {
                        voice_color: color,
                        clear_voice_color: clear.unwrap_or(false),
                        tone,
                        preset,
                    },
                );
                Said::of(
                    "SubbankRevised",
                    revised,
                    |a| json!({ "subbank": wire(&a) }),
                )
            },
        )
    }

    fn reorder(&self, order: &[&str]) -> String {
        self.step("reorder", json!({ "order": order }), |s| {
            let Some(ids) = order
                .iter()
                .map(|o| subbank_id(o))
                .collect::<Option<Vec<_>>>()
            else {
                return Said::invalid("order", "subbank.bad_order");
            };
            Said::of(
                "SubbanksReordered",
                s.reorder_subbanks(&ids),
                |all| json!({ "subbanks": wires(&all) }),
            )
        })
    }

    fn range(&self, subbank: &str, range: Option<(i32, i32)>) -> String {
        self.step(
            "range",
            json!({
                "subbank": subbank,
                "range": range.map(|(low, high)| json!({ "low": low, "high": high })),
            }),
            |s| {
                let Some(id) = subbank_id(subbank) else {
                    return Said::unknown_subbank();
                };
                Said::of(
                    "SubbankToneRangeSet",
                    s.set_subbank_tone_range(id, range),
                    |changed| json!({ "subbanks": wires(&changed) }),
                )
            },
        )
    }

    fn remove(&self, subbank: &str, acknowledged: u32) -> String {
        self.step(
            "remove",
            json!({ "subbank": subbank, "acknowledgedTakes": acknowledged }),
            |s| {
                let Some(id) = subbank_id(subbank) else {
                    return Said::unknown_subbank();
                };
                let takes = usize::try_from(acknowledged).expect("数えられる");
                Said::of(
                    "SubbankRemoved",
                    s.remove_subbank(id, takes),
                    |r| json!({ "subbank": r.subbank.to_string(), "removedTakes": r.removed_takes }),
                )
            },
        )
    }

    /// 両方の音源で、同じことをする。
    fn both(&self, run: impl Fn(&mut Studio)) {
        self.old.studio(&run);
        self.new.studio(&run);
    }
}

fn first_row_of(s: &Studio, id: SubbankId) -> String {
    let mut l = Ledger::open(s.project_dir().expect("開いている").db_path()).expect("開ける");
    l.unrecorded_rows_of(id, koeru_core::inventory::UnitSet::Core)
        .expect("引ける")
        .into_iter()
        .next()
        .expect("行がある")
        .id
}

fn ids(subbanks: &[SubbankSummary]) -> Vec<String> {
    subbanks.iter().map(|s| s.id.to_string()).collect()
}

#[test]
fn 枠の意図は_studio_と同じ結果になる() {
    let pair = Pair {
        old: Side::new("parity-old"),
        new: Side::new("parity-new"),
    };
    let plain = pair.old.subbanks()[0].clone();
    let plain_id = plain.id.to_string();
    let tone = plain.tone;

    assert_eq!(pair.add(Some("強"), "single", tone, None), "SubbankAdded");
    assert_eq!(
        pair.add(Some("強"), "single", tone, None),
        "SubbankConflict"
    );
    assert_eq!(pair.add(None, "single", 128, None), "InvalidRequest");
    assert_eq!(pair.add(None, "no-such-preset", 60, None), "InvalidRequest");
    assert_eq!(pair.add(Some(""), "single", 60, None), "InvalidRequest");
    assert_eq!(
        pair.add(None, "single", 64, Some("読めない")),
        "ReferenceNotFound"
    );
    assert_eq!(
        pair.add(None, "single", 64, Some(&plain_id)),
        "SubbankAdded"
    );
    let strong_id = pair
        .old
        .subbanks()
        .iter()
        .find(|s| s.voice_color.is_some())
        .expect("声色を付けた枠がある")
        .id
        .to_string();

    assert_eq!(
        pair.revise(&strong_id, Some("優"), None, None, None),
        "SubbankRevised"
    );
    // 声色を外して 64 へ移すと、前に足した声色なしの枠と重なる。
    assert_eq!(
        pair.revise(&strong_id, None, Some(true), Some(64), None),
        "SubbankConflict"
    );
    assert_eq!(
        pair.revise(&strong_id, Some("強"), Some(true), None, None),
        "InvalidRequest"
    );
    assert_eq!(
        pair.revise("9999", Some("優"), None, None, None),
        "ReferenceNotFound"
    );
    assert_eq!(
        pair.revise("読めない", Some("優"), None, None, None),
        "ReferenceNotFound"
    );

    let mut order = ids(&pair.old.subbanks());
    order.reverse();
    let order: Vec<&str> = order.iter().map(String::as_str).collect();
    assert_eq!(pair.reorder(&order), "SubbanksReordered");
    assert_eq!(pair.reorder(&order[1..]), "InvalidRequest");
    assert_eq!(pair.reorder(&["読めない"]), "InvalidRequest");

    assert_eq!(pair.range(&plain_id, Some((40, 50))), "SubbankToneRangeSet");
    assert_eq!(pair.range(&plain_id, Some((50, 40))), "InvalidRequest");
    assert_eq!(pair.range(&plain_id, None), "SubbankToneRangeSet");
    assert_eq!(pair.range("9999", None), "ReferenceNotFound");
    assert_eq!(pair.range("読めない", None), "ReferenceNotFound");

    // 消えるテイクの数が合わなければ、版を読み直させる。
    assert_eq!(pair.remove(&strong_id, 1), "RevisionConflict");
    assert_eq!(pair.remove(&strong_id, 0), "SubbankRemoved");
    assert_eq!(pair.remove(&strong_id, 0), "ReferenceNotFound");
    assert_eq!(pair.remove("読めない", 0), "ReferenceNotFound");

    // 録ってある枠。
    let row = pair.old.studio(|s| first_row_of(s, plain.id));
    pair.both(|s| {
        s.seed_material_for_test(&row).expect("素材を置ける");
    });
    assert_eq!(
        pair.revise(&plain_id, None, None, None, Some("sequential")),
        "ActionRejected"
    );

    // 録っている途中。 録るのは、残っている 64 の枠の行。
    let other = pair
        .old
        .subbanks()
        .into_iter()
        .find(|s| s.id != plain.id)
        .expect("64 の枠がある");
    let row = pair.old.studio(|s| first_row_of(s, other.id));
    pair.both(|s| {
        let missing = DeviceId::new("koeru-test-subbanks-存在しない識別子");
        s.test_select_device(&missing).expect("選べる");
        s.test_begin_capture(&row).expect("収録を始められる");
    });
    assert_eq!(pair.remove(&plain_id, 1), "ActionRejected");
    assert_eq!(
        pair.revise(&plain_id, None, None, Some(61), None),
        "ActionRejected"
    );
    assert_eq!(
        pair.revise(&plain_id, Some("弱"), None, None, None),
        "SubbankRevised"
    );
    pair.both(|s| {
        s.test_set_device_alive(false);
        s.check_device().expect("見失いを扱える");
    });

    assert_eq!(pair.remove(&plain_id, 1), "SubbankRemoved");

    pair.old.close();
    pair.new.close();
}

#[test]
fn 声色の束は_声色が最初に現れた順に並ぶ() {
    let side = Side::new("colors");
    let tone = side.subbanks()[0].tone;
    for (color, tone) in [
        (Some("強"), tone),
        (None, 64),
        (Some("弱"), tone),
        (Some("強"), 64),
    ] {
        let added = side.send(
            "add",
            json!({ "voiceColor": color, "preset": "single", "tone": tone }),
        );
        assert_eq!(added["outcome"]["__typename"], "SubbankAdded", "{added}");
    }

    let id = ids(&side.subbanks());
    let response = support::execute(&side.window, "colors", json!({ "lease": side.lease }))
        .expect("応答が返ること");
    assert_eq!(
        response["data"]["project"]["recording"]["voiceColors"],
        json!([
            { "name": null, "subbanks": [{ "id": id[0] }, { "id": id[2] }] },
            { "name": "強", "subbanks": [{ "id": id[1] }, { "id": id[4] }] },
            { "name": "弱", "subbanks": [{ "id": id[3] }] },
        ])
    );

    side.close();
}

#[test]
fn 版と操作の識別子と貸与を確かめてから当てる() {
    let side = Side::new("guards");
    let tone = side.subbanks()[0].tone;
    let id = side.subbanks()[0].id.to_string();
    let before = side.revision();

    let operation = koeru_runtime::OperationId::generate().as_str().to_owned();
    let input = json!({
        "operationId": operation, "voiceColor": "強", "preset": "single", "tone": tone,
    });
    let first = side.send("add", input.clone());
    assert_eq!(first["outcome"]["__typename"], "SubbankAdded");
    assert_eq!(first["receipt"]["commit"], "COMMITTED");
    assert_eq!(first["receipt"]["replayed"], false);
    assert_eq!(first["receipt"]["revision"], json!(side.revision()));

    // 送り直しは、走らせずに先の答えを返す。
    let again = side.send("add", input);
    assert_eq!(again["outcome"], first["outcome"]);
    assert_eq!(again["receipt"]["replayed"], true);
    assert_eq!(side.subbanks().len(), 2);

    // 同じ識別子で違う要求は、当てない。
    let reused = side.send(
        "add",
        json!({ "operationId": operation, "preset": "single", "tone": 64 }),
    );
    assert_eq!(reused["outcome"]["__typename"], "OperationIdReused");
    assert_eq!(side.subbanks().len(), 2);

    // 読んだあとに版が進んでいたら、当てない。
    let stale = side.send(
        "range",
        json!({
            "baseRevision": before, "subbank": id, "range": { "low": 40, "high": 50 },
        }),
    );
    assert_eq!(
        stale["outcome"]["__typename"], "RevisionConflict",
        "{stale}"
    );
    assert_eq!(stale["outcome"]["expected"], json!(before));
    assert_eq!(stale["outcome"]["actual"], json!(side.revision()));
    assert_eq!(stale["receipt"]["commit"], "NOT_COMMITTED");
    assert!(!side.subbanks()[0].range_edited);

    let expired = side.send(
        "add",
        json!({ "lease": "開いていない貸与", "preset": "single", "tone": 65 }),
    );
    assert_eq!(expired["outcome"]["__typename"], "ProjectLeaseExpired");
    assert_eq!(expired["receipt"]["commit"], "NOT_STARTED");
    assert_eq!(side.subbanks().len(), 2);

    side.close();
}

/// 枠は台帳に入ったが、音高のフォルダを作れなかった。
#[test]
fn 確定したあとで失敗した意図は_送り直しても2回当てない() {
    let side = Side::new("committed-failure");
    let audio = side.studio(|s| s.project_dir().expect("開いている").audio_dir());
    // 同じ名前のファイルがあると、フォルダを作れない。
    let blocker = audio.join(koeru_core::tone::name(67));
    std::fs::create_dir_all(&audio).expect("作れる");
    std::fs::write(&blocker, b"").expect("書ける");

    let input = json!({
        "operationId": koeru_runtime::OperationId::generate().as_str(),
        "preset": "single", "tone": 67,
    });
    let first = side.send("add", input.clone());
    assert_eq!(first["outcome"]["__typename"], "StorageProblem", "{first}");
    assert_eq!(first["outcome"]["code"], "subbank.io");
    assert_eq!(first["outcome"]["commit"], "COMMITTED");
    assert_eq!(first["receipt"]["commit"], "COMMITTED");
    assert_eq!(first["receipt"]["revision"], json!(side.revision()));
    assert_eq!(side.subbanks().len(), 2);

    std::fs::remove_file(&blocker).expect("消せる");
    let again = side.send("add", input.clone());
    assert_eq!(again["outcome"], first["outcome"]);
    assert_eq!(again["receipt"]["replayed"], true);
    assert_eq!(again["receipt"]["revision"], first["receipt"]["revision"]);

    let mut other = input;
    other["tone"] = json!(69);
    let reused = side.send("add", other);
    assert_eq!(reused["outcome"]["__typename"], "OperationIdReused");
    assert_eq!(side.subbanks().len(), 2);

    side.close();
}
