//! 到達例を固定する（`DEC-PLT-066`）。
//!
//! `testgen-input.v1` の到達例はソルバが見つけたもので、同じ仕様と同じ版でも環境によって
//! 別の列になる。 どれも正しいが、そのまま生成すると、別の OS で作り直したときに差分が出る。
//! そこで、一度見つけた列をファイルに持ち、仕様が同じあいだは同じ列から生成する。
//!
//! 固定した列は手で書き換えられるので、使う前に毎回 [`Oracle`] で確かめる。 確かめられなければ
//! 作り直した列を使う。 コミットした版と食い違うので、比べる側で落ちる。

use std::fmt;
use std::path::PathBuf;
use std::process::Command;

use serde::Deserialize;
use serde_json::{Value, json};

use crate::json::Json;

/// ソルバが列を選ぶ場面。 ほかの種類は仕様に列が書いてあるので、固定しない。
const COVERAGE: &str = "action_coverage";
const REACHABLE: &str = "reachable";

/// 固定した列を確かめる相手。
pub trait Oracle {
    /// 初期状態からたどれたら、最後の状態。 たどれなければ `None`。
    ///
    /// # Errors
    ///
    /// 答えを得られなかった。
    fn replay(&mut self, steps: &[Value]) -> Result<Option<Value>, WitnessError>;

    /// `state` が、到達目標 `property` を満たすか。
    ///
    /// # Errors
    ///
    /// 答えを得られなかった。
    fn satisfies(&mut self, property: &str, state: &Value) -> Result<bool, WitnessError>;
}

/// 到達例を決められなかった。
#[derive(Debug, thiserror::Error)]
pub enum WitnessError {
    #[error("testgen-input を読めない")]
    Input(#[from] serde_json::Error),
    #[error("testgen-input に要る欄が無い")]
    Missing { field: &'static str },
    #[error("fslc とのやりとりに失敗した")]
    Io(#[from] std::io::Error),
    #[error("fslc の答えが JSON ではない")]
    Answer {
        #[source]
        source: serde_json::Error,
        stdout: String,
    },
}

/// 固定した列を使わなかった理由。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Stale {
    Absent,
    Unreadable,
    Source,
    Version,
    Scenarios,
    Length { scenario: String },
    Rejected { scenario: String, step: usize },
    State { scenario: String, step: usize },
    Goal { scenario: String },
}

impl fmt::Display for Stale {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Absent => f.write_str("まだ無い"),
            Self::Unreadable => f.write_str("読めない"),
            Self::Source => f.write_str("仕様が変わった"),
            Self::Version => f.write_str("fslc の版が変わった"),
            Self::Scenarios => f.write_str("場面の名前か種類が変わった"),
            Self::Length { scenario } => write!(f, "{scenario}: 手数が違う"),
            Self::Rejected { scenario, step } => {
                write!(f, "{scenario}: {step} 手目を仕様が受理しない")
            }
            Self::State { scenario, step } => {
                write!(f, "{scenario}: {step} 手目のあとの状態が仕様と違う")
            }
            Self::Goal { scenario } => write!(f, "{scenario}: 目標に届かない"),
        }
    }
}

/// [`settle`] の結果。
#[derive(Debug)]
pub struct Settled {
    /// 到達例を決めたあとの `testgen-input.v1`。
    pub input: String,
    /// 固定するファイルの中身。
    pub witnesses: String,
    /// 作り直した列を使ったときの理由。
    pub stale: Option<Stale>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
struct Pinned {
    spec: String,
    source: Source,
    fslc_version: String,
    witnesses: Vec<Witness>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
struct Source {
    name: String,
    digest: String,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
struct Witness {
    name: String,
    kind: String,
    steps: Vec<Step>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
struct Step {
    action: String,
    params: Json,
    expected: Json,
}

/// 列が届くはずのところ。 作り直した側から取る。
enum Goal {
    Action(String),
    Property(String),
}

/// 作り直した `fresh`（`testgen-input.v1`）の到達例を、固定した列で置き換える。
///
/// 置き換えるのは、`pinned` がいまの仕様と版のもので、すべての列を `oracle` で確かめられた
/// ときだけ。 到達例のほかの欄は、いつも作り直した値になる。
///
/// # Errors
///
/// `fresh` を読めない、`oracle` の答えを得られない。 `pinned` が使えないのは失敗ではなく、
/// [`Settled::stale`] で返す。
pub fn settle(
    fresh: &str,
    pinned: Option<&str>,
    oracle: &mut impl Oracle,
) -> Result<Settled, WitnessError> {
    let mut document: Json = serde_json::from_str(fresh)?;
    let (found, goals) = witnesses_of(&document)?;
    let stale = match pinned.map(serde_json::from_str::<Pinned>) {
        None => Some(Stale::Absent),
        Some(Err(_)) => Some(Stale::Unreadable),
        Some(Ok(pinned)) => {
            let stale = mismatch(&pinned, &found, &goals, oracle)?;
            if stale.is_none() {
                replace(&mut document, &pinned.witnesses)?;
                return Ok(Settled {
                    input: document.to_string(),
                    witnesses: render(&pinned),
                    stale: None,
                });
            }
            stale
        }
    };
    Ok(Settled {
        input: document.to_string(),
        witnesses: render(&found),
        stale,
    })
}

fn mismatch(
    pinned: &Pinned,
    found: &Pinned,
    goals: &[Goal],
    oracle: &mut impl Oracle,
) -> Result<Option<Stale>, WitnessError> {
    if pinned.spec != found.spec || pinned.source != found.source {
        return Ok(Some(Stale::Source));
    }
    if pinned.fslc_version != found.fslc_version {
        return Ok(Some(Stale::Version));
    }
    let named = |p: &Pinned| -> Vec<(String, String)> {
        p.witnesses
            .iter()
            .map(|w| (w.name.clone(), w.kind.clone()))
            .collect()
    };
    if named(pinned) != named(found) {
        return Ok(Some(Stale::Scenarios));
    }
    for ((pinned, found), goal) in pinned.witnesses.iter().zip(&found.witnesses).zip(goals) {
        // 作り直した列は最短なので、手数が違えば遠回りか、途中で切れている。
        if pinned.steps.len() != found.steps.len() {
            return Ok(Some(Stale::Length {
                scenario: pinned.name.clone(),
            }));
        }
        if let Some(stale) = unproven(pinned, goal, oracle)? {
            return Ok(Some(stale));
        }
    }
    Ok(None)
}

/// 列を1手ずつ伸ばしてたどり、途中の状態と目標を確かめる。
fn unproven(
    witness: &Witness,
    goal: &Goal,
    oracle: &mut impl Oracle,
) -> Result<Option<Stale>, WitnessError> {
    let scenario = || witness.name.clone();
    let mut calls = Vec::new();
    let mut last = None;
    for (index, step) in witness.steps.iter().enumerate() {
        calls.push(json!({ "action": step.action, "params": value(&step.params)? }));
        let Some(reached) = oracle.replay(&calls)? else {
            return Ok(Some(Stale::Rejected {
                scenario: scenario(),
                step: index + 1,
            }));
        };
        if reached != value(&step.expected)? {
            return Ok(Some(Stale::State {
                scenario: scenario(),
                step: index + 1,
            }));
        }
        last = Some(reached);
    }
    let reached = match goal {
        Goal::Action(action) => witness.steps.last().is_some_and(|s| s.action == *action),
        Goal::Property(property) => match &last {
            Some(state) => oracle.satisfies(property, state)?,
            // 初期状態で満たす目標。 列が空なので、手で変えられるところが無い。
            None => true,
        },
    };
    Ok((!reached).then(|| Stale::Goal {
        scenario: scenario(),
    }))
}

/// 欄の順によらない値にする。
fn value(json: &Json) -> Result<Value, WitnessError> {
    Ok(serde_json::from_str(&json.to_string())?)
}

fn witnesses_of(document: &Json) -> Result<(Pinned, Vec<Goal>), WitnessError> {
    let source = document.field("source")?;
    let mut pinned = Pinned {
        spec: document.text("spec")?,
        source: Source {
            name: source.text("name")?,
            digest: source.text("digest")?,
        },
        fslc_version: document.text("fslc_version")?,
        witnesses: Vec::new(),
    };
    let mut goals = Vec::new();
    for scenario in document.items("scenarios")? {
        let kind = scenario.text("kind")?;
        goals.push(match kind.as_str() {
            COVERAGE => Goal::Action(scenario.text("action")?),
            REACHABLE => Goal::Property(scenario.text("property")?),
            _ => continue,
        });
        let steps = scenario.items("steps")?;
        let states = scenario.items("expected_states")?;
        if steps.len() != states.len() {
            return Err(WitnessError::Missing {
                field: "expected_states",
            });
        }
        pinned.witnesses.push(Witness {
            name: scenario.text("name")?,
            kind,
            steps: steps
                .iter()
                .zip(states)
                .map(|(step, expected)| {
                    Ok(Step {
                        action: step.text("action")?,
                        params: step.field("params")?.clone(),
                        expected: expected.clone(),
                    })
                })
                .collect::<Result<_, WitnessError>>()?,
        });
    }
    Ok((pinned, goals))
}

fn replace(document: &mut Json, witnesses: &[Witness]) -> Result<(), WitnessError> {
    let Some(Json::Array(scenarios)) = document.member_mut("scenarios") else {
        return Err(WitnessError::Missing { field: "scenarios" });
    };
    for scenario in scenarios {
        let name = scenario.text("name")?;
        let Some(witness) = witnesses.iter().find(|w| w.name == name) else {
            continue;
        };
        let steps = witness.steps.iter().map(|s| {
            Json::Object(vec![
                ("action".to_owned(), Json::String(s.action.clone())),
                ("params".to_owned(), s.params.clone()),
            ])
        });
        let states = witness.steps.iter().map(|s| s.expected.clone());
        for (field, items) in [
            ("steps", steps.collect()),
            ("expected_states", states.collect()),
        ] {
            *scenario
                .member_mut(field)
                .ok_or(WitnessError::Missing { field })? = Json::Array(items);
        }
    }
    Ok(())
}

/// 差分を手ごとに読めるように、1手を1行に置く。
fn render(pinned: &Pinned) -> String {
    let text = |s: &str| Json::String(s.to_owned()).to_string();
    let witnesses: Vec<String> = pinned
        .witnesses
        .iter()
        .map(|w| {
            let steps: Vec<String> = w
                .steps
                .iter()
                .map(|s| {
                    format!(
                        "        {{\"action\": {}, \"params\": {}, \"expected\": {}}}",
                        text(&s.action),
                        s.params,
                        s.expected
                    )
                })
                .collect();
            format!(
                "    {{\n      \"name\": {},\n      \"kind\": {},\n      \"steps\": [\n{}\n      ]\n    }}",
                text(&w.name),
                text(&w.kind),
                steps.join(",\n")
            )
        })
        .collect();
    format!(
        "{{\n  \"about\": \"@generated by fsl-testgen-witness。 直接は編集しない。\",\n  \
           \"spec\": {},\n  \
           \"source\": {{\"name\": {}, \"digest\": {}}},\n  \
           \"fslc_version\": {},\n  \
           \"witnesses\": [\n{}\n  ]\n}}\n",
        text(&pinned.spec),
        text(&pinned.source.name),
        text(&pinned.source.digest),
        text(&pinned.fslc_version),
        witnesses.join(",\n")
    )
}

impl Json {
    fn member(&self, name: &str) -> Option<&Self> {
        match self {
            Self::Object(members) => members.iter().find(|(k, _)| k == name).map(|(_, v)| v),
            _ => None,
        }
    }

    fn member_mut(&mut self, name: &str) -> Option<&mut Self> {
        match self {
            Self::Object(members) => members.iter_mut().find(|(k, _)| k == name).map(|(_, v)| v),
            _ => None,
        }
    }

    fn field(&self, field: &'static str) -> Result<&Self, WitnessError> {
        self.member(field).ok_or(WitnessError::Missing { field })
    }

    fn text(&self, field: &'static str) -> Result<String, WitnessError> {
        match self.member(field) {
            Some(Self::String(s)) => Ok(s.clone()),
            _ => Err(WitnessError::Missing { field }),
        }
    }

    fn items(&self, field: &'static str) -> Result<&[Self], WitnessError> {
        match self.member(field) {
            Some(Self::Array(items)) => Ok(items),
            _ => Err(WitnessError::Missing { field }),
        }
    }
}

/// `fslc` の CLI に聞く。
#[derive(Debug)]
pub struct Fslc {
    pub spec: PathBuf,
    /// 列と状態を渡すファイルを置くところ。
    pub work: PathBuf,
}

impl Fslc {
    fn ask(&self, args: &[&str], file: &str, content: &Value) -> Result<Value, WitnessError> {
        let path = self.work.join(file);
        std::fs::write(&path, content.to_string())?;
        // 断られたときも標準出力に答えが出るので、終了コードは見ない。
        let output = Command::new("fslc")
            .arg(args[0])
            .arg(&self.spec)
            .args(&args[1..])
            .arg(&path)
            .output()?;
        serde_json::from_slice(&output.stdout).map_err(|source| WitnessError::Answer {
            source,
            stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        })
    }
}

impl Oracle for Fslc {
    fn replay(&mut self, steps: &[Value]) -> Result<Option<Value>, WitnessError> {
        let answer = self.ask(&["replay", "--trace"], "trace.json", &json!(steps))?;
        Ok(final_state(&answer, steps.len()))
    }

    fn satisfies(&mut self, property: &str, state: &Value) -> Result<bool, WitnessError> {
        // その状態から0手で届くかを聞く。 1手でも許すと、手前で切れた列が通る。
        let answer = self.ask(
            &[
                "verify",
                "--depth",
                "0",
                "--property",
                property,
                "--from-state",
            ],
            "state.json",
            state,
        )?;
        Ok(holds_at_once(&answer, property))
    }
}

fn final_state(answer: &Value, steps: usize) -> Option<Value> {
    (answer["result"] == "conformant" && answer["steps_checked"] == steps)
        .then(|| answer["final_state"].clone())
}

fn holds_at_once(answer: &Value, property: &str) -> bool {
    answer["result"] == "verified" && answer["reachables"][property]["witnessed_at_step"] == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 0 から始め、1 か 2 を足す。 3 を超える手は断る。
    struct Counter;

    impl Oracle for Counter {
        fn replay(&mut self, steps: &[Value]) -> Result<Option<Value>, WitnessError> {
            let mut n = 0;
            for step in steps {
                n += step["params"]["by"].as_i64().unwrap_or(100);
                if n > 3 {
                    return Ok(None);
                }
            }
            Ok(Some(json!({ "n": n, "even": n % 2 == 0 })))
        }

        fn satisfies(&mut self, property: &str, state: &Value) -> Result<bool, WitnessError> {
            assert_eq!(property, "Three");
            Ok(state["n"] == 3)
        }
    }

    fn scenario(kind: &str, goal: (&str, &str), by: &[i64]) -> Value {
        let mut n = 0;
        let states: Vec<Value> = by
            .iter()
            .map(|b| {
                n += b;
                json!({ "n": n, "even": n % 2 == 0 })
            })
            .collect();
        let steps: Vec<Value> = by
            .iter()
            .map(|b| json!({ "action": "add", "params": { "by": b } }))
            .collect();
        let mut out = json!({
            "name": format!("{kind}_{}", goal.1),
            "kind": kind,
            "steps": steps,
            "expected_states": states,
        });
        out[goal.0] = json!(goal.1);
        out
    }

    fn input(reach: &[i64]) -> Value {
        json!({
            "spec": "Counter",
            "source": { "name": "counter.fsl", "digest": "sha256:0" },
            "fslc_version": "1.0.0",
            "scenarios": [
                scenario(COVERAGE, ("action", "add"), &[1]),
                scenario(REACHABLE, ("property", "Three"), reach),
                scenario("forbidden", ("forbidden", "FB-1"), &[2]),
            ],
        })
    }

    fn run(fresh: &Value, pinned: Option<&str>) -> Settled {
        settle(&fresh.to_string(), pinned, &mut Counter).expect("決まる")
    }

    /// `[1, 2]` を固定した版。
    fn pinned() -> String {
        run(&input(&[1, 2]), None).witnesses
    }

    #[test]
    fn another_witness_found_elsewhere_gives_the_same_files() {
        let here = run(&input(&[1, 2]), Some(&pinned()));
        let there = run(&input(&[2, 1]), Some(&pinned()));
        assert_eq!(here.stale, None);
        assert_eq!(there.stale, None);
        assert_eq!(here.input, there.input);
        assert_eq!(there.witnesses, pinned());
    }

    #[test]
    fn everything_but_the_witnesses_comes_from_the_fresh_input() {
        let mut fresh = input(&[2, 1]);
        fresh["scenarios"][1]["requirement"] = json!({ "id": "R-1" });
        fresh["scenarios"][2]["steps"][0]["params"]["by"] = json!(1);
        let settled = run(&fresh, Some(&pinned()));
        assert_eq!(settled.stale, None);
        let mut expected = fresh;
        expected["scenarios"][1] = scenario(REACHABLE, ("property", "Three"), &[1, 2]);
        expected["scenarios"][1]["requirement"] = json!({ "id": "R-1" });
        assert_eq!(
            serde_json::from_str::<Value>(&settled.input).expect("読める"),
            expected
        );
    }

    #[test]
    fn only_what_the_solver_chose_is_pinned() {
        let pinned: Pinned = serde_json::from_str(&pinned()).expect("読める");
        let kinds: Vec<&str> = pinned.witnesses.iter().map(|w| w.kind.as_str()).collect();
        assert_eq!(kinds, [COVERAGE, REACHABLE]);
    }

    /// 使えない固定ファイルは、作り直した列に入れ替わる。
    fn falls_back(fresh: &Value, pinned: Option<&str>, why: &Stale) {
        let settled = run(fresh, pinned);
        assert_eq!(settled.stale.as_ref(), Some(why));
        assert_eq!(settled.input, run(fresh, None).input);
        assert_eq!(settled.witnesses, run(fresh, None).witnesses);
        assert_ne!(Some(settled.witnesses.as_str()), pinned);
    }

    #[test]
    fn a_changed_specification_or_version_discards_the_pinned_witnesses() {
        let pinned = pinned();
        falls_back(&input(&[2, 1]), None, &Stale::Absent);
        falls_back(&input(&[2, 1]), Some("{"), &Stale::Unreadable);

        let mut fresh = input(&[1, 2]);
        fresh["source"]["digest"] = json!("sha256:1");
        falls_back(&fresh, Some(&pinned), &Stale::Source);

        let mut fresh = input(&[1, 2]);
        fresh["fslc_version"] = json!("1.0.1");
        falls_back(&fresh, Some(&pinned), &Stale::Version);

        let mut fresh = input(&[1, 2]);
        fresh["scenarios"][0]["name"] = json!("cover_other");
        falls_back(&fresh, Some(&pinned), &Stale::Scenarios);
    }

    #[test]
    fn an_edited_witness_is_not_used() {
        let scenario = || "reachable_Three".to_owned();
        let edited = |edit: fn(&mut Value)| {
            let mut pinned: Value = serde_json::from_str(&pinned()).expect("読める");
            edit(&mut pinned["witnesses"][1]["steps"]);
            pinned.to_string()
        };
        let fresh = input(&[2, 1]);
        falls_back(
            &fresh,
            Some(&edited(|s| {
                s.as_array_mut().expect("配列").pop();
            })),
            &Stale::Length {
                scenario: scenario(),
            },
        );
        falls_back(
            &fresh,
            Some(&edited(|s| s[1]["params"]["by"] = json!(3))),
            &Stale::Rejected {
                scenario: scenario(),
                step: 2,
            },
        );
        falls_back(
            &fresh,
            Some(&edited(|s| s[0]["expected"]["n"] = json!(2))),
            &Stale::State {
                scenario: scenario(),
                step: 1,
            },
        );
        // どの手も正しいが、目標には届かない。
        falls_back(
            &fresh,
            Some(&edited(|s| {
                s[1] = json!({
                    "action": "add",
                    "params": { "by": 1 },
                    "expected": { "n": 2, "even": true },
                });
            })),
            &Stale::Goal {
                scenario: scenario(),
            },
        );
    }

    #[test]
    fn a_coverage_witness_must_end_with_its_action() {
        let mut edited: Value = serde_json::from_str(&pinned()).expect("読める");
        edited["witnesses"][0]["steps"][0]["action"] = json!("other");
        falls_back(
            &input(&[1, 2]),
            Some(&edited.to_string()),
            &Stale::Goal {
                scenario: "action_coverage_add".to_owned(),
            },
        );
    }

    #[test]
    fn answers_from_fslc_are_read_strictly() {
        let state = json!({ "n": 1 });
        let replay = |result: &str, checked: usize| json!({ "result": result, "steps_checked": checked, "final_state": state });
        assert_eq!(
            final_state(&replay("conformant", 2), 2),
            Some(state.clone())
        );
        assert_eq!(final_state(&replay("conformant", 1), 2), None);
        assert_eq!(final_state(&replay("nonconformant", 2), 2), None);
        assert_eq!(
            final_state(&json!({ "result": "error", "kind": "internal" }), 0),
            None
        );

        let verify = |result: &str, at: Value| json!({ "result": result, "reachables": { "P": { "witnessed_at_step": at } } });
        assert!(holds_at_once(&verify("verified", json!(0)), "P"));
        assert!(!holds_at_once(&verify("verified", json!(1)), "P"));
        assert!(!holds_at_once(&verify("verified", json!(0)), "Q"));
        assert!(!holds_at_once(&verify("reachable_failed", json!(0)), "P"));
    }
}
