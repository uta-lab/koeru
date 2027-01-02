//! 音源名・置き場所・歌詞・曲名・綴りが、記録と失敗の応答に出ないことを、値を仕込んで確かめる
//! （`REQ-J62SV0`、`DEC-HD1KK2`、`DEC-F4THVT`）。
//!
//! `tests/offline.rs` はソースを読んで欄の名前だけを見る。 名前が許可リストにあっても、
//! 値に何が入るかは走らせないと分からないので、ここは画面と同じ IPC と [`Studio`] に
//! 仕込んだ値を通し、出てきた記録のほうを見る。
//!
//! 出ないことだけを見ると、仕込んだ値が途中で捨てられていても通る。 どの値も、応答か
//! ディスクから読み戻せたことを先に確かめる。

// MFA を組んでいない OS では `Studio::open` が失敗する（`DEC-281C1R`）。
#![cfg(all(target_os = "macos", not(koeru_force_unsupported_backend)))]
#![cfg(feature = "test-hooks")]

#[path = "support/stream.rs"]
mod stream;
mod support;

use std::io::Write;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;

use koeru_app_lib::Studio;
use koeru_app_lib::commands::AppState;
use koeru_app_lib::diagnostics::{Bundles, LocalLog};
use koeru_app_lib::error::{AppError, Result};
use koeru_core::calibration::Calibration;
use koeru_core::db::Ledger;
use koeru_formats::text::{TextEncoding, encode};
use koeru_runtime::OperationId;
use serde_json::{Value, json};
use stream::Watching;
use tauri::test::MockRuntime;
use tauri::{App, Manager as _, WebviewWindow};
use tracing::level_filters::LevelFilter;
use tracing_subscriber::fmt::format::FmtSpan;
use tracing_subscriber::layer::{Layer as _, SubscriberExt as _};
use tracing_subscriber::util::SubscriberInitExt as _;
use unicode_normalization::UnicodeNormalization as _;

const PROJECT: &str = "仕込みの音源名";
const BROKEN: &str = "仕込みの壊れた音源";
const PLACE: &str = "仕込みの置き場所";
const TITLE: &str = "仕込みの曲名";
const FILE: &str = "仕込みの譜面";
const LYRIC: &str = "ぴゃ";
const UNREADABLE_LYRIC: &str = "仕込みの歌詞";
const ALIAS: &str = "仕込みの綴り";
const TAKE: &str = "仕込みのテイク";
const VOICE_COLOR: &str = "仕込みの声色";
const AUTHOR: &str = "仕込みの作者";
const TERMS: &str = "仕込みの規約";
// 配布名は ASCII しか受けない（`DEC-S4WCKF`）。
const PACKAGE: &str = "PlantedVoicebank";
const DEVICE: &str = "仕込みの入力デバイス";

const PLANTED: [&str; 14] = [
    PROJECT,
    BROKEN,
    PLACE,
    TITLE,
    FILE,
    LYRIC,
    UNREADABLE_LYRIC,
    ALIAS,
    TAKE,
    VOICE_COLOR,
    AUTHOR,
    TERMS,
    PACKAGE,
    DEVICE,
];

/// `planted` が記録に出うる姿。 分解形は画面では同じ字に見えるが、文字列としては一致しない。
/// `Debug` では結合文字が `\u{309a}` になり、バイト列は `[228, 187, …]` になる。
fn shapes(planted: &str) -> Vec<String> {
    let bytes = |b: &[u8]| format!("{b:?}").trim_matches(['[', ']']).to_owned();
    let cp932 = encode(planted, TextEncoding::Cp932).expect("CP932 で書ける値であること");
    let mut out = vec![bytes(&cp932)];
    for text in [planted.to_owned(), planted.nfd().collect()] {
        out.push(bytes(text.as_bytes()));
        out.push(format!("{text:?}").trim_matches('"').to_owned());
        out.push(text);
    }
    out
}

/// `text` に出ている、仕込んだ値。
fn leaks(text: &str) -> Vec<&'static str> {
    static SHAPES: LazyLock<Vec<(&str, Vec<String>)>> =
        LazyLock::new(|| PLANTED.map(|p| (p, shapes(p))).into());
    SHAPES
        .iter()
        .filter(|(_, shapes)| shapes.iter().any(|s| text.contains(s)))
        .map(|(planted, _)| *planted)
        .collect()
}

/// process 全体の記録を溜める。 背後の仕事のスレッドが出すものも入る。
#[derive(Clone, Default)]
struct Log(Arc<Mutex<Vec<u8>>>);

impl Log {
    /// 起動（`koeru_app_lib::run`）と同じ書式で、段を絞らずに受ける。 端末内のログは起動と
    /// 同じ層をそのまま重ねる。
    fn install() -> (Self, LocalLog) {
        let (log, local) = (Self::default(), LocalLog::unopened());
        let writer = log.clone();
        tracing_subscriber::registry()
            .with(
                tracing_subscriber::fmt::layer()
                    .with_span_events(FmtSpan::FULL)
                    .with_ansi(false)
                    .with_writer(move || writer.clone())
                    .with_filter(LevelFilter::TRACE),
            )
            .with(local.layer())
            .init();
        (log, local)
    }

    fn text(&self) -> String {
        String::from_utf8_lossy(&self.0.lock().expect("毒されていない")).into_owned()
    }
}

impl Write for Log {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0
            .lock()
            .expect("毒されていない")
            .extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn operations() -> Value {
    const PROBLEM: &str = "... on Problem { code class commit actions message }";
    json!({
        "library": "query Library { library { projects { __typename
            ... on ProjectSummary { displayName } ... on Problem { code message } } } }",
        "create": format!("mutation Create($input: CreateProjectInput!) {{
            r: createProject(input: $input) {{ outcome {{ __typename
              ... on ProjectCreated {{ project {{ id displayName }} }} {PROBLEM} }} }} }}"),
        "open": format!("mutation Open($input: OpenProjectInput!) {{
            r: openProject(input: $input) {{ outcome {{ __typename
              ... on ProjectOpened {{ lease }} {PROBLEM} }} }} }}"),
        "rename": format!("mutation Rename($input: RenameProjectInput!) {{
            r: renameProject(input: $input) {{ outcome {{ __typename {PROBLEM} }} }} }}"),
        "settings": format!("mutation Settings($input: SaveDistributionSettingsInput!) {{
            r: saveDistributionSettings(input: $input) {{ outcome {{ __typename
              ... on DistributionSettingsSaved {{ settings {{ distributionName author terms }} }}
              {PROBLEM} }} }} }}"),
        "subbank": format!("mutation Subbank($input: AddSubbankInput!) {{
            r: addSubbank(input: $input) {{ outcome {{ __typename
              ... on SubbankAdded {{ subbank {{ voiceColor }} }} {PROBLEM} }} }} }}"),
        "take": format!("mutation Take($input: RenameTakeInput!) {{
            r: renameTake(input: $input) {{ outcome {{ __typename
              ... on TakeRenamed {{ take {{ label }} }} {PROBLEM} }} }} }}"),
        "songs": "query Songs($lease: ProjectLease!) { project(lease: $lease) {
            ... on Project { displayName repertoire { songs { title } } } } }",
        "changes": format!("subscription Changes($lease: ProjectLease!, $after: EventCursor) {{
            r: projectEvents(lease: $lease, after: $after) {{ __typename {PROBLEM} }} }}"),
        "job": format!("subscription Job($lease: ProjectLease!, $job: JobId!) {{
            r: jobEvents(lease: $lease, job: $job) {{ __typename {PROBLEM} }} }}"),
        "queue": format!("subscription Queue($lease: ProjectLease!) {{
            r: jobQueue(lease: $lease) {{ __typename {PROBLEM} }} }}"),
    })
}

struct Stage {
    root: PathBuf,
    app: App<MockRuntime>,
    window: WebviewWindow<MockRuntime>,
    /// 仕込んだ値が届いた証拠。 応答とディスクから読み戻したものを溜める。
    seen: String,
}

impl Stage {
    fn new() -> Self {
        let root = std::env::temp_dir()
            .join(format!("koeru-outlets-{}", std::process::id()))
            .join(PLACE);
        let _ = std::fs::remove_dir_all(&root);
        let studio = Studio::open(root.join("library")).expect("ライブラリを開ける");
        let (app, window) = support::app(&root, &operations());
        app.manage(AppState::new(studio));
        Self {
            seen: root.display().to_string(),
            root,
            app,
            window,
        }
    }

    fn send(&self, operation: &str, variables: Value) -> Value {
        support::execute(&self.window, operation, variables).expect("運び口が応答を返すこと")
    }

    /// 通る要求。 応答は本人の画面に出るものなので、値が入っていてよい。
    fn accept(&mut self, operation: &str, variables: Value) -> Value {
        let response = self.send(operation, variables);
        assert_eq!(response.get("errors"), None, "{response}");
        self.seen.push_str(&response.to_string());
        response["data"].clone()
    }

    /// 断られる要求。 `errors[]` も、結果として返る失敗も、値を運ばない。
    fn refuse(&self, operation: &str, variables: Value) -> String {
        let response = self.send(operation, variables);
        let code = response["errors"][0]["extensions"]["code"]
            .as_str()
            .or_else(|| response["data"]["r"]["outcome"]["code"].as_str())
            .unwrap_or_else(|| panic!("断られること: {response}"))
            .to_owned();
        let found = leaks(&response.to_string());
        assert!(found.is_empty(), "{code} の応答に値が出た: {found:?}");
        code
    }

    fn watch(&self, operation: &str, variables: Value) -> Watching {
        stream::subscribe(&self.window, operation, variables).expect("始められること")
    }

    /// 断られる購読。 理由を1件流して閉じる。
    fn refuse_watch(&self, operation: &str, variables: Value) -> String {
        let (kinds, code) = drain(&mut self.watch(operation, variables));
        assert!(kinds.len() <= 1, "断られること: {kinds:?}");
        code
    }

    fn studio<T>(&self, f: impl FnOnce(&mut Studio) -> T) -> T {
        f(&mut self.app.state::<AppState>().test_lock_studio())
    }

    fn create(&mut self, name: &str) -> (String, PathBuf) {
        let made = self.accept(
            "create",
            json!({ "input": {
                "operationId": operation_id(), "displayName": name,
                "preset": "single", "tones": [60],
            }}),
        );
        let id = made["r"]["outcome"]["project"]["id"]
            .as_str()
            .unwrap_or_else(|| panic!("作れること: {made}"))
            .to_owned();
        let dir = find_dir(&self.root.join("library"), &id);
        (id, dir)
    }
}

impl Drop for Stage {
    fn drop(&mut self) {
        if let Some(dir) = self.root.parent() {
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}

/// 購読が閉じるまで読み、届いたものの型と、最後の1件の code を返す。 流れてくるのは通知と
/// 断りだけで、どれも値を運ばない。
fn drain(watching: &mut Watching) -> (Vec<String>, String) {
    let (mut kinds, mut code) = (Vec::new(), None);
    loop {
        let message = watching.next();
        let found = leaks(&message.to_string());
        assert!(found.is_empty(), "購読の応答に値が出た: {found:?}");
        if message["type"] == "complete" {
            break;
        }
        let payload = &message["payload"];
        let event = &payload["data"]["r"];
        kinds.extend(event["__typename"].as_str().map(str::to_owned));
        code = payload["errors"][0]["extensions"]["code"]
            .as_str()
            .or_else(|| event["code"].as_str())
            .map(str::to_owned);
    }
    (kinds, code.expect("終わりの理由が最後に届くこと"))
}

fn operation_id() -> String {
    OperationId::generate().as_str().to_owned()
}

/// 名前が `id` のディレクトリ。
fn find_dir(at: &Path, id: &str) -> PathBuf {
    let mut left = vec![at.to_path_buf()];
    while let Some(dir) = left.pop() {
        for entry in std::fs::read_dir(&dir).expect("読めること") {
            let path = entry.expect("読めること").path();
            if path.file_name().is_some_and(|n| n == id) {
                return path;
            }
            if path.is_dir() {
                left.push(path);
            }
        }
    }
    panic!("音源のディレクトリがあること")
}

/// 旧コマンドの失敗が画面へ渡るところまでを通す。 直列化が記録を兼ねる。
fn deny<T>(result: Result<T>) -> AppError {
    let Err(e) = result else {
        panic!("断られること");
    };
    let shown = format!(
        "{} {e:?} {e}",
        serde_json::to_string(&e).expect("直列化できること")
    );
    let found = leaks(&shown);
    assert!(found.is_empty(), "{} に値が出た: {found:?}", e.code);
    e
}

/// 元の失敗の連鎖が抱えているもの。 同じ端末の診断のためだけにある。
fn chain(e: &AppError) -> String {
    let mut out = String::new();
    let mut next = std::error::Error::source(e);
    while let Some(source) = next {
        out.push_str(&format!("{source:?} "));
        next = source.source();
    }
    out
}

fn ust(lyric: &str) -> Vec<u8> {
    format!(
        "[#SETTING]\r\nTempo=120\r\n[#0000]\r\nLength=480\r\nLyric={lyric}\r\nNoteNum=60\r\n[#TRACKEND]\r\n"
    )
    .into_bytes()
}

#[test]
fn 仕込んだ値は_記録にも失敗の応答にも出ない() {
    let (log, local) = Log::install();
    let mut s = Stage::new();
    let logs = s.root.join("logs");
    local.open(Some(logs.clone()));
    let file = format!("{FILE}.ust");

    // 作って開き、値を持つ欄を埋める。
    let (id, dir) = s.create(PROJECT);
    let opened = s.accept("open", json!({ "input": { "project": id } }));
    let lease = opened["r"]["outcome"]["lease"]
        .as_str()
        .unwrap_or_else(|| panic!("開けること: {opened}"))
        .to_owned();
    // ここから下の書き込みを、画面と同じく購読しながら行う。
    let mut changes = s.watch("changes", json!({ "lease": lease }));
    s.accept(
        "settings",
        json!({ "input": { "lease": lease, "operationId": operation_id(), "settings": {
            "distributionName": PACKAGE, "profile": "BOTH", "portraitOpacity": 0.67,
            "author": AUTHOR, "terms": TERMS,
        }}}),
    );

    // 歌詞と曲名。
    let notes = s.studio(|studio| {
        studio
            .import_songs(&ust(LYRIC), &file, &[TITLE.to_owned()])
            .expect("取り込める")
            .into_iter()
            .map(|(song, _)| studio.song_notes(&song).expect("読める"))
            .collect::<Vec<_>>()
    });
    s.seen.push_str(&format!("{notes:?}"));
    s.accept("songs", json!({ "lease": lease }));
    // 題を打つ前の候補は、ファイル名から採る。
    let drafts = s.studio(|studio| studio.song_file_preview(&ust(LYRIC), &file));
    s.seen.push_str(&format!("{:?}", drafts.expect("読める")));

    // 素材、綴り、書き出し。
    let take = s.studio(|studio| {
        let rows = studio.rows_with_takes().expect("録音リストを引ける");
        let mut last = 0;
        for row in &rows {
            last = studio
                .seed_material_for_test(&row.row_id)
                .expect("素材を置ける");
        }
        last
    });
    s.accept(
        "take",
        json!({ "input": {
            "lease": lease, "operationId": operation_id(), "take": take.to_string(), "label": TAKE,
        }}),
    );
    let (spelled, exported) = s.studio(|studio| {
        let item = studio.review_queue().expect("読める").remove(0);
        studio
            .edit_oto_value(&item.key, "offset", 51.0)
            .expect("直せる");
        (item.alias, studio.export_package())
    });
    match exported {
        Ok(done) => s.seen.push_str(&done.written.zip.display().to_string()),
        Err(e) => panic!("書き出せること: {e:?}"),
    }
    s.accept(
        "subbank",
        json!({ "input": {
            "lease": lease, "operationId": operation_id(),
            "voiceColor": VOICE_COLOR, "preset": "single", "tone": 62,
        }}),
    );

    // 校正を引くときの、入力デバイスの識別子。
    let mut ledger = Ledger::open(dir.join("project.db")).expect("台帳を開ける");
    let calibration = Calibration {
        gain: None,
        control: "unavailable".to_owned(),
        peak_dbfs: -9.0,
        settled: true,
        device_id: DEVICE.to_owned(),
        source_channel: 0,
    };
    ledger
        .put_calibration(&calibration, "2027-01-01T00:00:00Z")
        .expect("保存できる");
    s.seen
        .push_str(&format!("{:?}", ledger.calibration_of(DEVICE)));
    drop(ledger);

    // 契約の形に合わない要求。 変数と、一覧に無い文書の側に値がある。
    let mut codes = vec![
        s.refuse("create", json!({ "input": { PROJECT: { LYRIC: TITLE } } })),
        s.refuse(&format!("query Q {{ {PROJECT} }}"), json!({ TITLE: LYRIC })),
        s.refuse(
            "rename",
            json!({ "input": {
                "operationId": operation_id(), "project": PROJECT, "displayName": PROJECT,
            }}),
        ),
        // 購読の口も同じ。 識別子は中身を見ない文字列なので、値を入れても resolver まで届く。
        s.refuse_watch(
            &format!("subscription S {{ {PROJECT} }}"),
            json!({ TITLE: LYRIC }),
        ),
        s.refuse_watch("changes", json!({ "lease": { PROJECT: LYRIC } })),
        s.refuse_watch("changes", json!({ "lease": PROJECT, "after": TITLE })),
        s.refuse_watch("job", json!({ "lease": lease, "job": LYRIC })),
    ];
    assert_eq!(
        codes[3..],
        [
            "graphql.unknown_operation",
            "graphql.invalid_request",
            "runtime.lease_expired",
            "jobs.unknown_job",
        ]
    );

    // 読めない歌詞と、知らない綴り。
    let unreadable =
        deny(s.studio(|studio| {
            studio.import_songs(&ust(UNREADABLE_LYRIC), &file, &[TITLE.to_owned()])
        }));
    let unknown = deny(s.studio(|studio| studio.edit_oto_value(ALIAS, "offset", 1.0)));
    // 値を読んだうえで断ったこと。 手前で断っていれば、値はどこにも届いていない。
    assert_eq!(unreadable.code, "app.unreadable_lyrics");
    assert_eq!(unknown.code, "review.no_such_entry");
    codes.extend([unreadable.code.to_owned(), unknown.code.to_owned()]);

    // 壊れた manifest と、読む権限の無い台帳。
    let (broken, broken_dir) = s.create(BROKEN);
    std::fs::write(
        broken_dir.join("manifest.toml"),
        format!("display_name = {BROKEN}\n"),
    )
    .expect("書ける");
    s.accept("library", Value::Null);
    codes.push(s.refuse("open", json!({ "input": { "project": broken } })));
    let held =
        deny(s.studio(|studio| studio.open_project(broken.parse().expect("UUID であること"))));
    assert!(
        chain(&held).contains(BROKEN),
        "元の失敗が manifest の中身を抱えていること。 抱えていなければ、上の `Debug` は何も確かめていない"
    );

    let (locked, locked_dir) = s.create(PROJECT);
    let db = locked_dir.join("project.db");
    std::fs::set_permissions(&db, std::fs::Permissions::from_mode(0o000)).expect("変えられる");
    codes.push(s.refuse("open", json!({ "input": { "project": locked } })));

    // 仕込んだ値が、どれも実際に届いていること。 断られた2つは、上の code で見た。
    assert!(dir.join("project.db").is_file(), "置き場所の下に音源がある");
    for planted in PLANTED {
        if [UNREADABLE_LYRIC, ALIAS].contains(&planted) {
            continue;
        }
        assert!(s.seen.contains(planted), "{planted} が届いていない");
    }

    // 途中でやめる購読と、音源を閉じて終わる購読。
    let mut queue = s.watch("queue", json!({ "lease": lease }));
    assert_eq!(
        queue.next()["payload"]["data"]["r"]["__typename"],
        "JobQueueCounts"
    );
    queue.unsubscribe();
    assert!(queue.is_quiet(Duration::from_millis(50)));
    let jobs = s.studio(|studio| {
        // 背後の仕事を1つ走らせる。 素材は声ではないので、推定の成否は問わない。
        let _ = studio.re_estimate_take(take);
        studio.close_project().expect("閉じられる");
        studio.jobs()
    });
    let (kinds, _) = drain(&mut changes);
    // 1件目は始めたときの版。 そのあとの書き込みの知らせも届いていること。
    let changed = kinds.iter().filter(|k| *k == "ProjectChanged").count();
    assert!(changed > 1, "{kinds:?}");

    // 背後の仕事が書き終えるのを待たずに読むと、その分を見落とす。 `close_project` は
    // 取り消すだけで、走っているものを待たない。
    assert!(
        jobs.shutdown_and_wait(Duration::from_secs(60)),
        "背後の仕事が終わること"
    );
    local.flush();
    let text = log.text();
    let bundle = Bundles::new(local, Some(logs.clone()));
    let bundle = bundle.draft().expect("控えを作れる").text;
    let local = local_lines(&logs);
    // 購読が返す貸与切れは記録しない。 無い貸与で始めたときも同じ口で返る。
    let recorded = codes.iter().map(String::as_str);
    let recorded = recorded.filter(|code| *code != "runtime.lease_expired");
    for want in recorded.chain([
        "import_songs",
        "export_package",
        "edit_oto_value",
        "operation=\"Create\"",
        "operation=\"Changes\"",
        "job_id=",
        "device_id=DeviceId(",
    ]) {
        assert!(
            text.contains(want),
            "{want} が記録に無い。 受け方が壊れていないか"
        );
    }
    // 失敗の記録は code と段しか持たない。 どの操作で起きたかは span が同じ行に載せる。
    assert!(
        text.lines().any(|line| {
            line.contains("graphql{operation=\"Open\" kind=\"mutation\"}")
                && line.contains("project.manifest_syntax")
        }),
        "失敗の記録から、どの操作で起きたかが分からない"
    );
    // 端末内のログと控えにも、同じ失敗が操作の名前と一緒に届いていること。
    for (outlet, text) in [("端末内のログ", &local), ("診断の控え", &bundle)] {
        assert!(
            text.lines().any(|line| {
                let line: Value = serde_json::from_str(line).expect("1行が1件の JSON であること");
                line["fields"]["code"] == "project.manifest_syntax"
                    && line["spans"][0]["fields"]["operation"] == "Open"
            }),
            "{outlet}に、どの操作で何が失敗したかが無い"
        );
    }
    for (outlet, text) in [
        ("記録", &text),
        ("端末内のログ", &local),
        ("診断の控え", &bundle),
    ] {
        let found: Vec<_> = text
            .lines()
            .filter(|line| !leaks(line).is_empty())
            .take(10)
            .collect();
        assert!(
            found.is_empty(),
            "{outlet}に値が出た:\n{}",
            found.join("\n")
        );
        // 台帳の綴りは仮名1字のことがあり、文言の字と紛れる。 鍵は（音高, 綴り）の順なので、
        // 文字列として記録されれば、綴りの直後で引用符が閉じる。
        assert!(
            !text.contains(&format!("{spelled}\"")),
            "綴りが{outlet}に出た"
        );
    }
}

/// 端末内のログのファイルを全部つないだもの。
fn local_lines(dir: &Path) -> String {
    std::fs::read_dir(dir)
        .expect("ログの置き場所があること")
        .map(|e| std::fs::read_to_string(e.expect("読める").path()).expect("読める"))
        .collect()
}
