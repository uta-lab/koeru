//! 残量の見積もり（`OBL-ZD1SGQ`、`REQ-GF2NTS`）。
//!
//! 収録の前に見積もって、入る分だけ録らせる。
//! 3時間の収録の途中でディスクが埋まると、その日の作業を失う。
//!
//! 保存先の空きを引くのは OS の問い合わせなので、`koeru-app` が引いて渡す。

use koeru_formats::wav::MASTER_RATE_HZ;

/// 1行あたりに見込む収録時間（秒）。
///
/// 実測が入るまでの暫定値（`REQ-2X53XQ` の所要時間は実測待ち）。
/// 単独音は1行5単位で、読み上げに 12 秒。録り直しを2回ぶん見込む。
const SECONDS_PER_ROW: u64 = 12 * 3;

/// 1サンプルのバイト数。マスターは 32bit float（`DEC-N41WVV`）。
const BYTES_PER_SAMPLE: u64 = 4;

/// 見積もりに掛ける余裕。ぴったりで許可しない。
/// 周波数表・サムネイル・DB・書き出しの控えがこの上に載る。
///
/// 1.5 倍。 整数で持つために分子と分母に分けてある——
/// `HEADROOM_NUM / HEADROOM_DEN` を掛けるので、`NUM` だけを見て倍率と読まないこと。
const HEADROOM_NUM: u64 = 3;
const HEADROOM_DEN: u64 = 2;

/// 残り `rows` 行を録り切るのに要るバイト数。
#[must_use]
pub const fn required_bytes(rows: u64) -> u64 {
    rows.saturating_mul(SECONDS_PER_ROW)
        .saturating_mul(MASTER_RATE_HZ as u64)
        .saturating_mul(BYTES_PER_SAMPLE)
        .saturating_mul(HEADROOM_NUM)
        / HEADROOM_DEN
}

/// 残量の見積もり（`REQ-GF2NTS`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SpaceEstimate {
    /// まだ録っていない行の数。
    pub remaining_rows: u64,
    /// 残り全部に要るバイト数。
    pub required_bytes: u64,
    /// 保存先の空き。引けなければ `None`。
    pub available_bytes: Option<u64>,
    /// その残量で録りきれる件数（`REQ-GF2NTS`）。
    pub rows_that_fit: u64,
}

impl SpaceEstimate {
    /// 残りの行の数と、保存先の空きから見積もる。
    ///
    /// 空きを引けない環境では「足りる」として通す。 引けないだけで
    /// 収録できなくなるほうが困る（`REQ-6BHMK8` は残量不足を止めるもので、
    /// 残量が読めないことを止めるものではない）。
    #[must_use]
    pub fn of(remaining_rows: u64, available_bytes: Option<u64>) -> Self {
        // 足りないときは「その残量で何件録れるか」を出す（`REQ-GF2NTS`）。
        // 「足りません」だけでは、何を削れば足りるのか分からない。
        let fits = available_bytes.map_or(remaining_rows, |a| a / required_bytes(1));
        Self {
            remaining_rows,
            required_bytes: required_bytes(remaining_rows),
            available_bytes,
            rows_that_fit: fits.min(remaining_rows),
        }
    }

    /// 残り全部を録りきれるか。
    #[must_use]
    pub const fn is_sufficient(&self) -> bool {
        self.rows_that_fit >= self.remaining_rows
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 残り行数に比例して見積もりが増える() {
        let one = required_bytes(1);
        assert!(one > 0);
        assert_eq!(required_bytes(10), one * 10);
    }

    #[test]
    fn 全部録り終えていれば要らない() {
        assert_eq!(required_bytes(0), 0);
        assert!(SpaceEstimate::of(0, Some(0)).is_sufficient());
    }

    /// ぴったりで許可しない。 実データより多めに見積もる。
    #[test]
    fn 見積もりは実データより余裕を持つ() {
        let bare = 12 * u64::from(MASTER_RATE_HZ) * 4;
        assert!(required_bytes(1) > bare, "余裕が載ること");
    }

    #[test]
    fn 残量から録れる件数を出す() {
        let per_row = required_bytes(1);
        let fits = |available| SpaceEstimate::of(20, Some(available)).rows_that_fit;
        assert_eq!(fits(per_row * 10), 10);
        assert_eq!(fits(per_row - 1), 0, "1行も入らない");
        assert_eq!(fits(0), 0);
        assert_eq!(fits(per_row * 30), 20, "残りの行より多くは言わない");
    }

    #[test]
    fn 残量を引けなければ足りるとして通す() {
        let e = SpaceEstimate::of(20, None);
        assert!(e.is_sufficient());
        assert_eq!(e.available_bytes, None);
    }
}
