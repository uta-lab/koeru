import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect, fn } from "storybook/test";

import { TakeValues } from ".";
import type { EntryId } from "~/lib/graphql/scalars";
import { 切り出し } from "~/lib/review.mock";

const cuts = 切り出し(["か", "き", "く", "け", "こ"]);

const meta = {
  title: "領域/TakeValues",
  component: TakeValues,
  args: {
    cuts,
    selected: "11/き" as EntryId,
    durationMs: 3100,
    raw: false,
    onRaw: fn(),
    pinned: [],
    onRevert: fn(),
    busy: false,
  },
  decorators: [(Story) => <div className="w-160">{Story()}</div>],
} satisfies Meta<typeof TakeValues>;

export default meta;
type Story = StoryObj<typeof meta>;

export const 言い換えて出す: Story = {
  play: async ({ canvasElement }) => {
    // 内部表現の名前を出さない（`REQ-VCSD03`）。
    const text = canvasElement.textContent ?? "";
    for (const word of ["offset", "preutterance", "overlap", "cutoff", "oto"]) {
      await expect(text).not.toContain(word);
    }
  },
};

export const 数値で見る: Story = {
  args: { raw: true },
  play: async ({ canvasElement }) => {
    // 本人が切り替えたときだけ、元の名前と生値を出す。
    await expect(canvasElement.textContent).toContain("preutterance");
    /*
      数は `oto.ini` と同じ約束で出す。 頭の余白のほかは、頭の余白からの長さ。
      終わりの余白は負で、頭の余白からの長さ。
    */
    const values = [...canvasElement.querySelectorAll("dd")].map((dd) => dd.textContent);
    await expect(values).toEqual([
      "720.000 ms",
      "152.000 ms",
      "48.000 ms",
      "92.000 ms",
      "-420.000 ms",
    ]);
  },
};

const 終わりが前 = cuts.map((cut) => ({ ...cut, at: { ...cut.at, CUTOFF: cut.at.OFFSET - 20 } }));

/** 終わりが頭の余白より前にあると負では書けない。 ファイル末尾からの距離で出す。 */
export const 終わりが頭より前にある数値: Story = {
  args: { cuts: 終わりが前, raw: true },
  play: async ({ canvasElement }) => {
    const values = [...canvasElement.querySelectorAll("dd")].map((dd) => dd.textContent);
    await expect(values.at(-1)).toBe("2400.000 ms");
  },
};

/** 終わりが頭の余白より前に置かれた音は、長さ 0 として読む。 */
export const 終わりが頭より前にある: Story = {
  args: { cuts: 終わりが前 },
  play: async ({ canvasElement }) => {
    const values = [...canvasElement.querySelectorAll("dd")].map((dd) => dd.textContent);
    // 長さ 3.1 秒のうち、頭の余白の 0.72 秒から後ろが全部残る。
    await expect(values.at(-1)).toBe("2.380 秒");
  },
};

export const 手で決めた値がある: Story = {
  args: { pinned: ["OFFSET", "CUTOFF"] },
  play: async ({ canvasElement }) => {
    // 印は値単位で付く（`REQ-SPXC84`）。解く的も値ごとに1つ。
    const reverts = [...canvasElement.querySelectorAll("button")].filter(
      (b) => b.textContent === "自動に戻す",
    );
    await expect(reverts).toHaveLength(2);
  },
};

export const 走っている間: Story = {
  args: { pinned: ["OFFSET"], busy: true },
  play: async ({ canvasElement }) => {
    const revert = [...canvasElement.querySelectorAll("button")].find(
      (b) => b.textContent === "自動に戻す",
    );
    await expect(revert?.disabled).toBe(true);
  },
};

export const 音が取れなかった: Story = { args: { cuts: [], selected: null } };
