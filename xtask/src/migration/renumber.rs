//! c1: ID を opaque に付け直す。
//!
//! 対応は `meta/id-renames.toml` に書く。 もうそこにある対はそのまま使い、まだ今の形で残っている
//! ID にだけ新しく払い出す。 main を取り込んで増えた分も、もう一度走らせれば追いつく。
//! 並行する枝では、PR の説明に残した一覧を置いてから走らせると、同じ対応で書き換わる。

use std::collections::{BTreeMap, BTreeSet};

use super::tree::{Step, Tree, is_generated, is_index, is_left_alone, view_of};
use crate::checks::unresolved_ids;
use crate::commands::{generate, taken_opaques};
use crate::diagnostic::Report;
use crate::knowledge::{
    ID_POLICY_FILE, Id, IdForms, RENUMBERING, Renames, ScanScope, fsl_sites_view, id_index,
    id_policy, id_tokens, keeps_legacy_samples, legacy_abbreviations, load_view, scanned_files,
};
use crate::repo::{MOVED_SPEC_DIR, RENAMES_PATH, spec_dir};

/// 返すのは、段の結果と、当てた一覧（1件も無ければ `None`）。
pub(super) fn renumber(tree: &Tree, random: impl FnMut() -> u64) -> (Step, Option<Renames>) {
    let mut step = Step::unchanged(tree);
    let view = tree.view();
    let entries = load_view(&view, &mut Report::default());
    if spec_dir(&view) != MOVED_SPEC_DIR {
        step.blockers
            .push("置き場所を移していない。 先に `cargo xtask migrate move`".to_owned());
        return (step, None);
    }
    let listed = match Renames::read(&view) {
        Ok(listed) => listed.unwrap_or_default(),
        Err(problems) => {
            step.blockers
                .extend(problems.iter().map(|p| format!("{RENAMES_PATH}: {p}")));
            return (step, None);
        }
    };
    let mut ids: BTreeSet<String> = id_index(&entries).into_keys().collect();
    ids.extend(fsl_sites_view(&view).into_keys());
    let map = match assign(&ids, &listed, random) {
        Ok(map) => map,
        Err(problems) => {
            step.blockers.extend(problems);
            return (step, None);
        }
    };

    let scanned: BTreeSet<String> = scanned_files(&view, ScanScope::All).into_iter().collect();
    block_unmappable(tree, &scanned, &map, &mut step);
    for (id, sites) in unresolved_ids(&view, &entries) {
        if map.contains(&id) {
            continue;
        }
        step.blockers.extend(
            sites
                .iter()
                .filter(|(rel, _)| !is_index(rel))
                .map(|(rel, line)| {
                    format!("{rel}:{line}: {id} の実体が無い。 手で言い換えてからやり直す")
                }),
        );
    }
    if !step.blockers.is_empty() {
        return (step, None);
    }

    if !map.is_empty() {
        step.files = BTreeMap::new();
        for (rel, text) in &tree.files {
            let to = renamed_file(rel, &map);
            if to != *rel {
                step.moved.insert(rel.clone(), to.clone());
            }
            let text = if scanned.contains(rel) && !is_left_alone(rel) {
                map.apply(text)
            } else {
                text.clone()
            };
            step.files.insert(to, text);
        }
        step.files.insert(RENAMES_PATH.to_owned(), map.render());
        step.note_generated(tree, |text| mentions(text, &map) > 0);
        note_leftovers(&map, &mut step);
    }
    use_id_policy(tree, &mut step);
    (step, (!map.is_empty()).then_some(map))
}

/// 今の形で残っている ID に、新しい ID を払い出す。
fn assign(
    ids: &BTreeSet<String>,
    listed: &Renames,
    mut random: impl FnMut() -> u64,
) -> Result<Renames, Vec<String>> {
    let mut known = ids.clone();
    known.extend(listed.pairs().map(|(_, to)| to.to_owned()));
    let mut taken = taken_opaques(&known);
    let mut added = Vec::new();
    for raw in ids.iter().filter(|raw| !listed.contains(raw)) {
        let Ok(id) = raw.parse::<Id>() else {
            return Err(vec![format!("{raw} を ID として読めない")]);
        };
        let Some((_, prefix)) = RENUMBERING.iter().find(|(old, _)| *old == id.prefix()) else {
            continue;
        };
        if id.is_target() {
            continue;
        }
        let Some(opaque) = generate(&taken, &mut random) else {
            return Err(vec!["空いている ID を引けなかった".to_owned()]);
        };
        added.push((raw.clone(), format!("{prefix}-{opaque}")));
        taken.insert(opaque);
    }
    if added.is_empty() {
        return Ok(listed.clone());
    }
    listed.with(added)
}

/// 1対1の写しでは書き換えられないものがあれば、始めない。
fn block_unmappable(tree: &Tree, scanned: &BTreeSet<String>, map: &Renames, step: &mut Step) {
    for (rel, text) in &tree.files {
        if is_generated(rel) || rel == RENAMES_PATH || keeps_legacy_samples(rel) {
            continue;
        }
        if !scanned.contains(rel) && mentions(text, map) > 0 {
            step.blockers.push(format!(
                "{rel} は書き換え方の分からない種類のファイルなのに、付け直す ID がある"
            ));
        }
        if renamed_file(rel, map) == *rel && mentions(rel, map) > 0 {
            step.blockers
                .push(format!("{rel} はファイル名に付け直す ID を含む"));
        }
        if !scanned.contains(rel) || is_index(rel) {
            continue;
        }
        for (n, line) in text.lines().enumerate() {
            for a in legacy_abbreviations(line) {
                step.blockers.push(format!(
                    "{rel}:{}: {} は略記。 先に `cargo xtask migrate expand`",
                    n + 1,
                    &line[a.start..a.end]
                ));
            }
        }
    }
}

/// `text` にある、付け直す ID の数。
fn mentions(text: &str, map: &Renames) -> usize {
    text.lines()
        .flat_map(|line| id_tokens(line, IdForms::Both))
        .filter(|id| map.contains(id))
        .count()
}

/// 1件1ファイルの記録は、ファイル名が ID と一致する。
fn renamed_file(rel: &str, map: &Renames) -> String {
    let (dir, name) = rel.rsplit_once('/').unwrap_or(("", rel));
    match name.strip_suffix(".toml") {
        Some(stem) if map.contains(stem) => format!("{dir}/{}.toml", map.follow(stem)),
        _ => rel.to_owned(),
    }
}

/// 付け直したあとの本文に、ID とは読めない形で残った古い ID と、番号の無い書き方を知らせる。
///
/// 前者は試験の名前（`fn dec_…_001_は`）や、後ろに語が続くもの。 どちらも検査は拾わない。
fn note_leftovers(map: &Renames, step: &mut Step) {
    let areas: BTreeSet<String> = map
        .pairs()
        .filter_map(|(from, _)| from.rsplit_once('-').map(|(area, _)| area.to_owned()))
        .collect();
    let mut near: BTreeMap<&String, Vec<String>> = BTreeMap::new();
    let mut bare: BTreeMap<&String, Vec<String>> = BTreeMap::new();
    for (rel, text) in &step.files {
        if is_left_alone(rel) || rel == RENAMES_PATH {
            continue;
        }
        for (n, line) in text.lines().enumerate() {
            let is_run = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
            for run in line
                .split(|c| !is_run(c))
                .filter(|run| run.contains(['-', '_']))
            {
                let folded = run.to_ascii_uppercase().replace('_', "-");
                let parts: Vec<&str> = folded.split('-').collect();
                let found = |n: usize, hit: &dyn Fn(&str) -> bool| {
                    parts.windows(n).any(|w| hit(&w.join("-")))
                };
                let site = format!("{}: {run}", n + 1);
                if found(3, &|id| map.contains(id)) {
                    near.entry(rel).or_default().push(site);
                } else if run.starts_with(|c: char| c.is_ascii_uppercase())
                    && found(2, &|area| areas.contains(area))
                {
                    bare.entry(rel).or_default().push(site);
                }
            }
        }
    }
    for (what, sites) in [
        (
            "古い ID を含むが、ID とは読めないので書き換えていない",
            near,
        ),
        ("領域だけを挙げている。 領域は付け直しで無くなる", bare),
    ] {
        step.notes.extend(
            sites
                .into_iter()
                .map(|(rel, at)| format!("{rel}: {what}。 人が見る（{}）", at.join("、"))),
        );
    }
}

/// `fslc lint` の ID 規約を作り、`fslc lint` を呼んでいる場所をそれへ向ける。
fn use_id_policy(tree: &Tree, step: &mut Step) {
    let after = view_of(&tree.root, &step.files);
    let Some((path, text)) = id_policy(&after) else {
        return;
    };
    step.files.insert(path, text);
    let new = format!("/{ID_POLICY_FILE}");
    for rel in scanned_files(&after, ScanScope::All) {
        if is_left_alone(&rel) || rel.starts_with("xtask/") {
            continue;
        }
        let Some(text) = step.files.get_mut(&rel) else {
            continue;
        };
        let pointed: String = text
            .split_inclusive('\n')
            .map(|line| {
                if line.contains("fslc lint") && line.contains("--project") {
                    line.replace("/fsl-project.toml", &new)
                } else {
                    line.to_owned()
                }
            })
            .collect();
        if pointed != *text {
            step.notes.push(format!(
                "{rel}: `fslc lint` に渡す規約を {ID_POLICY_FILE} にする"
            ));
            *text = pointed;
        }
    }
}
