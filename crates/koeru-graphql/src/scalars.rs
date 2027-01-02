//! 識別子と値の scalar。 種類ごとに別の型にする（`DEC-XDD1RZ`）。
//!
//! SDL にあるもののうち、実装した欄が使うものだけを置く。
//!
//! 引数に取る scalar は `is_valid` で形を見る。 `parse` だけで断ると、画面の欠陥なのに、
//! 確定したか分からない内部の誤りとして出る。
//!
//! 実行の前に断れるのは、`is_valid` が見る形、enum の値、入力型の欄の過不足、Int の範囲、
//! 入力型に来たオブジェクトでない値（後の2つは [`crate::inputs`]）。 `Int` を `u32` のような
//! 狭い型で受けた引数の範囲外は、断れずに内部の誤りになる。 負の数がありうるなら `i32` で
//! 受けて、resolver が値で断る。

use async_graphql::{InputValueError, InputValueResult, Scalar, ScalarType, Value, scalar};
use serde::{Deserialize, Serialize};

/// 文字列で運ぶ識別子。 中身は consumer も、この層も解釈しない。
macro_rules! string_scalar {
    ($($name:ident),* $(,)?) => {$(
        #[derive(Debug, Clone, PartialEq, Eq)]
        pub(crate) struct $name(pub(crate) String);

        #[Scalar]
        impl ScalarType for $name {
            fn parse(value: Value) -> InputValueResult<Self> {
                match value {
                    Value::String(text) => Ok(Self(text)),
                    other => Err(InputValueError::expected_type(other)),
                }
            }

            fn is_valid(value: &Value) -> bool {
                matches!(value, Value::String(_))
            }

            fn to_value(&self) -> Value {
                Value::String(self.0.clone())
            }
        }
    )*};
}

string_scalar!(
    ProjectId,
    ProjectLease,
    Revision,
    SongId,
    NoteId,
    MethodPresetId,
    SubbankId,
    CaptureId,
    DistributionId,
    EntryId,
    EditingSessionId,
    ReleaseId,
    ExportPlanId,
    RowId,
    TakeId,
    TargetId,
    DeviceId,
    InputLeaseId,
    PlaybackId,
    JobId,
    EventCursor,
    DiagnosticsId,
);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct DateTime(pub(crate) String);
// 4つ目の引数が `@specifiedBy`。 canonical の URL と違うと契約の試験が落ちる。
scalar!(
    DateTime,
    "DateTime",
    "RFC 3339 の日時。",
    "https://www.rfc-editor.org/rfc/rfc3339"
);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct ByteCount(pub(crate) u64);
scalar!(ByteCount, "ByteCount", "バイト数。");

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct SampleCount(pub(crate) u64);
scalar!(
    SampleCount,
    "SampleCount",
    "マスターのレートで数えた標本の数。"
);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct SamplePosition(pub(crate) i64);
scalar!(
    SamplePosition,
    "SamplePosition",
    "マスターのレートで数えた標本位置。 符号つきの整数で、負もありうる。 原点は欄の説明が言う。\n位置どうしの差にも使う。 JSON の数で運び、2^53 まで正確に届く（`DEC-XDD1RZ`）。\n0 以上の長さと数は `SampleCount` で、位置と混ぜない。"
);

/// 呼び出し側が振る、確定を伴う意図の識別子。
///
/// 読めない値は resolver に渡さず、要求の誤りとして断る。 どの outcome にも
/// 「識別子の形が違う」は無く、送り直しの照合もできない。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct OperationId(pub(crate) koeru_runtime::OperationId);

#[Scalar]
impl ScalarType for OperationId {
    fn parse(value: Value) -> InputValueResult<Self> {
        let Value::String(text) = &value else {
            return Err(InputValueError::expected_type(value));
        };
        koeru_runtime::OperationId::parse(text)
            .map(Self)
            .ok_or_else(|| InputValueError::custom("UUID ではない"))
    }

    fn is_valid(value: &Value) -> bool {
        matches!(value, Value::String(text) if koeru_runtime::OperationId::parse(text).is_some())
    }

    fn to_value(&self) -> Value {
        Value::String(self.0.as_str().to_owned())
    }
}
