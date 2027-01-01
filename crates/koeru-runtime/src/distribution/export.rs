//! 書き出しの口（`prepareExport` → `commitExport`）と、その受け渡しの形。
//!
//! 計画を作る手は何も書き換えない。 確定する手は、計画を作ったときの版のままなら書き出す。
//! 旧いコマンドは1回の呼び出しで両方をしていて、途中で5値を直し、素材の名前を変えていた。
//! 直しが残っていれば、計画の側で断る。 名前は確定のときに直す（[`ExportPlan::normalized_names`]）。

use koeru_core::db::Revision;
pub use koeru_core::project::Method;
use koeru_core::release::Release;
pub use koeru_formats::text::TextEncoding;
use koeru_model::id::{DistributionId, RowId, TakeId};
use koeru_model::target::TargetKey;
pub use koeru_package::profile::Profile;

use crate::host::{Applied, HostFailure};
use crate::subbank::Violation;
use crate::{ProjectLease, ProjectReadSession, ProjectRuntime};

/// いま書き出せるか（SDL の `ExportReadiness`、`REQ-PE3VX3`）。
#[derive(Debug, Clone, PartialEq)]
pub struct ExportReadiness {
    pub may_export: bool,
    pub available_profiles: Vec<Profile>,
    pub file_count: usize,
    pub alias_count: usize,
    pub exportable_methods: Vec<Method>,
    /// 足りていない対象。 全件。 並びは枠の順、枠の中では綴りの順。
    pub missing_targets: Vec<MissingTarget>,
    pub required_table_known: bool,
    /// 確認が済み、書き出し前の検証で直すところも残っていないか（`INV-4Q5G7H`、`REQ-JM8TNV`）。
    pub settings_reviewed: bool,
    pub findings: Vec<Finding>,
    pub unencodable: Vec<Unencodable>,
    pub downgrades: Vec<Downgrade>,
    /// NFC へ直せずに残る素材の名前（`REQ-BF3CAC`）。 直せる名前は確定のときに直すので、入れない。
    pub non_nfc_names: Vec<String>,
    pub clipped_takes: Vec<ClippedTake>,
}

/// 足りていない録る対象と、その綴り。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MissingTarget {
    pub key: TargetKey,
    pub alias: String,
}

/// 検証の指摘1件（`REQ-96JNRE`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    pub code: &'static str,
    pub file: String,
    pub alias: Option<String>,
    pub row: Option<RowId>,
    pub detail: Option<String>,
}

/// CP932 で書けない場所（`REQ-1CK36H`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    VoiceName,
    CharacterField,
    ReadmeSection,
    Alias,
    RulesFile,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unencodable {
    pub place: Place,
    pub label: Option<String>,
    pub chars: Vec<char>,
    pub suggestion: Option<String>,
    pub row: Option<RowId>,
}

/// 下位方式への書き出し（`REQ-Z29XFW`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Downgrade {
    pub method: Method,
    pub duplicated_bytes: u64,
}

/// フルスケールに達している採用テイク（`REQ-XBTGR5`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClippedTake {
    pub row: RowId,
    pub take: TakeId,
    pub runs: u32,
}

/// 配布物に入るファイル1つ（`REQ-JM685Q`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackageFile {
    pub name: String,
    pub bytes: u64,
}

/// `prepareExport` の要求。 省いた欄の決め方は SDL にある。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PrepareRequest {
    pub distribution: Option<DistributionId>,
    pub version: Option<String>,
    pub method: Option<Method>,
    pub profile: Option<Profile>,
}

/// 確定していない書き出しの計画（SDL の `ExportPlan`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportPlan {
    pub id: String,
    pub based_on: Revision,
    pub distribution: DistributionId,
    pub version: String,
    pub method: Method,
    pub profile: Profile,
    pub file_count: usize,
    pub alias_count: usize,
    pub total_bytes: u64,
    /// 確定のときに NFC へ直す素材の名前の数（`REQ-BF3CAC`）。
    pub normalized_names: usize,
}

/// 計画を作る手の答え。
#[derive(Debug, Clone)]
pub enum Prepared {
    Planned(ExportPlan),
    /// 今は書き出せない。 `reason` が、旧いコマンドが返していた理由。
    Blocked {
        reason: HostFailure,
        readiness: Box<ExportReadiness>,
    },
    Invalid(Violation),
    /// この環境では、選んだ書き出し方を使えない（`REQ-AHWPJ5`）。
    Unavailable(HostFailure),
}

/// 計画を確定する手の答え。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Committed {
    Published(Release),
    /// 計画を作ったあとに台帳が変わった。
    Stale {
        expected: Revision,
        actual: Revision,
    },
    /// 指した計画が無い。 開き直す前に作ったものか、知らない識別子。
    UnknownPlan,
}

/// 書き出した原音設定のファイル（`REQ-6H4HS6`）。 在り処は渡さない（`REQ-KW0AR4`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SettingsFile {
    pub file_name: String,
    pub entry_count: usize,
}

/// 書き出しを、素材を読める側で走らせる口。 移行中は `koeru-app` が実装する。
///
/// 読みと計画は、渡された読みの版だけを見る。 収録の状態の鍵を取らない——テイクの確定が
/// その鍵を数秒握るので、画面の読みが止まる。
pub trait ExportHost: Send + Sync + 'static {
    /// # Errors
    ///
    /// 台帳やファイルを読めない、保存してある書き出し方を知らない。
    fn readiness(&self, session: &ProjectReadSession) -> Result<ExportReadiness, HostFailure>;

    /// # Errors
    ///
    /// 台帳やファイルを読めない、組み立てられない。
    fn contents(&self, session: &ProjectReadSession) -> Result<Vec<PackageFile>, HostFailure>;

    /// 計画を作って覚える。 何も書き換えない。
    ///
    /// # Errors
    ///
    /// 台帳やファイルを読めない、保存してある書き出し方を知らない、配布物が1つも無い。
    fn prepare(
        &self,
        session: &ProjectReadSession,
        request: &PrepareRequest,
    ) -> Result<Prepared, HostFailure>;

    /// 計画どおりに書き出し、履歴に1件足す（`REQ-DVG4ZR`）。
    ///
    /// # Errors
    ///
    /// 貸与が切れている、台帳やファイルを扱えない、計画のあとで素材のファイルが変わっていた。
    fn commit(
        &self,
        runtime: &ProjectRuntime,
        lease: &ProjectLease,
        plan: &str,
    ) -> Result<Applied<Committed>, HostFailure>;

    /// 原音設定のファイルだけを書き出す。 内側の `Err` は、今は受けられない理由。
    ///
    /// # Errors
    ///
    /// 貸与が切れている、台帳やファイルを扱えない。
    fn export_settings_file(
        &self,
        lease: ProjectLease,
        encoding: TextEncoding,
    ) -> Result<Applied<Result<SettingsFile, HostFailure>>, HostFailure>;
}
