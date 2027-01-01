//! 背後の仕事の観測（`jobs.graphql`）。
//!
//! 観測をやめても仕事は止まらない（`DEC-RM0QCP`）。 止めるのは別の意図。

use async_graphql::futures_util::stream::{self, Stream, StreamExt as _};
use async_graphql::{Context, Enum, Result, SimpleObject, Subscription, Union};
use koeru_failure::{Class, Failure, Outcome};
use koeru_runtime::feed::Seen;
use koeru_runtime::jobs::{self as port, JobError, JobFailure, JobSnapshot, JobTarget};

use crate::Services;
use crate::intent::lease_expired;
use crate::problem::{Details, JobFailed, ProjectLeaseExpired, ReferenceNotFound, Unexpected};
use crate::scalars::{DateTime, EventCursor, JobId, ProjectLease, SongId, TakeId};
use crate::shared::{EventGap, int};

#[derive(Enum, Clone, Copy, Debug, PartialEq, Eq)]
enum JobKind {
    Analysis,
    PreviewRender,
    Chart,
}

/// 仕事の失敗。 仕事の持ち主が記録してあるので、見ている数だけ記録しない。
#[derive(Debug, thiserror::Error)]
#[error("背後の仕事が失敗した")]
struct Left(JobFailure);

impl Failure for Left {
    fn code(&self) -> &'static str {
        self.0.code
    }

    fn class(&self) -> Class {
        self.0.class
    }

    fn recorded(&self) -> bool {
        true
    }
}

#[derive(SimpleObject, Debug)]
struct BackgroundJob {
    id: JobId,
    kind: JobKind,
    attempt: i32,
    status: JobStatus,
    take: Option<TakeId>,
    song: Option<SongId>,
}

/// 欄を引かれる前に組み終える。 `status` の resolver で落とすと、async-graphql は null に
/// できない欄を黙って抜き、契約に無い形の `data` が届く。
impl TryFrom<JobSnapshot> for BackgroundJob {
    type Error = Unexpected;

    fn try_from(job: JobSnapshot) -> Result<Self, Unexpected> {
        let (take, song) = match job.target {
            Some(JobTarget::Take(id)) => (Some(TakeId(id.to_string())), None),
            Some(JobTarget::Song(id)) => (None, Some(SongId(id))),
            None => (None, None),
        };
        Ok(Self {
            id: JobId(job.id.to_string()),
            kind: match job.kind {
                port::JobKind::Analysis => JobKind::Analysis,
                port::JobKind::PreviewRender => JobKind::PreviewRender,
                port::JobKind::Chart => JobKind::Chart,
            },
            attempt: int(job.attempt.get()),
            status: job.status.try_into()?,
            take,
            song,
        })
    }
}

impl TryFrom<port::JobStatus> for JobStatus {
    type Error = Unexpected;

    fn try_from(status: port::JobStatus) -> Result<Self, Unexpected> {
        Ok(match status {
            port::JobStatus::Queued { since } => Self::Queued(JobQueued {
                since: DateTime(since),
            }),
            port::JobStatus::Running {
                started_at,
                progress,
            } => Self::Running(JobRunning {
                started_at: DateTime(started_at),
                progress: progress.map(f64::from),
            }),
            port::JobStatus::Succeeded { finished_at, .. } => Self::Succeeded(JobSucceeded {
                finished_at: DateTime(finished_at),
            }),
            port::JobStatus::Failed {
                finished_at,
                failure,
            } => Self::Failed(JobFailed::new(
                Details::unrecorded(&Left(failure), failure.outcome, "jobs.status")?,
                DateTime(finished_at),
            )),
            port::JobStatus::Cancelled {
                finished_at,
                computation_stopped,
            } => Self::Cancelled(JobCancelled {
                finished_at: DateTime(finished_at),
                computation_stopped,
            }),
        })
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
                    job: value.try_into()?,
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
