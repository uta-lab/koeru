//! アプリそのものの情報（`Query.application`）。 project に属さない。

use crate::host::HostFailure;

/// 標本位置をミリ秒へ直すのに使うマスターのレート（`REQ-GV2THK`）。
pub use koeru_formats::wav::MASTER_RATE_HZ;

/// 実行ファイルを持つ側で答える値。
pub trait ApplicationHost: Send + Sync {
    fn version(&self) -> String;

    /// 同梱しているモデルのライセンス表記（`REQ-PK0Y62`）。
    ///
    /// # Errors
    ///
    /// モデルの台帳を読めない、台帳が規律を満たさない。
    fn bundled_model_notice(&self) -> Result<String, HostFailure>;

    /// 本人に見せる診断の控えを組む。 まだ保存しない（`DEC-BNKG6C`）。
    ///
    /// # Errors
    ///
    /// 端末内のログを読めない。
    fn draft_diagnostics(&self) -> Result<DiagnosticsDraft, HostFailure>;

    /// 見せた控えをそのまま保存し、ファイル名を返す。 最後に見せたものでなければ `None`。
    ///
    /// # Errors
    ///
    /// 書けない。
    fn save_diagnostics(&self, id: &str) -> Result<Option<String>, HostFailure>;
}

/// 本人に見せた診断の控え。
#[derive(Debug, Clone)]
pub struct DiagnosticsDraft {
    pub id: String,
    /// 保存する中身の全文。
    pub text: String,
}
