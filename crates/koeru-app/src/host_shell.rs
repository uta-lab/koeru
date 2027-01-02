//! OS の側で起こす操作（desktop host の口、`DEC-R9D5SA`）。
//!
//! application の契約（canonical SDL）に載せない。 別の consumer がファイルマネージャを
//! 開くことは無い。 tauri-specta の登録にも載せず、画面の側の型は `ui/src/lib/host.ts` が
//! 手で持つ（名前と引数のずれは `tests/offline.rs` が見る）。 増やすのは、OS の画面を出すだけで
//! project を読み書きしない操作に限る。

use std::sync::Arc;

use tauri::ipc::Invoke;
use tauri::{Runtime, State};

use crate::commands::{AppState, lock};
use crate::diagnostics::Bundles;
use crate::error::Result;

/// 書き出したものを、OS のファイルマネージャで見せる（`REQ-KW0AR4`）。
///
/// 受け取るのは `ReleaseId` だけ。 在り処は Rust が台帳から引く。
#[tauri::command(async)]
fn reveal_release(state: State<'_, AppState>, release: String) -> Result<()> {
    // 読めない識別子は、記録が無いのと同じ。
    let seq = release.parse().unwrap_or(-1);
    lock(&state)?.reveal_release(seq)
}

/// 開いている音源のフォルダを、OS のファイルマネージャで見せる（`REQ-KW0AR4`）。
///
/// 渡すものは無い。 在り処は Rust が開いている音源から引く。
#[tauri::command(async)]
fn reveal_project(state: State<'_, AppState>) -> Result<()> {
    lock(&state)?.reveal_project()
}

/// 保存した診断の控えを、OS のファイルマネージャで見せる（`REQ-KW0AR4`、`DEC-BNKG6C`）。
///
/// 渡すものは無い。 控えは1つしか無く、在り処は Rust が知っている。
#[tauri::command(async)]
fn reveal_diagnostics(diagnostics: State<'_, Arc<Bundles>>) -> Result<()> {
    diagnostics.reveal()
}

/// host の口を先に見て、残りを `next` へ渡す。
pub(crate) fn invoke_handler<R: Runtime>(
    next: impl Fn(Invoke<R>) -> bool + Send + Sync + 'static,
) -> impl Fn(Invoke<R>) -> bool + Send + Sync + 'static {
    // マクロの閉包は、受け取る型を書かないと推論できない。
    let host: Box<dyn Fn(Invoke<R>) -> bool + Send + Sync> = Box::new(tauri::generate_handler![
        reveal_release,
        reveal_project,
        reveal_diagnostics
    ]);
    move |invoke| {
        if matches!(
            invoke.message.command(),
            "reveal_release" | "reveal_project" | "reveal_diagnostics"
        ) {
            host(invoke)
        } else {
            next(invoke)
        }
    }
}
