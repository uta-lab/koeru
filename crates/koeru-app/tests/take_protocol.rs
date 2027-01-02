//! テイクの開始と確定が、どの順で台帳とファイルへ書くか（`DEC-HJJJT1`、`DEC-D5XY1C`、
//! `project-storage.fsl`）。
//!
//! 順は、段ごとに落として、何が残って何が残らないかで見る。 前の段のものだけが残り、
//! 次の段のものが無ければ、その順で書いている。
//!
//! 排出スレッド・ファイルの確定・台帳は本物を通す。 代わりを置くのは OS のストリームだけで、
//! 音はリングへ流す（`Studio::test_open_input`）。
//!
//! `Studio::open` は MFA のモデルを読むので、書いていない OS 向けの組み立てでは
//! `tests/device_loss.rs` と同じくモジュールごと外す（`DEC-281C1R`）。

#![cfg(all(target_os = "macos", not(koeru_force_unsupported_backend)))]
#![cfg(feature = "test-hooks")]

#[path = "support/stream.rs"]
mod stream;
mod support;

/// 空きが無くなったあとの、次の録音。
#[path = "take_protocol/disk_full.rs"]
mod disk_full;
/// 同じ手順を、画面と同じ IPC から当てる。
#[path = "take_protocol/graphql.rs"]
mod graphql;
/// 録っているあいだの購読。
#[path = "take_protocol/observe.rs"]
mod observe;

use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use diesel::prelude::*;
use diesel::sqlite::SqliteConnection;
use koeru_app_lib::Studio;
use koeru_app_lib::capture_lease::CountedSource;
use koeru_app_lib::error::FailureOutcome;
use koeru_app_lib::pump::PREROLL_MS;
use koeru_app_lib::studio::Finish;
use koeru_audio::DeviceId;
use koeru_audio::ring::Producer;
use koeru_core::db::{Answer, CaptureId, NewIntent, OperationId};

/// マイクの代わり。 落とすまで流し続ける——末尾の延長はフレームで数えるので、流れが
/// 止まると確定しない。
struct Mic {
    feeding: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
    source: CountedSource,
}

impl Mic {
    fn start((mut tx, source): (Producer, CountedSource)) -> Self {
        let feeding = Arc::new(AtomicBool::new(true));
        let thread = std::thread::spawn({
            let (feeding, source) = (Arc::clone(&feeding), source.clone());
            move || {
                // 実時間とほぼ同じ速さ。 本物のマイクと同じく、入らなかったぶんは取りこぼしとして
                // 数える。 リングに収まらないほど排出が遅れれば、テイクが無効になって表に出る。
                let chunk = [0.1_f32; 512];
                while feeding.load(Ordering::Acquire) {
                    if tx.push_or_drop(&chunk) < chunk.len() {
                        source.drop_out();
                    }
                    source.advance(chunk.len() as u64);
                    std::thread::sleep(Duration::from_millis(11));
                }
            }
        });
        Self {
            feeding,
            thread: Some(thread),
            source,
        }
    }
}

impl Drop for Mic {
    fn drop(&mut self) {
        self.feeding.store(false, Ordering::Release);
        if let Some(t) = self.thread.take() {
            t.join().expect("止まること");
        }
    }
}

struct Bench {
    library: PathBuf,
    studio: Studio,
    mic: Mic,
    row: String,
}

fn bench(tag: &str) -> Bench {
    let library =
        std::env::temp_dir().join(format!("koeru-take-protocol-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&library);
    let mut studio = Studio::open(library.clone()).expect("ライブラリを開けること");
    let id = studio.create_project("収録の試験").expect("作れること");
    studio.open_project(id).expect("開けること");
    with_mic(library, studio)
}

/// 入力を開いて、遡れるだけ溜まるのを待つ。
fn with_mic(library: PathBuf, mut studio: Studio) -> Bench {
    let row = studio.rows_with_takes().expect("行を引けること")[0]
        .row_id
        .clone();
    let mic = Mic::start(
        studio
            .test_open_input(&DeviceId::new("試験のマイク"))
            .expect("入力を開けること"),
    );
    let deadline = Instant::now() + Duration::from_secs(30);
    while studio.preroll_ms() < PREROLL_MS {
        assert!(Instant::now() < deadline, "プリロールが溜まらない");
        std::thread::sleep(Duration::from_millis(1));
    }
    Bench {
        library,
        studio,
        mic,
        row,
    }
}

/// 台帳とファイルに、いま何があるか。
#[derive(Debug, PartialEq, Eq)]
struct Trace {
    /// `audio/` の下の WAV と書きかけ。
    files: Vec<String>,
    /// 予定の状態と、テイクになったか。 書いた順。
    intents: Vec<(String, bool)>,
    /// `(世代, 有効か, 採用しているか)`。
    takes: Vec<(i32, bool, bool)>,
}

impl Bench {
    fn root(&self) -> PathBuf {
        let runtime = self.studio.runtime().expect("開いていること");
        runtime.dir().root().to_path_buf()
    }

    fn trace(&self) -> Trace {
        let runtime = self.studio.runtime().expect("開いていること");
        let mut ledger = runtime.writer(runtime.lease()).expect("書き手を取れること");
        let intents = ledger
            .intents()
            .expect("予定を読めること")
            .into_iter()
            .map(|i| (i.state.as_str().to_owned(), i.take_id.is_some()))
            .collect();
        let row = ledger
            .rows_with_takes()
            .expect("行を読めること")
            .into_iter()
            .find(|r| r.row_id == self.row)
            .expect("行があること");
        let takes = row
            .takes
            .iter()
            .map(|t| (t.generation, !t.invalid, row.adopted == Some(t.id)))
            .collect();
        let mut files = Vec::new();
        list(&runtime.dir().audio_dir(), &mut files);
        files.sort();
        Trace {
            files,
            intents,
            takes,
        }
    }

    fn capture(&self) -> CaptureId {
        let runtime = self.studio.runtime().expect("開いていること");
        let mut ledger = runtime.writer(runtime.lease()).expect("書き手を取れること");
        let intents = ledger.intents().expect("予定を読めること");
        intents.last().expect("予定があること").capture.clone()
    }

    fn start(&mut self) -> CaptureId {
        let row = self.row.clone();
        self.studio.start_take_for(&row).expect("始められること");
        self.capture()
    }

    /// `takes` へ足す・`table` へ足すのを断らせる。 解くと戻る。
    fn refuse_insert(&self, table: &str) {
        self.sql(&format!(
            "CREATE TRIGGER refuse BEFORE INSERT ON {table} BEGIN SELECT RAISE(ABORT, 'x'); END"
        ));
    }

    fn allow_insert(&self) {
        self.sql("DROP TRIGGER refuse");
    }

    fn sql(&self, statement: &str) {
        let db = self.root().join("project.db");
        let mut conn = SqliteConnection::establish(&db.to_string_lossy()).expect("開けること");
        diesel::sql_query("PRAGMA busy_timeout = 5000")
            .execute(&mut conn)
            .expect("設定できること");
        diesel::sql_query(statement)
            .execute(&mut conn)
            .expect("実行できること");
    }

    fn wav(&self, generation: i32) -> String {
        format!("{}_{generation}.wav", self.row)
    }

    fn answer(&self, op: &OperationId, capture: &CaptureId) -> Option<Answer> {
        let runtime = self.studio.runtime().expect("開いていること");
        let mut ledger = runtime.writer(runtime.lease()).expect("書き手を取れること");
        ledger.answer_retry(op, capture).expect("読めること")
    }
}

fn list(dir: &Path, out: &mut Vec<String>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries {
        let path = entry.expect("読めること").path();
        let name = path
            .file_name()
            .expect("名前があること")
            .to_string_lossy()
            .into_owned();
        if path.is_dir() {
            list(&path, out);
        } else if name.contains(".wav") {
            out.push(name);
        }
    }
}

fn intent(state: &str, take: bool) -> (String, bool) {
    (state.to_owned(), take)
}

#[test]
fn 始めると予定が開き_書きかけだけがある() {
    let mut b = bench("start");
    b.start();
    assert_eq!(
        b.trace(),
        Trace {
            files: vec![format!("{}.part", b.wav(1))],
            intents: vec![intent("open", false)],
            takes: vec![],
        }
    );
}

#[test]
fn 確定すると_wav_と予定とテイクと受領証が揃い_送り直しで増えない() {
    let mut b = bench("commit");
    let capture = b.start();
    let op = OperationId::generate();
    let done = b
        .studio
        .finish_capture(&op, &capture)
        .expect("確定できること");
    let Finish::Committed { receipt, .. } = done else {
        panic!("確定すること: {done:?}");
    };
    let want = Trace {
        files: vec![b.wav(1)],
        intents: vec![intent("committed", true)],
        takes: vec![(1, true, true)],
    };
    assert_eq!(b.trace(), want);
    assert_eq!(
        b.answer(&op, &capture),
        Some(Answer::Replayed(receipt.clone()))
    );
    let again = b.studio.finish_capture(&op, &capture).expect("答えること");
    assert!(matches!(again, Finish::Answered(Answer::Replayed(r)) if r == receipt));
    assert_eq!(b.trace(), want);
}

#[test]
fn 取りこぼしたテイクは無効で載り_採用は前のまま() {
    let mut b = bench("dropout");
    let first = b.start();
    b.studio
        .finish_capture(&OperationId::generate(), &first)
        .expect("確定できること");

    let second = b.start();
    b.mic.source.drop_out();
    let done = b
        .studio
        .finish_capture(&OperationId::generate(), &second)
        .expect("確定できること");
    let Finish::Committed { result, .. } = done else {
        panic!("確定すること: {done:?}");
    };
    assert!(result.invalidated);
    assert_eq!(result.dropped, 1);
    assert_eq!(
        b.trace(),
        Trace {
            files: vec![b.wav(1), b.wav(2)],
            intents: vec![intent("committed", true), intent("committed", true)],
            takes: vec![(1, true, true), (2, false, false)],
        }
    );
}

#[test]
fn 予定を書けなければ_ファイルに触らない() {
    let mut b = bench("declare");
    let runtime = b.studio.runtime().expect("開いていること");
    let row = b.row.clone();
    runtime
        .writer(runtime.lease())
        .expect("書き手を取れること")
        .declare_capture(&NewIntent {
            capture: &CaptureId::generate(),
            row_id: &row,
            session_id: b.studio.test_session_id().expect("読めること"),
            rel_path: "audio/別の録音.wav",
            declared_at: "2000-01-01T00:00:00Z",
        })
        .expect("予定を書けること");
    let before = b.trace();

    let e = b.studio.start_take_for(&row).expect_err("始められないこと");
    assert_eq!(e.code, "ledger.capture_already_open");
    assert_eq!(b.trace(), before);
}

#[test]
fn 台帳を書けなければ_ファイルに触らない() {
    let mut b = bench("declare-refused");
    let row = b.row.clone();
    b.refuse_insert("capture_intents");
    let before = b.trace();

    let e = b.studio.start_take_for(&row).expect_err("始められないこと");
    assert_eq!(e.code, "ledger.db_failed");
    assert_eq!(b.trace(), before);

    b.allow_insert();
    b.start();
}

#[test]
fn 知らない行では_予定もファイルも作らない() {
    let mut b = bench("unknown-row");
    b.studio
        .start_take_for("無い行")
        .expect_err("始められないこと");
    assert_eq!(
        b.trace(),
        Trace {
            files: vec![],
            intents: vec![],
            takes: vec![],
        }
    );
}

#[test]
fn 予定のあとで始められなければ_放棄の印が付き_次を始められる() {
    let mut b = bench("refused-start");
    b.studio.test_forget_session();
    let row = b.row.clone();
    b.studio
        .start_take_for(&row)
        .expect_err("状態機械が断ること");
    let abandoned = Trace {
        files: vec![],
        intents: vec![intent("abandoned", false)],
        takes: vec![],
    };
    assert_eq!(b.trace(), abandoned);

    // マイクを開き直せば録れる。 残った予定が次の予定を塞がない。
    b.mic = Mic::start(
        b.studio
            .test_open_input(&DeviceId::new("試験のマイク"))
            .expect("入力を開けること"),
    );
    b.start();
    assert_eq!(b.trace().intents[1], intent("open", false));
}

#[test]
fn 書きかけを開けなければ_放棄の印が付く() {
    let mut b = bench("refused-open");
    let audio = b.root().join("audio");
    std::fs::create_dir_all(&audio).expect("作れること");
    writable(&audio, false);
    let row = b.row.clone();
    let result = b.studio.start_take_for(&row);
    writable(&audio, true);
    let e = result.expect_err("開けないこと");
    assert_eq!(e.code, "wav.io_failed");
    assert_eq!(
        b.trace(),
        Trace {
            files: vec![],
            intents: vec![intent("abandoned", false)],
            takes: vec![],
        }
    );
}

/// 書きかけを作る前に落ちても、作ってから頭を書けずに落ちても、録音は始まっていない。
#[test]
fn 始められなかったあと_入力を開き直さなくても次を録れる() {
    let mut b = bench("start-again");
    let row = b.row.clone();
    let audio = b.root().join("audio");
    std::fs::create_dir_all(&audio).expect("作れること");

    writable(&audio, false);
    let unopened = b.studio.start_take_for(&row);
    writable(&audio, true);
    assert_eq!(unopened.expect_err("開けないこと").code, "wav.io_failed");

    b.studio.test_fill_disk(true);
    let unwritten = b.studio.start_take_for(&row);
    b.studio.test_fill_disk(false);
    assert_eq!(unwritten.expect_err("書けないこと").code, "wav.io_failed");

    let capture = b.start();
    b.studio
        .finish_capture(&OperationId::generate(), &capture)
        .expect("確定できること");
    assert_eq!(b.trace().takes, [(1, true, true)]);
}

fn writable(dir: &Path, yes: bool) {
    let mode = if yes { 0o755 } else { 0o555 };
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(mode))
        .expect("権限を変えられること");
}

#[test]
fn ファイルを確定できなければ_台帳に載せず_書きかけの印が付く() {
    let mut b = bench("finalize");
    let capture = b.start();
    let audio = b.root().join("audio");
    writable(&audio, false);
    let op = OperationId::generate();
    let result = b.studio.finish_capture(&op, &capture);
    writable(&audio, true);

    let e = result.expect_err("確定できないこと");
    assert_eq!(e.outcome, FailureOutcome::NotCommitted);
    assert_eq!(
        b.trace(),
        Trace {
            files: vec![format!("{}.part", b.wav(1))],
            intents: vec![intent("partial", false)],
            takes: vec![],
        }
    );
    assert_eq!(b.answer(&op, &capture), None, "受領証は無い");

    // 入力を開き直さなくても、次を録れる。
    let next = b.start();
    b.studio
        .finish_capture(&OperationId::generate(), &next)
        .expect("確定できること");
}

#[test]
fn 録っている途中で書けなくなると_前のテイクは残り_書きかけの印が付き_次を録れる() {
    let mut b = bench("full");
    let first = b.start();
    b.studio
        .finish_capture(&OperationId::generate(), &first)
        .expect("確定できること");

    let second = b.start();
    b.studio.test_fill_disk(true);
    let op = OperationId::generate();
    let e = b
        .studio
        .finish_capture(&op, &second)
        .expect_err("確定できないこと");
    assert_eq!(
        (e.code, e.outcome),
        ("wav.io_failed", FailureOutcome::NotCommitted)
    );
    assert_eq!(
        b.trace(),
        Trace {
            files: vec![b.wav(1), format!("{}.part", b.wav(2))],
            intents: vec![intent("committed", true), intent("partial", false)],
            takes: vec![(1, true, true)],
        }
    );
    assert_eq!(b.answer(&op, &second), None, "受領証は無い");

    b.studio.test_fill_disk(false);
    let third = b.start();
    b.studio
        .finish_capture(&OperationId::generate(), &third)
        .expect("確定できること");
    assert_eq!(b.trace().takes.len(), 2);
}

/// WAV は確定したが台帳に載る前に落ちたときに残るもの。 本人が採るか捨てるまで残す
/// （`OBL-1Z8DAG`）。
fn orphaned(b: &Bench) -> Trace {
    Trace {
        files: vec![b.wav(1)],
        intents: vec![intent("orphaned", false)],
        takes: vec![],
    }
}

#[test]
fn ファイルの確定より後_台帳より前に落ちると_孤児が残る() {
    let mut b = bench("state-machine");
    let capture = b.start();
    b.studio.test_forget_session();
    let op = OperationId::generate();
    let e = b
        .studio
        .finish_capture(&op, &capture)
        .expect_err("状態機械が断ること");
    assert_eq!(e.outcome, FailureOutcome::NotCommitted);
    assert_eq!(b.trace(), orphaned(&b));
    assert_eq!(b.answer(&op, &capture), None, "受領証は無い");
}

#[test]
fn 台帳の一手が途中で落ちると_テイクも受領証も残らず_孤児になる() {
    // 1つの一手の、最初の書き込みと最後の書き込み。
    for table in ["takes", "commit_receipts"] {
        let mut b = bench(table);
        let capture = b.start();
        b.refuse_insert(table);
        let op = OperationId::generate();
        let e = b
            .studio
            .finish_capture(&op, &capture)
            .expect_err("台帳が断ること");
        b.allow_insert();
        assert_eq!(e.outcome, FailureOutcome::NotCommitted, "{table}");
        assert_eq!(b.trace(), orphaned(&b), "{table}");
        assert_eq!(b.answer(&op, &capture), None, "{table}");

        // 孤児の名前を避けて、次を録れる。
        let next = b.start();
        b.studio
            .finish_capture(&OperationId::generate(), &next)
            .expect("確定できること");
        assert_eq!(
            b.trace(),
            Trace {
                files: vec![b.wav(1), b.wav(2)],
                intents: vec![intent("orphaned", false), intent("committed", true)],
                takes: vec![(1, true, true)],
            },
            "{table}"
        );
    }
}

#[test]
fn 確定のあとで解析を置けなくても_テイクは確定している() {
    for table in ["take_analysis", "take_metrics"] {
        let mut b = bench(table);
        let capture = b.start();
        b.refuse_insert(table);
        let done = b
            .studio
            .finish_capture(&OperationId::generate(), &capture)
            .expect("確定できること");
        let Finish::Committed { result, .. } = done else {
            panic!("確定すること: {done:?}");
        };
        let followup = result.followup.expect("落ちた工程を返すこと");
        assert_eq!(followup.outcome, FailureOutcome::Committed, "{table}");
        assert_eq!(
            b.trace(),
            Trace {
                files: vec![b.wav(1)],
                intents: vec![intent("committed", true)],
                takes: vec![(1, true, true)],
            },
            "{table}"
        );
    }
}

#[test]
fn 録っている途中で落ちると_次に開いたとき書きかけとして残る() {
    let mut b = bench("crash");
    b.start();
    // 落ちた瞬間のディスクの写し。 走っているほうの後始末は及ばない。
    let crashed = b.library.with_extension("crashed");
    let _ = std::fs::remove_dir_all(&crashed);
    copy(&b.library, &crashed);

    let id = b.studio.runtime().expect("開いていること").project_id();
    let mut next = Studio::open(crashed).expect("ライブラリを開けること");
    next.open_project(id).expect("開けること");
    let report = next.capture_report().expect("検証の結果があること");
    assert_eq!(report.orphans, vec![]);
    assert_eq!(report.partial.len(), 1);
    assert_eq!(report.partial[0].row_id, b.row);
    assert_eq!(report.abandoned, 0);
}

#[test]
fn 録っている途中で終わらせると_次に開いたとき孤児として残る() {
    let mut b = bench("quit");
    b.start();
    let id = b.studio.runtime().expect("開いていること").project_id();
    let Bench {
        library,
        studio,
        mic,
        row,
    } = b;
    drop(studio);
    drop(mic);

    let mut next = Studio::open(library).expect("ライブラリを開けること");
    next.open_project(id).expect("開けること");
    let report = next.capture_report().expect("検証の結果があること");
    assert_eq!(report.partial, vec![]);
    let owner = report.orphans[0].intent.as_ref().expect("予定があること");
    assert_eq!(owner.row_id, row);
    assert_eq!(report.orphans.len(), 1);
}

fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).expect("作れること");
    for entry in std::fs::read_dir(from).expect("読めること") {
        let path = entry.expect("読めること").path();
        let dest = to.join(path.file_name().expect("名前があること"));
        if path.is_dir() {
            copy(&path, &dest);
        } else {
            std::fs::copy(&path, &dest).expect("写せること");
        }
    }
}
