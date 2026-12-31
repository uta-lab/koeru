//! 枠の意図を、旧いコマンドと GraphQL の両方から当てて、同じ結果になることを見る
//! （`DEC-SN979J`、`DEC-NWRM7M`）。
//!
//! 同じ手順で作った音源を2つ置き、片方にはコマンドを、もう片方には画面と同じ IPC で
//! operation を当てる。 1手ごとに、答えと枠の一覧を突き合わせる。

use std::path::PathBuf;

use koeru_app_lib::Studio;
use koeru_app_lib::commands::AppState;
use koeru_app_lib::commands::subbank as legacy;
use koeru_app_lib::studio::SubbankSummary;
use koeru_audio::DeviceId;
use koeru_core::db::Ledger;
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

/// 旧いコマンドと GraphQL の、対になる音源。
struct Pair {
    old: Side,
    new: Side,
}

/// 失敗の分類・確定の状態・次の手は、GraphQL では enum の名前（大文字）で、旧いコマンドでは
/// 小文字で運ぶ。 旧いコマンドの綴りへ揃える。
fn as_legacy(mut outcome: Value) -> Value {
    let lower = |v: &mut Value| {
        if let Value::String(s) = v {
            *s = s.to_lowercase();
        }
    };
    if let Some(fields) = outcome.as_object_mut() {
        for key in ["class", "commit"] {
            if let Some(v) = fields.get_mut(key) {
                lower(v);
            }
        }
        if let Some(Value::Array(actions)) = fields.get_mut("actions") {
            actions.iter_mut().for_each(lower);
        }
    }
    outcome
}

impl Pair {
    /// 1手当てて、答えと、そのあとの枠の一覧が同じことを見る。 答えの枝の名前を返す。
    fn step<P: serde::Serialize>(
        &self,
        operation: &str,
        input: Value,
        old: impl FnOnce(&App<MockRuntime>) -> koeru_app_lib::error::Result<P>,
    ) -> String {
        let old = old(&self.old.app).expect("コマンドが返ること");
        let old = serde_json::to_value(old).expect("直列化できる")["outcome"].clone();
        let new = self.new.send(operation, input.clone());
        assert_eq!(
            as_legacy(new["outcome"].clone()),
            old,
            "{operation} {input}"
        );
        assert_eq!(
            self.new.subbanks(),
            self.old.subbanks(),
            "{operation} {input}"
        );
        old["__typename"].as_str().expect("枝の名前").to_owned()
    }

    fn add(&self, color: Option<&str>, preset: &str, tone: i32, after: Option<&str>) -> String {
        self.step(
            "add",
            json!({ "voiceColor": color, "preset": preset, "tone": tone, "after": after }),
            |app| {
                legacy::add_subbank(
                    app.state(),
                    legacy::AddSubbankInput {
                        voice_color: color.map(str::to_owned),
                        preset: preset.to_owned(),
                        tone,
                        after: after.map(str::to_owned),
                    },
                )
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
            |app| {
                legacy::revise_subbank(
                    app.state(),
                    legacy::ReviseSubbankInput {
                        subbank: subbank.to_owned(),
                        voice_color: color.map(str::to_owned),
                        clear_voice_color: clear,
                        tone,
                        preset: preset.map(str::to_owned),
                    },
                )
            },
        )
    }

    fn reorder(&self, order: &[&str]) -> String {
        self.step("reorder", json!({ "order": order }), |app| {
            legacy::reorder_subbanks(
                app.state(),
                legacy::ReorderSubbanksInput {
                    order: order.iter().map(|s| (*s).to_owned()).collect(),
                },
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
            |app| {
                legacy::set_subbank_tone_range(
                    app.state(),
                    legacy::SetSubbankToneRangeInput {
                        subbank: subbank.to_owned(),
                        range: range.map(|(low, high)| legacy::ToneRangeInput { low, high }),
                    },
                )
            },
        )
    }

    fn remove(&self, subbank: &str, acknowledged: u32) -> String {
        self.step(
            "remove",
            json!({ "subbank": subbank, "acknowledgedTakes": acknowledged }),
            |app| {
                legacy::remove_subbank(
                    app.state(),
                    legacy::RemoveSubbankInput {
                        subbank: subbank.to_owned(),
                        acknowledged_takes: acknowledged,
                    },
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
fn 枠の意図は旧いコマンドと同じ結果になる() {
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
