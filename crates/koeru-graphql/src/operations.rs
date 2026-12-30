//! 実行を許す operation の一覧（`DEC-NWRM7M`）。
//!
//! 画面は文書を送らず、hash だけを送る。 一覧は画面を組むときに graphql-codegen が作り
//! （`persisted-documents.json`）、アプリに埋め込む。 ここに無い hash は実行しない。

use std::collections::HashMap;

use async_graphql::parser::parse_query;
use async_graphql::parser::types::{
    DocumentOperations, ExecutableDocument, OperationType, Selection, SelectionSet,
    VariableDefinition,
};
use async_graphql::{Name, Variables};

use crate::inputs::Inputs;

/// operation の種類。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Query,
    Mutation,
    Subscription,
}

impl Kind {
    /// 記録に載せる固定の名前。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Query => "query",
            Self::Mutation => "mutation",
            Self::Subscription => "subscription",
        }
    }
}

/// 一覧の1件。 文書は起動時に1回だけ構文解析する。
#[derive(Debug)]
pub(crate) struct Operation {
    pub(crate) name: String,
    pub(crate) kind: Kind,
    variables: Vec<VariableDefinition>,
    pub(crate) document: ExecutableDocument,
}

/// 実行を許す operation の一覧。 hash で引く。
#[derive(Debug)]
pub struct Operations(HashMap<String, Operation>);

/// 一覧を読めなかった理由。 どれもアプリの組み立ての誤りで、実行中には起きない。
#[derive(Debug, thiserror::Error)]
pub enum OperationsError {
    #[error("operation の一覧を JSON として読めない")]
    Json(#[source] serde_json::Error),
    #[error("operation の一覧に、GraphQL として読めない文書がある")]
    Syntax(#[source] async_graphql::parser::Error),
    #[error("operation の一覧に、名前の付いた operation をちょうど1つ持たない文書がある")]
    NotOneNamed,
    #[error("operation の一覧に、意図を2つ以上並べた mutation がある")]
    ManyIntents,
}

impl Operations {
    /// client-preset の `persistedDocuments` の形（hash → 文書）を読む。
    ///
    /// # Errors
    ///
    /// JSON でない、文書が構文の誤り、文書に名前付きの operation がちょうど1つ無い、
    /// mutation に意図が2つ以上ある。
    pub fn from_persisted(json: &str) -> Result<Self, OperationsError> {
        let documents: HashMap<String, String> =
            serde_json::from_str(json).map_err(OperationsError::Json)?;
        documents
            .into_iter()
            .map(|(hash, text)| Ok((hash, Operation::parse(&text)?)))
            .collect::<Result<_, _>>()
            .map(Self)
    }

    pub(crate) fn find(&self, hash: &str) -> Option<&Operation> {
        self.0.get(hash)
    }
}

impl Operation {
    fn parse(text: &str) -> Result<Self, OperationsError> {
        let document = parse_query(text).map_err(OperationsError::Syntax)?;
        let (name, kind, variables) = match &document.operations {
            DocumentOperations::Multiple(named) if named.len() == 1 => {
                let (name, op) = named.iter().next().ok_or(OperationsError::NotOneNamed)?;
                let variables = op
                    .node
                    .variable_definitions
                    .iter()
                    .map(|v| v.node.clone())
                    .collect();
                let root = &op.node.selection_set.node;
                if op.node.ty == OperationType::Mutation
                    && root_fields(&document, root, &mut Vec::new()) > 1
                {
                    return Err(OperationsError::ManyIntents);
                }
                (name.to_string(), op.node.ty, variables)
            }
            DocumentOperations::Multiple(_) | DocumentOperations::Single(_) => {
                return Err(OperationsError::NotOneNamed);
            }
        };
        Ok(Self {
            name,
            kind: match kind {
                OperationType::Query => Kind::Query,
                OperationType::Mutation => Kind::Mutation,
                OperationType::Subscription => Kind::Subscription,
            },
            variables,
            document,
        })
    }

    /// 送られた変数を、省かれたものを補って返す。 実行できない形なら `None`。
    ///
    /// 補う値は、async-graphql が実行のときに使うものと同じ。 補わずに渡すと、省いた変数を
    /// 使う引数の全体が事前の検証から外れ、ほかの変数の誤りまで、確定したか分からない
    /// 内部の誤りとして出る。
    pub(crate) fn variables(&self, sent: serde_json::Value, inputs: &Inputs) -> Option<Variables> {
        let mut variables = Variables::from_json(sent);
        for definition in &self.variables {
            let name = &definition.name.node;
            if !variables.contains_key(name) {
                variables.insert(name.clone(), definition.default_value()?.clone());
            }
            if !inputs.accept(&definition.var_type.node, variables.get(name)?) {
                return None;
            }
        }
        Some(variables)
    }
}

/// root の欄の数。 fragment の中の欄も数える。 `__typename` は何も実行しないので数えない。
///
/// 意図を2つ並べた mutation は、片方が確定したあとにもう片方が「確定していない」と返り、
/// 要求の全体が確定していないように読める。 1つなら、失敗の言う確定の状態がそのまま正しい。
fn root_fields<'a>(
    document: &'a ExecutableDocument,
    set: &'a SelectionSet,
    // 自分を含む fragment で止まらなくならないように。 断るのは実行の前の検証。
    inside: &mut Vec<&'a Name>,
) -> usize {
    set.items
        .iter()
        .map(|item| match &item.node {
            Selection::Field(field) => usize::from(field.node.name.node != "__typename"),
            Selection::InlineFragment(fragment) => {
                root_fields(document, &fragment.node.selection_set.node, inside)
            }
            Selection::FragmentSpread(spread) => {
                let name = &spread.node.fragment_name.node;
                let Some(fragment) = document.fragments.get(name) else {
                    return 0;
                };
                if inside.contains(&name) {
                    return 0;
                }
                inside.push(name);
                let count = root_fields(document, &fragment.node.selection_set.node, inside);
                inside.pop();
                count
            }
        })
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 意図を2つ並べた_mutation_を_fragment_の中に分けても断る() {
        let read =
            |text: &str| Operations::from_persisted(&serde_json::json!({ "h": text }).to_string());
        for text in [
            "mutation M { a: open b: close }",
            "mutation M { open ... on Mutation { close } }",
            "mutation M { open ...F } fragment F on Mutation { ...G } fragment G on Mutation { close }",
            "mutation M { ...F ...F } fragment F on Mutation { open }",
        ] {
            assert!(
                matches!(read(text), Err(OperationsError::ManyIntents)),
                "{text}"
            );
        }
        for text in [
            "mutation M { __typename open { a b } }",
            "mutation M { ...F } fragment F on Mutation { open { a b } }",
            // 自分を含む fragment でも、数え終わる。
            "mutation M { ...F } fragment F on Mutation { open ...F }",
            "query Q { a b }",
        ] {
            assert!(read(text).is_ok(), "{text}");
        }
    }

    #[test]
    fn 名前と種類を文書から読む() {
        let ops = Operations::from_persisted(
            r#"{"h1":"query Q { privacy { usage } }","h2":"subscription S { x }"}"#,
        )
        .expect("読めること");
        let q = ops.find("h1").expect("あること");
        assert_eq!((q.name.as_str(), q.kind), ("Q", Kind::Query));
        assert_eq!(ops.find("h2").expect("あること").kind, Kind::Subscription);
        assert!(ops.find("query Q { privacy { usage } }").is_none());
    }

    #[test]
    fn 名前の無い文書と_2つ入った文書を断る() {
        for text in ["{ privacy { usage } }", "query A { a } query B { b }"] {
            let json = serde_json::json!({ "h": text }).to_string();
            assert!(
                matches!(
                    Operations::from_persisted(&json),
                    Err(OperationsError::NotOneNamed)
                ),
                "{text}"
            );
        }
    }
}
