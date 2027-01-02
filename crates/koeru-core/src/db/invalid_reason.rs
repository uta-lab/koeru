//! テイクを無効にした理由（`REQ-H70YXC`、`REQ-9CQ937`）。

/// 無効なテイクの理由。 どれでも採用は動かさず、音とファイルは残す。
///
/// 理由を記録する前に録ったテイクは、無効でも理由を持たない。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InvalidReason {
    /// 取りこぼした。
    Dropout,
    /// フレーズの途中で、録るのをやめた。
    Interrupted,
    /// 途中でやめ、そこまでに取りこぼしもあった。
    ///
    /// 取りこぼしの回数は、テイクとは別の手で書く（`take_metrics`）。 そちらが書けなくても、
    /// 取りこぼしたことは残るように、ここでも区別する。
    InterruptedWithDropout,
}

impl InvalidReason {
    /// 録り終えたときの事実から決める。 どちらも無ければ、テイクは有効。
    #[must_use]
    pub const fn of(interrupted: bool, dropped: bool) -> Option<Self> {
        match (interrupted, dropped) {
            (false, false) => None,
            (false, true) => Some(Self::Dropout),
            (true, false) => Some(Self::Interrupted),
            (true, true) => Some(Self::InterruptedWithDropout),
        }
    }

    /// 途中でやめたか。
    #[must_use]
    pub const fn interrupted(self) -> bool {
        match self {
            Self::Dropout => false,
            Self::Interrupted | Self::InterruptedWithDropout => true,
        }
    }

    /// 台帳での表記。送信してよい固定語彙。
    pub(super) const fn as_str(self) -> &'static str {
        match self {
            Self::Dropout => "dropout",
            Self::Interrupted => "interrupted",
            Self::InterruptedWithDropout => "interrupted_with_dropout",
        }
    }

    /// 台帳から戻す。 知らない名前は、理由の記録が無いものとして読む。
    pub(super) fn parse(s: &str) -> Option<Self> {
        [
            Self::Dropout,
            Self::Interrupted,
            Self::InterruptedWithDropout,
        ]
        .into_iter()
        .find(|r| r.as_str() == s)
    }
}
