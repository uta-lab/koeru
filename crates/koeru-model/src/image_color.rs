//! 本人が選ぶイメージカラー（`DEC-PLT-069`、`DEC-PLT-065`）。
//!
//! 選べる11色の名前は Radix の色相から取った。 色の値は画面が持つ。 台帳に残すのは [`ImageColor::as_str`] が返す
//! 小文字の名前で、SDL の綴り（`LIME` など）とは別に持つ。 台帳の値が、画面へ運ぶ綴りの
//! 変更に引きずられないようにするため。
//!
//! 選んでいない状態は、この型では持たない。 `Option<ImageColor>` の `None` がそれで、
//! 声から作る色で塗る（`DEC-PLT-027`）。

/// 選べるイメージカラー。 並びは `DEC-PLT-069` の表の順。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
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

impl ImageColor {
    /// 選べる色のすべて。 `DEC-PLT-069` の表の順。
    pub const ALL: [Self; 11] = [
        Self::Lime,
        Self::Green,
        Self::Teal,
        Self::Cyan,
        Self::Sky,
        Self::Blue,
        Self::Indigo,
        Self::Violet,
        Self::Purple,
        Self::Plum,
        Self::Pink,
    ];

    /// 台帳へ書く名前。 Radix の色相の名前で、変えない。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Lime => "lime",
            Self::Green => "green",
            Self::Teal => "teal",
            Self::Cyan => "cyan",
            Self::Sky => "sky",
            Self::Blue => "blue",
            Self::Indigo => "indigo",
            Self::Violet => "violet",
            Self::Purple => "purple",
            Self::Plum => "plum",
            Self::Pink => "pink",
        }
    }

    /// 台帳にある名前から。 11色にない名前は `None`。
    ///
    /// 色を増やした版のアプリが書いたものは、この版では読めない。 呼び出し側は選んでいない
    /// ものとして扱い、書き換えない。
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|c| c.as_str() == name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 台帳の名前で往復する() {
        for c in ImageColor::ALL {
            assert_eq!(ImageColor::parse(c.as_str()), Some(c));
        }
    }

    #[test]
    fn 名前は重ならず_小文字の_radix_名で書く() {
        let mut seen = std::collections::BTreeSet::new();
        for c in ImageColor::ALL {
            let name = c.as_str();
            assert!(name.chars().all(|ch| ch.is_ascii_lowercase()), "{name}");
            assert!(seen.insert(name), "{name} が重なる");
        }
        assert_eq!(seen.len(), 11);
    }

    #[test]
    fn 読めない名前は選んでいないものとして返す() {
        for name in [
            "", "LIME", "Lime", " lime", "red", "orange", "tomato", "jade",
        ] {
            assert_eq!(ImageColor::parse(name), None, "{name:?}");
        }
    }
}
