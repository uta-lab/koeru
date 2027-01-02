//! `cargo xtask reentry`（D05）を、使い捨ての git リポジトリに対して外から叩く。
//!
//! 見るのは、比べられない場合と、root が消えた・置き換えられた場合が、別々の状態として出ること。
//! 8.2 の行（missing baseline / deleted root / unknown successor）はここが守る。
//!
//! fixture の ID は領域を小文字の `fix` にする。 大文字で書くと、実リポジトリの
//! `check-references` が実在しない ID として落とす。

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::Value;

const OLD: &str = "DEC-fix-001";
const NEW: &str = "DEC-fix-002";
const NEWER: &str = "DEC-fix-003";

const OLD_PATH: &str = "meta/decisions/DEC-fix-001.toml";
const NEW_PATH: &str = "meta/decisions/DEC-fix-002.toml";
const NEWER_PATH: &str = "meta/decisions/DEC-fix-003.toml";

const CHECKPOINT: &str = ".git/koeru/checkpoint.json";

/// 採用済みの判断。 `extra` に欄を足す。
fn decision(id: &str, status: &str, extra: &str) -> String {
    format!(
        "schema = 'decision'
id = '{id}'
title = '判断'
status = '{status}'
owner = 'x'
options = ['a', 'b']
selected = 'a'
rationale = '理由'
review_triggers = ['t']
{extra}"
    )
}

/// 一時ディレクトリに組んだ git リポジトリ。
struct Fixture {
    /// この試験だけが使うディレクトリ。 リポジトリと、足す worktree を並べて置く。
    base: PathBuf,
    root: PathBuf,
}

struct Run {
    code: i32,
    stdout: String,
    stderr: String,
}

impl Run {
    fn succeeded(&self) -> &Self {
        assert_eq!(
            self.code, 0,
            "stdout:\n{}\nstderr:\n{}",
            self.stdout, self.stderr
        );
        self
    }

    fn failed(&self) -> &Self {
        assert_eq!(
            self.code, 1,
            "stdout:\n{}\nstderr:\n{}",
            self.stdout, self.stderr
        );
        self
    }
}

fn run_in(dir: &Path, program: &str, args: &[&str]) -> Run {
    let out = Command::new(program)
        .current_dir(dir)
        .args(args)
        .output()
        .expect("起動できる");
    Run {
        code: out.status.code().expect("終了コードがある"),
        stdout: String::from_utf8(out.stdout).expect("stdout が UTF-8"),
        stderr: String::from_utf8(out.stderr).expect("stderr が UTF-8"),
    }
}

impl Fixture {
    /// 判断を1件持つリポジトリを作って、commit する。 名前は試験ごとに変える。
    fn new(name: &str) -> Self {
        let base = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join("xtask-reentry")
            .join(name);
        if base.exists() {
            fs::remove_dir_all(&base).expect("前の実行の fixture を消せる");
        }
        let root = base.join("repo");
        fs::create_dir_all(&root).expect("根を作れる");
        let fx = Self { base, root };
        fx.git(&["init", "-q"]);
        fx.git(&["checkout", "-q", "-b", "main"]);
        for (k, v) in [
            ("user.name", "fixture"),
            ("user.email", "fixture@example.invalid"),
            ("commit.gpgsign", "false"),
            ("core.autocrlf", "false"),
        ] {
            fx.git(&["config", k, v]);
        }
        fx.write("specs/fix.fsl", "model Fix {\n}\n");
        fx.write(OLD_PATH, &decision(OLD, "accepted", ""));
        fx.commit("first");
        fx
    }

    fn write(&self, rel: &str, text: &str) {
        let path = self.root.join(rel);
        fs::create_dir_all(path.parent().expect("親がある")).expect("親を作れる");
        fs::write(path, text).expect("書ける");
    }

    fn remove(&self, rel: &str) {
        fs::remove_file(self.root.join(rel)).expect("消せる");
    }

    fn git(&self, args: &[&str]) -> String {
        let run = run_in(&self.root, "git", args);
        assert_eq!(run.code, 0, "git {args:?} が失敗した: {}", run.stderr);
        run.stdout.trim().to_owned()
    }

    fn commit(&self, message: &str) -> String {
        self.git(&["add", "-A"]);
        self.git(&["commit", "-q", "-m", message]);
        self.git(&["rev-parse", "HEAD"])
    }

    fn xtask(&self, args: &[&str]) -> Run {
        run_in(&self.root, env!("CARGO_BIN_EXE_xtask"), args)
    }

    fn save(&self, roots: &[&str]) -> Run {
        let mut args = vec!["reentry", "save"];
        for root in roots {
            args.extend(["--root", root]);
        }
        self.xtask(&args)
    }

    fn show(&self) -> Run {
        self.xtask(&["reentry", "show"])
    }

    /// `show --format json` の中身と、終了コード。 手元のパスが出ていないことも見る。
    fn json(&self) -> (Value, i32) {
        let run = self.xtask(&["reentry", "show", "--format", "json"]);
        let base = self.base.display().to_string();
        assert!(
            !run.stdout.contains(&base),
            "手元のパスが出ている:\n{}",
            run.stdout
        );
        let value: Value = serde_json::from_str(&run.stdout)
            .unwrap_or_else(|e| panic!("JSON ではない: {e}\n{}\n{}", run.stdout, run.stderr));
        assert_eq!(value["command"], "reentry");
        assert_eq!(value["ok"], run.code == 0, "{}", run.stdout);
        (value, run.code)
    }

    fn write_checkpoint(&self, text: &str) {
        self.write(CHECKPOINT, text);
    }

    fn read_checkpoint(&self) -> String {
        fs::read_to_string(self.root.join(CHECKPOINT)).expect("保存がある")
    }
}

fn checkpoint_json(commit: &str, roots: &str) -> String {
    format!(r#"{{"schema":"reentry-checkpoint","version":1,"commit":"{commit}","roots":{roots}}}"#)
}

fn status(v: &Value) -> &str {
    v["reentry"]["status"].as_str().expect("状態がある")
}

/// root の1件の状態。
fn root_of<'a>(v: &'a Value, id: &str) -> &'a Value {
    v["reentry"]["roots"]
        .as_array()
        .expect("root の並びがある")
        .iter()
        .find(|r| r["id"] == id)
        .unwrap_or_else(|| panic!("{id} の状態が無い: {v}"))
}

fn codes(v: &Value) -> Vec<&str> {
    v["diagnostics"]
        .as_array()
        .expect("診断の並びがある")
        .iter()
        .filter_map(|d| d["code"].as_str())
        .collect()
}

fn strings(v: &Value) -> Vec<&str> {
    v.as_array()
        .expect("並び")
        .iter()
        .map(|s| s.as_str().expect("文字列"))
        .collect()
}

/// 比較の出力にある変化のうち、この分類のもの。
fn changes<'a>(v: &'a Value, class: &str) -> &'a [Value] {
    v["reentry"]["context"]["changes"][class]
        .as_array()
        .map_or(&[], Vec::as_slice)
}

#[test]
fn 基準点が無ければ_何も推測せず_比較もしない() {
    let fx = Fixture::new("missing");
    let (v, code) = fx.json();
    assert_eq!(code, 1);
    assert_eq!(status(&v), "no-checkpoint");
    assert_eq!(v["reentry"]["checkpoint"], Value::Null);
    assert_eq!(v["reentry"]["context"], Value::Null);
    assert_eq!(v["reentry"]["roots"], Value::Array(Vec::new()));
    assert_eq!(codes(&v), ["reentry.no-checkpoint"]);

    let run = fx.show();
    run.failed();
    assert!(run.stdout.contains("推測しない"), "{}", run.stdout);
}

#[test]
fn 保存は_git_の管理ディレクトリに_4つの欄だけを書く() {
    let fx = Fixture::new("shape");
    let head = fx.git(&["rev-parse", "HEAD"]);
    fx.save(&[OLD, OLD]).succeeded();

    let saved: Value = serde_json::from_str(&fx.read_checkpoint()).expect("JSON");
    let keys: Vec<&String> = saved.as_object().expect("object").keys().collect();
    assert_eq!(keys, ["commit", "roots", "schema", "version"]);
    assert_eq!(saved["schema"], "reentry-checkpoint");
    assert_eq!(saved["version"], 1);
    assert_eq!(saved["commit"], head.as_str());
    assert_eq!(strings(&saved["roots"]), [OLD]);
    assert_eq!(
        fx.git(&["status", "--porcelain", "--untracked-files=all"]),
        ""
    );
}

#[test]
fn 保存は_id_でない_root_と_版に無い_root_を受けず_何も書かない() {
    let fx = Fixture::new("reject");
    let path = fx.save(&[OLD_PATH]);
    path.failed();
    assert!(path.stderr.contains("ID だけ"), "{}", path.stderr);
    let unknown = fx.save(&[OLD, NEW]);
    unknown.failed();
    assert!(unknown.stderr.contains(NEW), "{}", unknown.stderr);
    assert!(!fx.root.join(CHECKPOINT).exists());
}

#[test]
fn 保存し直すと_前の基準点を出す() {
    let fx = Fixture::new("resave");
    let first = fx.git(&["rev-parse", "HEAD"]);
    fx.save(&[OLD]).succeeded();
    fx.write(NEW_PATH, &decision(NEW, "accepted", ""));
    fx.commit("second");
    let run = fx.save(&[NEW]);
    run.succeeded();
    assert!(run.stdout.contains(&first), "{}", run.stdout);
    assert!(run.stdout.contains(OLD), "{}", run.stdout);
}

#[test]
fn 未コミットの変更は基準点に入らないと言う() {
    let fx = Fixture::new("dirty");
    fx.write(NEW_PATH, &decision(NEW, "accepted", ""));
    let run = fx.save(&[OLD]);
    run.succeeded();
    assert!(run.stdout.contains("未コミット"), "{}", run.stdout);
    // 作業ツリーにしか無い root は、基準点にできない。
    fx.save(&[NEW]).failed();
}

#[test]
fn 何も変わっていなければ_unchanged() {
    let fx = Fixture::new("unchanged");
    fx.save(&[OLD]).succeeded();
    let (v, code) = fx.json();
    assert_eq!(code, 0);
    assert_eq!(status(&v), "unchanged");
    assert_eq!(root_of(&v, OLD)["state"], "present");
    assert_eq!(v["reentry"]["baseline_is_ancestor"], true);
    assert!(v["reentry"]["context"].is_object());

    let run = fx.show();
    run.succeeded();
    assert!(run.stdout.contains("`unchanged`"), "{}", run.stdout);
    assert!(run.stdout.contains("見ていない"), "{}", run.stdout);
}

#[test]
fn 記録が変われば_changed_で_比較は_context_の分類で出る() {
    let fx = Fixture::new("changed");
    fx.save(&[OLD]).succeeded();
    // commit していない変更も、作業ツリーを読むので出る。
    fx.write(
        OLD_PATH,
        &decision(
            OLD,
            "accepted",
            "constraint_label = 'x'\nconstraint = 'y'\n",
        ),
    );
    let (v, code) = fx.json();
    assert_eq!(code, 0);
    assert_eq!(status(&v), "changed");
    assert_eq!(root_of(&v, OLD)["state"], "present");
    assert!(changes(&v, "changed").iter().any(|c| c["id"] == OLD), "{v}");

    // `--at` で読む地点を選べる。 HEAD には変更が無い。
    let at_head = fx.xtask(&["reentry", "show", "--at", "HEAD", "--format", "json"]);
    at_head.succeeded();
    assert!(
        at_head.stdout.contains(r#""status":"unchanged""#),
        "{}",
        at_head.stdout
    );
}

#[test]
fn 置き換えられた_root_は_後継が分かっている状態で_後継も現在の文脈に入る() {
    let fx = Fixture::new("superseded");
    fx.save(&[OLD]).succeeded();
    fx.write(
        OLD_PATH,
        &decision(OLD, "superseded", &format!("superseded_by = '{NEW}'\n")),
    );
    fx.write(
        NEW_PATH,
        &decision(NEW, "accepted", &format!("supersedes = ['{OLD}']\n")),
    );
    fx.commit("supersede");
    let (v, code) = fx.json();
    assert_eq!(code, 0);
    assert_eq!(status(&v), "changed");
    assert_eq!(root_of(&v, OLD)["state"], "superseded-successor-known");
    assert_eq!(strings(&root_of(&v, OLD)["successors"]), [NEW]);
    assert!(
        changes(&v, "superseded").iter().any(|c| c["id"] == OLD),
        "{v}"
    );
    assert!(changes(&v, "added").iter().any(|c| c["id"] == NEW), "{v}");
    // 後継を root に足したことは、対応の変化として数えない。
    assert!(changes(&v, "unresolved-mapping").is_empty(), "{v}");
}

#[test]
fn 置き換えられたと書くだけで後継が無ければ_分からないと出す() {
    let fx = Fixture::new("superseded-unknown");
    fx.save(&[OLD]).succeeded();
    fx.write(OLD_PATH, &decision(OLD, "superseded", ""));
    fx.commit("mark");
    let (v, code) = fx.json();
    assert_eq!(code, 0);
    assert_eq!(root_of(&v, OLD)["state"], "superseded-successor-unknown");
    assert!(strings(&root_of(&v, OLD)["successors"]).is_empty());
    let run = fx.show();
    assert!(run.stdout.contains("後継は分からない"), "{}", run.stdout);
}

#[test]
fn 名指された後継が無ければ_後継が分かったことにしない() {
    let fx = Fixture::new("named-missing");
    fx.save(&[OLD]).succeeded();
    fx.write(
        OLD_PATH,
        &decision(OLD, "superseded", &format!("superseded_by = '{NEW}'\n")),
    );
    fx.commit("dangling");
    let (v, _) = fx.json();
    assert_eq!(root_of(&v, OLD)["state"], "superseded-successor-unknown");
    assert!(strings(&root_of(&v, OLD)["successors"]).is_empty());
    assert_eq!(strings(&root_of(&v, OLD)["named_successors"]), [NEW]);
}

#[test]
fn 後継の後継まで辿り_現在の記録を出す() {
    let fx = Fixture::new("chain");
    fx.save(&[OLD]).succeeded();
    fx.write(
        OLD_PATH,
        &decision(OLD, "superseded", &format!("superseded_by = '{NEW}'\n")),
    );
    fx.write(
        NEW_PATH,
        &decision(
            NEW,
            "superseded",
            &format!("supersedes = ['{OLD}']\nsuperseded_by = '{NEWER}'\n"),
        ),
    );
    fx.write(
        NEWER_PATH,
        &decision(NEWER, "accepted", &format!("supersedes = ['{NEW}']\n")),
    );
    fx.commit("chain");
    let (v, _) = fx.json();
    assert_eq!(root_of(&v, OLD)["state"], "superseded-successor-known");
    assert_eq!(strings(&root_of(&v, OLD)["successors"]), [NEWER]);
    assert_eq!(strings(&root_of(&v, OLD)["named_successors"]), [NEW, NEWER]);
}

#[test]
fn 消えた_root_で後継の記録が無ければ_消えて後継は分からない() {
    let fx = Fixture::new("removed-unknown");
    fx.save(&[OLD]).succeeded();
    fx.remove(OLD_PATH);
    // 別の判断が足されていても、後継とは推測しない。
    fx.write(NEW_PATH, &decision(NEW, "accepted", ""));
    fx.commit("remove");
    let (v, code) = fx.json();
    assert_eq!(code, 0);
    assert_eq!(status(&v), "changed");
    assert_eq!(root_of(&v, OLD)["state"], "removed-successor-unknown");
    assert!(strings(&root_of(&v, OLD)["successors"]).is_empty());
    assert!(strings(&root_of(&v, OLD)["named_successors"]).is_empty());
    assert!(changes(&v, "removed").iter().any(|c| c["id"] == OLD), "{v}");
    let run = fx.show();
    run.succeeded();
    assert!(
        run.stdout.contains("消えた。 後継は分からない"),
        "{}",
        run.stdout
    );
}

#[test]
fn 消えた_root_を後継が名指していれば_後継が分かっている() {
    let fx = Fixture::new("removed-known");
    fx.save(&[OLD]).succeeded();
    fx.remove(OLD_PATH);
    fx.write(
        NEW_PATH,
        &decision(NEW, "accepted", &format!("supersedes = ['{OLD}']\n")),
    );
    fx.commit("replace");
    let (v, code) = fx.json();
    assert_eq!(code, 0);
    assert_eq!(root_of(&v, OLD)["state"], "removed-successor-known");
    assert_eq!(strings(&root_of(&v, OLD)["successors"]), [NEW]);
    assert!(changes(&v, "added").iter().any(|c| c["id"] == NEW), "{v}");
}

#[test]
fn 消えた_root_の後継は_基準点の版の結びつきからも分かる() {
    let fx = Fixture::new("removed-known-before");
    fx.write(
        OLD_PATH,
        &decision(OLD, "superseded", &format!("superseded_by = '{NEW}'\n")),
    );
    fx.write(
        NEW_PATH,
        &decision(NEW, "accepted", &format!("supersedes = ['{OLD}']\n")),
    );
    fx.commit("already superseded");
    fx.save(&[OLD]).succeeded();
    // 旧い記録を消す変更は、後継の欄からも ID を外す。
    fx.remove(OLD_PATH);
    fx.write(NEW_PATH, &decision(NEW, "accepted", ""));
    fx.commit("drop old");
    let (v, _) = fx.json();
    assert_eq!(root_of(&v, OLD)["state"], "removed-successor-known");
    assert_eq!(strings(&root_of(&v, OLD)["successors"]), [NEW]);
}

#[test]
fn 取り消された置き換えは_基準点の版から生き返らせない() {
    let fx = Fixture::new("retracted");
    fx.write(
        NEW_PATH,
        &decision(NEW, "accepted", &format!("supersedes = ['{OLD}']\n")),
    );
    fx.commit("claimed");
    fx.save(&[OLD]).succeeded();
    fx.write(NEW_PATH, &decision(NEW, "accepted", ""));
    fx.commit("retracted");
    let (v, _) = fx.json();
    assert_eq!(root_of(&v, OLD)["state"], "present");
}

#[test]
fn 基準点の_commit_が手元に無ければ_比べずに現在の文脈だけを出す() {
    let fx = Fixture::new("commit-missing");
    fx.write(NEW_PATH, &decision(NEW, "accepted", ""));
    fx.commit("two decisions");
    fx.git(&["checkout", "-q", "-b", "side"]);
    fx.write("docs/side.md", "side\n");
    let gone = fx.commit("side");
    fx.save(&[OLD, NEW]).succeeded();
    fx.git(&["checkout", "-q", "main"]);
    fx.git(&["branch", "-q", "-D", "side"]);
    fx.git(&["reflog", "expire", "--expire=now", "--all"]);
    fx.git(&["gc", "-q", "--prune=now"]);
    let spec = format!("{gone}^{{commit}}");
    assert_ne!(
        run_in(&fx.root, "git", &["cat-file", "-e", &spec]).code,
        0,
        "前提: commit が消えている"
    );
    fx.remove(NEW_PATH);

    let (v, code) = fx.json();
    assert_eq!(code, 1);
    assert_eq!(status(&v), "baseline-commit-missing");
    assert_eq!(v["reentry"]["checkpoint"]["commit"], gone.as_str());
    assert_eq!(root_of(&v, OLD)["state"], "present");
    // 無い root は、消えたとは言わない。 基準点に在ったかを確かめられない。
    assert_eq!(root_of(&v, NEW)["state"], "absent");
    assert!(v["reentry"]["context"].is_object(), "{v}");
    assert_eq!(v["reentry"]["context"]["changes"], Value::Null);
    assert_eq!(v["reentry"]["baseline_is_ancestor"], Value::Null);
    assert!(
        codes(&v).contains(&"reentry.baseline-commit-missing"),
        "{v}"
    );
    assert!(!codes(&v).contains(&"context.root-not-found"), "{v}");
}

#[test]
fn 保存の版が違えば_中身を使わず_上書きは指定が要る() {
    let fx = Fixture::new("version");
    let text = r#"{"schema":"reentry-checkpoint","version":2,"anything":"else"}"#;
    fx.write_checkpoint(text);
    let (v, code) = fx.json();
    assert_eq!(code, 1);
    assert_eq!(status(&v), "checkpoint-version-unsupported");
    assert_eq!(v["reentry"]["checkpoint"], Value::Null);
    assert_eq!(v["reentry"]["context"], Value::Null);

    fx.save(&[OLD]).failed();
    assert_eq!(fx.read_checkpoint(), text);
    fx.xtask(&["reentry", "save", "--root", OLD, "--replace"])
        .succeeded();
    fx.show().succeeded();
}

#[test]
fn 壊れた保存は_どれも_壊れていると出し_保存の値を写さない() {
    let fx = Fixture::new("broken");
    let head = fx.git(&["rev-parse", "HEAD"]);
    let roots = format!(r#"["{OLD}"]"#);
    let marker = "/home/someone/secret";
    let cases = [
        "not json".to_owned(),
        "[]".to_owned(),
        checkpoint_json(&head, &roots).replace("reentry-checkpoint", marker),
        checkpoint_json(&head, &roots).replace(r#""version":1"#, r#""version":"1""#),
        checkpoint_json(&head, &roots).replace(r#""version":1"#, r#""version":1,"name":"x""#),
        checkpoint_json("main", &roots),
        checkpoint_json(&head[..12], &roots),
        checkpoint_json(&head, "[]"),
        checkpoint_json(&head, &format!(r#"["{marker}"]"#)),
        checkpoint_json(&head, &format!(r#"["{OLD}", 3]"#)),
    ];
    for text in &cases {
        fx.write_checkpoint(text);
        let (v, code) = fx.json();
        assert_eq!(code, 1, "{text}");
        assert_eq!(status(&v), "checkpoint-broken", "{text}");
        assert_eq!(v["reentry"]["context"], Value::Null, "{text}");
        assert!(!v.to_string().contains(marker), "{v}");
        fx.save(&[OLD]).failed();
        assert_eq!(&fx.read_checkpoint(), text);
    }
}

#[test]
fn root_が基準点の版に無ければ_比べない() {
    let fx = Fixture::new("not-in-baseline");
    let head = fx.git(&["rev-parse", "HEAD"]);
    fx.write_checkpoint(&checkpoint_json(&head, &format!(r#"["{NEW}"]"#)));
    let (v, code) = fx.json();
    assert_eq!(code, 1);
    assert_eq!(status(&v), "root-not-in-baseline");
    assert_eq!(root_of(&v, NEW)["state"], "not-in-baseline");
    assert_eq!(v["reentry"]["context"], Value::Null);
}

#[test]
fn 基準点が祖先でなければ_そう言う() {
    let fx = Fixture::new("off-history");
    fx.git(&["checkout", "-q", "-b", "side"]);
    fx.write("docs/side.md", "side\n");
    fx.commit("side");
    fx.save(&[OLD]).succeeded();
    fx.git(&["checkout", "-q", "main"]);
    let (v, code) = fx.json();
    assert_eq!(code, 0);
    assert_eq!(status(&v), "unchanged");
    assert_eq!(v["reentry"]["baseline_is_ancestor"], false);
    assert!(codes(&v).contains(&"reentry.baseline-not-ancestor"), "{v}");
}

#[test]
fn worktree_で保存した基準点は_本体からも読める() {
    let fx = Fixture::new("worktree");
    let other = fx.base.join("other");
    let other_text = other.to_str().expect("UTF-8 の path");
    fx.git(&["worktree", "add", "-q", "-b", "other", other_text]);
    run_in(
        &other,
        env!("CARGO_BIN_EXE_xtask"),
        &["reentry", "save", "--root", OLD],
    )
    .succeeded();
    fx.git(&["worktree", "remove", other_text]);
    let (v, code) = fx.json();
    assert_eq!(code, 0);
    assert_eq!(status(&v), "unchanged");
}

#[test]
fn context_が不完全なら_比べても失敗で終わる() {
    let fx = Fixture::new("incomplete");
    fx.write(
        NEW_PATH,
        &decision(NEW, "accepted", &format!("supersedes = ['{OLD}']\n")),
    );
    fx.commit("two required");
    fx.save(&[OLD]).succeeded();
    let run = fx.xtask(&["reentry", "show", "--budget", "1", "--format", "json"]);
    run.failed();
    assert!(
        run.stdout.contains("context.required-over-budget"),
        "{}",
        run.stdout
    );
}

#[test]
fn 読む版を解決できなければ_json_でも封筒で返す() {
    let fx = Fixture::new("unresolved-at");
    let run = fx.xtask(&["reentry", "show", "--at", "no-such-rev", "--format", "json"]);
    run.failed();
    let v: Value = serde_json::from_str(&run.stdout)
        .unwrap_or_else(|e| panic!("JSON ではない: {e}\n{}\n{}", run.stdout, run.stderr));
    assert_eq!(v["command"], "reentry");
    assert_eq!(v["ok"], false);
    assert_eq!(codes(&v), ["reentry.revision-unresolved"]);
}

#[test]
fn 受けない引数は_使い方を出して失敗する() {
    let fx = Fixture::new("arguments");
    for args in [
        &["reentry"][..],
        &["reentry", "diff"],
        &["reentry", "save"],
        &["reentry", "save", "--root"],
        &["reentry", "show", "--root", OLD],
        &["reentry", "show", "--from", "HEAD"],
        &["reentry", "show", "--budget", "0"],
    ] {
        let run = fx.xtask(args);
        run.failed();
        assert!(run.stderr.contains("使い方"), "{args:?}: {}", run.stderr);
    }
}
