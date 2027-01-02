//! GraphQL の運び口（`DEC-NWRM7M`）。
//!
//! 画面から来る要求を [`Executor`] へ渡し、応答をそのまま返す。 領域の操作が増えても
//! コマンドは増えない。 判断も、状態のロックも、ここには置かない。 購読は
//! [`crate::graphql_stream`] が運ぶ。
//!
//! tauri-specta の登録（[`crate::builder`]）には載せない。 載せると、応答の型が Rust から
//! 作られて、契約の正本が2つになる。

use std::sync::Arc;

use koeru_failure::Class;
use koeru_graphql::{
    ExecuteRequest, ExecutionPanicked, Executor, OpenProjects, Operations, OperationsError,
    ProjectLifecycle, Refusal, Response, Services,
};
use koeru_runtime::ProjectRuntime;
use koeru_runtime::host::Receipts;
use koeru_runtime::jobs::JobRuntime;
use koeru_runtime::library::LibraryStore;
use koeru_runtime::privacy::PrivacyStore;
use tauri::ipc::Invoke;
use tauri::{AppHandle, Manager, Runtime, State};
use uuid::Uuid;

use crate::commands::AppState;
use crate::diagnostics::Bundles;
use crate::error::{AppError, Result};
use crate::graphql_audio::Audio;
use crate::graphql_export::Exports;
use crate::graphql_recording::Recording;
use crate::graphql_review::Reviews;
use crate::graphql_songs::{Application, Songs};
use crate::graphql_stream::{self, Subscriptions};
use crate::graphql_subbank::Subbanks;

/// 画面が使う operation の一覧。 画面を組むときに graphql-codegen が作る
/// （`ui/codegen.ts` の `persistedDocuments`）。
const OPERATIONS: &str = include_str!("../ui/src/gql/persisted-documents.json");

/// 埋め込んだ一覧を読む。
///
/// # Errors
///
/// 一覧が壊れている。 組み立ての誤りなので、起動時に落とす。
pub fn operations() -> std::result::Result<Operations, OperationsError> {
    Operations::from_persisted(OPERATIONS)
}

/// 開いている project を、[`AppState`] の枠から引く。
struct OpenProject<R: Runtime>(AppHandle<R>);

/// project を開く口。 入れ替えるときに音声の資源を手放すので、[`AppState`] を通す。
struct Lifecycle<R: Runtime>(AppHandle<R>);

impl<R: Runtime> ProjectLifecycle for Lifecycle<R> {
    fn open(&self, project: Uuid) -> std::result::Result<Arc<ProjectRuntime>, Refusal> {
        let state = self.0.try_state::<AppState>().ok_or_else(|| {
            Box::new(AppError::new(
                "graphql.state_missing",
                Class::Internal,
                "アプリの状態が無い",
            )) as Refusal
        })?;
        state
            .open_project(project)
            .map_err(|e| Box::new(e) as Refusal)
    }
}

impl<R: Runtime> OpenProjects for OpenProject<R> {
    // `AppState::project_runtime` は `Studio` のロックを取らない。 取る形に変えると、
    // テイクの確定のあいだ画面の読みが全部止まる（`tests/graphql_lock.rs` が見る）。
    fn current(&self) -> Option<Arc<ProjectRuntime>> {
        self.0.try_state::<AppState>()?.project_runtime()
    }

    fn jobs(&self) -> Option<Arc<JobRuntime>> {
        Some(self.0.try_state::<AppState>()?.jobs())
    }

    fn aligner_identity(&self) -> Option<Arc<str>> {
        Some(self.0.try_state::<AppState>()?.aligner_identity())
    }
}

/// 契約の実行を、アプリの状態に載せる。
pub fn manage<R: Runtime>(
    app: &AppHandle<R>,
    privacy: Arc<PrivacyStore>,
    library: Arc<LibraryStore>,
    diagnostics: Bundles,
    operations: Operations,
) {
    let diagnostics = Arc::new(diagnostics);
    // 保存した控えを見せる口（`host_shell`）も、同じものを引く。
    app.manage(Arc::clone(&diagnostics));
    app.manage(Arc::new(Executor::new(
        Services {
            privacy,
            library,
            projects: Arc::new(OpenProject(app.clone())),
            audio: Arc::new(Audio(app.clone())),
            lifecycle: Arc::new(Lifecycle(app.clone())),
            subbanks: Arc::new(Subbanks(app.clone())),
            recording: Arc::new(Recording(app.clone())),
            exports: Arc::new(Exports::new(app.clone())),
            reviews: Arc::new(Reviews(app.clone())),
            songs: Arc::new(Songs(app.clone())),
            application: Arc::new(Application(diagnostics)),
            receipts: Receipts::default(),
        },
        operations,
    )));
    app.manage(Arc::new(Subscriptions::default()));
}

/// 一覧にある operation を1つ実行する。
///
/// 予期できる失敗も想定外の失敗も、応答（`data` と `errors`）の中に入る。 `Err` に
/// なるのは、実行そのものが panic したときだけ。
#[tauri::command]
async fn graphql_execute(
    executor: State<'_, Arc<Executor>>,
    request: ExecuteRequest,
) -> Result<Response> {
    let executor = Arc::clone(&executor);
    // resolver は SQLite とファイルを同期で読むので、待ってよいスレッドで回す。
    tauri::async_runtime::spawn_blocking(move || {
        tauri::async_runtime::block_on(executor.execute(request))
    })
    .await
    .map_err(|_| AppError::from_failure(ExecutionPanicked))
}

/// 運び口のコマンドを先に見て、残りを `legacy` へ渡す。
///
/// `legacy` は tauri-specta の登録。 画面を移し終えたら引数ごと消える（`DEC-NWRM7M`）。
pub(crate) fn invoke_handler<R: Runtime>(
    legacy: impl Fn(Invoke<R>) -> bool + Send + Sync + 'static,
) -> impl Fn(Invoke<R>) -> bool + Send + Sync + 'static {
    // マクロの閉包は、受け取る型を書かないと推論できない。
    let transport: Box<dyn Fn(Invoke<R>) -> bool + Send + Sync> =
        Box::new(tauri::generate_handler![
            graphql_execute,
            graphql_stream::graphql_subscribe,
            graphql_stream::graphql_ack,
            graphql_stream::graphql_unsubscribe,
        ]);
    move |invoke| {
        if matches!(
            invoke.message.command(),
            "graphql_execute" | "graphql_subscribe" | "graphql_ack" | "graphql_unsubscribe"
        ) {
            transport(invoke)
        } else {
            legacy(invoke)
        }
    }
}
