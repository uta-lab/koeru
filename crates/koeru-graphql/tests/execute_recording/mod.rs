//! 録音の読みと意図を、本物の台帳で確かめる。 `execute.rs` の試験の一部。
//!
//! 代わりを置くのは、収録の状態を持つ側（[`Fake`]）だけ。 マイクと排出スレッドを通した確認は
//! `koeru-app` の `tests/take_protocol.rs` が持つ。

use std::path::Path;
use std::sync::{Arc, Mutex};

use koeru_core::analysis::{TakeAnalysis, TakeMetrics};
use koeru_core::db::{
    CaptureId, CaptureIntent, Commit, CommitRequest, LedgerError, Leftover, NewIntent, OperationId,
    SessionSnapshot, TakeGapCounts,
};
use koeru_core::guide::GuideTempo;
use koeru_core::inventory::UnitSet;
use koeru_core::reclist::generate_single;
use koeru_failure::{Class, Failure, Outcome};
use koeru_formats::wav::{MASTER_RATE_HZ, write_master_header};
use koeru_runtime::audio::{InputLeaseEnded, InputLeaseId};
use koeru_runtime::host::{self, Applied, Based, HostFailure};
use koeru_runtime::recording::{
    AdoptRequest, FinishAnswer, FinishRequest, InvalidReason, RecordingHost, StartRequest,
};
use koeru_runtime::{ProjectLease, ProjectRuntime};
use serde_json::{Value, json};

use super::{Fixture, Slot, operation_id};
use koeru_graphql::OpenProjects as _;

const AT: &str = "2026-12-31T00:00:00Z";
const FRAMES: i64 = 44_100;
const FREE: u64 = 1 << 40;

const PROBLEM: &str = "... on Problem { code class commit actions }";
const RECEIPT: &str = "receipt { commit revision replayed }";
const TAKE: &str = "fragment T on Take {
  id row generation recordedAt durationMs validity label pitch { hop hz }
  capture {
    prerollMs discontinuities peakDbfs clippedRuns
    leadingMarginMs trailingMarginMs hasRequiredMargins
  }
}";
const ROW: &str = "fragment R on RecordingRow {
  id subbank prompt state unitCount moraCount hardMoraCount adoptedTake
  targets { id renderedAlias tone { midi } shape { __typename ... on CvTarget { kana position precedingVowel } } }
  takes(window: { offset: 0, limit: 10 }) { total items { ...T } }
}";

pub(super) fn operations() -> Vec<(&'static str, String)> {
    let mutation = |name: &str, field: &str, receipt: &str, ok: &str, tail: &str| {
        format!(
            "mutation M($input: {name}Input!) {{ r: {field}(input: $input) {{ {receipt}
              outcome {{ __typename {ok} {PROBLEM} }} }} }} {tail}"
        )
    };
    vec![
        (
            "recording",
            format!(
                "query Q($lease: ProjectLease!, $window: WindowInput!, $row: RowId!) {{
                  project(lease: $lease) {{ ... on Project {{ revision recording {{
                    subbanks {{ id }}
                    voiceColors {{ name subbanks {{ id }} }}
                    order {{ mode upcoming(window: $window) {{ total offset items {{ id }} }} }}
                    rows(window: $window) {{ total offset items {{ id }} }}
                    row(id: $row) {{ ...R }}
                    remaining {{ seconds rows }}
                    byTone {{ tone {{ midi }} done total }}
                    chosenDevice
                    activeCapture {{ id row startedAt }}
                    space {{ remainingRows rowsThatFit sufficient requiredBytes availableBytes }}
                    autoAdvanceMs
                    guideTempo {{ bpm beatMs defaultBpm minBpm maxBpm stepBpm leadInMs }}
                  }} }} }} }} {ROW} {TAKE}"
            ),
        ),
        (
            "of_subbank",
            "query Q($lease: ProjectLease!, $subbank: SubbankId!, $take: TakeId!) {
              project(lease: $lease) { ... on Project { recording {
                rows(window: { offset: 0, limit: 10 }, subbank: $subbank) { total }
                order { upcoming(window: { offset: 0, limit: 10 }, subbank: $subbank) { total } }
                take(id: $take) { id }
              } } } }"
                .to_owned(),
        ),
        (
            "validity",
            "query Q($lease: ProjectLease!, $take: TakeId!) {
              project(lease: $lease) { ... on Project { recording {
                take(id: $take) { validity }
              } } } }"
                .to_owned(),
        ),
        (
            "start",
            mutation(
                "StartTake",
                "startTake",
                "",
                "... on TakeStarted { capture { id row startedAt } }",
                "",
            ),
        ),
        (
            "finish",
            mutation(
                "FinishTake",
                "finishTake",
                RECEIPT,
                "... on TakeCommitted { take { ...T } } ... on OperationIdReused { operationId }",
                TAKE,
            ),
        ),
        (
            "order",
            mutation(
                "ChooseRecordingOrder",
                "chooseRecordingOrder",
                RECEIPT,
                "... on RecordingOrderChosen { order { mode } }",
                "",
            ),
        ),
        (
            "adopt",
            mutation(
                "AdoptTake",
                "adoptTake",
                RECEIPT,
                "... on TakeAdopted { row { ...R } } ... on RevisionConflict { expected actual }",
                &format!("{ROW} {TAKE}"),
            ),
        ),
        (
            "rename_take",
            mutation(
                "RenameTake",
                "renameTake",
                RECEIPT,
                "... on TakeRenamed { take { label } }",
                "",
            ),
        ),
        (
            "tempo",
            mutation(
                "SetGuideTempo",
                "setGuideTempo",
                RECEIPT,
                "... on GuideTempoSet { tempo { bpm } } ... on InvalidRequest { violations { field } }",
                "",
            ),
        ),
        (
            "waveform",
            format!(
                "query Q($input: WaveformWindowInput!) {{ r: waveformWindow(input: $input) {{
                  __typename ... on WaveformWindow {{ take columns {{ low high }} }}
                  ... on InvalidRequest {{ violations {{ field }} }} {PROBLEM} }} }}"
            ),
        ),
        (
            "spectrogram",
            format!(
                "query Q($input: SpectrogramWindowInput!) {{ r: spectrogramWindow(input: $input) {{
                  __typename ... on SpectrogramWindow {{ take columns rows intensities }}
                  ... on InvalidRequest {{ violations {{ field }} }} {PROBLEM} }} }}"
            ),
        ),
    ]
}

/// 収録の状態を持つ側の代わり。 台帳は本物に当てる。
pub(super) struct Fake {
    slot: Arc<Slot>,
    input: InputLeaseId,
    /// 次の1回だけ、これで断る。
    refuse: Mutex<Option<HostFailure>>,
    /// 次の1回だけ、このテイクを確定したと答える。 台帳には無い。
    unread: Mutex<Option<i32>>,
    /// 録り終えたときに、取りこぼしがあったことにする。
    dropout: Mutex<bool>,
    /// 走った意図の数。
    pub(super) runs: Mutex<usize>,
}

impl Fake {
    pub(super) fn new(slot: Arc<Slot>) -> Self {
        Self {
            slot,
            input: InputLeaseId::generate(),
            refuse: Mutex::new(None),
            unread: Mutex::new(None),
            dropout: Mutex::new(false),
            runs: Mutex::new(0),
        }
    }

    fn enter(&self) -> Result<Arc<ProjectRuntime>, HostFailure> {
        *self.runs.lock().expect("毒されていないこと") += 1;
        match self.refuse.lock().expect("毒されていないこと").take() {
            Some(e) => Err(e),
            None => Ok(self.slot.current().expect("開いていること")),
        }
    }
}

fn not_started(e: LedgerError) -> HostFailure {
    let outcome = e.class().outcome();
    HostFailure::of(e, outcome)
}

impl RecordingHost for Fake {
    fn start(&self, lease: ProjectLease, r: &StartRequest) -> Result<CaptureIntent, HostFailure> {
        let runtime = self.enter()?;
        if r.input != self.input {
            return Err(HostFailure::of(InputLeaseEnded, Outcome::NotCommitted));
        }
        let mut ledger = runtime.writer(&lease)?;
        let row = r.row.clone().unwrap_or_else(|| {
            let rows = ledger.rows_with_takes().expect("読めること");
            rows[0].row_id.clone()
        });
        ledger.row_state(&row).map_err(not_started)?;
        let session = ledger.start_session(&session()).map_err(not_started)?;
        let capture = CaptureId::generate();
        ledger
            .declare_capture(&NewIntent {
                capture: &capture,
                row_id: &row,
                session_id: session,
                rel_path: &format!("audio/{}.wav", capture.as_str()),
                declared_at: AT,
            })
            .map_err(not_started)?;
        Ok(ledger
            .intent(&capture)
            .map_err(not_started)?
            .expect("書いたばかり"))
    }

    fn finish(
        &self,
        lease: ProjectLease,
        operation: &OperationId,
        request: &FinishRequest,
    ) -> Result<Applied<FinishAnswer>, HostFailure> {
        let runtime = self.enter()?;
        let mut ledger = runtime.writer(&lease)?;
        if let Some(take) = self.unread.lock().expect("毒されていないこと").take() {
            let revision = ledger.revision().expect("読めること").to_string();
            let replayed = false;
            return Ok(FinishAnswer::Committed { take, replayed }.at(revision));
        }
        let done = ledger.commit_capture(&CommitRequest {
            operation,
            capture: &request.capture,
            frames: FRAMES,
            recorded_at: AT,
            invalid: InvalidReason::of(
                request.interrupted,
                *self.dropout.lock().expect("毒されていないこと"),
            ),
        });
        let revision = ledger.revision().expect("読めること").to_string();
        let answer = match done {
            Ok(Commit::Committed(r)) => FinishAnswer::Committed {
                take: r.take_id,
                replayed: false,
            },
            Ok(Commit::Answered(answer)) => answer.into(),
            Err(LedgerError::CaptureNotFinalized) => FinishAnswer::RecoveryRequired,
            Err(e) => {
                return Err(HostFailure::of(e, Outcome::NotCommitted).at(Some(revision)));
            }
        };
        Ok(answer.at(revision))
    }

    fn adopt(
        &self,
        lease: ProjectLease,
        r: &AdoptRequest,
    ) -> Result<Applied<Based<()>>, HostFailure> {
        let runtime = self.enter()?;
        let mut ledger = runtime.writer(&lease)?;
        host::commit_based(&mut ledger, Some(&r.base_revision), |l| {
            l.adopt_take(&r.row, r.take)
        })
    }

    fn set_guide_tempo(
        &self,
        lease: ProjectLease,
        tempo: GuideTempo,
    ) -> Result<Applied<()>, HostFailure> {
        let runtime = self.enter()?;
        let mut ledger = runtime.writer(&lease)?;
        host::commit(&mut ledger, |l| {
            l.require_idle()?;
            l.set_guide_tempo(tempo, None, AT).map(|_| ())
        })
    }

    fn available_bytes(&self, _: &Path) -> Option<u64> {
        Some(FREE)
    }
}

fn session() -> SessionSnapshot {
    SessionSnapshot {
        started_at: AT.to_owned(),
        device_id: "試験のマイク".to_owned(),
        sample_rate_hz: 48_000,
        channels: 1,
        effects_state: "clean".to_owned(),
        route: "test".to_owned(),
        source_channel: 0,
        master_rate_hz: 44_100,
        resampler: "test".to_owned(),
        upstream_conversion: "unknown".to_owned(),
    }
}

/// どの層のものでもよい失敗。
#[derive(Debug, thiserror::Error)]
#[error("試験が起こす失敗")]
struct Refused(&'static str, Class);

impl Failure for Refused {
    fn code(&self) -> &'static str {
        self.0
    }

    fn class(&self) -> Class {
        self.1
    }
}

struct Bench {
    f: Fixture,
    runtime: Arc<ProjectRuntime>,
    lease: String,
    rows: Vec<String>,
}

fn bench(tag: &str) -> Bench {
    let f = Fixture::new(tag);
    let runtime = f.open_project();
    let list = generate_single(UnitSet::Core, 5).expect("作れること");
    runtime
        .writer(runtime.lease())
        .expect("書けること")
        .install_reclist(&list, 60)
        .expect("書けること");
    Bench {
        lease: runtime.lease().to_string(),
        rows: list.into_iter().map(|r| r.id).collect(),
        f,
        runtime,
    }
}

impl Bench {
    fn ledger<T>(&self, run: impl FnOnce(&mut koeru_core::db::Ledger) -> T) -> T {
        run(&mut self
            .runtime
            .writer(self.runtime.lease())
            .expect("書けること"))
    }

    fn revision(&self) -> String {
        self.ledger(|l| l.revision().expect("読めること").to_string())
    }

    /// `errors` が無いことを見て、別名 `r` の欄を返す。 貸与は足す。
    fn send(&self, operation: &str, mut input: Value) -> Value {
        input["lease"] = json!(self.lease);
        let response = self.f.run(operation, json!({ "input": input }));
        assert_eq!(response.get("errors"), None, "{response}");
        response["data"]["r"].clone()
    }

    fn read(&self, row: &str) -> Value {
        let window = json!({ "offset": 1, "limit": 2 });
        let response = self.f.run(
            "recording",
            json!({ "lease": self.lease, "window": window, "row": row }),
        );
        assert_eq!(response.get("errors"), None, "{response}");
        response["data"]["project"]["recording"].clone()
    }

    fn start(&self, row: &str) -> String {
        let input = self.f.recording.input.to_string();
        let started = self.send("start", json!({ "input": input, "row": row }));
        let capture = &started["outcome"]["capture"];
        assert_eq!(capture["row"], row, "{started}");
        capture["id"].as_str().expect("識別子").to_owned()
    }

    fn finish(&self, operation: &str, capture: &str) -> Value {
        self.send(
            "finish",
            json!({ "operationId": operation, "capture": capture }),
        )
    }

    /// 1本録って、テイクの識別子を返す。
    fn take(&self, row: &str) -> String {
        let capture = self.start(row);
        let done = self.finish(&operation_id(), &capture);
        let take = &done["outcome"]["take"]["id"];
        take.as_str().expect("確定すること").to_owned()
    }

    /// 確定した WAV を、台帳が指す場所に置く。
    fn put_master(&self, take: &str, samples: &[f32]) {
        let found = self.ledger(|l| l.take(take.parse().expect("番号")).expect("読めること"));
        let root = self.runtime.dir().root().to_path_buf();
        let path = root.join(found.expect("ある").rel_path);
        std::fs::create_dir_all(path.parent().expect("親")).expect("作れること");
        let mut wav = Vec::new();
        write_master_header(&mut wav, MASTER_RATE_HZ, samples.len() as u64 * 4)
            .expect("書けること");
        wav.extend(samples.iter().flat_map(|s| s.to_le_bytes()));
        std::fs::write(&path, wav).expect("書けること");
    }

    /// 行の最初のテイクの、録ったときの記録。
    fn capture_report(&self, row: &str) -> Value {
        self.read(row)["row"]["takes"]["items"][0]["capture"].clone()
    }

    fn refuse(&self, code: &'static str, class: Class, outcome: Outcome) {
        *self.f.recording.refuse.lock().expect("毒されていないこと") =
            Some(HostFailure::of(Refused(code, class), outcome));
    }
}

fn typename(answer: &Value) -> &str {
    answer["outcome"]["__typename"]
        .as_str()
        .expect("枝があること")
}

// ## 読み

#[test]
fn 収録の面を_一つの版から読む() {
    let b = bench("rec-read");
    let row = &b.rows[0];
    let before = b.read(row);
    let total = b.rows.len();
    let ids = |page: &Value| -> Vec<Value> {
        let items = page["items"].as_array().expect("配列").iter();
        items.map(|r| r["id"].clone()).collect()
    };
    assert_eq!(before["rows"]["total"], total);
    assert_eq!(before["rows"]["offset"], 1);
    assert_eq!(ids(&before["rows"]), [json!(b.rows[1]), json!(b.rows[2])]);
    assert_eq!(before["order"]["upcoming"]["total"], total);
    // 曲バンクが空なので、被覆効率へ移っている（`REQ-H7KYYF` の (a)）。
    assert_eq!(before["order"]["mode"], "COVERAGE_EFFICIENCY");
    assert_eq!(before["remaining"]["rows"], total);
    assert_eq!(before["space"]["remainingRows"], total);
    assert_eq!(before["space"]["availableBytes"], FREE);
    assert_eq!(before["space"]["sufficient"], true);
    assert_eq!(before["chosenDevice"], Value::Null);
    assert_eq!(before["activeCapture"], Value::Null);
    assert_eq!(before["guideTempo"]["bpm"], 120);
    assert_eq!(before["byTone"][0]["total"], total);
    assert_eq!(
        before["voiceColors"],
        json!([{ "name": null, "subbanks": before["subbanks"] }])
    );
    let line = &before["row"];
    assert_eq!(line["state"], "UNRECORDED");
    assert_eq!(line["takes"], json!({ "total": 0, "items": [] }));

    let take = b.take(row);
    let after = b.read(row);
    assert_eq!(after["remaining"]["rows"], total - 1);
    assert_eq!(after["order"]["upcoming"]["total"], total - 1);
    assert_eq!(after["chosenDevice"], "試験のマイク");
    assert_eq!(after["row"]["state"], "RECORDED");
    assert_eq!(after["row"]["adoptedTake"], json!(take));
    assert_eq!(
        after["row"]["takes"]["items"],
        json!([{
            "id": take, "row": row, "generation": 1, "recordedAt": AT, "durationMs": 1000.0,
            "validity": "VALID", "label": null, "pitch": null, "capture": unmeasured(),
        }])
    );
}

#[test]
fn 行の対象は_取れる音の数だけあり_作成時の規則で描いた綴りを持つ() {
    let b = bench("rec-targets");
    let line = &b.read(&b.rows[0])["row"];
    let targets = line["targets"].as_array().expect("配列");
    assert_eq!(line["unitCount"], targets.len());
    assert_eq!(line["moraCount"], targets.len());
    let prompt = line["prompt"].as_str().expect("文字列");
    for (kana, target) in prompt.split_whitespace().zip(targets) {
        assert_eq!(target["renderedAlias"], kana);
        assert_eq!(target["id"], format!("60:cv:{kana}"));
        assert_eq!(
            target["shape"],
            json!({
                "__typename": "CvTarget", "kana": kana, "position": "ISOLATED",
                "precedingVowel": null,
            })
        );
    }
}

#[test]
fn 枠を指すと_その枠の行だけになり_無い枠と無いテイクは空になる() {
    let b = bench("rec-subbank");
    let own = b.read(&b.rows[0])["subbanks"][0]["id"].clone();
    for (subbank, total) in [(own, b.rows.len()), (json!("9999"), 0), (json!("枠"), 0)] {
        let response = b.f.run(
            "of_subbank",
            json!({ "lease": b.lease, "subbank": subbank, "take": "テイク" }),
        );
        assert_eq!(response.get("errors"), None, "{response}");
        let facet = &response["data"]["project"]["recording"];
        assert_eq!(facet["rows"]["total"], total, "{subbank}");
        assert_eq!(facet["order"]["upcoming"]["total"], total, "{subbank}");
        assert_eq!(facet["take"], Value::Null);
    }
}

#[test]
fn 契約の外の窓は_errors_で断り_終わりを越えた窓は空になる() {
    let b = bench("rec-window");
    let read = |offset: i64, limit: i64| {
        b.f.run(
            "recording",
            json!({
                "lease": b.lease, "row": b.rows[0],
                "window": { "offset": offset, "limit": limit },
            }),
        )
    };
    for (offset, limit) in [(-1, 1), (0, -1), (0, 1001)] {
        let extensions = &read(offset, limit)["errors"][0]["extensions"];
        assert_eq!(extensions["code"], "graphql.invalid_window");
        assert_eq!(extensions["class"], "invalid_input");
    }
    let past = read(i32::MAX.into(), 1000);
    assert_eq!(past.get("errors"), None, "{past}");
    let rows = &past["data"]["project"]["recording"]["rows"];
    assert_eq!(rows["items"], json!([]));
    assert_eq!(rows["total"], b.rows.len());
}

#[test]
fn 解析が置いた音高は_無声を_null_にして返す() {
    let b = bench("rec-pitch");
    let take: i32 = b.take(&b.rows[0]).parse().expect("番号");
    let samples = vec![0.1_f32; MASTER_RATE_HZ as usize / 10];
    let analysis = TakeAnalysis::compute(&samples, MASTER_RATE_HZ, &[0.0, 220.0, 0.0], 0.005);
    b.ledger(|l| l.put_analysis(take, &analysis).expect("書けること"));
    let row = b.read(&b.rows[0])["row"].clone();
    let pitch = &row["takes"]["items"][0]["pitch"];
    assert_eq!(pitch["hop"], analysis.hop_size());
    let hz = pitch["hz"].as_array().expect("配列");
    assert_eq!(hz.len(), analysis.frq.f0.len());
    for (got, f0) in hz.iter().zip(&analysis.frq.f0) {
        assert_eq!(got.is_null(), *f0 <= 0.0, "{got} {f0}");
    }
}

/// 計測値も WAV も無いテイクの、録ったときの記録。
fn unmeasured() -> Value {
    json!({
        "prerollMs": 0.0, "discontinuities": 0, "peakDbfs": null, "clippedRuns": 0,
        "leadingMarginMs": 0.0, "trailingMarginMs": 0.0, "hasRequiredMargins": false,
    })
}

#[test]
fn 録ったときの記録は_台帳の値のまま返り_無音のピークは_null_になる() {
    let b = bench("rec-capture");
    let take: i32 = b.take(&b.rows[0]).parse().expect("番号");
    let put = |samples: &[f32], voice: Option<(f64, f64)>, discontinuities, preroll| {
        let (from, to) = voice.unzip();
        let m = TakeMetrics::measure(samples, MASTER_RATE_HZ, from, to);
        let gaps = TakeGapCounts {
            discontinuities,
            ..TakeGapCounts::default()
        };
        b.ledger(|l| l.put_metrics(take, &m, gaps, preroll, None))
            .expect("書けること");
        m
    };
    let rate = MASTER_RATE_HZ as usize;
    let mut loud = vec![0.25_f32; rate];
    loud[..3].fill(1.0);
    loud[100..104].fill(-1.0);
    let m = put(&loud, Some((300.0, 700.0)), 2, rate / 2);
    assert_eq!(
        b.capture_report(&b.rows[0]),
        json!({
            "prerollMs": 500.0, "discontinuities": 2, "peakDbfs": m.peak_dbfs, "clippedRuns": 2,
            "leadingMarginMs": 300.0, "trailingMarginMs": 300.0, "hasRequiredMargins": true,
        })
    );
    put(&loud, Some((299.0, 700.0)), 0, 0);
    let short = b.capture_report(&b.rows[0]);
    assert_eq!(short["leadingMarginMs"], 299.0);
    assert_eq!(short["hasRequiredMargins"], false);

    put(&[0.0; 441], None, 0, 441);
    let mut silent = unmeasured();
    silent["prerollMs"] = json!(10.0);
    assert_eq!(b.capture_report(&b.rows[0]), silent);
}

/// 計測値を置く前に落ちたテイクと、計測を足す前に録ったテイク。
#[test]
fn 計測値の無いテイクは_wav_から測り_読めなくてもテイクは読める() {
    let b = bench("rec-capture-missing");
    let take = b.take(&b.rows[0]);
    assert_eq!(b.capture_report(&b.rows[0]), unmeasured());

    b.put_master(&take, &[0.5, 1.0, 1.0, 1.0, 0.5]);
    let mut measured = unmeasured();
    measured["peakDbfs"] = json!(0.0);
    measured["clippedRuns"] = json!(1);
    assert_eq!(b.capture_report(&b.rows[0]), measured);
}

// ## テイクの窓

#[test]
fn 波形とスペクトログラムは_頼んだ大きさで返る() {
    let b = bench("rec-image");
    let take = b.take(&b.rows[0]);
    b.put_master(&take, &vec![0.25; MASTER_RATE_HZ as usize]);

    let window = json!({ "take": take, "fromMs": 100.0, "toMs": 900.0 });
    let mut input = window.clone();
    input["pixels"] = json!(8);
    let waveform = b.send("waveform", input);
    assert_eq!(waveform["take"], json!(take));
    assert_eq!(
        waveform["columns"],
        json!(vec![json!({ "low": 0.25, "high": 0.25 }); 8])
    );

    let mut input = window;
    input["columns"] = json!(3);
    input["rows"] = json!(4);
    let spectrogram = b.send("spectrogram", input);
    assert_eq!(
        (&spectrogram["columns"], &spectrogram["rows"]),
        (&json!(3), &json!(4))
    );
    // 12 バイトの base64。
    assert_eq!(
        spectrogram["intensities"].as_str().map(str::len),
        Some(16),
        "{spectrogram}"
    );
}

#[test]
fn 窓の入力の誤りと_無いテイクと_切れた貸与は_枝で返る() {
    let b = bench("rec-image-refused");
    let take = b.take(&b.rows[0]);
    let field = |operation: &str, extra: Value| {
        let mut input = json!({ "take": take, "fromMs": 0.0, "toMs": 10.0 });
        for (name, value) in extra.as_object().expect("オブジェクト") {
            input[name] = value.clone();
        }
        let answer = b.send(operation, input);
        assert_eq!(answer["__typename"], "InvalidRequest", "{answer}");
        answer["violations"][0]["field"].clone()
    };
    assert_eq!(field("waveform", json!({ "pixels": 0 })), "pixels");
    assert_eq!(field("waveform", json!({ "pixels": 8193 })), "pixels");
    let reversed = json!({ "pixels": 1, "toMs": -1.0 });
    assert_eq!(field("waveform", reversed), "toMs");
    let empty = json!({ "columns": 1, "rows": 0 });
    assert_eq!(field("spectrogram", empty), "rows");
    let huge = json!({ "columns": 65_536, "rows": 65_536 });
    assert_eq!(field("spectrogram", huge), "columns");

    let input = json!({ "take": "9999", "fromMs": 0.0, "toMs": 1.0, "pixels": 1 });
    let missing = b.send("waveform", input.clone());
    assert_eq!(missing["code"], "ledger.unknown_take");
    let mut input = input;
    input["lease"] = json!("切れた");
    let expired = b.f.run("waveform", json!({ "input": input }));
    let expired = &expired["data"]["r"]["__typename"];
    assert_eq!(expired, "ProjectLeaseExpired");
}

/// 途中で切れた録音は、何度読んでも切れている。 やり直しを勧めない。
#[test]
fn 途中で切れた録音の窓は_壊れていると答える() {
    let b = bench("rec-image-truncated");
    let take = b.take(&b.rows[0]);
    b.put_master(&take, &[0.25; 441]);
    let found = b.ledger(|l| l.take(take.parse().expect("番号")).expect("読めること"));
    let path = b.runtime.dir().root().join(found.expect("ある").rel_path);
    let whole = std::fs::read(&path).expect("読めること");

    let window = json!({ "lease": b.lease, "take": take, "fromMs": 0.0, "toMs": 10.0 });
    let mut waveform = window.clone();
    waveform["pixels"] = json!(8);
    let mut spectrogram = window;
    spectrogram["columns"] = json!(2);
    spectrogram["rows"] = json!(2);
    // ヘッダの途中と、音の途中。
    for len in [20, whole.len() - 4] {
        std::fs::write(&path, &whole[..len]).expect("書けること");
        for (operation, input) in [("waveform", &waveform), ("spectrogram", &spectrogram)] {
            let error = b.f.run(operation, json!({ "input": input }))["errors"][0].clone();
            assert_eq!(error["extensions"]["code"], "wav.io_failed", "{error}");
            assert_eq!(error["extensions"]["class"], "corrupt", "{error}");
            assert_eq!(error["extensions"]["action"], "recover", "{error}");
            assert_eq!(error["message"], koeru_failure::CORRUPT_MESSAGE);
        }
    }
}

// ## 録り始めて、録り終える

/// 途中でやめた1回は無効で残り、採用は動かない（`REQ-9CQ937`）。 省くか null なら、
/// やめていないのと同じ。
#[test]
fn 途中でやめたかで_有効かが決まり_採用は動かない() {
    let b = bench("rec-interrupted");
    let row = &b.rows[0];
    let finish = |interrupted: Option<Value>, dropout: bool| {
        *b.f.recording.dropout.lock().expect("毒されていないこと") = dropout;
        let mut input = json!({ "operationId": operation_id(), "capture": b.start(row) });
        if let Some(interrupted) = interrupted {
            input["interrupted"] = interrupted;
        }
        let done = b.send("finish", input);
        assert_eq!(typename(&done), "TakeCommitted", "{done}");
        let line = b.read(row)["row"].clone();
        let takes = b.ledger(|l| l.takes_of(row).expect("読めること"));
        let last = takes.last().expect("載ること");
        let validity = b.f.run(
            "validity",
            json!({ "lease": b.lease, "take": last.id.to_string() }),
        );
        (
            validity["data"]["project"]["recording"]["take"]["validity"].clone(),
            line["adoptedTake"] == json!(last.id.to_string()),
            line["state"].clone(),
        )
    };
    let (interrupted, dropout) = (json!("INTERRUPTED"), json!("INVALIDATED_BY_DROPOUT"));
    let (unrecorded, recorded) = (json!("UNRECORDED"), json!("RECORDED"));
    assert_eq!(
        finish(Some(json!(true)), false),
        (interrupted.clone(), false, unrecorded.clone()),
        "無効な1回だけの行は未収録のまま"
    );
    assert_eq!(
        finish(None, true),
        (dropout.clone(), false, unrecorded),
        "やめていなければ取りこぼし"
    );
    for omitted in [None, Some(json!(false)), Some(Value::Null)] {
        let (validity, adopted, state) = finish(omitted, false);
        assert_eq!(
            (validity, adopted, state),
            (json!("VALID"), true, recorded.clone())
        );
    }
    for dropout in [false, true] {
        assert_eq!(
            finish(Some(json!(true)), dropout),
            (interrupted.clone(), false, recorded.clone()),
            "取りこぼしが重なっても、途中でやめたと答え、前の採用は動かない"
        );
    }
}

/// 理由を記録する前に無効にしたテイクは、これまでどおり取りこぼしと答える。
#[test]
fn 理由の記録が無い無効なテイクは_取りこぼしと答える() {
    let b = bench("rec-no-reason");
    let take = b.take(&b.rows[0]);
    b.ledger(|l| {
        l.invalidate_take(take.parse().expect("番号"))
            .expect("書けること")
    });
    let read =
        b.f.run("validity", json!({ "lease": b.lease, "take": take }));
    assert_eq!(
        read["data"]["project"]["recording"]["take"]["validity"],
        "INVALIDATED_BY_DROPOUT"
    );
}

#[test]
fn 録っている1回が読めて_送り直しても_テイクは増えない() {
    let b = bench("rec-finish");
    let row = &b.rows[0];
    let capture = b.start(row);
    assert_eq!(
        b.read(row)["activeCapture"],
        json!({ "id": capture, "row": row, "startedAt": AT })
    );

    let op = operation_id();
    let done = b.finish(&op, &capture);
    assert_eq!(typename(&done), "TakeCommitted", "{done}");
    assert_eq!(
        done["receipt"],
        json!({ "commit": "COMMITTED", "revision": b.revision(), "replayed": false })
    );
    assert_eq!(b.read(row)["activeCapture"], Value::Null);

    let again = b.finish(&op, &capture);
    assert_eq!(again["receipt"]["replayed"], true);
    assert_eq!(again["receipt"]["revision"], done["receipt"]["revision"]);
    assert_eq!(again["outcome"], done["outcome"]);
    assert_eq!(b.read(row)["row"]["takes"]["total"], 1);

    // 同じ録音でも、やめ方が違えば別の要求。
    let other = json!({ "operationId": op, "capture": capture, "interrupted": true });
    assert_eq!(typename(&b.send("finish", other)), "OperationIdReused");
    assert_eq!(b.read(row)["row"]["takes"]["items"][0]["validity"], "VALID");

    let reused = b.finish(&op, &b.start(row));
    assert_eq!(typename(&reused), "OperationIdReused");
    assert_eq!(reused["receipt"]["replayed"], true);
}

#[test]
fn 控えを失っても_台帳の受領証で送り直しに答える() {
    let mut b = bench("rec-ledger-receipt");
    let (op, capture) = (operation_id(), b.start(&b.rows[0]));
    let done = b.finish(&op, &capture);
    // 起動し直すと、メモリの控えだけが消える。
    b.f.restart();

    let again = b.finish(&op, &capture);
    assert_eq!(again["receipt"]["replayed"], true, "{again}");
    assert_eq!(again["receipt"]["commit"], "COMMITTED");
    assert_eq!(again["outcome"], done["outcome"]);
    let reused = b.finish(&op, &b.start(&b.rows[1]));
    assert_eq!(typename(&reused), "OperationIdReused");
    assert_eq!(reused["receipt"]["commit"], "COMMITTED");
    assert_eq!(reused["outcome"]["commit"], "NOT_COMMITTED");
}

/// 画面は `errors[].path` で、テイクを確定したあとの失敗だと見分ける。
#[test]
fn 確定したテイクを読めなければ_take_の位置で失敗する() {
    let b = bench("rec-finish-unread");
    *b.f.recording.unread.lock().expect("毒されていないこと") = Some(9999);
    let capture = b.start(&b.rows[0]);
    let input = json!({ "lease": b.lease, "operationId": operation_id(), "capture": capture });
    let error = b.f.run("finish", json!({ "input": input }))["errors"][0].clone();
    assert_eq!(error["path"], json!(["r", "outcome", "take"]), "{error}");
    assert_eq!(error["extensions"]["outcome"], "unknown");
}

#[test]
fn 録り終えられない理由は_枝に分かれる() {
    let b = bench("rec-finish-refused");
    let closed = b.start(&b.rows[0]);
    b.finish(&operation_id(), &closed);
    let partial = b.start(&b.rows[1]);
    b.ledger(|l| {
        let capture = CaptureId::parse(&partial).expect("UUID");
        l.mark_leftover(&capture, Leftover::Partial, AT)
            .expect("印を付けられること");
    });
    let unknown = operation_id();
    for (capture, branch, code) in [
        (
            closed.as_str(),
            "ActionRejected",
            "recording.capture_closed",
        ),
        (&unknown, "ActionRejected", "ledger.unknown_capture"),
        ("録音", "ActionRejected", "ledger.unknown_capture"),
        (&partial, "RecoveryRequired", "recording.recovery_required"),
    ] {
        let refused = b.finish(&operation_id(), capture);
        assert_eq!(typename(&refused), branch, "{refused}");
        assert_eq!(refused["outcome"]["code"], code);
        assert_eq!(refused["outcome"]["commit"], "NOT_COMMITTED");
        assert_eq!(refused["receipt"]["commit"], "NOT_COMMITTED");
        assert_eq!(refused["receipt"]["revision"], b.revision());
    }
    for (class, branch) in [
        (Class::DeviceUnavailable, "DeviceUnavailable"),
        (Class::Storage, "StorageProblem"),
        (Class::TransientIo, "StorageProblem"),
    ] {
        b.refuse("試験", class, Outcome::NotCommitted);
        let refused = b.finish(&operation_id(), &unknown);
        assert_eq!(typename(&refused), branch, "{refused}");
    }
}

#[test]
fn 録り始められない理由は_枝に分かれる() {
    let b = bench("rec-start-refused");
    let input = b.f.recording.input.to_string();
    let other = InputLeaseId::generate().to_string();
    for (request, branch) in [
        (json!({ "input": other }), "InputLeaseEnded"),
        (json!({ "input": "入力" }), "InputLeaseEnded"),
        (
            json!({ "input": input, "row": "無い行" }),
            "ReferenceNotFound",
        ),
        (
            json!({ "input": input, "subbank": "枠" }),
            "ReferenceNotFound",
        ),
    ] {
        let refused = b.send("start", request);
        assert_eq!(typename(&refused), branch, "{refused}");
    }
    for (code, class, branch) in [
        ("app.already_recording", Class::Rejected, "ResourceBusy"),
        ("app.nothing_to_record", Class::Rejected, "ActionRejected"),
        ("app.no_project", Class::Rejected, "ProjectLeaseExpired"),
        ("試験", Class::DeviceUnavailable, "DeviceUnavailable"),
        ("試験", Class::Storage, "StorageProblem"),
    ] {
        b.refuse(code, class, Outcome::NotCommitted);
        let refused = b.send("start", json!({ "input": input }));
        assert_eq!(typename(&refused), branch, "{refused}");
        assert_eq!(refused["outcome"]["code"], code);
    }
    assert_eq!(b.read(&b.rows[0])["activeCapture"], Value::Null);
    b.start(&b.rows[0]);
    let busy = b.send("start", json!({ "input": input, "row": b.rows[1] }));
    assert_eq!(typename(&busy), "ResourceBusy", "{busy}");
}

// ## 台帳に当てる意図

#[test]
fn 選んだ録る順は_次の読みに出る() {
    let b = bench("rec-order");
    let choose = |mode: &str| {
        let chosen = b.send(
            "order",
            json!({ "operationId": operation_id(), "mode": mode }),
        );
        assert_eq!(chosen["outcome"]["order"]["mode"], mode, "{chosen}");
        assert_eq!(chosen["receipt"]["commit"], "COMMITTED");
        assert_eq!(b.read(&b.rows[0])["order"]["mode"], mode);
    };
    // 本人が選んだ順は、曲バンクが空でも自動では動かない（`REQ-H7KYYF` の (b)）。
    choose("SONG_BANK_FIRST");
    choose("COVERAGE_EFFICIENCY");
}

#[test]
fn 採用は読んだ版の上でだけ切り替わり_受領証の版で次を送れる() {
    let b = bench("rec-adopt");
    let row = &b.rows[0];
    let takes = [b.take(row), b.take(row)];
    let adopt = |base: &str, row: &str, take: &str| {
        b.send(
            "adopt",
            json!({
                "operationId": operation_id(), "baseRevision": base, "row": row, "take": take,
            }),
        )
    };
    let old = b.revision();
    let adopted = adopt(&old, row, &takes[0]);
    assert_eq!(adopted["outcome"]["row"]["adoptedTake"], json!(takes[0]));
    let now = adopted["receipt"]["revision"].as_str().expect("版");
    let stale = adopt(&old, row, &takes[1]);
    assert_eq!(typename(&stale), "RevisionConflict");
    assert_eq!(stale["outcome"]["actual"], now);
    assert_eq!(stale["receipt"]["commit"], "NOT_COMMITTED");
    let newer = adopt(now, row, &takes[1]);
    assert_eq!(typename(&newer), "TakeAdopted");
    assert_eq!(newer["outcome"]["row"]["adoptedTake"], json!(takes[1]));

    let now = b.revision();
    for (row, take) in [(&b.rows[1], takes[0].as_str()), (row, "9999"), (row, "名")] {
        let missing = adopt(&now, row, take);
        assert_eq!(typename(&missing), "ReferenceNotFound", "{missing}");
        assert_eq!(missing["receipt"]["revision"], now);
    }
    b.start(row);
    let recording = adopt(&b.revision(), row, &takes[0]);
    assert_eq!(recording["outcome"]["code"], "ledger.recording");
    assert_eq!(typename(&recording), "ActionRejected");
}

#[test]
fn テイクの名前は空白を除いて付き_空で消える() {
    let b = bench("rec-rename");
    let take = b.take(&b.rows[0]);
    let rename = |take: &str, label: Value| {
        b.send(
            "rename_take",
            json!({ "operationId": operation_id(), "take": take, "label": label }),
        )
    };
    for (label, want) in [
        (json!("  明るめ "), json!("明るめ")),
        (json!("  "), Value::Null),
        (json!("本命"), json!("本命")),
        (Value::Null, Value::Null),
    ] {
        let renamed = rename(&take, label);
        assert_eq!(renamed["outcome"]["take"]["label"], want, "{renamed}");
    }
    for take in ["9999", "名"] {
        assert_eq!(typename(&rename(take, json!("無い"))), "ReferenceNotFound");
    }
}

#[test]
fn 録っているあいだも_台帳だけの意図は通る() {
    let b = bench("rec-while");
    let take = b.take(&b.rows[0]);
    b.start(&b.rows[1]);
    let runs = *b.f.recording.runs.lock().expect("毒されていないこと");
    let renamed = b.send(
        "rename_take",
        json!({ "operationId": operation_id(), "take": take, "label": "名" }),
    );
    assert_eq!(typename(&renamed), "TakeRenamed");
    let chosen = b.send(
        "order",
        json!({ "operationId": operation_id(), "mode": "SONG_BANK_FIRST" }),
    );
    assert_eq!(typename(&chosen), "RecordingOrderChosen");
    // 収録の状態を持つ側を通らない。
    assert_eq!(
        *b.f.recording.runs.lock().expect("毒されていないこと"),
        runs
    );
}

#[test]
fn ガイドのテンポは_範囲の外を断り_録っている途中は変えない() {
    let b = bench("rec-tempo");
    let set = |bpm: i32| {
        b.send(
            "tempo",
            json!({ "operationId": operation_id(), "bpm": bpm }),
        )
    };
    assert_eq!(set(90)["outcome"]["tempo"]["bpm"], 90);
    assert_eq!(b.read(&b.rows[0])["guideTempo"]["bpm"], 90);
    for bpm in [91, -1, 1000] {
        let refused = set(bpm);
        assert_eq!(refused["outcome"]["violations"][0]["field"], "bpm");
        assert_eq!(refused["receipt"]["commit"], "NOT_COMMITTED");
        assert_eq!(refused["receipt"]["revision"], b.revision());
    }
    b.start(&b.rows[0]);
    assert_eq!(typename(&set(120)), "ActionRejected");
    assert_eq!(b.read(&b.rows[0])["guideTempo"]["bpm"], 90);
}

#[test]
fn テンポを書けなければ_保存の枝で返し_元のまま() {
    let b = bench("rec-tempo-storage");
    let tempo = || b.read(&b.rows[0])["guideTempo"]["bpm"].clone();
    let before = tempo();
    for class in [Class::Storage, Class::TransientIo] {
        b.refuse("試験", class, Outcome::NotCommitted);
        let failed = b.send("tempo", json!({ "operationId": operation_id(), "bpm": 90 }));
        assert_eq!(typename(&failed), "StorageProblem", "{failed}");
        assert_eq!(failed["outcome"]["commit"], "NOT_COMMITTED");
        assert_eq!(tempo(), before);
    }
}

#[test]
fn 意図の種類をまたいで使い回した識別子は_当てずに断る() {
    let b = bench("rec-reused");
    let take = b.take(&b.rows[0]);
    let op = operation_id();
    let first = b.send("tempo", json!({ "operationId": op, "bpm": 90 }));
    let reused = b.send(
        "rename_take",
        json!({ "operationId": op, "take": take, "label": "名" }),
    );
    assert_eq!(typename(&reused), "OperationIdReused");
    assert_eq!(reused["receipt"]["revision"], first["receipt"]["revision"]);
    let row = b.read(&b.rows[0])["row"].clone();
    assert_eq!(row["takes"]["items"][0]["label"], Value::Null);
}
