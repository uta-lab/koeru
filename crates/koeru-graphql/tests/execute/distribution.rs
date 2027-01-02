//! 配布の面と意図。 台帳で決まるものは本物の台帳に当て、書き出しは答えを差し替えて
//! 契約の枝への写しだけを見る（組み立ては `koeru-app` の `exports` の試験が見る）。

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};

use koeru_failure::{Class, Outcome};
use koeru_model::alias::Method as AliasMethod;
use koeru_model::inventory::{UnitSet, units};
use koeru_model::target::{TargetKey, of_row};
use koeru_runtime::distribution::export::{
    ClippedTake, Committed, Downgrade, ExportHost, ExportPlan, ExportReadiness, Finding, Method,
    MissingTarget, PackageFile, Place, PrepareRequest, Prepared, Profile, SettingsFile,
    TextEncoding, Unencodable,
};
use koeru_runtime::distribution::{Release, Validation};
use koeru_runtime::host::{Applied, HostFailure};
use koeru_runtime::subbank::Violation;
use koeru_runtime::{ProjectLease, ProjectReadSession, ProjectRuntime};
use serde_json::{Map, Value, json};

use super::{Fixture, operation_id};

/// 1×1 の PNG。
const PNG: &str =
    "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAIAAACQd1PeAAAADElEQVR4nGNQaDgAAAIkAWHdFJqQAAAAAElFTkSuQmCC";

const DISTRIBUTION: &str = "fragment D on Distribution {
  id name archiveName terms draftVersion rowsChangedSinceRelease
  subbanks { subbank { id } toneRange { low { midi } high { midi } edited } }
  uncovered { voiceColor low { midi } high { midi } }
  releases { id distribution version method aliasCount validation archiveName releasedAt }
}";

const READINESS: &str = "fragment R on ExportReadiness {
  mayExport availableProfiles fileCount aliasCount exportableMethods requiredTableKnown
  settingsReviewed
  missingTargets { id tone { midi } renderedAlias shape {
    __typename
    ... on CvTarget { kana position precedingVowel }
    ... on TransitionTarget { vowel consonant }
    ... on EndingTarget { vowel }
  } }
  findings { code file alias row detail }
  unencodable { place label chars suggestion row }
  downgrades { method duplicatedBytes }
  materials { nonNfcNames clippedTakes { row take clippedRuns } }
}";

const SETTINGS: &str = "fragment G on DistributionSettings {
  distributionName profile author version portraitOpacity portraitHeight terms
}";

const PROBLEM: &str = "... on Problem { code class commit actions message }";

/// 画面が送る形の operation。 どれも答えを `r` で受ける。
pub(crate) fn operations() -> Map<String, Value> {
    let receipt = "receipt { operationId commit revision replayed }";
    let invalid = "... on InvalidRequest { violations { field code } }";
    let stale = "... on RevisionConflict { expected actual }";
    let intent = |name: &str, field: &str, input: &str, answer: &str, rest: &str| {
        (
            name.to_owned(),
            json!(format!(
                "mutation M($input: {input}!) {{ r: {field}(input: $input) {{ {receipt}
                   outcome {{ __typename {answer} {PROBLEM} }} }} }} {rest}"
            )),
        )
    };
    [
        (
            "facet".to_owned(),
            json!(format!(
                "query F($lease: ProjectLease!) {{ project(lease: $lease) {{ ... on Project {{
                   revision distribution {{
                     settings {{ ...G }} distributions {{ ...D }}
                     releases {{ id distribution version }}
                     icon {{ byteLength mediaType content }}
                     portrait {{ byteLength mediaType }}
                   }} }} }} }} {SETTINGS} {DISTRIBUTION}"
            )),
        ),
        (
            "readiness".to_owned(),
            json!(format!(
                "query R($lease: ProjectLease!) {{ project(lease: $lease) {{ ... on Project {{
                   distribution {{ readiness {{ ...R }} contents {{ name bytes }} }} }} }} }}
                 {READINESS}"
            )),
        ),
        intent(
            "save",
            "saveDistributionSettings",
            "SaveDistributionSettingsInput",
            &format!("... on DistributionSettingsSaved {{ settings {{ ...G }} }} {invalid}"),
            SETTINGS,
        ),
        intent(
            "replace_image",
            "replaceDistributionImage",
            "ReplaceDistributionImageInput",
            &format!(
                "... on DistributionImageReplaced {{ role image {{ byteLength mediaType content }} }}
                 {invalid}"
            ),
            "",
        ),
        intent(
            "remove_image",
            "removeDistributionImage",
            "RemoveDistributionImageInput",
            "... on DistributionImageRemoved { role }",
            "",
        ),
        intent(
            "duplicate",
            "duplicateDistribution",
            "DuplicateDistributionInput",
            "... on DistributionAdded { distribution { ...D } }",
            DISTRIBUTION,
        ),
        intent(
            "revise",
            "reviseDistribution",
            "ReviseDistributionInput",
            &format!(
                "... on DistributionRevised {{ distribution {{ ...D }} }}
                 ... on DistributionConflict {{ existing }} {invalid} {stale}"
            ),
            DISTRIBUTION,
        ),
        intent(
            "remove",
            "removeDistribution",
            "RemoveDistributionInput",
            "... on DistributionRemoved { distribution }",
            "",
        ),
        intent(
            "commit_export",
            "commitExport",
            "CommitExportInput",
            &format!(
                "... on ReleasePublished {{ release {{
                   id distribution version method aliasCount validation archiveName releasedAt }} }}
                 {stale}"
            ),
            "",
        ),
        intent(
            "settings_file",
            "exportSettingsFile",
            "ExportSettingsFileInput",
            "... on SettingsFileExported { fileName entryCount }",
            "",
        ),
        (
            "prepare".to_owned(),
            json!(format!(
                "mutation P($input: PrepareExportInput!) {{ r: prepareExport(input: $input) {{
                   outcome {{ __typename
                     ... on ExportPrepared {{ plan {{
                       id basedOn distribution version method profile fileCount aliasCount
                       totalBytes normalizedNames }} }}
                     ... on ExportBlocked {{ readiness {{ ...R }} }}
                     {invalid} {PROBLEM} }} }} }} {READINESS}"
            )),
        ),
    ]
    .into_iter()
    .collect()
}

/// 書き出しの代わり。 試験が入れた答えを1回返す。
#[derive(Default)]
pub(crate) struct Scripted {
    readiness: Mutex<Option<ExportReadiness>>,
    prepared: Mutex<Option<Prepared>>,
    asked: Mutex<Option<PrepareRequest>>,
    committed: Mutex<Option<Result<Committed, HostFailure>>>,
    settings_file: Mutex<Option<Result<Result<SettingsFile, HostFailure>, HostFailure>>>,
}

fn take<T>(slot: &Mutex<Option<T>>) -> T {
    slot.lock()
        .expect("毒されていないこと")
        .take()
        .expect("この試験はこの口を扱わない")
}

fn put<T>(slot: &Mutex<Option<T>>, value: T) {
    *slot.lock().expect("毒されていないこと") = Some(value);
}

fn applied<T>(value: T, committed: bool) -> Applied<T> {
    Applied {
        value,
        revision: "9".to_owned(),
        committed,
    }
}

impl ExportHost for Scripted {
    fn readiness(&self, _: &ProjectReadSession) -> Result<ExportReadiness, HostFailure> {
        Ok(take(&self.readiness))
    }

    fn contents(&self, _: &ProjectReadSession) -> Result<Vec<PackageFile>, HostFailure> {
        Ok(vec![PackageFile {
            name: "oto.ini".to_owned(),
            bytes: 5_000_000_000,
        }])
    }

    fn prepare(
        &self,
        _: &ProjectReadSession,
        request: &PrepareRequest,
    ) -> Result<Prepared, HostFailure> {
        put(&self.asked, request.clone());
        Ok(take(&self.prepared))
    }

    fn commit(
        &self,
        _: &ProjectRuntime,
        _: &ProjectLease,
        _: &str,
    ) -> Result<Applied<Committed>, HostFailure> {
        take(&self.committed).map(|c| {
            let published = matches!(c, Committed::Published(_));
            applied(c, published)
        })
    }

    fn export_settings_file(
        &self,
        _: ProjectLease,
        _: TextEncoding,
    ) -> Result<Applied<Result<SettingsFile, HostFailure>>, HostFailure> {
        take(&self.settings_file).map(|answer| {
            let written = answer.is_ok();
            applied(answer, written)
        })
    }
}

#[derive(Debug, thiserror::Error)]
#[error("試験の失敗")]
struct Broken(Class);

impl koeru_failure::Failure for Broken {
    fn code(&self) -> &'static str {
        "test.broken"
    }

    fn class(&self) -> Class {
        self.0
    }
}

fn broken(class: Class, outcome: Outcome) -> HostFailure {
    HostFailure::of(Broken(class), outcome)
}

/// 開いた音源と、そこへ意図を送る口。
struct Bank {
    fixture: Fixture,
    runtime: Arc<ProjectRuntime>,
}

impl Bank {
    fn new(tag: &str) -> Self {
        let fixture = Fixture::new(tag);
        let runtime = fixture.open_project();
        let preset = koeru_core::preset::by_id("single").expect("同梱にある");
        let rules = koeru_core::presamp::Rules::builtin(preset.set);
        let list = preset.reclist(&rules).expect("組める");
        runtime
            .writer(runtime.lease())
            .expect("書ける")
            .install_reclist_for_tones(&list, &rules, preset.method, Some(preset.id), &[60])
            .expect("書ける");
        Self { fixture, runtime }
    }

    fn query(&self, operation: &str) -> Value {
        let lease = self.runtime.lease().to_string();
        let response = self.fixture.run(operation, json!({ "lease": lease }));
        assert_eq!(response.get("errors"), None, "{response}");
        response["data"]["project"].clone()
    }

    fn facet(&self) -> Value {
        self.query("facet")["distribution"].clone()
    }

    fn revision(&self) -> Value {
        self.query("facet")["revision"].clone()
    }

    fn raw(&self, operation: &str, mut input: Value) -> Value {
        let fields = input.as_object_mut().expect("オブジェクトであること");
        fields
            .entry("lease")
            .or_insert_with(|| json!(self.runtime.lease().to_string()));
        if operation != "prepare" {
            fields
                .entry("operationId")
                .or_insert_with(|| json!(operation_id()));
        }
        self.fixture.run(operation, json!({ "input": input }))
    }

    /// 意図を1つ送り、payload を返す。
    fn send(&self, operation: &str, input: Value) -> Value {
        let response = self.raw(operation, input);
        assert_eq!(response.get("errors"), None, "{response}");
        response["data"]["r"].clone()
    }

    fn revise(&self, mut input: Value) -> Value {
        let revision = self.revision();
        input
            .as_object_mut()
            .expect("オブジェクトであること")
            .entry("baseRevision")
            .or_insert(revision);
        self.send("revise", input)
    }
}

fn settings(name: &str) -> Value {
    json!({ "distributionName": name, "profile": "OPEN_UTAU", "portraitOpacity": 0.5 })
}

#[test]
fn 保存した値を次の読みが返し_番号は書いたときだけ変わる() {
    let bank = Bank::new("dist-save");
    let before = bank.revision();
    let mut with_version = settings("koeru");
    // 分解形で送っても、合成形で残る。
    with_version["author"] = json!("か\u{3099}");
    with_version["version"] = json!("2.0");
    let saved = bank.send("save", json!({ "settings": with_version }));
    assert_eq!(saved["receipt"]["commit"], "COMMITTED");
    assert_ne!(saved["receipt"]["revision"], before);
    let want = json!({
        "distributionName": "koeru", "profile": "OPEN_UTAU", "author": "が", "version": "2.0",
        "portraitOpacity": 0.5, "portraitHeight": 0, "terms": null,
    });
    assert_eq!(saved["outcome"]["settings"], want);
    let facet = bank.facet();
    assert_eq!(facet["settings"], want);
    assert_eq!(facet["distributions"][0]["archiveName"], "koeru");
    assert_eq!(facet["distributions"][0]["draftVersion"], "2.0");

    // 省けば残り、`null` なら消える。
    let kept = bank.send("save", json!({ "settings": settings("koeru") }));
    assert_eq!(kept["outcome"]["settings"]["version"], "2.0");
    let mut cleared = settings("koeru");
    cleared["version"] = Value::Null;
    let cleared = bank.send("save", json!({ "settings": cleared }));
    assert_eq!(cleared["outcome"]["settings"]["version"], Value::Null);
}

#[test]
fn 使えない設定は_直す欄を言い_何も書かない() {
    let bank = Bank::new("dist-save-refused");
    let first = bank.facet()["distributions"][0]["id"].clone();
    let copy = bank.send("duplicate", json!({ "source": first }));
    let taken = copy["outcome"]["distribution"]["archiveName"].clone();
    let before = bank.revision();
    for (name, code) in [
        (json!("a/b"), None),
        (taken, Some("package.archive_name_taken")),
    ] {
        let refused = bank.send(
            "save",
            json!({ "settings": settings(name.as_str().expect("文字列")) }),
        );
        let outcome = &refused["outcome"];
        assert_eq!(outcome["__typename"], "InvalidRequest", "{refused}");
        assert_eq!(outcome["code"], "distribution.invalid_input");
        let violation = &outcome["violations"][0];
        assert_eq!(violation["field"], "settings.distributionName");
        if let Some(code) = code {
            assert_eq!(violation["code"], code);
        }
        assert_eq!(refused["receipt"]["commit"], "NOT_COMMITTED");
    }
    assert_eq!(bank.revision(), before);
}

#[test]
fn 同じ意図の送り直しは_もう一度当てない() {
    let bank = Bank::new("dist-replay");
    let first = bank.facet()["distributions"][0]["id"].clone();
    let id = operation_id();
    let input = json!({ "source": first, "operationId": id });
    let done = bank.send("duplicate", input.clone());
    let again = bank.send("duplicate", input);
    assert_eq!(again["outcome"], done["outcome"]);
    assert_eq!(again["receipt"]["replayed"], json!(true));
    assert_eq!(again["receipt"]["revision"], done["receipt"]["revision"]);
    assert_eq!(
        bank.facet()["distributions"].as_array().map(Vec::len),
        Some(2)
    );
    // 読めない識別子を指していても、使い回しを先に言う。
    let reused = bank.send(
        "duplicate",
        json!({ "source": "読めない", "operationId": id }),
    );
    assert_eq!(reused["outcome"]["__typename"], "OperationIdReused");
}

#[test]
fn 画像は_保存した中身と種類を返す() {
    let bank = Bank::new("dist-image");
    assert_eq!(bank.facet()["icon"], Value::Null);
    let file = json!({ "name": "icon.png", "content": PNG });
    let replaced = bank.send("replace_image", json!({ "role": "ICON", "file": file }));
    assert_eq!(replaced["outcome"]["role"], "ICON");
    let image = &replaced["outcome"]["image"];
    assert_eq!(image["mediaType"], "image/png");
    assert_eq!(image["content"], PNG, "アイコンは元のまま持つ");
    let facet = bank.facet();
    assert_eq!(&facet["icon"], image);
    assert_eq!(facet["portrait"], Value::Null);

    let file = json!({ "name": "p.png", "content": PNG });
    bank.send("replace_image", json!({ "role": "PORTRAIT", "file": file }));
    let facet = bank.facet();
    assert_ne!(facet["settings"]["portraitHeight"], json!(0));
    assert_eq!(facet["portrait"]["mediaType"], "image/png");

    // 絵でないものは、今の絵を残して断る。
    let file = json!({ "name": "icon.png", "content": "a29lcnU=" });
    let refused = bank.send("replace_image", json!({ "role": "ICON", "file": file }));
    assert_eq!(refused["outcome"]["__typename"], "InvalidRequest");
    assert_eq!(refused["outcome"]["violations"][0]["field"], "file");
    assert_eq!(bank.facet()["icon"], facet["icon"]);

    let removed = bank.send("remove_image", json!({ "role": "ICON" }));
    assert_eq!(removed["outcome"]["__typename"], "DistributionImageRemoved");
    let facet = bank.facet();
    assert_eq!(facet["icon"], Value::Null);
    assert_eq!(facet["portrait"]["mediaType"], "image/png");
}

#[test]
fn 直した配布物が_次の読みに出る() {
    let bank = Bank::new("dist-revise");
    let first = bank.facet()["distributions"][0].clone();
    let copy =
        bank.send("duplicate", json!({ "source": first["id"] }))["outcome"]["distribution"].clone();
    let subbank = first["subbanks"][0]["subbank"]["id"].clone();
    let revised = bank.revise(json!({
        "distribution": copy["id"], "name": "低い声だけ", "terms": "改変可", "draftVersion": "1.1",
        "subbanks": [{ "subbank": subbank, "toneRange": { "low": 48, "high": 60 } }],
    }));
    let d = &revised["outcome"]["distribution"];
    assert_eq!(d["name"], "低い声だけ");
    assert_eq!(d["terms"], "改変可");
    assert_eq!(d["draftVersion"], "1.1");
    assert_eq!(
        d["subbanks"][0]["toneRange"],
        json!({ "low": { "midi": 48 }, "high": { "midi": 60 }, "edited": true })
    );
    // 渡した音域の外は、上下の2つに分かれて残る。
    assert_eq!(
        d["uncovered"],
        json!([
            { "voiceColor": null, "low": { "midi": 0 }, "high": { "midi": 47 } },
            { "voiceColor": null, "low": { "midi": 61 }, "high": { "midi": 127 } },
        ])
    );
    assert_eq!(
        d["rowsChangedSinceRelease"],
        Value::Null,
        "まだ書き出していない"
    );
    let after = bank.facet()["distributions"].clone();
    assert_eq!(&after[1], d);
    assert_eq!(after[0], first, "渡していない配布物は変わらない");

    let removed = bank.send("remove", json!({ "distribution": copy["id"] }));
    assert_eq!(removed["outcome"]["distribution"], copy["id"]);
    assert_eq!(bank.facet()["distributions"], json!([first]));
}

#[test]
fn 配布物の断りは_契約の枝に分かれる() {
    let bank = Bank::new("dist-refused");
    bank.send("save", json!({ "settings": settings("koeru") }));
    let first = bank.facet()["distributions"][0].clone();
    let copy =
        bank.send("duplicate", json!({ "source": first["id"] }))["outcome"]["distribution"].clone();
    let unchanged = bank.facet();
    let id = &copy["id"];
    let subbanks = |subbank: &str| json!([{ "subbank": subbank }]);

    for (input, branch, code) in [
        (
            json!({ "distribution": id, "archiveName": first["archiveName"] }),
            "DistributionConflict",
            "distribution.archive_name_taken",
        ),
        (
            json!({ "distribution": "999", "name": "x" }),
            "ReferenceNotFound",
            "distribution.unknown",
        ),
        (
            json!({ "distribution": "読めない", "name": "x" }),
            "ReferenceNotFound",
            "distribution.unknown",
        ),
        (
            json!({ "distribution": id, "name": " " }),
            "InvalidRequest",
            "distribution.bad_name",
        ),
        (
            json!({ "distribution": id, "subbanks": subbanks("999") }),
            "InvalidRequest",
            "distribution.unknown_subbank",
        ),
        (
            json!({ "distribution": id, "subbanks": subbanks("読めない") }),
            "InvalidRequest",
            "distribution.unknown_subbank",
        ),
        (
            json!({ "distribution": id, "name": "x", "baseRevision": "0" }),
            "RevisionConflict",
            "project.revision_conflict",
        ),
    ] {
        let refused = bank.revise(input.clone());
        let outcome = &refused["outcome"];
        assert_eq!(outcome["__typename"], branch, "{input}: {refused}");
        assert_eq!(refused["receipt"]["commit"], "NOT_COMMITTED", "{input}");
        let got = match branch {
            "InvalidRequest" => &outcome["violations"][0]["code"],
            _ => &outcome["code"],
        };
        assert_eq!(got, code, "{input}");
        if branch == "DistributionConflict" {
            assert_eq!(outcome["existing"], first["id"]);
        }
        if branch == "RevisionConflict" {
            assert_eq!(outcome["expected"], "0");
            assert_eq!(outcome["actual"], bank.revision());
        }
    }
    assert_eq!(bank.facet(), unchanged);

    let gone = bank.send("remove", json!({ "distribution": "読めない" }));
    assert_eq!(gone["outcome"]["__typename"], "ReferenceNotFound");
    bank.send("remove", json!({ "distribution": id }));
    let last = bank.send("remove", json!({ "distribution": first["id"] }));
    assert_eq!(last["outcome"]["__typename"], "ActionRejected");
    assert_eq!(last["outcome"]["code"], "distribution.last_one");
}

#[test]
fn 切れた貸与の意図は_何も書かずに_problem_になる() {
    let bank = Bank::new("dist-lease");
    let lease = operation_id();
    for (operation, input) in [
        ("save", json!({ "lease": lease, "settings": settings("x") })),
        ("duplicate", json!({ "lease": lease, "source": "1" })),
        ("remove", json!({ "lease": lease, "distribution": "1" })),
        ("remove_image", json!({ "lease": lease, "role": "ICON" })),
        ("commit_export", json!({ "lease": lease, "plan": "p" })),
        (
            "settings_file",
            json!({ "lease": lease, "encoding": "UTF8" }),
        ),
        ("prepare", json!({ "lease": lease })),
    ] {
        let payload = bank.send(operation, input);
        assert_eq!(
            payload["outcome"]["__typename"], "ProjectLeaseExpired",
            "{operation}: {payload}"
        );
    }
}

/// 全種類の値を1つずつ持つ。
fn readiness() -> ExportReadiness {
    let units = units(UnitSet::Core);
    let row = of_row(AliasMethod::Cvvc, &[units[5].clone(), units[6].clone()]);
    ExportReadiness {
        may_export: false,
        available_profiles: vec![Profile::OpenUtau],
        file_count: 3,
        alias_count: 2,
        exportable_methods: vec![Method::Cvvc, Method::Single],
        missing_targets: row
            .into_iter()
            .map(|(target, _)| MissingTarget {
                key: TargetKey { tone: 60, target },
                alias: "綴り".to_owned(),
            })
            .collect(),
        required_table_known: true,
        settings_reviewed: false,
        findings: vec![Finding {
            code: "wrong_sample_rate",
            file: "a.wav".to_owned(),
            alias: None,
            row: Some(koeru_model::id::RowId::new("r1")),
            detail: Some("48000 Hz".to_owned()),
        }],
        unencodable: vec![Unencodable {
            place: Place::ReadmeSection,
            label: Some("利用規約".to_owned()),
            chars: vec!['♡'],
            suggestion: None,
            row: None,
        }],
        downgrades: vec![Downgrade {
            method: Method::Single,
            duplicated_bytes: 5_000_000_000,
        }],
        non_nfc_names: vec!["か\u{3099}.wav".to_owned()],
        clipped_takes: vec![ClippedTake {
            row: koeru_model::id::RowId::new("r2"),
            take: koeru_model::id::TakeId::new(7),
            runs: 2,
        }],
    }
}

#[test]
fn 書き出せるかは_32_bit_を超える数も含めて写す() {
    let bank = Bank::new("dist-readiness");
    put(&bank.fixture.exports.readiness, readiness());
    let facet = bank.query("readiness")["distribution"].clone();
    assert_eq!(
        facet["contents"],
        json!([{ "name": "oto.ini", "bytes": 5_000_000_000_u64 }])
    );
    let r = &facet["readiness"];
    assert_eq!(r["availableProfiles"], json!(["OPEN_UTAU"]));
    assert_eq!(r["exportableMethods"], json!(["CVVC", "SINGLE"]));
    assert_eq!(
        r["findings"],
        json!([{ "code": "wrong_sample_rate", "file": "a.wav", "alias": null, "row": "r1",
                 "detail": "48000 Hz" }])
    );
    assert_eq!(
        r["unencodable"],
        json!([{ "place": "README_SECTION", "label": "利用規約", "chars": ["♡"],
                 "suggestion": null, "row": null }])
    );
    assert_eq!(
        r["downgrades"],
        json!([{ "method": "SINGLE", "duplicatedBytes": 5_000_000_000_u64 }])
    );
    assert_eq!(
        r["materials"]["clippedTakes"],
        json!([{ "row": "r2", "take": "7", "clippedRuns": 2 }])
    );
    let targets = r["missingTargets"].as_array().expect("配列であること");
    let ids: BTreeSet<_> = targets.iter().map(|t| t["id"].as_str()).collect();
    assert_eq!(ids.len(), targets.len(), "対象ごとに違う識別子");
    let shapes: Vec<_> = targets
        .iter()
        .map(|t| t["shape"]["__typename"].as_str().expect("型の名前"))
        .collect();
    assert_eq!(
        shapes,
        ["CvTarget", "TransitionTarget", "CvTarget", "EndingTarget"]
    );
    assert_eq!(targets[0]["shape"]["position"], "PHRASE_HEAD");
    assert_eq!(targets[2]["shape"]["position"], "AFTER_VOWEL");
    assert_eq!(targets[0]["renderedAlias"], "綴り");
}

#[test]
fn 計画の答えは_契約の枝に分かれる() {
    let bank = Bank::new("dist-prepare");
    let exports = Arc::clone(&bank.fixture.exports);
    let revision = bank
        .runtime
        .read(bank.runtime.lease())
        .expect("読める")
        .revision();
    put(
        &exports.prepared,
        Prepared::Planned(ExportPlan {
            id: "plan".to_owned(),
            based_on: revision,
            distribution: koeru_model::id::DistributionId::new(1),
            version: "1.0".to_owned(),
            method: Method::MultiPitchSequential,
            profile: Profile::Both,
            file_count: 3,
            alias_count: 2,
            total_bytes: 5_000_000_000,
            normalized_names: 1,
        }),
    );
    let planned = bank.send(
        "prepare",
        json!({ "distribution": "1", "version": "1.0", "method": "SINGLE", "profile": "CLASSIC" }),
    );
    assert_eq!(
        planned["outcome"]["plan"],
        json!({
            "id": "plan", "basedOn": revision.to_string(), "distribution": "1", "version": "1.0",
            "method": "MULTI_PITCH_SEQUENTIAL", "profile": "BOTH", "fileCount": 3,
            "aliasCount": 2, "totalBytes": 5_000_000_000_u64, "normalizedNames": 1,
        })
    );
    assert_eq!(
        take(&exports.asked),
        PrepareRequest {
            distribution: Some(koeru_model::id::DistributionId::new(1)),
            version: Some("1.0".to_owned()),
            method: Some(Method::Single),
            profile: Some(Profile::Classic),
        }
    );

    put(
        &exports.prepared,
        Prepared::Blocked {
            reason: broken(Class::Rejected, Outcome::NotCommitted),
            readiness: Box::new(readiness()),
        },
    );
    let blocked = bank.send("prepare", json!({}));
    assert_eq!(blocked["outcome"]["__typename"], "ExportBlocked");
    assert_eq!(blocked["outcome"]["code"], "test.broken");
    assert_eq!(blocked["outcome"]["readiness"]["fileCount"], json!(3));

    put(
        &exports.prepared,
        Prepared::Unavailable(broken(Class::Unsupported, Outcome::NotCommitted)),
    );
    let unavailable = bank.send("prepare", json!({}));
    assert_eq!(
        unavailable["outcome"]["__typename"],
        "CapabilityUnavailable"
    );

    put(
        &exports.prepared,
        Prepared::Invalid(Violation {
            field: "version",
            code: "distribution.bad_version",
        }),
    );
    let invalid = bank.send("prepare", json!({}));
    assert_eq!(
        invalid["outcome"]["violations"],
        json!([{ "field": "version", "code": "distribution.bad_version" }])
    );
    // 読めない識別子は、組み立てる側へ届かせない。
    let unread = bank.send("prepare", json!({ "distribution": "読めない" }));
    assert_eq!(
        unread["outcome"]["violations"],
        json!([{ "field": "distribution", "code": "distribution.unknown" }])
    );
}

#[test]
fn 確定の答えは_契約の枝に分かれる() {
    let bank = Bank::new("dist-commit");
    let exports = Arc::clone(&bank.fixture.exports);
    let commit = |answer: Result<Committed, HostFailure>| {
        put(&exports.committed, answer);
        bank.raw("commit_export", json!({ "plan": "plan" }))
    };
    let release = Release {
        seq: 4,
        distribution: koeru_model::id::DistributionId::new(1),
        version: "1.0".to_owned(),
        method: Method::Single,
        alias_count: 102,
        validation: Validation::Passed,
        oto_hash: String::new(),
        terms_hash: String::new(),
        archive_name: "000004-1.0.zip".to_owned(),
        released_at: "2026-12-01T00:00:00Z".to_owned(),
    };
    let done = commit(Ok(Committed::Published(release)));
    assert_eq!(done["data"]["r"]["receipt"]["commit"], "COMMITTED");
    assert_eq!(
        done["data"]["r"]["outcome"]["release"],
        json!({
            "id": "4", "distribution": "1", "version": "1.0", "method": "SINGLE",
            "aliasCount": 102, "validation": "PASSED", "archiveName": "000004-1.0.zip",
            "releasedAt": "2026-12-01T00:00:00Z",
        })
    );

    let expected = bank
        .runtime
        .read(bank.runtime.lease())
        .expect("読める")
        .revision();
    bank.send("remove_image", json!({ "role": "ICON" }));
    let actual = bank
        .runtime
        .read(bank.runtime.lease())
        .expect("読める")
        .revision();
    assert_ne!(expected, actual);
    let stale = commit(Ok(Committed::Stale { expected, actual }));
    let outcome = &stale["data"]["r"]["outcome"];
    assert_eq!(outcome["__typename"], "RevisionConflict");
    assert_eq!(outcome["expected"], expected.to_string());
    assert_eq!(outcome["actual"], actual.to_string());

    let unknown = commit(Ok(Committed::UnknownPlan));
    let outcome = &unknown["data"]["r"]["outcome"];
    assert_eq!(outcome["__typename"], "ReferenceNotFound");
    assert_eq!(outcome["code"], "distribution.unknown_plan");

    for (class, at, branch) in [
        (Class::Storage, Outcome::NotCommitted, "StorageProblem"),
        (Class::TransientIo, Outcome::NotCommitted, "StorageProblem"),
        (Class::Storage, Outcome::Unknown, "RecoveryRequired"),
        (Class::Corrupt, Outcome::NotCommitted, "RecoveryRequired"),
    ] {
        let failed = commit(Err(broken(class, at)));
        assert_eq!(failed.get("errors"), None, "{failed}");
        assert_eq!(
            failed["data"]["r"]["outcome"]["__typename"], branch,
            "{class:?} {at:?}"
        );
    }
    // 計画で通った関門に、確定で断られることは無い。
    let failed = commit(Err(broken(Class::Rejected, Outcome::NotCommitted)));
    assert_eq!(failed["errors"][0]["extensions"]["code"], "test.broken");
}

#[test]
fn 原音設定のファイルは_残りがあれば_断る() {
    let bank = Bank::new("dist-settings-file");
    let exports = Arc::clone(&bank.fixture.exports);
    let export = |answer| {
        put(&exports.settings_file, answer);
        bank.send("settings_file", json!({ "encoding": "CP932" }))
    };
    let done = export(Ok(Ok(SettingsFile {
        file_name: "oto.ini".to_owned(),
        entry_count: 102,
    })));
    assert_eq!(done["outcome"]["fileName"], "oto.ini");
    assert_eq!(done["outcome"]["entryCount"], json!(102));
    let refused = export(Ok(Err(broken(Class::Rejected, Outcome::NotCommitted))));
    assert_eq!(refused["outcome"]["__typename"], "ActionRejected");
    assert_eq!(refused["receipt"]["commit"], "NOT_COMMITTED");
    let failed = export(Err(broken(Class::Storage, Outcome::NotCommitted)));
    assert_eq!(failed["outcome"]["__typename"], "StorageProblem");
}
