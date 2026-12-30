import { cx } from "~/lib/tv";
import { IMAGE_COLORS, IMAGE_COLOR_NAMES, type ImageColor, voiceStyle } from "~/lib/voice-color";

type ImageColorPickerProps = {
  /** 選んでいる色。 `null` なら選んでいない——声から作る色で塗っている。 */
  value: ImageColor | null;
  /** 押したとき。 選んでいる色をもう一度押すと `null`（`DEC-PLT-065`）。 */
  onValueChange: (value: ImageColor | null) => void;
  /** 保存を待っているあいだ。 押し直しを受けない。 */
  disabled?: boolean;
};

/**
 * 音源のイメージカラーを11色から選ぶ（`DEC-PLT-069`）。 名前の下にいつも並べ、開く操作を持たない。
 *
 * radio ではなく押下状態のボタンにする。 選んでいる色をもう一度押すと声から作る色へ
 * 戻すので、選んだものを外せない radio とは合わない（`DEC-PLT-065`）。 そのぶん、
 * 選んでいる色の名前に「もう一度押すと声の色に戻す」と足す。
 *
 * 各色に名前を付ける（`TR-PLT-28`）。 名前は読み上げ専用の字で持ち、`aria-label` に
 * しない——見えている字が無い点でも、名前の出どころを `Avatar` と揃えておく。
 *
 * 選んでいるかは輪で言う。 輪は `text-1` の色で、色相を持たない。 丸との間を地の色で
 * 2px 空ける（S06）。
 */
export const ImageColorPicker = ({
  value,
  onValueChange,
  disabled = false,
}: ImageColorPickerProps) => (
  <div className="flex items-center gap-3">
    <ul aria-label="イメージカラー" className="flex flex-wrap items-center gap-px">
      {IMAGE_COLORS.map((color) => {
        const on = color === value;
        return (
          <li key={color}>
            <button
              type="button"
              aria-pressed={on}
              disabled={disabled}
              onClick={() => onValueChange(on ? null : color)}
              className={cx(
                "flex size-7 items-center justify-center rounded-full border-2 disabled:opacity-45",
                on ? "border-slate-12" : "border-transparent hover:border-line-strong",
              )}
            >
              <span
                aria-hidden="true"
                className="size-5 rounded-full bg-voice"
                // 変数を差すだけで、見た目の値は持たない（`Avatar` と同じ）。
                // oxlint-disable-next-line shadcn/no-inline-styles
                style={voiceStyle(null, color)}
              />
              <span className="sr-only">
                {IMAGE_COLOR_NAMES[color]}
                {on && "（もう一度押すと声の色に戻す）"}
              </span>
            </button>
          </li>
        );
      })}
    </ul>
    {/* 見えている字でも言う。 色だけで、いまどれを使っているかを伝えない。 */}
    <p className="text-xs text-3">{value === null ? "声から" : IMAGE_COLOR_NAMES[value]}</p>
  </div>
);
