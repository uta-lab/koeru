//! 診断の控えは、本人に見せたものがそのまま残り、外へ出してよいもの以外を含まない
//! （`REQ-VJPVP3`、`DEC-BNKG6C`）。

// Windows では走らせない。 理由は `tests/graphql_transport.rs` と同じ。
#![cfg(not(windows))]

mod support;

use std::fs;
use std::os::unix::fs::{PermissionsExt as _, symlink};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use koeru_app_lib::diagnostics::{Bundles, Limits, LocalLog, LogFiles, fields};
use koeru_runtime::OperationId;
use serde_json::{Value, json};
use tauri::WebviewWindow;
use tauri::test::MockRuntime;
use tracing_subscriber::layer::SubscriberExt as _;

const DEVICE: &str = "仕込みの機器";

/// 試験ごとの場所。 抜けるときに消す。
struct Place(PathBuf);

impl Place {
    fn new(tag: &str) -> Self {
        let root =
            std::env::temp_dir().join(format!("koeru-diagnostics-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("logs")).expect("作れる");
        Self(root)
    }

    fn logs(&self) -> PathBuf {
        self.0.join("logs")
    }

    /// 控えの置き場所。 ログと同じ親の、別のフォルダ。
    fn bundles(&self) -> PathBuf {
        self.0.join("logs-diagnostics")
    }

    fn saved(&self) -> PathBuf {
        self.bundles().join("koeru-diagnostics.txt")
    }

    /// `n` 番目のログ。
    fn log(&self, n: u32, text: impl AsRef<[u8]>) -> PathBuf {
        let path = self.logs().join(format!("koeru-180000000000{n}-1-0.jsonl"));
        fs::write(&path, text).expect("書ける");
        path
    }

    fn maker(&self) -> Bundles {
        Bundles::new(LocalLog::unopened(), Some(self.logs()))
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn line(message: &str) -> String {
    let line = json!({
        "at": "2027-01-01T00:00:00Z", "level": "INFO", "target": "koeru_test",
        "message": message, "fields": {}, "spans": [],
    });
    format!("{line}\n")
}

fn names_in(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(dir)
        .expect("読める")
        .map(|e| e.expect("読める").file_name().into_string().expect("字"))
        .collect();
    names.sort();
    names
}

/// 1行目と、残りの行。
fn parsed(text: &str) -> (Value, Vec<Value>) {
    let mut lines = text
        .lines()
        .map(|l| serde_json::from_str(l).expect("JSON であること"));
    (lines.next().expect("1行目があること"), lines.collect())
}

fn messages(lines: &[Value]) -> Vec<&str> {
    lines.iter().filter_map(|l| l["message"].as_str()).collect()
}

struct Screen(WebviewWindow<MockRuntime>);

impl Screen {
    fn read(&self) -> (String, String) {
        let answer = support::execute(&self.0, "draft", Value::Null).expect("応答を返すこと");
        let draft = &answer["data"]["diagnosticsDraft"];
        let text = |key: &str| draft[key].as_str().expect("読めること").to_owned();
        (text("id"), text("text"))
    }

    fn save(&self, operation: &str, draft: &str) -> Value {
        let variables = json!({ "operationId": operation, "draft": draft });
        let answer = support::execute(&self.0, "save", variables).expect("応答を返すこと");
        answer["data"]["saveDiagnostics"].clone()
    }
}

fn operations() -> Value {
    json!({
        "draft": "query Draft { diagnosticsDraft { id text } }",
        "save": "mutation Save($operationId: OperationId!, $draft: DiagnosticsId!) {
            saveDiagnostics(input: { operationId: $operationId, draft: $draft }) {
                receipt { commit replayed }
                outcome { __typename ... on DiagnosticsSaved { fileName } ... on Problem { code } }
            }
        }",
        "hash": "query Hash { application { contractHash } }",
    })
}

fn operation_id() -> String {
    OperationId::generate().as_str().to_owned()
}

#[test]
fn 画面に見せた中身が_同じバイトのまま1つだけ残る() {
    let place = Place::new("same");
    let log = place.log(1, line("一"));
    let (_app, window) = support::app(&place.0, &operations());
    let screen = Screen(window);

    let (first, shown) = screen.read();
    assert!(
        !place.bundles().exists(),
        "見ただけでは、どこにも書かないこと"
    );
    // 保存するまで、ファイルマネージャで見せるものは無い。 見せられた場合は本物の窓が出るので走らせない。
    let unsaved = support::invoke(&screen.0, "reveal_diagnostics", json!({}));
    assert_eq!(
        unsaved.expect_err("断られること")["code"],
        "diagnostics.not_saved"
    );
    // 見ているあいだに、記録が増え、古いものが消える。
    let second_log = place.log(2, line("二"));
    fs::remove_file(log).expect("消せる");
    let operation = operation_id();
    let saved = screen.save(&operation, &first);
    assert_eq!(
        saved,
        json!({
            "receipt": { "commit": "COMMITTED", "replayed": false },
            "outcome": { "__typename": "DiagnosticsSaved", "fileName": "koeru-diagnostics.txt" },
        })
    );
    assert_eq!(fs::read(place.saved()).expect("ある"), shown.as_bytes());
    let mode = |p: &Path| fs::metadata(p).expect("引ける").permissions().mode() & 0o777;
    assert_eq!(
        (mode(&place.bundles()), mode(&place.saved())),
        (0o700, 0o600)
    );

    // 見直すと、保存できるのは新しいほうだけになる。
    let (second, shown_again) = screen.read();
    assert_ne!(shown, shown_again);
    let stale = screen.save(&operation_id(), &first);
    assert_eq!(stale["outcome"]["code"], "diagnostics.unknown_draft");
    assert_eq!(stale["receipt"]["commit"], "NOT_COMMITTED");
    let reused = screen.save(&operation, &second);
    assert_eq!(reused["outcome"]["__typename"], "OperationIdReused");
    let replayed = screen.save(&operation, &first);
    assert_eq!(replayed["receipt"]["replayed"], true);
    assert_eq!(fs::read(place.saved()).expect("ある"), shown.as_bytes());

    screen.save(&operation_id(), &second);
    assert_eq!(
        fs::read(place.saved()).expect("ある"),
        shown_again.as_bytes()
    );
    assert_eq!(names_in(&place.bundles()), ["koeru-diagnostics.txt"]);
    // ログには触れない。
    assert_eq!(fs::read_to_string(second_log).expect("ある"), line("二"));
    assert_eq!(names_in(&place.logs()).len(), 1);

    // 契約の hash は、画面が読むものと同じ。
    let hash = support::execute(&screen.0, "hash", Value::Null).expect("応答を返すこと");
    let hash = &hash["data"]["application"]["contractHash"];
    assert_eq!(hash.as_str().map(str::len), Some(64));
    assert_eq!(&parsed(&shown).0["contract_hash"], hash);
}

#[test]
fn 入るのは外へ出してよい欄と_版と契約とosの名前だけ() {
    let place = Place::new("fields");
    let log = LocalLog::unopened();
    log.open(Some(place.logs()));
    let maker = Bundles::new(log.clone(), Some(place.logs()));
    tracing::subscriber::with_default(tracing_subscriber::registry().with(log.layer()), || {
        let _in = tracing::info_span!(
            target: "koeru_test", "work", operation = "Open", device_id = DEVICE
        )
        .entered();
        tracing::info!(target: "koeru_test", count = 3, device = DEVICE, "選んだ");
    });

    // 直前の行も、待ち行列に残さず入れる。
    let text = maker.draft().expect("作れる").text;
    let logged = fs::read_to_string(place.logs().join(&names_in(&place.logs())[0]));
    assert!(logged.expect("ある").contains(DEVICE), "元のログにはある");
    assert!(!text.contains(DEVICE), "{text}");
    let (head, lines) = parsed(&text);
    assert_eq!(
        head,
        json!({
            "version": env!("CARGO_PKG_VERSION"),
            "contract_hash": koeru_graphql::contract_hash(),
            "os": std::env::consts::OS,
            "unreadable_lines": 0, "unreadable_files": 0, "omitted_lines": 0,
        })
    );
    let [line] = lines.as_slice() else {
        panic!("1行だけのはず: {lines:?}");
    };
    assert_eq!(line["message"], "選んだ");
    assert_eq!(line["fields"], json!({ "count": 3 }));
    assert_eq!(
        line["spans"],
        json!([{ "name": "work", "fields": { "operation": "Open" } }])
    );

    // 前の版が書いた欄も、知らない鍵も落とす。
    let old = json!({
        "at": "", "level": "INFO", "target": "koeru_test", "message": "古い",
        "fields": { "path": DEVICE, "count": 1 }, "spans": [], "extra": DEVICE,
    });
    place.log(1, format!("{old}\n"));
    let text = maker.draft().expect("作れる").text;
    assert!(text.contains("古い") && !text.contains(DEVICE), "{text}");

    // 端末の中だけの名前は、event でも span でも、どれも落とす。
    for name in ["device", "device_id", "row", "row_id"] {
        assert!(fields::LOCAL_ONLY.contains(&name), "{name}");
    }
    let mut local: serde_json::Map<String, Value> = fields::LOCAL_ONLY
        .iter()
        .map(|name| ((*name).to_owned(), DEVICE.into()))
        .collect();
    local.insert("count".to_owned(), 2.into());
    let marked = json!({
        "at": "", "level": "INFO", "target": "koeru_test", "message": "手がかり",
        "fields": local, "spans": [{ "name": "work", "fields": local }],
    });
    place.log(2, format!("{marked}\n"));
    let (_, lines) = parsed(&maker.draft().expect("作れる").text);
    let kept = lines.iter().find(|l| l["message"] == "手がかり");
    let kept = kept.expect("行は残る");
    assert_eq!(kept["fields"], json!({ "count": 2 }));
    assert_eq!(
        kept["spans"],
        json!([{ "name": "work", "fields": { "count": 2 } }])
    );
}

#[test]
fn 読めない行とファイルは_数を書く() {
    let place = Place::new("broken");
    let whole = line("切れる");
    let mut text = line("一").into_bytes();
    text.extend_from_slice(b"{\"at\":\"\xff\"}\n");
    text.extend_from_slice(b"{\"at\":\"\"}\n\n");
    text.extend_from_slice(line("二").as_bytes());
    text.extend_from_slice(&whole.as_bytes()[..whole.len() / 2]);
    place.log(1, text);
    place.log(3, line("三"));
    let closed = place.log(2, line("読めない"));
    fs::set_permissions(closed, fs::Permissions::from_mode(0o000)).expect("変えられる");
    // ログではないものと、ログの名前をした symlink は読まない。
    let outside = place.0.join("outside");
    fs::write(&outside, line("外")).expect("書ける");
    symlink(&outside, place.logs().join("koeru-1800000000004-1-0.jsonl")).expect("作れる");
    fs::write(place.logs().join("memo.txt"), line("メモ")).expect("書ける");

    let (head, lines) = parsed(&place.maker().draft().expect("作れる").text);
    assert_eq!(messages(&lines), ["一", "二", "三"]);
    assert_eq!(head["unreadable_lines"], 3);
    assert_eq!(head["unreadable_files"], 1);
    assert_eq!(head["omitted_lines"], 0);
}

#[test]
fn 多すぎれば新しい側を入れ_入れなかった数を書く() {
    const LINES: usize = 3000;
    let place = Place::new("many");
    for n in 0..3 {
        let text: String = (0..LINES)
            .map(|i| line(&format!("{:0200}", n as usize * LINES + i)))
            .collect();
        place.log(n, text);
    }
    let text = place.maker().draft().expect("作れる").text;
    assert!(text.len() <= 1024 * 1024 + 1024, "{}", text.len());
    let (head, lines) = parsed(&text);
    let kept: Vec<usize> = messages(&lines)
        .iter()
        .map(|m| m.parse().expect("数"))
        .collect();
    let omitted = head["omitted_lines"].as_u64().expect("数") as usize;
    assert!(omitted > 0);
    assert_eq!(kept, (omitted..3 * LINES).collect::<Vec<_>>());
}

#[test]
fn 作れないときも_ログと前の控えはそのまま() {
    let place = Place::new("refused");
    place.log(1, line("一"));
    let (_app, window) = support::app(&place.0, &operations());
    let screen = Screen(window);
    let (first, shown) = screen.read();
    screen.save(&operation_id(), &first);

    // 前に途中で止まった残りは、次の保存の邪魔をしない。
    let left = place.bundles().join("koeru-diagnostics.txt.tmp");
    fs::write(&left, "途中").expect("書ける");
    place.log(2, line("二"));
    let (second, shown_again) = screen.read();
    let close = |mode| fs::set_permissions(place.bundles(), fs::Permissions::from_mode(mode));
    close(0o500).expect("変えられる");
    let refused = screen.save(&operation_id(), &second);
    close(0o700).expect("変えられる");
    assert_eq!(refused["outcome"]["__typename"], "StorageProblem");
    assert_eq!(refused["outcome"]["code"], "diagnostics.unwritable");
    assert_eq!(refused["receipt"]["commit"], "NOT_COMMITTED");
    assert_eq!(fs::read(place.saved()).expect("ある"), shown.as_bytes());

    // ログは書き続けられ、直ったら同じ控えを保存できる。
    let now = UNIX_EPOCH + Duration::from_secs(1_800_000_001);
    let mut files = LogFiles::at(place.logs(), Limits::PRODUCT);
    assert!(files.append(line("三").as_bytes(), now));
    let saved = screen.save(&operation_id(), &second);
    assert_eq!(saved["outcome"]["__typename"], "DiagnosticsSaved");
    assert_eq!(
        fs::read(place.saved()).expect("ある"),
        shown_again.as_bytes()
    );
    assert_eq!(names_in(&place.bundles()), ["koeru-diagnostics.txt"]);

    // ログを捨てる処理は、控えに触れない。
    let mut later = LogFiles::at(place.logs(), Limits::PRODUCT);
    let later_by = Duration::from_secs(400 * 24 * 60 * 60);
    assert!(later.append(b"x\n", SystemTime::now() + later_by));
    assert_eq!(names_in(&place.logs()).len(), 1);
    assert!(place.saved().is_file());

    // ログを読めなければ、そう答える。
    fs::set_permissions(place.logs(), fs::Permissions::from_mode(0o000)).expect("変えられる");
    let unread = support::execute(&screen.0, "draft", Value::Null).expect("応答を返すこと");
    fs::set_permissions(place.logs(), fs::Permissions::from_mode(0o700)).expect("変えられる");
    assert_eq!(
        unread["errors"][0]["extensions"]["code"],
        "diagnostics.unreadable"
    );

    // 置き場所が分からなければ、作らない。 ログがまだ無ければ、1行目だけになる。
    let nowhere = Bundles::new(LocalLog::unopened(), None);
    assert!(nowhere.draft().is_err());
    let empty = Bundles::new(LocalLog::unopened(), Some(place.0.join("none")));
    assert_eq!(
        parsed(&empty.draft().expect("作れる").text).1,
        Vec::<Value>::new()
    );
}
