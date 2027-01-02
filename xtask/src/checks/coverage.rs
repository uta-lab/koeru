//! `cargo xtask check-coverage`

use super::CheckContext;
use crate::diagnostic::Report;
use crate::graph::NodeKey;
use crate::knowledge::design::Design;
use crate::knowledge::{fsl_sites, requirements};
use crate::repo::RepoView;
use crate::views::coverage::{Axis, Coverage};

/// 要件ごとに、形式にした contract、引いているコード、確かめる Probe を並べる（`DEC-GR0QPN` の
/// 写し方の8）。
///
/// どれにも覆われない要件があっても落とさない。 覆われていることも、満たしていることの証明ではない。
/// 落とすのは、コードの走査が欠けたときと、3つの軸のどれかが丸ごと 0 件のとき。 どちらも、
/// 数が減るだけで一覧は緑のまま出る。 もう1つは、未実装と書いた要件を Probe が確かめているとき
/// （`DEC-AMNQ23`）。 コードの引用では落とさない——未実装だと断るコメントも、ID を引く。
pub(crate) fn check_coverage(ctx: &CheckContext<'_>, rep: &mut Report) {
    if requirements(ctx.entries).0.is_empty() {
        rep.error_code(
            "coverage.nothing-to-check",
            "技術要件が1件も無い。 置き場所を確かめる",
        );
        return;
    }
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
