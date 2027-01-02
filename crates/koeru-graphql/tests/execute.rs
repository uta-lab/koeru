//! 契約の実行を、本物のファイルと SQLite で確かめる（`DEC-NWRM7M`）。
//!
//! 運び口（Tauri の IPC）を通した確認は `koeru-app` の `tests/graphql_transport.rs`。

#[path = "execute_audio/mod.rs"]
mod audio;
/// 配布の面と意図。
#[path = "execute/distribution.rs"]
mod distribution;
#[path = "execute/observe.rs"]
mod observe;
#[path = "execute_recording/mod.rs"]
mod recording;
#[path = "execute/review.rs"]
mod review;
#[path = "execute/takes.rs"]
mod takes;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use koeru_core::project::{Library, Manifest, Method, ProjectError};
use koeru_graphql::{
    ExecuteRequest, Executor, OpenProjects, Operations, OperationsError, ProjectLifecycle, Refusal,
    Services,
};
use koeru_runtime::application::{ApplicationHost, DiagnosticsDraft};
use koeru_runtime::distribution::export::ExportHost;
use koeru_runtime::host::{Applied, Based, HostFailure, Receipts};
use koeru_runtime::importing;
use koeru_runtime::jobs::{JobConfig, JobRuntime};
use koeru_runtime::library::LibraryStore;
use koeru_runtime::privacy::PrivacyStore;
use koeru_runtime::recording::{RecordingHost, SubbankSummary};
use koeru_runtime::repertoire::{PreviewLatency, Singing, SongHost};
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

const LIBRARY: &str = "
query Library {
  library { projects {
    __typename
    ... on ProjectSummary { id displayName rowCount subbankCount voice { covered required songsInBank imageColor completion handoff } }
    ... on UnreadableProject { id displayName code class }
  } }
  catalog {
    methodPresets(toneCount: 1) { id rowCount }
    toneSuggestions { tones { midi name } }
    toneOptions { midi }
  }
}";

const CREATE: &str = "
mutation Create($id: OperationId!, $name: String!, $preset: MethodPresetId!, $rules: FileInput) {
  createProject(input: { operationId: $id, displayName: $name, preset: $preset, tones: [57], rules: $rules }) {
    receipt { commit replayed revision }
    outcome {
      __typename
      ... on ProjectCreated { project { id displayName } }
      ... on Problem { code }
      ... on InvalidRequest { violations { field code } }
    }
  }
}";

const RENAME: &str = "
mutation Rename($id: OperationId!, $project: ProjectId!, $name: String!) {
  renameProject(input: { operationId: $id, project: $project, displayName: $name }) {
    receipt { commit replayed }
    outcome {
      __typename
      ... on ProjectRenamed { project { displayName } }
      ... on Problem { code }
    }
  }
}";

const RENAME_ONLY: &str = "
mutation RenameOnly($id: OperationId!, $project: ProjectId!, $name: String!) {
  renameProject(input: { operationId: $id, project: $project, displayName: $name }) {
    receipt { commit replayed revision }
    outcome { __typename }
  }
}";

const COLOR: &str = "
mutation Color($lease: ProjectLease!, $id: OperationId!, $color: ImageColor) {
  chooseImageColor(input: { lease: $lease, operationId: $id, color: $color }) {
    receipt { commit replayed revision }
    outcome { __typename ... on ImageColorChosen { color } ... on Problem { code } }
  }
}";

const NOTICE: &str = "
query Notice($lease: ProjectLease!) {
  project(lease: $lease) {
    ... on Project { revision displayName notices { kind ... on RulesFileRestored { keptAs } } voice { imageColor } }
  }
}";

const DISMISS: &str = "
mutation Dismiss($lease: ProjectLease!, $id: OperationId!) {
  dismissProjectNotice(input: { lease: $lease, operationId: $id, kind: RULES_FILE_RESTORED }) {
    receipt { commit replayed }
    outcome { __typename }
  }
}";

/// 開いている project の枠。 試験が入れ替える。
#[derive(Default)]
struct Slot(
    Mutex<Option<Arc<ProjectRuntime>>>,
    OnceLock<Arc<JobRuntime>>,
    /// 次に仕事を引かれたときに1回だけ走らせる。 読みの途中に割り込む。
    Mutex<Option<Box<dyn FnOnce() + Send>>>,
);

impl OpenProjects for Slot {
    fn current(&self) -> Option<Arc<ProjectRuntime>> {
        self.0.lock().expect("毒されていないこと").clone()
    }

    fn jobs(&self) -> Option<Arc<JobRuntime>> {
        let interrupt = self.2.lock().expect("毒されていないこと").take();
        if let Some(interrupt) = interrupt {
            interrupt();
        }
        let jobs = self
            .1
            .get_or_init(|| JobRuntime::start(JobConfig::default()));
        Some(Arc::clone(jobs))
    }

    fn aligner_identity(&self) -> Option<Arc<str>> {
        Some(Arc::from(takes::ALIGNER))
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

/// 歌わせるのは出力を持つ側で走る。 ここの試験は呼ばない（`koeru-app` の
/// `tests/graphql_songs.rs` が見る）。
struct NoSongs;

impl SongHost for NoSongs {
    fn sing(&self, _: ProjectLease, _: &str) -> Result<Singing, HostFailure> {
        unreachable!("この試験は歌わせない")
    }

    fn preview_latency(&self) -> Vec<PreviewLatency> {
        unreachable!("この試験は待ち時間を読まない")
    }
}

/// アプリの版と同梱物の代わり。 ここの試験は呼ばない。
struct NoApplication;

impl ApplicationHost for NoApplication {
    fn version(&self) -> String {
        unreachable!("この試験は版を読まない")
    }

    fn bundled_model_notice(&self) -> Result<String, HostFailure> {
        unreachable!("この試験は同梱物を読まない")
    }

    fn draft_diagnostics(&self) -> Result<DiagnosticsDraft, HostFailure> {
        unreachable!("この試験は診断の控えを作らない")
    }

    fn save_diagnostics(&self, _: &str) -> Result<Option<String>, HostFailure> {
        unreachable!("この試験は診断の控えを作らない")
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
    exports: Arc<distribution::Scripted>,
    executor: Executor,
}

fn executor(
    root: &Path,
    slot: &Arc<Slot>,
    refuse: &Arc<Mutex<Option<Refusal>>>,
    recording: &Arc<recording::Fake>,
    exports: &Arc<distribution::Scripted>,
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
        "library": LIBRARY,
        "create": CREATE,
        "rename": RENAME,
        "rename_only": RENAME_ONLY,
        "color": COLOR,
        "notice": NOTICE,
        "dismiss": DISMISS,
    });
    operations
        .as_object_mut()
        .expect("オブジェクトであること")
        .append(&mut distribution::operations());
    operations
        .as_object_mut()
        .expect("オブジェクトであること")
        .append(&mut observe::operations());
    operations
        .as_object_mut()
        .expect("オブジェクトであること")
        .append(&mut takes::operations());
    operations
        .as_object_mut()
        .expect("オブジェクトであること")
        .append(&mut review::operations());
    for (name, document) in recording::operations() {
        operations[name] = json!(document);
    }
    Executor::new(
        Services {
            privacy: Arc::new(PrivacyStore::at(root.join("privacy.json"))),
            library: Arc::new(LibraryStore::at(root.join("library"))),
            projects: Arc::clone(slot) as Arc<dyn OpenProjects>,
            audio: Arc::new(audio::Fake::default()),
            lifecycle: Arc::new(Opener {
                library: root.join("library"),
                slot: Arc::clone(slot),
                refuse: Arc::clone(refuse),
            }),
            subbanks: Arc::new(NoSubbanks),
            recording: Arc::clone(recording) as Arc<dyn RecordingHost>,
            exports: Arc::clone(exports) as Arc<dyn ExportHost>,
            reviews: Arc::new(review::Fake(Arc::clone(slot))),
            songs: Arc::new(NoSongs),
            application: Arc::new(NoApplication),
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
        let exports = Arc::new(distribution::Scripted::default());
        let executor = executor(&root, &slot, &refuse, &recording, &exports);
        Self {
            root,
            slot,
            refuse,
            recording,
            exports,
            executor,
        }
    }

    /// 台帳を開いたまま、実行の側だけを作り直す。
    fn restart(&mut self) {
        self.executor = executor(
            &self.root,
            &self.slot,
            &self.refuse,
            &self.recording,
            &self.exports,
        );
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
            "message": "この操作は、別の内容でもう受け付けています。画面を読み込み直してください。",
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
    // フォルダをファイルとして開いたときの断り方は OS で違う。 Windows は権限の失敗として返す。
    let message = if cfg!(windows) {
        "保存先に読み書きできません。空き容量と、フォルダの権限を確かめてください。"
    } else {
        "ファイルを読み書きできませんでした。もう一度試してください。"
    };
    assert_eq!(error["message"], message);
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
fn 要求の_debug_は変数も_送られた文字列も出さない() {
    let request = ExecuteRequest {
        operation: "query { ひみつ }".to_owned(),
        variables: json!({ "displayName": "ひみつ" }),
    };
    assert_eq!(format!("{request:?}"), "ExecuteRequest { .. }");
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
        "ファイルを読み書きできませんでした。もう一度試してください。"
    );
    // 無いファイルは、もう一度試しても出てこない。
    let response = open(ProjectError::Io(std::io::ErrorKind::NotFound.into()));
    assert_eq!(
        response["data"]["openProject"]["outcome"]["message"],
        "この音源の情報が壊れていて、開けません。"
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
            "保存先に読み書きできません。空き容量と、フォルダの権限を確かめてください。"
        );
    }
    // 契約に枝の無い理由は、`errors[]` に出る。
    let response = open(ProjectError::SnapshotOutOfOrder);
    assert_eq!(response["data"], Value::Null);
    let error = &response["errors"][0];
    assert_eq!(error["extensions"]["code"], "project.snapshot_out_of_order");
    assert_eq!(error["extensions"]["outcome"], "not_committed");
    assert_eq!(
        error["message"],
        "中身が変わっています。画面を読み込み直してください。"
    );
}

fn data(response: &Value) -> &Value {
    assert_eq!(response.get("errors"), None, "{response}");
    &response["data"]
}

fn create(f: &Fixture, id: &str, name: &str, preset: &str) -> Value {
    let response = f.run(
        "create",
        json!({ "id": id, "name": name, "preset": preset, "rules": null }),
    );
    data(&response)["createProject"].clone()
}

fn rename(f: &Fixture, id: &str, project: &Value, name: &str) -> Value {
    let response = f.run(
        "rename",
        json!({ "id": id, "project": project, "name": name }),
    );
    data(&response)["renameProject"].clone()
}

fn listed(f: &Fixture) -> Vec<Value> {
    let response = f.run("library", json!({}));
    data(&response)["library"]["projects"]
        .as_array()
        .expect("配列であること")
        .clone()
}

#[test]
fn 作る指示が2回届いても_project_は1つ() {
    let f = Fixture::new("create");
    let id = operation_id();
    let first = create(&f, &id, "A", "single");
    assert_eq!(first["outcome"]["__typename"], "ProjectCreated", "{first}");
    assert_eq!(first["receipt"]["replayed"], false);

    let again = create(&f, &id, "A", "single");
    assert_eq!(again["outcome"], first["outcome"]);
    assert_eq!(again["receipt"]["replayed"], true);

    let other = create(&f, &id, "B", "single");
    assert_eq!(other["outcome"]["__typename"], "OperationIdReused");
    // 識別子は意図の種類をまたいで1つ。
    let project = &first["outcome"]["project"]["id"];
    assert_eq!(
        rename(&f, &id, project, "B")["outcome"]["__typename"],
        "OperationIdReused"
    );

    let projects = listed(&f);
    assert_eq!(projects.len(), 1);
    assert_eq!(projects[0]["displayName"], "A");
    assert_eq!(projects[0]["subbankCount"], 1);
    assert!(projects[0]["rowCount"].as_i64().expect("数であること") > 0);
    assert_eq!(projects[0]["voice"]["completion"], "INCOMPLETE");
}

#[test]
fn 作った受領証の版は_開いた_project_の版と同じ() {
    let f = Fixture::new("create-revision");
    let created = create(&f, &operation_id(), "A", "single");
    let project = created["outcome"]["project"]["id"].clone();
    f.run("open", json!({ "project": project }));
    let runtime = f.slot.current().expect("開いていること");
    let revision = runtime
        .read(runtime.lease())
        .expect("読めること")
        .revision()
        .to_string();
    assert_eq!(created["receipt"]["revision"], revision);
}

#[test]
fn 途中で止まった作成を送り直しても_2つ目を作らない() {
    let f = Fixture::new("create-incomplete");
    let id = operation_id();
    std::fs::create_dir_all(f.root.join("library").join(&id)).expect("作れること");
    let again = create(&f, &id, "A", "single");
    assert_eq!(again["outcome"]["__typename"], "StorageProblem", "{again}");
    assert_eq!(again["outcome"]["code"], "project.create_incomplete");
    assert_eq!(again["receipt"]["commit"], "UNKNOWN");
    assert_eq!(listed(&f).len(), 1);
}

#[test]
fn 選んだ綴りの表は_base64_で届く() {
    let f = Fixture::new("create-rules");
    let with = |content: &str| {
        f.run(
            "create",
            json!({
                "id": operation_id(), "name": "A", "preset": "single",
                "rules": { "name": "presamp.ini", "content": content },
            }),
        )
    };
    // `[VERSION]\n1.7\n`
    let created = with("W1ZFUlNJT05dCjEuNwo=");
    assert_eq!(
        data(&created)["createProject"]["outcome"]["__typename"],
        "ProjectCreated"
    );
    // UTF-8 でも Shift_JIS でもないバイト列。
    let unreadable = with("/////w==");
    let outcome = &data(&unreadable)["createProject"]["outcome"];
    assert_eq!(outcome["__typename"], "InvalidRequest", "{unreadable}");
    assert_eq!(outcome["violations"][0]["field"], "rules");
    assert_eq!(outcome["violations"][0]["code"], "presamp.unreadable");
    // base64 でない中身は、要求の誤りとして断る。
    let broken = with("%%%");
    assert!(broken.get("errors").is_some(), "{broken}");
    assert_eq!(listed(&f).len(), 1);
}

#[test]
fn 受け取れない作り方は_何も作らずに欄を返す() {
    let f = Fixture::new("invalid-preset");
    let refused = create(&f, &operation_id(), "A", "nothing");
    assert_eq!(
        refused["outcome"]["__typename"], "InvalidRequest",
        "{refused}"
    );
    assert_eq!(refused["outcome"]["violations"][0]["field"], "preset");
    assert_eq!(refused["receipt"]["commit"], "NOT_COMMITTED");
    assert!(listed(&f).is_empty());
}

#[test]
fn 古い改名の送り直しは_あとの名前を上書きしない() {
    let f = Fixture::new("rename");
    let project = create(&f, &operation_id(), "A", "single")["outcome"]["project"]["id"].clone();
    let rename = |id: &str, name: &str| rename(&f, id, &project, name);
    let old = operation_id();
    assert_eq!(rename(&old, "B")["outcome"]["__typename"], "ProjectRenamed");
    assert_eq!(
        rename(&operation_id(), "C")["outcome"]["project"]["displayName"],
        "C"
    );
    let replayed = rename(&old, "B");
    assert_eq!(replayed["receipt"]["replayed"], true);
    assert_eq!(replayed["outcome"]["project"]["displayName"], "C");
    assert_eq!(
        rename(&old, "D")["outcome"]["__typename"],
        "OperationIdReused"
    );
    assert_eq!(
        rename(&operation_id(), "  ")["outcome"]["__typename"],
        "InvalidRequest"
    );
    assert_eq!(listed(&f)[0]["displayName"], "C");
}

#[test]
fn 指した先の無い改名は_参照先なしになる() {
    let f = Fixture::new("rename-unknown");
    for project in [json!(operation_id()), json!("識別子ではない")] {
        let refused = rename(&f, &operation_id(), &project, "B");
        assert_eq!(
            refused["outcome"]["__typename"], "ReferenceNotFound",
            "{refused}"
        );
        assert_eq!(refused["outcome"]["code"], "project.unknown");
        assert_eq!(refused["receipt"]["commit"], "NOT_COMMITTED");
    }
}

#[test]
fn 台帳を読めない音源も_名前と理由を添えて一覧に残る() {
    let f = Fixture::new("unreadable");
    let id = create(&f, &operation_id(), "A", "single")["outcome"]["project"]["id"].clone();
    let dir = f
        .root
        .join("library")
        .join(id.as_str().expect("文字列であること"));
    std::fs::write(dir.join("project.db"), "壊れた台帳").expect("書けること");
    let projects = listed(&f);
    assert_eq!(
        projects[0]["__typename"], "UnreadableProject",
        "{projects:?}"
    );
    assert_eq!(projects[0]["id"], id);
    assert_eq!(projects[0]["displayName"], "A");
    assert_eq!(projects[0]["code"], "project.ledger_unreadable");
    assert_eq!(projects[0]["class"], "CORRUPT");

    // 名前は manifest にあるので変えられる。 要約を引かなければ、受領証は失わない。
    let response = f.run(
        "rename_only",
        json!({ "id": operation_id(), "project": id, "name": "B" }),
    );
    let renamed = &data(&response)["renameProject"];
    assert_eq!(renamed["outcome"]["__typename"], "ProjectRenamed");
    assert_eq!(renamed["receipt"]["commit"], "COMMITTED");
    assert_eq!(renamed["receipt"]["revision"], "unknown");
    assert_eq!(listed(&f)[0]["displayName"], "B");
}

#[test]
fn 選んだ色は_送り直しで上書きされない() {
    let f = Fixture::new("color");
    let runtime = f.open_project();
    let lease = runtime.lease().to_string();
    let color = |id: &str, color: Value| {
        let response = f.run("color", json!({ "lease": lease, "id": id, "color": color }));
        data(&response)["chooseImageColor"].clone()
    };
    let chosen = || {
        let response = f.run("notice", json!({ "lease": lease }));
        data(&response)["project"]["voice"]["imageColor"].clone()
    };
    let old = operation_id();
    let first = color(&old, json!("TEAL"));
    assert_eq!(first["outcome"]["color"], "TEAL");
    assert_eq!(first["receipt"]["commit"], "COMMITTED");
    color(&operation_id(), json!("PLUM"));

    let replayed = color(&old, json!("TEAL"));
    assert_eq!(replayed["receipt"]["replayed"], true);
    assert_eq!(
        replayed["receipt"]["revision"],
        first["receipt"]["revision"]
    );
    assert_eq!(chosen(), "PLUM");
    assert_eq!(
        color(&old, json!("PINK"))["outcome"]["__typename"],
        "OperationIdReused"
    );

    assert_eq!(
        color(&operation_id(), Value::Null)["outcome"]["color"],
        Value::Null
    );
    assert_eq!(chosen(), Value::Null);

    f.open_project();
    let expired = color(&operation_id(), json!("TEAL"));
    assert_eq!(expired["outcome"]["__typename"], "ProjectLeaseExpired");
}

#[test]
fn 綴りの表を戻した知らせは_下ろすまで残る() {
    let f = Fixture::new("notice");
    let runtime = f.open_project();
    let lease = runtime.lease().to_string();
    let notices = || {
        let response = f.run("notice", json!({ "lease": lease }));
        data(&response)["project"]["notices"].clone()
    };
    let prepare = || {
        koeru_runtime::opening::prepare(&runtime, koeru_core::inventory::UnitSet::Core)
            .expect("支度できること");
    };
    prepare();
    assert_eq!(notices(), json!([]));
    std::fs::write(runtime.dir().presamp_path(), "書き換えた").expect("書けること");
    prepare();
    let kept = notices();
    assert_eq!(kept[0]["kind"], "RULES_FILE_RESTORED", "{kept}");
    assert!(kept[0]["keptAs"].is_string());

    let id = operation_id();
    for replayed in [false, true] {
        let response = f.run("dismiss", json!({ "lease": lease, "id": id }));
        let dismissed = &data(&response)["dismissProjectNotice"];
        assert_eq!(dismissed["outcome"]["__typename"], "ProjectNoticeDismissed");
        assert_eq!(dismissed["receipt"]["commit"], "COMMITTED");
        assert_eq!(dismissed["receipt"]["replayed"], replayed);
        assert_eq!(notices(), json!([]));
    }
}
