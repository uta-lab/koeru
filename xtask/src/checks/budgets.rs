//! `cargo xtask check-budgets`

use std::collections::BTreeMap;

use super::CheckContext;
use crate::diagnostic::{Location, Report};
use crate::knowledge::design::Design;
use crate::knowledge::{Entry, Id, str_of};
use crate::views::budget::{Budget, BudgetIssue, BudgetView};
use crate::views::derivation::DerivationError;

/// 予算か。 旧い `budget` と、配分を持つ定量の要件。 配分の無い定量の要件は数えない。
fn is_budget(e: &Entry) -> bool {
    match e.shape.schema {
        "budget" => true,
        "requirement" => e.table.contains_key("allocations"),
        _ => false,
    }
}

/// 配分の合計が上限を超えていないか。
///
/// 山は `Entry` のまま数え、合否もここが持つ。 Budget View の数え方とは別に書いてあり、同じ数に
/// なることを `views::budget` の試験が見る。 小計と、行の書き方の誤りは View から引く。
pub(crate) fn check_budgets(ctx: &CheckContext<'_>, rep: &mut Report) {
    if !ctx.entries.iter().any(is_budget) {
        rep.error_code(
            "budgets.nothing-to-check",
            "予算が1件も無い。 置き場所を確かめる",
        );
    }
    // FSL の契約は予算の数に効かないので、索引を渡さない。
    let design = Design::from_entries(ctx.root, ctx.entries, &BTreeMap::new());
    let view = BudgetView::from_design(&design);
    for e in ctx.entries.iter().filter(|e| is_budget(e)) {
        let file = e.path.display().to_string();
        let here = || Some(Location::new(&e.path, None));
        let id = str_of(&e.table, "id").unwrap_or("?");
        let Some(limit) = e.table.get("limit").and_then(toml::Value::as_integer) else {
            rep.error_at(
                "budgets.limit-not-integer",
                here(),
                format!("{file}: `limit` が整数でない"),
            );
            continue;
        };
        let unit = str_of(&e.table, "unit").unwrap_or("");
        let allocations = e
            .table
            .get("allocations")
            .and_then(toml::Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or_default();

        // 同時に常駐しない工程を足し合わせない。 `mode` を持つ行はそのモードでだけ数え、
        // 持たない行はどのモードにも乗る。上限と比べるのはモードごとの合計の最大値。
        let mut common = 0i64;
        let mut per_mode: BTreeMap<String, i64> = BTreeMap::new();
        let mut unmeasured = 0usize;
        let mut steps = 0usize;
        let mut without_value = 0usize;
        for a in allocations {
            let Some(t) = a.as_table() else { continue };
            // 小計行と参考行は二重計上になるので合計に入れない。
            let kind = t
                .get("kind")
                .and_then(toml::Value::as_str)
                .unwrap_or("step");
            if kind != "step" {
                continue;
            }
            steps += 1;
            let v = match t.get("value").and_then(toml::Value::as_integer) {
                Some(v) => v,
                None => {
                    without_value += 1;
                    0
                }
            };
            match str_of(t, "mode") {
                Some(m) => *per_mode.entry(m.to_owned()).or_default() += v,
                None => common += v,
            }
            if t.get("measured").and_then(toml::Value::as_bool) != Some(true) {
                unmeasured += 1;
            }
        }

        let (peak_mode, total) = if per_mode.is_empty() {
            ("—".to_owned(), common)
        } else {
            per_mode
                .iter()
                .map(|(m, v)| (m.clone(), common + v))
                .max_by_key(|(_, v)| *v)
                .unwrap_or(("—".to_owned(), common))
        };

        let ratio = if limit > 0 { total * 100 / limit } else { 0 };
        rep.note_at(
            "budgets.peak",
            here(),
            format!(
                "{id}: 山 {total}{unit}（{peak_mode}） / 上限 {limit}{unit}（{ratio}%）工程 {steps} 件 / 実測済みでない {unmeasured} / 数値未設定 {without_value}"
            ),
        );
        for (m, v) in &per_mode {
            rep.note_at(
                "budgets.mode",
                here(),
                format!(
                    "    {m}: {}{unit}（共通 {common}{unit} を含む）",
                    common + v
                ),
            );
        }
        if let Some(budget) = view.budgets().iter().find(|b| b.id.as_str() == id) {
            for line in group_lines(budget) {
                rep.note_at("budgets.group", here(), line);
            }
        }
        if total > limit {
            rep.error_at(
                "budgets.over-limit",
                here(),
                format!(
                    "{id}: {peak_mode} の合計 {total}{unit} が上限 {limit}{unit} を超えている（{}{unit} 超過）",
                    total - limit
                ),
            );
        }
    }
    for issue in view.issues() {
        let Some((code, id, message)) = describe(issue) else {
            continue;
        };
        let at = ctx
            .entries
            .iter()
            .find(|e| str_of(&e.table, "id") == Some(id.as_str()))
            .map(|e| Location::new(&e.path, None));
        rep.error_at(code, at, format!("{id}: {message}"));
    }
}

/// `group` ごとの小計の行。 `group` にモードが混ざっていれば、その中の山を出す。
fn group_lines(budget: &Budget) -> Vec<String> {
    let unit = &budget.unit;
    budget
        .groups
        .iter()
        .map(|g| {
            let mode = g
                .tally
                .peak
                .mode
                .as_deref()
                .map_or_else(String::new, |m| format!("、{m}"));
            format!(
                "    {}: {}{unit}（小計{mode}）",
                g.group, g.tally.peak.total
            )
        })
        .collect()
}

/// View が見つけた問題の、診断の code と文言。 上限の誤りは、数える側がもう出している。
fn describe(issue: &BudgetIssue) -> Option<(&'static str, &Id, String)> {
    Some(match issue {
        BudgetIssue::LimitNotInteger { .. } => return None,
        BudgetIssue::UnknownRowKind { id, kind } => (
            "budgets.unknown-row-kind",
            id,
            format!("配分の kind `{kind}` を知らない。 合計に入らない"),
        ),
        BudgetIssue::NotUpperBound { id } => (
            "budgets.not-upper-bound",
            id,
            "配分を持つ要件の `operator` は `<=` で書く".to_owned(),
        ),
        BudgetIssue::StepValueNotInteger { id, label } => (
            "budgets.value-not-integer",
            id,
            format!(
                "配分「{}」の `value` が整数でない",
                label.as_deref().unwrap_or("?")
            ),
        ),
        BudgetIssue::NegativeStepValue { id, label } => (
            "budgets.negative-value",
            id,
            format!("配分「{}」の `value` が負", label.as_deref().unwrap_or("?")),
        ),
        BudgetIssue::Derivation { id, row, error } => (
            "budgets.derivation",
            id,
            format!(
                "導出「{}」: {}",
                row.as_deref().unwrap_or("?"),
                explain(error)
            ),
        ),
    })
}

fn explain(error: &DerivationError) -> String {
    match error {
        DerivationError::UnknownOperation => "`op` は `product` か `sum` で書く".to_owned(),
        DerivationError::UnreadableInputs => {
            "`inputs` の1件は、`ref` だけか、`name` と `unit` と（測ってあれば）数の `value` で書く"
                .to_owned()
        }
        DerivationError::UnknownReference { name } => {
            format!("`ref` の「{name}」という行が、これより上に無い")
        }
        DerivationError::DuplicateName => "同じ名前の行が上にある".to_owned(),
        DerivationError::ValueNotNumber => "`value` が数でない".to_owned(),
        DerivationError::ValueWithoutBasis => {
            "測っていない係数を含むので、`value` を書かない".to_owned()
        }
        DerivationError::Mismatch { written, computed } => {
            format!("書いてある値は {written} だが、計算すると {computed} になる")
        }
        DerivationError::UnitMismatch => {
            "`unit` が、入力の単位から決まる単位と違う（和は全部同じ単位、積は約分した単位）"
                .to_owned()
        }
    }
}
