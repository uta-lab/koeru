//! 端末内のログが、上限と期間を守り、ほかのものに触れず、書けなくても止まらない
//! （`REQ-VJPVP3`、`DEC-BNKG6C`）。

use std::fs;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use koeru_app_lib::diagnostics::{self, Limits, LocalLog, LogFiles, source_name, started_ms};
use serde_json::Value;
use tracing_subscriber::layer::SubscriberExt as _;
use tracing_subscriber::util::SubscriberInitExt as _;

const PLANTED: &str = "仕込みの音源名";

const DAY: Duration = Duration::from_secs(24 * 60 * 60);

const SMALL: Limits = Limits {
    file_bytes: 100,
    total_bytes: 300,
    keep: DAY,
    file_age: Duration::from_secs(60 * 60),
    retry: Duration::from_secs(60),
};

/// 試験ごとの場所。 抜けるときに消す。
struct Place(PathBuf);

impl Place {
    fn new(tag: &str) -> Self {
        let root = std::env::temp_dir().join(format!("koeru-local-log-{tag}-{}", process_id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).expect("作れる");
        Self(root)
    }

    fn logs(&self) -> PathBuf {
        self.0.join("logs")
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn process_id() -> u32 {
    std::process::id()
}

fn at(seconds: u64) -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(1_800_000_000 + seconds)
}

/// 置き場所にあるログの名前。 古い順。
fn logs_in(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(dir)
        .expect("読める")
        .map(|e| e.expect("読める").file_name().into_string().expect("字"))
        .filter(|n| started_ms(n).is_some())
        .collect();
    names.sort();
    names
}

fn text_in(dir: &Path) -> String {
    logs_in(dir)
        .iter()
        .map(|n| fs::read_to_string(dir.join(n)).expect("読める"))
        .collect()
}

fn lines_in(dir: &Path) -> Vec<Value> {
    text_in(dir)
        .lines()
        .map(|l| serde_json::from_str(l).unwrap_or_else(|e| panic!("JSON であること: {e}: {l}")))
        .collect()
}

#[test]
fn 上限を超えたら古い順に捨て_合計はいつも上限に収まる() {
    let place = Place::new("limits");
    let dir = place.logs();
    let mut files = LogFiles::at(dir.clone(), SMALL);
    for n in 0..40_u64 {
        assert!(files.append(format!("{n:039}\n").as_bytes(), at(n)));
        let sizes: Vec<u64> = logs_in(&dir)
            .iter()
            .map(|name| fs::metadata(dir.join(name)).expect("引ける").len())
            .collect();
        assert!(sizes.iter().all(|s| *s <= SMALL.file_bytes), "{sizes:?}");
        assert!(sizes.iter().sum::<u64>() <= SMALL.total_bytes, "{sizes:?}");
    }
    // 1ファイルに2行。 残るのは新しい側の、途切れない並び。
    let kept: Vec<u64> = text_in(&dir)
        .lines()
        .map(|l| l.parse().expect("数"))
        .collect();
    assert_eq!(kept, (34..40).collect::<Vec<_>>());
}

#[test]
fn 期間を過ぎたら捨て_時計が戻って残った先の時刻も捨てる() {
    let place = Place::new("keep");
    let dir = place.logs();
    let hour = 60 * 60;
    // 起動し直したのと同じに、毎回 `LogFiles` を作り直す。
    let write = |seconds: u64| {
        assert!(LogFiles::at(dir.clone(), SMALL).append(b"x\n", at(seconds)));
        logs_in(&dir).len()
    };
    assert_eq!(write(100 * hour), 1);
    assert_eq!(write(123 * hour), 2, "1日経っていないものは残す");
    assert_eq!(write(124 * hour), 2, "1日経ったものだけ捨てる");
    assert_eq!(write(10 * hour), 1, "離れた先の時刻のものも捨てる");

    // 起動したままでも、区切りの長さを過ぎたら次のファイルへ移る。
    let mut files = LogFiles::at(dir.clone(), SMALL);
    assert!(files.append(b"a\n", at(11 * hour)));
    assert!(files.append(b"b\n", at(12 * hour - 1)));
    assert_eq!(logs_in(&dir).len(), 2);
    assert!(files.append(b"c\n", at(12 * hour)));
    assert_eq!(logs_in(&dir).len(), 3);
}

#[test]
fn 捨てるのは置き場所の中のログだけ() {
    let place = Place::new("scope");
    let (dir, library) = (place.logs(), place.0.join("library"));
    let old = "koeru-1700000000000-1-0.jsonl";
    fs::create_dir_all(&library).expect("作れる");
    fs::create_dir_all(dir.join("koeru-1700000000000-1-1.jsonl")).expect("作れる");
    let mut untouched = vec![
        library.join("project.db"),
        library.join(old),
        dir.join("memo.txt"),
        dir.join("koeru-notes.jsonl"),
        dir.join("koeru-1700000000000-1-0.jsonl.bak"),
        dir.join("koeru-1700000000-1-0.jsonl"),
        dir.join("koeru-1700000000000-1-x.jsonl"),
        dir.join("koeru-1700000000000-1-1.jsonl").join(old),
    ];
    for path in &untouched {
        fs::write(path, "残す").expect("書ける");
    }
    fs::write(dir.join(old), "捨てる").expect("書ける");
    let unreadable = dir.join("koeru-1700000000000-1-2.jsonl");
    fs::write(&unreadable, "捨てる").expect("書ける");
    #[cfg(unix)]
    {
        use std::os::unix::fs::{PermissionsExt as _, symlink};
        fs::set_permissions(&unreadable, fs::Permissions::from_mode(0o000)).expect("変えられる");
        // ログの名前をした symlink。 ファイルを指すものと、音源のフォルダを指すもの。
        for (name, to) in [
            ("koeru-1700000000000-1-3.jsonl", library.join("project.db")),
            ("koeru-1700000000000-1-4.jsonl", library.clone()),
        ] {
            symlink(to, dir.join(name)).expect("作れる");
            untouched.push(dir.join(name));
        }
    }

    // 期間と合計の両方を超えさせる。
    let mut files = LogFiles::at(dir.clone(), SMALL);
    for n in 0..20 {
        assert!(files.append(&[b'x'; 90], at(n)));
    }

    assert!(!dir.join(old).exists(), "古いログは捨てる");
    assert!(!unreadable.exists(), "読めないログも捨てる");
    for path in untouched {
        if path.is_dir() {
            continue;
        }
        let text = fs::read_to_string(&path).expect("残っている");
        assert_eq!(text, "残す", "{}", path.display());
    }
    assert!(library.join("project.db").is_file());
}

#[test]
fn 書けない置き場所では断り_直ったら続きを書く() {
    let place = Place::new("unwritable");
    let dir = place.logs();
    fs::write(&dir, "置き場所の名前のファイル").expect("書ける");
    let mut files = LogFiles::at(dir.clone(), SMALL);
    assert!(!files.append(b"a\n", at(0)));
    assert!(dir.is_file(), "先にあったものを消さない");

    fs::remove_file(&dir).expect("消せる");
    assert!(!files.append(b"b\n", at(1)), "すぐには試し直さない");
    assert!(files.append(b"c\n", at(60)));
    assert_eq!(text_in(&dir), "c\n");

    #[cfg(unix)]
    {
        use std::os::unix::fs::{PermissionsExt as _, symlink};
        let mode = |p: &Path| fs::metadata(p).expect("引ける").permissions().mode() & 0o777;
        assert_eq!(mode(&dir), 0o700);
        assert_eq!(mode(&dir.join(&logs_in(&dir)[0])), 0o600);

        // 書く権限が無い。
        let mut closed = LogFiles::at(dir.clone(), SMALL);
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o500)).expect("変えられる");
        assert!(!closed.append(b"d\n", at(61)));
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)).expect("変えられる");

        // 置き場所が、ほかのフォルダを指す symlink。
        let library = place.0.join("library");
        fs::create_dir(&library).expect("作れる");
        let link = place.0.join("link");
        symlink(&library, &link).expect("作れる");
        assert!(!LogFiles::at(link, SMALL).append(b"e\n", at(62)));
        assert_eq!(fs::read_dir(&library).expect("読める").count(), 0);
    }
}

#[test]
fn 書き手が止まっていても記録は待たず_捨てた数を残す() {
    const EVENTS: u64 = 3000;
    let place = Place::new("queue");
    let log = LocalLog::unopened();
    // 書くスレッドはまだ居ない。 待つ作りなら、ここで戻らない。
    tracing::subscriber::with_default(tracing_subscriber::registry().with(log.layer()), || {
        for count in 0..EVENTS {
            tracing::info!(target: "koeru_test", count, "溜める");
        }
        log.open(Some(place.logs()));
        log.flush();
        // 捨てた数は、次に書けた行の前に入る。
        tracing::info!(target: "koeru_test", "続き");
    });
    log.flush();

    let lines = lines_in(&place.logs());
    let written = lines.iter().filter(|l| l["message"] == "溜める").count() as u64;
    let dropped: u64 = lines
        .iter()
        .filter_map(|l| l["fields"]["dropped"].as_u64())
        .sum();
    assert!(written > 0 && dropped > 0, "{written} / {dropped}");
    assert_eq!(written + dropped, EVENTS);
    assert_eq!(lines.last().expect("ある")["message"], "続き");

    // 置き場所が分からないときも、終わりで待たない。
    let nowhere = LocalLog::unopened();
    nowhere.open(None);
    nowhere.flush();
}

#[test]
fn 載るのは許可した欄と_koeruの記録だけ() {
    let place = Place::new("fields");
    let log = LocalLog::unopened();
    log.open(Some(place.logs()));
    tracing::subscriber::with_default(tracing_subscriber::registry().with(log.layer()), || {
        let span = tracing::info_span!(
            target: "koeru_test", "work",
            operation = "Open", secret = PLANTED, elapsed_ms = tracing::field::Empty
        );
        span.record("elapsed_ms", 1.5);
        let _in = span.enter();
        tracing::warn!(
            target: "koeru_test",
            code = "a.b", count = 3, budget_ms = Duration::from_secs(2).as_millis(),
            device = ?"mic", path = PLANTED, name = %PLANTED, "載せる"
        );
        tracing::debug!(target: "koeru_test", "細かい");
        tracing::error!(target: "other_crate", "{PLANTED}");
    });
    log.flush();

    let lines = lines_in(&place.logs());
    let [line] = lines.as_slice() else {
        panic!("1行だけのはず: {lines:?}");
    };
    assert_eq!(line["level"], "WARN");
    assert_eq!(line["message"], "載せる");
    assert_eq!(
        line["fields"],
        serde_json::json!({
            "code": "a.b", "count": 3, "budget_ms": 2000, "device": "\"mic\""
        })
    );
    assert_eq!(
        line["spans"],
        serde_json::json!([
            { "name": "work", "fields": { "operation": "Open", "elapsed_ms": 1.5 } }
        ])
    );
    assert!(line["at"].as_str().is_some_and(|t| t.ends_with('Z')));
}

/// 子の process で自分自身を走らせる。 panic の処理も記録の受け手も process に1つしか無く、
/// 置き換えると、ほかの試験の失敗の文まで消える。
#[test]
fn panic_の文はどこにも出ず_場所だけ残る() {
    match std::env::var_os(CHILD) {
        Some(dir) => panic_in_child(PathBuf::from(dir)),
        None => watch_child(),
    }
}

const CHILD: &str = "KOERU_LOCAL_LOG_CHILD";

fn watch_child() {
    let place = Place::new("panic");
    let out = Command::new(std::env::current_exe().expect("自分の場所"))
        .args(["panic_の文はどこにも出ず_場所だけ残る", "--exact"])
        .arg("--nocapture")
        .env(CHILD, place.logs())
        .env("RUST_BACKTRACE", "1")
        .env_remove("RUST_LOG")
        .output()
        .expect("走らせられる");
    let shown = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(out.status.success(), "{shown}");

    let text = text_in(&place.logs());
    let source = Path::new(env!("CARGO_MANIFEST_DIR"));
    let source = source.display().to_string();
    for (outlet, text) in [("端末の表示", &shown), ("ログ", &text)] {
        for hidden in [PLANTED, "開けること", &source] {
            assert!(!text.contains(hidden), "{outlet}に {hidden} が出た: {text}");
        }
        assert!(
            text.contains("crates/koeru-app/tests/local_log.rs:"),
            "{outlet}に場所が無い: {text}"
        );
    }
    let places: Vec<String> = lines_in(&place.logs())
        .iter()
        .filter_map(|l| l["fields"]["panicked_at"].as_str().map(str::to_owned))
        .collect();
    assert_eq!(places.len(), 3, "{places:?}");
    // 依存の crate の中で起きたものは、crate の名前から残る。
    assert!(places[2].starts_with("tracing-subscriber-"), "{places:?}");
}

fn refuse() -> Result<(), String> {
    Err(PLANTED.to_owned())
}

fn panic_in_child(dir: PathBuf) {
    let log = diagnostics::install();
    log.open(Some(dir));
    let stopped = std::thread::spawn(|| panic!("{PLANTED}")).join();
    assert!(stopped.is_err());
    // `expect` の文に、失敗の `Debug` が入る形。
    assert!(catch_unwind(|| refuse().expect("開けること")).is_err());
    // 受け手を2度入れると、依存の crate の中で panic する。
    let twice = AssertUnwindSafe(|| tracing_subscriber::registry().init());
    assert!(catch_unwind(twice).is_err());
}

/// 値そのもの。 ほかの試験は小さい値で回すので、ここが変わっても落ちない。
#[test]
fn 製品の上限と期間は決めた値() {
    const MIB: u64 = 1024 * 1024;
    let product = Limits::PRODUCT;
    assert_eq!(product.keep, 14 * DAY);
    assert_eq!(product.total_bytes, 10 * MIB);
    assert_eq!(product.file_bytes, MIB);
}

/// 起動がログを開き、終わりに書き切る。 本物の置き場所に書くので起動せず、ソースを読む。
#[test]
fn 起動が_ライブラリより先にログを開き_終わりに書き切る() {
    let code: String = include_str!("../src/lib.rs")
        .lines()
        .filter(|l| !l.trim_start().starts_with("//"))
        .collect();
    let (_, run) = code.split_once("pub fn run()").expect("起動があること");
    let at = |part: &str| run.find(part).unwrap_or_else(|| panic!("`{part}` が無い"));
    assert!(at("diagnostics::install()") < at("log.open("));
    assert!(at("app_log_dir()") < at("Studio::open("));
    assert!(at("log.open(") < at("Studio::open("));
    assert!(at("RunEvent::Exit") < at("closing.flush()"));
}

#[test]
fn ソースの場所から_組み立てた機械のパスを落とす() {
    for (file, want) in [
        ("crates/koeru-app/src/lib.rs", "crates/koeru-app/src/lib.rs"),
        (
            "crates\\koeru-app\\src\\lib.rs",
            "crates/koeru-app/src/lib.rs",
        ),
        (
            "/home/someone/.cargo/registry/src/index.crates.io-1949/tao-0.34.0/src/lib.rs",
            "tao-0.34.0/src/lib.rs",
        ),
        (
            "C:\\Users\\someone\\.cargo\\registry\\src\\index.crates.io-1949\\tao-0.34.0\\src\\lib.rs",
            "tao-0.34.0/src/lib.rs",
        ),
        (
            "/home/someone/.cargo/git/checkouts/wry-1a2b/3c4d/src/lib.rs",
            "src/lib.rs",
        ),
        (
            "/rustc/0123abcd/library/core/src/option.rs",
            "library/core/src/option.rs",
        ),
        (
            "/home/someone/.rustup/toolchains/x/lib/rustlib/src/rust/library/core/src/option.rs",
            "library/core/src/option.rs",
        ),
        ("/home/someone/koeru/target/debug/build/a/out/b.rs", "b.rs"),
        ("D:/work/someone/b.rs", "b.rs"),
        ("../someone/b.rs", "b.rs"),
    ] {
        assert_eq!(source_name(file), want, "{file}");
    }
}
