//! テイクの派生物の状態（`recording.graphql` の `AnalysisState`）。

use async_graphql::{Result, SimpleObject, Union};
use koeru_failure::Class;
use koeru_runtime::ProjectReadSession;
use koeru_runtime::jobs::{JobSnapshot, JobStatus};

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

/// 仕事の記録と、台帳に残った推定の結果から決める。 推定の結果の有無は台帳が持ち、
/// 仕事の記録はアプリを開き直すと消える。
pub(super) fn state(
    services: &Services,
    session: &ProjectReadSession,
    take_id: i32,
) -> Result<AnalysisState> {
    let job: Option<JobSnapshot> = services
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
    let identity = services.projects.aligner_identity();
    // 推定し直しが落ちても、前の結果は残っている。
    if let Some(estimate) = session.take_estimate(take_id).map_err(|e| unreadable(&e))? {
        return Ok(AnalysisState::Ready(AnalysisReady {
            confidence: estimate.confidence.unwrap_or(0.0),
            stale_model: identity.as_deref() != Some(estimate.aligner.as_str()),
        }));
    }
    if let Some(job) = job
        && let JobStatus::Failed { failure, .. } = job.status
    {
        let details = Details::unrecorded(
            &Stated {
                code: failure.code,
                class: failure.class,
                message: "背後の仕事が失敗した",
            },
            failure.outcome,
            READ,
        )?;
        return Ok(AnalysisState::Failed(AnalysisFailed::new(
            details,
            JobId(job.id.to_string()),
        )));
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
    // 揃えられなかったテイクと、失敗の記録が残っていないテイク。 契約にはこれを言う枝が
    // 無いので、推定し直しの対象（`ReviewFacet.outdatedRows` と同じ扱い）として返す。
    Ok(AnalysisState::Ready(AnalysisReady {
        confidence: 0.0,
        stale_model: true,
    }))
}
