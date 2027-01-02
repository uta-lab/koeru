//! 録る対象（`recording.graphql` の `RecordingTarget`、`DEC-TCD2G5`）。

use async_graphql::{Enum, SimpleObject, Union};
use koeru_model::target::{Context, Target, TargetKey};

use crate::scalars::TargetId;
use crate::shared::Tone;

#[derive(SimpleObject, Debug, Clone)]
pub(crate) struct RecordingTarget {
    id: TargetId,
    tone: Tone,
    shape: TargetShape,
    rendered_alias: String,
}

impl RecordingTarget {
    pub(crate) fn of(key: TargetKey, alias: &str) -> Self {
        Self {
            id: TargetId(id_of(&key)),
            tone: Tone::of(key.tone),
            shape: TargetShape::of(&key.target),
            rendered_alias: alias.to_owned(),
        }
    }
}

/// 識別子は構造の鍵だけから作る。 綴りを混ぜると、改名で変わる。
fn id_of(key: &TargetKey) -> String {
    format!("{}:{}", key.tone, shape_of(&key.target))
}

/// 音高を除いた鍵。 テイクが決まっていれば音高は決まるので、原音設定の識別子はこれを使う。
pub(crate) fn shape_of(target: &Target) -> String {
    match *target {
        Target::Cv { kana, context } => match context {
            Context::Isolated => format!("cv:{kana}"),
            Context::Head => format!("cv:-:{kana}"),
            Context::After(vowel) => format!("cv:{vowel}:{kana}"),
        },
        Target::Vc { vowel, consonant } => format!("vc:{vowel}:{consonant}"),
        Target::Ending { vowel } => format!("end:{vowel}"),
    }
}

#[derive(Union, Debug, Clone)]
enum TargetShape {
    Cv(CvTarget),
    Transition(TransitionTarget),
    Ending(EndingTarget),
}

impl TargetShape {
    fn of(target: &Target) -> Self {
        match *target {
            Target::Cv { kana, context } => {
                let (position, preceding_vowel) = match context {
                    Context::Isolated => (CvPosition::Isolated, None),
                    Context::Head => (CvPosition::PhraseHead, None),
                    Context::After(vowel) => (CvPosition::AfterVowel, Some(vowel.to_owned())),
                };
                Self::Cv(CvTarget {
                    kana: kana.to_owned(),
                    position,
                    preceding_vowel,
                })
            }
            Target::Vc { vowel, consonant } => Self::Transition(TransitionTarget {
                vowel: vowel.to_owned(),
                consonant: consonant.to_owned(),
            }),
            Target::Ending { vowel } => Self::Ending(EndingTarget {
                vowel: vowel.to_owned(),
            }),
        }
    }
}

#[derive(Enum, Clone, Copy, Debug, PartialEq, Eq)]
enum CvPosition {
    Isolated,
    PhraseHead,
    AfterVowel,
}

#[derive(SimpleObject, Debug, Clone)]
struct CvTarget {
    kana: String,
    position: CvPosition,
    preceding_vowel: Option<String>,
}

#[derive(SimpleObject, Debug, Clone)]
struct TransitionTarget {
    vowel: String,
    consonant: String,
}

#[derive(SimpleObject, Debug, Clone)]
struct EndingTarget {
    vowel: String,
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use koeru_model::alias::Method;
    use koeru_model::inventory::{UnitSet, units};
    use koeru_model::target::of_row;

    use super::*;

    /// 違う対象が同じ識別子になると、画面の一覧から黙って消える。
    #[test]
    fn 識別子は対象ごとに違う() {
        let units = units(UnitSet::Core);
        let mut keys = BTreeSet::new();
        for method in [Method::Single, Method::Sequential, Method::Cvvc] {
            for first in &units {
                for second in &units {
                    let row = of_row(method, &[first.clone(), second.clone()]);
                    keys.extend(
                        row.into_iter()
                            .map(|(target, _)| TargetKey { tone: 60, target }),
                    );
                }
            }
        }
        keys.extend(
            keys.clone()
                .into_iter()
                .map(|k| TargetKey { tone: 57, ..k }),
        );
        let ids: BTreeSet<_> = keys.iter().map(id_of).collect();
        assert_eq!(ids.len(), keys.len());
    }
}
