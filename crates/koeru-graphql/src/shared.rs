//! 領域をまたいで使う値の型（`shared.graphql`）。

use async_graphql::SimpleObject;
use async_graphql::{InputObject, InputValueError, InputValueResult, Scalar, ScalarType, Value};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;

/// 音高（`REQ-RBX08S`）。 画面に出すのは `name`。
#[derive(SimpleObject, Debug, Clone)]
pub(crate) struct Tone {
    pub(crate) midi: i32,
    pub(crate) name: String,
}

impl Tone {
    pub(crate) fn of(midi: i32) -> Self {
        Self {
            midi,
            name: koeru_model::tone::name(midi),
        }
    }
}

/// ファイルの中身。 base64 で運ぶ。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Base64Bytes(pub(crate) Vec<u8>);

#[Scalar]
impl ScalarType for Base64Bytes {
    fn parse(value: Value) -> InputValueResult<Self> {
        let Value::String(text) = &value else {
            return Err(InputValueError::expected_type(value));
        };
        STANDARD
            .decode(text)
            .map(Self)
            .map_err(|_| InputValueError::custom("base64 ではない"))
    }

    fn is_valid(value: &Value) -> bool {
        matches!(value, Value::String(text) if STANDARD.decode(text).is_ok())
    }

    fn to_value(&self) -> Value {
        Value::String(STANDARD.encode(&self.0))
    }
}

/// consumer が選んだファイル。
#[derive(InputObject, Debug)]
pub(crate) struct FileInput {
    pub(crate) name: String,
    pub(crate) content: Base64Bytes,
}

/// GraphQL の `Int` は 32 bit。 超える数は頭打ちにする。
pub(crate) fn int<T: TryInto<i32>>(n: T) -> i32 {
    n.try_into().unwrap_or(i32::MAX)
}
