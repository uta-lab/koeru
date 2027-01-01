//! 枠の型と識別子のうち、旧いコマンドがまだ使うもの。 枠を読む・直す口は GraphQL
//! （`graphql_subbank`）にある。

use serde::Serialize;

use koeru_model::id::SubbankId;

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

/// 指した枠の識別子を読む。 読めない識別子は、この版に無いものとして扱う。
pub(crate) fn subbank_id(s: &str) -> Option<SubbankId> {
    s.parse().ok().map(SubbankId::new)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 読めない識別子はこの版に無い枠として扱う() {
        assert_eq!(subbank_id("12"), Some(SubbankId::new(12)));
        assert_eq!(subbank_id("s12"), None);
    }
}
