//! `design/policy.toml` を読み、`check-meta` の一部として当てる（`DEC-Q9VX1S`）。
//!
//! 何を禁じるかの値は `policy.toml` が持ち、ここは当て方だけを持つ。
//!
//! - meta の記録が、GitHub に残す経緯の欄を持たない
//! - workflow が、Issue と PR の文から起きず、その文を式で引かない
//! - Issue のひな形が、担当を自動で付けない
//!
//! 見ないもの: `run:` の中で `gh` が引いた文と、添字の書き方（`github.event['issue']`）。
//! workflow を足す PR のレビューで見る。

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
    for reference in code.iter().flat_map(|line| event_references(line)) {
        if reads_text(reference, &policy.forbidden_event_fields) {
            rep.error_at(
                "policy.workflow-event-text",
                at(),
                format!(
                    "{rel}: `github.event{reference}` は Issue や PR の文を引くので使わない（{POLICY}）"
                ),
            );
        }
    }
}

/// YAML の `#` 以降を落とす。 引用符の中の `#` も落とすが、起動条件と式の名前には現れない。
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

/// 行の中の `github.event` の後ろ（`.issue.body` など）。 塊そのものを引くときは空。
fn event_references(line: &str) -> impl Iterator<Item = &str> {
    line.match_indices("github.event").filter_map(|(i, head)| {
        let rest = &line[i + head.len()..];
        let end = rest
            .find(|c: char| !(c.is_ascii_alphanumeric() || "._-*".contains(c)))
            .unwrap_or(rest.len());
        let path = &rest[..end];
        // `github.event_name` は別の値。
        (path.is_empty() || path.starts_with('.')).then_some(path)
    })
}

fn reads_text(reference: &str, fields: &[String]) -> bool {
    let parts: Vec<&str> = reference.split('.').filter(|p| !p.is_empty()).collect();
    match parts.as_slice() {
        [] => true,
        [only] => PAYLOADS_WITH_TEXT.contains(only),
        [.., last] => fields.iter().any(|f| f == last),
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

    #[test]
    fn workflow_は題と本文を式で引けない() {
        for (name, expr) in [
            ("body", "github.event.issue.body"),
            ("title", "github.event.pull_request.title"),
            ("whole", "toJSON(github.event)"),
            ("payload", "toJSON(github.event.comment)"),
        ] {
            let text = format!("{QUIET_WORKFLOW}env:\n  X: ${{{{ {expr} }}}}\n");
            let found = errors_of(name, &[(".github/workflows/a.yml", &text)]);
            assert_eq!(found, ["policy.workflow-event-text"], "{name}");
        }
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
