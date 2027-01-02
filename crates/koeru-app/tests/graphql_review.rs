//! 確認と編集の意図を、[`Studio`] の操作と GraphQL の両方から当てて、同じ結果になることを見る
//! （`DEC-NWRM7M`）。
//!
//! 推定まで済ませた音源を2つに写し、片方には `Studio` を、もう片方には画面と同じ IPC で
//! operation を当てる。 1手ごとに、台帳から読み直した確認の列をビットまで突き合わせる。
//!
//! 左ブランクを動かす操作だけは結果が違う（`DEC-VGD9QK`）。 `Studio` は相対の数を残し、
//! GraphQL はほかの値の位置を残す。 そこは別の試験で見る。
//!
//! `Studio::open` が MFA のモデルを読むので、書いていない OS 向けの組み立てでは動かない
//! （`DEC-281C1R`）。 `tests/analysis_jobs.rs` と同じくモジュールごと外す。

#![cfg(all(target_os = "macos", not(koeru_force_unsupported_backend)))]
#![cfg(feature = "test-hooks")]

mod support;

use std::path::{Path, PathBuf};

use koeru_app_lib::Studio;
use koeru_app_lib::commands::AppState;
use koeru_app_lib::error::AppError;
use koeru_app_lib::studio::ReviewItem;
use koeru_audio::wav::MASTER_RATE_HZ;
use koeru_core::db::Ledger;
use koeru_core::oto::Oto;
use koeru_model::review::Slot;
use koeru_runtime::review::ms_of;
use serde_json::{Value, json};
use tauri::test::MockRuntime;
use tauri::{App, Manager as _, WebviewWindow};
use uuid::Uuid;

fn operations() -> Value {
    const PROBLEM: &str = "... on Problem { code message }";
    let mutation = |name: &str, done: &str| {
        let input = format!("{}{}Input", name[..1].to_uppercase(), &name[1..]);
        format!(
            "mutation M($input: {input}!) {{ r: {name}(input: $input) {{
              receipt {{ commit revision }} outcome {{ __typename {done} {PROBLEM} }} }} }}"
        )
    };
    json!({
        "review": "query R($lease: ProjectLease!, $window: WindowInput!) {
            project(lease: $lease) { ... on Project { revision review {
              outdatedRows
              queue(window: $window) { items { entry { id alias boundaries {
                offset { position } consonant { position } cutoff { position }
                preutterance { position } overlap { position } } } } }
            } } }
        }",
        "begin": "mutation B($input: BeginEditingInput!) { r: beginEditing(input: $input) {
            outcome { ... on EditingBegan { session { id } } } } }",
        "moveBoundary": mutation("moveBoundary", "... on BoundaryMoved { violations { code } }"),
        "revertBoundary": mutation("revertBoundary", ""),
        "confirmEntry": mutation("confirmEntry", ""),
        "confirmPendingEntries":
            mutation("confirmPendingEntries", "... on PendingEntriesConfirmed { confirmed }"),
        "switchReviewMode": mutation("switchReviewMode", ""),
        "requestRetake": mutation("requestRetake", ""),
        "validateEntries":
            mutation("validateEntries", "... on EntriesValidated { repaired blocked }"),
    })
}

/// モーラごとに「雑音の子音 + 倍音のある母音」を並べた合成音。 乱数は使わない。
fn voice(moras: usize) -> Vec<f32> {
    let rate = f64::from(MASTER_RATE_HZ);
    let silence = (0.4 * rate) as usize;
    let mut seed: u32 = 12345;
    let mut noise = || {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (seed >> 8) as f32 / 8_388_608.0 - 1.0
    };
    let mut out = vec![0.0_f32; silence];
    for m in 0..moras {
        let consonant = (0.10 * rate) as usize;
        for i in 0..consonant {
            out.push(noise() * (i as f32 / consonant as f32).min(1.0) * 0.15);
        }
        let vowel = (0.28 * rate) as usize;
        let f = 180.0 * (1.0 + 0.02 * m as f64);
        for i in 0..vowel {
            let t = i as f64 / rate;
            let env = (i as f64 / vowel as f64 * std::f64::consts::PI).sin();
            let v: f64 = (1..=6)
                .map(|h| (2.0 * std::f64::consts::PI * f * f64::from(h) * t).sin() / f64::from(h))
                .sum();
            out.push((v * env * 0.3) as f32);
        }
        out.extend(std::iter::repeat_n(0.0_f32, (0.06 * rate) as usize));
    }
    out.extend(std::iter::repeat_n(0.0_f32, silence));
    out
}

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).expect("作れること");
    for entry in std::fs::read_dir(from).expect("読めること") {
        let entry = entry.expect("読めること");
        let to = to.join(entry.file_name());
        if entry.file_type().expect("読めること").is_dir() {
            copy_dir(&entry.path(), &to);
        } else {
            std::fs::copy(entry.path(), to).expect("写せること");
        }
    }
}

/// 台帳が持つ5値をビットで。
fn bits(o: &Oto) -> [u64; 5] {
    Slot::ALL.map(|s| s.get(o).to_bits())
}

/// 同じ台帳から始めた、旧い操作の側と GraphQL の側。
struct Pair {
    root: PathBuf,
    old: Studio,
    app: App<MockRuntime>,
    window: WebviewWindow<MockRuntime>,
    lease: String,
    session: String,
    /// 1つのテイクの長さ（標本）。
    frames: u64,
}

impl Pair {
    /// `seed` が作った音源を2つに写して開く。 写すのは閉じてから。
    fn new(tag: &str, seed: impl FnOnce(&mut Studio, &Path)) -> Self {
        let root =
            std::env::temp_dir().join(format!("koeru-graphql-review-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let origin = root.join("origin");
        let id: Uuid = {
            let mut studio = Studio::open(origin.clone()).expect("ライブラリを開ける");
            let id = studio.create_project("試験").expect("作れる");
            studio.open_project(id).expect("開ける");
            let db = studio.runtime().expect("開いている").dir().db_path();
            seed(&mut studio, &db);
            id
        };
        copy_dir(&origin, &root.join("old"));
        copy_dir(&origin, &root.join("library"));

        let mut old = Studio::open(root.join("old")).expect("ライブラリを開ける");
        old.open_project(id).expect("開ける");
        let (app, window) = support::app(&root, &operations());
        let studio = Studio::open(root.join("library")).expect("ライブラリを開ける");
        app.manage(AppState::new(studio));
        let state = app.state::<AppState>();
        state.open_project(id).expect("開ける");
        let runtime = state.project_runtime().expect("開いている");
        let lease = runtime.lease().to_string();
        let frames = runtime
            .writer(runtime.lease())
            .expect("読めること")
            .adopted_otos()
            .expect("読めること")
            .first()
            .map_or(0, |e| u64::try_from(e.frames).expect("負でない"));
        let mut pair = Self {
            root,
            old,
            app,
            window,
            lease,
            session: String::new(),
            frames,
        };
        let began = pair.run("begin", json!({ "input": { "lease": pair.lease } }));
        pair.session = began["r"]["outcome"]["session"]["id"]
            .as_str()
            .expect("区間が開くこと")
            .to_owned();
        pair.assert_same("はじめ");
        pair
    }

    /// 合成音を1行録った音源。
    fn recorded(tag: &str) -> Self {
        Self::new(tag, |studio, _| {
            let row = studio.rows_with_takes().expect("引ける")[0].row_id.clone();
            let take = studio.test_derive_take(&row, voice).expect("確定できる");
            assert!(take.followup.is_none(), "{:?}", take.followup);
        })
    }

    fn run(&self, operation: &str, variables: Value) -> Value {
        let response =
            support::execute(&self.window, operation, variables).expect("応答が返ること");
        assert_eq!(response.get("errors"), None, "{response}");
        response["data"].clone()
    }

    fn project(&self) -> Value {
        let variables = json!({ "lease": self.lease, "window": { "offset": 0, "limit": 1000 } });
        self.run("review", variables)["project"].clone()
    }

    fn entry(&self, alias: &str) -> Value {
        let items = self.project()["review"]["queue"]["items"].clone();
        items
            .as_array()
            .expect("配列")
            .iter()
            .map(|i| &i["entry"])
            .find(|e| e["alias"] == alias)
            .expect("列にあること")
            .clone()
    }

    fn positions(&self, alias: &str) -> [i64; 5] {
        let entry = self.entry(alias);
        Slot::ALL.map(|s| {
            entry["boundaries"][slot_field(s)]["position"]
                .as_i64()
                .expect("整数")
        })
    }

    /// 意図を1つ送る。 貸与・区間・識別子・版は、要る入力にだけ足す。
    fn send(&self, operation: &str, mut input: Value) -> Value {
        let fields = input.as_object_mut().expect("オブジェクト");
        fields.insert("lease".to_owned(), json!(self.lease));
        fields.insert(
            "operationId".to_owned(),
            json!(koeru_runtime::OperationId::generate().as_str()),
        );
        if !matches!(operation, "switchReviewMode" | "validateEntries") {
            let revision = self.project()["revision"].clone();
            fields.insert("baseRevision".to_owned(), revision);
            if operation != "requestRetake" {
                fields.insert("session".to_owned(), json!(self.session));
            }
        }
        let answer = self.run(operation, json!({ "input": input }))["r"].clone();
        // 受領証の版は、推定し直したあとのものでも、読み直した版と同じ。
        assert_eq!(
            answer["receipt"]["revision"],
            self.project()["revision"],
            "{operation}: {answer}"
        );
        answer
    }

    fn new_items(&self) -> Vec<ReviewItem> {
        self.app
            .state::<AppState>()
            .test_lock_studio()
            .review_queue()
            .expect("読める")
    }

    fn old_item(&mut self, alias: &str) -> ReviewItem {
        let items = self.old.review_queue().expect("読める");
        items
            .into_iter()
            .find(|i| i.alias == alias)
            .expect("列にあること")
    }

    /// 確認の列と進み方が、値のビットまで同じ。
    #[track_caller]
    fn assert_same(&mut self, step: &str) {
        let row = |i: &ReviewItem| {
            format!(
                "{} {} {:?} {:?} {:?} {:x} {}",
                i.alias,
                i.state,
                i.pinned,
                bits(&i.oto),
                i.cause,
                i.confidence.to_bits(),
                i.row_id
            )
        };
        let old: Vec<_> = self
            .old
            .review_queue()
            .expect("読める")
            .iter()
            .map(row)
            .collect();
        let new: Vec<_> = self.new_items().iter().map(row).collect();
        assert_eq!(old, new, "{step}");
        let summary = |s: &mut Studio| format!("{:?}", s.review_summary().expect("読める"));
        let new = summary(&mut self.app.state::<AppState>().test_lock_studio());
        assert_eq!(summary(&mut self.old), new, "{step}");
        // 開いている写しだけでなく、台帳も同じ。
        let stored = |path: PathBuf| {
            let mut l = Ledger::open(&path).expect("開ける");
            l.adopted_otos()
                .expect("読める")
                .into_iter()
                .map(|e| (e.take_id, e.alias, e.state, e.pinned, bits(&e.oto)))
                .collect::<Vec<_>>()
        };
        let old = self.old.runtime().expect("開いている").dir().db_path();
        let state = self.app.state::<AppState>();
        let new = state.project_runtime().expect("開いている").dir().db_path();
        assert_eq!(stored(old), stored(new), "{step}");
    }

    /// 旧い操作の答えと GraphQL の答えが同じ。 断りなら、code と文も同じ。
    #[track_caller]
    fn assert_answer(old: Result<(), AppError>, new: &Value, done: &str) {
        let outcome = &new["outcome"];
        match old {
            Ok(()) => assert_eq!(outcome["__typename"], done, "{new}"),
            Err(e) => {
                assert_eq!(outcome["__typename"], "ActionRejected", "{new}");
                assert_eq!(outcome["code"], e.code, "{new}");
                assert_eq!(outcome["message"], json!(e.message), "{new}");
            }
        }
    }

    /// 同じ位置へ動かす。 旧い側には、その位置を表す相対の数を渡す。
    fn move_both(&mut self, alias: &str, slot: Slot, position: i64) {
        let item = self.old_item(alias);
        let len_ms = ms_of(i64::try_from(self.frames).expect("収まる"));
        let value = slot.get(&item.oto.moved(slot, ms_of(position), len_ms));
        let old = self.old.edit_oto_value(&item.key, old_name(slot), value);
        let new = self.move_new(alias, slot, position);
        Self::assert_answer(old, &new, "BoundaryMoved");
    }

    fn move_new(&self, alias: &str, slot: Slot, position: i64) -> Value {
        self.send(
            "moveBoundary",
            json!({
                "entry": self.entry(alias)["id"], "slot": slot_enum(slot),
                "position": position, "gesture": "DRAG",
            }),
        )
    }

    fn revert_both(&mut self, alias: &str, slot: Slot) {
        let key = self.old_item(alias).key;
        let old = self.old.revert_oto_value(&key, old_name(slot));
        let new = self.revert_new(alias, slot);
        Self::assert_answer(old, &new, "BoundaryReverted");
    }

    fn revert_new(&self, alias: &str, slot: Slot) -> Value {
        let input = json!({ "entry": self.entry(alias)["id"], "slot": slot_enum(slot) });
        self.send("revertBoundary", input)
    }

    fn close(self) {
        let root = self.root.clone();
        drop(self);
        let _ = std::fs::remove_dir_all(root);
    }
}

const fn slot_field(s: Slot) -> &'static str {
    match s {
        Slot::Offset => "offset",
        Slot::Consonant => "consonant",
        Slot::Cutoff => "cutoff",
        Slot::Preutterance => "preutterance",
        Slot::Overlap => "overlap",
    }
}

fn slot_enum(s: Slot) -> String {
    slot_field(s).to_uppercase()
}

/// `Studio` の手が受け取る名前。
fn old_name(s: Slot) -> &'static str {
    koeru_app_lib::review::slot_name(s)
}

/// 人が決めた値を守ることと、固定を解いて推定へ戻すこと（`INV-7GK2P2`, `INV-A5TE05`,
/// `ACC-12H7J2`）。
#[test]
fn 左ブランクを除く編集と取り消しは旧い操作と同じ台帳になる() {
    let mut p = Pair::recorded("edit");
    let aliases: Vec<String> = p.new_items().iter().map(|i| i.alias.clone()).collect();
    let (a, b) = (aliases[0].clone(), aliases[1].clone());
    let estimated = bits(&p.old_item(&a).oto);

    // 固定していない値は、どちらも同じ理由で断る。
    p.revert_both(&a, Slot::Consonant);
    p.assert_same("固定していない値を戻す");

    let moves = [
        (Slot::Consonant, 313),
        (Slot::Cutoff, -271),
        (Slot::Preutterance, 97),
        (Slot::Overlap, -45),
    ];
    for (slot, by) in moves {
        let before = p.old_item(&a);
        let at = p.positions(&a)[slot as usize] + by;
        p.move_both(&a, slot, at);
        p.assert_same(&format!("{slot:?} を動かす"));
        assert_eq!(p.positions(&a)[slot as usize], at);
        // 動かしていない値は、ビットも変わらない。
        let after = p.old_item(&a);
        for other in Slot::ALL.into_iter().filter(|o| *o != slot) {
            assert_eq!(
                other.get(&after.oto).to_bits(),
                other.get(&before.oto).to_bits(),
                "{slot:?} を動かして {other:?} が変わった"
            );
        }
    }
    let moved = bits(&p.old_item(&a).oto);

    // 1つ戻すと、その値だけが推定へ戻る。 残りの人の値は推定し直しても守られる。
    let mut want = moved;
    for (slot, _) in moves {
        p.revert_both(&a, slot);
        p.assert_same(&format!("{slot:?} を戻す"));
        want[slot as usize] = estimated[slot as usize];
        assert_eq!(bits(&p.old_item(&a).oto), want, "{slot:?}");
    }
    assert_eq!(want, estimated, "全部戻せば、推定したときの値");

    // 推定し直すのはテイクごと。 隣のエントリで人が決めた値にも触らない。
    let at = p.positions(&b)[Slot::Cutoff as usize] + 500;
    p.move_both(&b, Slot::Cutoff, at);
    let kept = p.old_item(&b);
    let at = p.positions(&a)[Slot::Overlap as usize] + 50;
    p.move_both(&a, Slot::Overlap, at);
    p.revert_both(&a, Slot::Overlap);
    p.assert_same("隣のエントリを戻す");
    let after = p.old_item(&b);
    assert_eq!(bits(&after.oto), bits(&kept.oto));
    assert_eq!(after.pinned, kept.pinned);
    p.close();
}

/// 左ブランクは、ほかの4つの位置を残す（`DEC-VGD9QK`）。
#[test]
fn 左ブランクを動かしても戻しても_ほかの値の位置は変わらない() {
    let mut p = Pair::recorded("offset");
    let alias = p.new_items()[0].alias.clone();
    let estimated = p.positions(&alias);

    // 人が決めた値も、位置のまま残る。
    let mut want = estimated;
    want[Slot::Consonant as usize] += 400;
    p.move_new(&alias, Slot::Consonant, want[1]);
    // 行き来を重ねても、丸めがたまって動かない。 2000 は先行発声も右ブランクも追い越すので、
    // 右ブランクの数え方（符号）が途中で入れ替わる。
    for by in [1, -1, 733, -1_001, 7, 2_000].repeat(5) {
        want[0] = estimated[0] + by;
        let moved = p.move_new(&alias, Slot::Offset, want[0]);
        assert_eq!(moved["outcome"]["__typename"], "BoundaryMoved", "{moved}");
        assert_eq!(p.positions(&alias), want, "{by}");
    }
    let item = &p.new_items()[0];
    assert_eq!(item.pinned, [true, true, false, false, false]);

    // ほかの値を戻しても、人が動かした左ブランクと、推定のままの3つは動かない。
    p.revert_new(&alias, Slot::Consonant);
    want[1] = estimated[1];
    assert_eq!(p.positions(&alias), want);

    // 左ブランクを戻すと、左ブランクだけが推定の位置へ戻る。
    want[3] += 120;
    p.move_new(&alias, Slot::Preutterance, want[3]);
    p.revert_new(&alias, Slot::Offset);
    want[0] = estimated[0];
    assert_eq!(p.positions(&alias), want);
    assert_eq!(p.new_items()[0].pinned, [false, false, false, true, false]);

    // 旧い操作は、画面を載せ替えるまで相対の数を残す。
    let before = p.old_item(&alias);
    p.old
        .edit_oto_value(
            &before.key,
            old_name(Slot::Offset),
            before.oto.offset_ms + 20.0,
        )
        .expect("直せる");
    let after = p.old_item(&alias);
    assert_eq!(bits(&after.oto)[1..], bits(&before.oto)[1..]);
    p.close();
}

#[test]
fn 一件の確定と録り直しは旧い操作と同じ台帳になる() {
    let mut p = Pair::recorded("confirm");
    let aliases: Vec<String> = p.new_items().iter().map(|i| i.alias.clone()).collect();
    // 2度目は、どちらも同じ理由で断る。
    for (operation, alias) in [
        ("confirmEntry", &aliases[0]),
        ("confirmEntry", &aliases[0]),
        ("requestRetake", &aliases[1]),
        ("requestRetake", &aliases[1]),
        ("requestRetake", &aliases[0]),
        ("confirmEntry", &aliases[1]),
    ] {
        let key = p.old_item(alias).key;
        let (old, done) = if operation == "confirmEntry" {
            (p.old.confirm_entry(&key), "EntryConfirmed")
        } else {
            (p.old.rerecord_entry(&key), "RetakeRequested")
        };
        let new = p.send(operation, json!({ "entry": p.entry(alias)["id"] }));
        Pair::assert_answer(old, &new, done);
        p.assert_same(operation);
    }
    // 推定していないエントリは動かせない。
    let at = p.positions(&aliases[1])[2];
    p.move_both(&aliases[1], Slot::Cutoff, at);
    p.assert_same("推定の無いエントリを動かす");
    p.close();
}

/// 行をいくつか埋めて、置いた原音設定を全部 `state` にする。
fn seeded(studio: &mut Studio, db: &Path, rows: usize, state: &str) {
    let ids: Vec<String> = studio
        .rows_with_takes()
        .expect("引ける")
        .iter()
        .take(rows)
        .map(|r| r.row_id.clone())
        .collect();
    for id in &ids {
        studio.seed_material_for_test(id).expect("置ける");
    }
    let mut l = Ledger::open(db).expect("開ける");
    for e in l.adopted_otos().expect("引ける") {
        l.set_oto_state(e.take_id, &e.alias, state).expect("書ける");
    }
}

#[test]
fn 個別確認をやめてまとめて確定するのは旧い操作と同じ() {
    // 1件 10 秒の見込みで、上限の5分を超える数を並べる。
    let mut p = Pair::new("batch", |s, db| seeded(s, db, 12, "in_queue"));
    let pending = p.old.review_summary().expect("読める").pending;
    assert!(pending > 30, "{pending}");

    let all = |p: &mut Pair| {
        let old = p.old.confirm_all_entries();
        let new = p.send("confirmPendingEntries", json!({}));
        if let Ok(n) = &old {
            assert_eq!(new["outcome"]["confirmed"], json!(n), "{new}");
        }
        Pair::assert_answer(old.map(drop), &new, "PendingEntriesConfirmed");
        p.assert_same("まとめて確定する");
    };
    all(&mut p);
    for (old, new) in [
        ("batch", "BATCH"),
        ("batch", "BATCH"),
        ("suggest_rerecord", "SUGGEST_RERECORD"),
    ] {
        let said = p.old.switch_review_mode(old);
        let answer = p.send("switchReviewMode", json!({ "mode": new }));
        Pair::assert_answer(said, &answer, "ReviewModeSwitched");
        p.assert_same(old);
    }
    all(&mut p);
    assert_eq!(p.old.review_summary().expect("読める").pending, 0);
    p.close();
}

#[test]
fn 検証は旧い操作と同じものを直し_同じものを止める() {
    let mut p = Pair::new("validate", |s, db| {
        seeded(s, db, 2, "auto_confirmed");
        let mut l = Ledger::open(db).expect("開ける");
        let entries = l.adopted_otos().expect("引ける");
        // 子音部が先行発声より短い。 固定した値は直せないので、止める側に回る。
        for (e, pinned) in entries.iter().zip([false, true]) {
            let broken = Oto {
                consonant_ms: 5.0,
                ..e.oto
            };
            let pins = [false, pinned, false, false, false];
            l.put_review_entry(e.take_id, &e.alias, &broken, "auto_confirmed", pins)
                .expect("書ける");
        }
    });
    for round in ["1度目", "2度目"] {
        let (fixed, blocked) = p.old.validate_otos().expect("検証できる");
        let new = p.send("validateEntries", json!({}));
        assert_eq!(new["outcome"]["repaired"], json!(fixed), "{round}: {new}");
        let ids: Vec<Value> = blocked.iter().map(|a| p.entry(a)["id"].clone()).collect();
        assert_eq!(new["outcome"]["blocked"], json!(ids), "{round}: {new}");
        assert_eq!(blocked.len(), 1, "{round}");
        p.assert_same(round);
    }
    p.close();
}

#[test]
fn 古い推定の行は旧い読みと同じ() {
    // `seed_material_for_test` は指紋を残さないので、確かめられない推定になる。
    let mut p = Pair::new("outdated", |s, db| seeded(s, db, 2, "auto_confirmed"));
    let old = p.old.stale_takes().expect("読める");
    assert_eq!(old.len(), 2);
    assert_eq!(p.project()["review"]["outdatedRows"], json!(old));
    p.close();
}
