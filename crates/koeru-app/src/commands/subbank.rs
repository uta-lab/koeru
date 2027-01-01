//! 枠の型のうち、配布物の旧いコマンドがまだ画面へ運ぶもの。 枠を読む・直す口は GraphQL
//! （`graphql_subbank`）にある。

use serde::{Deserialize, Serialize};

use koeru_model::id::SubbankId;

use super::count;
use crate::error::{FailureAction, FailureClass, FailureOutcome};
use crate::studio::SubbankSummary;

/// 作り方（`RecordingMethod`）。 枠は多音階を名乗らない——音階は枠ごとに1つ。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum RecordingMethod {
    Single,
    Sequential,
    Cvvc,
    MultiPitchSequential,
}

impl From<koeru_core::alias::Method> for RecordingMethod {
    fn from(m: koeru_core::alias::Method) -> Self {
        match m {
            koeru_core::alias::Method::Single => Self::Single,
            koeru_core::alias::Method::Sequential => Self::Sequential,
            koeru_core::alias::Method::Cvvc => Self::Cvvc,
        }
    }
}

/// 音高（`Tone`）。 画面に出すのは `name` で、MIDI 番号は出さない（`REQ-RBX08S`）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
pub struct Tone {
    pub midi: i32,
    pub name: String,
}

impl Tone {
    pub(super) fn of(midi: i32) -> Self {
        Self {
            midi,
            name: koeru_core::tone::name(midi),
        }
    }
}

/// 担当音域（`ToneRange`、`REQ-9TS7B7`）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
pub struct ToneRange {
    pub low: Tone,
    pub high: Tone,
    /// 本人が直した範囲なら true。 false なら floor 割り当ての既定。
    pub edited: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct SubbankProgress {
    /// 採用テイクのある行。
    pub recorded_rows: u32,
    pub rows: u32,
    /// 固定の見積もり（`DEC-7GMPAZ`）。
    pub remaining_seconds: u32,
}

/// サブバンクの枠（`Subbank`）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct Subbank {
    /// `SubbankId`。 wire では文字列で、画面は中身を解釈しない。
    pub id: String,
    /// `null` は声色なし。
    pub voice_color: Option<String>,
    pub method: RecordingMethod,
    /// 作ったときの方式プリセット。 古い project は持たない。
    pub preset: Option<String>,
    pub tone: Tone,
    pub tone_range: ToneRange,
    pub progress: SubbankProgress,
    /// 確定したテイクがあれば true。 方式を変えられない（`REQ-8HS7D5`）。
    pub has_takes: bool,
}

impl Subbank {
    pub(super) fn of(s: &SubbankSummary) -> Self {
        Self {
            id: s.id.to_string(),
            voice_color: s.voice_color.as_ref().map(|c| c.as_str().to_owned()),
            method: s.method.into(),
            preset: s.preset_id.clone(),
            tone: Tone::of(s.tone),
            tone_range: ToneRange {
                low: Tone::of(s.range.low),
                high: Tone::of(s.range.high),
                edited: s.range_edited,
            },
            progress: SubbankProgress {
                recorded_rows: count(s.recorded_rows),
                rows: count(s.rows),
                remaining_seconds: s.remaining_seconds.max(0.0) as u32,
            },
            has_takes: s.takes > 0,
        }
    }
}

/// 読んだ版が古い（`RevisionConflict`）。
///
/// 画面が読んでいた版（`baseRevision`）を運ばないので、`expected` も今の版になる。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
pub struct RevisionConflict {
    pub code: &'static str,
    pub class: FailureClass,
    pub commit: FailureOutcome,
    pub actions: Vec<FailureAction>,
    pub message: String,
    pub expected: String,
    pub actual: String,
}

/// 同じ操作の識別子で、違う要求が来た（`OperationIdReused`）。
///
/// 操作の識別子を運ばないので、この枝は返らない。 SDL の union と同じ枝を持つために置く。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct OperationIdReused {
    pub code: &'static str,
    pub class: FailureClass,
    pub commit: FailureOutcome,
    pub actions: Vec<FailureAction>,
    pub message: String,
    pub operation_id: String,
}

/// 指した枠の識別子を読む。 読めない識別子は、この版に無いものとして扱う。
pub(crate) fn subbank_id(s: &str) -> Option<SubbankId> {
    s.parse().ok().map(SubbankId::new)
}

/// 省くと既定（floor 割り当て）へ戻す（`ToneRangeInput`）。
#[derive(Debug, Clone, Copy, Deserialize, specta::Type)]
pub struct ToneRangeInput {
    /// MIDI。
    pub low: i32,
    /// MIDI。
    pub high: i32,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn summary(id: i32, color: Option<&str>, tone: i32) -> SubbankSummary {
        SubbankSummary {
            id: SubbankId::new(id),
            voice_color: color.and_then(koeru_model::subbank::VoiceColor::parse),
            method: koeru_core::alias::Method::Sequential,
            preset_id: Some("sequential".into()),
            tone,
            range: koeru_model::subbank::ToneRange { low: 0, high: 127 },
            range_edited: false,
            rows: 10,
            recorded_rows: 3,
            remaining_seconds: 12.4,
            takes: 4,
        }
    }

    #[test]
    fn 枠は_sdl_の欄の名前で運ぶ() {
        let json = serde_json::to_value(Subbank::of(&summary(3, Some("強"), 60))).expect("書ける");
        assert_eq!(
            json,
            serde_json::json!({
                "id": "3",
                "voiceColor": "強",
                "method": "SEQUENTIAL",
                "preset": "sequential",
                "tone": { "midi": 60, "name": "C4" },
                "toneRange": {
                    "low": { "midi": 0, "name": "C-1" },
                    "high": { "midi": 127, "name": "G9" },
                    "edited": false,
                },
                "progress": { "recordedRows": 3, "rows": 10, "remainingSeconds": 12 },
                "hasTakes": true,
            })
        );
    }

    #[test]
    fn 読めない識別子はこの版に無い枠として扱う() {
        assert_eq!(subbank_id("12"), Some(SubbankId::new(12)));
        assert_eq!(subbank_id("s12"), None);
    }
}
