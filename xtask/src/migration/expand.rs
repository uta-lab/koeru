//! c0: 範囲と続き番号の略記を、1件ずつの列挙に展開する。
//!
//! 付け直しは1対1の写しなので、略記を残すと先頭の ID だけが新しくなり、残りの引用が消える。
//! 展開した先がどれか1つでも実在しなければ、その略記には手を付けずに人へ渡す。

use std::collections::BTreeSet;

use super::split::mentions;
use super::tree::{Step, Tree, is_index, is_left_alone, view_of};
use crate::checks::unresolved_ids;
use crate::diagnostic::Report;
use crate::knowledge::{
    Abbreviation, Id, ScanScope, fsl_sites_view, id_index, is_renumbered, legacy_abbreviations,
    load_view, scanned_files, with_schema,
};
use crate::repo::is_meta_record;

pub(super) fn expand(tree: &Tree) -> Step {
    let mut step = Step::unchanged(tree);
    let view = tree.view();
    let entries = load_view(&view, &mut Report::default());
    let mut known: BTreeSet<String> = id_index(&entries).into_keys().collect();
    known.extend(fsl_sites_view(&view).into_keys());
    if is_renumbered(known.iter().map(String::as_str)) {
        step.notes
            .push("ID はもう付け直してある。 展開する略記は無い".to_owned());
        return step;
    }

    let scanned = scanned_files(&view, ScanScope::All);
    for rel in scanned.iter().filter(|rel| !is_left_alone(rel)) {
        let Some(text) = tree.files.get(rel) else {
            continue;
        };
        let mut done = Vec::new();
        let new = expand_text(rel, text, &known, &mut done, &mut step.todo);
        if done.is_empty() {
            continue;
        }
        if overwrites_judgement(text, &new) {
            step.todo.extend(done.iter().map(|d| {
                format!("{d}（採用済みの判断の selected。 手で言い換えて、同じ PR で meaning_preserving_edits に1件足す。 このファイルには手を付けていない）")
            }));
            continue;
        }
        step.notes.extend(done);
        step.files.insert(rel.clone(), new);
    }

    step.note_generated(tree, |text| {
        text.lines()
            .any(|line| !legacy_abbreviations(line).is_empty())
    });

    let after = view_of(&tree.root, &step.files);
    let entries = load_view(&after, &mut Report::default());
    for (id, sites) in unresolved_ids(&after, &entries) {
        // 索引は作り直すので、判断の側を直せば消える。
        for (rel, line) in sites.iter().filter(|(rel, _)| !is_index(rel)) {
            step.todo
                .push(format!("{rel}:{line}: {id} の実体が無い。 手で言い換える"));
        }
    }

    // 割るときには、記録の中身を直せない（`check-meta` が切り替えの前と比べて落とす）。
    let gone: Vec<String> = with_schema(&entries, "requirement-set")
        .filter_map(|e| Some(e.path.file_name()?.to_string_lossy().into_owned()))
        .collect();
    step.todo.extend(
        mentions(&step.files, &gone)
            .into_iter()
            .filter(|(rel, _)| is_meta_record(rel))
            .map(|(_, at)| {
                format!("{at} を指している。 切り替えの PR では直せないので、ここで言い換える")
            }),
    );
    step
}

/// `text` の略記を展開する。 展開したものを `done` に、できなかったものを `todo` に積む。
fn expand_text(
    rel: &str,
    text: &str,
    known: &BTreeSet<String>,
    done: &mut Vec<String>,
    todo: &mut Vec<String>,
) -> String {
    let mut out = String::with_capacity(text.len());
    for (n, line) in text.split_inclusive('\n').enumerate() {
        let mut from = 0;
        for a in legacy_abbreviations(line) {
            let written = &line[a.start..a.end];
            match ids_of(&a, known) {
                Ok(ids) => {
                    let listed = enumerate(line, &a, &ids);
                    done.push(format!("{rel}:{}: {written} → {listed}", n + 1));
                    out.push_str(&line[from..a.start]);
                    out.push_str(&listed);
                    from = a.end;
                }
                Err(why) => todo.push(format!(
                    "{rel}:{}: {written} を展開できない（{why}）。 手で書き直す",
                    n + 1
                )),
            }
        }
        out.push_str(&line[from..]);
    }
    out
}

/// 略記が指す ID の全部。
fn ids_of(a: &Abbreviation, known: &BTreeSet<String>) -> Result<Vec<String>, String> {
    let parse = |raw: &str| {
        raw.parse::<Id>()
            .map_err(|_| format!("{raw} を ID として読めない"))
    };
    let mut last = parse(&a.head)?;
    let mut ids = vec![a.head.clone()];
    for c in &a.tail {
        let next = if c.text.contains('-') {
            parse(&c.text)?
        } else {
            let stem = last
                .as_str()
                .strip_suffix(last.number())
                .unwrap_or_default();
            parse(&format!("{stem}{}", c.text))?
        };
        if c.range {
            if (next.prefix(), next.area()) != (last.prefix(), last.area()) {
                return Err("範囲の両端の領域が違う".to_owned());
            }
            let number = |id: &Id| id.number().parse::<u32>().map_err(|e| e.to_string());
            let (from, to) = (number(&last)?, number(&next)?);
            if to <= from {
                return Err("範囲の終わりが、始まりより前にある".to_owned());
            }
            let (stem, width) = (
                last.as_str()
                    .strip_suffix(last.number())
                    .unwrap_or_default(),
                last.number().len(),
            );
            ids.extend((from + 1..=to).map(|n| format!("{stem}{n:0width$}")));
        } else {
            ids.push(next.as_str().to_owned());
        }
        last = next;
    }
    match ids.iter().find(|id| !known.contains(*id)) {
        Some(id) => Err(format!("{id} の実体が無い")),
        None => Ok(ids),
    }
}

/// `ids` を並べて書く。 バッククォートの付き方と区切りは、元の書き方に合わせる。
fn enumerate(line: &str, a: &Abbreviation, ids: &[String]) -> String {
    let written = &line[a.start..a.end];
    let separator = if a.tail.iter().any(|c| c.range) {
        "、".to_owned()
    } else {
        // `ID / 04 / 20` の「 / 」。
        line[a.head_end..a.tail[0].start].replace('`', "")
    };
    // 奇数なら、コードの中から始まっている。
    let coded = line[..a.start].matches('`').count() % 2 == 1
        && (line[..a.start].ends_with('`') || written.contains('`'));
    if !coded {
        return ids.join(&separator);
    }
    let mut out = ids.join(&format!("`{separator}`"));
    // 先頭だけを囲んだ書き方（`` `ID`〜18 ``）は、終わりがコードの外にある。
    if written.matches('`').count() % 2 == 1 {
        out.push('`');
    }
    out
}

/// 採用済みの判断の `selected` が変わるか。 変えると `check-meta` が落ちる（`DEC-PLT-048`）。
fn overwrites_judgement(before: &str, after: &str) -> bool {
    let judgement = |text: &str| {
        let table = text.parse::<toml::Table>().ok()?;
        let is = |key: &str, want: &str| table.get(key).and_then(toml::Value::as_str) == Some(want);
        (is("schema", "decision") && is("status", "accepted"))
            .then(|| table.get("selected").cloned())
    };
    judgement(before) != judgement(after)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 大文字にする。 原文に大文字で書くと、この試験自身が `check-references` に拾われる。
    fn up(s: &str) -> String {
        s.to_ascii_uppercase()
    }

    fn known() -> BTreeSet<String> {
        (1..=20)
            .map(|n| up(&format!("TR-fix-{n:02}")))
            .chain([up("DEC-fix-035"), up("DEC-fix-036"), up("DEC-fix-037")])
            .collect()
    }

    fn run(line: &str) -> (String, usize) {
        let mut todo = Vec::new();
        let out = expand_text("a.md", &up(line), &known(), &mut Vec::new(), &mut todo);
        (out, todo.len())
    }

    /// 付け直したあとの検査（`abbreviations`）が落とす形は、全部ここが先に展開する。
    #[test]
    fn 略記をどの書き方でも全部の_id_に展開する() {
        for (line, want) in [
            (
                "TR-fix-08〜11 が",
                "TR-fix-08、TR-fix-09、TR-fix-10、TR-fix-11 が",
            ),
            (
                "`TR-fix-08〜10` が",
                "`TR-fix-08`、`TR-fix-09`、`TR-fix-10` が",
            ),
            (
                "`TR-fix-08`〜`10`）",
                "`TR-fix-08`、`TR-fix-09`、`TR-fix-10`）",
            ),
            (
                "`TR-fix-08`〜10）",
                "`TR-fix-08`、`TR-fix-09`、`TR-fix-10`）",
            ),
            (
                "`DEC-fix-035`〜`DEC-fix-037`）",
                "`DEC-fix-035`、`DEC-fix-036`、`DEC-fix-037`）",
            ),
            ("TR-fix-16 / 17\n", "TR-fix-16 / TR-fix-17\n"),
            ("`TR-fix-05` / `08` で", "`TR-fix-05` / `TR-fix-08` で"),
            (
                "TR-fix-05 · 06 · 10）",
                "TR-fix-05 · TR-fix-06 · TR-fix-10）",
            ),
            (
                "TR-fix-01/04/11–13。",
                "TR-fix-01、TR-fix-04、TR-fix-11、TR-fix-12、TR-fix-13。",
            ),
            ("TR-fix-02-04 を", "TR-fix-02、TR-fix-03、TR-fix-04 を"),
            ("TR-fix-02、04 の検証", "TR-fix-02、TR-fix-04 の検証"),
        ] {
            assert_eq!(run(line), (up(want), 0), "{line}");
        }
        // 略記でないものは変えない。
        for line in [
            "TR-fix-02、12 件",
            "TR-fix-02、TR-fix-04",
            "TR-fix-02 の 12 秒",
        ] {
            assert_eq!(run(line), (up(line), 0), "{line}");
        }
    }

    #[test]
    fn 展開できない略記は_手を付けずに人へ渡す() {
        for line in [
            "TR-fix-18〜22",
            "TR-fix-10〜08",
            "TR-fix-10〜DEC-fix-035",
            "TR-fix-10 / 99",
        ] {
            assert_eq!(run(line), (up(line), 1), "{line}");
        }
    }

    #[test]
    fn 採用済みの判断の_selected_だけを見分ける() {
        let doc = |status: &str, selected: &str, rationale: &str| {
            format!(
                "schema = 'decision'\nstatus = '{status}'\nselected = '{selected}'\nrationale = '{rationale}'\n"
            )
        };
        let was = doc("accepted", "a", "b");
        assert!(overwrites_judgement(&was, &doc("accepted", "x", "b")));
        assert!(!overwrites_judgement(&was, &doc("accepted", "a", "x")));
        assert!(!overwrites_judgement(
            &doc("proposed", "a", "b"),
            &doc("proposed", "x", "b")
        ));
        assert!(!overwrites_judgement("// a", "// b"));
    }
}
