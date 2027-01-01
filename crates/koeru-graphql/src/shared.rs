//! 領域をまたいで使う値の型（`shared.graphql`）。 失敗の型は `problem` が持つ。

use async_graphql::{
    Enum, InputObject, InputValueError, InputValueResult, Scalar, ScalarType, SimpleObject, Value,
};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use koeru_model::alias::Method;
use koeru_runtime::distribution::export;

/// 音高（`REQ-RBX08S`）。 画面に出すのは `name` で、MIDI 番号は出さない。
#[derive(SimpleObject, Debug, Clone)]
pub(crate) struct Tone {
    midi: i32,
    name: String,
}

impl Tone {
    pub(crate) fn of(midi: i32) -> Self {
        Self {
            midi,
            name: koeru_model::tone::name(midi),
        }
    }
}

/// 作り方（`RecordingMethod`）。
#[derive(Enum, Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RecordingMethod {
    Single,
    Sequential,
    Cvvc,
    MultiPitchSequential,
}

impl From<Method> for RecordingMethod {
    fn from(m: Method) -> Self {
        match m {
            Method::Single => Self::Single,
            Method::Sequential => Self::Sequential,
            Method::Cvvc => Self::Cvvc,
        }
    }
}

impl From<export::Method> for RecordingMethod {
    fn from(m: export::Method) -> Self {
        match m {
            export::Method::Single => Self::Single,
            export::Method::Sequential => Self::Sequential,
            export::Method::Cvvc => Self::Cvvc,
            export::Method::MultiPitchSequential => Self::MultiPitchSequential,
        }
    }
}

impl From<RecordingMethod> for export::Method {
    fn from(m: RecordingMethod) -> Self {
        match m {
            RecordingMethod::Single => Self::Single,
            RecordingMethod::Sequential => Self::Sequential,
            RecordingMethod::Cvvc => Self::Cvvc,
            RecordingMethod::MultiPitchSequential => Self::MultiPitchSequential,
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
