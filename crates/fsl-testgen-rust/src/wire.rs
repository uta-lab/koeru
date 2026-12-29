//! `adapter-wire.v1` の相手方。 `fslc drive` が起動し、1行1つの JSON でやりとりする。
//!
//! 判定はしない。 答えを正しいと言うのは `fslc drive` で、ここは写すだけにする。

use std::collections::BTreeMap;
use std::io::{self, BufRead, Write};

use serde::Deserialize;
use serde_json::{Value, json};

use crate::{Adapter, Object, Outcome, Spec};

const PROTOCOL: &str = "adapter-wire.v1";
const SCHEMA_VERSION: &str = "1.0.0";

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "lowercase", deny_unknown_fields)]
enum Request {
    Hello {
        protocol: String,
        schema_version: String,
        spec: String,
        state: Vec<String>,
        actions: Vec<OfferedAction>,
    },
    Reset {},
    Step {
        action: String,
        params: Object,
    },
    Observe {},
    Bye {},
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct OfferedAction {
    name: String,
    params: Vec<String>,
}

/// `bye` か入力の終わりまで応答する。
///
/// `connect` は `reset` のたびに呼ぶ。 生成した試験と同じく、アダプタを使い回さない。
///
/// `output` に書いてよいのはこの関数だけ。 アダプタが標準出力へ書くと、線が壊れる。
///
/// # Errors
///
/// 入出力に失敗したとき。 アダプタの失敗は線の上の `error` で返す。
pub fn serve<A: Adapter>(
    spec: &Spec,
    mut connect: impl FnMut() -> A,
    input: impl BufRead,
    mut output: impl Write,
) -> io::Result<()> {
    let mut greeted = false;
    let mut adapter: Option<A> = None;
    for line in input.lines() {
        let answer = match serde_json::from_str(&line?) {
            Err(e) => error(format!("要求を読めない: {e}")),
            Ok(Request::Bye {}) => return Ok(()),
            Ok(Request::Hello {
                protocol,
                schema_version,
                spec: name,
                state,
                actions,
            }) => {
                adapter = None;
                let offer = Offer {
                    protocol: &protocol,
                    schema_version: &schema_version,
                    spec: &name,
                    state: &state,
                    actions: &actions,
                };
                let mismatch = offer.mismatch(spec);
                greeted = mismatch.is_none();
                mismatch.map_or_else(
                    || {
                        json!({
                            "type": "hello",
                            "protocol": PROTOCOL,
                            "schema_version": SCHEMA_VERSION,
                        })
                    },
                    error,
                )
            }
            Ok(_) if !greeted => error("hello が済んでいない"),
            Ok(Request::Reset {}) => {
                adapter = None;
                let mut fresh = connect();
                match fresh.reset() {
                    Ok(()) => {
                        adapter = Some(fresh);
                        json!({ "ok": true })
                    }
                    Err(e) => error(e.report()),
                }
            }
            Ok(Request::Step { action, params }) => match &mut adapter {
                None => error("reset が済んでいない"),
                Some(a) => match a.step(&action, &params) {
                    Ok(Outcome::Accepted) => json!({ "ok": true }),
                    Ok(Outcome::Rejected(Some(kind))) => {
                        json!({ "ok": false, "kind": kind.as_str() })
                    }
                    Ok(Outcome::Rejected(None)) => json!({ "ok": false }),
                    Err(e) => error(e.report()),
                },
            },
            Ok(Request::Observe {}) => match &mut adapter {
                None => error("reset が済んでいない"),
                Some(a) => match a.observe() {
                    Ok(state) => json!({ "state": state }),
                    Err(e) => error(e.report()),
                },
            },
        };
        serde_json::to_writer(&mut output, &answer)?;
        output.write_all(b"\n")?;
        output.flush()?;
    }
    Ok(())
}

fn error(message: impl std::fmt::Display) -> Value {
    json!({ "error": { "message": message.to_string() } })
}

struct Offer<'a> {
    protocol: &'a str,
    schema_version: &'a str,
    spec: &'a str,
    state: &'a [String],
    actions: &'a [OfferedAction],
}

impl Offer<'_> {
    /// 生成したときの仕様と違うところ。 欄と action の並びは問わない。
    fn mismatch(&self, spec: &Spec) -> Option<String> {
        if self.protocol != PROTOCOL || self.schema_version != SCHEMA_VERSION {
            return Some(format!(
                "話せるのは {PROTOCOL} {SCHEMA_VERSION} だけ（来たのは {} {}）",
                self.protocol, self.schema_version
            ));
        }
        if self.spec != spec.name {
            return Some(format!("仕様が違う: {} / {}", self.spec, spec.name));
        }
        let sorted = |mut names: Vec<String>| {
            names.sort();
            names
        };
        if sorted(self.state.to_vec()) != sorted(owned(spec.state)) {
            return Some("状態の欄が、生成したときと違う。 生成し直す".to_owned());
        }
        let offered: BTreeMap<&str, Vec<String>> = self
            .actions
            .iter()
            .map(|a| (a.name.as_str(), sorted(a.params.clone())))
            .collect();
        let known: BTreeMap<&str, Vec<String>> = spec
            .actions
            .iter()
            .map(|a| (a.name, sorted(owned(a.params))))
            .collect();
        if offered.len() != self.actions.len() {
            return Some("同じ名前の action が2つある".to_owned());
        }
        (offered != known).then(|| "action か引数が、生成したときと違う。 生成し直す".to_owned())
    }
}

fn owned(names: &[&str]) -> Vec<String> {
    names.iter().map(|&n| n.to_owned()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Action, AdapterError, Rejection, Unwired};

    const SPEC: Spec = Spec {
        name: "Counter",
        state: &["n"],
        actions: &[Action {
            name: "add",
            params: &[],
        }],
    };
    const HELLO: &str = r#"{"type":"hello","protocol":"adapter-wire.v1","schema_version":"1.0.0","spec":"Counter","state":["n"],"actions":[{"name":"add","params":[]}]}"#;
    const HELLO_REPLY: &str =
        r#"{"protocol":"adapter-wire.v1","schema_version":"1.0.0","type":"hello"}"#;

    #[derive(Default)]
    struct Counter(u64);

    impl Adapter for Counter {
        fn reset(&mut self) -> Result<(), AdapterError> {
            self.0 = 0;
            Ok(())
        }
        fn step(&mut self, _action: &str, _params: &Object) -> Result<Outcome, AdapterError> {
            if self.0 == 1 {
                return Ok(Outcome::Rejected(Some(Rejection::RequiresFailed)));
            }
            self.0 += 1;
            Ok(Outcome::Accepted)
        }
        fn observe(&mut self) -> Result<Object, AdapterError> {
            Ok(Object::from_iter([("n".to_owned(), json!(self.0))]))
        }
    }

    fn talk<A: Adapter>(connect: impl FnMut() -> A, requests: &[&str]) -> Vec<String> {
        let mut out = Vec::new();
        serve(&SPEC, connect, requests.join("\n").as_bytes(), &mut out).expect("書ける");
        String::from_utf8(out)
            .expect("UTF-8")
            .lines()
            .map(str::to_owned)
            .collect()
    }

    #[test]
    fn a_session_follows_the_wire() {
        let replies = talk(
            Counter::default,
            &[
                HELLO,
                r#"{"type":"observe"}"#,
                r#"{"type":"reset"}"#,
                r#"{"type":"step","action":"add","params":{}}"#,
                r#"{"type":"step","action":"add","params":{}}"#,
                r#"{"type":"observe"}"#,
                r#"{"type":"reset"}"#,
                r#"{"type":"observe"}"#,
                r#"{"type":"bye"}"#,
                r#"{"type":"observe"}"#,
            ],
        );
        assert_eq!(
            replies,
            [
                HELLO_REPLY,
                r#"{"error":{"message":"reset が済んでいない"}}"#,
                r#"{"ok":true}"#,
                r#"{"ok":true}"#,
                r#"{"kind":"requires_failed","ok":false}"#,
                r#"{"state":{"n":1}}"#,
                r#"{"ok":true}"#,
                r#"{"state":{"n":0}}"#,
            ]
        );
    }

    /// 仕様が変わったのに古い生成物でつなぐのを、最初の1行で断る。
    #[test]
    fn a_session_for_another_spec_is_refused() {
        for (from, to) in [
            ("Counter", "Other"),
            (r#"["n"]"#, r#"["n","m"]"#),
            (r#""params":[]"#, r#""params":["by"]"#),
            ("1.0.0", "1.1.0"),
            (
                r#"[{"name":"add","params":[]}]"#,
                r#"[{"name":"add","params":[]},{"name":"add","params":[]}]"#,
            ),
        ] {
            let replies = talk(
                Counter::default,
                &[&HELLO.replacen(from, to, 1), r#"{"type":"reset"}"#],
            );
            assert!(
                replies.iter().all(|r| r.starts_with(r#"{"error""#)),
                "{to}: {replies:?}"
            );
        }
    }

    #[test]
    fn an_unwired_adapter_never_starts_a_case() {
        let replies = talk(
            || Unwired,
            &[HELLO, r#"{"type":"reset"}"#, r#"{"type":"observe"}"#],
        );
        assert_eq!(replies[0], HELLO_REPLY);
        assert!(replies[1].contains("adapter not wired"), "{replies:?}");
        assert!(replies[2].starts_with(r#"{"error""#), "{replies:?}");
    }
}
