//! project と仕事の観測（`DEC-RM0QCP`）。 契約の形と、続きの位置の往復を見る。

use async_graphql::futures_util::stream::BoxStream;
use futures_executor::{BlockingStream, block_on_stream};
use koeru_failure::{Class, Failure, Outcome};
use koeru_graphql::{ExecuteRequest, OpenProjects as _, Response};
use koeru_runtime::jobs::{
    BasedOn, Completed, ComputeError, JobId, JobKind, JobSpec, JobTarget, Priority, PublishError,
    Receipt,
};
use koeru_runtime::{ProjectLease, ProjectRuntime};
use serde_json::{Map, Value, json};

use super::{Fixture, import};

const PROJECT: &str = "subscription Changes($lease: ProjectLease!, $after: EventCursor) {
  e: projectEvents(lease: $lease, after: $after) {
    __typename
    ... on ProjectChanged { cursor revision }
    ... on EventGap { resumeAfter }
    ... on Problem { code class commit }
  }
}";

const JOB: &str = "subscription Job($lease: ProjectLease!, $job: JobId!, $after: EventCursor) {
  e: jobEvents(lease: $lease, job: $job, after: $after) {
    __typename
    ... on JobUpdated { cursor job {
      id kind attempt take song
      status {
        __typename
        ... on JobQueued { since }
        ... on JobRunning { startedAt progress }
        ... on JobSucceeded { finishedAt }
        ... on JobFailed { code class commit actions message finishedAt }
        ... on JobCancelled { finishedAt computationStopped }
      }
    } }
    ... on EventGap { resumeAfter }
    ... on Problem { code class commit }
  }
}";

const QUEUE: &str = "subscription Queue($lease: ProjectLease!) {
  e: jobQueue(lease: $lease) {
    __typename
    ... on JobQueueCounts { pending running }
    ... on Problem { code }
  }
}";

pub(super) fn operations() -> Map<String, Value> {
    [
        ("project_events", PROJECT),
        ("job_events", JOB),
        ("job_queue", QUEUE),
    ]
    .into_iter()
    .map(|(name, document)| (name.to_owned(), json!(document)))
    .collect()
}

struct Watching(BlockingStream<BoxStream<'static, Response>>);

impl Watching {
    fn start(f: &Fixture, operation: &str, variables: Value) -> Self {
        Self(block_on_stream(f.executor.subscribe(ExecuteRequest {
            operation: operation.to_owned(),
            variables,
        })))
    }

    /// 次の1件。 閉じていれば `None`。
    fn next(&mut self) -> Option<Value> {
        let response = serde_json::to_value(self.0.next()?).expect("直列化できること");
        assert_eq!(response.get("errors"), None, "{response}");
        Some(response["data"]["e"].clone())
    }
}

fn changes(f: &Fixture, lease: &ProjectLease, after: &Value) -> Watching {
    let variables = json!({ "lease": lease.to_string(), "after": after });
    Watching::start(f, "project_events", variables)
}

fn revision(runtime: &ProjectRuntime) -> Value {
    let read = runtime.read(runtime.lease()).expect("読めること");
    json!(read.revision().to_string())
}

#[test]
fn 変更の通知は今の版から始まり_続きの位置から欠けずに読める() {
    let f = Fixture::new("changes");
    let runtime = f.open_project();
    let mut watching = changes(&f, runtime.lease(), &Value::Null);
    let first = watching.next().expect("今の版");
    assert_eq!(first["__typename"], "ProjectChanged");
    assert_eq!(first["revision"], revision(&runtime));

    import(&runtime, "1曲目");
    let second = watching.next().expect("書いたら届く");
    drop(watching);
    // 見ていないあいだの変化は、続きの位置から届く。
    import(&runtime, "2曲目");
    let mut resumed = changes(&f, runtime.lease(), &first["cursor"]);
    assert_eq!(resumed.next(), Some(second));
    let mut last = resumed.next().expect("続き");
    while last["revision"] != revision(&runtime) {
        last = resumed.next().expect("今の版まで届く");
    }

    // 読むだけでは何も届かない。 次に届くのは、貸与の終わり。
    runtime
        .writer(runtime.lease())
        .expect("取れること")
        .revision()
        .expect("読めること");
    runtime.close(runtime.lease()).expect("閉じられること");
    assert_eq!(
        resumed.next(),
        Some(json!({
            "__typename": "ProjectLeaseExpired", "code": "runtime.lease_expired",
            "class": "CONFLICT", "commit": "NOT_COMMITTED",
        }))
    );
    assert_eq!(resumed.next(), None);
}

#[test]
fn 開き直すと前の続きは欠けになり_取り直してから先を読める() {
    let f = Fixture::new("switch");
    let old = f.open_project();
    let seen = changes(&f, old.lease(), &Value::Null)
        .next()
        .expect("今の版");
    old.close(old.lease()).expect("閉じられること");
    let new = f.open_project();

    // 前の貸与では、もう見られない。
    let mut expired = changes(&f, old.lease(), &seen["cursor"]);
    assert_eq!(
        expired.next().expect("終わり")["__typename"],
        "ProjectLeaseExpired"
    );
    assert_eq!(expired.next(), None);

    let gap = changes(&f, new.lease(), &seen["cursor"])
        .next()
        .expect("欠け");
    assert_eq!(gap["__typename"], "EventGap", "{gap}");
    import(&new, "取り直したあとの曲");
    let mut resumed = changes(&f, new.lease(), &gap["resumeAfter"]);
    assert_eq!(
        resumed.next().expect("続き")["__typename"],
        "ProjectChanged"
    );
}

/// 一部だけ置いて落ちた受理。 分類の既定は「確定していない」。
#[derive(Debug, thiserror::Error)]
#[error("置きかけて落ちた")]
struct HalfPlaced;

impl Failure for HalfPlaced {
    fn code(&self) -> &'static str {
        "test.half_placed"
    }

    fn class(&self) -> Class {
        Class::Conflict
    }

    fn outcome(&self) -> Outcome {
        Outcome::Unknown
    }
}

fn computed(f: &Fixture, lease: ProjectLease, target: JobTarget) -> Completed<()> {
    let jobs = f.slot.jobs().expect("いつでもある");
    let spec = JobSpec::new(lease, JobKind::Analysis, Priority::PostRecording, |_| {
        Ok::<_, ComputeError>(())
    });
    jobs.submit(spec.target(target))
        .expect("受け付けること")
        .wait()
        .expect("終わる")
}

fn job(f: &Fixture, lease: &ProjectLease, job: JobId) -> Watching {
    let variables = json!({ "lease": lease.to_string(), "job": job.to_string() });
    Watching::start(f, "job_events", variables)
}

#[test]
fn 受理の途中で落ちた仕事は_確定したかを持ち主の言うとおりに伝える() {
    let f = Fixture::new("job-failed");
    let lease = *f.open_project().lease();
    let done = computed(&f, lease, JobTarget::Take(3));
    let id = done.job();
    let mut watching = job(&f, &lease, id);
    let running = watching.next().expect("今の状態");
    assert_eq!(running["job"]["status"]["__typename"], "JobRunning");
    assert_eq!(running["job"]["status"]["progress"], 1.0);

    let jobs = f.slot.jobs().expect("いつでもある");
    let failed = jobs.publish(done, &BasedOn::new(), |_| {
        Err::<((), Receipt), _>(HalfPlaced)
    });
    assert!(matches!(failed, Err(PublishError::Admit(HalfPlaced))));
    let mut last = watching.next().expect("終わった状態");
    let at = last["job"]["status"]["finishedAt"].take();
    assert!(at.is_string(), "{last}");
    assert_eq!(
        last["job"],
        json!({
            "id": id.to_string(), "kind": "ANALYSIS", "attempt": 1, "take": "3", "song": null,
            "status": {
                "__typename": "JobFailed", "code": "test.half_placed", "class": "CONFLICT",
                "commit": "UNKNOWN", "actions": ["REFRESH"],
                "message": "背後の仕事が失敗した", "finishedAt": null,
            },
        })
    );
    assert_eq!(watching.next(), None);
}

#[test]
fn 無い仕事と読めない識別子は_指したものが無いと答える() {
    let f = Fixture::new("job-missing");
    let lease = f.open_project().lease().to_string();
    for id in ["5f0c9a52-7b0e-4d0a-9f0e-2d6a5b1c3e4f", "識別子ではない"] {
        let mut watching = Watching::start(&f, "job_events", json!({ "lease": lease, "job": id }));
        assert_eq!(
            watching.next(),
            Some(json!({
                "__typename": "ReferenceNotFound", "code": "jobs.unknown_job",
                "class": "CONFLICT", "commit": "NOT_COMMITTED",
            }))
        );
        assert_eq!(watching.next(), None);
    }
}

#[test]
fn 待ちの数は今の数から始まり_貸与の終わりを1件流して閉じる() {
    let f = Fixture::new("queue");
    let lease = *f.open_project().lease();
    let variables = json!({ "lease": lease.to_string() });
    let mut watching = Watching::start(&f, "job_queue", variables.clone());
    let none = json!({ "__typename": "JobQueueCounts", "pending": 0, "running": 0 });
    assert_eq!(watching.next(), Some(none));
    f.slot.jobs().expect("いつでもある").cancel_lease(&lease);
    let expired = json!({ "__typename": "ProjectLeaseExpired", "code": "runtime.lease_expired" });
    assert_eq!(watching.next(), Some(expired.clone()));
    assert_eq!(watching.next(), None);

    // 開いていない貸与も同じ答え。
    *f.slot.0.lock().expect("毒されていないこと") = None;
    let mut late = Watching::start(&f, "job_queue", variables);
    assert_eq!(late.next(), Some(expired));
    assert_eq!(late.next(), None);
}
