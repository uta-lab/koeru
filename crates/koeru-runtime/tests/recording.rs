//! 収録の手順と読みを、本物のプロジェクトと SQLite（WAL）で確かめる。 マイクの側だけ
//! 代わりを置く（[`Fake`]）。
//!
//! 本物の排出スレッドとファイルの確定まで通すのは `koeru-app` の `tests/take_protocol.rs`。
//! ここは、入力の側の1手ごとに、台帳に何が載っているかを読みの側から見る。

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use koeru_core::db::{Answer, CaptureId, IntentState, OperationId, SessionSnapshot, Take};
use koeru_core::inventory::UnitSet;
use koeru_core::order::Mode;
use koeru_core::project::{Library, Manifest, Method, ProjectDir};
use koeru_core::reclist::generate_single;
use koeru_core::song::{Note, Provenance, Song};
use koeru_failure::Failure as _;
use koeru_formats::wav::{MASTER_RATE_HZ, write_master_header};
use koeru_runtime::ProjectRuntime;
use koeru_runtime::recording::{
    self, ActiveCapture, Finished, Setup, TakeError, TakePort, Written,
};

fn tmp(tag: &str) -> PathBuf {
    use std::sync::atomic::{AtomicU32, Ordering};
    static N: AtomicU32 = AtomicU32::new(0);
    let n = N.fetch_add(1, Ordering::Relaxed);
    let d = std::env::temp_dir().join(format!(
        "koeru-runtime-recording-{}-{tag}-{n}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).expect("一時ディレクトリを作れること");
    d
}

fn new_project(tag: &str) -> ProjectDir {
    let lib = Library::open(tmp(tag)).expect("開けること");
    let dir = lib
        .create(&Manifest {
            display_name: "テスト用の音源".to_owned(),
            method: Method::Single,
            item_count: 5,
            derived_from: None,
            preset_id: None,
            inventory_version: None,
        })
        .expect("作れること");
    koeru_core::db::Ledger::open(dir.db_path()).expect("台帳を作れること");
    dir
}

/// 入力の側の手。 どこで落とすかを選ぶ。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Step {
    Mark,
    Room,
    Begin,
    Hold,
    Open,
    Finalize,
    Settle,
}

#[derive(Debug, thiserror::Error)]
enum FakeError {
    #[error(transparent)]
    Take(#[from] TakeError),
    #[error("代わりが断った")]
    Refused(Step),
    #[error("何も確定していない")]
    NotCommitted(#[source] Box<Self>),
}

/// マイク・排出スレッド・状態機械の代わり。
struct Fake {
    runtime: Arc<ProjectRuntime>,
    active: Option<ActiveCapture<PathBuf>>,
    fail_at: Option<Step>,
    valid: bool,
    /// 手ごとに、そのとき読みの側から見えた `(予定の状態, 確定したテイクの数)`。
    seen: Vec<(Step, Option<IntentState>, usize)>,
    /// `begin` が受け取った起点。
    from: Option<u64>,
}

impl Fake {
    fn note(&mut self, step: Step) -> Result<(), FakeError> {
        let (intent, takes) = {
            let session = self
                .runtime
                .read(self.runtime.lease())
                .expect("手の途中でも読めること");
            (
                session.active_capture().expect("読めること"),
                session
                    .recording()
                    .expect("読めること")
                    .rows()
                    .iter()
                    .map(|r| r.takes.len())
                    .sum(),
            )
        };
        self.seen.push((step, intent.map(|i| i.state), takes));
        if self.fail_at == Some(step) {
            return Err(FakeError::Refused(step));
        }
        Ok(())
    }
}

fn part(path: &Path) -> PathBuf {
    path.with_extension("wav.part")
}

impl TakePort for Fake {
    /// 書きかけの、確定したあとの場所。
    type Guard = PathBuf;
    type Facts = ();
    type Error = FakeError;

    fn active(&self) -> Option<&ActiveCapture<PathBuf>> {
        self.active.as_ref()
    }

    fn mark(&mut self) -> Result<u64, FakeError> {
        self.note(Step::Mark)?;
        Ok(1234)
    }

    fn play_tone_reference(&mut self, _tone: i32) -> Result<(), FakeError> {
        Ok(())
    }

    fn ensure_room(&mut self) -> Result<(), FakeError> {
        self.note(Step::Room)
    }

    fn begin(&mut self, path: PathBuf, from: u64) -> Result<PathBuf, FakeError> {
        self.note(Step::Begin)?;
        self.from = Some(from);
        fs::create_dir_all(path.parent().expect("親がある")).expect("作れること");
        fs::write(part(&path), b"part").expect("書けること");
        Ok(path)
    }

    fn hold(&mut self, active: ActiveCapture<PathBuf>) {
        self.note(Step::Hold).expect("ここでは落とさない");
        self.active = Some(active);
    }

    fn ensure_open(&self) -> Result<(), FakeError> {
        if self.fail_at == Some(Step::Open) {
            return Err(FakeError::Refused(Step::Open));
        }
        Ok(())
    }

    fn finalize(&mut self) -> Result<Written<()>, FakeError> {
        let path = self.active.take().expect("録音中").guard;
        self.note(Step::Finalize)?;
        fs::rename(part(&path), &path).expect("確定できること");
        Ok(Written {
            frames: 44_100,
            valid: self.valid,
            facts: (),
        })
    }

    fn settle(&mut self) -> Result<(), FakeError> {
        self.note(Step::Settle)
    }

    fn not_committed(e: FakeError) -> FakeError {
        FakeError::NotCommitted(Box::new(e))
    }
}

struct Bench {
    runtime: Arc<ProjectRuntime>,
    port: Fake,
    session: i32,
    rows: Vec<String>,
}

fn bench(tag: &str) -> Bench {
    let runtime = ProjectRuntime::open(new_project(tag)).expect("開けること");
    let (session, rows) = {
        let mut w = runtime.writer(runtime.lease()).expect("書ける");
        let list = generate_single(UnitSet::Core, 5).expect("生成できる");
        w.install_reclist(&list, 60).expect("書き込める");
        let session = w
            .start_session(&SessionSnapshot {
                started_at: "2026-09-28T00:00:00Z".into(),
                device_id: "test".into(),
                sample_rate_hz: 48_000,
                channels: 1,
                effects_state: "clean".into(),
                route: "test".into(),
                source_channel: 0,
                master_rate_hz: 44_100,
                resampler: "test".into(),
                upstream_conversion: "unknown".into(),
            })
            .expect("始められる");
        (session, list.into_iter().map(|r| r.id).collect())
    };
    let port = Fake {
        runtime: Arc::clone(&runtime),
        active: None,
        fail_at: None,
        valid: true,
        seen: Vec::new(),
        from: None,
    };
    Bench {
        runtime,
        port,
        session,
        rows,
    }
}

impl Bench {
    fn start(&mut self) -> Result<CaptureId, FakeError> {
        let runtime = Arc::clone(&self.runtime);
        runtime.start_take(
            runtime.lease(),
            &mut self.port,
            self.session,
            &self.rows[0].clone(),
        )
    }

    fn finish(
        &mut self,
        operation: &OperationId,
        capture: &CaptureId,
    ) -> Result<Finished<()>, FakeError> {
        let runtime = Arc::clone(&self.runtime);
        runtime.finish_take(runtime.lease(), &mut self.port, operation, capture)
    }

    /// 台帳の予定の状態と、テイク。
    fn ledger(&self) -> (Vec<IntentState>, Vec<Take>) {
        let mut w = self.runtime.writer(self.runtime.lease()).expect("書ける");
        let intents = w.intents().expect("読める");
        (
            intents.into_iter().map(|i| i.state).collect(),
            w.takes_of(&self.rows[0]).expect("読める"),
        )
    }

    fn receipts(&self) -> usize {
        let mut w = self.runtime.writer(self.runtime.lease()).expect("書ける");
        w.receipts().expect("読める").len()
    }

    /// 音声の置き場所にあるファイル。
    fn files(&self) -> Vec<String> {
        let Ok(dir) = fs::read_dir(self.runtime.dir().audio_dir()) else {
            return Vec::new();
        };
        let mut names: Vec<String> = dir
            .map(|e| {
                let name = e.expect("読める").file_name();
                name.to_string_lossy().into_owned()
            })
            .collect();
        names.sort();
        names
    }

    fn wav(&self) -> String {
        format!("{}_1.wav", self.rows[0])
    }
}

// ## 開始

#[test]
fn 起点を最初に取り_予定を書いてから書きかけを開く() {
    let mut b = bench("start");
    b.start().expect("始められること");

    assert_eq!(
        b.port.seen,
        vec![
            (Step::Mark, None, 0),
            (Step::Room, None, 0),
            (Step::Begin, Some(IntentState::Open), 0),
            (Step::Hold, Some(IntentState::Open), 0),
        ],
        "起点は台帳より先に取り、書きかけを開くときには予定が載っていること（`REQ-GDEXJ3`）"
    );
    assert_eq!(b.port.from, Some(1234), "取った起点をそのまま渡すこと");
    assert_eq!(b.files(), vec![format!("{}.part", b.wav())]);
}

#[test]
fn 予定より前で断られたら_台帳にもファイルにも何も残らない() {
    for step in [Step::Mark, Step::Room] {
        let mut b = bench("before-intent");
        b.port.fail_at = Some(step);
        assert!(matches!(b.start(), Err(FakeError::Refused(s)) if s == step));
        assert_eq!(b.ledger(), (vec![], vec![]), "{step:?}");
        assert!(b.files().is_empty(), "{step:?}");
    }
}

#[test]
fn 書きかけを開けなければ_予定に放棄の印が付き_次を始められる() {
    let mut b = bench("begin");
    b.port.fail_at = Some(Step::Begin);
    assert!(matches!(b.start(), Err(FakeError::Refused(Step::Begin))));
    assert_eq!(b.ledger().0, vec![IntentState::Abandoned]);
    assert!(b.port.active.is_none(), "録音中として持たないこと");

    b.port.fail_at = None;
    b.start().expect("次を始められること");
    assert_eq!(
        b.ledger().0,
        vec![IntentState::Abandoned, IntentState::Open]
    );
}

/// 録音中かどうかを `mark` の断りだけに頼らない。 この代わりの `mark` は録音中でも通す。
#[test]
fn 録っている間に始めても_録っている予定に印を付けない() {
    let mut b = bench("live");
    let capture = b.start().expect("始められること");
    let e = b.start().expect_err("次を始められないこと");
    assert!(
        matches!(&e, FakeError::Take(t) if t.code() == "ledger.capture_already_open"),
        "{e:?}"
    );
    assert_eq!(b.ledger().0, vec![IntentState::Open]);

    let got = b
        .finish(&OperationId::generate(), &capture)
        .expect("確定できること");
    assert!(matches!(got, Finished::Committed { .. }));
    assert_eq!(b.ledger().0, vec![IntentState::Committed]);
}

#[test]
fn 知らない行では_起点を取るだけで終わる() {
    let mut b = bench("unknown-row");
    b.rows[0] = "無い行".to_owned();
    assert!(matches!(b.start(), Err(FakeError::Take(_))));
    assert_eq!(b.port.seen, vec![(Step::Mark, None, 0)]);
    assert!(b.files().is_empty());
}

// ## 確定

#[test]
fn ファイルを確定し_状態機械を進めてから_台帳に載せる() {
    let mut b = bench("finish");
    let capture = b.start().expect("始められること");
    b.port.seen.clear();
    let op = OperationId::generate();
    let done = b.finish(&op, &capture).expect("確定できること");

    let Finished::Committed {
        receipt, row_id, ..
    } = done
    else {
        panic!("確定すること: {done:?}");
    };
    assert_eq!(
        b.port.seen,
        vec![
            (Step::Finalize, Some(IntentState::Open), 0),
            (Step::Settle, Some(IntentState::Open), 0),
        ],
        "台帳に載るのは最後（`DEC-HJJJT1`）"
    );
    let (intents, takes) = b.ledger();
    assert_eq!(intents, vec![IntentState::Committed]);
    assert_eq!(row_id, b.rows[0]);
    assert_eq!(takes.len(), 1);
    assert_eq!(takes[0].id, receipt.take_id);
    assert_eq!(b.receipts(), 1);
    assert_eq!(b.files(), vec![b.wav()]);
}

/// どの段で落ちても、前の段のものだけが残り、予定は録音中のまま残らない。
#[test]
fn 確定の途中で落ちたら_残ったものに合う印が付く() {
    let cases = [
        // ファイルを確定できない。 書きかけだけがある。
        (Step::Finalize, IntentState::Partial, ".part"),
        // ファイルは確定したが、台帳に載らない（`OBL-1Z8DAG`）。
        (Step::Settle, IntentState::Orphaned, ""),
    ];
    for (step, state, suffix) in cases {
        let mut b = bench("finish-fails");
        let capture = b.start().expect("始められること");
        b.port.fail_at = Some(step);
        let e = b
            .finish(&OperationId::generate(), &capture)
            .expect_err("落ちること");
        assert!(
            matches!(e, FakeError::NotCommitted(_)),
            "何も確定していないと言うこと: {e:?}"
        );
        assert_eq!(b.ledger(), (vec![state], vec![]), "{step:?}");
        assert_eq!(b.receipts(), 0, "{step:?}");
        assert_eq!(b.files(), vec![format!("{}{suffix}", b.wav())], "{step:?}");

        b.port.fail_at = None;
        b.start().expect("次を始められること");
    }
}

#[test]
fn 入力が閉じていれば_録音中の予定に触らずに断る() {
    let mut b = bench("not-open");
    let capture = b.start().expect("始められること");
    b.port.fail_at = Some(Step::Open);
    let e = b.finish(&OperationId::generate(), &capture);
    assert!(matches!(e, Err(FakeError::Refused(Step::Open))));
    assert_eq!(b.ledger().0, vec![IntentState::Open]);
}

#[test]
fn 送り直しには_録音が止まっていても受領証で答える() {
    let mut b = bench("retry");
    let first = b.start().expect("始められること");
    let op = OperationId::generate();
    b.finish(&op, &first).expect("確定できること");
    b.port.seen.clear();

    let again = b.finish(&op, &first).expect("答えること");
    assert!(matches!(again, Finished::Answered(Answer::Replayed(_))));

    let second = b.start().expect("始められること");
    b.port.seen.clear();
    let reused = b.finish(&op, &second).expect("答えること");
    assert!(matches!(
        reused,
        Finished::Answered(Answer::OperationIdReused(_))
    ));
    assert!(b.port.seen.is_empty(), "入力の側に触らないこと");
    assert_eq!(b.ledger().1.len(), 1, "テイクが増えないこと");
}

/// 同じ音源を開いた、別のアプリの代わり。 `b` が録り始める前に開いておく。
fn another(b: &Bench) -> Bench {
    let runtime = ProjectRuntime::open(b.runtime.dir().clone()).expect("開けること");
    Bench {
        port: Fake {
            runtime: Arc::clone(&runtime),
            active: None,
            fail_at: None,
            valid: true,
            seen: Vec::new(),
            from: None,
        },
        runtime,
        session: b.session,
        rows: b.rows.clone(),
    }
}

#[test]
fn 持っていない録音は_復旧の口へ回し_何も書かない() {
    let mut b = bench("not-mine");
    let mut other = another(&b);
    let capture = b.start().expect("始められること");
    let got = other
        .finish(&OperationId::generate(), &capture)
        .expect("答えること");
    assert!(matches!(got, Finished::RecoveryRequired));
    assert_eq!(b.ledger().0, vec![IntentState::Open], "何も書かないこと");
}

#[test]
fn 別の実行時が録っている間は断り_録っているほうは確定できる() {
    let mut b = bench("two");
    let mut other = another(&b);
    // 自分の予定を一度持ったあとでも、相手の予定と取り違えない。
    let own = other.start().expect("始められること");
    other
        .finish(&OperationId::generate(), &own)
        .expect("確定できること");

    let capture = b.start().expect("始められること");
    let (before, files) = (b.ledger(), b.files());
    let e = other.start().expect_err("始められないこと");
    assert!(
        matches!(&e, FakeError::Take(t) if t.code() == "ledger.capture_already_open"),
        "{e:?}"
    );
    assert_eq!((b.ledger(), b.files()), (before, files));

    let got = b
        .finish(&OperationId::generate(), &capture)
        .expect("確定できること");
    assert!(matches!(got, Finished::Committed { .. }));
    assert_eq!(b.ledger().1.len(), 2);
}

#[test]
fn 印を付けられずに残った自分の録音は_復旧の口へ回し_印を付ける() {
    let mut b = bench("recovery");
    let capture = b.start().expect("始められること");
    // 止めたときに印を付けられなかったのと同じ。 予定は残っているが、録っている側は知らない。
    b.port.active = None;
    for _ in 0..2 {
        let got = b
            .finish(&OperationId::generate(), &capture)
            .expect("答えること");
        assert!(matches!(got, Finished::RecoveryRequired));
        assert_eq!(
            b.ledger(),
            (vec![IntentState::Partial], vec![]),
            "録音中のまま残さず、テイクにもしないこと"
        );
        assert_eq!(b.files(), vec![format!("{}.part", b.wav())]);
    }
    assert_eq!(b.receipts(), 0);
}

#[test]
fn 取りこぼしたテイクは無効で載り_採用を動かさない() {
    let mut b = bench("invalid");
    let capture = b.start().expect("始められること");
    b.port.valid = false;
    b.finish(&OperationId::generate(), &capture)
        .expect("確定できること");
    let (_, takes) = b.ledger();
    assert!(takes[0].invalid, "無効として載ること（`REQ-H70YXC`）");
    let session = b.runtime.read(b.runtime.lease()).expect("読める");
    let facet = session.recording().expect("読める");
    assert_eq!(facet.row(&b.rows[0]).expect("ある").adopted, None);
}

// ## 録る順

#[test]
fn 読みは自動の移行を済ませた順を返すが_台帳に書かない() {
    let b = bench("order");
    let rt = &b.runtime;
    let stored = || {
        let mut w = rt.writer(rt.lease()).expect("書ける");
        (
            w.recording_order().expect("読める"),
            w.revision().expect("読める"),
        )
    };
    // 曲バンクが空なので、被覆効率へ移る条件が満ちている（`REQ-H7KYYF` の (a)）。
    let before = stored();
    assert_eq!(before.0, (Mode::SongBankFirst, false));

    let read = rt
        .read(rt.lease())
        .expect("読める")
        .recording_order()
        .expect("並べられる");
    assert_eq!(read.mode, Mode::CoverageEfficiency);
    assert_eq!(stored(), before, "読みは書かないこと");

    let preset = koeru_runtime::subbank::preset_of(&rt.dir().read_manifest().expect("読める"));
    let settled = {
        let mut w = rt.writer(rt.lease()).expect("書ける");
        let rules = koeru_runtime::voice::rules_of(&mut *w, preset.set).expect("読める");
        recording::settle_order(&mut w, &Setup { preset, rules }).expect("並べられる")
    };
    assert_eq!(*read, settled, "読みと書き手の側で同じ順になること");
    assert_eq!(
        stored().0,
        (Mode::CoverageEfficiency, false),
        "移ったことは残し、本人が選んだことにはしないこと"
    );
    assert_eq!(settled.rows(None).count(), b.rows.len());
}

/// 1音の曲をバンクへ足す。
fn add_song(b: &Bench, id: &str, lyric: &str) {
    let song = Song {
        title: "試験".to_owned(),
        notes: vec![Note {
            lyric: lyric.to_owned(),
            midi: 60,
            ticks: 480,
            rest_ticks: 0,
        }],
        provenance: Provenance {
            source: "試験".to_owned(),
            license: "試験".to_owned(),
        },
        tempo_bpm: 120.0,
        default_portamento_ms: 0.0,
        transpose: 0,
    };
    let mut w = b.runtime.writer(b.runtime.lease()).expect("書ける");
    w.put_song(id, &song, false, "2026-09-28T00:00:00Z")
        .expect("書けること");
}

fn mode_read(b: &Bench) -> Mode {
    let session = b.runtime.read(b.runtime.lease()).expect("読める");
    session.recording_order().expect("並べられる").mode
}

#[test]
fn 曲に要る音を録り終えたら_そのあと曲を足しても録る順は戻らない() {
    let mut b = bench("order-after-take");
    // 1行目は「あ い う え お」。
    add_song(&b, "short", "い");
    assert_eq!(mode_read(&b), Mode::SongBankFirst);

    let capture = b.start().expect("始められること");
    b.finish(&OperationId::generate(), &capture)
        .expect("確定できること");
    assert_eq!(mode_read(&b), Mode::CoverageEfficiency);

    add_song(&b, "next", "か");
    assert_eq!(
        mode_read(&b),
        Mode::CoverageEfficiency,
        "曲を足しても自動では戻さないこと（`REQ-H7KYYF`）"
    );
    let mut w = b.runtime.writer(b.runtime.lease()).expect("書ける");
    assert!(
        !w.recording_order().expect("読める").1,
        "本人が選んだことにはしないこと"
    );
}

#[test]
fn 曲の無い音源を開いたら_1曲目を足しても被覆効率のまま() {
    let b = bench("order-after-open");
    koeru_runtime::opening::prepare(&b.runtime, UnitSet::Core).expect("支度できること");
    add_song(&b, "first", "か");
    assert_eq!(mode_read(&b), Mode::CoverageEfficiency);
}

// ## 窓

/// 前半が無音、後半が 0.5 の1秒。
fn put_master(b: &Bench) {
    let rate = MASTER_RATE_HZ as usize;
    let mut bytes = Vec::new();
    write_master_header(&mut bytes, MASTER_RATE_HZ, rate as u64 * 4).expect("書ける");
    for i in 0..rate {
        let v = if i < rate / 2 { 0.0_f32 } else { 0.5 };
        bytes.extend_from_slice(&v.to_le_bytes());
    }
    fs::write(b.runtime.dir().audio_dir().join(b.wav()), bytes).expect("書ける");
}

fn take(b: &mut Bench) -> Take {
    let capture = b.start().expect("始められること");
    b.finish(&OperationId::generate(), &capture)
        .expect("確定できること");
    put_master(b);
    b.ledger().1.remove(0)
}

#[test]
fn 波形の窓は範囲だけを返し_段は一度だけ積む() {
    let mut b = bench("waveform");
    let take = take(&mut b);
    let rt = &b.runtime;
    let peak = |from, to| {
        let window = rt.waveform_window(&take, from, to, 16).expect("読める");
        assert!(!window.is_empty() && window.len() <= 16);
        window.iter().fold(0.0_f32, |m, v| m.max(v.max))
    };
    assert_eq!(rt.cached_waveforms().expect("読める"), 0);
    assert!(peak(0.0, 400.0).abs() < f32::EPSILON, "前半は無音");
    assert!((peak(600.0, 1000.0) - 0.5).abs() < 1e-3, "後半は音がある");
    assert!(
        (peak(-100.0, 1000.0) - 0.5).abs() < 1e-3,
        "負の位置は先頭から"
    );
    assert_eq!(rt.cached_waveforms().expect("読める"), 1);

    fs::remove_file(rt.dir().root().join(&take.rel_path)).expect("消せる");
    assert!(
        (peak(600.0, 1000.0) - 0.5).abs() < 1e-3,
        "積んだ段から返すこと"
    );
}

#[test]
fn 読めないテイクの窓は_失敗を分類して返す() {
    let mut b = bench("missing");
    let take = take(&mut b);
    let rt = &b.runtime;
    fs::remove_file(rt.dir().root().join(&take.rel_path)).expect("消せる");
    let e = rt
        .waveform_window(&take, 0.0, 100.0, 16)
        .expect_err("読めないこと");
    assert_eq!(e.code(), "wav.io_failed");
    assert!(rt.spectrogram_window(&take, 0.0, 100.0, 16, 16).is_err());
}

#[test]
fn スペクトログラムの窓は_頼んだ大きさで返す() {
    let mut b = bench("spectrogram");
    let take = take(&mut b);
    let s = b
        .runtime
        .spectrogram_window(&take, 0.0, 1000.0, 20, 32)
        .expect("読める");
    assert_eq!((s.columns, s.rows), (20, 32));
}
