//! 一覧にある operation を1つ実行するか、購読する。

use std::fmt;
use std::panic::AssertUnwindSafe;
use std::time::Instant;

use async_graphql::futures_util::stream::{self, BoxStream, Stream, StreamExt as _};
use async_graphql::{ErrorExtensionValues, Request, Response, ServerError};
use koeru_failure::{Class, Failure, Outcome};
use serde::Deserialize;

use crate::context::Reads;
use crate::inputs::Inputs;
use crate::operations::{Kind, Operations};
use crate::problem::Unexpected;
use crate::{Schema, Services, builder};

const PHASE: &str = "graphql.execute";

/// 運び口が受け取る要求。 領域の操作が増えても形は変わらない。
///
/// 購読も、同じ hash と変数で引く（`DEC-RM0QCP`）。
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ExecuteRequest {
    /// 一覧の hash。 文書そのものは受け取らない。
    pub operation: String,
    #[serde(default)]
    pub variables: serde_json::Value,
}

/// 中身を出さない。 変数は音源名や歌詞を持ち、`operation` も画面が送った文字列のまま
/// なので、一覧と突き合わせるまでは hash とは限らない（`DEC-HD1KK2`）。
impl fmt::Debug for ExecuteRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ExecuteRequest").finish_non_exhaustive()
    }
}

/// resolver に届く前に断る理由。 どれも画面とアプリの組み立てがずれているか、画面の欠陥。
#[derive(Debug, thiserror::Error)]
enum RequestError {
    #[error("一覧に無い operation は実行しない")]
    UnknownOperation,
    #[error("購読はこの口では実行できない")]
    Subscription,
    #[error("購読でない operation は購読できない")]
    NotSubscription,
    #[error("変数が契約の形に合わない")]
    Invalid,
}

impl Failure for RequestError {
    fn code(&self) -> &'static str {
        match self {
            Self::UnknownOperation => "graphql.unknown_operation",
            Self::Subscription => "graphql.subscription_not_executable",
            Self::NotSubscription => "graphql.not_a_subscription",
            Self::Invalid => "graphql.invalid_request",
        }
    }

    fn class(&self) -> Class {
        Class::InvalidInput
    }
}

/// resolver が [`Unexpected`] を付けずに返した失敗。 この層の欠陥。
#[derive(Debug, thiserror::Error)]
#[error("内部の誤りが起きた")]
struct Unclassified;

impl Failure for Unclassified {
    fn code(&self) -> &'static str {
        "graphql.internal"
    }

    fn class(&self) -> Class {
        Class::Internal
    }
}

/// resolver が panic した。 この層か、その下の欠陥。
#[derive(Debug, thiserror::Error)]
#[error("操作の途中で内部の誤りが起きた")]
pub struct ExecutionPanicked;

impl Failure for ExecutionPanicked {
    fn code(&self) -> &'static str {
        "graphql.execution_panicked"
    }

    fn class(&self) -> Class {
        Class::Internal
    }
}

/// 契約の実行。 アプリに1つ。
pub struct Executor {
    schema: Schema,
    inputs: Inputs,
    operations: Operations,
}

impl fmt::Debug for Executor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Executor").finish_non_exhaustive()
    }
}

impl Executor {
    #[must_use]
    pub fn new(services: Services, operations: Operations) -> Self {
        let schema = builder().data(services).finish();
        Self {
            inputs: Inputs::of(&schema.sdl()),
            schema,
            operations,
        }
    }

    /// 実行する。 失敗も応答の `errors[]` で返す。
    ///
    /// resolver は SQLite とファイルを同期で読む。 画面や音のスレッドで回さない。
    ///
    /// span に operation の名前を置く。 失敗の記録は code と段しか持たないので、どの操作で
    /// 起きたかはここからしか分からない。
    #[tracing::instrument(
        name = "graphql",
        skip_all,
        fields(operation = tracing::field::Empty, kind = tracing::field::Empty)
    )]
    pub async fn execute(&self, request: ExecuteRequest) -> Response {
        let Some(operation) = self.operations.find(&request.operation) else {
            return refuse(&RequestError::UnknownOperation);
        };
        // 一覧から引いた名前だけを載せる。 画面が送った文字列は載せない。
        tracing::Span::current()
            .record("operation", operation.name.as_str())
            .record("kind", operation.kind.as_str());
        if operation.kind == Kind::Subscription {
            return refuse(&RequestError::Subscription);
        }
        let Some(variables) = operation.variables(request.variables, &self.inputs) else {
            return refuse(&RequestError::Invalid);
        };
        let started = Instant::now();
        let mut inner = Request::new("").variables(variables);
        inner.set_parsed_query(operation.document.clone());
        if operation.kind == Kind::Query {
            inner = inner.data(Reads::default());
        }
        let mut response = self.schema.execute(inner).await;
        for error in &mut response.errors {
            settle(error, operation.kind);
        }
        tracing::debug!(
            operation = operation.name.as_str(),
            kind = operation.kind.as_str(),
            elapsed_ms = started.elapsed().as_millis() as u64,
            "operation を実行した"
        );
        response
    }

    /// 購読する。 断る理由も、1件目の応答の `errors[]` で返す。
    ///
    /// 流れを落とすと観測をやめる。 作業は止まらない（`DEC-RM0QCP`）。 次の応答は引かれた
    /// ときに作るので、呼ぶ側が引かなければ溜まらない。
    pub fn subscribe(&self, request: ExecuteRequest) -> BoxStream<'static, Response> {
        let refused = |e: &RequestError| stream::iter([refuse(e)]).boxed();
        let Some(operation) = self.operations.find(&request.operation) else {
            return refused(&RequestError::UnknownOperation);
        };
        if operation.kind != Kind::Subscription {
            return refused(&RequestError::NotSubscription);
        }
        let Some(variables) = operation.variables(request.variables, &self.inputs) else {
            return refused(&RequestError::Invalid);
        };
        let mut inner = Request::new("").variables(variables);
        inner.set_parsed_query(operation.document.clone());
        tracing::debug!(
            operation = operation.name.as_str(),
            kind = operation.kind.as_str(),
            "operation を購読した"
        );
        contained(self.schema.execute_stream(inner))
    }
}

/// 流れの失敗に code などを付ける。 作っている途中で panic したら、それも1件の失敗にして閉じる。
///
/// そのまま抜けさせると運び口の task ごと消え、画面は終わりを受け取れずに待ち続ける。
fn contained(
    events: impl Stream<Item = Response> + Send + 'static,
) -> BoxStream<'static, Response> {
    // panic のあとは二度と引かない（`catch_unwind` が流れを閉じる）ので、壊れた途中の状態は見えない。
    AssertUnwindSafe(events)
        .catch_unwind()
        .map(|made| {
            let Ok(mut response) = made else {
                return panicked();
            };
            for error in &mut response.errors {
                settle(error, Kind::Subscription);
            }
            response
        })
        .boxed()
}

fn panicked() -> Response {
    let mut error = ServerError::new(ExecutionPanicked.to_string(), None);
    let failure = Unexpected::of(
        &ExecutionPanicked,
        unclassified_outcome(Kind::Subscription),
        PHASE,
    );
    describe(&mut error, &failure);
    Response::from_errors(vec![error])
}

fn refuse(e: &RequestError) -> Response {
    let mut error = ServerError::new(e.to_string(), None);
    describe(&mut error, &Unexpected::of(e, Outcome::NotStarted, PHASE));
    Response::from_errors(vec![error])
}

/// `errors[]` の1件に code などを付け、記録する。
///
/// 文は固定のものに差し替える。 async-graphql の文には、合わなかった値（歌詞やパス）が
/// そのまま入る。
fn settle(error: &mut ServerError, kind: Kind) {
    // 実行に入る前の検証で落ちたものには、欄の位置が無い。
    if error.source.is_none() && error.path.is_empty() {
        let invalid = RequestError::Invalid;
        error.message = invalid.to_string();
        describe(error, &Unexpected::of(&invalid, Outcome::NotStarted, PHASE));
        return;
    }
    let mut failure = error
        .source::<Unexpected>()
        .copied()
        .unwrap_or_else(|| Unexpected::of(&Unclassified, unclassified_outcome(kind), PHASE));
    // Mutation の結果の中の欄は、意図の resolver が返したあとに読む。 確定したあとかも
    // しれないので「確定していない」と言わない。 読めた欄は `data` に残るので、隣に
    // 受領証を取っていれば、確定が `data` から分かることがある。
    if kind == Kind::Mutation && error.path.len() > 1 {
        failure.outcome = Outcome::Unknown;
    }
    error.message = failure.to_string();
    describe(error, &failure);
}

const fn unclassified_outcome(kind: Kind) -> Outcome {
    match kind {
        Kind::Query | Kind::Subscription => Outcome::NotCommitted,
        Kind::Mutation => Outcome::Unknown,
    }
}

fn describe(error: &mut ServerError, failure: &Unexpected) {
    if !failure.recorded {
        koeru_failure::record(failure.code, failure.class, failure.outcome, failure.phase);
    }
    let extensions = error
        .extensions
        .get_or_insert_with(ErrorExtensionValues::default);
    extensions.set("code", failure.code);
    extensions.set("class", failure.class.as_str());
    extensions.set("outcome", failure.outcome.as_str());
    extensions.set("action", failure.action.as_str());
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use async_graphql::PathSegment;

    use super::*;

    /// 結果の中の `path` の欄で起きた失敗に、付く code と確定の状態と文。
    fn settled(kind: Kind, path: &[&str], known: Option<Unexpected>) -> (String, String, String) {
        let mut error = ServerError::new("Data `歌詞` does not exist.", None);
        error.source = known.map(|u| Arc::new(u) as _);
        error.path = path
            .iter()
            .map(|name| PathSegment::Field((*name).to_owned()))
            .collect();
        settle(&mut error, kind);
        let extensions = error.extensions.expect("code などが付くこと");
        let text = |name: &str| match extensions.get(name) {
            Some(async_graphql::Value::String(s)) => s.clone(),
            other => panic!("{name} が文字列でない: {other:?}"),
        };
        (text("code"), text("outcome"), error.message)
    }

    fn not_committed() -> Unexpected {
        Unexpected {
            code: "repertoire.unreadable",
            class: Class::Storage,
            outcome: Outcome::NotCommitted,
            action: Class::Storage.action(),
            phase: "repertoire.read",
            recorded: false,
        }
    }

    #[test]
    fn mutation_の結果の中で読めなかった欄は_確定したか分からないと言う() {
        let nested = ["openProject", "outcome", "project"];
        let (code, outcome, _) = settled(Kind::Mutation, &nested, Some(not_committed()));
        assert_eq!(code, "repertoire.unreadable");
        assert_eq!(outcome, "unknown");

        // 意図の resolver が自分で返した失敗と、読みの失敗は、持ち主の言うとおり。
        for (kind, path) in [
            (Kind::Mutation, &nested[..1]),
            (Kind::Query, &["project", "repertoire"][..]),
        ] {
            let (_, outcome, _) = settled(kind, path, Some(not_committed()));
            assert_eq!(outcome, "not_committed", "{path:?}");
        }
    }

    #[test]
    fn 読みの途中で閉じた音源は_閉じたと言う() {
        let closed = Unexpected::of(
            &koeru_runtime::RuntimeError::LeaseExpired,
            Outcome::NotCommitted,
            "recording.read",
        );
        let (_, _, message) = settled(Kind::Query, &["project", "recording"], Some(closed));
        assert_eq!(
            message,
            koeru_runtime::RuntimeError::LeaseExpired.to_string()
        );
    }

    /// 確定したあとに、結果の中の `project` を読めない意図。
    struct Opened;

    #[async_graphql::Object]
    impl Opened {
        async fn commit(&self) -> &str {
            "COMMITTED"
        }

        async fn project(&self) -> Result<&str, Unexpected> {
            Err(not_committed())
        }
    }

    struct Read;

    #[async_graphql::Object]
    impl Read {
        async fn nothing(&self) -> bool {
            true
        }
    }

    struct Open;

    #[async_graphql::Object]
    impl Open {
        async fn open_project(&self) -> Opened {
            Opened
        }
    }

    #[test]
    fn 結果の中の1つが読めなくても_読めた隣の欄は_data_に残る() {
        let schema = async_graphql::Schema::new(Read, Open, async_graphql::EmptySubscription);
        let mut response = futures_executor::block_on(
            schema.execute("mutation { openProject { commit project } }"),
        );
        for error in &mut response.errors {
            settle(error, Kind::Mutation);
        }
        let response = serde_json::to_value(&response).expect("応答を書けること");
        assert_eq!(
            response["data"],
            serde_json::json!({ "openProject": { "commit": "COMMITTED" } })
        );
        let errors = response["errors"].as_array().expect("errors があること");
        assert_eq!(errors.len(), 1, "{response}");
        assert_eq!(errors[0]["extensions"]["code"], "repertoire.unreadable");
        assert_eq!(errors[0]["extensions"]["outcome"], "unknown");
    }

    #[test]
    fn 流れの途中で_panic_しても_code_付きの失敗を1件流して閉じる() {
        let events = stream::iter([false, true, false]).map(|broken| {
            assert!(!broken, "わざと落とす");
            Response::default()
        });
        let got: Vec<_> = futures_executor::block_on(contained(events).take(4).collect());
        assert_eq!(got.len(), 2, "落ちたところで閉じる");
        assert!(got[0].errors.is_empty());
        let last = serde_json::to_value(&got[1]).expect("応答を書けること");
        assert_eq!(last["data"], serde_json::Value::Null);
        let extensions = &last["errors"][0]["extensions"];
        assert_eq!(extensions["code"], "graphql.execution_panicked", "{last}");
        assert_eq!(extensions["class"], "internal");
        assert_eq!(extensions["outcome"], "not_committed");
    }

    #[test]
    fn 出どころの分からない失敗は_要求の誤りと呼ばず_元の文も出さない() {
        for (kind, outcome) in [(Kind::Mutation, "unknown"), (Kind::Query, "not_committed")] {
            let (code, got, message) = settled(kind, &["privacy"], None);
            assert_eq!(code, "graphql.internal");
            assert_eq!(got, outcome);
            assert_eq!(message, koeru_failure::UNEXPECTED_MESSAGE);
        }
    }
}
