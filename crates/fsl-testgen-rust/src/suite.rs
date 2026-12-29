//! 生成した試験の実行。 生成物はデータだけを持ち、判定はここにある。

use serde_json::Value;

use crate::{Adapter, Object, Outcome};

/// 1つの場面。 状態と引数は JSON の文字列で持つ。
#[derive(Debug, Clone, Copy)]
pub struct Scenario {
    pub name: &'static str,
    pub initial: &'static str,
    pub steps: &'static [Step],
    pub forbidden: Option<Forbidden>,
}

/// 受理されるはずの1手と、そのあとの状態。
#[derive(Debug, Clone, Copy)]
pub struct Step {
    pub action: &'static str,
    pub params: &'static str,
    pub expected: &'static str,
}

/// 最後に拒まれるはずの1手。
#[derive(Debug, Clone, Copy)]
pub struct Forbidden {
    pub action: &'static str,
    pub params: &'static str,
    pub rejected_by: Option<&'static str>,
}

/// 場面を走らせ、ずれたところで落とす。
///
/// # Panics
///
/// 実装が仕様からずれたとき、アダプタが答えを出せないとき。
pub fn run(mut adapter: impl Adapter, scenario: &Scenario) {
    if let Err(message) = check(&mut adapter, scenario) {
        panic!("{}: {message}", scenario.name);
    }
}

/// 場面を走らせ、最初のずれを文で返す。
///
/// # Errors
///
/// [`run`] が落ちる条件と同じ。
pub fn check(adapter: &mut impl Adapter, scenario: &Scenario) -> Result<(), String> {
    adapter
        .reset()
        .map_err(|e| format!("reset に失敗した: {}", e.report()))?;
    let mut current = object(scenario.initial)?;
    expect_state(adapter, &current, "初期状態")?;

    for (index, step) in scenario.steps.iter().enumerate() {
        let at = format!("{} 手目 {}{}", index + 1, step.action, step.params);
        match adapter
            .step(step.action, &object(step.params)?)
            .map_err(|e| format!("{at}: {}", e.report()))?
        {
            Outcome::Accepted => {}
            Outcome::Rejected(kind) => {
                return Err(format!(
                    "{at}: 仕様は受理するが、実装が断った（{}）",
                    kind.map_or("種類なし", crate::Rejection::as_str)
                ));
            }
        }
        current = object(step.expected)?;
        expect_state(adapter, &current, &at)?;
    }

    let Some(forbidden) = scenario.forbidden else {
        return Ok(());
    };
    let at = format!("禁止の手 {}{}", forbidden.action, forbidden.params);
    match adapter
        .step(forbidden.action, &object(forbidden.params)?)
        .map_err(|e| format!("{at}: {}", e.report()))?
    {
        Outcome::Accepted => return Err(format!("{at}: 仕様は拒むが、実装が受理した")),
        Outcome::Rejected(kind) => {
            let kind = kind.map(crate::Rejection::as_str);
            if forbidden.rejected_by.is_some() && kind != forbidden.rejected_by {
                return Err(format!(
                    "{at}: 断った理由が違う。 仕様は {:?}、実装は {kind:?}",
                    forbidden.rejected_by
                ));
            }
        }
    }
    expect_state(adapter, &current, &format!("{at}（断ったあと）"))
}

fn object(text: &str) -> Result<Object, String> {
    serde_json::from_str(text).map_err(|e| format!("生成物の JSON を読めない: {e}: {text}"))
}

/// 観測が期待と一致するか。 欄の過不足も不一致に数える。
fn expect_state(adapter: &mut impl Adapter, expected: &Object, at: &str) -> Result<(), String> {
    let actual = adapter
        .observe()
        .map_err(|e| format!("{at}: observe に失敗した: {}", e.report()))?;
    if &actual == expected {
        return Ok(());
    }
    let show = |v: Option<&Value>| v.map_or_else(|| "（欄が無い）".to_owned(), Value::to_string);
    let mut fields: Vec<&String> = expected.keys().chain(actual.keys()).collect();
    fields.sort();
    fields.dedup();
    let differences: Vec<String> = fields
        .into_iter()
        .filter(|f| expected.get(*f) != actual.get(*f))
        .map(|f| {
            format!(
                "{f}: 仕様 {} / 実装 {}",
                show(expected.get(f)),
                show(actual.get(f))
            )
        })
        .collect();
    Err(format!("{at}: 状態が違う。 {}", differences.join("、")))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::{AdapterError, Rejection, Unwired};

    /// 上限 1 の数え上げ。 `broken` を立てると、その1か所だけが仕様からずれる。
    #[derive(Default)]
    struct Counter {
        n: u64,
        broken: &'static str,
    }

    impl Adapter for Counter {
        fn reset(&mut self) -> Result<(), AdapterError> {
            self.n = 0;
            Ok(())
        }

        fn step(&mut self, _action: &str, _params: &Object) -> Result<Outcome, AdapterError> {
            if self.n >= 1 && self.broken != "no_guard" {
                if self.broken == "dirty_rejection" {
                    self.n += 1;
                }
                return Ok(Outcome::Rejected(match self.broken {
                    "other_kind" => Some(Rejection::Invariant),
                    "no_kind" => None,
                    _ => Some(Rejection::RequiresFailed),
                }));
            }
            if self.broken == "always_reject" {
                return Ok(Outcome::Rejected(Some(Rejection::RequiresFailed)));
            }
            self.n += 1;
            Ok(Outcome::Accepted)
        }

        fn observe(&mut self) -> Result<Object, AdapterError> {
            let mut state = Object::new();
            state.insert("n".into(), json!(self.n));
            if self.broken == "extra_field" {
                state.insert("m".into(), json!(0));
            }
            Ok(state)
        }
    }

    const SCENARIO: Scenario = Scenario {
        name: "上限を超えない",
        initial: r#"{"n":0}"#,
        steps: &[Step {
            action: "add",
            params: "{}",
            expected: r#"{"n":1}"#,
        }],
        forbidden: Some(Forbidden {
            action: "add",
            params: "{}",
            rejected_by: Some("requires_failed"),
        }),
    };

    const EMPTY: Scenario = Scenario {
        name: "手の無い場面",
        initial: "{}",
        steps: &[],
        forbidden: None,
    };

    #[test]
    fn a_conforming_implementation_passes() {
        assert_eq!(check(&mut Counter::default(), &SCENARIO), Ok(()));
    }

    #[test]
    fn every_kind_of_drift_is_reported() {
        for (broken, expected) in [
            ("no_guard", "実装が受理した"),
            ("always_reject", "実装が断った"),
            ("other_kind", "断った理由が違う"),
            ("no_kind", "断った理由が違う"),
            ("dirty_rejection", "断ったあと"),
            ("extra_field", "m: 仕様 （欄が無い） / 実装 0"),
        ] {
            let message = check(&mut Counter { n: 0, broken }, &SCENARIO)
                .expect_err("ずれを見逃した")
                .clone();
            assert!(message.contains(expected), "{broken}: {message}");
        }
    }

    /// 手が無く、初期状態も空の場面が、つながないまま通らない。
    #[test]
    fn an_unwired_suite_fails_even_without_steps() {
        for scenario in [SCENARIO, EMPTY] {
            let message = check(&mut Unwired, &scenario).expect_err("つながないまま通った");
            assert!(message.contains("adapter not wired"), "{message}");
        }
    }
}
