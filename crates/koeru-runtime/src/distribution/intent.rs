//! GraphQL から来る、配布の値と配布物の意図。
//!
//! どれも台帳だけで決まるので、収録の状態を持つ側を通さず、[`ProjectRuntime`] の書き手で
//! 当てる。 テイクの確定を待たない。 控え（[`crate::host::Receipts`]）を通すのは呼ぶ側。

use std::sync::Arc;

use koeru_core::db::{Distribution, Ledger};
use koeru_core::project::Manifest;
use koeru_core::release::content_hash;
use koeru_failure::{Class, Failure as _, Outcome};
use koeru_model::id::DistributionId;
use koeru_package::icon;

use super::{
    DistributionAnswer, DistributionError, DistributionSummary, ImageRole, PackagedSubbankChange,
    ReviseDistribution, SettingsInput, SettingsRejection, merged, prepare_image, save_settings,
    set_image, settings,
};
use crate::host::{self, Applied, Based, HostFailure};
use crate::subbank::Violation;
use crate::{ProjectLease, ProjectRuntime};

type Hosted<T> = Result<Applied<T>, HostFailure>;

/// 書き手の鍵を握ったまま、manifest と一緒に渡す。
fn at<T>(
    runtime: &ProjectRuntime,
    lease: &ProjectLease,
    run: impl FnOnce(&mut Ledger, &Manifest) -> Hosted<T>,
) -> Hosted<T> {
    let mut ledger = runtime.writer(lease)?;
    let manifest = runtime
        .dir()
        .read_manifest()
        .map_err(|e| HostFailure::of(e, Outcome::NotStarted))?;
    run(&mut ledger, &manifest)
}

/// 配布に出す値を保存し、読み直した値を返す。 画像の中身は載せない。
///
/// # Errors
///
/// 貸与が切れている、台帳や manifest を扱えない。
pub fn save(
    runtime: &ProjectRuntime,
    lease: &ProjectLease,
    input: &SettingsInput,
) -> Hosted<Result<Distribution, SettingsRejection>> {
    at(runtime, lease, |ledger, manifest| {
        host::write(ledger, |ledger| {
            let next = merged(settings(ledger, manifest)?, input);
            match save_settings(ledger, &next) {
                Ok(()) => {}
                Err(DistributionError::Settings(r)) => return Ok(Err(r)),
                Err(e) => return Err(e),
            }
            // 答えは起動のあいだ控えに残る。 使わない画像まで抱えない。
            Ok(Ok(Distribution {
                icon: None,
                portrait: None,
                ..settings(ledger, manifest)?
            }))
        })
    })
}

/// 入れ替える画像。 控えの照合に使うので、中身ではなく指紋で比べる。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImageRequest {
    pub role: ImageRole,
    digest: String,
}

impl ImageRequest {
    #[must_use]
    pub fn of(role: ImageRole, bytes: &[u8]) -> Self {
        Self {
            role,
            digest: content_hash(bytes),
        }
    }
}

/// 保存してある画像。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredImage {
    pub media_type: &'static str,
    pub bytes: Arc<[u8]>,
}

impl StoredImage {
    #[must_use]
    pub fn of(bytes: Vec<u8>) -> Self {
        Self {
            media_type: icon::media_type(&bytes),
            bytes: bytes.into(),
        }
    }
}

/// 画像を入れ替え、保存した形で返す（`REQ-350GRR`）。
///
/// # Errors
///
/// 貸与が切れている、台帳や manifest を扱えない、読めた画像を保存する形にできない。
pub fn replace_image(
    runtime: &ProjectRuntime,
    lease: &ProjectLease,
    role: ImageRole,
    bytes: Vec<u8>,
) -> Hosted<Result<StoredImage, Violation>> {
    // 大きな画像の変換に時間がかかる。 書き手の鍵を取る前に済ませる。
    let prepared = match prepare_image(role, bytes) {
        Ok(image) => Ok(image),
        Err(e) if e.class() == Class::InvalidInput => Err(Violation {
            field: "file",
            code: e.code(),
        }),
        Err(e) => return Err(HostFailure::of(e, Outcome::NotStarted)),
    };
    at(runtime, lease, |ledger, manifest| {
        host::write(ledger, |ledger| {
            let image = match prepared {
                Ok(image) => image,
                Err(v) => return Ok(Err(v)),
            };
            let stored = StoredImage::of(image.bytes.clone());
            set_image(ledger, manifest, role, Some(image))?;
            Ok::<_, DistributionError>(Ok(stored))
        })
    })
}

/// 画像を外す（`REQ-350GRR`）。
///
/// # Errors
///
/// 貸与が切れている、台帳や manifest を扱えない。
pub fn remove_image(runtime: &ProjectRuntime, lease: &ProjectLease, role: ImageRole) -> Hosted<()> {
    let applied = at(runtime, lease, |ledger, manifest| {
        host::write(ledger, |ledger| {
            set_image(ledger, manifest, role, None)?;
            Ok::<_, DistributionError>(Ok::<(), std::convert::Infallible>(()))
        })
    })?;
    Ok(applied.map(|_| ()))
}

/// 配布物を写して足す（`REQ-J4D5M9`）。
///
/// # Errors
///
/// 貸与が切れている、台帳や manifest を扱えない。
pub fn duplicate(
    runtime: &ProjectRuntime,
    lease: &ProjectLease,
    source: DistributionId,
) -> Hosted<DistributionAnswer<DistributionSummary>> {
    at(runtime, lease, |ledger, manifest| {
        host::write(ledger, |ledger| super::duplicate(ledger, manifest, source))
    })
}

/// 配布物を直す意図。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReviseRequest {
    pub base_revision: String,
    pub distribution: DistributionId,
    pub name: Option<String>,
    pub archive_name: Option<String>,
    pub subbanks: Option<Vec<PackagedSubbankChange>>,
    pub terms: Option<String>,
    pub clear_terms: bool,
    pub draft_version: Option<String>,
    pub clear_draft_version: bool,
}

/// 配布物の欄を直す（`REQ-J4D5M9`、`REQ-VN9RZ3`、`REQ-X1F7AX`）。 読んでいた版が古ければ当てない。
///
/// # Errors
///
/// 貸与が切れている、台帳や manifest を扱えない。
pub fn revise(
    runtime: &ProjectRuntime,
    lease: &ProjectLease,
    request: &ReviseRequest,
) -> Hosted<Based<DistributionAnswer<DistributionSummary>>> {
    let input = ReviseDistribution {
        name: request.name.as_deref(),
        archive_name: request.archive_name.as_deref(),
        subbanks: request.subbanks.as_deref(),
        terms: request.terms.as_deref(),
        clear_terms: request.clear_terms,
        draft_version: request.draft_version.as_deref(),
        clear_draft_version: request.clear_draft_version,
    };
    at(runtime, lease, |ledger, manifest| {
        host::write_based(ledger, Some(&request.base_revision), |ledger| {
            super::revise(ledger, manifest, request.distribution, &input)
        })
    })
}

/// 配布物を消す（`REQ-J4D5M9`）。
///
/// # Errors
///
/// 貸与が切れている、台帳を扱えない。
pub fn remove(
    runtime: &ProjectRuntime,
    lease: &ProjectLease,
    distribution: DistributionId,
) -> Hosted<DistributionAnswer<()>> {
    host::write(&mut *runtime.writer(lease)?, |ledger| {
        super::remove(ledger, distribution)
    })
}
