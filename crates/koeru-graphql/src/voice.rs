//! 音源の育ち具合（`VoiceSummary`）。 一覧と、開いた project の両方が使う。

use async_graphql::{Enum, SimpleObject};
use koeru_model::image_color;
use koeru_runtime::voice::{CoverageState, HandoffState, VoiceState};

use crate::shared::int;

/// 本人が選べる11色（`DEC-W0WJQA`）。
#[derive(Enum, Clone, Copy, Debug, PartialEq, Eq)]
#[graphql(remote = "image_color::ImageColor")]
pub(crate) enum ImageColor {
    Lime,
    Green,
    Teal,
    Cyan,
    Sky,
    Blue,
    Indigo,
    Violet,
    Purple,
    Plum,
    Pink,
}

#[derive(Enum, Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CompletionState {
    Incomplete,
    AwaitingSettings,
    Complete,
}

#[derive(Enum, Clone, Copy, Debug, PartialEq, Eq)]
#[graphql(name = "HandoffState")]
pub(crate) enum Handoff {
    NotExported,
    Exported,
}

#[derive(SimpleObject, Debug)]
pub(crate) struct CoverageRing {
    covered: i32,
    total: i32,
}

#[derive(SimpleObject, Debug)]
pub(crate) struct VoiceTint {
    hue: f64,
    chroma: f64,
    lightness: f64,
}

#[derive(SimpleObject, Debug)]
pub(crate) struct VoiceSummary {
    covered: i32,
    required: i32,
    completion: CompletionState,
    handoff: Handoff,
    singable_songs: i32,
    songs_in_bank: i32,
    rings: Vec<CoverageRing>,
    color: Option<VoiceTint>,
    image_color: Option<ImageColor>,
}

impl VoiceSummary {
    pub(crate) fn of(v: &VoiceState) -> Self {
        Self {
            covered: int(v.covered),
            required: int(v.required),
            completion: match v.coverage {
                CoverageState::Incomplete => CompletionState::Incomplete,
                CoverageState::AwaitingOto => CompletionState::AwaitingSettings,
                CoverageState::Complete => CompletionState::Complete,
            },
            handoff: match v.handoff {
                HandoffState::NotExported => Handoff::NotExported,
                HandoffState::Exported => Handoff::Exported,
            },
            singable_songs: int(v.singable_songs),
            songs_in_bank: int(v.songs_in_bank),
            rings: v
                .rings
                .iter()
                .map(|&(covered, total)| CoverageRing {
                    covered: int(covered),
                    total: int(total),
                })
                .collect(),
            color: v.color.map(|c| VoiceTint {
                hue: c.hue,
                chroma: c.chroma_t,
                lightness: c.lightness_t,
            }),
            image_color: v.image_color.map(Into::into),
        }
    }
}
