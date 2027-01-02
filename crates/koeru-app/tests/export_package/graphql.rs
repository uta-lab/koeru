//! 配布の操作を、`Studio` の手と GraphQL の両方から当てて、同じ結果になることを見る
//! （`DEC-XA52CJ`、`DEC-NWRM7M`）。
//!
//! 同じ手順で録った音源を2つ置き、片方には `Studio` の手を、もう片方には画面と同じ IPC で
//! operation を当てる。 断るときの code と文はここに固定する。 画面はそれをそのまま出す。

use std::path::PathBuf;

use koeru_app_lib::Studio;
use koeru_app_lib::commands::AppState;
use koeru_app_lib::error::AppError;
use koeru_app_lib::studio::{DistributionDenied, PackagedSubbankChange, ReviseDistribution};
use koeru_core::text::TextEncoding;
use koeru_failure::Class;
use koeru_model::id::{DistributionId, SubbankId};
use koeru_runtime::distribution::DistributionRefusal;
use serde_json::{Value, json};
use tauri::test::MockRuntime;
use tauri::{App, Manager as _, WebviewWindow};

use super::{entry_names, library};
use crate::support;

const DISTRIBUTION: &str = "fragment D on Distribution {
  id name archiveName terms draftVersion rowsChangedSinceRelease
  subbanks {
    subbank {
      id voiceColor method preset tone { midi name }
      toneRange { low { midi name } high { midi name } edited }
      progress { recordedRows rows remainingSeconds } hasTakes
    }
    toneRange { low { midi name } high { midi name } edited }
  }
  uncovered { voiceColor low { midi name } high { midi name } }
  releases { ...V }
}
fragment V on Release {
  id distribution version method aliasCount validation archiveName releasedAt
}";

const PROBLEM: &str = "... on Problem { code class commit actions message }";
const INVALID: &str = "... on InvalidRequest { violations { field code } }";

fn operations() -> Value {
    let intent = |field: &str, input: &str, answer: &str, rest: &str| {
        format!(
            "mutation M($input: {input}!) {{ r: {field}(input: $input) {{
               outcome {{ __typename {answer} {PROBLEM} }} }} }} {rest}"
        )
    };
    json!({
        "facet": format!("query F($lease: ProjectLease!) {{ project(lease: $lease) {{
            ... on Project {{ revision distribution {{
              settings {{ distributionName profile author version terms }}
              distributions {{ ...D }}
              readiness {{
                mayExport availableProfiles fileCount aliasCount exportableMethods
                requiredTableKnown settingsReviewed missingTargets {{ renderedAlias }}
                findings {{ code file alias row detail }}
              }}
              contents {{ name bytes }}
            }} }} }} }} {DISTRIBUTION}"),
        "save": intent("saveDistributionSettings", "SaveDistributionSettingsInput", INVALID, ""),
        "duplicate": intent("duplicateDistribution", "DuplicateDistributionInput",
            "... on DistributionAdded { distribution { ...D } }", DISTRIBUTION),
        "revise": intent("reviseDistribution", "ReviseDistributionInput",
            &format!("... on DistributionRevised {{ distribution {{ ...D }} }}
                      ... on DistributionConflict {{ existing }} {INVALID}"), DISTRIBUTION),
        "remove": intent("removeDistribution", "RemoveDistributionInput",
            "... on DistributionRemoved { distribution }", ""),
        "prepare": intent("prepareExport", "PrepareExportInput",
            "... on ExportPrepared { plan { id version aliasCount fileCount } }
             ... on ExportBlocked { readiness { mayExport } }", ""),
        "commit": intent("commitExport", "CommitExportInput",
            "... on ReleasePublished { release {
               id distribution version method aliasCount validation archiveName releasedAt } }", ""),
        "settings_file": intent("exportSettingsFile", "ExportSettingsFileInput",
            "... on SettingsFileExported { fileName entryCount }", ""),
    })
}

/// 開いた音源1つと、それを持つアプリ。
struct Side {
    root: PathBuf,
    app: App<MockRuntime>,
    window: WebviewWindow<MockRuntime>,
    lease: String,
}

impl Drop for Side {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

impl Side {
    /// 先頭 `rows` 行だけ録った音源を開く。
    fn new(rows: usize) -> Self {
        let root = library("graphql");
        let mut studio = Studio::open(root.join("library")).expect("ライブラリを開ける");
        let id = studio.create_project("こえるちゃん").expect("作れる");
        let (app, window) = support::app(&root, &operations());
        app.manage(AppState::new(studio));
        let state = app.state::<AppState>();
        state.open_project(id).expect("開ける");
        let lease = state
            .project_runtime()
            .expect("開いている")
            .lease()
            .to_string();
        let side = Self {
            root,
            app,
            window,
            lease,
        };
        side.studio(|s| {
            let all = s.rows_with_takes().expect("録音リストを引ける");
            for row in all.iter().take(rows) {
                s.seed_material_for_test(&row.row_id).expect("素材を置ける");
            }
        });
        side
    }

    fn studio<T>(&self, run: impl FnOnce(&mut Studio) -> T) -> T {
        run(&mut self.app.state::<AppState>().test_lock_studio())
    }

    fn facet(&self) -> Value {
        let response = support::execute(&self.window, "facet", json!({ "lease": self.lease }))
            .expect("応答が返ること");
        assert_eq!(response.get("errors"), None, "{response}");
        response["data"]["project"].clone()
    }

    /// 意図を1つ送り、答えの枝を返す。
    fn send(&self, operation: &str, mut input: Value) -> Value {
        input["lease"] = json!(self.lease);
        if operation != "prepare" {
            input["operationId"] = json!(koeru_runtime::OperationId::generate().as_str());
        }
        if operation == "revise" {
            input["baseRevision"] = self.facet()["revision"].clone();
        }
        let response = support::execute(&self.window, operation, json!({ "input": input }))
            .expect("応答が返ること");
        assert_eq!(response.get("errors"), None, "{response}");
        response["data"]["r"]["outcome"].clone()
    }

    fn distributions(&self) -> Value {
        self.facet()["distribution"]["distributions"].clone()
    }
}

/// 失敗の分類・確定の状態・次の手は、GraphQL では enum の名前（大文字）で運ぶ。 `AppError` の
/// 綴りへ揃える。 書き出した時刻は、2つの音源で違うので落とす。
fn comparable(mut v: Value) -> Value {
    fn walk(v: &mut Value) {
        match v {
            Value::Object(fields) => {
                fields.remove("releasedAt");
                for key in ["class", "commit", "actions"] {
                    match fields.get_mut(key) {
                        Some(Value::String(s)) => *s = s.to_lowercase(),
                        Some(Value::Array(all)) => all.iter_mut().for_each(|a| {
                            if let Value::String(s) = a {
                                *s = s.to_lowercase();
                            }
                        }),
                        _ => {}
                    }
                }
                fields.values_mut().for_each(walk);
            }
            Value::Array(all) => all.iter_mut().for_each(walk),
            _ => {}
        }
    }
    walk(&mut v);
    v
}

/// 断るときに GraphQL が答える枝。
fn problem(branch: &str, code: &'static str, class: Class, message: &'static str) -> Value {
    let e = serde_json::to_value(AppError::new(code, class, message)).expect("直列化できる");
    json!({
        "__typename": branch, "code": e["code"], "class": e["class"], "commit": e["outcome"],
        "actions": [e["action"]], "message": e["message"],
    })
}

fn invalid(field: &str, code: &str) -> Value {
    let mut v = problem(
        "InvalidRequest",
        "distribution.invalid_input",
        Class::InvalidInput,
        "この内容では受け付けられません。入力を確かめてください。",
    );
    v["violations"] = json!([{ "field": field, "code": code }]);
    v
}

fn unknown_distribution() -> Value {
    problem(
        "ReferenceNotFound",
        "distribution.unknown",
        Class::Conflict,
        "その配布物はもう無い",
    )
}

/// `Studio` が断った理由に対して、GraphQL が答える枝。
fn refusal(denied: DistributionDenied) -> Value {
    let rejected = |code, message| problem("ActionRejected", code, Class::Rejected, message);
    match denied {
        DistributionDenied::Invalid(v) => invalid(v.field, v.code),
        DistributionDenied::Refused(r) => match r {
            DistributionRefusal::UnknownDistribution => unknown_distribution(),
            DistributionRefusal::UnknownSubbank => {
                invalid("subbanks", "distribution.unknown_subbank")
            }
            DistributionRefusal::Conflict { existing } => {
                let mut v = problem(
                    "DistributionConflict",
                    "distribution.archive_name_taken",
                    Class::Conflict,
                    "そのフォルダ名は別の配布物が使っている",
                );
                v["existing"] = json!(existing.to_string());
                v
            }
            DistributionRefusal::LastOne => {
                rejected("distribution.last_one", "最後の1つの配布物は消せない")
            }
            DistributionRefusal::VersionTaken => rejected(
                "distribution.version_taken",
                "その番号は、この配布物でもう書き出している",
            ),
        },
    }
}

fn distribution_id(s: &str) -> DistributionId {
    DistributionId::new(s.parse().expect("番号"))
}

/// `reviseDistribution` の入力を、`Studio` の手へ渡す。
fn revise_with_studio(s: &mut Studio, input: &Value) -> Result<String, DistributionDenied> {
    let text = |key: &str| input[key].as_str();
    let flag = |key: &str| input[key].as_bool().unwrap_or(false);
    let midi = |v: &Value| i32::try_from(v.as_i64().expect("整数")).expect("MIDI");
    let members: Option<Vec<_>> = input["subbanks"].as_array().map(|all| {
        all.iter()
            .map(|m| PackagedSubbankChange {
                subbank: SubbankId::new(m["subbank"].as_str().expect("枠").parse().expect("番号")),
                range: m
                    .get("toneRange")
                    .map(|r| (midi(&r["low"]), midi(&r["high"]))),
            })
            .collect()
    });
    let change = ReviseDistribution {
        name: text("name"),
        archive_name: text("archiveName"),
        subbanks: members.as_deref(),
        terms: text("terms"),
        clear_terms: flag("clearTerms"),
        draft_version: text("draftVersion"),
        clear_draft_version: flag("clearDraftVersion"),
    };
    s.revise_distribution(
        distribution_id(text("distribution").expect("配布物")),
        &change,
    )
    .expect("台帳を書ける")
    .map(|d| d.id.to_string())
}

#[test]
fn 配布物の操作は_studio_の手と同じ結果になる() {
    let (old, new) = (Side::new(1), Side::new(1));
    // `done` は `Studio` の手の答え。 できたら配布物の識別子を持つ。
    let step = |operation: &str,
                input: Value,
                branch: &str,
                done: Result<String, DistributionDenied>|
     -> String {
        let got = new.send(operation, input.clone());
        let want = match done {
            Ok(id) if operation == "remove" => json!({ "__typename": branch, "distribution": id }),
            Ok(id) => {
                let listed = old.distributions();
                let listed = listed.as_array().expect("配列であること");
                let d = listed.iter().find(|d| d["id"] == json!(id)).expect("ある");
                json!({ "__typename": branch, "distribution": d })
            }
            Err(denied) => refusal(denied),
        };
        assert_eq!(
            comparable(got),
            comparable(want.clone()),
            "{operation} {input}"
        );
        assert_eq!(
            comparable(new.distributions()),
            comparable(old.distributions()),
            "{operation} {input}"
        );
        want["__typename"].as_str().expect("枝の名前").to_owned()
    };
    let duplicate = |source: &str| {
        let done = old
            .studio(|s| s.duplicate_distribution(distribution_id(source)))
            .expect("台帳を書ける")
            .map(|d| d.id.to_string());
        step(
            "duplicate",
            json!({ "source": source }),
            "DistributionAdded",
            done,
        )
    };
    let revise = |input: Value| {
        let done = old.studio(|s| revise_with_studio(s, &input));
        step("revise", input, "DistributionRevised", done)
    };
    let remove = |id: &str| {
        let done = old
            .studio(|s| s.remove_distribution(distribution_id(id)))
            .expect("台帳を書ける")
            .map(|()| id.to_owned());
        step(
            "remove",
            json!({ "distribution": id }),
            "DistributionRemoved",
            done,
        )
    };
    let ids = || -> Vec<String> {
        old.distributions()
            .as_array()
            .expect("配列であること")
            .iter()
            .map(|d| d["id"].as_str().expect("識別子").to_owned())
            .collect()
    };

    let first = ids()[0].clone();
    let subbank = old.distributions()[0]["subbanks"][0]["subbank"]["id"].clone();
    assert_eq!(duplicate(&first), "DistributionAdded");
    assert_eq!(duplicate("999"), "ReferenceNotFound");
    let copy = ids()[1].clone();
    for (input, branch) in [
        (
            json!({ "distribution": first, "archiveName": "koeru" }),
            "DistributionRevised",
        ),
        (
            json!({ "distribution": copy, "archiveName": "koeru" }),
            "DistributionConflict",
        ),
        (
            json!({ "distribution": copy, "name": "低い声", "terms": "改変可",
                    "draftVersion": "0.9",
                    "subbanks": [{ "subbank": subbank, "toneRange": { "low": 40, "high": 60 } }] }),
            "DistributionRevised",
        ),
        (
            json!({ "distribution": copy, "clearTerms": true, "clearDraftVersion": true }),
            "DistributionRevised",
        ),
        (
            json!({ "distribution": copy, "subbanks": [] }),
            "InvalidRequest",
        ),
        (
            json!({ "distribution": copy, "subbanks": [{ "subbank": "999" }] }),
            "InvalidRequest",
        ),
    ] {
        assert_eq!(revise(input.clone()), branch, "{input}");
    }
    // 読めない識別子は `Studio` まで届かない。 この版に無い配布物として答え、何も変えない。
    let before = new.distributions();
    let got = new.send("revise", json!({ "distribution": "読めない", "name": "x" }));
    assert_eq!(comparable(got), unknown_distribution());
    assert_eq!(new.distributions(), before);

    assert_eq!(remove(&copy), "DistributionRemoved");
    assert_eq!(remove(&copy), "ReferenceNotFound");
    assert_eq!(remove(&first), "ActionRejected");
}

#[test]
fn 書き出しは_studio_の手と同じ中身と記録を残す() {
    let (old, new) = (Side::new(usize::MAX), Side::new(usize::MAX));

    let view = old.studio(|s| {
        let mut d = s.package_settings().expect("読める");
        "koeru".clone_into(&mut d.distribution_name);
        d.author = Some("声の人".to_owned());
        d.terms = Some("改変可".to_owned());
        d.version = Some("1.2".to_owned());
        s.set_package_settings(&d).expect("保存できる");
        d
    });
    let settings = json!({
        "distributionName": "koeru", "profile": "BOTH", "author": "声の人", "terms": "改変可",
        "version": "1.2", "portraitOpacity": view.portrait_opacity,
    });
    let saved = new.send("save", json!({ "settings": settings }));
    assert_eq!(saved["__typename"], "DistributionSettingsSaved", "{saved}");

    let want = old.studio(|s| s.package_state().expect("読める"));
    let facet = new.facet()["distribution"].clone();
    let got = &facet["readiness"];
    assert_eq!(got["mayExport"], json!(true), "{got}");
    assert_eq!(got["mayExport"], json!(want.may_export()));
    assert_eq!(got["fileCount"], json!(want.file_count));
    assert_eq!(got["aliasCount"], json!(want.alias_count));
    assert_eq!(got["settingsReviewed"], json!(want.otos_ready));
    assert_eq!(got["missingTargets"], json!([]));
    let contents: Vec<_> = old
        .studio(|s| s.package_contents().expect("読める"))
        .into_iter()
        .map(|(name, bytes)| json!({ "name": name, "bytes": bytes }))
        .collect();
    assert_eq!(facet["contents"], json!(contents));

    // 2回書き出し、版の数え方も揃うことを見る。
    for _ in 0..2 {
        old.studio(|s| s.export_distribution(None, None, None))
            .expect("書き出せる")
            .expect("断られない");
        let prepared = new.send("prepare", json!({}));
        let done = new.send("commit", json!({ "plan": prepared["plan"]["id"] }));
        assert_eq!(done["__typename"], "ReleasePublished", "{done}");
        // 記録は新しい順に並ぶ。
        assert_eq!(
            comparable(done["release"].clone()),
            comparable(old.distributions()[0]["releases"][0].clone())
        );
    }
    assert_eq!(
        comparable(new.distributions()),
        comparable(old.distributions()),
        "書き出したあと"
    );

    // 記録は原音設定と規約の指紋も持つ。 時刻のほかが同じなら、同じ中身を包んでいる。
    let records = |side: &Side| {
        side.studio(|s| {
            let mut all = s.releases().expect("引ける");
            all.iter_mut().for_each(|r| r.released_at.clear());
            all
        })
    };
    assert_eq!(records(&new), records(&old));
    for record in records(&old) {
        let names = |side: &Side| {
            let exports = side.studio(|s| s.project_dir().expect("開いている").exports_dir());
            entry_names(&exports.join(&record.archive_name)).expect("読める")
        };
        assert_eq!(names(&new), names(&old));
    }
}

#[test]
fn 録りきっていない音源は_studio_の手と同じ理由で書き出せない() {
    let (old, new) = (Side::new(1), Side::new(1));
    let refused = old
        .studio(|s| s.export_distribution(None, None, None))
        .expect_err("断る");
    let blocked = new.send("prepare", json!({}));
    assert_eq!(blocked["__typename"], "ExportBlocked");
    assert_eq!(blocked["code"], refused.code);
    assert_eq!(blocked["message"], refused.to_string());
    assert_eq!(blocked["readiness"]["mayExport"], json!(false));

    let want = old.studio(|s| s.package_state().expect("読める"));
    let facet = new.facet()["distribution"].clone();
    let missing: std::collections::BTreeSet<_> = facet["readiness"]["missingTargets"]
        .as_array()
        .expect("配列であること")
        .iter()
        .map(|t| t["renderedAlias"].as_str().expect("綴り").to_owned())
        .collect();
    assert_eq!(missing, want.missing_aliases.into_iter().collect());
}

#[test]
fn 原音設定のファイルは_studio_の手と同じ中身で_1回だけ出る() {
    let (old, new) = (Side::new(1), Side::new(1));
    let export = || old.studio(|s| s.export_otos(TextEncoding::Cp932));
    let path = export().expect("書き出せる");
    let done = new.send("settings_file", json!({ "encoding": "CP932" }));
    assert_eq!(done["__typename"], "SettingsFileExported", "{done}");
    let name = done["fileName"].as_str().expect("名前");
    assert!(path.ends_with(name), "{}", path.display());

    let bytes = |side: &Side| {
        let audio = side.studio(|s| s.project_dir().expect("開いている").audio_dir());
        std::fs::read(audio.join(name)).expect("書いてある")
    };
    let written = bytes(&new);
    assert_eq!(written, bytes(&old));
    let lines = written.split(|b| *b == b'\n').filter(|l| !l.is_empty());
    assert_eq!(done["entryCount"], json!(lines.count()));

    let refused = export().expect_err("断る");
    let again = new.send("settings_file", json!({ "encoding": "CP932" }));
    assert_eq!(again["__typename"], "ActionRejected");
    assert_eq!(again["code"], refused.code);
    assert_eq!(again["message"], refused.to_string());
}
