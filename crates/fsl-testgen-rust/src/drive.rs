//! `fslc drive` の結果と、除いた場面の一覧の突き合わせ。
//!
//! 除いた場面は、必ずずれる場面でなければならない。 通るようになった除外を残すと、
//! 次にそこが壊れたときに黙って通る。
//!
//! 除いた場面は記録しておき、増えても減っても落とす。 条件が広すぎる除外や、仕様に足した状態が
//! 黙って除外に入るのを防ぐ。

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use serde::Deserialize;
use serde_json::Value;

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

    /// 場面を見分ける名前。 計画の番号や `setup` の道順は、仕様を少し変えただけで動く。
    fn scene(&self) -> String {
        format!(
            "{}{} {}",
            self.target.action,
            sorted(&Value::from(self.target.params.clone())),
            sorted(&Value::from(self.expected.state.clone()))
        )
    }
}

/// 鍵を並べ替えて1行で書く。 `serde_json` の鍵の順は、ほかの crate の feature で変わる。
fn sorted(value: &Value) -> String {
    match value {
        Value::Object(members) => {
            let members: BTreeMap<&String, &Value> = members.iter().collect();
            let members: Vec<String> = members
                .into_iter()
                .map(|(k, v)| format!("{}:{}", Value::from(k.as_str()), sorted(v)))
                .collect();
            format!("{{{}}}", members.join(","))
        }
        Value::Array(items) => {
            let items: Vec<String> = items.iter().map(sorted).collect();
            format!("[{}]", items.join(","))
        }
        other => other.to_string(),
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

/// 仕様と実装の答えが違ってよい理由の種類。 これ以外の理由では除かない。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cause {
    /// 仕様を有限に閉じるための上限。 製品の規則ではない。
    Finite,
    /// 断る場所が、つないだ層の外にある。
    OutsideLayer,
    /// 実装が仕様と違う。 直すまでの間だけ除くので、直す Issue の番号を必ず持つ。
    Drift { issue: u32 },
}

impl fmt::Display for Cause {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Finite => f.write_str("仕様の有限化"),
            Self::OutsideLayer => f.write_str("つないだ層の外で断る"),
            Self::Drift { issue } => write!(f, "実装のずれ #{issue}"),
        }
    }
}

/// 除いた場面の束と、その理由。
#[derive(Clone, Copy)]
pub struct Exclusion {
    pub id: &'static str,
    pub cause: Cause,
    pub reason: &'static str,
    pub covers: fn(&Case) -> bool,
}

impl fmt::Debug for Exclusion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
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
    /// 除外に無いのに、仕様が拒む手を実装が受理した場面の数。 0 でなければならない。
    pub unlisted: usize,
    /// 除いた場面の一覧。 記録しておくファイルの中身。
    pub listing: String,
    /// 合格にできない理由。 空なら合格。
    pub problems: Vec<String>,
}

/// 除外ごとの、場面の名前とそこへ至る手順。
type Scenes = BTreeMap<&'static str, BTreeMap<String, String>>;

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
/// `recorded` は前に記録した [`Summary::listing`]。 `None` なら比べない。
///
/// # Errors
///
/// JSON を読めないとき。 `fslc drive` がアダプタを起動できなかったときも、
/// `failures` が無いのでここに来る。
pub fn judge(
    plan: &str,
    slices: &[Slice],
    exclusions: &[Exclusion],
    recorded: Option<&str>,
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

    let mut scenes: Scenes = exclusions.iter().map(|e| (e.id, BTreeMap::new())).collect();
    for case in &cases {
        let covering: Vec<&'static str> = exclusions
            .iter()
            .filter(|e| case.is_rejection() && (e.covers)(case))
            .map(|e| e.id)
            .collect();
        for &id in &covering {
            scenes
                .entry(id)
                .or_default()
                .insert(case.scene(), path(case));
        }
        let failed = failures.remove(&case.name).unwrap_or_default();
        let is_drift = |f: &Failure| f.kind == "unexpected_accept" && f.is_at(case.setup.len());
        if covering.is_empty() {
            summary.unlisted += failed.iter().filter(|f| is_drift(f)).count();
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
                .filter(|f| !is_drift(f))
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
    for (id, scenes) in &scenes {
        summary.excluded.insert(*id, scenes.len());
        if scenes.is_empty() {
            summary
                .problems
                .push(format!("除外 {id} に当たる場面が無い。 一覧から消す"));
        }
    }
    summary.listing = render(&scenes);
    if let Some(recorded) = recorded {
        summary
            .problems
            .extend(changes(recorded, &scenes, &summary.listing));
    }
    Ok(summary)
}

const SECTION: &str = "## ";

/// 1場面を1行に置く。 増減がそのまま差分の行になる。
fn render(scenes: &Scenes) -> String {
    let mut out = String::from("# @generated 除いた場面の一覧。 直接は編集しない。\n");
    for (id, scenes) in scenes {
        out.push_str(&format!("\n{SECTION}{id}: {} 件\n", scenes.len()));
        for scene in scenes.keys() {
            out.push_str(scene);
            out.push('\n');
        }
    }
    out
}

/// 記録した一覧との違い。
fn changes(recorded: &str, scenes: &Scenes, listing: &str) -> Vec<String> {
    let mut before: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    let mut section = "";
    for line in recorded.lines() {
        if let Some(title) = line.strip_prefix(SECTION) {
            section = title.split(':').next().unwrap_or(title);
            before.entry(section).or_default();
        } else if !line.is_empty() && !line.starts_with('#') {
            before.entry(section).or_default().insert(line);
        }
    }

    let none = BTreeMap::new();
    let ids: BTreeSet<&str> = before.keys().chain(scenes.keys()).copied().collect();
    let mut out = Vec::new();
    for id in ids {
        let was = before.remove(id).unwrap_or_default();
        let now = scenes.get(id).unwrap_or(&none);
        let added: Vec<_> = now
            .iter()
            .filter(|(scene, _)| !was.contains(scene.as_str()))
            .collect();
        let gone: Vec<_> = was.iter().filter(|s| !now.contains_key(**s)).collect();
        if added.is_empty() && gone.is_empty() {
            continue;
        }
        out.push(format!(
            "除外 {id} が、記録の {} 件から {} 件に変わった（増えた {}、減った {}）",
            was.len(),
            now.len(),
            added.len(),
            gone.len()
        ));
        out.extend(
            added
                .iter()
                .map(|(scene, path)| format!("除外 {id} に増えた: {path}。 {scene}")),
        );
        out.extend(gone.iter().map(|s| format!("除外 {id} から減った: {s}")));
    }
    if out.is_empty() && recorded != listing {
        out.push("記録した一覧の書き方が、書き出したものと違う".to_owned());
    }
    out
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
        cause: Cause::Finite,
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
        judge(PLAN, slices, exclusions, None)
            .expect("読める")
            .problems
    }

    #[test]
    fn an_excluded_case_that_drifts_is_counted_and_accepted() {
        let summary = judge(PLAN, &outcome(&accepted("b", 1)), &[AT_ONE], None).expect("読める");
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
            covers: |_| false,
            ..AT_ONE
        };
        let nowhere = problems(&outcome(""), &[nowhere]);
        assert!(nowhere[0].contains("当たる場面が無い"), "{nowhere:?}");
    }

    /// `b` だけがずれ、`b` だけを除いたときの記録。
    fn recorded() -> String {
        judge(PLAN, &outcome(&accepted("b", 1)), &[AT_ONE], None)
            .expect("読める")
            .listing
    }

    #[test]
    fn the_recorded_scenes_name_what_was_added_and_removed() {
        let both = [accepted("a", 0), accepted("b", 1)].join(",");
        let wide = Exclusion {
            covers: |_| true,
            ..AT_ONE
        };
        let run = |failures: &str, exclusion: Exclusion, recorded: &str| {
            judge(PLAN, &outcome(failures), &[exclusion], Some(recorded))
                .expect("読める")
                .problems
        };
        assert_eq!(
            run(&accepted("b", 1), AT_ONE, &recorded()),
            Vec::<String>::new()
        );

        let grew = run(&both, wide, &recorded());
        assert_eq!(grew.len(), 2, "{grew:?}");
        assert!(grew[0].contains("1 件から 2 件"), "{grew:?}");
        assert!(
            grew[1].contains(r#"増えた: add{}。 add{} {"n":0}"#),
            "{grew:?}"
        );

        let all = judge(PLAN, &outcome(&both), &[wide], None)
            .expect("読める")
            .listing;
        let shrank = run(&[accepted("b", 1)].join(","), AT_ONE, &all);
        assert_eq!(shrank.len(), 2, "{shrank:?}");
        assert!(shrank[1].contains(r#"減った: add{} {"n":0}"#), "{shrank:?}");

        let retitled = recorded().replace("1 件", "2 件");
        assert_eq!(run(&accepted("b", 1), AT_ONE, &retitled).len(), 1);
        let unknown = recorded() + "\n## OLD: 1 件\nadd{} {}\n";
        assert_eq!(run(&accepted("b", 1), AT_ONE, &unknown).len(), 2);
    }

    /// 除外に無い受理は、数と場面の両方で分かる。
    #[test]
    fn an_unlisted_acceptance_is_counted() {
        let both = [accepted("a", 0), accepted("b", 1)].join(",");
        let summary = judge(PLAN, &outcome(&both), &[AT_ONE], Some(&recorded())).expect("読める");
        assert_eq!(summary.unlisted, 1);
        assert_eq!(summary.problems.len(), 1);
        assert!(summary.problems[0].starts_with("a: unexpected_accept"));
    }

    /// 鍵の順が違っても、同じ場面は同じ名前になる。
    #[test]
    fn a_scene_has_one_name() {
        let one = serde_json::json!({"b": [1, {"d": null, "c": "x"}], "a": 1});
        assert_eq!(sorted(&one), r#"{"a":1,"b":[1,{"c":"x","d":null}]}"#);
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
