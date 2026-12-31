//! 名前を付けて残す配布物（`DEC-XA52CJ`）。 規則は [`koeru_runtime::distribution`] にある。
//!
//! ここが持つのは、開いているプロジェクトの台帳を渡すことと、版を選んで書き出すこと。
//! 書き出しは確認キューとアライナの結果を読むので、収録の状態の側に残る。
//!
//! **どれも `open_project` を呼ばない**（`REQ-RJ3JMN`）。 開いている収録セッションは続く。
//! 断る理由は値で返す（`DEC-F4THVT`）。 [`AppError`] になるのは台帳やファイルを扱えないときだけ。

use koeru_model::id::DistributionId;
use koeru_runtime::distribution::{self, DistributionRefusal};
pub use koeru_runtime::distribution::{
    DistributionAnswer, DistributionDenied, DistributionSummary, PackagedSubbankChange,
    PackagedSubbankSummary, ReviseDistribution,
};

use super::{Studio, Violation, now_rfc3339};
use crate::error::{AppError, Result};
use crate::packaging;

impl Studio {
    /// 配布物を足した順で（SDL の `DistributionFacet.distributions`、`REQ-J4D5M9`）。
    ///
    /// # Errors
    ///
    /// プロジェクトを開いていない、台帳を読めない。
    #[tracing::instrument(skip(self))]
    pub fn distributions(&mut self) -> Result<Vec<DistributionSummary>> {
        let manifest = self.opened()?.dir().read_manifest()?;
        Ok(distribution::list(&mut *self.writer()?, &manifest)?)
    }

    /// 配布物を写して足す（SDL の `duplicateDistribution`、`REQ-J4D5M9`）。
    ///
    /// # Errors
    ///
    /// プロジェクトを開いていない、台帳を書けない。
    #[tracing::instrument(skip(self, source))]
    pub fn duplicate_distribution(
        &mut self,
        source: DistributionId,
    ) -> Result<DistributionAnswer<DistributionSummary>> {
        let manifest = self.opened()?.dir().read_manifest()?;
        Ok(distribution::duplicate(
            &mut *self.writer()?,
            &manifest,
            source,
        )?)
    }

    /// 配布物の欄を直す（SDL の `reviseDistribution`、`REQ-J4D5M9`、`REQ-VN9RZ3`、`REQ-X1F7AX`）。
    ///
    /// # Errors
    ///
    /// プロジェクトを開いていない、台帳を書けない。
    #[tracing::instrument(skip(self, input))]
    pub fn revise_distribution(
        &mut self,
        id: DistributionId,
        input: &ReviseDistribution<'_>,
    ) -> Result<DistributionAnswer<DistributionSummary>> {
        let manifest = self.opened()?.dir().read_manifest()?;
        Ok(distribution::revise(
            &mut *self.writer()?,
            &manifest,
            id,
            input,
        )?)
    }

    /// 配布物を消す（SDL の `removeDistribution`、`REQ-J4D5M9`）。 書き出しの記録と ZIP は残る
    /// （`REQ-DVG4ZR`）。 最後の1つは消せない。
    ///
    /// # Errors
    ///
    /// プロジェクトを開いていない、台帳を書けない。
    #[tracing::instrument(skip(self))]
    pub fn remove_distribution(&mut self, id: DistributionId) -> Result<DistributionAnswer<()>> {
        Ok(distribution::remove(&mut *self.writer()?, id)?)
    }

    /// 配布物と版を選んで書き出す（SDL の `prepareExport` → `commitExport`、`REQ-J4D5M9`、
    /// `REQ-X1F7AX`）。
    ///
    /// `distribution` を省くと先頭の配布物。 `version` を省くと下書きの番号で、下書きが無ければ
    /// 最後の版の次。 **書き出し済みの番号を選ぶと、同じ番号で記録を1件足す**——前の ZIP は
    /// 消さない（`DEC-XA52CJ`、`REQ-DVG4ZR`）。 `method` が下位の方式なら独立した音源として出す
    /// （`REQ-Z29XFW`）。
    ///
    /// 指した配布物が無いときは何も書かない。
    ///
    /// # Errors
    ///
    /// 確認が残っている、名前が使えない、被覆が満ちていない、検証に通らない、包めない。
    // 版は本人が書いた自由文。 トレースへ載せない（`AGENTS.md` #3）。
    #[tracing::instrument(skip(self, distribution, version))]
    pub fn export_distribution(
        &mut self,
        distribution: Option<DistributionId>,
        version: Option<&str>,
        method: Option<koeru_core::project::Method>,
    ) -> Result<DistributionAnswer<packaging::Exported>> {
        let version = version.map(koeru_core::text::to_nfc);
        if version
            .as_deref()
            .is_some_and(|v| !distribution::is_version(v))
        {
            return Ok(Err(DistributionDenied::Invalid(Violation {
                field: "version",
                code: "distribution.bad_version",
            })));
        }
        let manifest = self.opened()?.dir().read_manifest()?;
        let Some(target) = distribution::target_of(
            &mut *self.writer()?,
            &manifest,
            distribution,
            version.as_deref(),
        )?
        else {
            return Ok(Err(DistributionRefusal::UnknownDistribution.into()));
        };
        let exported = match method {
            Some(m) if m != manifest.method => self.export_downgrade_to(m, &target)?,
            _ => self.export_package_to(&target)?,
        };
        Ok(Ok(exported))
    }

    /// 先頭の配布物と、その下書きの番号（`REQ-X1F7AX`）。 画面が配布物を意識しない旧い口が使う。
    pub(super) fn first_target(&mut self) -> Result<packaging::Target> {
        let manifest = self.opened()?.dir().read_manifest()?;
        distribution::target_of(&mut *self.writer()?, &manifest, None, None)?.ok_or_else(|| {
            AppError::new(
                "package.no_distribution",
                koeru_failure::Class::Corrupt,
                "配布物が1つも無い",
            )
        })
    }

    /// 書き出しの前に通す関門と、書き出しの時刻。 `export_package` と下位方式で共通。
    pub(super) fn export_gate(&mut self) -> Result<String> {
        // 原音設定の確認が残っているうちは出さない（`INV-4Q5G7H`）。
        self.ensure_otos_ready()?;
        let pre = self.preflight()?;
        if !pre.may_export() {
            return Err(super::non_nfc_names());
        }
        Ok(now_rfc3339())
    }

    pub(super) fn export_package_to(
        &mut self,
        target: &packaging::Target,
    ) -> Result<packaging::Exported> {
        let at = self.export_gate()?;
        let dir = self.opened()?.dir().clone();
        let manifest = dir.read_manifest()?;
        let rules = self.current_rules()?;
        packaging::export(&dir, &mut *self.writer()?, &rules, &manifest, &at, target)
    }

    pub(super) fn export_downgrade_to(
        &mut self,
        method: koeru_core::project::Method,
        target: &packaging::Target,
    ) -> Result<packaging::Exported> {
        let at = self.export_gate()?;
        let dir = self.opened()?.dir().clone();
        let manifest = dir.read_manifest()?;
        let rules = self.current_rules()?;
        packaging::export_downgrade(
            &dir,
            &mut *self.writer()?,
            &rules,
            &manifest,
            method,
            &at,
            target,
        )
    }
}
