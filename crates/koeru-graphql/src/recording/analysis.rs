//! テイクの派生物の状態（`recording.graphql` の `AnalysisState`）。

use async_graphql::{Result, SimpleObject, Union};
use koeru_failure::{Class, Outcome};
use koeru_runtime::jobs::{JobError, JobFailure, JobSnapshot, JobStatus};
use koeru_runtime::recording::TakeEstimate;
use koeru_runtime::{ProjectReadSession, RuntimeError};

use super::{READ, unreadable};
use crate::Services;
use crate::problem::{AnalysisFailed, AnalysisUnavailable, Details, Stated};
use crate::scalars::JobId;

#[derive(Union, Debug)]
pub(crate) enum AnalysisState {
    Ready(AnalysisReady),
    Pending(AnalysisPending),
    Failed(AnalysisFailed),
    Unavailable(AnalysisUnavailable),
    Absent(AnalysisAbsent),
}

#[derive(SimpleObject, Debug)]
pub(crate) struct AnalysisReady {
    /// 境界の確信度。
    confidence: f64,
    /// 推定したあとでモデルが変わった（`REQ-75FAYQ`）。
    stale_model: bool,
}

#[derive(SimpleObject, Debug)]
pub(crate) struct AnalysisPending {
    job: JobId,
}

/// 推定の結果が残っていない。 失敗とは言えないか、言える記録がもう無い。
#[derive(SimpleObject, Debug)]
pub(crate) struct AnalysisAbsent {
    last_job: Option<JobId>,
}

/// 仕事の記録と、台帳に残った推定の結果から決める。 推定の結果の有無は台帳が持ち、
/// 仕事の記録はアプリを開き直すと消える。
pub(super) fn state(
    services: &Services,
    session: &ProjectReadSession,
    take_id: i32,
) -> Result<AnalysisState> {
    let job = services
        .projects
        .jobs()
        .and_then(|jobs| jobs.latest_analysis(session.lease(), take_id));
    if let Some(job) = &job
        && matches!(
            job.status,
            JobStatus::Queued { .. } | JobStatus::Running { .. }
        )
    {
        return Ok(AnalysisState::Pending(AnalysisPending {
            job: JobId(job.id.to_string()),
        }));
    }
    let estimate = session.take_estimate(take_id).map_err(|e| unreadable(&e))?;
    // この読みが版を固定したあとに公開された結果は、ここから見えない。 無いと答えると、
    // 終わった状態に見えて読み直されない。
    if let Some(job) = &job
        && matches!(job.status, JobStatus::Succeeded { .. })
        && published_later(services, session, take_id, estimate.as_ref())?
    {
        return Ok(AnalysisState::Pending(AnalysisPending {
            job: JobId(job.id.to_string()),
        }));
    }
    if let Some(job) = &job
        && let Some(failure) = failure_of(job)
        // 何も置かずに終わった推定し直しは、前の結果を変えていない。 置きはじめてから
        // 落ちたものは、残った値が揃っていると言えない。
        && (estimate.is_none()
            || !matches!(
                failure.outcome,
                Outcome::NotStarted | Outcome::NotCommitted
            ))
    {
        return Ok(AnalysisState::Failed(AnalysisFailed::new(
            Details::of_job(&failure),
            JobId(job.id.to_string()),
        )));
    }
    let identity = services.projects.aligner_identity();
    if let Some(estimate) = estimate {
        return Ok(AnalysisState::Ready(AnalysisReady {
            confidence: estimate.confidence,
            // 札の無い古い推定も、今のモデルのものとは言えない（`ReviewFacet.outdatedRows` と同じ）。
            stale_model: identity.is_none() || identity.as_deref() != estimate.aligner.as_deref(),
        }));
    }
    if identity.is_none() {
        let details = Details::unrecorded(
            &Stated {
                code: "analysis.engine_unavailable",
                class: Class::Unsupported,
                message: "この環境には解析のエンジンが無い",
            },
            Class::Unsupported.outcome(),
            READ,
        )?;
        return Ok(AnalysisState::Unavailable(AnalysisUnavailable::new(
            details,
        )));
    }
    Ok(AnalysisState::Absent(AnalysisAbsent {
        last_job: job.map(|job| JobId(job.id.to_string())),
    }))
}

/// 今の台帳の推定の結果が、この読みのものと違うか。 貸与が終わっていれば、比べる相手が無い。
fn published_later(
    services: &Services,
    session: &ProjectReadSession,
    take_id: i32,
    seen: Option<&TakeEstimate>,
) -> Result<bool> {
    let now = services
        .opened(session.lease())
        .and_then(|runtime| runtime.read(session.lease()))
        .and_then(|now| now.take_estimate(take_id));
    match now {
        Ok(now) => Ok(now.as_ref() != seen),
        Err(RuntimeError::LeaseExpired) => Ok(false),
        Err(e) => Err(unreadable(&e).into()),
    }
}

/// 結果を公開せずに終わった理由。 取り消しは、待っている側へ返るのと同じ失敗で言う。
fn failure_of(job: &JobSnapshot) -> Option<JobFailure> {
    match &job.status {
        JobStatus::Failed { failure, .. } => Some(failure.clone()),
        JobStatus::Cancelled { .. } => Some(JobError::Cancelled.as_failure()),
        _ => None,
    }
}
