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
}
