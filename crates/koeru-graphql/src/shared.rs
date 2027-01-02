//! 領域をまたいで使う値の型（`shared.graphql`）。 失敗の型は `problem` が持つ。

use std::ops::Range;
use std::time::Duration;

use async_graphql::{
    Enum, InputObject, InputValueError, InputValueResult, Scalar, ScalarType, SimpleObject, Value,
};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use koeru_failure::{Class, Outcome};
use koeru_model::alias::Method;
use koeru_runtime::distribution::export;
use koeru_runtime::feed::Cursor;

use crate::problem::{Stated, Unexpected};
use crate::scalars::EventCursor;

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

/// 見積もりの秒。 端数は切り捨てる。
pub(crate) fn whole_seconds(seconds: f64) -> i32 {
    Duration::try_from_secs_f64(seconds).map_or(0, |d| int(d.as_secs()))
}

/// 上と下の組。
#[derive(SimpleObject, Debug, Clone, Copy)]
pub(crate) struct EnvelopeStep {
    pub(crate) low: f64,
    pub(crate) high: f64,
}

/// 観測の続きが欠けた。 流れは `resume_after` の続きへ進む。
#[derive(SimpleObject, Debug)]
pub(crate) struct EventGap {
    resume_after: EventCursor,
}

impl From<Cursor> for EventGap {
    fn from(c: Cursor) -> Self {
        Self {
            resume_after: c.into(),
        }
    }
}

impl From<Cursor> for EventCursor {
    fn from(c: Cursor) -> Self {
        Self(c.to_string())
    }
}

/// 一覧の窓の上限（`ContractLimits.maxWindow`）。
pub(crate) const MAX_WINDOW: usize = 1000;

#[derive(InputObject, Debug, Clone, Copy)]
pub(crate) struct WindowInput {
    offset: i32,
    limit: i32,
}

impl WindowInput {
    /// `total` 件の一覧の中の範囲。 終わりを越えたぶんは切る。
    ///
    /// # Errors
    ///
    /// 負の値か、[`MAX_WINDOW`] を超えた `limit`。 画面の欠陥なので `errors[]` に出す。
    pub(crate) fn range(self, total: usize) -> Result<Range<usize>, Unexpected> {
        let refused = || {
            Unexpected::of(
                &Stated {
                    code: "graphql.invalid_window",
                    class: Class::InvalidInput,
                    message: "一覧の窓が契約の範囲に無い",
                },
                Outcome::NotCommitted,
                "graphql.window",
            )
        };
        let offset = usize::try_from(self.offset).map_err(|_| refused())?;
        let limit = usize::try_from(self.limit).map_err(|_| refused())?;
        if limit > MAX_WINDOW {
            return Err(refused());
        }
        let start = offset.min(total);
        Ok(start..(start + limit).min(total))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `as i32` で書くと、溢れた件数が 0 や負になる。 画面には「あと0件」と出て、全部
    /// 録れたのと見分けが付かない。
    #[test]
    fn 件数は溢れても巻き戻らない() {
        assert_eq!(int(0_usize), 0);
        assert_eq!(int(1234_usize), 1234);
        assert_eq!(int(i32::MAX as u32 + 1), i32::MAX);
        assert_eq!(int(usize::MAX), i32::MAX);
        assert_eq!(int(u64::MAX), i32::MAX);
    }
}
