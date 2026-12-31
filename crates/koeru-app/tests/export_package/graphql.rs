//! 配布の操作を、旧いコマンドと GraphQL の両方から当てて、同じ結果になることを見る
//! （`DEC-XA52CJ`、`DEC-NWRM7M`）。
//!
//! 同じ手順で録った音源を2つ置き、片方にはコマンドを、もう片方には画面と同じ IPC で
//! operation を当てる。

use std::path::PathBuf;

use koeru_app_lib::Studio;
use koeru_app_lib::commands::distribution as legacy;
use koeru_app_lib::commands::{self, AppState};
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

    fn state(&self) -> tauri::State<'_, AppState> {
        self.app.state()
    }
}

/// 失敗の分類・確定の状態・次の手は、GraphQL では enum の名前（大文字）で運ぶ。 旧いコマンドの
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

fn json_of(v: impl serde::Serialize) -> Value {
    serde_json::to_value(v).expect("直列化できる")
}

/// 旧いコマンドの一覧と、GraphQL の一覧が同じか。
fn assert_same_distributions(old: &Side, new: &Side, after: &str) {
    let want = json_of(legacy::distributions(old.state()).expect("読める"));
    let got = new.facet()["distribution"]["distributions"].clone();
    assert_eq!(comparable(got), comparable(want), "{after}");
}

#[test]
fn 配布物の操作は旧いコマンドと同じ結果になる() {
    let (old, new) = (Side::new(1), Side::new(1));
    let step = |operation: &str, input: Value, answer: Value| -> String {
        let got = new.send(operation, input.clone());
        assert_eq!(
            comparable(got),
            comparable(answer["outcome"].clone()),
            "{operation} {input}"
        );
        assert_same_distributions(&old, &new, operation);
        answer["outcome"]["__typename"]
            .as_str()
            .expect("枝の名前")
            .to_owned()
    };
    let duplicate = |source: &str| {
        let input = json!({ "source": source });
        let typed = serde_json::from_value(input.clone()).expect("読める");
        let answer = legacy::duplicate_distribution(old.state(), typed).expect("答えが返る");
        step("duplicate", input, json_of(answer))
    };
    let revise = |input: Value| {
        let typed = serde_json::from_value(input.clone()).expect("読める");
        let answer = legacy::revise_distribution(old.state(), typed).expect("答えが返る");
        step("revise", input, json_of(answer))
    };
    let remove = |id: &str| {
        let input = json!({ "distribution": id });
        let typed = serde_json::from_value(input.clone()).expect("読める");
        let answer = legacy::remove_distribution(old.state(), typed).expect("答えが返る");
        step("remove", input, json_of(answer))
    };
    let ids = || -> Vec<String> {
        legacy::distributions(old.state())
            .expect("読める")
            .into_iter()
            .map(|d| d.id)
            .collect()
    };

    let first = ids()[0].clone();
    let subbank = legacy::distributions(old.state()).expect("読める")[0].subbanks[0]
        .subbank
        .id
        .clone();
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
        (
            json!({ "distribution": "読めない", "name": "x" }),
            "ReferenceNotFound",
        ),
    ] {
        assert_eq!(revise(input.clone()), branch, "{input}");
    }
    assert_eq!(remove(&copy), "DistributionRemoved");
    assert_eq!(remove(&copy), "ReferenceNotFound");
    assert_eq!(remove(&first), "ActionRejected");
}

#[test]
fn 書き出しは旧いコマンドと同じ中身と記録を残す() {
    let (old, new) = (Side::new(usize::MAX), Side::new(usize::MAX));

    let mut view = commands::package_settings(old.state()).expect("読める");
    "koeru".clone_into(&mut view.distribution_name);
    view.author = Some("声の人".to_owned());
    view.terms = Some("改変可".to_owned());
    view.version = Some("1.2".to_owned());
    let settings = json!({
        "distributionName": "koeru", "profile": "BOTH", "author": "声の人", "terms": "改変可",
        "version": "1.2", "portraitOpacity": view.portrait_opacity,
    });
    commands::set_package_settings(old.state(), view).expect("保存できる");
    let saved = new.send("save", json!({ "settings": settings }));
    assert_eq!(saved["__typename"], "DistributionSettingsSaved", "{saved}");

    let want = commands::package_state(old.state()).expect("読める");
    let facet = new.facet()["distribution"].clone();
    let got = &facet["readiness"];
    assert_eq!(got["mayExport"], json!(true), "{got}");
    assert_eq!(got["mayExport"], json!(want.may_export));
    assert_eq!(got["fileCount"], json!(want.file_count));
    assert_eq!(got["aliasCount"], json!(want.alias_count));
    assert_eq!(got["settingsReviewed"], json!(want.otos_ready));
    assert_eq!(got["missingTargets"], json!([]));
    let contents: Vec<_> = commands::package_contents(old.state())
        .expect("読める")
        .into_iter()
        .map(|f| json!({ "name": f.path, "bytes": f.bytes }))
        .collect();
    assert_eq!(facet["contents"], json!(contents));

    // 2回書き出し、版の数え方も揃うことを見る。
    for _ in 0..2 {
        let answer = legacy::export_distribution(
            old.state(),
            legacy::ExportDistributionInput {
                distribution: None,
                version: None,
                method: None,
            },
        )
        .expect("書き出せる");
        let prepared = new.send("prepare", json!({}));
        let done = new.send("commit", json!({ "plan": prepared["plan"]["id"] }));
        assert_eq!(done["__typename"], "ReleasePublished", "{done}");
        assert_eq!(
            comparable(done),
            comparable(json_of(answer)["outcome"].clone())
        );
    }
    assert_same_distributions(&old, &new, "書き出したあと");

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
fn 録りきっていない音源は_旧いコマンドと同じ理由で書き出せない() {
    let (old, new) = (Side::new(1), Side::new(1));
    let refused = legacy::export_distribution(
        old.state(),
        legacy::ExportDistributionInput {
            distribution: None,
            version: None,
            method: None,
        },
    )
    .expect_err("断る");
    let blocked = new.send("prepare", json!({}));
    assert_eq!(blocked["__typename"], "ExportBlocked");
    assert_eq!(blocked["code"], refused.code);
    assert_eq!(blocked["message"], refused.to_string());
    assert_eq!(blocked["readiness"]["mayExport"], json!(false));

    let want = commands::package_state(old.state()).expect("読める");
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
fn 原音設定のファイルは旧いコマンドと同じ中身で_1回だけ出る() {
    let (old, new) = (Side::new(1), Side::new(1));
    let path = commands::export_otos(old.state(), "cp932".to_owned()).expect("書き出せる");
    let done = new.send("settings_file", json!({ "encoding": "CP932" }));
    assert_eq!(done["__typename"], "SettingsFileExported", "{done}");
    let name = done["fileName"].as_str().expect("名前");
    assert!(path.ends_with(name), "{path}");

    let bytes = |side: &Side| {
        let audio = side.studio(|s| s.project_dir().expect("開いている").audio_dir());
        std::fs::read(audio.join(name)).expect("書いてある")
    };
    let written = bytes(&new);
    assert_eq!(written, bytes(&old));
    let lines = written.split(|b| *b == b'\n').filter(|l| !l.is_empty());
    assert_eq!(done["entryCount"], json!(lines.count()));

    let refused = commands::export_otos(old.state(), "cp932".to_owned()).expect_err("断る");
    let again = new.send("settings_file", json!({ "encoding": "CP932" }));
    assert_eq!(again["__typename"], "ActionRejected");
    assert_eq!(again["code"], refused.code);
}
