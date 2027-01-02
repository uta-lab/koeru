//! `cargo xtask check-coverage`

use std::collections::BTreeSet;

use super::CheckContext;
use crate::diagnostic::Report;
use crate::graph::NodeKey;
use crate::knowledge::design::Design;
use crate::knowledge::{fsl_sites, list_of, requirements, str_of, with_schema};
use crate::repo::RepoView;
use crate::views::coverage::{Axis, Coverage};

/// 要件が、何に支えられているかを出す。
///
/// 技術要件を1件1ファイルに分けた版では、合否の無い一覧（[`list_coverage`]、`DEC-GR0QPN` の
/// 写し方の8）。 収集ファイルが1つでも残っていれば、台帳を読む互換 view が合否を持つ
/// ——分ける途中で、合否が黙って消えないように。
pub(crate) fn check_coverage(ctx: &CheckContext<'_>, rep: &mut Report) {
    if requirements(ctx.entries).0.is_empty() {
        rep.error_code(
            "coverage.nothing-to-check",
            "技術要件が1件も無い。 置き場所を確かめる",
        );
        return;
    }
    if with_schema(ctx.entries, "requirement-set").next().is_some() {
        check_ledger_coverage(ctx, rep);
    } else {
        list_coverage(ctx, rep);
    }
}

/// 要件ごとに、形式にした contract、引いているコード、確かめる Probe を並べる。
///
/// どれにも覆われない要件があっても落とさない。 覆われていることも、満たしていることの証明ではない。
/// 落とすのは、コードの走査が欠けたときと、3つの軸のどれかが丸ごと 0 件のとき。 どちらも、
/// 数が減るだけで一覧は緑のまま出る。 もう1つは、未実装と書いた要件を Probe が確かめているとき
/// （`DEC-AMNQ23`）。 コードの引用では落とさない——未実装だと断るコメントも、ID を引く。
fn list_coverage(ctx: &CheckContext<'_>, rep: &mut Report) {
    let view = RepoView::working_tree(ctx.root);
    let design = Design::from_entries(ctx.root, ctx.entries, &fsl_sites(ctx.root));
    let coverage = Coverage::build(&view, &design, &design.graph());
    let s = coverage.summary();
    for what in &coverage.unreadable {
        rep.error_code(
            "coverage.unreadable-code",
            format!("コードを読めない: {what}"),
        );
    }
    // 置き場所も読み方も言語で違うので、片方だけが丸ごと落ちうる。
    for (language, extensions) in [("Rust", &["rs"][..]), ("TypeScript", &["ts", "tsx"])] {
        if !coverage.is_cited_from(extensions) {
            rep.error_code(
                "coverage.no-code-citation",
                format!(
                    "要件を引いている製品の {language} のコードが1件も無い。 走査の範囲を確かめる"
                ),
            );
        }
    }
    for (covered, code, what) in [
        (
            s.formalized,
            "coverage.no-formalization",
            "要件を形式にした FSL の contract",
        ),
        (s.targeted, "coverage.no-probe", "要件を確かめる Probe"),
    ] {
        if covered == 0 {
            rep.error_code(code, format!("{what} が1件も無い。 置き場所を確かめる"));
        }
    }
    rep.note_code(
        "coverage.summary",
        format!(
            "要件 {} 件（定量の上限を含む） / 形式にした {} 件 / コードが引く {} 件 / Probe が確かめる {} 件 / どれにも覆われない {} 件 / 未実装と書いた {} 件",
            s.requirements,
            s.formalized,
            s.implemented,
            s.targeted,
            s.uncovered,
            s.unimplemented
        ),
    );
    for r in &coverage.requirements {
        let Some(reason) = &r.unimplemented else {
            continue;
        };
        let names = |axis: &Axis| {
            axis.by
                .iter()
                .map(|key| match key {
                    NodeKey::Object(id) => id.as_str(),
                    NodeKey::Locator { value, .. } => value.as_str(),
                })
                .collect::<Vec<_>>()
                .join(", ")
        };
        if r.targets.is_covered() {
            rep.error_code(
                "coverage.unimplemented-has-probe",
                format!(
                    "{} は未実装と書いてあるのに、{} が確かめている。 実装したなら unimplemented を消す",
                    r.requirement,
                    names(&r.targets)
                ),
            );
        }
        let cited = if r.implements.is_covered() {
            format!("。 コードの引用: {}", names(&r.implements))
        } else {
            String::new()
        };
        rep.note_code(
            "coverage.unimplemented",
            format!("未実装 {}: {reason}{cited}", r.requirement),
        );
    }
    for r in &coverage.requirements {
        let code = if r.is_uncovered() {
            "coverage.uncovered"
        } else {
            "coverage.requirement"
        };
        rep.note_code(
            code,
            format!(
                "{}: 形式 {} / コード {} / Probe {} — {}",
                r.requirement,
                r.formalizes.by.len(),
                r.implements.by.len(),
                r.targets.by.len(),
                r.title.as_deref().unwrap_or("")
            ),
        );
    }
}

/// どの部品にも支えられていない要件を数える。
///
/// 実装前は埋まっていないのが正常で、埋まらないまま実装に入るのが異常だという線引きにしている。
///
/// 旧い meta（`CMP` の台帳）を `Entry` のまま読む互換 view。
fn check_ledger_coverage(ctx: &CheckContext<'_>, rep: &mut Report) {
    let entries = ctx.entries;
    let (reqs, _) = requirements(entries);
    let mut supported: BTreeSet<String> = BTreeSet::new();
    let mut with_link = 0usize;
    let mut components = 0usize;
    for e in with_schema(entries, "component-ledger") {
        for t in e.items() {
            // 採らないと決めた部品は支えない。
            // `参照のみ` は数える。 「自前で書くが、仕様の出どころはここ」も答えのうち。
            if matches!(str_of(&t, "status"), Some("不適" | "候補外")) {
                continue;
            }
            components += 1;
            let s = list_of(&t, "supports_requirements");
            if !s.is_empty() {
                with_link += 1;
            }
            supported.extend(s);
        }
    }
    // 外部部品が要らない要件がある。 導出規約や表示の決まりは、書けば済む。
    // `needs_component = false` を宣言したものは数えない。
    let mut self_contained = 0usize;
    let mut uncovered: Vec<&str> = reqs
        .iter()
        .filter(|(_, t)| {
            let needs = t
                .get("needs_component")
                .and_then(toml::Value::as_bool)
                .unwrap_or(true);
            if !needs {
                self_contained += 1;
            }
            needs
        })
        .map(|(id, _)| id.as_str())
        .filter(|id| !supported.contains(*id))
        .collect();
    uncovered.sort_unstable();
    rep.note_code(
        "coverage.summary",
        format!("採る見込みの部品 {components} 件 / うち要件を指しているもの {with_link} 件"),
    );
    rep.note_code(
        "coverage.summary",
        format!(
            "要件 {} 件 / 外部部品が要らないと宣言 {} 件 / 支える部品がある {} 件 / 無い {} 件",
            reqs.len(),
            self_contained,
            supported.len(),
            uncovered.len()
        ),
    );
    for id in &uncovered {
        rep.error_code(
            "coverage.uncovered-requirement",
            format!("{id} を支える部品が1つも無い"),
        );
    }
    // 両方を宣言しているのは、どちらかが間違っている。
    // 部品に支えられているなら「外部部品が要らない」は成り立たない。
    for (id, t) in &reqs {
        let free = t
            .get("needs_component")
            .and_then(toml::Value::as_bool)
            .is_some_and(|b| !b);
        if free && supported.contains(id) {
            rep.error_code(
                "coverage.needs-component-conflict",
                format!("{id} は needs_component = false なのに、支える部品が宣言されている"),
            );
        }
    }
}
