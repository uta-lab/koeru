import type { Meta, StoryObj } from "@storybook/react-vite";
import { type ComponentProps, useState } from "react";
import { expect, fn, userEvent, within } from "storybook/test";

import { type Band, SubbankBands } from ".";
import { voiceStyle } from "~/lib/voice-color";

const C1 = 24;
const B7 = 107;
const C3 = 48;
const F5 = 77;
const A3 = 57;
const G4 = 67;
const C5 = 72;

/** ボード（S06-Voice）の7枠。 */
const 七つの帯: readonly Band[] = [
  {
    voiceColor: "Normal",
    subbanks: [
      {
        id: "sb-normal-a3",
        tone: A3,
        method: "CVVC",
        hasTakes: true,
        takes: 104,
        recordedRows: 93,
        rows: 131,
      },
      {
        id: "sb-normal-g4",
        tone: G4,
        method: "CVVC",
        hasTakes: true,
        takes: 33,
        recordedRows: 31,
        rows: 131,
      },
    ],
  },
  {
    voiceColor: "Whisper",
    subbanks: [
      {
        id: "sb-whisper-a3",
        tone: A3,
        method: "CVVC",
        hasTakes: true,
        takes: 10,
        recordedRows: 10,
        rows: 131,
      },
      {
        id: "sb-whisper-g4",
        tone: G4,
        method: "CVVC",
        hasTakes: false,
        takes: 0,
        recordedRows: 0,
        rows: 131,
      },
      {
        id: "sb-whisper-c5",
        tone: C5,
        method: "SEQUENTIAL",
        hasTakes: false,
        takes: 0,
        recordedRows: 0,
        rows: 261,
      },
    ],
  },
  {
    voiceColor: "Growl",
    subbanks: [
      {
        id: "sb-growl-a3",
        tone: A3,
        method: "SINGLE",
        hasTakes: true,
        takes: 29,
        recordedRows: 29,
        rows: 29,
      },
      {
        id: "sb-growl-c5",
        tone: C5,
        method: "SINGLE",
        hasTakes: true,
        takes: 13,
        recordedRows: 13,
        rows: 29,
      },
    ],
  },
];

type Props = ComponentProps<typeof SubbankBands>;

/** 窓を story の中で持つ。 送りを押しても動かないと、送りの story にならない。 */
const Bands = ({ view: initial, onViewChange, ...rest }: Props) => {
  const [view, setView] = useState(initial);
  return (
    <SubbankBands
      {...rest}
      view={view}
      onViewChange={(next) => {
        setView(next);
        onViewChange(next);
      }}
    />
  );
};

const meta = {
  title: "声/SubbankBands",
  component: SubbankBands,
  render: (args) => <Bands {...args} />,
  args: {
    bands: 七つの帯,
    range: [C1, B7],
    view: [C3, F5],
    onViewChange: fn(),
    onAdd: fn(),
    onRemove: fn(),
    onChangeMethod: fn(),
    onRenameVoiceColor: fn(),
  },
  decorators: [
    (Story) => (
      // oxlint-disable-next-line shadcn/no-inline-styles
      <div className="w-280" style={voiceStyle({ hue: 175, chroma: 0.6, lightness: 0.5 })}>
        {Story()}
      </div>
    ),
  ],
} satisfies Meta<typeof SubbankBands>;

export default meta;
type Story = StoryObj<typeof meta>;

export const 枠ひとつ: Story = {
  args: {
    bands: [
      {
        voiceColor: null,
        subbanks: [
          {
            id: "sb-a3",
            tone: A3,
            method: "CVVC",
            hasTakes: false,
            takes: 0,
            recordedRows: 0,
            rows: 131,
          },
        ],
      },
    ],
  },
  play: async ({ args, canvasElement }) => {
    const canvas = within(canvasElement);
    // 録っていない段は方式を変えられる。
    await userEvent.click(canvas.getByRole("radio", { name: "連続音" }));
    await expect(args.onChangeMethod).toHaveBeenCalledWith(
      [expect.objectContaining({ id: "sb-a3" })],
      "sequential",
    );
  },
};

/** ボードと同じ7つ。 空いた鍵を押すと枠を足す。 */
export const ボードと同じ七つ: Story = {
  play: async ({ args, canvasElement }) => {
    const canvas = within(canvasElement);
    const normal = canvas.getByRole("toolbar", { name: "Normal CVVC の鍵盤" });
    await userEvent.click(within(normal).getByRole("button", { name: "C5 を足す" }));
    await expect(args.onAdd).toHaveBeenCalledWith({
      voiceColor: "Normal",
      preset: "cvvc",
      tone: C5,
    });
    // 録った段は方式を変えられない。
    for (const radio of within(
      canvas.getByRole("radiogroup", { name: "Normal の方式" }),
    ).getAllByRole("radio")) {
      await expect(radio).toBeDisabled();
    }
  },
};

/** 1つの声色に方式が2つ。 帯の中に段を2つ持つ。 */
export const 声色に方式が二つ: Story = {
  args: { bands: 七つの帯.filter((b) => b.voiceColor === "Whisper") },
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    await expect(canvas.getByRole("toolbar", { name: "Whisper CVVC の鍵盤" })).toBeVisible();
    await expect(canvas.getByRole("toolbar", { name: "Whisper 連続音 の鍵盤" })).toBeVisible();
  },
};

/** 枠を消すのは、確かめてから。 ⋮ から開き、キーボードだけで消せる。 */
export const キーボードで消す: Story = {
  play: async ({ args, canvasElement }) => {
    const canvas = within(canvasElement);
    const body = within(canvasElement.ownerDocument.body);
    const menu = canvas.getByRole("button", { name: "Growl 単独音 の操作" });
    menu.focus();
    await userEvent.keyboard("{Enter}");
    await expect(menu).toHaveAttribute("aria-expanded", "true");
    await userEvent.tab();
    await expect(canvas.getByRole("button", { name: "Growl A3 単独音 を消す" })).toHaveFocus();
    await userEvent.keyboard("{Enter}");

    const dialog = await body.findByRole("dialog", { name: "Growl A3 単独音 を消しますか？" });
    await expect(dialog).toHaveTextContent("録ったテイク 29 個も一緒に消えます。");
    await userEvent.tab();
    await userEvent.keyboard("{Enter}");
    await expect(args.onRemove).toHaveBeenCalledWith(
      expect.objectContaining({ id: "sb-growl-a3" }),
    );
  },
};

/** どの鍵盤も、鍵が自分の置き場に収まっている。 溢れると表や「⋮」に重なる。 */
const 鍵が収まる = async (canvasElement: HTMLElement) => {
  for (const bar of within(canvasElement).getAllByRole("toolbar")) {
    const right = Math.max(
      ...[...bar.querySelectorAll("button")].map((key) => key.getBoundingClientRect().right),
    );
    await expect(right).toBeLessThanOrEqual(bar.getBoundingClientRect().right + 0.5);
  }
};

/** 既定の窓（幅 1280）でサイドバーを開いたときの置き場。 */
export const 既定の窓の幅: Story = {
  args: { defaultDraft: true },
  decorators: [(Story) => <div className="w-236">{Story()}</div>],
  play: async ({ canvasElement }) => 鍵が収まる(canvasElement),
};

/** いちばん狭い窓（幅 960）の置き場。 */
export const 最小の窓の幅: Story = {
  args: { defaultDraft: true },
  decorators: [(Story) => <div className="w-156">{Story()}</div>],
  play: async ({ canvasElement }) => 鍵が収まる(canvasElement),
};

/** 足しかけのレーン。 名前は空でもよく、鍵を押した時点で最初の枠ができる。 */
export const レーンを足している: Story = {
  args: { defaultDraft: true },
  play: async ({ args, canvasElement }) => {
    const canvas = within(canvasElement);
    await userEvent.type(canvas.getByRole("textbox", { name: "新しい声色の名前" }), "Soft");
    const lane = canvas.getByRole("toolbar", { name: "新しいレーン の鍵盤" });
    await userEvent.click(within(lane).getByRole("button", { name: "A3 を足す" }));
    await expect(args.onAdd).toHaveBeenCalledWith({ voiceColor: "Soft", preset: "cvvc", tone: A3 });
  },
};
