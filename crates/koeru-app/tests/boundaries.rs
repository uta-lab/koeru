//! 画面との境界が、移行の途中で広がらないことを確かめる（`DEC-NWRM7M`、`DEC-RM0QCP`）。
//!
//! GraphQL へ移し終えていないので、旧コマンドはまだ0件にできない。 いまあるものを並べ、
//! 増えたら落とす。

#[path = "../../koeru-model/tests/purity/source.rs"]
mod source;

use std::collections::BTreeSet;
use std::path::Path;

use source::{product_lines, walk};

/// GraphQL の運び口。 領域が増えても変わらない。
const TRANSPORT: [&str; 4] = [
    "graphql_ack",
    "graphql_execute",
    "graphql_subscribe",
    "graphql_unsubscribe",
];

/// 最後まで残る旧コマンド。 移したら、ここからも消す。
const LEGACY: [&str; 3] = ["reveal_project", "reveal_release", "stop_preview"];

/// 移す変更がもう出ている旧コマンド。 どれから入るか決まっていないので、消えていても
/// 落とさない。 全部入ったら、この一覧を消す。
const LEGACY_LEAVING: [&str; 16] = [
    "confirm_all_entries",
    "confirm_entry",
    "edit_oto_value",
    "finish_take",
    "otos_of_take",
    "pending_work",
    "preroll_ms",
    "rerecord_entry",
    "revert_oto_value",
    "review_queue",
    "review_summary",
    "stale_takes",
    "stop_envelope_stream",
    "stream_envelope",
    "switch_review_mode",
    "validate_otos",
];

/// Channel を持ってよいファイル。 `commands.rs` は `stream_envelope` が消えたら外す。
const CHANNEL_ALLOWED: [&str; 2] = ["commands.rs", "graphql_stream.rs"];

/// `#[tauri::command]` が付いた関数の名前。 名前を読めない書き方は落とす。
fn commands(text: &str) -> Vec<String> {
    let lines: Vec<String> = product_lines(text).collect();
    let mut names = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        if !is_command(line) {
            continue;
        }
        let name = lines[i..]
            .iter()
            .filter(|l| !l.trim_start().starts_with("//"))
            .find_map(|l| l.split_once("fn ").map(|(_, rest)| rest))
            .and_then(|rest| rest.split(['(', '<']).next())
            .unwrap_or_else(|| panic!("{} 行目のコマンドの名前を読めない", i + 1));
        names.push(name.trim().to_owned());
    }
    names
}

fn is_command(line: &str) -> bool {
    let Some(attribute) = line.trim_start().strip_prefix("#[") else {
        return false;
    };
    let path = attribute.split(['(', ']']).next().unwrap_or_default();
    path.rsplit("::").next() == Some("command")
}

fn has_channel(text: &str) -> bool {
    product_lines(text).any(|line| {
        let code = line.split("//").next().unwrap_or_default();
        ["ipc::Channel", "ipc::JavaScriptChannelId", "ipc::*"]
            .iter()
            .any(|name| code.contains(name))
    })
}

fn sources(mut f: impl FnMut(&str, &str)) {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = 0_usize;
    walk(&src, &mut |path, text| {
        files += 1;
        let name = path.strip_prefix(&src).unwrap_or(path).to_string_lossy();
        f(&name.replace('\\', "/"), text);
    });
    assert!(files >= 20, "走査したファイルが少なすぎる: {files}");
}

#[test]
fn 旧コマンドが増えていない() {
    let mut found = BTreeSet::new();
    sources(|_, text| found.extend(commands(text)));

    let known = [&TRANSPORT[..], &LEGACY, &LEGACY_LEAVING].concat();
    let added: Vec<&String> = found
        .iter()
        .filter(|name| !known.contains(&name.as_str()))
        .collect();
    assert!(
        added.is_empty(),
        "新しい操作は GraphQL に足す（`DEC-NWRM7M`）: {added:?}"
    );
    let gone: Vec<&str> = [&TRANSPORT[..], &LEGACY]
        .concat()
        .into_iter()
        .filter(|name| !found.contains(*name))
        .collect();
    assert!(
        gone.is_empty(),
        "コードに無いコマンドが一覧に残っている: {gone:?}"
    );
}

#[test]
fn 用途ごとの_channel_が増えていない() {
    let mut holders = Vec::new();
    sources(|name, text| {
        if has_channel(text) {
            holders.push(name.to_owned());
        }
    });
    let added: Vec<&String> = holders
        .iter()
        .filter(|name| !CHANNEL_ALLOWED.contains(&name.as_str()))
        .collect();
    assert!(
        added.is_empty(),
        "流し続けるものは GraphQL の Subscription にする（`DEC-RM0QCP`）: {added:?}"
    );
    assert!(
        holders.iter().any(|name| name == "graphql_stream.rs"),
        "運び口の Channel も見つからない。 読み方が壊れていないか: {holders:?}"
    );
}

/// 検査そのものを検査する（`DEC-60V7MK`）。 読み方が壊れると、上の検査は黙って通る。
#[test]
fn コマンドと_channel_の書き方を拾う() {
    let src = "#[tauri::command(async)]\n#[specta::specta]\n/// fn doc(\npub fn one(a: u32) {}\n#[command]\nasync fn two<R: Runtime>(\n) {}\n// #[tauri::command]\n#[derive(Debug)]\nfn three() {}\n";
    assert_eq!(commands(src), ["one", "two"]);

    for used in [
        "use tauri::ipc::Channel;",
        "use tauri::{State, ipc::{Channel, Response}};",
        "fn f(c: tauri::ipc::Channel<u8>) {}",
        "use tauri::ipc::*;",
    ] {
        assert!(has_channel(used), "{used}");
    }
    assert!(!has_channel("Source::Channel(1) // ipc::Channel"));
}
