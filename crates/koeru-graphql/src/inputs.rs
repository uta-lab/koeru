//! async-graphql の事前の検証が通してしまう変数を、実行の前に断る。
//!
//! 7.2.1 の検証は、Int を 64 ビットの整数として見て、入力型にオブジェクトでない値が来ても
//! 何も言わない。 どちらも resolver が引数を読むときに初めて落ち、画面の欠陥なのに、
//! 確定したか分からない内部の誤りとして出る。
//!
//! 見るのは変数だけ。 文書に直に書いた値は、`tests/contract/` が検証する。

use std::collections::HashMap;

use async_graphql::parser::parse_schema;
use async_graphql::parser::types::{BaseType, Type, TypeKind, TypeSystemDefinition};
use async_graphql::{Name, Value};

/// 入力型の欄の型。 入力型の名前で引く。
#[derive(Debug)]
pub(crate) struct Inputs(HashMap<Name, HashMap<Name, Type>>);

impl Inputs {
    /// SDL から、入力型だけを読む。
    ///
    /// # Panics
    ///
    /// SDL として読めない。 渡すのは実行時の schema が自分で書き出したものだけ。
    pub(crate) fn of(sdl: &str) -> Self {
        let document = parse_schema(sdl).expect("書き出した SDL を読めること");
        let inputs = document
            .definitions
            .into_iter()
            .filter_map(|definition| {
                let TypeSystemDefinition::Type(ty) = definition else {
                    return None;
                };
                let TypeKind::InputObject(input) = ty.node.kind else {
                    return None;
                };
                let fields = input
                    .fields
                    .into_iter()
                    .map(|field| (field.node.name.node, field.node.ty.node))
                    .collect();
                Some((ty.node.name.node, fields))
            })
            .collect();
        Self(inputs)
    }

    /// `value` を `ty` として resolver が読めるか。 null と、ほかの型の形と、知らない欄は、
    /// async-graphql の検証に任せる。
    pub(crate) fn accept(&self, ty: &Type, value: &Value) -> bool {
        match (&ty.base, value) {
            (_, Value::Null) => true,
            (BaseType::List(item), Value::List(values)) => {
                values.iter().all(|value| self.accept(item, value))
            }
            // 1つの値は、1件の配列として読まれる。
            (BaseType::List(item), value) => self.accept(item, value),
            (BaseType::Named(name), value) if name.as_str() == "Int" => matches!(
                value,
                Value::Number(n) if n.as_i64().is_some_and(|n| i32::try_from(n).is_ok())
            ),
            (BaseType::Named(name), value) => self.0.get(name).is_none_or(|fields| match value {
                Value::Object(values) => values
                    .iter()
                    .all(|(name, value)| fields.get(name).is_none_or(|ty| self.accept(ty, value))),
                _ => false,
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    const SDL: &str = "
        type Query { window(input: Window!): Int }
        input Window { width: Int! parts: [Part!] }
        input Part { at: Int note: String }
    ";

    #[test]
    fn 範囲の外の_int_と_オブジェクトでない入力型を断る() {
        let inputs = Inputs::of(SDL);
        let accept = |ty: &str, value: serde_json::Value| {
            inputs.accept(
                &Type::new(ty).expect("型の書き方であること"),
                &Value::from_json(value).expect("値にできること"),
            )
        };
        for (ty, value) in [
            ("Int!", json!(i32::MAX)),
            ("Int", json!(null)),
            ("[Int!]!", json!([1, 2])),
            ("[Int!]", json!(1)),
            (
                "Window!",
                json!({ "width": 1, "parts": [{ "at": i32::MIN, "note": "a" }] }),
            ),
            // 知らない欄と、ほかの型の形は、ここでは言わない。
            ("Window!", json!({ "width": 1, "unknown": 1 })),
            ("String", json!(1)),
        ] {
            assert!(accept(ty, value.clone()), "{ty}: {value}");
        }
        for (ty, value) in [
            ("Int!", json!(i64::from(i32::MAX) + 1)),
            ("Int!", json!(1.5)),
            ("[Int!]!", json!([1, i64::MIN])),
            ("Window!", json!("a")),
            ("Window", json!([{ "width": 1 }])),
            ("Window!", json!({ "width": i64::MAX })),
            ("Window!", json!({ "width": 1, "parts": ["a"] })),
            (
                "Window!",
                json!({ "width": 1, "parts": [{ "at": i64::MAX }] }),
            ),
        ] {
            assert!(!accept(ty, value.clone()), "{ty}: {value}");
        }
    }
}
