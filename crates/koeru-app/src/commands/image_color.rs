//! イメージカラーの口。 SDL の `VoiceSummary.imageColor` と `Mutation.chooseImageColor` を、
//! GraphQL へ移すまで tauri-specta で運ぶ（`DEC-PLT-063`、`DEC-PLT-065`）。
//!
//! 型と欄の名前は SDL（`specs/application/schema/project.graphql`）に合わせる。 入力の
//! `lease` と `operationId` は運ばない。 貸与と操作の照合はまだこの経路に無く、照合しない値を
//! 受け取ると、照合したように見える。 落とした欄は `specs/application/README.md` の移行の表が挙げる。
//!
//! 読みの口は無い。 `imageColor` は `VoiceStateView` が運ぶ（`voice_state` と `list_projects`）。
//!
//! **`open_project` を呼ばない**（`TR-REC-30`）。 開いている収録セッションは続く。

use serde::{Deserialize, Serialize};
use tauri::State;

use koeru_model::image_color::ImageColor as Chosen;

use super::problem::Problem;
use super::subbank::{Escalated, OperationIdReused, escalate};
use super::{AppState, lock};
use crate::error::Result;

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

/// [`choose_image_color`] の入力（`ChooseImageColorInput`）。
#[derive(Debug, Clone, Deserialize, specta::Type)]
pub struct ChooseImageColorInput {
    /// 選ぶ色。 `null` で、選んでいない状態（声から作る色）へ戻す。
    pub color: Option<ImageColor>,
}

/// [`choose_image_color`] の応答（`ChooseImageColorPayload`）。 `operationId` を取らないので受領証は無い。
#[derive(Debug, Clone, Serialize, specta::Type)]
pub struct ChooseImageColorPayload {
    pub outcome: ChooseImageColorOutcome,
}

/// `ChooseImageColorOutcome` の union。 枝の名前は `__typename` に載る。
///
/// `OperationIdReused` は、操作の識別子を運ばないので返らない。 SDL の union と同じ枝を
/// 持つために置く。 開いていないときは `ProjectLeaseExpired` を返す。
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(tag = "__typename")]
pub enum ChooseImageColorOutcome {
    ImageColorChosen(ImageColorChosen),
    StorageProblem(Problem),
    ProjectLeaseExpired(Problem),
    OperationIdReused(OperationIdReused),
}

/// 選んだあとの色（`ImageColorChosen`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, specta::Type)]
pub struct ImageColorChosen {
    /// `null` は選んでいない。
    pub color: Option<ImageColor>,
}

impl From<Escalated> for ChooseImageColorOutcome {
    fn from(e: Escalated) -> Self {
        match e {
            Escalated::ProjectLeaseExpired(p) => Self::ProjectLeaseExpired(p),
            Escalated::StorageProblem(p) => Self::StorageProblem(p),
        }
    }
}

/// イメージカラーを選ぶ（`Mutation.chooseImageColor`）。 `null` で、声から作る色へ戻す。
/// 録ったものは変えない。
#[tauri::command(async)]
#[specta::specta]
pub fn choose_image_color(
    state: State<'_, AppState>,
    input: ChooseImageColorInput,
) -> Result<ChooseImageColorPayload> {
    let answer = lock(&state)?.choose_image_color(input.color.map(Into::into));
    let outcome = match answer {
        Ok(color) => ChooseImageColorOutcome::ImageColorChosen(ImageColorChosen {
            color: color.map(Into::into),
        }),
        Err(e) => escalate(e, "project.choose_image_color")?.into(),
    };
    Ok(ChooseImageColorPayload { outcome })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::AppError;
    use koeru_failure::Class;

    /// SDL の列挙の値（`ImageColor`）を、スキーマの文書から読む。
    fn sdl_values() -> Vec<String> {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../specs/application/schema/project.graphql"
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

    #[test]
    fn 入力は_null_か色の綴りで読める() {
        let none: ChooseImageColorInput =
            serde_json::from_str(r#"{"color":null}"#).expect("読める");
        assert_eq!(none.color, None);
        let plum: ChooseImageColorInput =
            serde_json::from_str(r#"{"color":"PLUM"}"#).expect("読める");
        assert_eq!(plum.color, Some(ImageColor::Plum));
        assert!(serde_json::from_str::<ChooseImageColorInput>(r#"{"color":"plum"}"#).is_err());
        assert!(serde_json::from_str::<ChooseImageColorInput>(r#"{"color":"RED"}"#).is_err());
    }

    #[test]
    fn 結果の枝は_typename_で分かれる() {
        let chosen = serde_json::to_value(ChooseImageColorPayload {
            outcome: ChooseImageColorOutcome::ImageColorChosen(ImageColorChosen {
                color: Some(ImageColor::Sky),
            }),
        })
        .expect("書ける");
        assert_eq!(chosen["outcome"]["__typename"], "ImageColorChosen");
        assert_eq!(chosen["outcome"]["color"], "SKY");

        let cleared = serde_json::to_value(ChooseImageColorPayload {
            outcome: ChooseImageColorOutcome::ImageColorChosen(ImageColorChosen { color: None }),
        })
        .expect("書ける");
        assert!(cleared["outcome"]["color"].is_null());

        let full = AppError::new("storage.full", Class::Storage, "空きが無い");
        let outcome: ChooseImageColorOutcome = escalate(full, "test.choose_image_color")
            .expect("枝へ写る")
            .into();
        let json = serde_json::to_value(outcome).expect("書ける");
        assert_eq!(json["__typename"], "StorageProblem");
    }

    #[test]
    fn 開いていなければ貸与切れの枝で返し_枝の無い失敗はそのまま返す() {
        let none = AppError::new("app.no_project", Class::Rejected, "無い");
        let outcome: ChooseImageColorOutcome = escalate(none, "test.choose_image_color")
            .expect("枝へ写る")
            .into();
        let json = serde_json::to_value(outcome).expect("書ける");
        assert_eq!(json["__typename"], "ProjectLeaseExpired");

        let other = AppError::new("app.poisoned", Class::Internal, "壊れた");
        assert!(escalate(other, "test.choose_image_color").is_err());
    }
}
