//! 録音の意図の、GraphQL の入口（[`crate::graphql_recording`]）。 録り方は [`super::recording`] と
//! 同じものを呼び、版と確定の状態を添えて返す。

use koeru_core::db::{CaptureIntent, LedgerError, OperationId, Revision};
use koeru_core::guide::GuideTempo;
use koeru_failure::Outcome;
use koeru_runtime::audio::InputLeaseEnded;
use koeru_runtime::host::{self, Applied, Based, HostFailure, UNKNOWN_REVISION};
use koeru_runtime::recording::{FinishAnswer, FinishRequest, StartRequest, unknown_capture};
use koeru_runtime::subbank::unknown_subbank;
use koeru_runtime::time::now_rfc3339;

use super::export::new_export_generation;
use super::{Finish, Studio, guide_tempo_while_recording};
use crate::error::AppError;
use crate::graphql_host::failure;

impl Studio {
    /// 録り始める（SDL の `startTake`）。
    pub(crate) fn host_start_take(
        &mut self,
        request: &StartRequest,
    ) -> Result<CaptureIntent, HostFailure> {
        // 選び直したあとに届いた古い要求で、別のマイクから録らない。
        if self.input_id() != Some(request.input) {
            return Err(HostFailure::of(InputLeaseEnded, Outcome::NotCommitted));
        }
        // ここまでの失敗では録っていない。 台帳やファイルの失敗は、放っておくと「確定したか
        // 分からない」と名乗る。 画面はそれを見て `activeCapture` を読み、閉じ損ねた予定が
        // 残っていると、録っていないのに録音中と出す。
        let not_started = |e: AppError| failure(e.with_outcome(Outcome::NotCommitted));
        match (&request.row, request.subbank) {
            (Some(row), _) => self.start_take_for(row),
            (None, Some(id)) => {
                let cells = self.subbanks().map_err(not_started)?;
                if !cells.iter().any(|s| s.id == id) {
                    return Err(unknown_subbank());
                }
                self.start_take_in(Some(id))
            }
            (None, None) => self.start_take(),
        }
        .map_err(not_started)?;
        // 始まっている。 ここから落ちても、録っていることは `activeCapture` から分かる。
        let committed = |e: AppError| failure(e.with_outcome(Outcome::Committed));
        let capture = self
            .recording
            .as_ref()
            .map(|r| r.capture.clone())
            .ok_or_else(unknown_capture)?;
        self.writer()
            .map_err(committed)?
            .intent(&capture)
            .map_err(|e| committed(e.into()))?
            .ok_or_else(unknown_capture)
    }

    /// 録り終える（SDL の `finishTake`）。 `revision` は、解析まで済んだあとの版。
    pub(crate) fn host_finish_take(
        &mut self,
        operation: &OperationId,
        request: &FinishRequest,
    ) -> Result<Applied<FinishAnswer>, HostFailure> {
        let finished = self.finish_requested(operation, request);
        let revision = self.ledger_revision();
        let finished = match finished {
            Ok(finished) => finished,
            Err(e) => return Err(failure(e).at(revision.ok().map(|r| r.to_string()))),
        };
        let answer = match finished {
            Finish::Committed { result, receipt } => {
                // 応答は解析の失敗を運ばない（SDL の `TakeCommitted`）ので、ここで記録する。
                if let Some(followup) = &result.followup {
                    followup.record("recording.finish_take");
                }
                FinishAnswer::Committed {
                    take: receipt.take_id,
                    replayed: false,
                }
            }
            Finish::Answered(answer) => answer.into(),
            Finish::RecoveryRequired => FinishAnswer::RecoveryRequired,
        };
        finished_at(answer, revision)
    }

    /// 採用を切り替える（SDL の `adoptTake`）。
    pub(crate) fn host_adopt_take(
        &mut self,
        base: Option<&str>,
        row_id: &str,
        take_id: i32,
    ) -> Result<Applied<Based<()>>, HostFailure> {
        let adopted = {
            let open = self.opened().map_err(failure)?;
            let mut ledger = open.writer().map_err(failure)?;
            host::commit_based(&mut ledger, base, |ledger| {
                ledger.adopt_take(row_id, take_id)?;
                new_export_generation(ledger)
            })?
        };
        if matches!(adopted.value, Based::Ran(())) {
            self.follow_adoption().map_err(|e| {
                failure(e.with_outcome(Outcome::Committed)).at(Some(adopted.revision.clone()))
            })?;
        }
        Ok(adopted)
    }

    /// ガイドのテンポを変える（SDL の `setGuideTempo`）。
    pub(crate) fn host_set_guide_tempo(
        &mut self,
        tempo: GuideTempo,
    ) -> Result<Applied<()>, HostFailure> {
        if self.recording.is_some() {
            let revision = self.ledger_revision().ok().map(|r| r.to_string());
            return Err(failure(guide_tempo_while_recording()).at(revision));
        }
        let open = self.opened_mut().map_err(failure)?;
        let session = (open.session_id != 0).then_some(open.session_id);
        let mut started = None;
        let applied = {
            let mut ledger = open.writer().map_err(failure)?;
            host::commit(&mut ledger, |ledger| {
                started = ledger.set_guide_tempo(tempo, session, &now_rfc3339())?;
                Ok::<_, LedgerError>(())
            })?
        };
        if let Some(started) = started {
            open.session_id = started;
        }
        Ok(applied)
    }
}

/// 録り終えた答えに、そのときの版を添える。
///
/// 確定したのに版だけ読めなければ、版が分からないと添えてテイクを返す。 失敗にすると、
/// 保存できたのに録れなかったと出る。 送り直しても、控えた同じ失敗が返る。
fn finished_at(
    answer: FinishAnswer,
    revision: crate::error::Result<Revision>,
) -> Result<Applied<FinishAnswer>, HostFailure> {
    let revision = match revision {
        Ok(revision) => revision.to_string(),
        Err(e) if matches!(answer, FinishAnswer::Committed { .. }) => {
            e.with_outcome(Outcome::Committed)
                .record("recording.finish_take");
            UNKNOWN_REVISION.to_owned()
        }
        Err(e) => return Err(failure(e.with_outcome(Outcome::NotCommitted))),
    };
    Ok(answer.at(revision))
}

#[cfg(test)]
mod tests {
    use koeru_failure::Class;

    use super::*;

    #[test]
    fn 確定したテイクは_版を読めなくても返し_確定していなければ失敗にする() {
        let unreadable = || {
            Err(AppError::new(
                "ledger.unreadable",
                Class::Storage,
                "読めない",
            ))
        };
        let take = FinishAnswer::Committed {
            take: 7,
            replayed: false,
        };
        let saved = finished_at(take, unreadable()).expect("テイクを返すこと");
        assert!(matches!(
            saved.value,
            FinishAnswer::Committed { take: 7, .. }
        ));
        assert!(saved.committed);
        assert_eq!(saved.revision, UNKNOWN_REVISION);

        let refused = finished_at(FinishAnswer::RecoveryRequired, unreadable());
        let e = refused.expect_err("失敗にすること");
        assert_eq!(e.outcome, Outcome::NotCommitted);
    }
}
