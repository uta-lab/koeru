//! 契約の実行を、本物のファイルと SQLite で確かめる（`DEC-NWRM7M`）。
//!
//! 運び口（Tauri の IPC）を通した確認は `koeru-app` の `tests/graphql_transport.rs`。

#[path = "execute_recording/mod.rs"]
mod recording;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use koeru_core::project::{Library, Manifest, Method, ProjectError};
use koeru_graphql::{
    ExecuteRequest, Executor, OpenProjects, Operations, OperationsError, ProjectLifecycle, Refusal,
    Services,
};
use koeru_runtime::host::{Applied, Based, HostFailure, Receipts};
use koeru_runtime::importing;
use koeru_runtime::privacy::PrivacyStore;
use koeru_runtime::recording::{RecordingHost, SubbankSummary};
use koeru_runtime::subbank::{
    AddRequest, RemoveRequest, ReorderRequest, ReviseRequest, SubbankAnswer, SubbankHost,
    SubbankRemoval, ToneRangeRequest,
};
use koeru_runtime::{ProjectLease, ProjectRuntime};
use serde_json::{Value, json};

const PRIVACY: &str = "query Privacy { privacy { usage crashReports lastSentAt } }";

const CHOOSE: &str = "
mutation Choose($id: OperationId!, $subject: ConsentSubject!, $granted: Boolean!) {
  choosePrivacyConsent(input: { operationId: $id, subject: $subject, granted: $granted }) {
    receipt { operationId commit revision replayed }
    outcome {
      __typename
      ... on PrivacyConsentChosen { privacy { usage crashReports } }
      ... on Problem { code class commit actions message }
      ... on OperationIdReused { operationId }
    }
  }
}";

const SONGS: &str = "
query Songs($lease: ProjectLease!) {
  project(lease: $lease) {
    __typename
    ... on Project {
      id lease revision
      repertoire { songs { id title inBank license noteCount } }
    }
    ... on Problem { code class commit actions }
  }
}";

/// 同じ貸与を別名で2回引く。
const TWICE: &str = "
query Twice($lease: ProjectLease!) {
  a: project(lease: $lease) { ... on Project { revision repertoire { songs { title } } } }
  b: project(lease: $lease) { ... on Project { revision repertoire { songs { title } } } }
}";

/// 省ける変数を1つ持つ。
const CHOOSE_DEFAULT: &str = "
mutation ChooseDefault($id: OperationId!, $granted: Boolean = true) {
  choosePrivacyConsent(input: { operationId: $id, subject: USAGE, granted: $granted }) {
    outcome { ... on PrivacyConsentChosen { privacy { usage } } }
  }
}";

/// 入力型を丸ごと変数で受ける。
const CHOOSE_INPUT: &str = "
mutation ChooseInput($input: ChoosePrivacyConsentInput!) {
  choosePrivacyConsent(input: $input) { receipt { commit } }
}";

const ADD: &str = "
mutation Add($input: AddSubbankInput!) {
  addSubbank(input: $input) {
    receipt { operationId commit revision replayed }
    outcome { __typename ... on Problem { code class commit actions } }
  }
}";

/// 1つの要求に意図を2つ並べる。
const CHOOSE_BOTH: &str = "
mutation ChooseBoth($a: OperationId!, $b: OperationId!) {
  a: choosePrivacyConsent(input: { operationId: $a, subject: USAGE, granted: true }) { receipt { commit } }
  b: choosePrivacyConsent(input: { operationId: $b, subject: CRASH_REPORTS, granted: true }) { receipt { commit } }
}";

const WATCH: &str = "subscription Watch { anything }";

const OPEN: &str = "
mutation Open($project: ProjectId!) {
  openProject(input: { project: $project }) {
    outcome {
      __typename
      ... on ProjectOpened { lease project { id lease } }
      ... on Problem { code class commit actions message }
    }
  }
}";

/// 開いている project の枠。 試験が入れ替える。
#[derive(Default)]
struct Slot(Mutex<Option<Arc<ProjectRuntime>>>);

impl OpenProjects for Slot {
    fn current(&self) -> Option<Arc<ProjectRuntime>> {
        self.0.lock().expect("毒されていないこと").clone()
    }
}

/// 枠の意図は収録の状態の側で走る。 ここの試験は呼ばない（`koeru-app` の
/// `tests/graphql_subbanks.rs` が見る）。
struct NoSubbanks;

impl SubbankHost for NoSubbanks {
    fn add(
        &self,
        _: ProjectLease,
        _: &AddRequest,
    ) -> Result<Applied<SubbankAnswer<SubbankSummary>>, HostFailure> {
        unreachable!("この試験は枠を扱わない")
    }

    fn revise(
        &self,
        _: ProjectLease,
        _: &ReviseRequest,
    ) -> Result<Applied<Based<SubbankAnswer<SubbankSummary>>>, HostFailure> {
        unreachable!("この試験は枠を扱わない")
    }

    fn reorder(
        &self,
        _: ProjectLease,
        _: &ReorderRequest,
    ) -> Result<Applied<Based<SubbankAnswer<Vec<SubbankSummary>>>>, HostFailure> {
        unreachable!("この試験は枠を扱わない")
    }

    fn set_tone_range(
        &self,
        _: ProjectLease,
        _: &ToneRangeRequest,
    ) -> Result<Applied<Based<SubbankAnswer<Vec<SubbankSummary>>>>, HostFailure> {
        unreachable!("この試験は枠を扱わない")
    }

    fn remove(
        &self,
        _: ProjectLease,
        _: &RemoveRequest,
    ) -> Result<Applied<Based<SubbankAnswer<SubbankRemoval>>>, HostFailure> {
        unreachable!("この試験は枠を扱わない")
    }
}

/// 開く口の代わり。 `refuse` に入れた理由が先にあれば、開かずにそれを返す。
struct Opener {
    library: PathBuf,
    slot: Arc<Slot>,
    refuse: Arc<Mutex<Option<Refusal>>>,
}

impl ProjectLifecycle for Opener {
    fn open(&self, project: uuid::Uuid) -> Result<Arc<ProjectRuntime>, Refusal> {
        if let Some(refusal) = self.refuse.lock().expect("毒されていないこと").take() {
            return Err(refusal);
        }
        let dir = Library::open(self.library.clone())
            .and_then(|l| l.open_project(project))
            .map_err(|e| Box::new(e) as Refusal)?;
        let runtime = ProjectRuntime::open(dir).map_err(|e| Box::new(e) as Refusal)?;
        *self.slot.0.lock().expect("毒されていないこと") = Some(Arc::clone(&runtime));
        Ok(runtime)
    }
}

struct Fixture {
    root: PathBuf,
    slot: Arc<Slot>,
    refuse: Arc<Mutex<Option<Refusal>>>,
    recording: Arc<recording::Fake>,
    executor: Executor,
}

fn executor(
    root: &Path,
    slot: &Arc<Slot>,
    refuse: &Arc<Mutex<Option<Refusal>>>,
    recording: &Arc<recording::Fake>,
) -> Executor {
    let mut operations = json!({
        "open": OPEN,
        "privacy": PRIVACY,
        "choose": CHOOSE,
        "choose_default": CHOOSE_DEFAULT,
        "choose_input": CHOOSE_INPUT,
        "songs": SONGS,
        "add": ADD,
        "twice": TWICE,
        "watch": WATCH,
    });
    for (name, document) in recording::operations() {
        operations[name] = json!(document);
    }
    Executor::new(
        Services {
            privacy: Arc::new(PrivacyStore::at(root.join("privacy.json"))),
            projects: Arc::clone(slot) as Arc<dyn OpenProjects>,
            lifecycle: Arc::new(Opener {
                library: root.join("library"),
                slot: Arc::clone(slot),
                refuse: Arc::clone(refuse),
            }),
            subbanks: Arc::new(NoSubbanks),
            recording: Arc::clone(recording) as Arc<dyn RecordingHost>,
            receipts: Receipts::default(),
        },
        Operations::from_persisted(&operations.to_string()).expect("読めること"),
    )
}

impl Fixture {
    fn new(tag: &str) -> Self {
        let root = std::env::temp_dir().join(format!(
            "koeru-graphql-{tag}-{}-{}",
            std::process::id(),
            koeru_runtime::OperationId::generate().as_str()
        ));
        std::fs::create_dir_all(&root).expect("作れること");
        let slot = Arc::new(Slot::default());
        let refuse = Arc::new(Mutex::new(None));
        let recording = Arc::new(recording::Fake::new(Arc::clone(&slot)));
        let executor = executor(&root, &slot, &refuse, &recording);
        Self {
            root,
            slot,
            refuse,
            recording,
            executor,
        }
    }

    /// 台帳を開いたまま、実行の側だけを作り直す。
    fn restart(&mut self) {
        self.executor = executor(&self.root, &self.slot, &self.refuse, &self.recording);
    }

    fn open_project(&self) -> Arc<ProjectRuntime> {
        let dir = Library::open(self.root.join("library"))
            .expect("開けること")
            .create(&Manifest {
                display_name: "試験".to_owned(),
                method: Method::Single,
                item_count: 5,
                derived_from: None,
                preset_id: None,
                inventory_version: None,
            })
            .expect("作れること");
        koeru_core::db::Ledger::open(dir.db_path()).expect("台帳を作れること");
        let runtime = ProjectRuntime::open(dir).expect("開けること");
        *self.slot.0.lock().expect("毒されていないこと") = Some(Arc::clone(&runtime));
        runtime
    }

    fn run(&self, operation: &str, variables: Value) -> Value {
        let response = futures_executor::block_on(self.executor.execute(ExecuteRequest {
            operation: operation.to_owned(),
            variables,
        }));
        serde_json::to_value(response).expect("直列化できること")
    }

    fn choose(&self, id: &str, subject: &str, granted: bool) -> Value {
        let response = self.run(
            "choose",
            json!({ "id": id, "subject": subject, "granted": granted }),
        );
        assert_eq!(response.get("errors"), None, "{response}");
        response["data"]["choosePrivacyConsent"].clone()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn operation_id() -> String {
    koeru_runtime::OperationId::generate().as_str().to_owned()
}

const UST: &str = "[#SETTING]\r\nTempo=120\r\n[#0000]\r\nLength=480\r\nLyric=か\r\nNoteNum=60\r\n[#0001]\r\nLength=480\r\nLyric=さ\r\nNoteNum=62\r\n[#TRACKEND]\r\n";

fn import(runtime: &ProjectRuntime, title: &str) {
    let plan = importing::prepare(UST.as_bytes(), "a.ust").expect("読めること");
    let done = importing::commit(
        runtime,
        runtime.lease(),
        &koeru_runtime::OperationId::generate(),
        &plan,
        &[title.to_owned()],
    )
    .expect("取り込めること");
    assert!(
        matches!(done, importing::Outcome::Imported(_)),
        "取り込めること: {done:?}"
    );
}

#[test]
fn 選んだ同意が_次の読みに出る() {
    let f = Fixture::new("privacy");
    assert_eq!(
        f.run("privacy", Value::Null)["data"]["privacy"],
        json!({ "usage": "NOT_ASKED", "crashReports": "NOT_ASKED", "lastSentAt": null })
    );
    let id = operation_id();
    let payload = f.choose(&id, "CRASH_REPORTS", true);
    assert_eq!(payload["receipt"]["operationId"], json!(id));
    assert_eq!(payload["receipt"]["commit"], "COMMITTED");
    assert_eq!(payload["receipt"]["replayed"], json!(false));
    assert_eq!(
        payload["outcome"],
        json!({
            "__typename": "PrivacyConsentChosen",
            "privacy": { "usage": "NOT_ASKED", "crashReports": "GRANTED" },
        })
    );
    assert_eq!(
        f.run("privacy", Value::Null)["data"]["privacy"]["crashReports"],
        "GRANTED"
    );
}

#[test]
fn 同じ操作の送り直しには同じ受領証と_今の値を返す() {
    let f = Fixture::new("replay");
    let id = operation_id();
    let first = f.choose(&id, "USAGE", true);
    f.choose(&operation_id(), "USAGE", false);
    let again = f.choose(&id, "USAGE", true);
    assert_eq!(again["receipt"]["replayed"], json!(true));
    assert_eq!(again["receipt"]["revision"], first["receipt"]["revision"]);
    assert_eq!(again["outcome"]["privacy"]["usage"], "REVOKED");
}

#[test]
fn 同じ識別子で違う要求は_problem_として返る() {
    let f = Fixture::new("reused");
    let id = operation_id();
    let first = f.choose(&id, "USAGE", true);
    let reused = f.choose(&id, "USAGE", false);
    let mut receipt = first["receipt"].clone();
    receipt["replayed"] = json!(true);
    assert_eq!(reused["receipt"], receipt, "先に処理した操作の受領証");
    assert_eq!(
        reused["outcome"],
        json!({
            "__typename": "OperationIdReused",
            "code": "graphql.operation_id_reused",
            "class": "CONFLICT",
            "commit": "NOT_COMMITTED",
            "actions": ["REFRESH"],
            "message": "同じ操作の識別子で、違う要求が来た",
            "operationId": id,
        })
    );
}

/// 控えは領域をまたいで1つ。 枠の口は [`NoSubbanks`] なので、当てようとすれば落ちる。
#[test]
fn 同意に使った識別子は_枠の意図でも断る() {
    let f = Fixture::new("reused-across");
    let runtime = f.open_project();
    let id = operation_id();
    let first = f.choose(&id, "USAGE", true);
    // 指した枠を読めなくても、使い回しを先に言う。
    for after in [None, Some("読めない")] {
        let payload = f.run(
            "add",
            json!({ "input": {
                "lease": runtime.lease().to_string(), "operationId": id,
                "voiceColor": null, "preset": "single", "tone": 60, "after": after,
            }}),
        )["data"]["addSubbank"]
            .clone();
        assert_eq!(payload["outcome"]["__typename"], "OperationIdReused");
        assert_eq!(payload["outcome"]["commit"], "NOT_COMMITTED");
        assert_eq!(payload["receipt"]["commit"], "COMMITTED");
        assert_eq!(payload["receipt"]["revision"], first["receipt"]["revision"]);
    }
}

#[test]
fn 書けない失敗は_payload_に出て_確定していない受領証が付く() {
    let f = Fixture::new("unwritable");
    let before = f.choose(&operation_id(), "USAGE", true);
    // 一時ファイルの名前にディレクトリを置いて、書き込みだけを失敗させる。
    std::fs::create_dir(f.root.join("privacy.json.tmp")).expect("作れること");
    let failed = f.choose(&operation_id(), "USAGE", false);
    assert_eq!(failed["outcome"]["__typename"], "StorageProblem");
    assert_eq!(failed["outcome"]["code"], "privacy.unwritable");
    assert_eq!(failed["outcome"]["commit"], "NOT_COMMITTED");
    assert_eq!(failed["receipt"]["commit"], "NOT_COMMITTED");
    assert_eq!(failed["receipt"]["revision"], before["receipt"]["revision"]);
}

#[test]
fn 読めない同意は_errors_に_code_つきで出る() {
    let f = Fixture::new("unreadable");
    std::fs::create_dir(f.root.join("privacy.json")).expect("作れること");
    let response = f.run("privacy", Value::Null);
    assert_eq!(response["data"], Value::Null);
    let error = &response["errors"][0];
    assert_eq!(error["extensions"]["code"], "privacy.unreadable");
    assert_eq!(error["extensions"]["outcome"], "not_committed");
    assert_eq!(error["message"], "想定外の失敗が起きた");
}

#[test]
fn 曲の一覧は_バンクの外の曲も含めて出る() {
    let f = Fixture::new("songs");
    let runtime = f.open_project();
    import(&runtime, "一曲目");
    import(&runtime, "二曲目");
    // 台帳には同梱の曲も入っている。
    let ledger = runtime
        .writer(runtime.lease())
        .expect("書き手を取れること")
        .all_songs()
        .expect("読めること");
    let first = ledger
        .iter()
        .find(|(_, song, _)| song.title == "一曲目")
        .expect("取り込んだ曲があること")
        .0
        .clone();
    runtime
        .writer(runtime.lease())
        .expect("書き手を取れること")
        .set_song_in_bank(&first, false)
        .expect("外せること");

    let lease = runtime.lease().to_string();
    let response = f.run("songs", json!({ "lease": lease }));
    assert_eq!(response.get("errors"), None, "{response}");
    let project = &response["data"]["project"];
    assert_eq!(project["__typename"], "Project");
    assert_eq!(project["id"], json!(runtime.project_id().to_string()));
    assert_eq!(project["lease"], json!(lease));
    let songs = project["repertoire"]["songs"]
        .as_array()
        .expect("配列であること");
    let ids: Vec<_> = songs.iter().map(|s| s["id"].clone()).collect();
    let want: Vec<_> = ledger.iter().map(|(id, _, _)| json!(id)).collect();
    assert_eq!(ids, want, "台帳と同じ曲が同じ順で出る");
    let song = |title: &str| {
        let s = songs
            .iter()
            .find(|s| s["title"] == title)
            .unwrap_or_else(|| panic!("{title} が無い"));
        (s["inBank"].clone(), s["noteCount"].clone())
    };
    assert_eq!(song("一曲目"), (json!(false), json!(2)));
    assert_eq!(song("二曲目"), (json!(true), json!(2)));
}

#[test]
fn 一つの要求の中では_別名で2回引いても同じ版を読む() {
    let f = Fixture::new("twice");
    let runtime = f.open_project();
    import(&runtime, "一曲目");
    let response = f.run("twice", json!({ "lease": runtime.lease().to_string() }));
    assert_eq!(response["data"]["a"], response["data"]["b"], "{response}");
    let before = response["data"]["a"]["revision"].clone();

    import(&runtime, "二曲目");
    let response = f.run("twice", json!({ "lease": runtime.lease().to_string() }));
    assert_ne!(
        response["data"]["a"]["revision"], before,
        "次の要求は新しい版を読む"
    );
}

#[test]
fn 生きていない貸与は_どれも同じ_problem_になる() {
    let f = Fixture::new("lease");
    let expired = |lease: &str| {
        let response = f.run("songs", json!({ "lease": lease }));
        assert_eq!(response.get("errors"), None, "{response}");
        assert_eq!(
            response["data"]["project"],
            json!({
                "__typename": "ProjectLeaseExpired",
                "code": "runtime.lease_expired",
                "class": "CONFLICT",
                "commit": "NOT_COMMITTED",
                "actions": ["REFRESH"],
            }),
            "{lease}"
        );
    };
    let unknown = operation_id();
    // どれも開いていない。
    expired(&unknown);
    let runtime = f.open_project();
    let old = runtime.lease().to_string();
    // 別の貸与、貸与の形をしていない文字列。
    expired(&unknown);
    expired("not-a-lease");
    // 別の project へ移った。
    f.open_project();
    expired(&old);
    // 枠に残ったまま閉じた。
    let last = f.slot.current().expect("開いていること");
    last.close(last.lease()).expect("閉じられること");
    expired(&last.lease().to_string());
}

#[test]
fn 一覧に無い_operation_と購読は実行しない() {
    let f = Fixture::new("manifest");
    let code = |operation: &str| {
        let response = f.run(operation, Value::Null);
        assert_eq!(response["data"], Value::Null);
        response["errors"][0]["extensions"]["code"].clone()
    };
    // hash の代わりに文書を送っても通らない。
    assert_eq!(code(PRIVACY), "graphql.unknown_operation");
    assert_eq!(code("watch"), "graphql.subscription_not_executable");
}

#[test]
fn 意図を2つ並べた_operation_は_一覧に入らない() {
    let read = Operations::from_persisted(&json!({ "both": CHOOSE_BOTH }).to_string());
    assert!(
        matches!(read, Err(OperationsError::ManyIntents)),
        "{read:?}"
    );
}

#[test]
fn 省いた変数には_文書の既定値が入る() {
    let f = Fixture::new("omitted");
    let response = f.run("choose_default", json!({ "id": operation_id() }));
    assert_eq!(response.get("errors"), None, "{response}");
    assert_eq!(
        response["data"]["choosePrivacyConsent"]["outcome"]["privacy"]["usage"],
        "GRANTED"
    );
}

#[test]
fn 変数の形が違う要求は_何も書かずに断る() {
    // 合わなかった値は、文に出さない（歌詞やパスのことがある）。
    const VALUE: &str = "ひみつの値";
    let f = Fixture::new("variables");
    for (operation, variables) in [
        ("choose", json!({})),
        (
            "choose",
            json!({ "id": VALUE, "subject": "USAGE", "granted": true }),
        ),
        (
            "choose",
            json!({ "id": operation_id(), "subject": VALUE, "granted": true }),
        ),
        (
            "choose",
            json!({ "id": operation_id(), "subject": "USAGE" }),
        ),
        (
            "choose",
            json!({ "id": null, "subject": "USAGE", "granted": true }),
        ),
        // `granted` は省いてよい。 省いても、隣の `id` の誤りは見逃さない。
        ("choose_default", json!({ "id": VALUE })),
        ("choose_input", json!({ "input": VALUE })),
        ("choose_input", json!({ "input": { "operationId": VALUE } })),
        ("songs", json!({ "lease": [VALUE] })),
    ] {
        let response = f.run(operation, variables);
        let error = &response["errors"][0];
        assert_eq!(
            error["extensions"]["code"], "graphql.invalid_request",
            "{response}"
        );
        assert_eq!(error["extensions"]["outcome"], "not_started");
        assert_eq!(error["message"], "変数が契約の形に合わない");
        assert!(!response.to_string().contains(VALUE), "{response}");
    }
    assert!(!f.root.join("privacy.json").exists());
}

#[test]
fn 開いた_project_の貸与で_読みが通る() {
    let f = Fixture::new("open");
    let id = f.open_project().project_id().to_string();
    *f.slot.0.lock().expect("毒されていないこと") = None;

    let response = f.run("open", json!({ "project": id }));
    assert_eq!(response.get("errors"), None, "{response}");
    let outcome = &response["data"]["openProject"]["outcome"];
    assert_eq!(outcome["__typename"], "ProjectOpened");
    let lease = f
        .slot
        .current()
        .expect("開いていること")
        .lease()
        .to_string();
    assert_eq!(outcome["lease"], json!(lease));
    assert_eq!(outcome["project"], json!({ "id": id, "lease": lease }));
    let songs = f.run("songs", json!({ "lease": lease }));
    assert_eq!(songs["data"]["project"]["__typename"], "Project", "{songs}");
}

#[test]
fn 指した_project_が無ければ_参照先なしになる() {
    let f = Fixture::new("open-unknown");
    f.open_project();
    for project in [operation_id(), "not-a-project".to_owned()] {
        let response = f.run("open", json!({ "project": project }));
        assert_eq!(
            response["data"]["openProject"]["outcome"],
            json!({
                "__typename": "ReferenceNotFound",
                "code": "project.unknown",
                "class": "CONFLICT",
                "commit": "NOT_COMMITTED",
                "actions": ["REFRESH"],
                "message": "その声が見つからない",
            }),
            "{response}"
        );
    }
}

#[test]
fn 開けない理由は_分類で契約の枝に分かれる() {
    let f = Fixture::new("open-refused");
    let id = operation_id();
    let open = |refusal: ProjectError| {
        *f.refuse.lock().expect("毒されていないこと") = Some(Box::new(refusal));
        f.run("open", json!({ "project": id }))
    };
    for (refusal, branch, code) in [
        (
            ProjectError::MigrationWalRemains,
            "ResourceBusy",
            "project.migration_wal_remains",
        ),
        (
            ProjectError::ManifestField { field: "version" },
            "RecoveryRequired",
            "project.manifest_field",
        ),
        (
            ProjectError::MigrationNewer,
            "CapabilityUnavailable",
            "project.migration_newer",
        ),
        (
            ProjectError::Io(std::io::ErrorKind::Interrupted.into()),
            "StorageProblem",
            "project.io",
        ),
    ] {
        let response = open(refusal);
        assert_eq!(response.get("errors"), None, "{response}");
        let outcome = &response["data"]["openProject"]["outcome"];
        assert_eq!(outcome["__typename"], branch, "{response}");
        assert_eq!(outcome["code"], code);
        assert_eq!(outcome["commit"], "NOT_COMMITTED");
    }
    // 一時的な失敗に、空きか権限のせいだと言い切らない。
    let response = open(ProjectError::Io(std::io::ErrorKind::Interrupted.into()));
    assert_eq!(
        response["data"]["openProject"]["outcome"]["message"],
        "入出力に失敗した"
    );
    // 空きと権限は本人が直せるので、それと分かる文にする。
    for kind in [
        std::io::ErrorKind::PermissionDenied,
        std::io::ErrorKind::StorageFull,
    ] {
        let response = open(ProjectError::Io(kind.into()));
        let outcome = &response["data"]["openProject"]["outcome"];
        assert_eq!(outcome["__typename"], "StorageProblem", "{response}");
        assert_eq!(outcome["code"], "project.io");
        assert_eq!(outcome["class"], "STORAGE");
        assert_eq!(outcome["actions"], json!(["FREE_SPACE"]));
        assert_eq!(
            outcome["message"],
            "保存先の空きが足りないか、読み書きする権限が無い"
        );
    }
    // 契約に枝の無い理由は、`errors[]` に出る。
    let response = open(ProjectError::SnapshotOutOfOrder);
    assert_eq!(response["data"], Value::Null);
    let error = &response["errors"][0];
    assert_eq!(error["extensions"]["code"], "project.snapshot_out_of_order");
    assert_eq!(error["extensions"]["outcome"], "not_committed");
    assert_eq!(error["message"], "想定外の失敗が起きた");
}
