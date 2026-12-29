//! `fslc drive` の結果と、除いた場面の一覧の突き合わせ。
//!
//! 除いた場面は、必ずずれる場面でなければならない。 通るようになった除外を残すと、
//! 次にそこが壊れたときに黙って通る。

use std::collections::{BTreeMap, BTreeSet};

use serde::Deserialize;

use crate::Object;

/// `fslc testplan` の場面。 `setup` のあとの状態で、`target` が拒まれることを見る。
///
/// 絞り込んだ計画には、`target` が受理されることを見る場面も1つずつ入る。
#[derive(Debug, Deserialize)]
pub struct Case {
    pub name: String,
    pub setup: Vec<Call>,
    pub target: Call,
    expected: Expected,
}

impl Case {
    /// `target` の直前の、仕様の状態。 除けるのは拒まれる場面だけで、拒まれた手は状態を変えない。
    #[must_use]
    pub const fn state(&self) -> &Object {
        &self.expected.state
    }

    fn is_rejection(&self) -> bool {
        self.expected.outcome_kind != "ok"
    }
}

#[derive(Debug, Deserialize)]
pub struct Call {
    pub action: String,
    pub params: Object,
}

#[derive(Debug, Deserialize)]
struct Expected {
    outcome_kind: String,
    state: Object,
}

/// 除いた場面の束と、その理由。
#[derive(Clone, Copy)]
pub struct Exclusion {
    pub id: &'static str,
    pub reason: &'static str,
    pub covers: fn(&Case) -> bool,
}

impl std::fmt::Debug for Exclusion {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Exclusion").field("id", &self.id).finish()
    }
}

/// 突き合わせの結果。
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Summary {
    /// `fslc drive` が走らせた場面の数。 1本の道（walk）を含む。
    pub run: usize,
    /// 除外ごとの場面の数。 2つの束に入る場面は両方に数える。
    pub excluded: BTreeMap<&'static str, usize>,
    /// 除いた場面の数。 重なりは1つに数える。
    pub excluded_total: usize,
    /// 合格にできない理由。 空なら合格。
    pub problems: Vec<String>,
}

#[derive(Deserialize)]
struct Plan {
    cases: Vec<Case>,
}

#[derive(Deserialize)]
struct Outcome {
    cases_planned: usize,
    cases_run: usize,
    failures: Vec<Failure>,
}

#[derive(Deserialize)]
struct Failure {
    case: Option<String>,
    kind: String,
    #[serde(flatten)]
    rest: Object,
}

/// `fslc drive` の1回ぶん。 action ごとに分けて並べて走らせたものの1つ。
#[derive(Debug, Clone)]
pub struct Slice {
    /// 同じ絞り込みの `fslc testplan`。 計画ではなく1本の道（walk）を走らせた回は `None`。
    pub plan: Option<String>,
    /// `fslc drive` の結果。
    pub outcome: String,
}

/// 計画と、分けて走らせた結果を突き合わせる。
///
/// `plan` は絞り込んでいない `fslc testplan` で、分けた結果がその全件を覆っているかを見る。
///
/// # Errors
///
/// JSON を読めないとき。 `fslc drive` がアダプタを起動できなかったときも、
/// `failures` が無いのでここに来る。
pub fn judge(
    plan: &str,
    slices: &[Slice],
    exclusions: &[Exclusion],
) -> Result<Summary, serde_json::Error> {
    let whole: Plan = serde_json::from_str(plan)?;
    let mut summary = Summary::default();
    let mut cases = Vec::new();
    let mut failures: BTreeMap<String, Vec<Failure>> = BTreeMap::new();
    for slice in slices {
        let planned = match &slice.plan {
            Some(plan) => serde_json::from_str::<Plan>(plan)?.cases,
            None => Vec::new(),
        };
        let expected = slice.plan.as_ref().map_or(1, |_| planned.len());
        let outcome: Outcome = serde_json::from_str(&slice.outcome)?;
        if outcome.cases_planned != expected || outcome.cases_run != expected {
            summary.problems.push(format!(
                "走った場面の数が合わない。 計画 {expected}、drive の計画 {}、走った {}",
                outcome.cases_planned, outcome.cases_run
            ));
        }
        summary.run += outcome.cases_run;
        cases.extend(planned);
        for failure in outcome.failures {
            failures
                .entry(failure.case.clone().unwrap_or_default())
                .or_default()
                .push(failure);
        }
    }
    if !slices.iter().any(|s| s.plan.is_none()) {
        summary.problems.push("walk を走らせていない".to_owned());
    }
    let names: BTreeSet<&str> = cases.iter().map(|c| c.name.as_str()).collect();
    let left_out = whole
        .cases
        .iter()
        .filter(|c| !names.contains(c.name.as_str()))
        .count();
    if left_out > 0 {
        summary.problems.push(format!(
            "分けたどの回にも入っていない場面が {left_out} 件ある"
        ));
    }

    for exclusion in exclusions {
        summary.excluded.insert(exclusion.id, 0);
    }
    for case in &cases {
        let covering: Vec<&'static str> = exclusions
            .iter()
            .filter(|e| case.is_rejection() && (e.covers)(case))
            .map(|e| e.id)
            .collect();
        for &id in &covering {
            *summary.excluded.entry(id).or_default() += 1;
        }
        let failed = failures.remove(&case.name).unwrap_or_default();
        if covering.is_empty() {
            summary
                .problems
                .extend(failed.iter().map(|f| describe(case, f)));
            continue;
        }
        summary.excluded_total += 1;
        if failed.is_empty() {
            summary.problems.push(format!(
                "{}: 除いてあるが、通るようになった（{}）。 除外を直す。 {}",
                case.name,
                covering.join("、"),
                path(case)
            ));
        }
        // 除外が許すのは「仕様は拒むが、実装は受理する」最後の1手だけ。
        summary.problems.extend(
            failed
                .iter()
                .filter(|f| f.kind != "unexpected_accept" || !f.is_at(case.setup.len()))
                .map(|f| describe(case, f)),
        );
    }
    // 計画に無い場面（walk、線の失敗）の失敗は、除けない。
    for failure in failures.into_values().flatten() {
        summary.problems.push(format!(
            "{}: {} {}",
            failure.case.as_deref().unwrap_or("（場面の外）"),
            failure.kind,
            serde_json::Value::from(failure.rest)
        ));
    }
    for (id, count) in &summary.excluded {
        if *count == 0 {
            summary
                .problems
                .push(format!("除外 {id} に当たる場面が無い。 一覧から消す"));
        }
    }
    Ok(summary)
}

impl Failure {
    fn is_at(&self, step: usize) -> bool {
        self.rest.get("step").and_then(serde_json::Value::as_u64) == u64::try_from(step).ok()
    }
}

fn path(case: &Case) -> String {
    let calls: Vec<String> = case
        .setup
        .iter()
        .chain([&case.target])
        .map(|c| format!("{}{}", c.action, serde_json::Value::from(c.params.clone())))
        .collect();
    calls.join(" → ")
}

fn describe(case: &Case, failure: &Failure) -> String {
    let mut detail = String::new();
    for key in [
        "step",
        "expected_outcome",
        "observed_outcome",
        "mismatches",
        "message",
    ] {
        if let Some(v) = failure.rest.get(key) {
            detail.push_str(&format!(" {key}={v}"));
        }
    }
    format!("{}: {}{detail}。 {}", case.name, failure.kind, path(case))
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLAN: &str = r#"{"cases":[
        {"name":"a","setup":[],"target":{"action":"add","params":{}},"expected":{"outcome_kind":"requires_failed","state":{"n":0}}},
        {"name":"b","setup":[{"action":"add","params":{}}],"target":{"action":"add","params":{}},"expected":{"outcome_kind":"requires_failed","state":{"n":1}}}
    ]}"#;
    /// 絞り込むと足される、受理を見る場面。 そのあとの状態が除外の条件に当たる。
    const ACCEPT: &str = r#"{"cases":[
        {"name":"accept_add","setup":[],"target":{"action":"add","params":{}},"expected":{"outcome_kind":"ok","state":{"n":1}}}
    ]}"#;

    const AT_ONE: Exclusion = Exclusion {
        id: "AT_ONE",
        reason: "",
        covers: |case| case.state()["n"] == 1,
    };

    fn slice(plan: Option<&str>, planned: usize, run: usize, failures: &str) -> Slice {
        Slice {
            plan: plan.map(str::to_owned),
            outcome: format!(
                r#"{{"cases_planned":{planned},"cases_run":{run},"failures":[{failures}]}}"#
            ),
        }
    }

    /// 計画の全件と walk を走らせ、計画の側で `failures` が出た。
    fn outcome(failures: &str) -> Vec<Slice> {
        vec![slice(Some(PLAN), 2, 2, failures), slice(None, 1, 1, "")]
    }

    fn accepted(case: &str, step: usize) -> String {
        format!(r#"{{"case":"{case}","step":{step},"kind":"unexpected_accept"}}"#)
    }

    fn problems(slices: &[Slice], exclusions: &[Exclusion]) -> Vec<String> {
        judge(PLAN, slices, exclusions).expect("読める").problems
    }

    #[test]
    fn an_excluded_case_that_drifts_is_counted_and_accepted() {
        let summary = judge(PLAN, &outcome(&accepted("b", 1)), &[AT_ONE]).expect("読める");
        assert_eq!(summary.problems, Vec::<String>::new());
        assert_eq!((summary.run, summary.excluded_total), (3, 1));
        assert_eq!(summary.excluded["AT_ONE"], 1);
    }

    #[test]
    fn drift_outside_the_list_is_a_problem() {
        for failure in [
            accepted("a", 0),
            accepted("walk", 5),
            r#"{"case":null,"kind":"adapter_crash"}"#.to_owned(),
        ] {
            assert_eq!(problems(&outcome(&failure), &[]).len(), 1, "{failure}");
        }
    }

    /// 除いた場面でも、許した形と違うずれは見逃さない。
    #[test]
    fn an_exclusion_covers_only_the_last_step_being_accepted() {
        for failure in [
            accepted("b", 0),
            r#"{"case":"b","step":1,"kind":"state_mismatch"}"#.to_owned(),
        ] {
            assert_eq!(problems(&outcome(&failure), &[AT_ONE]).len(), 1);
        }
    }

    /// 受理を見る場面は、除外の条件に当たっても除かない。
    #[test]
    fn an_accepted_step_is_never_excluded() {
        let mut slices = outcome(&accepted("b", 1));
        slices.push(slice(Some(ACCEPT), 1, 1, ""));
        assert_eq!(problems(&slices, &[AT_ONE]), Vec::<String>::new());
        slices[2] = slice(
            Some(ACCEPT),
            1,
            1,
            r#"{"case":"accept_add","step":0,"kind":"unexpected_reject"}"#,
        );
        assert_eq!(problems(&slices, &[AT_ONE]).len(), 1);
    }

    #[test]
    fn a_stale_exclusion_is_a_problem() {
        let passes_now = problems(&outcome(""), &[AT_ONE]);
        assert!(passes_now[0].contains("通るようになった"), "{passes_now:?}");

        let nowhere = Exclusion {
            id: "NOWHERE",
            reason: "",
            covers: |_| false,
        };
        let nowhere = problems(&outcome(""), &[nowhere]);
        assert!(nowhere[0].contains("当たる場面が無い"), "{nowhere:?}");
    }

    #[test]
    fn a_run_that_left_something_out_is_a_problem() {
        let walk = || slice(None, 1, 1, "");
        for (slices, expected) in [
            (vec![slice(Some(PLAN), 2, 1, ""), walk()], "数が合わない"),
            (vec![slice(Some(PLAN), 2, 2, "")], "walk を走らせていない"),
            (
                vec![slice(Some(r#"{"cases":[]}"#), 0, 0, ""), walk()],
                "入っていない場面が 2 件",
            ),
        ] {
            let found = problems(&slices, &[]);
            assert!(
                found.len() == 1 && found[0].contains(expected),
                "{expected}: {found:?}"
            );
        }
    }
}
