//! meta を読む。

use std::path::Path;

use super::fsl::unreadable_fsl;
use super::ids::{Id, WORKLOAD_SCHEME, is_slug};
use super::model::{Entry, Layout, RowArray, shape_of, str_of};
use crate::diagnostic::Report;
use crate::repo::{META_DIR, MOVED_SPEC_DIR, RepoView, SPEC_DIR, has_spec_sources, is_meta_record};

/// 本文を取り出せなかった記録の診断。 形の誤りと違って、中に何があったかを誰も言えない。
pub(crate) const UNREADABLE: &str = "meta.unreadable";

/// meta を読む。 作業ツリーだけを読む、[`load_view`] への薄い包み。
///
/// 版を選ばず読めれば足りる既存の消費者は、ここだけを呼べばよい。 出す診断・
/// `Entry` の中身は、作業ツリーを渡した [`load_view`] と1バイトも変えない
/// ——`xtask/tests/commands.rs` がそれを固定している。
pub(crate) fn load(root: &Path, rep: &mut Report) -> Vec<Entry> {
    load_view(&RepoView::working_tree(root), rep)
}

/// `view` の版（作業ツリー、または任意の git の版）から meta を読む。
///
/// **形を名乗らないファイル、名乗った形と中身が合わないファイルは、
/// 読み飛ばさずに落とす。** 黙って0件になる経路を作らないため。
///
/// 旧い版を読むと、今の `SHAPES` に無い schema（廃止済み・改名済み）に
/// 出会うことがある。 それも「知らない schema」として診断へ積むだけで、
/// 読み込み全体は止めない——`SemanticGraph::build`（X05）が旧い版を graph に
/// することを諦めずに済むように。
///
/// 置き場所は、移す前と移した後（`DEC-5S5M91`）の両方を読む。 1つの版の中で混ざっていれば
/// 落とす。
pub(crate) fn load_view(view: &RepoView, rep: &mut Report) -> Vec<Entry> {
    let root = view.root();
    let mut rels: Vec<String> = view
        .walk(META_DIR)
        .into_iter()
        .filter(|rel| is_meta_record(rel))
        .collect();
    rels.sort();
    // 移す前の仕様は meta の外にある。
    for dir in [META_DIR, SPEC_DIR]
        .iter()
        .flat_map(|dir| view.unreadable_dirs(dir))
    {
        rep.error_code(UNREADABLE, format!("{dir}。 中の記録を数えていない"));
    }
    for (rel, why) in unreadable_fsl(view) {
        rep.error_code(
            UNREADABLE,
            format!(
                "{}: {why}。 中の要求の ID を数えていない",
                root.join(rel).display()
            ),
        );
    }
    let layout = Layout::of(&rels);
    // 片方しか読まないので、残ったほうの契約が黙って消える。
    if has_spec_sources(view, SPEC_DIR) && has_spec_sources(view, MOVED_SPEC_DIR) {
        rep.error(format!(
            "{SPEC_DIR}/ と {MOVED_SPEC_DIR}/ の両方に仕様がある。 どちらか1つに置く"
        ));
    }

    // 版から読むと、1件ずつでは `git` をファイルの数だけ起動する。 まとめて読む。
    let texts = view.read_many(&rels);

    let mut out = Vec::new();
    for (rel, text) in rels.into_iter().zip(texts) {
        // `Entry::path` は root 込みのまま持つ——作業ツリーを渡したときに、
        // 既存コマンドの診断文言（`path.display()`）を1文字も変えないため。
        let path = root.join(&rel);
        let file = path.display().to_string();
        let text = match text {
            Ok(Some(text)) => text,
            Ok(None) | Err(_) => {
                rep.error_code(UNREADABLE, format!("{file}: 読めない"));
                continue;
            }
        };
        let table = match text.parse::<toml::Table>() {
            Ok(t) => t,
            Err(e) => {
                rep.error(format!("{file}: TOML として読めない: {e}"));
                continue;
            }
        };
        let Some(schema) = table.get("schema").and_then(toml::Value::as_str) else {
            rep.error(format!(
                "{file}: `schema` が無い。ファイルは自分の形を名乗る必要がある"
            ));
            continue;
        };
        let Some(shape) = shape_of(schema) else {
            rep.error(format!("{file}: 知らない schema `{schema}`"));
            continue;
        };
        let expected = format!("{META_DIR}/{}", shape.dir_in(layout));
        if rel.rsplit_once('/').map(|(dir, _)| dir) != Some(expected.as_str()) {
            rep.error(format!("{file}: schema `{schema}` は {expected}/ に置く"));
            continue;
        }
        out.push(Entry {
            path,
            shape,
            table,
            text,
        });
    }

    for e in &out {
        check_shape(e, rep);
    }
    out
}

/// 技術要件の収集ファイルにある、付け直したあとの ID（`REQ-<opaque>`）か。 ID の付け直しと、
/// 1件1ファイルへの分割は別の変更なので、そのあいだだけ収集ファイルが目標の形を持つ
/// （`DEC-GR0QPN`）。 接頭辞が変わるのは技術要件だけ。
fn is_renumbered_requirement(prefix: &str, id: &str) -> bool {
    prefix == "TR-"
        && id
            .parse::<Id>()
            .is_ok_and(|id| id.is_target() && id.prefix() == "REQ")
}

/// 名乗った形どおりの中身になっているか。
fn check_shape(e: &Entry, rep: &mut Report) {
    let file = e.path.display().to_string();
    if let Some((prefix, required)) = e.shape.entity {
        for key in required {
            if !e.table.contains_key(*key) {
                rep.error(format!("{file}: 必須項目 `{key}` が無い"));
            }
        }
        match str_of(&e.table, "id") {
            Some(id) => {
                if !id.starts_with(prefix) {
                    rep.error(format!(
                        "{file}: id `{id}` は `{prefix}` で始まる必要がある"
                    ));
                }
                let stem = e
                    .path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or_default();
                // `:` をファイル名に使えない OS があるので、規模のファイル名は書き出しを除いた残り。
                let slug = id.strip_prefix(WORKLOAD_SCHEME);
                if stem != slug.unwrap_or(id) {
                    rep.error(format!("{file}: ファイル名が id `{id}` と一致しない"));
                }
                if slug.is_some_and(|s| !is_slug(s)) {
                    rep.error(format!(
                        "{file}: id `{id}` の名前に使えるのは、小文字の英数字とハイフンだけ"
                    ));
                }
            }
            None => rep.error(format!("{file}: `id` が文字列でない")),
        }
    }
    // entity 側の表配列にも、collection と同じ網を掛ける。
    // `[[allocations]]` を `[[allocatoins]]` と書いても、以前は黙って0件になっていた。
    if e.shape.entity.is_some() {
        let allowed: Vec<&str> = e.shape.entity_arrays.iter().map(|a| a.key).collect();
        for (k, v) in &e.table {
            let is_table_array = v
                .as_array()
                .is_some_and(|a| !a.is_empty() && a.iter().all(toml::Value::is_table));
            if is_table_array && !allowed.contains(&k.as_str()) {
                rep.error(format!(
                    "{file}: schema `{}` の知らない `[[{k}]]` がある。許すのは {allowed:?} だけ",
                    e.shape.schema
                ));
            }
        }
        for RowArray { key, required } in e.shape.entity_arrays {
            let Some(value) = e.table.get(*key) else {
                if *required {
                    rep.error(format!(
                        "{file}: schema `{}` は `[[{key}]]` を1件以上持つ必要がある",
                        e.shape.schema
                    ));
                }
                continue;
            };
            let rows = value.as_array().map(Vec::as_slice).unwrap_or_default();
            if rows.is_empty() || !rows.iter().all(toml::Value::is_table) {
                rep.error(format!(
                    "{file}: schema `{}` の `{key}` は、1件以上の表の配列で書く",
                    e.shape.schema
                ));
            }
        }
    }

    let Some((key, prefix, required)) = e.shape.collection else {
        return;
    };
    // 宣言したキー以外に表の配列があるのは、たいてい `[[requirement]]` を
    // `[[requirment]]` と書いたような打ち間違い。**一部だけ間違えると配列は空にならず、
    // その分だけ黙って減る。**
    for (k, v) in &e.table {
        if k == key {
            continue;
        }
        if v.as_array()
            .is_some_and(|a| !a.is_empty() && a.iter().all(toml::Value::is_table))
        {
            rep.error(format!(
                "{file}: schema `{}` の知らない `[[{k}]]` がある。`[[{key}]]` の打ち間違いではないか",
                e.shape.schema
            ));
        }
    }
    match e
        .table
        .get(key)
        .and_then(toml::Value::as_array)
        .map(Vec::as_slice)
    {
        // 0件を貢献するファイルは、たいてい打ち間違いである
        None | Some([]) => rep.error(format!(
            "{file}: schema `{}` は `[[{key}]]` を1件以上持つ必要がある",
            e.shape.schema
        )),
        Some(items) => {
            for (i, item) in items.iter().enumerate() {
                let Some(t) = item.as_table() else {
                    rep.error(format!("{file}: [[{key}]] の {i} 件目が表でない"));
                    continue;
                };
                for r in required {
                    if !t.contains_key(*r) {
                        rep.error(format!("{file}: [[{key}]] の {i} 件目に `{r}` が無い"));
                    }
                }
                if let Some(id) = t.get("id").and_then(toml::Value::as_str)
                    && !id.starts_with(prefix)
                    && !is_renumbered_requirement(prefix, id)
                {
                    rep.error(format!(
                        "{file}: [[{key}]] の id `{id}` は `{prefix}` で始まる必要がある"
                    ));
                }
            }
        }
    }
}
