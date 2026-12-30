//! サブバンクの枠（`DEC-SN979J`）。 規則は [`koeru_runtime::subbank`] にある。
//!
//! ここが持つのは、開いているプロジェクトの台帳を渡すことと、収録の状態が要る2つ——録っている
//! 途中には当てないことと、消したあとに確認キューを読み直すこと。
//!
//! 断る理由は値で返す（`DEC-F4THVT`）。 [`AppError`](crate::error::AppError) になるのは台帳や
//! ファイルを扱えないときだけ。

use koeru_core::db::subbank::SubbankRefusal;
use koeru_model::id::SubbankId;
use koeru_runtime::subbank;
pub use koeru_runtime::subbank::{
    AddSubbank, ReviseSubbank, SubbankAnswer, SubbankDenied, SubbankRemoval, SubbankSummary,
    Violation,
};

use super::Studio;
use crate::error::Result;

impl Studio {
    /// 枠を並びの順で（SDL の `RecordingFacet.subbanks`）。
    ///
    /// # Errors
    ///
    /// プロジェクトを開いていない、台帳を読めない。
    #[tracing::instrument(skip(self))]
    pub fn subbanks(&mut self) -> Result<Vec<SubbankSummary>> {
        let manifest = self.opened()?.dir().read_manifest()?;
        Ok(subbank::list(&mut *self.writer()?, &manifest)?)
    }

    /// 枠を足す（SDL の `addSubbank`、`REQ-TWR4K4`）。 足した枠は未収録から始まる。
    ///
    /// # Errors
    ///
    /// プロジェクトを開いていない、録音リストを作れない、台帳かディレクトリを書けない。
    #[tracing::instrument(skip(self, input), fields(tone = input.tone))]
    pub fn add_subbank(&mut self, input: &AddSubbank<'_>) -> Result<SubbankAnswer<SubbankSummary>> {
        let open = self.opened()?;
        let mut ledger = open.writer()?;
        Ok(subbank::add(&mut ledger, open.dir(), &open.rules, input)?)
    }

    /// 枠の声色・収録音階・方式プリセットを付け替える（SDL の `reviseSubbank`、`REQ-8HS7D5`）。
    ///
    /// 録っている途中は、収録音階と方式プリセットを変えない。 録っている行の音高が
    /// 確定の前に変わると、テイクが置かれる場所と行の音高が食い違う。
    ///
    /// # Errors
    ///
    /// プロジェクトを開いていない、録音リストを作れない、台帳かディレクトリを書けない。
    #[tracing::instrument(skip(self, input))]
    pub fn revise_subbank(
        &mut self,
        id: SubbankId,
        input: &ReviseSubbank<'_>,
    ) -> Result<SubbankAnswer<SubbankSummary>> {
        let revision = match subbank::check_revision(input) {
            Ok(r) => r,
            Err(d) => return Ok(Err(d)),
        };
        if revision.moves_takes() && self.recording.is_some() {
            return Ok(Err(SubbankRefusal::Recording.into()));
        }
        let open = self.opened()?;
        let mut ledger = open.writer()?;
        Ok(subbank::revise(
            &mut ledger,
            open.dir(),
            &open.rules,
            id,
            &revision,
        )?)
    }

    /// 枠を並べ替える（SDL の `reorderSubbanks`）。 `order` はすべての枠を1回ずつ。
    ///
    /// # Errors
    ///
    /// プロジェクトを開いていない、台帳を書けない。
    #[tracing::instrument(skip(self, order), fields(subbanks = order.len()))]
    pub fn reorder_subbanks(
        &mut self,
        order: &[SubbankId],
    ) -> Result<SubbankAnswer<Vec<SubbankSummary>>> {
        let open = self.opened()?;
        let mut ledger = open.writer()?;
        Ok(subbank::reorder(&mut ledger, open.dir(), order)?)
    }

    /// 枠の担当音域を直す（SDL の `setSubbankToneRange`、`REQ-9TS7B7`）。 `None` で既定へ戻す。
    ///
    /// # Errors
    ///
    /// プロジェクトを開いていない、台帳を書けない。
    #[tracing::instrument(skip(self, range))]
    pub fn set_subbank_tone_range(
        &mut self,
        id: SubbankId,
        range: Option<(i32, i32)>,
    ) -> Result<SubbankAnswer<Vec<SubbankSummary>>> {
        let open = self.opened()?;
        let mut ledger = open.writer()?;
        Ok(subbank::set_tone_range(&mut ledger, open.dir(), id, range)?)
    }

    /// 枠を消す（SDL の `removeSubbank`、`REQ-H6WX9Q`）。 録っている途中は消さない。
    ///
    /// # Errors
    ///
    /// プロジェクトを開いていない、台帳を書けない。
    #[tracing::instrument(skip(self, acknowledged_takes))]
    pub fn remove_subbank(
        &mut self,
        id: SubbankId,
        acknowledged_takes: usize,
    ) -> Result<SubbankAnswer<SubbankRemoval>> {
        if self.recording.is_some() {
            return Ok(Err(SubbankRefusal::Recording.into()));
        }
        let answer = subbank::remove(&mut *self.writer()?, id, acknowledged_takes)?;
        let removed = match answer {
            Ok(r) => r,
            Err(d) => return Ok(Err(d)),
        };
        subbank::delete_files(self.opened()?.dir(), &removed);
        self.refresh_review()?;
        Ok(Ok(removed.removal))
    }

    /// 台帳の版（SDL の `Revision`）。 版を読み直させる断り（`RevisionConflict`）に載せる。
    ///
    /// # Errors
    ///
    /// プロジェクトを開いていない、台帳を読めない。
    pub fn ledger_revision(&mut self) -> Result<koeru_core::db::Revision> {
        Ok(self.writer()?.revision()?)
    }
}
