//! c2: 技術要件の収集ファイルを、1件1ファイルに割る。 付け直しの一覧も、ここで消す。

use std::collections::BTreeMap;

use super::tree::{Step, Tree, is_left_alone};
use crate::diagnostic::Report;
use crate::knowledge::{fsl_sites_view, id_index, is_renumbered, load_view, with_schema};
use crate::repo::{RENAMES_PATH, is_meta_record};

const HEADING: &str = "[[requirement]]";
/// 部品台帳の側から導けるので落とす（`DEC-PLT-058`）。
const DROPPED: &str = "needs_component";

pub(super) fn split(tree: &Tree) -> Step {
    let mut step = Step::unchanged(tree);
    let view = tree.view();
    let entries = load_view(&view, &mut Report::default());
    let known: Vec<String> = id_index(&entries)
        .into_keys()
        .chain(fsl_sites_view(&view).into_keys())
        .collect();
    if !is_renumbered(known.iter().map(String::as_str)) {
        step.blockers
            .push("ID を付け直していない。 先に `cargo xtask migrate renumber`".to_owned());
        return step;
    }

    let mut gone = Vec::new();
    for e in with_schema(&entries, "requirement-set") {
        let rel = e.path.strip_prefix(&tree.root).unwrap_or(&e.path);
        let rel = rel.to_string_lossy().replace('\\', "/");
        let Some((dir, name)) = rel.rsplit_once('/') else {
            continue;
        };
        let items = e.items();
        let bodies = bodies(&e.text);
        if bodies.len() != items.len() {
            step.blockers.push(format!(
                "{rel}: `{HEADING}` の行は {} 個、項目は {} 件。 原文から切り出せない",
                bodies.len(),
                items.len()
            ));
            continue;
        }
        for (body, mut item) in bodies.iter().zip(items) {
            let text = format!("schema = 'requirement'\n{}", without(body, DROPPED));
            // 切り出しを間違えていれば、読み直した表が元の項目と合わない。
            item.remove(DROPPED);
            item.insert("schema".to_owned(), "requirement".into());
            let id = item.get("id").and_then(toml::Value::as_str).unwrap_or("?");
            if text.parse::<toml::Table>().ok().as_ref() != Some(&item) {
                step.blockers
                    .push(format!("{rel}: {id} を原文のまま切り出せない"));
                continue;
            }
            let to = format!("{dir}/{id}.toml");
            if step.files.insert(to.clone(), text).is_some() {
                step.blockers.push(format!("{to} がもうある"));
            }
        }
        step.files.remove(&rel);
        gone.push(name.to_owned());
        step.notes
            .push(format!("{rel} を {} 件に割る", bodies.len()));
    }

    if step.files.remove(RENAMES_PATH).is_some() {
        step.notes.push(format!("{RENAMES_PATH} を消す"));
    }
    let stale = mentions(&step.files, &gone);
    step.notes.extend(stale.into_iter().map(|(rel, at)| {
        let how = if is_meta_record(&rel) {
            "切り替えの PR では記録の中身を変えられないので、あとの PR で直す"
        } else {
            "人が直す"
        };
        format!("{at} を指している。 {how}")
    }));
    step
}

/// 割ると無くなる `requirements/<name>` を挙げている行。 （ファイル、場所と名前）。
pub(super) fn mentions(files: &BTreeMap<String, String>, gone: &[String]) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for (rel, text) in files {
        if is_left_alone(rel) || rel.starts_with("xtask/") {
            continue;
        }
        for (n, line) in text.lines().enumerate() {
            for name in gone {
                if line.contains(&format!("requirements/{name}")) {
                    out.push((
                        rel.clone(),
                        format!("{rel}:{}: 無くなる requirements/{name}", n + 1),
                    ));
                }
            }
        }
    }
    out
}

/// `[[requirement]]` ごとの本文。 見出しの行は含まず、後ろの空行を落として改行で終える。
fn bodies(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for line in text.lines() {
        if line.trim_end() == HEADING {
            out.push(String::new());
        } else if let Some(body) = out.last_mut() {
            body.push_str(line);
            body.push('\n');
        }
    }
    out.iter()
        .map(|body| format!("{}\n", body.trim_matches('\n')))
        .collect()
}

/// `key = …` を、複数行の配列でも丸ごと除いた本文。
fn without(body: &str, key: &str) -> String {
    let mut out = String::new();
    let mut inside = false;
    for line in body.split_inclusive('\n') {
        let starts = line
            .strip_prefix(key)
            .is_some_and(|rest| rest.trim_start().starts_with('='));
        if starts {
            inside = line.contains('[') && !line.contains(']');
        } else if inside {
            inside = !line.contains(']');
        } else {
            out.push_str(line);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 項目の原文をそのまま切り出す() {
        let text = "# 前置き\nschema = 'requirement-set'\n\n[[requirement]]\nid = 'a'\nstatement = '''\n二行の\n\n本文'''\n\n[[requirement]]\nid = 'b'\n";
        assert_eq!(
            bodies(text),
            [
                "id = 'a'\nstatement = '''\n二行の\n\n本文'''\n",
                "id = 'b'\n"
            ]
        );
    }

    #[test]
    fn 落とす欄は一行でも複数行でも除く() {
        for dropped in [
            "k = true\n",
            "k = ['a', 'b']\n",
            "k = [\n  'a',\n  'b',\n]\n",
        ] {
            assert_eq!(
                without(&format!("id = 'a'\n{dropped}kk = 1\n"), "k"),
                "id = 'a'\nkk = 1\n",
                "{dropped}"
            );
        }
    }
}
