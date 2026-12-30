//! b: 正本の置き場所を `meta/knowledge/` と `meta/specs/` へ移し、本文の中のパスを書き換える。
//!
//! パスは次の3つの書き方だけを書き換える。 どれとも決められないものは、書き換えずに場所を出す。
//!
//! - 根からの相対（`specs/README.md`、GitHub の `…/blob/main/specs/…`）
//! - そのファイルからの相対（`../specs/`、`meta/README.md` の中の `decisions/`）。 実在するものだけ
//! - 移らないファイルにある、深さが読み手しだいの相対（`concat!(…, "/../../specs/…")`）

use super::tree::{Step, Tree, is_left_alone};
use crate::knowledge::moved_path;

/// パスを書き換えないディレクトリ。 `xtask` は移す前と後の両方の置き場所を扱う定数と試験を持つ。
const KEPT_DIR: &str = "xtask/";

/// この移動そのものを決めた判断の、領域と番号。 書き換えると「A を A へ移す」という文になる。
///
/// ID を1語で書かない。 `migrate renumber` はこのソースも書き換えるので、付け直したあとの
/// `xtask` を移す前の枝に当てると、除外が外れる。
const KEPT_DECISIONS: &[(&str, &str)] = &[("PLT", "050"), ("PLT", "058")];

/// 移し終えた記録の置き場所。 ここにもとからあるファイルは書き換えない。
///
/// 付け直すとファイル名が変わるので、移し終えた版では [`KEPT_DECISIONS`] を名前で見分けられない。
/// 書き換わっても、パスの差を畳んで比べる `check-meta` は切り替えの PR で通してしまう。
const SETTLED_DIR: &str = "meta/knowledge/";

fn is_kept(rel: &str) -> bool {
    rel.starts_with(KEPT_DIR)
        || KEPT_DECISIONS
            .iter()
            .any(|(area, number)| rel == format!("meta/decisions/DEC-{area}-{number}.toml"))
}

pub(super) fn relocate(tree: &Tree) -> Step {
    let mut step = Step::default();
    for rel in tree.binary.iter().filter(|rel| moved_path(rel).is_some()) {
        step.blockers
            .push(format!("{rel} は本文として読めないので移せない"));
    }
    let exists = |path: &str| {
        // `*` を含むものは、その手前のディレクトリで確かめる。
        let path = match path.find('*') {
            Some(star) => path[..star].rsplit_once('/').map_or("", |(dir, _)| dir),
            None => path.trim_end_matches('/'),
        };
        let dir = format!("{path}/");
        path.is_empty()
            || tree.files.contains_key(path)
            || tree.binary.contains(path)
            || tree
                .files
                .range(dir.clone()..)
                .next()
                .is_some_and(|(rel, _)| rel.starts_with(&dir))
    };

    let mut stale = Vec::new();
    for (rel, text) in &tree.files {
        let to = moved_path(rel).unwrap_or_else(|| rel.clone());
        if to != *rel {
            if tree.files.contains_key(&to) || tree.binary.contains(&to) {
                step.blockers
                    .push(format!("{rel} の移る先 {to} に、もうファイルがある"));
            }
            step.moved.insert(rel.clone(), to.clone());
        }
        if is_left_alone(rel) || is_kept(rel) {
            step.files.insert(to, text.clone());
            continue;
        }
        let place = Place {
            from: parent(rel),
            to: parent(&to),
            exists: &exists,
        };
        let settled = rel.starts_with(SETTLED_DIR);
        let mut out = String::with_capacity(text.len());
        for (n, line) in text.split_inclusive('\n').enumerate() {
            let (new, suspects) = place.rewrite(line);
            if settled && new != line {
                out.push_str(line);
                step.notes.push(format!(
                    "{to}:{}: 移し終えた記録は書き換えない。 移す前のパスがあるので、人が見る",
                    n + 1
                ));
            } else {
                out.push_str(&new);
            }
            stale.extend(
                suspects
                    .into_iter()
                    .map(|token| format!("{to}:{}: {token}", n + 1)),
            );
        }
        step.files.insert(to, out);
    }
    if !step.moved.is_empty() {
        step.notes
            .push(format!("{} ファイルを移す", step.moved.len()));
    }
    let anywhere = Place {
        from: "",
        to: "",
        exists: &|_| false,
    };
    step.note_generated(tree, |text| anywhere.rewrite(text).0 != text);
    step.notes.extend(
        stale
            .into_iter()
            .map(|s| format!("{s} は、移した場所を指すかを決められない。 人が見る")),
    );
    step
}

fn parent(rel: &str) -> &str {
    rel.rsplit_once('/').map_or("", |(dir, _)| dir)
}

/// 本文が書かれているディレクトリの、移す前と後。
struct Place<'a> {
    from: &'a str,
    to: &'a str,
    exists: &'a dyn Fn(&str) -> bool,
}

#[derive(Debug, PartialEq, Eq)]
enum Verdict {
    Keep,
    Replace(String),
    /// 移した場所を指していそうだが、書き換え方が決まらない。
    Suspect,
}

impl Place<'_> {
    /// 1行を書き換える。 決められなかった書き方も返す。
    fn rewrite(&self, line: &str) -> (String, Vec<String>) {
        let mut out = String::with_capacity(line.len());
        let mut suspects = Vec::new();
        let mut rest = line;
        while let Some(start) = rest.find(is_path_char) {
            let run = &rest[start..];
            let len = run.find(|c| !is_path_char(c)).unwrap_or(run.len());
            // 文の終わりの `.` は、パスに含めない。
            let run = &run[..len];
            let token = if run.ends_with("..") || run.ends_with("/.") {
                run
            } else {
                run.trim_end_matches('.')
            };
            out.push_str(&rest[..start]);
            let verdict = if token.contains('/') {
                self.judge(token)
            } else if token == "specs" && is_quoted(rest, start, len) {
                Verdict::Suspect
            } else {
                Verdict::Keep
            };
            match verdict {
                Verdict::Replace(new) => out.push_str(&new),
                Verdict::Keep => out.push_str(token),
                Verdict::Suspect => {
                    out.push_str(token);
                    suspects.push(token.to_owned());
                }
            }
            out.push_str(&run[token.len()..]);
            rest = &rest[start + len..];
        }
        out.push_str(rest);
        (out, suspects)
    }

    fn judge(&self, token: &str) -> Verdict {
        for branch in ["/blob/main/", "/tree/main/"] {
            if let Some(i) = token.find(branch) {
                let (head, path) = token.split_at(i + branch.len());
                return moved_path(path).map_or(Verdict::Keep, |new| {
                    Verdict::Replace(format!("{head}{new}"))
                });
            }
        }
        let explicit = token.starts_with("../") || token.starts_with("./");
        let target = resolve(self.from, token);
        // 移したあとの `meta/README.md` の `specs/`。 根からの相対と読むと、2度目に壊れる。
        let already_there = !explicit
            && !self.from.is_empty()
            && target
                .as_deref()
                .is_some_and(|t| moved_path(t).is_none() && (self.exists)(t));
        if already_there {
            return Verdict::Keep;
        }
        if let Some(new) = moved_path(token) {
            return Verdict::Replace(new);
        }
        // `meta/README.md` の中の `decisions/`。 移る側のファイルどうしは、一緒に移るので変わらない。
        let sibling = !explicit
            && moved_path(self.from).is_none()
            && !self.from.is_empty()
            && target.as_deref().is_some_and(|t| moved_path(t).is_some());
        if let Some(target) = &target
            && (sibling || (explicit && (self.exists)(target)))
        {
            let moved = moved_path(target);
            if moved.is_none() && self.from == self.to {
                return Verdict::Keep;
            }
            let new = relative(self.to, moved.as_deref().unwrap_or(target));
            let slash = if token.ends_with('/') { "/" } else { "" };
            let dot = if token.starts_with("./") && !new.starts_with("../") {
                "./"
            } else {
                ""
            };
            let new = format!("{dot}{new}{slash}");
            return if new == token {
                Verdict::Keep
            } else {
                Verdict::Replace(new)
            };
        }

        if self.from == self.to {
            let mut path = token.strip_prefix('/').unwrap_or(token);
            while let Some(up) = path.strip_prefix("../") {
                path = up;
            }
            let climbs = &token[..token.len() - path.len()];
            if climbs.contains("../")
                && let Some(new) = moved_path(path)
            {
                return Verdict::Replace(format!("{climbs}{new}"));
            }
        }
        // 途中に現れるもの（`$ROOT/specs/…`）。
        let hidden = token
            .match_indices('/')
            .any(|(i, _)| moved_path(&token[i + 1..]).is_some() && !token[..=i].ends_with("meta/"));
        if hidden {
            Verdict::Suspect
        } else {
            Verdict::Keep
        }
    }
}

fn is_path_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | '/' | '*')
}

/// `rest[start..start + len]` が、引用符かバッククォートで囲まれているか。
fn is_quoted(rest: &str, start: usize, len: usize) -> bool {
    let quote = |c: char| matches!(c, '"' | '\'' | '`');
    rest[..start].ends_with(quote) && rest[start + len..].starts_with(quote)
}

/// `dir` から見た `path` を、根からの相対にする。 根の外へ出るなら `None`。
fn resolve(dir: &str, path: &str) -> Option<String> {
    let mut parts: Vec<&str> = dir.split('/').filter(|p| !p.is_empty()).collect();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            _ => parts.push(part),
        }
    }
    Some(parts.join("/"))
}

/// 根からの相対の `path` を、`dir` から見た相対にする。
fn relative(dir: &str, path: &str) -> String {
    let from: Vec<&str> = dir.split('/').filter(|p| !p.is_empty()).collect();
    let to: Vec<&str> = path.split('/').filter(|p| !p.is_empty()).collect();
    let shared = from.iter().zip(&to).take_while(|(a, b)| a == b).count();
    let mut parts = vec![".."; from.len() - shared];
    parts.extend(&to[shared..]);
    if parts.is_empty() {
        ".".to_owned()
    } else {
        parts.join("/")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TRACKED: &[&str] = &[
        "docs/guide.md",
        "docs/product.md",
        "meta/README.md",
        "meta/budgets/a.toml",
        "meta/decisions/a.toml",
        "meta/questions/b.toml",
        "specs/README.md",
        "specs/design/a.fsl",
        "specs/requirements/a.fsl",
    ];

    fn rewrite(rel: &str, line: &str) -> (String, usize) {
        let exists = |path: &str| {
            TRACKED
                .iter()
                .any(|t| *t == path || t.starts_with(&format!("{path}/")))
        };
        let to = moved_path(rel).unwrap_or_else(|| rel.to_owned());
        let place = Place {
            from: parent(rel),
            to: parent(&to),
            exists: &exists,
        };
        let (out, suspects) = place.rewrite(line);
        (out, suspects.len())
    }

    #[test]
    fn 根からの相対と_url_を書き換える() {
        for (line, want) in [
            (
                "`meta/decisions/a.toml` と specs/。",
                "`meta/knowledge/decisions/a.toml` と meta/specs/。",
            ),
            ("- 'specs/**'", "- 'meta/specs/**'"),
            (
                "https://github.com/o/r/blob/main/specs/a.fsl",
                "https://github.com/o/r/blob/main/meta/specs/a.fsl",
            ),
            (
                "concat!(ROOT, \"/../../specs/a.fsl\")",
                "concat!(ROOT, \"/../../meta/specs/a.fsl\")",
            ),
        ] {
            assert_eq!(rewrite("crates/a/src/b.rs", line), (want.to_owned(), 0));
            // 2度目は変わらない。
            assert_eq!(rewrite("crates/a/src/b.rs", want), (want.to_owned(), 0));
        }
        for line in [
            "meta/budgets/ と meta/specs/ と meta/knowledge/decisions/",
            "myspecs/ と specsheet/a と and/or",
            "このページの specs という語",
        ] {
            assert_eq!(rewrite("docs/guide.md", line), (line.to_owned(), 0));
        }
    }

    #[test]
    fn ファイルからの相対は_移す前に指していた先を指し続ける() {
        for (rel, line, want) in [
            (
                "docs/guide.md",
                "(../specs/README.md)",
                "(../meta/specs/README.md)",
            ),
            (
                "meta/README.md",
                "`decisions/DEC-*.toml`",
                "`knowledge/decisions/DEC-*.toml`",
            ),
            (
                "meta/README.md",
                "(../specs/README.md)",
                "(specs/README.md)",
            ),
            (
                "specs/README.md",
                "(../docs/product.md)",
                "(../../docs/product.md)",
            ),
            ("specs/README.md", "(../meta/README.md)", "(../README.md)"),
            (
                "specs/README.md",
                "(../meta/decisions/a.toml)",
                "(../knowledge/decisions/a.toml)",
            ),
            (
                "meta/decisions/c.toml",
                "../budgets/a.toml",
                "../../budgets/a.toml",
            ),
            // 一緒に移るものどうしは変わらない。
            (
                "specs/design/a.fsl",
                "../requirements/a.fsl",
                "../requirements/a.fsl",
            ),
            (
                "meta/decisions/c.toml",
                "../questions/b.toml",
                "../questions/b.toml",
            ),
            (
                "specs/README.md",
                "`requirements/a.fsl`",
                "`requirements/a.fsl`",
            ),
        ] {
            assert_eq!(rewrite(rel, line), (want.to_owned(), 0), "{rel}: {line}");
        }
    }

    /// 移したあとの `meta/README.md` の `specs/` は、もう正しい。
    #[test]
    fn 移したあとの相対は根からの相対と読まない() {
        let place = Place {
            from: "meta",
            to: "meta",
            exists: &|path| path == "meta/specs/README.md",
        };
        let line = "(specs/README.md)";
        assert_eq!(place.rewrite(line), (line.to_owned(), Vec::new()));
    }

    #[test]
    fn 決められない書き方は_変えずに場所を返す() {
        for line in [
            "$ROOT/specs/a.fsl",
            "root.join(\"specs\")",
            "x/meta/decisions/",
        ] {
            assert_eq!(rewrite("a/b.rs", line), (line.to_owned(), 1), "{line}");
        }
    }
}
