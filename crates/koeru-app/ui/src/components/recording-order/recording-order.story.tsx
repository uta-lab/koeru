import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect, fn, userEvent, within } from "storybook/test";

import { RecordingOrder } from ".";

const meta = {
  title: "部品/RecordingOrder",
  component: RecordingOrder,
  args: {
    onChange: fn(),
    switching: false,
    hasSongs: true,
    remainingSeconds: 4200,
    remainingRows: 96,
  },
} satisfies Meta<typeof RecordingOrder>;

export default meta;
type Story = StoryObj<typeof meta>;

/** どちらでいるかを常に表示する（`REQ-H7KYYF`）。 */
export const 曲バンク優先: Story = {
  args: { mode: "SONG_BANK_FIRST" },
  play: async ({ canvasElement }) => {
    await expect(canvasElement.textContent).toContain("曲バンク優先");
  },
};

export const 被覆効率: Story = {
  args: { mode: "COVERAGE_EFFICIENCY" },
  play: async ({ canvasElement }) => {
    await expect(canvasElement.textContent).toContain("被覆効率");
  },
};

/** 切り替えは可逆（`REQ-H7KYYF` の (b)）。 */
export const 切り替えられる: Story = {
  args: { mode: "COVERAGE_EFFICIENCY" },
  play: async ({ canvasElement, args }) => {
    const c = within(canvasElement);
    await userEvent.click(await c.findByRole("button", { name: /曲バンク優先/ }));
    await expect(args.onChange).toHaveBeenCalledWith("SONG_BANK_FIRST");
  },
};

/**
 * 曲が無ければ、曲バンク優先へ戻す先が無い。
 *
 * 押せる的として出さない——押しても何も起きない。
 */
export const 曲が無い: Story = {
  args: { mode: "COVERAGE_EFFICIENCY", hasSongs: false },
  play: async ({ canvasElement }) => {
    await expect(canvasElement.querySelector("button")).toBeNull();
  },
};

export const 切り替え中: Story = { args: { mode: "SONG_BANK_FIRST", switching: true } };

/**
 * 残りは時間と件数の両方で出す（`REQ-859NB4`、`DEC-7GMPAZ`）。
 *
 * **時間だけにしない。** 時間は固定の見積もりで桁しか合っていない
 * （`DEC-83ZKM3`）ので、数だけ出すと精度を騙ることになる。
 * 行数は数え上げなので正確。
 */
export const 残りは時間と件数で出す: Story = {
  args: { mode: "SONG_BANK_FIRST", remainingSeconds: 4200, remainingRows: 140 },
  play: async ({ canvasElement }) => {
    await expect(canvasElement.textContent).toContain("140 行");
    await expect(canvasElement.textContent).toContain("約 1 時間");
    await expect(canvasElement.textContent).toContain("時間は目安です");
  },
};

/** 1時間を割ったら分で出す。単位を省かない。 */
export const 残りが一時間を割る: Story = {
  args: { mode: "COVERAGE_EFFICIENCY", remainingSeconds: 1800, remainingRows: 60 },
  play: async ({ canvasElement }) => {
    await expect(canvasElement.textContent).toContain("60 行");
    await expect(canvasElement.textContent).toContain("約 30 分");
  },
};
