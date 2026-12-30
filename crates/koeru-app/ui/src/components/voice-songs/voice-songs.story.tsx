import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect, fn, userEvent, within } from "storybook/test";

import { type VoiceSong, VoiceSongs } from ".";
import { withRouter } from "~/lib/story-router";
import { voiceStyle } from "~/lib/voice-color";

/** ボード（S06-Voice）の4曲。 */
const 四曲: readonly VoiceSong[] = [
  { id: "sakura", title: "さくらさくら", range: "A3–D4", status: "ready" },
  { id: "waltz", title: "帰り道ワルツ", range: "G3–E4", status: "ready" },
  {
    id: "hikari",
    title: "ひかりのあと",
    range: "A3–F4",
    status: "remaining",
    remaining: { rows: 4, subbank: "Normal A3" },
  },
  { id: "dawn", title: "夜明けのテスト", range: "D4–A5", status: "out_of_range" },
];

const meta = {
  title: "声/VoiceSongs",
  component: VoiceSongs,
  args: {
    songs: 四曲,
    playing: null,
    preparing: null,
    onPlay: fn(),
    onStop: fn(),
  },
  decorators: [
    (Story) =>
      withRouter(
        // oxlint-disable-next-line shadcn/no-inline-styles
        <div className="w-280" style={voiceStyle({ hue: 175, chroma: 0.6, lightness: 0.5 })}>
          {Story()}
        </div>,
      ),
  ],
} satisfies Meta<typeof VoiceSongs>;

export default meta;
type Story = StoryObj<typeof meta>;

/** ボードと同じ4曲。 2曲が歌え、1曲はあと4行、1曲は音域外。 */
export const ボードと同じ: Story = {
  play: async ({ args, canvasElement }) => {
    const canvas = within(canvasElement);
    await expect(canvas.getByRole("heading", { level: 2 })).toHaveTextContent("歌える曲 2 / 4");
    await userEvent.click(canvas.getByRole("button", { name: "さくらさくら を聴く" }));
    await expect(args.onPlay).toHaveBeenCalledWith("sakura");
    // 歌えない曲は聴くボタンを持たない。
    await expect(canvas.queryByRole("button", { name: /ひかりのあと/ })).toBeNull();
    await expect(canvas.getByRole("link", { name: /ひかりのあと/ })).toHaveTextContent(
      "Normal A3 · あと 4 行",
    );
  },
};

export const 全部歌える: Story = {
  args: {
    songs: 四曲.map(({ id, title, range }) => ({ id, title, range, status: "ready" as const })),
  },
};

export const 一曲も歌えない: Story = {
  args: {
    songs: 四曲.map((s) =>
      s.status === "ready"
        ? { ...s, status: "remaining" as const, remaining: { rows: 12, subbank: "Normal A3" } }
        : s,
    ),
  },
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    await expect(canvas.getByRole("heading", { level: 2 })).toHaveTextContent("歌える曲 0 / 4");
    await expect(canvas.queryAllByRole("button")).toHaveLength(0);
  },
};

/** カードが狭くても、あと何行かは切らずに折り返す。 */
export const 狭いカード: Story = {
  decorators: [(Story) => <div className="w-56">{Story()}</div>],
  play: async ({ canvasElement }) => {
    const status = await within(canvasElement).findByText("Normal A3 · あと 4 行");
    await expect(status.scrollWidth).toBeLessThanOrEqual(status.clientWidth);
  },
};

/** 聴いている。 押すと止める。 */
export const 聴いている: Story = {
  args: { playing: "waltz" },
  play: async ({ args, canvasElement }) => {
    const canvas = within(canvasElement);
    await userEvent.click(canvas.getByRole("button", { name: "帰り道ワルツ を止める" }));
    await expect(args.onStop).toHaveBeenCalledOnce();
  },
};

export const 曲が無い: Story = {
  args: { songs: [] },
};
