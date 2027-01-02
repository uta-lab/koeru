//! oto の5値。
//!
//! データ型はここに置く（`DEC-Q3ZEZM`）。導出（`REQ-PF8FEG`、`REQ-2QW4Y0`、`REQ-VHXR91`、`REQ-6J5W2S`、`REQ-5AMRFW`、`REQ-788TAQ`）と
//! 規約プリセット（`REQ-FRFKX4`）は `koeru-align` が持つ。5値は DB を正とする
//! プロジェクトのデータで（`REQ-KRMEA8`）、制約（`REQ-0SYJPZ`）は
//! 原音設定エディタも使うため、両方の下に置く。
//!
//! 絶対サンプル位置ではなくミリ秒で持つ（oto.ini の表現に合わせる）。
//! 内部の単一データモデルは絶対サンプル位置（`REQ-A90CFX`）だが、
//! ここは resampler と oto.ini の境界なので、外の表現に揃える。
//!
//! ## 5値の意味
//!
//! ```text
//!  ファイル先頭
//!  |<- offset ->|<- overlap ->|
//!  |            |<--- preutterance --->|
//!  |            |<------ consonant ------>|
//!  |                                              |<- cutoff ->| ファイル末尾
//! ```
//!
//! - オフセット（左ブランク） — 使い始める位置（`REQ-2QW4Y0`）
//! - 先行発声 — オフセットからの相対で、子音から母音への境界（`REQ-VHXR91`）
//! - オーバーラップ — 前の音と重ねる長さ。負値を許す（`REQ-6J5W2S`）
//! - 子音部（固定範囲） — 伸縮させない範囲（`REQ-5AMRFW`）
//! - 右ブランク — 使い終わる位置。負値表現を既定にする（`REQ-788TAQ`）

use crate::review::Slot;

/// アライメントが出した境界（ミリ秒、`REQ-B7E6YV`）。
///
/// **プロジェクトのデータなので、導く側（`koeru-align`）より下に置く**（`DEC-Q3ZEZM` が
/// [`Oto`] で同じことをしている）。5値は境界と規約プリセットから導く派生物で、
/// 境界のほうが上流にある（`REQ-PF8FEG` の三分法）。
///
/// 取り出す側は `koeru-align` の `segment`。 ここが持つのは形だけ。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Boundary {
    /// 発声開始。無音の終わり。
    pub voice_start_ms: f64,
    /// 子音から母音への境界。母音始まりなら `voice_start_ms` と同じ。
    pub vowel_start_ms: f64,
    /// 母音の定常区間終端。
    pub vowel_end_ms: f64,
}

/// oto.ini の1エントリ。単位はすべてミリ秒。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Oto {
    /// 左ブランク。ファイル先頭からの絶対位置。常に 0 以上（`REQ-2QW4Y0`）。
    pub offset_ms: f64,
    /// 子音部（固定範囲）。オフセットからの相対。常に 0 以上（`REQ-5AMRFW`）。
    pub consonant_ms: f64,
    /// 右ブランク。負値ならオフセットからの相対、正値ならファイル末尾から
    /// （`REQ-788TAQ` は負値表現を既定とする）。
    pub cutoff_ms: f64,
    /// 先行発声。オフセットからの相対。常に 0 以上（`REQ-VHXR91`）。
    pub preutterance_ms: f64,
    /// オーバーラップ。オフセットからの相対。負値を許す（`REQ-6J5W2S`）。
    pub overlap_ms: f64,
}

impl Oto {
    /// 使う区間の長さ（ミリ秒）。
    ///
    /// 右ブランクが負なら「オフセットからの相対」、正なら「ファイル末尾から」。
    #[must_use]
    pub fn usable_ms(&self, file_len_ms: f64) -> f64 {
        if self.cutoff_ms <= 0.0 {
            -self.cutoff_ms
        } else {
            (file_len_ms - self.offset_ms - self.cutoff_ms).max(0.0)
        }
    }

    /// 右ブランクの位置（ファイル先頭からの絶対ミリ秒）。
    ///
    /// 符号の約束をここ1箇所に閉じる。 負値なら「オフセットからの相対」、
    /// 正値なら「ファイル末尾から」で、書き出し前検証（`REQ-PE3VX3`）は
    /// この位置と先行発声・オーバーラップ・子音部を比べる。
    #[must_use]
    pub fn cutoff_position_ms(&self, file_len_ms: f64) -> f64 {
        self.offset_ms + self.usable_ms(file_len_ms)
    }

    /// 5値それぞれが指す位置を、ファイル先頭からの標本の番号で。 並びは
    /// [`Slot::ALL`](crate::review::Slot::ALL) と同じ。
    ///
    /// 契約が運ぶ形（`DEC-VGD9QK`）。重ねの長さは負になりうるので、位置も負になりうる。
    #[must_use]
    pub fn positions(&self, file_frames: u64, rate_hz: u32) -> [i64; 5] {
        let file_len_ms = file_frames as f64 * 1000.0 / f64::from(rate_hz);
        // [`Self::cutoff_position_ms`] は左ブランクより前を左ブランクに丸める。 丸めると、
        // 追い越したときに右ブランクまで動いて見え、動かした先とも違う位置が返る。
        let cutoff_at_ms = if self.cutoff_ms <= 0.0 {
            self.offset_ms - self.cutoff_ms
        } else {
            file_len_ms - self.cutoff_ms
        };
        [
            self.offset_ms,
            self.offset_ms + self.consonant_ms,
            cutoff_at_ms,
            self.offset_ms + self.preutterance_ms,
            self.offset_ms + self.overlap_ms,
        ]
        .map(|ms| (ms * f64::from(rate_hz) / 1000.0).round() as i64)
    }

    /// `slot` の位置だけを `at_ms`（ファイル先頭から）へ動かした5値。 ほかの値の指す位置は
    /// 変えない（`DEC-VGD9QK`）。
    ///
    /// 値は相対で持つので、左ブランクを動かすと残りの4値の数は変わる。 左ブランクでなければ、
    /// 変わる数は `slot` のものだけ。
    #[must_use]
    pub fn moved(&self, slot: Slot, at_ms: f64, file_len_ms: f64) -> Self {
        let mut next = *self;
        match slot {
            Slot::Offset => {
                let shift = at_ms - self.offset_ms;
                if shift == 0.0 {
                    return next;
                }
                next.offset_ms = at_ms;
                next.consonant_ms -= shift;
                next.preutterance_ms -= shift;
                next.overlap_ms -= shift;
                // 正の右ブランクはファイル末尾からの距離で、左ブランクに依らない。
                if self.cutoff_ms <= 0.0 {
                    let end_ms = self.offset_ms - self.cutoff_ms;
                    next.cutoff_ms = cutoff_to(end_ms, at_ms, true, file_len_ms);
                }
            }
            Slot::Consonant => next.consonant_ms = at_ms - self.offset_ms,
            Slot::Cutoff => {
                next.cutoff_ms =
                    cutoff_to(at_ms, self.offset_ms, self.cutoff_ms <= 0.0, file_len_ms);
            }
            Slot::Preutterance => next.preutterance_ms = at_ms - self.offset_ms,
            Slot::Overlap => next.overlap_ms = at_ms - self.offset_ms,
        }
        next
    }

    /// 制約を満たしているか（`REQ-0SYJPZ` の11条件のうち、値そのものに関わるもの）。
    ///
    /// オーバーラップだけが負を許される。
    #[must_use]
    pub fn violations(&self, file_len_ms: f64) -> Vec<Violation> {
        let mut v = Vec::new();
        if self.offset_ms < 0.0 {
            v.push(Violation::NegativeOffset);
        }
        if self.offset_ms > file_len_ms {
            v.push(Violation::OffsetBeyondFile);
        }
        if self.preutterance_ms < 0.0 {
            v.push(Violation::NegativePreutterance);
        }
        if self.offset_ms + self.preutterance_ms > file_len_ms {
            v.push(Violation::PreutteranceBeyondFile);
        }
        if self.consonant_ms < 0.0 {
            v.push(Violation::NegativeConsonant);
        }
        if self.offset_ms + self.consonant_ms > file_len_ms {
            v.push(Violation::ConsonantBeyondFile);
        }
        if self.offset_ms + self.overlap_ms > file_len_ms {
            v.push(Violation::OverlapBeyondFile);
        }
        if self.usable_ms(file_len_ms) <= 0.0 {
            v.push(Violation::EmptyRegion);
        }
        v
    }
}

/// 右ブランクを `end_ms`（ファイル先頭から）に置くときの `cutoff_ms`。 持っていた表し方を保つ。
///
/// `cutoff_ms` の 0 は「使う区間が無い」と読むので、ファイル末尾ちょうどは負の表し方にする。
/// 左ブランク以前に置いた右ブランクは負で書けないので、末尾からの距離で持つ。
fn cutoff_to(end_ms: f64, offset_ms: f64, relative: bool, file_len_ms: f64) -> f64 {
    let usable = end_ms - offset_ms;
    let from_end = file_len_ms - end_ms;
    if usable > 0.0 && (relative || from_end <= 0.0) {
        -usable
    } else {
        from_end
    }
}

/// 制約違反の種類（`REQ-0SYJPZ`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Violation {
    NegativeOffset,
    OffsetBeyondFile,
    NegativePreutterance,
    PreutteranceBeyondFile,
    NegativeConsonant,
    ConsonantBeyondFile,
    OverlapBeyondFile,
    /// 使える区間が無い。
    EmptyRegion,
}

impl Violation {
    /// 送信層へ載せてよい固定文字列。
    #[must_use]
    pub const fn kind(self) -> &'static str {
        match self {
            Self::NegativeOffset => "oto.negative_offset",
            Self::OffsetBeyondFile => "oto.offset_beyond_file",
            Self::NegativePreutterance => "oto.negative_preutterance",
            Self::PreutteranceBeyondFile => "oto.preutterance_beyond_file",
            Self::NegativeConsonant => "oto.negative_consonant",
            Self::ConsonantBeyondFile => "oto.consonant_beyond_file",
            Self::OverlapBeyondFile => "oto.overlap_beyond_file",
            Self::EmptyRegion => "oto.empty_region",
        }
    }

    /// どの値を直せば違反が解けるか。
    #[must_use]
    pub const fn slots(self) -> &'static [Slot] {
        match self {
            Self::NegativeOffset | Self::OffsetBeyondFile => &[Slot::Offset],
            Self::NegativePreutterance | Self::PreutteranceBeyondFile => &[Slot::Preutterance],
            Self::NegativeConsonant | Self::ConsonantBeyondFile => &[Slot::Consonant],
            Self::OverlapBeyondFile => &[Slot::Overlap],
            Self::EmptyRegion => &[Slot::Offset, Slot::Cutoff],
        }
    }
}

/// 渡り（CVVC の VC）の最小の長さ（ティック、`REQ-AQPB3Q`）。
///
/// OpenUtau の `JapanesePresampPhonemizer` が `Math.Max(30, ...)` で切る値。
/// **ミリ秒ではなくティック**なので、テンポで長さが変わる。
const MIN_TRANSITION_TICKS: f64 = 30.0;

/// 次の CV の oto が引けないときの渡りの長さ（ティック）。
///
/// OpenUtau の `int vcLength = 120;`。
const DEFAULT_TRANSITION_TICKS: f64 = 120.0;

/// 4分音符のティック数。
const TICKS_PER_QUARTER: f64 = 480.0;

/// 渡り（CVVC の VC）の長さ（ミリ秒、`REQ-AQPB3Q`, `REQ-F5473X`）。
///
/// **長さは次の CV から取る。** 渡り自身の oto ではない。
/// 先行発声は「その素材が音符の頭よりどれだけ前から鳴り始めるか」で、
/// 渡りはちょうどその助走ぶんを埋めるためにある。
///
/// これは presamp の `[VCLENGTH] 0`（既定）の振る舞いで、UTAU（presamp.exe）でも
/// OpenUtau でも同じ。`[VCLENGTH] 1`（渡り自身から取る）は既定ではない。
/// `REQ-F5473X` が「OpenUtau の公開された振る舞いを仕様として参照する」と
/// 定めているので、既定のほうを採る。
///
/// ```text
/// OpenUtau.Plugin.Builtin/JapanesePresampPhonemizer.cs
///   if (nextOto.Overlap < 0) vcLength = MsToTick(nextOto.Preutter - nextOto.Overlap);
///   else                     vcLength = MsToTick(nextOto.Preutter);
///   vcLength = Min(totalDuration / 2, Max(30, vcLength));
/// ```
///
/// **オーバーラップが負なら足す。** 負のオーバーラップは「前の音と重ねずに離す」
/// 指定で、そのぶん助走が長くなる。
///
/// `owner_duration_ms` は渡りが乗る音符（直前の音符）の長さ。 その半分で頭打ちに
/// する——短い音符を渡りが食い潰さないため。
#[must_use]
pub fn transition_ms(next: Option<&Oto>, owner_duration_ms: f64, beat_ms: f64) -> f64 {
    let tick_ms = beat_ms / TICKS_PER_QUARTER;
    let want = next.map_or(DEFAULT_TRANSITION_TICKS * tick_ms, |o| {
        if o.overlap_ms < 0.0 {
            o.preutterance_ms - o.overlap_ms
        } else {
            o.preutterance_ms
        }
    });
    want.max(MIN_TRANSITION_TICKS * tick_ms)
        .min(owner_duration_ms / 2.0)
        .max(0.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 使える区間の長さを負値表現から求められる() {
        let o = Oto {
            offset_ms: 80.0,
            consonant_ms: 100.0,
            cutoff_ms: -520.0,
            preutterance_ms: 70.0,
            overlap_ms: 23.0,
        };
        assert_eq!(o.usable_ms(1000.0), 520.0, "負値はオフセットからの相対");
    }

    /// 相対の値を、ファイル先頭からの位置へ直す。 右ブランクは負値ならオフセットから数える。
    #[test]
    fn 五値を標本の位置にできる() {
        let o = Oto {
            offset_ms: 100.0,
            consonant_ms: 60.0,
            cutoff_ms: -300.0,
            preutterance_ms: 40.0,
            overlap_ms: -110.0,
        };
        // 1秒の素材。 100 / 160 / 400 / 140 / -10 ms。
        assert_eq!(o.positions(44_100, 44_100), [4410, 7056, 17640, 6174, -441]);
        // 正値の右ブランクはファイル末尾から数える。
        let o = Oto {
            cutoff_ms: 200.0,
            ..o
        };
        assert_eq!(o.positions(44_100, 44_100)[2], 35_280);
    }

    /// 1つの値を動かしても、ほかの4値の指す位置は変わらない（`DEC-VGD9QK`）。
    #[test]
    fn 境界を動かしてもほかの位置は変わらない() {
        let relative = Oto {
            offset_ms: 100.0,
            consonant_ms: 60.0,
            cutoff_ms: -300.0,
            preutterance_ms: 40.0,
            overlap_ms: -20.0,
        };
        let from_end = Oto {
            cutoff_ms: 200.0,
            ..relative
        };
        for o in [relative, from_end] {
            let before = o.positions(44_100, 44_100);
            for (at, slot) in Slot::ALL.into_iter().enumerate() {
                for target in [before[at] - 441, before[at] + 441] {
                    let moved = o.moved(slot, target as f64 * 1000.0 / 44_100.0, 1000.0);
                    let mut want = before;
                    want[at] = target;
                    assert_eq!(moved.positions(44_100, 44_100), want, "{slot:?}");
                    assert_eq!(
                        moved.cutoff_ms > 0.0,
                        o.cutoff_ms > 0.0,
                        "右ブランクの表し方を保つ"
                    );
                }
            }
        }
    }

    /// 左ブランクが右ブランクを追い越しても、右ブランクは置いた場所のまま。 戻せば元の区間になる。
    #[test]
    fn 追い越しても右ブランクの位置は変わらない() {
        let o = Oto {
            offset_ms: 100.0,
            consonant_ms: 20.0,
            cutoff_ms: -30.0,
            preutterance_ms: 10.0,
            overlap_ms: 5.0,
        };
        let before = o.positions(44_100, 44_100);
        let over = o.moved(Slot::Offset, 200.0, 1000.0);
        let mut want = before;
        want[0] = 8_820;
        assert_eq!(over.positions(44_100, 44_100), want);
        assert!(over.violations(1000.0).contains(&Violation::EmptyRegion));
        let back = over.moved(Slot::Offset, 100.0, 1000.0);
        assert_eq!(back.positions(44_100, 44_100), before);
        assert!((back.usable_ms(1000.0) - 30.0).abs() < 1e-9);
    }

    /// 左ブランクでなければ、変わる数は動かした値のものだけ。 ほかは1ビットも変えない。
    #[test]
    fn 左ブランク以外を動かすとほかの数は変わらない() {
        let o = Oto {
            offset_ms: 80.123,
            consonant_ms: 100.456,
            cutoff_ms: -520.789,
            preutterance_ms: 70.012,
            overlap_ms: 23.345,
        };
        for slot in [Slot::Consonant, Slot::Preutterance, Slot::Overlap] {
            let mut moved = o.moved(slot, 300.0, 1000.0);
            slot.set(&mut moved, slot.get(&o));
            assert_eq!(moved, o, "{slot:?}");
        }
    }

    /// 末尾ちょうどに置いた右ブランクは、`cutoff_ms` の 0（使う区間が無い）にしない。
    #[test]
    fn 末尾に置いた右ブランクは区間を保つ() {
        let o = Oto {
            offset_ms: 100.0,
            consonant_ms: 60.0,
            cutoff_ms: 200.0,
            preutterance_ms: 40.0,
            overlap_ms: 10.0,
        };
        let moved = o.moved(Slot::Cutoff, 1000.0, 1000.0);
        assert_eq!(moved.cutoff_ms, -900.0);
        assert!((moved.cutoff_position_ms(1000.0) - 1000.0).abs() < 1e-9);
    }

    #[test]
    fn 正値表現の右ブランクも読める() {
        let o = Oto {
            offset_ms: 100.0,
            consonant_ms: 50.0,
            cutoff_ms: 200.0,
            preutterance_ms: 40.0,
            overlap_ms: 13.0,
        };
        assert_eq!(o.usable_ms(1000.0), 700.0, "1000 − 100 − 200");
    }

    /// オーバーラップだけが負を許される（`REQ-6J5W2S`）。
    #[test]
    fn 負のオーバーラップは違反ではない() {
        let o = Oto {
            offset_ms: 100.0,
            consonant_ms: 50.0,
            cutoff_ms: -500.0,
            preutterance_ms: 40.0,
            overlap_ms: -10.0,
        };
        assert!(o.violations(1000.0).is_empty());
    }

    #[test]
    fn 制約違反を検出できる() {
        let o = Oto {
            offset_ms: -1.0,
            consonant_ms: -1.0,
            cutoff_ms: -500.0,
            preutterance_ms: -1.0,
            overlap_ms: 0.0,
        };
        let v = o.violations(1000.0);
        assert!(v.contains(&Violation::NegativeOffset));
        assert!(v.contains(&Violation::NegativeConsonant));
        assert!(v.contains(&Violation::NegativePreutterance));
    }

    #[test]
    fn 使える区間が無いのは違反() {
        let o = Oto {
            offset_ms: 100.0,
            consonant_ms: 10.0,
            cutoff_ms: 0.0,
            preutterance_ms: 10.0,
            overlap_ms: 0.0,
        };
        assert!(o.violations(100.0).contains(&Violation::EmptyRegion));
    }

    /// 渡りの長さは次の CV の先行発声から取る（`REQ-AQPB3Q`）。
    #[test]
    fn 渡りは次の先行発声から決まる() {
        let beat = 500.0; // 120 BPM
        let next = Oto {
            offset_ms: 0.0,
            consonant_ms: 50.0,
            cutoff_ms: -300.0,
            preutterance_ms: 80.0,
            overlap_ms: 20.0,
        };
        assert!((transition_ms(Some(&next), 400.0, beat) - 80.0).abs() < 1e-9);
    }

    /// オーバーラップが負なら、そのぶん助走が長くなる。
    #[test]
    fn 負のオーバーラップは足す() {
        let beat = 500.0;
        let next = Oto {
            offset_ms: 0.0,
            consonant_ms: 50.0,
            cutoff_ms: -300.0,
            preutterance_ms: 80.0,
            overlap_ms: -30.0,
        };
        assert!((transition_ms(Some(&next), 400.0, beat) - 110.0).abs() < 1e-9);
    }

    /// 短い音符を渡りが食い潰さない。半分で頭打ち。
    #[test]
    fn 渡りは直前の音符の半分を超えない() {
        let beat = 500.0;
        let next = Oto {
            offset_ms: 0.0,
            consonant_ms: 50.0,
            cutoff_ms: -300.0,
            preutterance_ms: 300.0,
            overlap_ms: 20.0,
        };
        assert!((transition_ms(Some(&next), 100.0, beat) - 50.0).abs() < 1e-9);
    }

    /// 下限は 30 ティック。**ミリ秒ではない**ので、テンポで変わる。
    #[test]
    fn 渡りの下限はティックで効く() {
        let next = Oto {
            offset_ms: 0.0,
            consonant_ms: 5.0,
            cutoff_ms: -300.0,
            preutterance_ms: 1.0,
            overlap_ms: 5.0,
        };
        // 120 BPM: 1 ティック = 500/480 ms → 下限 31.25 ms
        let slow = transition_ms(Some(&next), 400.0, 500.0);
        assert!((slow - 30.0 * 500.0 / 480.0).abs() < 1e-9, "{slow}");
        // 240 BPM では半分になる。
        let fast = transition_ms(Some(&next), 400.0, 250.0);
        assert!((fast - slow / 2.0).abs() < 1e-9, "{fast}");
    }

    /// 次の oto を引けなければ 120 ティック（OpenUtau の既定）。
    #[test]
    fn 次を引けなければ既定の長さ() {
        let got = transition_ms(None, 400.0, 500.0);
        assert!((got - 120.0 * 500.0 / 480.0).abs() < 1e-9, "{got}");
    }
}
