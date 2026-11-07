import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect, fn, userEvent, within } from "storybook/test";

import { VoiceIdentity } from ".";
import { voiceStyle } from "~/lib/voice-color";

const TEAL = { hue: 175, chroma: 0.6, lightness: 0.5 };

/** 縦長の立ち絵。 */
const PORTRAIT =
  "data:image/svg+xml;utf8," +
  encodeURIComponent(
    '<svg xmlns="http://www.w3.org/2000/svg" width="60" height="120"><rect width="60" height="120" fill="#3a8"/><circle cx="30" cy="30" r="18" fill="#fff"/></svg>',
  );

const meta = {
  title: "声/VoiceIdentity",
  component: VoiceIdentity,
  args: {
    name: "ナギ",
    portrait: null,
    color: TEAL,
    imageColor: null,
    counts: { subbanks: 7, recordedRows: 176, rows: 843, singableSongs: 2, songs: 4 },
    next: { label: "Whisper A3 CVVC", started: true },
    onRename: fn(),
    onImageColor: fn(),
    onPortraitFile: fn(),
    onPortraitClear: fn(),
    onReveal: fn(),
    onContinue: fn(),
  },
  // 主ボタンは声の色で塗る。 色は画面の外枠が差すので、ここでも差す。
  decorators: [
    (Story, { args }) => (
      // oxlint-disable-next-line shadcn/no-inline-styles
      <div className="w-280" style={voiceStyle(args.color, args.imageColor)}>
        {Story()}
      </div>
    ),
  ],
} satisfies Meta<typeof VoiceIdentity>;

export default meta;
type Story = StoryObj<typeof meta>;

export const 画像なし: Story = {
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    await expect(canvas.getByRole("heading", { level: 1 })).toHaveTextContent("ナギ");
    // 数は名前が先に読まれる。
    const terms = [...canvasElement.querySelectorAll("dt")].map((dt) => dt.textContent);
    await expect(terms).toEqual(["サブバンク", "収録した行", "歌える曲"]);
    await expect(
      canvas.getByRole("button", { name: "収録を続ける · Whisper A3 CVVC" }),
    ).toBeEnabled();
  },
};

export const 画像あり: Story = {
  args: { portrait: PORTRAIT, imageColor: "pink" },
};

/** 名前を直している。 Return で確定し、Esc でやめる。 */
export const 名前を直している: Story = {
  args: { defaultEditing: true },
  play: async ({ args, canvasElement }) => {
    const canvas = within(canvasElement);
    const field = canvas.getByRole("textbox", { name: "名前" });
    await expect(field).toHaveFocus();
    // 見出しは読み上げに残る。
    await expect(canvas.getByRole("heading", { level: 1 })).toHaveTextContent("ナギ");

    await userEvent.clear(field);
    await userEvent.type(field, "ナギ改{Enter}");
    await expect(args.onRename).toHaveBeenCalledWith("ナギ改");
    await expect(canvas.queryByRole("textbox", { name: "名前" })).toBeNull();
  },
};

/** 空のまま外れたら、元の名前に戻す。 送らない。 */
export const 空にはしない: Story = {
  args: { defaultEditing: true },
  play: async ({ args, canvasElement }) => {
    const canvas = within(canvasElement);
    await userEvent.clear(canvas.getByRole("textbox", { name: "名前" }));
    await userEvent.tab();
    await expect(args.onRename).not.toHaveBeenCalled();
    await expect(canvas.getByRole("heading", { level: 1 })).toHaveTextContent("ナギ");
  },
};

/**
 * 声がまだ無い。 1行も録っていない音源で、色は無く、顔は「新」。 主ボタンは slate で塗り、
 * 「収録をはじめる」になる。
 */
export const 声がまだ無い: Story = {
  args: {
    name: "新しい音源 2",
    color: null,
    counts: { subbanks: 1, recordedRows: 0, rows: 131, singableSongs: 0, songs: 4 },
    next: { label: "A3 CVVC", started: false },
  },
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    await expect(canvas.getByRole("img", { name: "新しい音源 2（新）" })).toBeVisible();
    await expect(canvas.getByRole("button", { name: "収録をはじめる · A3 CVVC" })).toBeEnabled();
  },
};
