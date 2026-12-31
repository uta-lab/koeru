//! 領域をまたいで使う値の型（`shared.graphql`）。 失敗の型は `problem` が持つ。

use async_graphql::{Enum, SimpleObject};
use koeru_model::alias::Method;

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
