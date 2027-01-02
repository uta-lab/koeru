//! 確認と編集の読みと意図（`review.graphql`、`editor.graphql`）。
//!
//! 固定を解いたあとの推定し直しは `koeru-app` で走る。 ここの口は印を外すところまで。

use std::sync::Arc;

use koeru_core::db::{ConfidenceParts, ReviewStateRow};
use koeru_graphql::OpenProjects as _;
use koeru_model::oto::Violation;
use koeru_model::review::{ReviewError, ReviewMode};
use koeru_runtime::ProjectLease;
use koeru_runtime::host::{commit, write, write_based};
use koeru_runtime::review::{
    self as runtime_review, EntryChange, EntryTarget, Hosted, Judged, ReviewHost, Validated, denied,
};
use serde_json::{Map, Value, json};

use super::takes::{ALIGNER, Recorded, oto, recorded};
use super::{Slot, operation_id};

pub(super) struct Fake(pub(super) Arc<Slot>);

impl Fake {
    fn runtime(&self) -> Arc<koeru_runtime::ProjectRuntime> {
        self.0.current().expect("開いていること")
    }
}

impl ReviewHost for Fake {
    fn change_entry(
        &self,
        lease: ProjectLease,
        base: &str,
        entry: &EntryTarget,
        change: EntryChange,
    ) -> Judged<Vec<Violation>> {
        let runtime = self.runtime();
        write_based(&mut *runtime.writer(&lease)?, Some(base), |l| {
            denied(runtime_review::change_entry(
                l,
                &entry.key.handle(),
                Some(entry.take_id),
                change,
            ))
        })
    }

    fn confirm_pending(&self, lease: ProjectLease, base: &str) -> Judged<usize> {
        let runtime = self.runtime();
        write_based(&mut *runtime.writer(&lease)?, Some(base), |l| {
            denied(runtime_review::confirm_pending(l))
        })
    }

    fn switch_mode(&self, lease: ProjectLease, to: ReviewMode) -> Hosted<Result<(), ReviewError>> {
        let runtime = self.runtime();
        write(&mut *runtime.writer(&lease)?, |l| {
            denied(runtime_review::switch_mode(l, to))
        })
    }

    fn validate(&self, lease: ProjectLease) -> Hosted<Validated> {
        let runtime = self.runtime();
        commit(
            &mut *runtime.writer(&lease)?,
            runtime_review::validate_entries,
        )
    }
}

const REVIEW: &str = "query Review($lease: ProjectLease!, $window: WindowInput!) {
  project(lease: $lease) {
    ... on Project {
      revision
      review {
        mode outdatedRows
        summary {
          pending blocked estimatedSeconds budgetSeconds exceedsBudget missing conflicting
          unestimated allowsSkipping reach mayExport
        }
        queue(window: $window) {
          total offset
          items {
            state confidence cause
            components { alignment sharpness prior acoustic }
            entry {
              id alias row
              boundaries {
                offset { position pinned }
                consonant { position pinned }
                cutoff { position pinned }
                preutterance { position pinned }
                overlap { position pinned }
              }
            }
          }
        }
      }
    }
  }
}";

const SESSION: &str = "query Session($lease: ProjectLease!, $session: EditingSessionId!) {
  project(lease: $lease) {
    ... on Project { editor { session(id: $session) { id mode unconstrained } } }
  }
}";

const BEGIN: &str = "mutation Begin($lease: ProjectLease!) {
  beginEditing(input: { lease: $lease }) {
    outcome {
      __typename
      ... on EditingBegan { session { id mode unconstrained } }
      ... on Problem { code commit }
    }
  }
}";

const END: &str = "mutation End($lease: ProjectLease!, $session: EditingSessionId!) {
  endEditing(input: { lease: $lease, session: $session }) {
    outcome { __typename ... on EditingEnded { session } ... on Problem { code commit } }
  }
}";

const CONFIRM: &str = "mutation Confirm($input: ConfirmEntryInput!) {
  confirmEntry(input: $input) {
    receipt { commit revision replayed }
    outcome {
      __typename
      ... on EntryConfirmed { entry { id } }
      ... on Problem { code class commit }
    }
  }
}";

const CONFIRM_PENDING: &str = "mutation ConfirmPending($input: ConfirmPendingEntriesInput!) {
  confirmPendingEntries(input: $input) {
    receipt { commit revision replayed }
    outcome {
      __typename
      ... on PendingEntriesConfirmed { confirmed }
      ... on Problem { code class commit }
    }
  }
}";

const SWITCH: &str = "mutation Switch($input: SwitchReviewModeInput!) {
  switchReviewMode(input: $input) {
    receipt { commit revision replayed }
    outcome {
      __typename
      ... on ReviewModeSwitched { mode }
      ... on Problem { code class commit }
    }
  }
}";

const RETAKE: &str = "mutation Retake($input: RequestRetakeInput!) {
  requestRetake(input: $input) {
    receipt { commit revision replayed }
    outcome {
      __typename
      ... on RetakeRequested { row { id } }
      ... on Problem { code class commit }
    }
  }
}";

const VALIDATE: &str = "mutation Validate($input: ValidateEntriesInput!) {
  validateEntries(input: $input) {
    receipt { commit revision replayed }
    outcome {
      __typename
      ... on EntriesValidated { repaired blocked }
      ... on Problem { code class commit }
    }
  }
}";

const MOVE: &str = "mutation Move($input: MoveBoundaryInput!) {
  moveBoundary(input: $input) {
    receipt { commit revision replayed }
    outcome {
      __typename
      ... on BoundaryMoved { entry { id } violations { code slots } }
      ... on Problem { code class commit }
      ... on RevisionConflict { expected actual }
    }
  }
}";

const REVERT: &str = "mutation Revert($input: RevertBoundaryInput!) {
  revertBoundary(input: $input) {
    receipt { commit revision replayed }
    outcome {
      __typename
      ... on BoundaryReverted { entry { id } }
      ... on Problem { code class commit }
    }
  }
}";

pub(super) fn operations() -> Map<String, Value> {
    [
        ("review", REVIEW),
        ("editing_session", SESSION),
        ("beginEditing", BEGIN),
        ("endEditing", END),
        ("confirmEntry", CONFIRM),
        ("confirmPendingEntries", CONFIRM_PENDING),
        ("switchReviewMode", SWITCH),
        ("requestRetake", RETAKE),
        ("validateEntries", VALIDATE),
        ("moveBoundary", MOVE),
        ("revertBoundary", REVERT),
    ]
    .into_iter()
    .map(|(name, document)| (name.to_owned(), json!(document)))
    .collect()
}

const SLOTS: [&str; 5] = ["offset", "consonant", "cutoff", "preutterance", "overlap"];

fn parts(sharpness: f64) -> ConfidenceParts {
    ConfidenceParts {
        path: None,
        sharpness,
        prior: 1.0,
        acoustic: 1.0,
    }
}

/// 確信度の違う3件を持つテイク。 `kana[0]` は分岐不一致、`kana[1]` は確信度が低い、
/// `kana[2]` は確定済み。
fn estimated(tag: &str) -> Recorded {
    let r = recorded(tag);
    r.ledger(|l| {
        for (at, sharpness, state) in [
            (0, 0.9, "in_queue"),
            (1, 0.25, "in_queue"),
            (2, 0.5, "auto_confirmed"),
        ] {
            let kana = &r.kana[at];
            let o = oto(100.0 * (at as f64 + 1.0));
            l.put_oto(r.take, kana, &o, sharpness, Some(&parts(sharpness)), false)
                .expect("書けること");
            l.put_review_entry(r.take, kana, &model(&o), state, [false; 5])
                .expect("書けること");
        }
        l.set_branch_mismatch(r.take, &r.kana[0], true)
            .expect("書けること");
    });
    r.fingerprint(ALIGNER);
    r
}

fn model(o: &koeru_core::db::koeru_oto::Oto) -> koeru_core::oto::Oto {
    koeru_core::oto::Oto {
        offset_ms: o.offset_ms,
        consonant_ms: o.consonant_ms,
        cutoff_ms: o.cutoff_ms,
        preutterance_ms: o.preutterance_ms,
        overlap_ms: o.overlap_ms,
    }
}

impl Recorded {
    fn lease(&self) -> String {
        self.runtime.lease().to_string()
    }

    fn project(&self) -> Value {
        let response = self.f.run(
            "review",
            json!({ "lease": self.lease(), "window": { "offset": 0, "limit": 100 } }),
        );
        assert_eq!(response.get("errors"), None, "{response}");
        response["data"]["project"].clone()
    }

    fn revision(&self) -> Value {
        self.project()["revision"].clone()
    }

    /// 仮名のエントリの、確認の列の1件。
    fn item(&self, at: usize) -> Value {
        let items = self.project()["review"]["queue"]["items"].clone();
        items
            .as_array()
            .expect("配列")
            .iter()
            .find(|i| i["entry"]["alias"] == json!(self.kana[at]))
            .expect("列にある")
            .clone()
    }

    fn entry_id(&self, at: usize) -> String {
        format!("{}/cv:{}", self.take, self.kana[at])
    }

    fn begin(&self) -> String {
        let response = self.f.run("beginEditing", json!({ "lease": self.lease() }));
        let session = &response["data"]["beginEditing"]["outcome"]["session"];
        assert_eq!(session["mode"], "NORMAL", "{response}");
        assert_eq!(session["unconstrained"], false);
        session["id"].as_str().expect("識別子").to_owned()
    }

    /// `input` に貸与と操作の識別子を足して走らせ、payload を返す。
    fn mutate(&self, field: &str, mut input: Value) -> Value {
        let object = input.as_object_mut().expect("オブジェクト");
        object.insert("lease".to_owned(), json!(self.lease()));
        object
            .entry("operationId")
            .or_insert_with(|| json!(operation_id()));
        let response = self.f.run(field, json!({ "input": input }));
        assert_eq!(response.get("errors"), None, "{response}");
        response["data"][field].clone()
    }

    fn move_to(&self, session: &str, at: usize, slot: &str, position: i64) -> Value {
        json!({
            "session": session, "baseRevision": self.revision(), "entry": self.entry_id(at),
            "slot": slot, "position": position, "gesture": "DRAG",
        })
    }
}

fn positions(item: &Value) -> [i64; 5] {
    SLOTS.map(|slot| {
        item["entry"]["boundaries"][slot]["position"]
            .as_i64()
            .expect("整数")
    })
}

fn pinned(item: &Value) -> [bool; 5] {
    SLOTS.map(|slot| {
        item["entry"]["boundaries"][slot]["pinned"]
            .as_bool()
            .expect("真偽")
    })
}

/// 何も書かずに、この型と code で断ったこと。
#[track_caller]
fn assert_refused(payload: &Value, typename: &str, code: &str) {
    let outcome = &payload["outcome"];
    assert_eq!(outcome["__typename"], typename, "{payload}");
    assert_eq!(outcome["code"], code, "{payload}");
    assert_eq!(payload["receipt"]["commit"], "NOT_COMMITTED", "{payload}");
}

#[test]
fn 確認の列は不一致が先で_済んだものが後ろに並ぶ() {
    let r = estimated("review-queue");
    let project = r.project();
    let review = &project["review"];
    assert_eq!(review["mode"], "INDIVIDUAL");
    assert_eq!(review["outdatedRows"], json!([]));
    // 行が持つはずの綴りが揃っていないので、足りない行に数える。
    assert_eq!(
        review["summary"],
        json!({
            "pending": 2, "blocked": 0, "estimatedSeconds": 20, "budgetSeconds": 300,
            "exceedsBudget": false, "missing": 1, "conflicting": 0, "unestimated": 0,
            "allowsSkipping": false, "reach": review["summary"]["reach"], "mayExport": false,
        })
    );
    assert_eq!(review["queue"]["total"], 3);
    let items = review["queue"]["items"].as_array().expect("配列");
    let got: Vec<_> = items
        .iter()
        .map(|i| json!([i["entry"]["alias"], i["state"], i["confidence"], i["cause"]]))
        .collect();
    assert_eq!(
        got,
        [
            json!([r.kana[0], "IN_QUEUE", 0.9, "BRANCH_MISMATCH"]),
            json!([r.kana[1], "IN_QUEUE", 0.25, "SHARPNESS"]),
            json!([r.kana[2], "AUTO_CONFIRMED", 0.5, null]),
        ]
    );
    assert_eq!(
        items[0]["components"],
        json!({ "alignment": null, "sharpness": 0.9, "prior": 1.0, "acoustic": 1.0 })
    );
    assert_eq!(items[0]["entry"]["id"], json!(r.entry_id(0)));
    assert_eq!(items[0]["entry"]["row"], json!(r.row));
}

#[test]
fn 窓の外の確認は返さず_件数は全部を数える() {
    let r = estimated("review-window");
    let response = r.f.run(
        "review",
        json!({ "lease": r.lease(), "window": { "offset": 1, "limit": 1 } }),
    );
    let queue = &response["data"]["project"]["review"]["queue"];
    assert_eq!(queue["total"], 3, "{response}");
    assert_eq!(queue["offset"], 1);
    let items = queue["items"].as_array().expect("配列");
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["entry"]["alias"], json!(r.kana[1]));
}

#[test]
fn 今のアライナで作っていない行は古い推定に出る() {
    let r = estimated("review-outdated");
    r.fingerprint("別のアライナ");
    assert_eq!(r.project()["review"]["outdatedRows"], json!([r.row]));
}

#[test]
fn 閉じた区間の操作は当てず_閉じる前の送り直しには答える() {
    let r = estimated("editing-session");
    let session = r.begin();
    let read = |id: &str| {
        let response = r.f.run(
            "editing_session",
            json!({ "lease": r.lease(), "session": id }),
        );
        assert_eq!(response.get("errors"), None, "{response}");
        response["data"]["project"]["editor"]["session"].clone()
    };
    assert_eq!(
        read(&session),
        json!({ "id": session, "mode": "NORMAL", "unconstrained": false })
    );
    assert_eq!(read("区間ではない"), Value::Null);

    let mut input = r.move_to(&session, 0, "OFFSET", 4_500);
    input["operationId"] = json!(operation_id());
    let moved = r.mutate("moveBoundary", input.clone());
    assert_eq!(moved["outcome"]["__typename"], "BoundaryMoved", "{moved}");

    let end = |id: &str| {
        r.f.run("endEditing", json!({ "lease": r.lease(), "session": id }))["data"]["endEditing"]
            ["outcome"]
            .clone()
    };
    assert_eq!(
        end(&session),
        json!({ "__typename": "EditingEnded", "session": session })
    );
    for id in [session.as_str(), "区間ではない"] {
        assert_eq!(end(id)["__typename"], "EditingSessionEnded");
    }
    assert_eq!(read(&session), Value::Null);

    // 区間を閉じる前に確定したものは、同じ受領証を返す。
    let again = r.mutate("moveBoundary", input);
    assert_eq!(again["receipt"]["replayed"], true, "{again}");
    assert_eq!(again["receipt"]["revision"], moved["receipt"]["revision"]);

    let before = r.project();
    let base = before["revision"].clone();
    for (field, input) in [
        ("moveBoundary", r.move_to(&session, 0, "OFFSET", 9_000)),
        (
            "revertBoundary",
            json!({ "session": session, "baseRevision": base, "entry": r.entry_id(0), "slot": "OFFSET" }),
        ),
        (
            "confirmEntry",
            json!({ "session": session, "baseRevision": base, "entry": r.entry_id(0) }),
        ),
        (
            "confirmPendingEntries",
            json!({ "session": session, "baseRevision": base }),
        ),
    ] {
        assert_refused(
            &r.mutate(field, input),
            "EditingSessionEnded",
            "editor.session_ended",
        );
    }
    assert_eq!(r.project(), before);
}

#[test]
fn 切れた貸与では区間を開けも閉じもできない() {
    let r = estimated("editing-lease");
    let session = r.begin();
    for (field, variables) in [
        ("beginEditing", json!({ "lease": "切れた貸与" })),
        (
            "endEditing",
            json!({ "lease": "切れた貸与", "session": session }),
        ),
    ] {
        let response = r.f.run(field, variables);
        let outcome = &response["data"][field]["outcome"];
        assert_eq!(outcome["__typename"], "ProjectLeaseExpired", "{response}");
        assert_eq!(outcome["commit"], "NOT_STARTED");
    }
}

/// 左ブランクも含め、動かした値のほかは位置も固定も変わらない（`DEC-VGD9QK`）。
#[test]
fn 境界を動かすと_その値だけが動いて固定される() {
    for (at, slot) in SLOTS.iter().enumerate() {
        let r = estimated(&format!("move-{slot}"));
        let session = r.begin();
        let before = r.item(0);
        let mut want = positions(&before);
        want[at] += 133;
        let moved = r.mutate(
            "moveBoundary",
            r.move_to(&session, 0, &slot.to_uppercase(), want[at]),
        );
        assert_eq!(moved["receipt"]["commit"], "COMMITTED", "{moved}");
        assert_eq!(moved["receipt"]["revision"], r.revision());
        assert_eq!(moved["outcome"]["entry"]["id"], json!(r.entry_id(0)));
        let after = r.item(0);
        assert_eq!(positions(&after), want, "{slot}");
        assert_eq!(pinned(&after), std::array::from_fn(|i| i == at), "{slot}");
    }
}

#[test]
fn 制約に反する位置は_違反を添えて受け取る() {
    let r = estimated("move-violation");
    let session = r.begin();
    let moved = r.mutate("moveBoundary", r.move_to(&session, 0, "CONSONANT", 0));
    assert_eq!(moved["outcome"]["__typename"], "BoundaryMoved", "{moved}");
    assert_eq!(
        moved["outcome"]["violations"],
        json!([{ "code": "oto.negative_consonant", "slots": ["CONSONANT"] }])
    );
    assert_eq!(positions(&r.item(0))[1], 0);
}

#[test]
fn 古い版の編集と_指した先の無い編集は当てない() {
    let r = estimated("move-stale");
    let session = r.begin();
    let stale = r.move_to(&session, 0, "OFFSET", 4_500);
    let first = r.mutate("moveBoundary", r.move_to(&session, 1, "OFFSET", 9_000));
    assert_eq!(first["receipt"]["commit"], "COMMITTED", "{first}");

    let conflict = r.mutate("moveBoundary", stale.clone());
    assert_refused(&conflict, "RevisionConflict", "project.revision_conflict");
    assert_eq!(conflict["outcome"]["expected"], stale["baseRevision"]);
    assert_eq!(conflict["outcome"]["actual"], r.revision());

    for entry in [
        "識別子ではない",
        "999/cv:か",
        &format!("{}/cv:無い", r.take),
    ] {
        let mut input = r.move_to(&session, 0, "OFFSET", 4_500);
        input["entry"] = json!(entry);
        assert_refused(
            &r.mutate("moveBoundary", input.clone()),
            "ReferenceNotFound",
            "review.no_such_entry",
        );
        // 版が進んでいれば、無くなったのか古いのかを決めつけない。
        input["baseRevision"] = stale["baseRevision"].clone();
        assert_refused(
            &r.mutate("moveBoundary", input),
            "RevisionConflict",
            "project.revision_conflict",
        );
    }
}

/// 構造の鍵は録り直しても同じなので、前のテイクのエントリも今のキューに当たりうる。
#[test]
fn 採用していないテイクのエントリは動かさない() {
    let r = estimated("move-unadopted");
    let session = r.begin();
    let old = r.entry_id(0);
    let take = r.ledger(|l| {
        let take = super::takes::record(l, &r.row);
        l.put_oto(take, &r.kana[0], &oto(50.0), 1.0, Some(&parts(1.0)), false)
            .expect("書けること");
        take
    });
    let before = r.project();
    let mut input = r.move_to(&session, 0, "OFFSET", 4_500);
    input["entry"] = json!(old);
    assert_refused(
        &r.mutate("moveBoundary", input),
        "ReferenceNotFound",
        "review.no_such_entry",
    );
    assert_eq!(r.project(), before);
    let adopted = &before["review"]["queue"]["items"][0]["entry"]["id"];
    assert_eq!(*adopted, json!(format!("{take}/cv:{}", r.kana[0])));
}

#[test]
fn 一件を確定でき_二度目は断る() {
    let r = estimated("confirm");
    let session = r.begin();
    let input =
        || json!({ "session": session, "baseRevision": r.revision(), "entry": r.entry_id(1) });
    let done = r.mutate("confirmEntry", input());
    assert_eq!(
        done["outcome"]["entry"]["id"],
        json!(r.entry_id(1)),
        "{done}"
    );
    assert_eq!(done["receipt"]["commit"], "COMMITTED");
    assert_eq!(r.item(1)["state"], "AUTO_CONFIRMED");
    assert_refused(
        &r.mutate("confirmEntry", input()),
        "ActionRejected",
        "review.wrong_state",
    );
}

#[test]
fn 固定していない値は推定へ戻せない() {
    let r = estimated("revert");
    let session = r.begin();
    let input = || {
        json!({
            "session": session, "baseRevision": r.revision(), "entry": r.entry_id(0),
            "slot": "CUTOFF",
        })
    };
    assert_refused(
        &r.mutate("revertBoundary", input()),
        "ActionRejected",
        "review.not_pinned",
    );
    r.mutate("moveBoundary", r.move_to(&session, 0, "CUTOFF", 20_000));
    let reverted = r.mutate("revertBoundary", input());
    assert_eq!(
        reverted["outcome"]["entry"]["id"],
        json!(r.entry_id(0)),
        "{reverted}"
    );
    assert_eq!(pinned(&r.item(0)), [false; 5]);
}

#[test]
fn 録り直しを頼むと_推定の無いエントリになる() {
    let r = estimated("retake");
    let input = |at: usize| json!({ "baseRevision": r.revision(), "entry": r.entry_id(at) });
    let done = r.mutate("requestRetake", input(0));
    assert_eq!(done["outcome"]["row"]["id"], json!(r.row), "{done}");
    let item = r.item(0);
    assert_eq!(item["state"], "NOT_ESTIMATED");
    assert_eq!(item["confidence"], Value::Null);
    assert_eq!(item["components"], Value::Null);
    assert_refused(
        &r.mutate("requestRetake", input(2)),
        "ActionRejected",
        "review.wrong_state",
    );
}

#[test]
fn まとめて確定できるのは_個別確認をやめたあとだけ() {
    let r = estimated("pending");
    let session = r.begin();
    let input = || json!({ "session": session, "baseRevision": r.revision() });
    assert_refused(
        &r.mutate("confirmPendingEntries", input()),
        "ActionRejected",
        "review.wrong_state",
    );
    for (mode, code) in [
        ("BATCH", "review.budget_not_exceeded"),
        ("SUGGEST_RERECORD", "review.budget_not_exceeded"),
        ("INDIVIDUAL", "review.wrong_state"),
    ] {
        assert_refused(
            &r.mutate("switchReviewMode", json!({ "mode": mode })),
            "ActionRejected",
            code,
        );
    }
    r.ledger(|l| {
        l.put_review_state(&ReviewStateRow {
            mode: "batch".to_owned(),
            over_budget: true,
            exported: false,
        })
    })
    .expect("書けること");
    let done = r.mutate("confirmPendingEntries", input());
    assert_eq!(
        done["outcome"],
        json!({ "__typename": "PendingEntriesConfirmed", "confirmed": 2 })
    );
    let review = r.project()["review"].clone();
    assert_eq!(review["mode"], "BATCH");
    assert_eq!(review["summary"]["pending"], 0);
}

#[test]
fn 検証は直した件数と_止めたエントリの識別子を返す() {
    let r = estimated("validate");
    r.ledger(|l| {
        // 子音部が先行発声より短い。 `kana[1]` は直せて、`kana[2]` は固定なので直せない。
        for (at, state, pins) in [
            (1, "in_queue", [false; 5]),
            (2, "auto_confirmed", [false, true, false, false, false]),
        ] {
            let broken = koeru_core::oto::Oto {
                consonant_ms: 10.0,
                ..model(&oto(100.0))
            };
            l.put_review_entry(r.take, &r.kana[at], &broken, state, pins)
                .expect("書けること");
        }
    });
    let done = r.mutate("validateEntries", json!({}));
    assert_eq!(
        done["outcome"],
        json!({
            "__typename": "EntriesValidated", "repaired": 1, "blocked": [r.entry_id(2)],
        })
    );
    assert_eq!(done["receipt"]["commit"], "COMMITTED");
    assert_eq!(r.item(2)["state"], "BLOCKED");
    assert_eq!(r.project()["review"]["summary"]["blocked"], 1);
    // 直すものが残っていなければ、何も書かない。
    let again = r.mutate("validateEntries", json!({}));
    assert_eq!(again["receipt"]["commit"], "NOT_COMMITTED", "{again}");
    assert_eq!(again["outcome"]["repaired"], 0);
}
