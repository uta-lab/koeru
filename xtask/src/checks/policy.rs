//! `design/policy.toml` を読み、`check-meta` の一部として当てる（`DEC-Q9VX1S`）。
//!
//! 何を禁じるかの値は `policy.toml` が持ち、ここは当て方だけを持つ。
//!
//! - meta の記録が、GitHub に残す経緯の欄を持たない
//! - workflow が、Issue と PR の文から起きず、その文を式で引かない
//! - Issue のひな形が、担当を自動で付けない
//!
//! 式として読むのは `${{ … }}` の中と `if:` の値。 GitHub の式は大文字小文字を区別しないので、
//! ここも区別しない。 `github` を添字で引く式は、何を引くか確かめられないので落とす。
//!
//! 見ないもの。 workflow を足す PR のレビューで見る。
//!
//! - `run:` の中で `gh` や `GITHUB_EVENT_PATH` から読んだ文、`github.event_path`
//! - ほかの step や job の出力を通した文
//! - 流れの形（`{if: …}`）に `${{ }}` を付けずに書いた条件と、YAML の別名で写した条件
//! - `.github/actions/` の composite action の中

use std::collections::BTreeSet;
use std::path::Path;

use super::CheckContext;
use crate::diagnostic::{Location, Report};
use crate::repo::RepoView;

const POLICY: &str = "design/policy.toml";
/// このひな形があるのに決まりが無ければ落とす。 決まりを消しただけで、検査が黙って外れない。
const SIGNAL_FORM: &str = ".github/ISSUE_TEMPLATE/design-signal.yml";
const WORKFLOWS: &str = ".github/workflows";
const FORMS: &str = ".github/ISSUE_TEMPLATE";
/// `github.event` の下で、題や本文を持つ塊。
const PAYLOADS_WITH_TEXT: &[&str] = &["issue", "comment", "pull_request", "review", "discussion"];

struct Policy {
    github_only_fields: Vec<String>,
    forbidden_triggers: Vec<String>,
    forbidden_event_fields: Vec<String>,
    forbidden_form_keys: Vec<String>,
}

pub(super) fn check_policy(ctx: &CheckContext<'_>, rep: &mut Report) {
    let view = RepoView::working_tree(ctx.root);
    let text = match view.read(POLICY) {
        Ok(Some(text)) => text,
        Ok(None) => {
            if view.exists(SIGNAL_FORM) {
                rep.error_code(
                    "policy.missing",
                    format!("{SIGNAL_FORM} があるのに {POLICY} が無い"),
                );
            }
            return;
        }
        Err(e) => {
            rep.error_code("policy.unreadable", format!("{POLICY}: {e}"));
            return;
        }
    };
    let policy = match parse(&text) {
        Ok(policy) => policy,
        Err(problems) => {
            for p in problems {
                rep.error_at(
                    "policy.invalid",
                    Some(Location::new(ctx.root.join(POLICY), None)),
                    format!("{POLICY}: {p}"),
                );
            }
            return;
        }
    };

    for e in ctx.entries {
        let mut found = Vec::new();
        fields_in(&e.table, "", &policy.github_only_fields, &mut found);
        for field in found {
            rep.error_at(
                "policy.process-field-in-meta",
                Some(Location::new(&e.path, None)),
                format!(
                    "{}: `{field}` は Issue と PR に残す経緯で、meta の記録には写さない（{POLICY}）",
                    e.path.display()
                ),
            );
        }
    }

    let workflows = each_file(
        &view,
        WORKFLOWS,
        &[".yml", ".yaml"],
        rep,
        |rel, text, rep| {
            check_workflow(ctx.root, rel, text, &policy, rep);
        },
    );
    let forms = each_file(
        &view,
        FORMS,
        &[".yml", ".yaml", ".md"],
        rep,
        |rel, text, rep| {
            for key in &policy.forbidden_form_keys {
                if has_top_level_key(text, key) {
                    rep.error_at(
                        "policy.form-key",
                        Some(Location::new(ctx.root.join(rel), None)),
                        format!("{rel}: Issue のひな形に `{key}` を置かない（{POLICY}）"),
                    );
                }
            }
        },
    );
    rep.note_code(
        "policy.checked",
        format!(
            "{POLICY}: meta のファイル {}、workflow {workflows}、Issue のひな形 {forms} を見た",
            ctx.entries.len()
        ),
    );
}

/// `dir` の下の、`suffixes` のファイルを読んで渡す。 返すのは読めた数。
fn each_file(
    view: &RepoView,
    dir: &str,
    suffixes: &[&str],
    rep: &mut Report,
    mut f: impl FnMut(&str, &str, &mut Report),
) -> usize {
    for why in view.unreadable_dirs(dir) {
        rep.error_code("policy.unreadable", why);
    }
    let mut count = 0;
    for rel in view.walk(dir) {
        if !suffixes.iter().any(|s| rel.ends_with(s)) {
            continue;
        }
        match view.read(&rel) {
            Ok(Some(text)) => {
                count += 1;
                f(&rel, &text, rep);
            }
            Ok(None) => rep.error_code("policy.unreadable", format!("{rel}: 読めない")),
            Err(e) => rep.error_code("policy.unreadable", format!("{rel}: {e}")),
        }
    }
    count
}

/// 形が合わなければ、合わない所を全部返す。
fn parse(text: &str) -> Result<Policy, Vec<String>> {
    let mut table = text
        .parse::<toml::Table>()
        .map_err(|e| vec![format!("TOML として読めない: {e}")])?;
    let mut problems = Vec::new();
    if table
        .remove("schema")
        .as_ref()
        .and_then(toml::Value::as_str)
        != Some("design-policy")
    {
        problems.push("`schema = 'design-policy'` が無い".to_owned());
    }
    let mut process = section(&mut table, "process", &mut problems);
    let mut untrusted = section(&mut table, "untrusted_text", &mut problems);
    let policy = Policy {
        github_only_fields: list(&mut process, "process", "github_only_fields", &mut problems),
        forbidden_triggers: list(
            &mut untrusted,
            "untrusted_text",
            "forbidden_triggers",
            &mut problems,
        ),
        forbidden_event_fields: list(
            &mut untrusted,
            "untrusted_text",
            "forbidden_event_fields",
            &mut problems,
        ),
        forbidden_form_keys: list(
            &mut untrusted,
            "untrusted_text",
            "forbidden_form_keys",
            &mut problems,
        ),
    };
    // 読まない項目は、書いた人が効いていると思い込む。
    let unknown = table
        .keys()
        .cloned()
        .chain(process.keys().map(|k| format!("process.{k}")))
        .chain(untrusted.keys().map(|k| format!("untrusted_text.{k}")));
    problems.extend(unknown.map(|k| format!("知らない項目 `{k}`")));
    if problems.is_empty() {
        Ok(policy)
    } else {
        Err(problems)
    }
}

fn section(table: &mut toml::Table, name: &str, problems: &mut Vec<String>) -> toml::Table {
    if let Some(toml::Value::Table(t)) = table.remove(name) {
        t
    } else {
        problems.push(format!("`[{name}]` が無い"));
        toml::Table::new()
    }
}

fn list(
    table: &mut toml::Table,
    section: &str,
    key: &str,
    problems: &mut Vec<String>,
) -> Vec<String> {
    let values: Option<Vec<String>> = table.remove(key).and_then(|v| {
        v.as_array()?
            .iter()
            .map(|v| v.as_str().filter(|s| !s.is_empty()).map(str::to_owned))
            .collect()
    });
    match values {
        Some(values) if !values.is_empty() => values,
        _ => {
            problems.push(format!("`{section}.{key}` は、空でない文字列の配列で書く"));
            Vec::new()
        }
    }
}

/// `names` のどれかを名乗る欄を、どの深さでも拾う。
fn fields_in(table: &toml::Table, prefix: &str, names: &[String], out: &mut Vec<String>) {
    for (key, value) in table {
        let path = format!("{prefix}{key}");
        if names.contains(key) {
            out.push(path.clone());
        }
        fields_in_value(value, &path, names, out);
    }
}

fn fields_in_value(value: &toml::Value, path: &str, names: &[String], out: &mut Vec<String>) {
    match value {
        toml::Value::Table(t) => fields_in(t, &format!("{path}."), names, out),
        toml::Value::Array(a) => {
            for v in a {
                fields_in_value(v, path, names, out);
            }
        }
        _ => {}
    }
}

fn check_workflow(root: &Path, rel: &str, text: &str, policy: &Policy, rep: &mut Report) {
    let at = || Some(Location::new(root.join(rel), None));
    let code: Vec<&str> = text.lines().map(without_comment).collect();
    match trigger_words(&code) {
        // 読めない書き方を、起動条件が無いものとして通さない。
        None => rep.error_at(
            "policy.workflow-without-on",
            at(),
            format!("{rel}: `on:` が読めないので、起動条件を確かめられない"),
        ),
        Some(words) => {
            for t in &policy.forbidden_triggers {
                if words.contains(&t.as_str()) {
                    rep.error_at(
                        "policy.workflow-trigger",
                        at(),
                        format!(
                            "{rel}: `{t}` で起きる workflow は置かない。 Issue や PR の文が権限へ届く（{POLICY}）"
                        ),
                    );
                }
            }
        }
    }
    // 同じ式は `${{` と `if:` の両方から読むことがある。
    let mut found = BTreeSet::new();
    // コメントは外さずに読む。 `run: |` の中の `#` の行でも、`${{ }}` は展開される。
    for (i, open) in text.match_indices("${{") {
        bad_reads(
            &tokens(&text[i + open.len()..], true),
            &policy.forbidden_event_fields,
            &mut found,
        );
    }
    for value in if_values(text) {
        bad_reads(
            &tokens(&value, false),
            &policy.forbidden_event_fields,
            &mut found,
        );
    }
    for (reference, indexed) in found {
        let why = if indexed {
            "添字で引いていて、何を引くか確かめられない。 `.` で書く"
        } else {
            "Issue や PR の文を引くので使わない"
        };
        rep.error_at(
            "policy.workflow-event-text",
            at(),
            format!("{rel}: `{reference}` は{why}（{POLICY}）"),
        );
    }
}

/// YAML の `#` 以降を落とす。 引用符の中の `#` も落とすが、起動条件の名前には現れない。
fn without_comment(line: &str) -> &str {
    let mut before = ' ';
    for (i, c) in line.char_indices() {
        if c == '#' && before.is_whitespace() {
            return &line[..i];
        }
        before = c;
    }
    line
}

/// `on:` の行と、その下に続く行の語。 `on:` が無ければ `None`。
///
/// 文字列の並び、配列、入れ子の表のどれで書いても、起動条件の名前は1語になる。
fn trigger_words<'a>(code: &[&'a str]) -> Option<Vec<&'a str>> {
    let (start, first) = code.iter().enumerate().find_map(|(i, line)| {
        ["on:", "'on':", "\"on\":"]
            .iter()
            .find_map(|head| line.strip_prefix(head))
            .map(|rest| (i, rest))
    })?;
    // 字下げの無い次の鍵で終わる。 字下げせずに書く並びと、閉じ括弧は続きに数える。
    let rest = code[start + 1..]
        .iter()
        .copied()
        .take_while(|line| line.trim().is_empty() || line.starts_with([' ', '\t', '-', ']', '}']));
    Some(
        std::iter::once(first)
            .chain(rest)
            .flat_map(|line| line.split(|c: char| c.is_whitespace() || "[]{},:'\"".contains(c)))
            .filter(|word| !word.is_empty())
            .collect(),
    )
}

/// `if:` の値。 `${{ }}` を付けなくても式になる。 値は、鍵より深く字下げした行まで続く。
fn if_values(text: &str) -> Vec<String> {
    let lines: Vec<&str> = text.lines().collect();
    let mut out = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        let key = line.trim_start().trim_start_matches(['-', ' ']);
        let Some(rest) = key.strip_prefix("if:") else {
            continue;
        };
        let column = line.len() - key.len();
        let rest = rest.trim_start();
        // YAML の引用符を外す。 残すと、式の全体が1つの文字列に読める。
        let mut value = if let Some(quoted) = rest.strip_prefix('\'') {
            quoted.replace("''", "'")
        } else {
            rest.strip_prefix('"').unwrap_or(rest).to_owned()
        };
        for next in &lines[i + 1..] {
            let body = next.trim_start();
            if !body.is_empty() && next.len() - body.len() <= column {
                break;
            }
            value.push('\n');
            value.push_str(next);
        }
        out.push(value);
    }
    out
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Token<'a> {
    Word(&'a str),
    /// 式の文字列。 中の語は引いていないので、中身は持たない。
    Text,
    Mark(char),
}

/// 式を語と記号に分ける。 `until_close` なら `}}` で終える。
fn tokens(source: &str, until_close: bool) -> Vec<Token<'_>> {
    let is_word = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '-';
    let mut out = Vec::new();
    let mut chars = source.char_indices().peekable();
    let mut before = ' ';
    while let Some((i, c)) = chars.next() {
        if c == '\'' {
            // `''` は引用符1つ。 2つの文字列として読んでも、終わる所は同じ。
            chars.by_ref().find(|&(_, c)| c == '\'');
            out.push(Token::Text);
        } else if c == '#' && before.is_whitespace() {
            chars.by_ref().find(|&(_, c)| c == '\n');
        } else if is_word(c) {
            let mut end = i + c.len_utf8();
            while let Some(&(j, next)) = chars.peek()
                && is_word(next)
            {
                end = j + next.len_utf8();
                chars.next();
            }
            out.push(Token::Word(&source[i..end]));
        } else if until_close && source[i..].starts_with("}}") {
            break;
        } else if !c.is_whitespace() {
            out.push(Token::Mark(c));
        }
        before = c;
    }
    out
}

/// 式が `github` から引くもののうち、通せないものを足す。 2つ目の値は、添字で引いたか。
fn bad_reads(tokens: &[Token<'_>], fields: &[String], out: &mut BTreeSet<(String, bool)>) {
    for (i, token) in tokens.iter().enumerate() {
        let Token::Word(head) = token else { continue };
        // `.` の後ろの `github` は、ほかの値の下の名前。
        if !head.eq_ignore_ascii_case("github") || (i > 0 && tokens[i - 1] == Token::Mark('.')) {
            continue;
        }
        let mut path = Vec::new();
        let mut rest = &tokens[i + 1..];
        while let [Token::Mark('.'), next, tail @ ..] = rest {
            match next {
                Token::Word(word) => path.push(*word),
                Token::Mark('*') => path.push("*"),
                _ => break,
            }
            rest = tail;
        }
        let indexed = rest.first() == Some(&Token::Mark('['));
        if indexed || reaches_text(&path, fields) {
            let mut shown = (*head).to_owned();
            for part in &path {
                shown.push('.');
                shown.push_str(part);
            }
            if indexed {
                shown.push_str("[…]");
            }
            out.insert((shown, indexed));
        }
    }
}

/// `github` の下の道が、題や本文に届くか。 塊を丸ごと引けば、中の文も渡る。
fn reaches_text(path: &[&str], fields: &[String]) -> bool {
    let one_of = |word: &str, names: &[&str]| names.iter().any(|n| word.eq_ignore_ascii_case(n));
    match path {
        [] | ["*", ..] => true,
        [event, under @ ..] if event.eq_ignore_ascii_case("event") => match under {
            [] => true,
            [only] if one_of(only, PAYLOADS_WITH_TEXT) => true,
            _ => {
                under.last() == Some(&"*")
                    || under
                        .iter()
                        .any(|word| fields.iter().any(|f| word.eq_ignore_ascii_case(f)))
            }
        },
        _ => false,
    }
}

fn has_top_level_key(text: &str, key: &str) -> bool {
    text.lines().any(|line| {
        line.strip_prefix(key)
            .is_some_and(|rest| rest.trim_start().starts_with(':'))
    })
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;

    use super::*;
    use crate::diagnostic::Severity;
    use crate::knowledge::{self, Entry, KnowledgeSnapshot};

    /// 一時ディレクトリに、実物の決まりと、渡されたファイルを置く。
    fn repo(name: &str, files: &[(&str, &str)]) -> PathBuf {
        let root = std::env::temp_dir().join(format!("xtask-policy-{}-{name}", std::process::id()));
        if root.exists() {
            fs::remove_dir_all(&root).expect("前の実行の分を消せる");
        }
        fs::create_dir_all(root.join("meta")).expect("meta を作れる");
        for (rel, text) in files {
            let path = root.join(rel);
            fs::create_dir_all(path.parent().expect("親がある")).expect("親を作れる");
            fs::write(path, text).expect("書ける");
        }
        root
    }

    const REAL: &str = include_str!("../../../design/policy.toml");

    const QUIET_WORKFLOW: &str = "on:\n  pull_request:\njobs: {}\n";

    fn run(root: &Path, entries: &[Entry]) -> Report {
        let snapshot = KnowledgeSnapshot::default();
        let ctx = CheckContext {
            root,
            entries,
            snapshot: &snapshot,
            args: &[],
        };
        let mut rep = Report::default();
        check_policy(&ctx, &mut rep);
        rep
    }

    fn errors(rep: &Report) -> Vec<&'static str> {
        rep.diagnostics()
            .iter()
            .filter(|d| d.severity == Severity::Error)
            .map(|d| d.code)
            .collect()
    }

    fn errors_of(name: &str, files: &[(&str, &str)]) -> Vec<&'static str> {
        let mut all = vec![(POLICY, REAL)];
        all.extend_from_slice(files);
        let root = repo(name, &all);
        let entries = knowledge::load(&root, &mut Report::default());
        let found = errors(&run(&root, &entries));
        fs::remove_dir_all(&root).expect("片付けられる");
        found
    }

    #[test]
    fn このリポジトリは決まりを持ち_違反が無い() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let entries = knowledge::load(&root, &mut Report::default());
        assert!(!entries.is_empty());
        assert!(root.join(SIGNAL_FORM).exists());
        let rep = run(&root, &entries);
        assert_eq!(errors(&rep), Vec::<&str>::new(), "{:?}", rep.diagnostics());
        assert!(rep.diagnostics().iter().any(|d| d.code == "policy.checked"));
    }

    #[test]
    fn check_meta_から呼ばれる() {
        let root = repo("wired", &[(SIGNAL_FORM, "name: x\n")]);
        let snapshot = KnowledgeSnapshot::default();
        let ctx = CheckContext {
            root: &root,
            entries: &[],
            snapshot: &snapshot,
            args: &[],
        };
        let mut rep = Report::default();
        super::super::meta::check_meta(&ctx, &mut rep);
        assert!(errors(&rep).contains(&"policy.missing"));
        fs::remove_dir_all(&root).expect("片付けられる");
    }

    #[test]
    fn meta_の記録は経緯の欄をどの深さでも持てない() {
        let head = "schema = 'evidence'\nid = 'EVID-A00001'\n";
        for (name, body) in [
            ("top", "transcript = '発言の写し'\n"),
            ("nested", "[[findings]]\ncomments = ['一言']\n"),
        ] {
            let record = format!("{head}{body}");
            let found = errors_of(name, &[("meta/evidence/EVID-A00001.toml", &record)]);
            assert_eq!(found, ["policy.process-field-in-meta"], "{name}");
        }
        let record = format!("{head}options = ['採らなかった案']\n");
        let found = errors_of("result", &[("meta/evidence/EVID-A00001.toml", &record)]);
        assert_eq!(found, Vec::<&str>::new());
    }

    #[test]
    fn issue_の文で起きる_workflow_はどの書き方でも落ちる() {
        for (name, text) in [
            ("scalar", "on: issues\n"),
            ("array", "on: [push, issue_comment]\n"),
            (
                "map",
                "on:\n  push:\n\n  # 説明\n  issues:\n    types: [opened]\n",
            ),
            ("sequence", "on:\n- push\n- pull_request_target\n"),
            ("flow", "\"on\": {discussion: {}}\n"),
        ] {
            let found = errors_of(name, &[(".github/workflows/a.yml", text)]);
            assert_eq!(found, ["policy.workflow-trigger"], "{name}");
        }
    }

    #[test]
    fn 起動条件でない場所の語は数えない() {
        let text = "on:\n  pull_request: # issues で起こさない\njobs:\n  issues:\n    if: github.event_name == 'x' && github.event.pull_request.base.sha\n";
        let found = errors_of("quiet", &[(".github/workflows/a.yml", text)]);
        assert_eq!(found, Vec::<&str>::new());
    }

    #[test]
    fn on_が読めない_workflow_は通さない() {
        let found = errors_of("no-on", &[(".github/workflows/a.yaml", "jobs: {}\n")]);
        assert_eq!(found, ["policy.workflow-without-on"]);
    }

    /// 起動条件に問題の無い workflow に `tail` を足して、落ちた code を返す。
    fn errors_of_workflow(name: &str, tail: &str) -> Vec<&'static str> {
        let text = format!("{QUIET_WORKFLOW}{tail}");
        errors_of(name, &[(".github/workflows/a.yml", &text)])
    }

    /// 式を `env` に置くと落ちる。
    fn refuses(group: &str, expressions: &[&str]) {
        for (i, expr) in expressions.iter().enumerate() {
            let tail = format!("env:\n  X: ${{{{ {expr} }}}}\n");
            let found = errors_of_workflow(&format!("{group}-{i}"), &tail);
            assert_eq!(found, ["policy.workflow-event-text"], "{expr}");
        }
    }

    #[test]
    fn workflow_は題と本文を式で引けない() {
        refuses(
            "text",
            &[
                "github.event.issue.body",
                "github.event.pull_request.title",
                "github . event . issue . body",
                "github.event.*.body",
                "format('{{0}} #{0}', github.event.issue.body)",
            ],
        );
    }

    #[test]
    fn 大文字小文字を変えても引けない() {
        refuses(
            "case",
            &[
                "GitHub.Event.issue.body",
                "GITHUB.EVENT.ISSUE.BODY",
                "github.event.Comment.Body",
                "toJson(GitHub.Event)",
            ],
        );
    }

    #[test]
    fn 題や本文を含む塊は丸ごと渡せない() {
        refuses(
            "whole",
            &[
                "toJSON(github)",
                "toJSON( github.* )",
                "toJSON(github.event)",
                "toJSON(github.event.*)",
                "toJSON(github.event.comment)",
                "toJSON(github.event.pull_request.*)",
            ],
        );
    }

    #[test]
    fn 添字で引く式は通さない() {
        refuses(
            "index",
            &[
                "github['event']",
                "github.event['issue']['body']",
                "github.event.issue['body']",
                "GitHub [ 'Event' ].issue.number",
                "github.event[matrix.key]",
            ],
        );
    }

    #[test]
    fn if_の値は式として読む() {
        for (name, step) in [
            ("bare", "if: contains(github.event.issue.body, '/go')\n"),
            (
                "quoted",
                "if: 'contains(github.event.issue.body, ''/go'')'\n",
            ),
            ("double", "if: \"GitHub.event.issue.title\"\n"),
            (
                "block",
                "if: >\n          runner.os == 'Linux' && # it's fine\n          github.event.issue.body\n",
            ),
        ] {
            let tail = format!("jobs:\n  a:\n    steps:\n      - {step}        run: 'true'\n");
            let found = errors_of_workflow(name, &tail);
            assert_eq!(found, ["policy.workflow-event-text"], "{name}");
        }
    }

    #[test]
    fn 題や本文に届かない書き方は通る() {
        let tail = "\
jobs:
  a:
    if: >
      github.event.pull_request.head.repo.full_name == github.repository &&
      github.event.pull_request.user.login == 'renovate[bot]'
    steps:
      - uses: actions/github-script@v7
        if: github.ref == 'refs/heads/main'
        run: echo github.event.issue.body ${{ github.event_name }} ${{ 'github.event.issue.body' }}
      - env:
          A: ${{ github.event.pull_request.base.sha }}
          B: ${{ github.event.pull_request.labels.*.name }}
          C: ${{ steps.github.outputs.event }}
";
        assert_eq!(errors_of_workflow("reach", tail), Vec::<&str>::new());
    }

    #[test]
    fn issue_のひな形は担当を付けられない() {
        for (name, rel, text) in [
            (
                "form",
                ".github/ISSUE_TEMPLATE/a.yml",
                "name: a\nassignees: [x]\n",
            ),
            (
                "front-matter",
                ".github/ISSUE_TEMPLATE/a.md",
                "---\nassignees: x\n---\n",
            ),
        ] {
            let found = errors_of(name, &[(rel, text)]);
            assert_eq!(found, ["policy.form-key"], "{name}");
        }
    }

    #[test]
    fn 形の崩れた決まりは落ちる() {
        let cases = [
            ("schema", REAL.replace("'design-policy'", "'other'")),
            ("unknown", format!("{REAL}extra = 1\n")),
            ("empty", REAL.replace("['assignees']", "[]")),
        ];
        for (name, text) in cases {
            let root = repo(name, &[(POLICY, &text)]);
            assert_eq!(errors(&run(&root, &[])), ["policy.invalid"], "{name}");
            fs::remove_dir_all(&root).expect("片付けられる");
        }
    }

    #[test]
    fn ひな形も決まりも無いリポジトリには何も言わない() {
        let root = repo("absent", &[]);
        assert!(run(&root, &[]).diagnostics().is_empty());
        fs::remove_dir_all(&root).expect("片付けられる");
    }
}
