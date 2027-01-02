//! 保存先の空きが無くなったあと、空けば、開き直さずに次を録れる（`REQ-GF2NTS`）。
//!
//! 空きが無いと、録音だけでなく台帳も書けなくなる。 SQLite は先に広げてあった WAL を使い回す
//! あいだは書けるので、台帳まで落ちるかどうかは、そのとき WAL を広げるかどうかで変わる。
//! ここでは台帳の断りを毎回起こす（[`Bench::fill_ledger`]）。

use koeru_app_lib::Studio;
use koeru_app_lib::error::{FailureClass, FailureOutcome};
use koeru_app_lib::studio::Finish;
use koeru_core::db::{CaptureId, OperationId};
use koeru_runtime::recording::required_bytes;

use super::{Bench, Trace, bench, copy, intent, with_mic};

/// 空きが無いときに書けなくなる、録音の一手の書き込み。
const WRITES: [(&str, &str); 3] = [
    ("INSERT", "takes"),
    ("INSERT", "capture_intents"),
    ("UPDATE", "capture_intents"),
];

impl Bench {
    /// 台帳の側も、空きが無いときと同じに断らせる。 SQLite はトランザクションごと戻し、
    /// この文を返す。
    fn fill_ledger(&self, full: bool) {
        for (n, (write, table)) in WRITES.iter().enumerate() {
            self.sql(&if full {
                format!(
                    "CREATE TRIGGER full_{n} BEFORE {write} ON {table} BEGIN
                     SELECT RAISE(ROLLBACK, 'database or disk is full'); END"
                )
            } else {
                format!("DROP TRIGGER full_{n}")
            });
        }
    }

    fn finish(&mut self, capture: &CaptureId) -> Result<(), &'static str> {
        self.studio
            .finish_capture(&OperationId::generate(), capture)
            .map(|_| ())
            .map_err(|e| {
                assert_eq!(e.outcome, FailureOutcome::NotCommitted);
                e.code
            })
    }

    /// 録っている途中で、録音も台帳も書けなくなって止まったところ。 台帳には録音中と残る。
    fn stuck(tag: &str) -> (Self, CaptureId) {
        let mut b = bench(tag);
        let first = b.start();
        b.finish(&first).expect("確定できること");
        let second = b.start();
        b.studio.test_fill_disk(true);
        b.fill_ledger(true);
        assert_eq!(b.finish(&second), Err("wav.io_failed"));
        assert_eq!(b.trace().intents[1], intent("open", false));
        (b, second)
    }

    fn free(&self) {
        self.studio.test_fill_disk(false);
        self.fill_ledger(false);
    }

    fn part(&self, generation: i32) -> String {
        format!("{}.part", self.wav(generation))
    }

    fn bytes(&self, name: &str) -> Vec<u8> {
        std::fs::read(self.root().join("audio").join(name)).expect("読めること")
    }
}

#[test]
fn 録っている途中で台帳も書けなくなっても_空けば次を録れる() {
    let (mut b, _) = Bench::stuck("full-writing");
    let (kept, adopted) = (b.bytes(&b.part(2)), b.bytes(&b.wav(1)));
    b.free();

    let third = b.start();
    assert_eq!(
        b.trace(),
        Trace {
            files: vec![b.wav(1), b.part(2), b.part(3)],
            intents: vec![
                intent("committed", true),
                intent("partial", false),
                intent("open", false),
            ],
            takes: vec![(1, true, true)],
        },
        "前の録音は書きかけとして残り、採用は前のまま"
    );
    b.finish(&third).expect("確定できること");
    assert_eq!(b.trace().takes, [(1, true, false), (2, true, true)]);
    assert_eq!(b.bytes(&b.part(2)), kept, "書きかけに触らない");
    assert_eq!(b.bytes(&b.wav(1)), adopted, "前のテイクに触らない");
}

#[test]
fn 空かないあいだは何度でも空きが無いと断り_何も増やさない() {
    let (mut b, _) = Bench::stuck("full-still");
    let row = b.row.clone();
    let before = b.trace();
    for _ in 0..3 {
        let e = b.studio.start_take_for(&row).expect_err("始められないこと");
        assert_eq!(e.class, FailureClass::Storage, "{e:?}");
        assert_eq!(e.message, koeru_failure::STORAGE_MESSAGE);
        assert_eq!(b.trace(), before);
    }
    b.free();
    let next = b.start();
    b.finish(&next).expect("確定できること");
}

#[test]
fn ファイルを確定したあと台帳に載せられなければ_孤児として残り_空けば次を録れる() {
    let mut b = bench("full-commit");
    let first = b.start();
    b.fill_ledger(true);
    b.finish(&first).expect_err("台帳に載らないこと");
    assert_eq!(b.trace().intents, [intent("open", false)]);
    let orphan = b.bytes(&b.wav(1));
    b.fill_ledger(false);

    let next = b.start();
    b.finish(&next).expect("確定できること");
    assert_eq!(
        b.trace(),
        Trace {
            files: vec![b.wav(1), b.wav(2)],
            intents: vec![intent("orphaned", false), intent("committed", true)],
            takes: vec![(1, true, true)],
        },
        "孤児を採らず、消さない（`REQ-BH5TQ4`）"
    );
    assert_eq!(b.bytes(&b.wav(1)), orphan, "孤児に上書きしない");
}

#[test]
fn 録り始めに書けなくなっても_空けば次を録れる() {
    let mut b = bench("full-start");
    let row = b.row.clone();
    b.studio.test_fill_disk(true);
    // 予定は書けて、頭の音と、そのあとの印を書けない。
    b.sql(
        "CREATE TRIGGER full_mark BEFORE UPDATE ON capture_intents BEGIN
         SELECT RAISE(ROLLBACK, 'database or disk is full'); END",
    );
    let e = b.studio.start_take_for(&row).expect_err("始められないこと");
    assert_eq!(e.code, "wav.io_failed");
    assert_eq!(b.trace().intents, [intent("open", false)]);

    b.studio.test_fill_disk(false);
    b.sql("DROP TRIGGER full_mark");
    let next = b.start();
    b.finish(&next).expect("確定できること");
    assert_eq!(
        b.trace().intents,
        [intent("partial", false), intent("committed", true)]
    );
}

/// 画面は台帳の予定を見て「止める」を戻す。 それを押したら、もう録音中と答えない。
/// 答え続けると、採用の切り替えも書き出しも断られる。
#[test]
fn 残った録音を止め直すと_録音中でなくなる() {
    let (mut b, second) = Bench::stuck("full-stop");
    let stop = |b: &mut Bench| {
        let got = b
            .studio
            .finish_capture(&OperationId::generate(), &second)
            .expect("答えること");
        assert!(matches!(got, Finish::RecoveryRequired));
    };
    stop(&mut b);
    assert_eq!(b.trace().intents[1], intent("open", false), "まだ書けない");
    b.free();
    stop(&mut b);
    assert_eq!(b.trace().intents[1], intent("partial", false));
    assert_eq!(b.trace().files, [b.wav(1), b.part(2)]);
}

/// 印を付ける前に落ちても付けたあとに落ちても、次に開いたときに見つかるものは同じ。
#[test]
fn 途中で落ちて開き直しても_同じ録音が書きかけとして見つかる() {
    let (mut b, second) = Bench::stuck("full-crash");
    b.free();
    let id = b.studio.runtime().expect("開いていること").project_id();
    let crash = |b: &Bench, tag: &str| {
        let to = b.library.with_extension(tag);
        let _ = std::fs::remove_dir_all(&to);
        copy(&b.library, &to);
        let mut next = Studio::open(to).expect("ライブラリを開けること");
        next.open_project(id).expect("開けること");
        next.capture_report().expect("検証の結果があること")
    };

    let unmarked = crash(&b, "unmarked");
    assert_eq!(unmarked.partial.len(), 1);
    assert_eq!(unmarked.partial[0].capture, second);

    let third = b.start();
    let marked = crash(&b, "marked");
    let found: Vec<_> = marked.partial.iter().map(|i| i.capture.clone()).collect();
    assert_eq!(found, [second, third]);
    assert_eq!((marked.orphans.len(), marked.abandoned), (0, 0));
}

/// 開いたときの検証も印を書けない。 それで開けても、録れないままにしない。
#[test]
fn 空きが無いまま開き直しても_空けば次を録れる() {
    let (b, _) = Bench::stuck("full-reopen");
    let id = b.studio.runtime().expect("開いていること").project_id();
    let library = b.library.clone();
    drop(b);
    let mut studio = Studio::open(library.clone()).expect("ライブラリを開けること");
    studio.open_project(id).expect("開けること");
    let mut b = with_mic(library, studio);
    assert_eq!(b.trace().intents[1], intent("open", false));
    b.fill_ledger(false);
    let next = b.start();
    b.finish(&next).expect("確定できること");
}

/// 1テイクぶんはあるが、残りの行の全部には足りない空き。
fn room_for_one() -> Option<u64> {
    Some(required_bytes(1))
}

/// 見積もりはマイクを開いたときのもの。 そのあとで空けても、開き直すまで断り続けた。
#[test]
fn 空きが足りないままマイクを開いたら_足りないあいだは断り_空けば次を録れる() {
    let mut b = bench("full-estimate");
    let row = b.row.clone();
    b.studio.test_set_available_bytes(room_for_one());
    let estimate = b.studio.estimate_space().expect("見積もれること");
    assert!(estimate.remaining_rows > 1, "残りが1行だと、足りてしまう");
    let before = b.trace();
    for _ in 0..3 {
        let e = b.studio.start_take_for(&row).expect_err("始められないこと");
        assert_eq!(e.code, "recording.not_enough_space");
        assert_eq!(b.trace(), before, "予定もファイルも増えない");
    }

    b.studio.test_set_available_bytes(None);
    let capture = b.start();
    b.finish(&capture).expect("確定できること");
}

/// 録り進めて残りの全部に足りなくなっても、1テイクぶんがあれば止めない。
#[test]
fn 足りていたなら_見積もり直して断らない() {
    let mut b = bench("full-enough");
    b.studio.test_set_available_bytes(room_for_one());
    let capture = b.start();
    b.finish(&capture).expect("確定できること");

    b.studio
        .test_set_available_bytes(Some(required_bytes(1) - 1));
    let (row, before) = (b.row.clone(), b.trace());
    let e = b.studio.start_take_for(&row).expect_err("始められないこと");
    assert_eq!(e.code, "recording.not_enough_space");
    assert_eq!(b.trace(), before);
}

/// 同じ音源を開いた別のアプリが録っている途中なら、断って、その録音に触らない。
#[test]
fn 別のアプリが録っている間は_始めても止めても_その録音に触らない() {
    let mut b = bench("full-two");
    let id = b.studio.runtime().expect("開いていること").project_id();
    let mut studio = Studio::open(b.library.clone()).expect("ライブラリを開けること");
    studio.open_project(id).expect("開けること");
    let mut other = with_mic(b.library.clone(), studio);

    let capture = b.start();
    let before = b.trace();
    let row = other.row.clone();
    for _ in 0..2 {
        let e = other.studio.start_take_for(&row);
        let e = e.expect_err("始められないこと");
        assert_eq!(e.code, "ledger.capture_already_open");
        let got = other
            .studio
            .finish_capture(&OperationId::generate(), &capture)
            .expect("答えること");
        assert!(matches!(got, Finish::RecoveryRequired));
        assert_eq!(b.trace(), before);
    }

    b.finish(&capture).expect("確定できること");
    assert_eq!(b.trace().takes, [(1, true, true)]);
    let next = other.start();
    other.finish(&next).expect("空いたら録れること");
}

/// 残った予定に印を付けるのは、録っていないときだけ。
#[test]
fn 録っている間は_次を始めても別の音源を開いても_録っている予定に触らない() {
    let mut b = bench("full-live");
    let row = b.row.clone();
    let other = b.studio.create_project("別の音源").expect("作れること");
    let capture = b.start();
    let before = b.trace();

    let e = b.studio.start_take_for(&row).expect_err("始められないこと");
    assert_eq!(e.code, "app.already_recording");
    let e = b.studio.open_project(other).expect_err("開けないこと");
    assert_eq!(e.code, "app.already_recording");
    assert_eq!(b.trace(), before);

    b.finish(&capture).expect("確定できること");
    assert_eq!(b.trace().takes, [(1, true, true)]);
}
