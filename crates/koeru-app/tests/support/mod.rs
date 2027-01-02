//! ウィンドウを出さずに、画面と同じ IPC でアプリを呼ぶ。
//!
//! 起動（`koeru_app_lib::run`）と同じ関数で状態とコマンドを登録する。 違うのは、
//! WebView が偽物であることと、実行を許す operation を試験が渡すことだけ。

use std::collections::HashMap;
use std::path::Path;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};

use koeru_app_lib::diagnostics::{Bundles, LocalLog};
use koeru_app_lib::graphql;
use koeru_graphql::Operations;
use koeru_runtime::library::LibraryStore;
use koeru_runtime::privacy::PrivacyStore;
use serde_json::{Value, json};
use tauri::ipc::{CallbackFn, InvokeBody};
use tauri::test::{
    INVOKE_KEY, MockRuntime, get_ipc_response, mock_builder, mock_context, noop_assets,
};
use tauri::webview::InvokeRequest;
use tauri::{App, Manager as _, WebviewWindow, WebviewWindowBuilder};

/// Channel で届いたものの宛先。 鍵は画面の側の Channel の番号（`support/stream.rs` が入れる）。
#[derive(Default)]
pub(crate) struct Inbox(pub(crate) Mutex<HashMap<u32, Sender<Value>>>);

/// `operations` は hash と文書の組。 同意は `dir` に置き、ライブラリは `dir/library`、ログは
/// `dir/logs` にあるものとして読む。
pub(crate) fn app(
    dir: &Path,
    operations: &Value,
) -> (App<MockRuntime>, WebviewWindow<MockRuntime>) {
    app_with_library(dir, &dir.join("library"), operations)
}

/// ライブラリの場所を指して組み立てる。 `Studio` を別に持つ試験が、同じ場所を指す。
pub(crate) fn app_with_library(
    dir: &Path,
    library: &Path,
    operations: &Value,
) -> (App<MockRuntime>, WebviewWindow<MockRuntime>) {
    let app = mock_builder()
        .invoke_handler(koeru_app_lib::invoke_handler(|_| false))
        .channel_interceptor(|webview, channel, _, body| {
            let inbox = webview.state::<Inbox>();
            let Some(to) = inbox
                .0
                .lock()
                .expect("毒されていない")
                .get(&channel.0)
                .cloned()
            else {
                return false;
            };
            let message = body.clone().deserialize().expect("JSON であること");
            // 受け手が先に居なくなっていてもよい。
            let _ = to.send(message);
            true
        })
        .build(mock_context(noop_assets()))
        .expect("組み立てられること");
    app.manage(Inbox::default());
    graphql::manage(
        app.handle(),
        Arc::new(PrivacyStore::at(dir.join("privacy.json"))),
        Arc::new(LibraryStore::at(library)),
        Bundles::new(LocalLog::unopened(), Some(dir.join("logs"))),
        Operations::from_persisted(&operations.to_string()).expect("一覧を読めること"),
    );
    let window = WebviewWindowBuilder::new(&app, "main", tauri::WebviewUrl::default())
        .build()
        .expect("ウィンドウを作れること");
    (app, window)
}

/// 画面が送る形のまま送り、応答を受け取る。
pub(crate) fn execute(
    window: &WebviewWindow<MockRuntime>,
    operation: &str,
    variables: Value,
) -> Result<Value, Value> {
    let body = json!({ "request": { "operation": operation, "variables": variables } });
    invoke(window, "graphql_execute", body)
}

pub(crate) fn invoke(
    window: &WebviewWindow<MockRuntime>,
    command: &str,
    body: Value,
) -> Result<Value, Value> {
    get_ipc_response(
        window,
        InvokeRequest {
            cmd: command.to_owned(),
            callback: CallbackFn(0),
            error: CallbackFn(1),
            url: "tauri://localhost".parse().expect("URL であること"),
            body: InvokeBody::Json(body),
            headers: tauri::http::HeaderMap::default(),
            invoke_key: INVOKE_KEY.to_owned(),
        },
    )
    .map(|b| b.deserialize().expect("JSON であること"))
}
