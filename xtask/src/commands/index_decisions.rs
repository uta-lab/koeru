//! `cargo xtask index-decisions [--check]`

use std::fs;
use std::path::Path;
use std::process::ExitCode;

use crate::diagnostic::Report;
use crate::knowledge::{Entry, record_dir, str_of, with_schema};

/// 判断記録の索引。`index-decisions` が、判断と同じディレクトリに書く。 後ろは `meta/knowledge/`
/// へ移したあとの場所（`DEC-PLT-050`）。
///
/// 中身は全判断の一覧なので、1件足すと差分がそこら中の ID を引く。
/// 人が書いた引用ではないので、変更が触れた契約を数えるときは外す。
pub(crate) const DECISION_INDEXES: &[&str] = &[
    "meta/decisions/README.md",
    "meta/knowledge/decisions/README.md",
];

/// 判断記録の索引。
pub(crate) struct DecisionIndex {
    /// 根からの相対パス。
    pub(crate) path: String,
    pub(crate) text: String,
    /// 載せた判断の数。
    pub(crate) rows: usize,
}

/// `entries` を読んだ版の索引を作る。 判断が1件も無ければ `None`——空の索引で上書きしない。
pub(crate) fn decision_index(root: &Path, entries: &[Entry]) -> Option<DecisionIndex> {
    let mut rows: Vec<(String, String, String, String)> = Vec::new();
    for e in with_schema(entries, "decision") {
        let g = |k: &str| str_of(&e.table, k).unwrap_or_default().to_owned();
        let id = g("id");
        if id.is_empty() {
            continue;
        }
        rows.push((id, g("constraint_label"), g("title"), g("status")));
    }
    rows.sort();
    if rows.is_empty() {
        return None;
    }
    let dir = record_dir(root, entries, "decision").unwrap_or_else(|| "meta/decisions".to_owned());
    // 規律は `meta/README.md` が持つ。 索引から見た段の数は、置き場所の深さで決まる。
    let readme = format!("{}README.md", "../".repeat(dir.matches('/').count()));

    // 行継続（`\` 改行）で書かない。 続けた行の字下げがそのまま文字列に入り、
    // Markdown が9スペース分をコードブロックとして読む——説明も表の見出しも
    // コードとして描かれ、表が組まれない。生の文字列で、字下げせずに書く。
    let mut out = format!(
        r"# 判断記録の索引

`schema = 'decision'` のファイルの一覧。この索引は手で書かない。
`cargo xtask index-decisions` が `{dir}/*.toml` から作る。
中身を直すのは各 TOML 側で、索引は作り直す。

読み方と規律は [{readme}]({readme})。置き換えの関係（`supersedes` /
`superseded_by` / `status = 'superseded'`）は `cargo xtask check-meta` が双方向で検査する。

| ID | 何についての判断か | 決めたこと | 状態 |
|---|---|---|---|
",
    );
    for (id, label, title, status) in &rows {
        out.push_str(&format!(
            "| [{id}]({id}.toml) | {label} | {title} | {status} |\n"
        ));
    }
    out.push_str(&format!("\n{} 件。\n", rows.len()));

    Some(DecisionIndex {
        path: format!("{dir}/README.md"),
        text: out,
        rows: rows.len(),
    })
}

/// 判断記録の索引を作る。
///
/// 手で書くと、記録を足したときに片方だけが古くなる（禁止事項6）。
/// `check` なら書かずに突き合わせるだけ——CI はこちらを使う。
pub(crate) fn index_decisions(
    root: &Path,
    entries: &[Entry],
    check: bool,
    mut rep: Report,
) -> ExitCode {
    let Some(DecisionIndex { path, text, rows }) = decision_index(root, entries) else {
        rep.error("判断記録が1件も無い。 置き場所を確かめる");
        return rep.finish("index-decisions");
    };
    let dest = root.join(&path);
    let current = fs::read_to_string(&dest).unwrap_or_default();
    if check {
        if current != text {
            rep.error(format!(
                "{path} が古い。`cargo xtask index-decisions` で作り直す"
            ));
        }
        rep.note(format!("判断記録 {rows} 件"));
        return rep.finish("index-decisions");
    }
    if let Err(e) = fs::write(&dest, &text) {
        rep.error(format!("索引を書けない: {e}"));
    }
    rep.note(format!("判断記録 {rows} 件を索引にした"));
    rep.finish("index-decisions")
}
