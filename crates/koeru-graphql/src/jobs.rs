//! 背後の仕事の観測（`jobs.graphql`）。
//!
//! 観測をやめても仕事は止まらない（`DEC-RM0QCP`）。 止めるのは別の意図。

use std::sync::Arc;

use async_graphql::futures_util::stream::{self, Stream, StreamExt as _};
use async_graphql::{Context, Enum, Object, Result, SimpleObject, Subscription, Union};
use koeru_failure::Outcome;
use koeru_runtime::ProjectLease as Lease;
use koeru_runtime::feed::Seen;
use koeru_runtime::jobs::{self as port, JobCounts, JobError, JobRuntime, JobSnapshot, JobTarget};

use crate::Services;
use crate::intent::lease_expired;
use crate::problem::{
    Details, JobFailed, ProjectLeaseExpired, ReferenceNotFound, Stated, Unexpected,
};
use crate::scalars::{DateTime, EventCursor, JobId, ProjectLease, SongId, TakeId};
use crate::shared::{EventGap, int};

/// 貸与の背後の仕事の今。 `jobEvents` の `EventGap` のあとに読み直す先。
#[derive(Debug)]
pub(crate) struct JobQueue {
    jobs: Option<Arc<JobRuntime>>,
    lease: Lease,
}

impl JobQueue {
    pub(crate) fn of(jobs: Option<Arc<JobRuntime>>, lease: Lease) -> Self {
        Self { jobs, lease }
    }

    /// `jobQueue` が流すものと同じ数え方。
    fn counts(&self) -> JobCounts {
        self.jobs
            .as_ref()
            .map_or_else(JobCounts::default, |jobs| jobs.counts_of(&self.lease))
    }
}

#[Object]
impl JobQueue {
    /// 待っている仕事（`REQ-JB00FB`）。
    async fn pending(&self) -> i32 {
        int(self.counts().pending)
    }

    async fn running(&self) -> i32 {
        int(self.counts().running)
    }

    async fn active(&self) -> Vec<BackgroundJob> {
        self.jobs.as_ref().map_or_else(Vec::new, |jobs| {
            jobs.active(&self.lease)
                .into_iter()
                .map(BackgroundJob)
                .collect()
        })
    }

    /// 保持の期間を過ぎていれば null。
    async fn job(&self, id: JobId) -> Option<BackgroundJob> {
        let job = self.jobs.as_ref()?.job(id.0.parse().ok()?)?;
        // ほかの貸与の仕事は、この project には無い。
        (job.lease == self.lease).then_some(BackgroundJob(job))
    }
}

#[derive(Enum, Clone, Copy, Debug, PartialEq, Eq)]
enum JobKind {
    Analysis,
    PreviewRender,
    Chart,
}

#[derive(Debug)]
struct BackgroundJob(JobSnapshot);

#[Object]
impl BackgroundJob {
    async fn id(&self) -> JobId {
        JobId(self.0.id.to_string())
    }

    async fn kind(&self) -> JobKind {
        match self.0.kind {
            port::JobKind::Analysis => JobKind::Analysis,
            port::JobKind::PreviewRender => JobKind::PreviewRender,
            port::JobKind::Chart => JobKind::Chart,
        }
    }

    async fn attempt(&self) -> i32 {
        int(self.0.attempt.get())
    }

    async fn status(&self) -> Result<JobStatus, Unexpected> {
        Ok(match &self.0.status {
            port::JobStatus::Queued { since } => JobStatus::Queued(JobQueued {
                since: DateTime(since.clone()),
            }),
            port::JobStatus::Running {
                started_at,
                progress,
            } => JobStatus::Running(JobRunning {
                started_at: DateTime(started_at.clone()),
                progress: progress.map(f64::from),
            }),
            port::JobStatus::Succeeded { finished_at, .. } => JobStatus::Succeeded(JobSucceeded {
                finished_at: DateTime(finished_at.clone()),
            }),
            port::JobStatus::Failed {
                finished_at,
                failure,
            } => JobStatus::Failed(JobFailed::new(
                // 失敗は仕事の持ち主が記録してある。 見ている数だけ記録しない。
                Details::unrecorded(
                    &Stated {
                        code: failure.code,
                        class: failure.class,
                        message: "背後の仕事が失敗した",
                    },
                    failure.outcome,
                    "jobs.status",
                )?,
                DateTime(finished_at.clone()),
            )),
            port::JobStatus::Cancelled {
                finished_at,
                computation_stopped,
            } => JobStatus::Cancelled(JobCancelled {
                finished_at: DateTime(finished_at.clone()),
                computation_stopped: *computation_stopped,
            }),
        })
    }

    async fn take(&self) -> Option<TakeId> {
        match &self.0.target {
            Some(JobTarget::Take(id)) => Some(TakeId(id.to_string())),
            _ => None,
        }
    }

    async fn song(&self) -> Option<SongId> {
        match &self.0.target {
            Some(JobTarget::Song(id)) => Some(SongId(id.clone())),
            _ => None,
        }
    }
}

#[derive(Union, Debug)]
enum JobStatus {
    Queued(JobQueued),
    Running(JobRunning),
    Succeeded(JobSucceeded),
    Failed(JobFailed),
    Cancelled(JobCancelled),
}

#[derive(SimpleObject, Debug)]
struct JobQueued {
    since: DateTime,
}

#[derive(SimpleObject, Debug)]
struct JobRunning {
    started_at: DateTime,
    progress: Option<f64>,
}

#[derive(SimpleObject, Debug)]
struct JobSucceeded {
    finished_at: DateTime,
}

#[derive(SimpleObject, Debug)]
struct JobCancelled {
    finished_at: DateTime,
    computation_stopped: bool,
}

#[derive(Union, Debug)]
enum JobEvent {
    JobUpdated(JobUpdated),
    EventGap(EventGap),
    ProjectLeaseExpired(ProjectLeaseExpired),
    ReferenceNotFound(ReferenceNotFound),
}

#[derive(SimpleObject, Debug)]
struct JobUpdated {
    cursor: EventCursor,
    job: BackgroundJob,
}

#[derive(Union, Debug)]
enum JobQueueEvent {
    JobQueueCounts(JobQueueCounts),
    ProjectLeaseExpired(ProjectLeaseExpired),
}

#[derive(SimpleObject, Debug)]
struct JobQueueCounts {
    pending: i32,
    running: i32,
}

#[derive(Debug, Default)]
pub(crate) struct JobSubscription;

#[Subscription]
impl JobSubscription {
    /// 終わった状態か、終わりの理由を1件流して閉じる。
    async fn job_events(
        &self,
        ctx: &Context<'_>,
        lease: ProjectLease,
        job: JobId,
        after: Option<EventCursor>,
    ) -> Result<impl Stream<Item = Result<JobEvent, Unexpected>> + use<>> {
        const PHASE: &str = "jobs.events";
        let seen = match (ctx.data::<Services>()?.jobs(&lease.0), job.0.parse()) {
            (Some((jobs, lease)), Ok(job)) => {
                jobs.watch_job(&lease, job, after.as_ref().map(|c| c.0.as_str()))
            }
            (None, _) => stream::iter([Seen::LeaseClosed]).boxed(),
            // 読めない識別子は、無い仕事と同じ。
            (_, Err(_)) => stream::iter([Seen::Gone]).boxed(),
        };
        Ok(seen.map(|seen| {
            Ok(match seen {
                Seen::Event { cursor, value } => JobEvent::JobUpdated(JobUpdated {
                    cursor: cursor.into(),
                    job: BackgroundJob(value),
                }),
                Seen::Gap { resume_after } => JobEvent::EventGap(resume_after.into()),
                Seen::LeaseClosed => JobEvent::ProjectLeaseExpired(lease_expired(PHASE)?),
                Seen::Gone => JobEvent::ReferenceNotFound(ReferenceNotFound::new(
                    Details::expected(&JobError::UnknownJob, Outcome::NotCommitted, PHASE)?,
                )),
            })
        }))
    }

    /// 貸与が終わったら、それを1件流して閉じる。
    async fn job_queue(
        &self,
        ctx: &Context<'_>,
        lease: ProjectLease,
    ) -> Result<impl Stream<Item = Result<JobQueueEvent, Unexpected>> + use<>> {
        let counts = match ctx.data::<Services>()?.jobs(&lease.0) {
            Some((jobs, lease)) => jobs.watch_queue(&lease),
            None => stream::empty().boxed(),
        };
        let end = stream::once(async {
            Ok(JobQueueEvent::ProjectLeaseExpired(lease_expired(
                "jobs.queue",
            )?))
        });
        Ok(counts
            .map(|c| {
                Ok(JobQueueEvent::JobQueueCounts(JobQueueCounts {
                    pending: int(c.pending),
                    running: int(c.running),
                }))
            })
            .chain(end))
    }
}
