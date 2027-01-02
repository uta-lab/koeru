//! テイクの原音設定と派生物の状態、背後の仕事の読み（`recording.graphql`、`jobs.graphql`）。

use std::sync::{Arc, mpsc};
use std::time::Duration;

use koeru_core::db::{FinalizedTake, FingerprintRow, Ledger, SessionSnapshot, koeru_oto::Oto};
use koeru_core::inventory::UnitSet;
use koeru_core::reclist::generate_single;
use koeru_failure::{Class, Failure, Outcome};
use koeru_graphql::OpenProjects as _;
use koeru_runtime::ProjectRuntime;
use koeru_runtime::jobs::{
    BasedOn, ComputeError, JobId, JobKind, JobRuntime, JobSpec, JobTarget, JobTicket, Priority,
    Receipt,
};
use serde_json::{Map, Value, json};

use super::Fixture;

/// 試験の実行側が名乗るアライナの札。
pub(super) const ALIGNER: &str = "test-aligner";

const TAKE: &str = "query Take($lease: ProjectLease!, $take: TakeId!, $window: WindowInput!) {
  project(lease: $lease) {
    ... on Project {
      recording {
        rows(window: $window) { items { targets { id renderedAlias } } }
        take(id: $take) {
          entries {
            id alias take row
            target { id }
            boundaries {
              offset { position pinned }
              consonant { position pinned }
              cutoff { position pinned }
              preutterance { position pinned }
              overlap { position pinned }
            }
          }
        }
      }
    }
  }
}";

const ANALYSIS: &str = "query Analysis($lease: ProjectLease!, $take: TakeId!) {
  project(lease: $lease) {
    ... on Project {
      recording {
        take(id: $take) {
          analysis {
            __typename
            ... on AnalysisReady { confidence staleModel }
            ... on AnalysisPending { job }
            ... on AnalysisAbsent { lastJob }
            ... on AnalysisFailed { code class commit actions message job }
          }
        }
      }
    }
  }
}";

const JOBS: &str = "query Jobs($lease: ProjectLease!, $job: JobId!, $other: JobId!) {
  project(lease: $lease) {
    ... on Project {
      jobs {
        pending running
        active { id take status { __typename } }
        job(id: $job) { id status { __typename } }
        other: job(id: $other) { id }
        unreadable: job(id: \"識別子ではない\") { id }
      }
    }
  }
}";

pub(super) fn operations() -> Map<String, Value> {
    [
        ("take_entries", TAKE),
        ("take_analysis", ANALYSIS),
        ("project_jobs", JOBS),
    ]
    .into_iter()
    .map(|(name, document)| (name.to_owned(), json!(document)))
    .collect()
}

pub(super) struct Recorded {
    pub(super) f: Fixture,
    pub(super) runtime: Arc<ProjectRuntime>,
    pub(super) row: String,
    /// 行を読む順の仮名。
    pub(super) kana: Vec<String>,
    pub(super) take: i32,
}

/// 単独音の行を1つ録った project。 原音設定はまだ無い。
pub(super) fn recorded(tag: &str) -> Recorded {
    let f = Fixture::new(tag);
    let runtime = f.open_project();
    let list = generate_single(UnitSet::Core, 5).expect("作れること");
    let (row, take, kana) = {
        let mut l = runtime.writer(runtime.lease()).expect("書けること");
        l.install_reclist(&list, 60).expect("書けること");
        let row = list[0].id.clone();
        let take = record(&mut l, &row);
        let kana = l.units_of(&row).expect("読めること");
        (row, take, kana)
    };
    Recorded {
        f,
        runtime,
        row,
        kana,
        take,
    }
}

pub(super) fn record(l: &mut Ledger, row: &str) -> i32 {
    let session = l
        .start_session(&SessionSnapshot {
            started_at: "2027-01-01T00:00:00Z".to_owned(),
            device_id: "試験のマイク".to_owned(),
            sample_rate_hz: 48_000,
            channels: 1,
            effects_state: "clean".to_owned(),
            route: "test".to_owned(),
            source_channel: 0,
            master_rate_hz: 44_100,
            resampler: "test".to_owned(),
            upstream_conversion: "unknown".to_owned(),
        })
        .expect("始められること");
    let take = l
        .commit_take(&FinalizedTake {
            row_id: row.to_owned(),
            session_id: session,
            rel_path: format!("audio/{row}_{session}.wav"),
            frames: 44_100,
            recorded_at: "2027-01-01T00:00:00Z".to_owned(),
        })
        .expect("確定できること");
    l.adopt_take(row, take).expect("採れること");
    take
}

pub(super) fn oto(offset_ms: f64) -> Oto {
    Oto {
        offset_ms,
        consonant_ms: 60.0,
        cutoff_ms: -300.0,
        preutterance_ms: 40.0,
        overlap_ms: -110.0,
    }
}

impl Recorded {
    pub(super) fn ledger<T>(&self, run: impl FnOnce(&mut Ledger) -> T) -> T {
        run(&mut self
            .runtime
            .writer(self.runtime.lease())
            .expect("書けること"))
    }

    fn jobs(&self) -> Arc<JobRuntime> {
        self.f.slot.jobs().expect("いつでもある")
    }

    fn read_response(&self, take: i32) -> Value {
        let lease = self.runtime.lease().to_string();
        self.f.run(
            "take_entries",
            json!({
                "lease": lease, "take": take.to_string(),
                "window": { "offset": 0, "limit": 1 },
            }),
        )
    }

    fn read(&self) -> Value {
        let response = self.read_response(self.take);
        assert_eq!(response.get("errors"), None, "{response}");
        response["data"]["project"]["recording"].clone()
    }

    fn analysis(&self) -> Value {
        let lease = self.runtime.lease().to_string();
        let response = self.f.run(
            "take_analysis",
            json!({ "lease": lease, "take": self.take.to_string() }),
        );
        assert_eq!(response.get("errors"), None, "{response}");
        response["data"]["project"]["recording"]["take"]["analysis"].clone()
    }

    /// 行の2つ目と先頭に、確信度の違う原音設定を置く。
    fn estimated(&self) {
        self.ledger(|l| {
            l.put_oto(self.take, &self.kana[1], &oto(300.0), 0.25, None, false)
                .expect("書けること");
            l.put_oto(self.take, &self.kana[0], &oto(100.0), 0.75, None, false)
                .expect("書けること");
        });
    }

    /// このテイクの解析を積む。
    fn submit(
        &self,
        compute: impl FnOnce() -> Result<(), ComputeError> + Send + 'static,
    ) -> JobTicket<()> {
        let spec = JobSpec::new(
            *self.runtime.lease(),
            JobKind::Analysis,
            Priority::PostRecording,
            move |_| compute(),
        )
        .target(JobTarget::Take(self.take));
        self.jobs().submit(spec).expect("受け付けること")
    }

    /// 計算を終えた解析を、`admit` の結果で公開する。
    fn publish(&self, admit: Result<(), Placing>) -> JobId {
        let done = self.submit(|| Ok(())).wait().expect("終わること");
        let job = done.job();
        let published = self.jobs().publish(done, &BasedOn::new(), |_| {
            admit.map(|()| ((), Receipt::new(1)))
        });
        assert_eq!(published.is_ok(), admit.is_ok());
        job
    }

    pub(super) fn fingerprint(&self, aligner: &str) {
        self.ledger(|l| {
            l.put_fingerprint(
                self.take,
                &FingerprintRow {
                    audio: "audio".to_owned(),
                    reading: "reading".to_owned(),
                    preset: "preset".to_owned(),
                    aligner: aligner.to_owned(),
                },
            )
        })
        .expect("書けること");
    }

    /// 返す口を捨てるまで計算が走り続ける解析を積む。 公開しないので、仕事は走行中に見え続ける。
    fn blocked(&self, take: i32) -> (JobId, mpsc::Sender<()>, mpsc::Receiver<()>) {
        let (release, released) = mpsc::channel::<()>();
        let (start, started) = mpsc::channel();
        let spec = JobSpec::new(
            *self.runtime.lease(),
            JobKind::Analysis,
            Priority::PostRecording,
            move |_| {
                let _ = start.send(());
                let _ = released.recv();
                Ok::<_, ComputeError>(())
            },
        )
        .target(JobTarget::Take(take));
        let ticket = self.jobs().submit(spec).expect("受け付けること");
        (ticket.job(), release, started)
    }
}

/// 置く途中で落ちた工程。 中身は、派生物が残ったか。
#[derive(Debug, Clone, Copy, thiserror::Error)]
#[error("確認の列へ入れられない")]
struct Placing(Outcome);

impl Failure for Placing {
    fn code(&self) -> &'static str {
        "test.placing"
    }

    fn class(&self) -> Class {
        Class::Storage
    }

    fn outcome(&self) -> Outcome {
        self.0
    }
}

fn ready(confidence: f64, stale: bool) -> Value {
    json!({ "__typename": "AnalysisReady", "confidence": confidence, "staleModel": stale })
}

fn absent(job: Option<JobId>) -> Value {
    json!({ "__typename": "AnalysisAbsent", "lastJob": job.map(|j| j.to_string()) })
}

/// 旧い読み（`otos_of_take`）が返すのは `Ledger::otos_of`。 同じ台帳で、綴りと5値を突き合わせる。
#[test]
fn テイクの原音設定は旧い読みと同じ値を標本の位置で返す() {
    let r = recorded("entries");
    r.ledger(|l| {
        // 行を読む順と違う順に置く。
        l.put_oto(r.take, &r.kana[2], &oto(500.0), 0.5, None, false)
            .expect("書けること");
        l.put_oto(r.take, &r.kana[0], &oto(100.0), 0.75, None, false)
            .expect("書けること");
        l.set_oto_pins(r.take, &r.kana[0], [true, false, false, true, false])
            .expect("書けること");
    });
    let legacy = r.ledger(|l| l.otos_of(r.take).expect("読めること"));
    let recording = r.read();
    let entries = recording["take"]["entries"].as_array().expect("配列");

    let aliases: Vec<_> = entries.iter().map(|e| e["alias"].clone()).collect();
    assert_eq!(aliases, [json!(r.kana[0]), json!(r.kana[2])]);
    assert_eq!(legacy.len(), entries.len());
    for (alias, o) in &legacy {
        let entry = entries
            .iter()
            .find(|e| e["alias"] == json!(alias))
            .expect("旧い読みにある綴りが返る");
        let at = |ms: f64| json!((ms * 44.1).round() as i64);
        let b = &entry["boundaries"];
        assert_eq!(b["offset"]["position"], at(o.offset_ms));
        assert_eq!(b["consonant"]["position"], at(o.offset_ms + o.consonant_ms));
        assert_eq!(b["cutoff"]["position"], at(o.offset_ms - o.cutoff_ms));
        assert_eq!(
            b["preutterance"]["position"],
            at(o.offset_ms + o.preutterance_ms)
        );
        assert_eq!(b["overlap"]["position"], at(o.offset_ms + o.overlap_ms));
    }

    let first = &entries[0];
    assert_eq!(first["boundaries"]["overlap"]["position"], -441);
    let pinned: Vec<_> = ["offset", "consonant", "cutoff", "preutterance", "overlap"]
        .iter()
        .map(|slot| first["boundaries"][slot]["pinned"].clone())
        .collect();
    assert_eq!(pinned, [true, false, false, true, false].map(Value::from));

    // 対象の識別子は行の対象と同じで、エントリの識別子は綴りを含まない。
    let targets = &recording["rows"]["items"][0]["targets"];
    let target = targets
        .as_array()
        .expect("配列")
        .iter()
        .find(|t| t["renderedAlias"] == first["alias"])
        .expect("行の対象にある");
    assert_eq!(first["target"]["id"], target["id"]);
    assert_eq!(first["take"], json!(r.take.to_string()));
    assert_eq!(first["row"], json!(r.row));
    assert_eq!(first["id"], json!(format!("{}/cv:{}", r.take, r.kana[0])));
}

#[test]
fn 行が生まない綴りは黙って落とさず失敗にする() {
    let r = recorded("unmapped");
    r.ledger(|l| l.put_oto(r.take, "どの行にも無い", &oto(100.0), 1.0, None, false))
        .expect("書けること");
    let response = r.read_response(r.take);
    assert_eq!(
        response["errors"][0]["extensions"]["code"], "runtime.unmapped_entry",
        "{response}"
    );
    // 状態の読みは綴りの対応を要らないので、巻き込まれない。
    assert_eq!(r.analysis(), ready(1.0, true));
    r.estimated();
    assert_eq!(r.analysis(), ready(0.75, true));
}

#[test]
fn 結果の有無は原音設定で決まり_札はモデルの新しさだけを言う() {
    let r = recorded("estimate");
    // 札だけがあり、値が1つも無い。
    r.fingerprint(ALIGNER);
    assert_eq!(r.analysis(), absent(None));
    // 確信度は行の先頭のもの。
    r.estimated();
    assert_eq!(r.analysis(), ready(0.75, false));
    r.fingerprint("older-aligner");
    assert_eq!(r.analysis(), ready(0.75, true));

    // 札を残す前の推定と、揃わなかったあとの推定し直し。
    let r = recorded("estimate-unlabelled");
    r.estimated();
    assert_eq!(r.analysis(), ready(0.75, true));
}

#[test]
fn 結果を残さずに終わった解析は_あると言わない() {
    let r = recorded("absent");
    // まだ積んでいない。
    assert_eq!(r.analysis(), absent(None));
    // 揃えられなかった解析は、何も置かずに成功で終わる。
    let job = r.publish(Ok(()));
    assert_eq!(r.analysis(), absent(Some(job)));
}

/// 読みは要求の初めに版を固定し、仕事の記録はそのあとに見る。 あいだに終わった解析を
/// 「結果が無い」と答えると、終わった状態に見えて読み直されない。
#[test]
fn 読みの途中に公開された結果は_無いと言わず待ちと言う() {
    let r = recorded("published-later");
    let done = r.submit(|| Ok(())).wait().expect("終わること");
    let job = done.job();
    let (runtime, jobs, take, kana) = (Arc::clone(&r.runtime), r.jobs(), r.take, r.kana[0].clone());
    *r.f.slot.2.lock().expect("毒されていないこと") = Some(Box::new(move || {
        let published = jobs.publish(done, &BasedOn::new(), |_| {
            runtime
                .writer(runtime.lease())
                .expect("書けること")
                .put_oto(take, &kana, &oto(100.0), 0.75, None, false)
                .map(|()| ((), Receipt::new(1)))
        });
        assert!(published.is_ok());
    }));
    assert_eq!(
        r.analysis(),
        json!({ "__typename": "AnalysisPending", "job": job.to_string() })
    );
    assert_eq!(r.analysis(), ready(0.75, true));
}

#[test]
fn 取り消した解析は_取り消したと言う() {
    let r = recorded("cancelled");
    let (job, release, started) = r.blocked(r.take);
    started.recv().expect("走り始める");
    r.jobs().cancel(job);
    drop(release);
    let cancelled = json!({
        "__typename": "AnalysisFailed", "code": "jobs.cancelled", "class": "CANCELLED",
        "commit": "NOT_COMMITTED", "actions": ["NOTHING"],
        "message": "仕事を取り消した", "job": job.to_string(),
    });
    // 合図で抜けるまでは走行中に見える。
    let state = std::iter::repeat_with(|| {
        std::thread::sleep(Duration::from_millis(1));
        r.analysis()
    })
    .take(10_000)
    .find(|state| state["__typename"] != "AnalysisPending");
    assert_eq!(state, Some(cancelled));
}

#[test]
fn 落ちた解析は_落ちた工程の文を運ぶ() {
    let r = recorded("failed");
    let failing = r.submit(|| Err(ComputeError::failed(&Placing(Outcome::Unknown))));
    let failed = failing.job().to_string();
    assert!(failing.wait().is_err());
    let state = r.analysis();
    assert_eq!(state["__typename"], "AnalysisFailed", "{state}");
    assert_eq!(state["code"], "test.placing");
    assert_eq!(state["class"], "STORAGE");
    assert_eq!(state["commit"], "NOT_COMMITTED");
    assert_eq!(state["message"], Placing(Outcome::Unknown).to_string());
    assert_eq!(state["job"], json!(failed));

    // いちばん後の解析が走っていれば、前の失敗より先に出る。
    let (job, release, _started) = r.blocked(r.take);
    let pending = json!({ "__typename": "AnalysisPending", "job": job.to_string() });
    assert_eq!(r.analysis(), pending);
    // 推定し直しの間は、前の結果があっても待ちになる。
    r.estimated();
    assert_eq!(r.analysis(), pending);
    drop(release);
}

#[test]
fn 置きはじめてから落ちた解析は_値が残っていても失敗と言う() {
    let r = recorded("half-placed");
    r.estimated();
    r.fingerprint(ALIGNER);
    // 何も置かずに落ちた推定し直しは、前の結果を変えない。
    r.publish(Err(Placing(Outcome::NotCommitted)));
    assert_eq!(r.analysis(), ready(0.75, false));

    let job = r.publish(Err(Placing(Outcome::Unknown)));
    let state = r.analysis();
    assert_eq!(state["__typename"], "AnalysisFailed", "{state}");
    assert_eq!(state["commit"], "UNKNOWN");
    assert_eq!(state["message"], Placing(Outcome::Unknown).to_string());
    assert_eq!(state["job"], json!(job.to_string()));
}

/// 契約に内部の破れの分類は無い。 保存済みのテイクの読みごと `errors[]` へ落とさない。
#[test]
fn 異常終了した解析でも_テイクの読みは落ちない() {
    let r = recorded("panicked");
    let broken = r.submit(|| panic!("試験の異常終了"));
    let job = broken.job().to_string();
    assert!(broken.wait().is_err());
    let state = r.analysis();
    assert_eq!(state["__typename"], "AnalysisFailed", "{state}");
    assert_eq!(state["code"], "jobs.compute_panicked");
    assert_eq!(state["class"], "ENGINE_FAILED");
    assert_eq!(state["actions"], json!(["REBUILD"]));
    assert_eq!(state["job"], json!(job));
}

#[test]
fn 仕事の読みは貸与の仕事だけを購読と同じ数え方で返す() {
    let r = recorded("jobs");
    let (first, release_first, started) = r.blocked(r.take);
    started.recv().expect("走り始める");
    // 同じ lane は1本なので、2つ目は待つ。
    let (second, release_second, _) = r.blocked(r.take + 1);

    let lease = r.runtime.lease().to_string();
    let response = r.f.run(
        "project_jobs",
        json!({ "lease": lease, "job": first.to_string(), "other": "5f0c9a52-7b0e-4d0a-9f0e-2d6a5b1c3e4f" }),
    );
    assert_eq!(response.get("errors"), None, "{response}");
    let jobs = &response["data"]["project"]["jobs"];
    assert_eq!(
        jobs,
        &json!({
            "pending": 1, "running": 1,
            "active": [
                { "id": first.to_string(), "take": r.take.to_string(), "status": { "__typename": "JobRunning" } },
                { "id": second.to_string(), "take": (r.take + 1).to_string(), "status": { "__typename": "JobQueued" } },
            ],
            "job": { "id": first.to_string(), "status": { "__typename": "JobRunning" } },
            "other": null,
            "unreadable": null,
        })
    );
    let counts = r.jobs().counts_of(r.runtime.lease());
    assert_eq!((counts.pending, counts.running), (1, 1));
    drop((release_first, release_second));
}
