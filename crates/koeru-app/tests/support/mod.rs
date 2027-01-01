//! ウィンドウを出さずに、画面と同じ IPC でアプリを呼ぶ。
//!
//! 起動（`koeru_app_lib::run`）と同じ関数で状態とコマンドを登録する。 違うのは、
//! WebView が偽物であることと、実行を許す operation を試験が渡すことだけ。

use std::path::Path;
use std::sync::Arc;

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
use tauri::{App, WebviewWindow, WebviewWindowBuilder};

/// `operations` は hash と文書の組。 同意は `dir` に置き、ライブラリは `dir/library`。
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
        .invoke_handler(graphql::invoke_handler(|_| false))
        .build(mock_context(noop_assets()))
        .expect("組み立てられること");
    graphql::manage(
        app.handle(),
        Arc::new(PrivacyStore::at(dir.join("privacy.json"))),
        Arc::new(LibraryStore::at(library)),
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
    get_ipc_response(
        window,
        InvokeRequest {
            cmd: "graphql_execute".to_owned(),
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
