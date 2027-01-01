//! イメージカラーの綴り。 `VoiceSummary.imageColor` を、`voice_state` が GraphQL へ
//! 移るまで `VoiceStateView` で運ぶ（`DEC-DE1SN0`）。 型の名前は SDL に合わせる。
//! 選ぶ操作は GraphQL の `chooseImageColor`。

use serde::{Deserialize, Serialize};

use koeru_model::image_color::ImageColor as Chosen;

/// 本人が選べる11色（`ImageColor`）。 綴りは SDL の列挙の値。 台帳に残す綴りとは別
/// （小文字の Radix 名。 `koeru_model::image_color::ImageColor::as_str`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ImageColor {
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

impl From<Chosen> for ImageColor {
    fn from(c: Chosen) -> Self {
        match c {
            Chosen::Lime => Self::Lime,
            Chosen::Green => Self::Green,
            Chosen::Teal => Self::Teal,
            Chosen::Cyan => Self::Cyan,
            Chosen::Sky => Self::Sky,
            Chosen::Blue => Self::Blue,
            Chosen::Indigo => Self::Indigo,
            Chosen::Violet => Self::Violet,
            Chosen::Purple => Self::Purple,
            Chosen::Plum => Self::Plum,
            Chosen::Pink => Self::Pink,
        }
    }
}

impl From<ImageColor> for Chosen {
    fn from(c: ImageColor) -> Self {
        match c {
            ImageColor::Lime => Self::Lime,
            ImageColor::Green => Self::Green,
            ImageColor::Teal => Self::Teal,
            ImageColor::Cyan => Self::Cyan,
            ImageColor::Sky => Self::Sky,
            ImageColor::Blue => Self::Blue,
            ImageColor::Indigo => Self::Indigo,
            ImageColor::Violet => Self::Violet,
            ImageColor::Purple => Self::Purple,
            ImageColor::Plum => Self::Plum,
            ImageColor::Pink => Self::Pink,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// SDL の列挙の値（`ImageColor`）を、スキーマの文書から読む。
    fn sdl_values() -> Vec<String> {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../meta/specs/application/schema/project.graphql"
        );
        let text = std::fs::read_to_string(path).expect("SDL を読める");
        let body = text
            .split("enum ImageColor {")
            .nth(1)
            .and_then(|rest| rest.split('}').next())
            .expect("ImageColor の列挙がある");
        body.split_whitespace().map(str::to_owned).collect()
    }

    #[test]
    fn 画面の綴りは_sdl_の列挙と同じ並びで_台帳の色と1対1() {
        let wire: Vec<String> = Chosen::ALL
            .into_iter()
            .map(|c| {
                let json = serde_json::to_value(ImageColor::from(c)).expect("書ける");
                let name = json.as_str().expect("文字列").to_owned();
                assert_eq!(Chosen::from(ImageColor::from(c)), c, "往復する");
                name
            })
            .collect();
        assert_eq!(wire, sdl_values());
        assert_eq!(wire.first().map(String::as_str), Some("LIME"));
        assert_eq!(wire.last().map(String::as_str), Some("PINK"));
    }
}
