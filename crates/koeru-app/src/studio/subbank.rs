//! サブバンクの枠（`DEC-SN979J`）。 規則は [`koeru_runtime::subbank`] にある。
//!
//! ここが持つのは、開いているプロジェクトの台帳を渡すことと、収録の状態が要る2つ——録っている
//! 途中には当てないことと、消したあとに確認キューを読み直すこと。
//!
//! 断る理由は値で返す（`DEC-F4THVT`）。 [`AppError`](crate::error::AppError) になるのは台帳や
//! ファイルを扱えないときだけ。
//!
//! `host_` で始まるものが GraphQL の入口で、版と確定の状態まで返す。 ほかは版を比べずに
//! 同じものを呼ぶ入口で、試験と適合性の検査が使う。

use koeru_core::db::subbank::SubbankRefusal;
use koeru_failure::Outcome;
use koeru_model::id::SubbankId;
use koeru_runtime::host::{self, Based};
use koeru_runtime::recording;
pub use koeru_runtime::recording::SubbankSummary;
use koeru_runtime::subbank::{self, Hosted};
pub use koeru_runtime::subbank::{
    AddSubbank, ReviseSubbank, SubbankAnswer, SubbankDenied, SubbankRemoval, Violation,
};

use super::Studio;
use crate::error::Result;
use crate::graphql_host::failure;

/// 版を比べずに当てた答え。
fn answer<T>(hosted: Hosted<Based<SubbankAnswer<T>>>) -> Result<SubbankAnswer<T>> {
    match hosted?.value {
        Based::Ran(answer) => Ok(answer),
        Based::Stale { .. } => unreachable!("版を添えていない"),
    }
}

impl Studio {
    /// 枠を並びの順で（SDL の `RecordingFacet.subbanks`）。
    ///
    /// # Errors
    ///
    /// プロジェクトを開いていない、台帳を読めない。
    #[tracing::instrument(skip(self))]
    pub fn subbanks(&mut self) -> Result<Vec<SubbankSummary>> {
        let project = self.current_preset()?;
        Ok(recording::subbanks(&mut *self.writer()?, project)?)
    }

    /// 枠を足す（SDL の `addSubbank`、`REQ-TWR4K4`）。 足した枠は未収録から始まる。
    ///
    /// # Errors
    ///
    /// プロジェクトを開いていない、録音リストを作れない、台帳かディレクトリを書けない。
    #[tracing::instrument(skip(self, input), fields(tone = input.tone))]
    pub fn add_subbank(&mut self, input: &AddSubbank<'_>) -> Result<SubbankAnswer<SubbankSummary>> {
        Ok(self.host_add_subbank(input)?.value)
    }

    pub(crate) fn host_add_subbank(
        &mut self,
        input: &AddSubbank<'_>,
    ) -> Hosted<SubbankAnswer<SubbankSummary>> {
        let open = self.opened().map_err(failure)?;
        let mut ledger = open.writer().map_err(failure)?;
        host::write(&mut ledger, |ledger| {
            subbank::add(ledger, open.dir(), &open.rules, input)
        })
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
        answer(self.host_revise_subbank(None, id, input))
    }

    pub(crate) fn host_revise_subbank(
        &mut self,
        base: Option<&str>,
        id: SubbankId,
        input: &ReviseSubbank<'_>,
    ) -> Hosted<Based<SubbankAnswer<SubbankSummary>>> {
        let recording = self.recording.is_some();
        let open = self.opened().map_err(failure)?;
        let mut ledger = open.writer().map_err(failure)?;
        host::write_based(&mut ledger, base, |ledger| {
            let revision = match subbank::check_revision(input) {
                Ok(r) => r,
                Err(d) => return Ok(Err(d)),
            };
            if revision.moves_takes() && recording {
                return Ok(Err(SubbankRefusal::Recording.into()));
            }
            subbank::revise(ledger, open.dir(), &open.rules, id, &revision)
        })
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
        answer(self.host_reorder_subbanks(None, order))
    }

    pub(crate) fn host_reorder_subbanks(
        &mut self,
        base: Option<&str>,
        order: &[SubbankId],
    ) -> Hosted<Based<SubbankAnswer<Vec<SubbankSummary>>>> {
        let open = self.opened().map_err(failure)?;
        let mut ledger = open.writer().map_err(failure)?;
        host::write_based(&mut ledger, base, |ledger| {
            subbank::reorder(ledger, open.dir(), order)
        })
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
        answer(self.host_set_subbank_tone_range(None, id, range))
    }

    pub(crate) fn host_set_subbank_tone_range(
        &mut self,
        base: Option<&str>,
        id: SubbankId,
        range: Option<(i32, i32)>,
    ) -> Hosted<Based<SubbankAnswer<Vec<SubbankSummary>>>> {
        let open = self.opened().map_err(failure)?;
        let mut ledger = open.writer().map_err(failure)?;
        host::write_based(&mut ledger, base, |ledger| {
            subbank::set_tone_range(ledger, open.dir(), id, range)
        })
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
        answer(self.host_remove_subbank(None, id, acknowledged_takes))
    }

    pub(crate) fn host_remove_subbank(
        &mut self,
        base: Option<&str>,
        id: SubbankId,
        acknowledged_takes: usize,
    ) -> Hosted<Based<SubbankAnswer<SubbankRemoval>>> {
        let recording = self.recording.is_some();
        let open = self.opened().map_err(failure)?;
        let mut ledger = open.writer().map_err(failure)?;
        let removed = host::write_based(&mut ledger, base, |ledger| {
            if recording {
                return Ok(Err(SubbankRefusal::Recording.into()));
            }
            subbank::remove(ledger, open.dir(), id, acknowledged_takes)
        })?;
        drop(ledger);
        if let Based::Ran(Ok(files)) = &removed.value {
            subbank::delete_files(open.dir(), files);
            // 枠はもう消えている。
            self.refresh_review().map_err(|e| {
                failure(e.with_outcome(Outcome::Committed)).at(Some(removed.revision.clone()))
            })?;
        }
        Ok(removed.map(|based| based.map(|answer| answer.map(|r| r.removal))))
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
