import type { Meta, StoryObj } from "@storybook/react-vite";
import { type ComponentProps, useState } from "react";
import { expect, fn, userEvent, waitFor, within } from "storybook/test";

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

/** 方式の欄は、字の幅だけを占めて、名前の欄の左にそろう。 */
export const 方式の欄の幅と位置: Story = {
  args: { bands: 七つの帯.filter((b) => b.voiceColor === "Whisper") },
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    // 段は2つ。 名前の欄は1段目にだけある。
    const groups = canvas.getAllByRole("radiogroup", { name: "Whisper の方式" });
    await expect(groups).toHaveLength(2);
    const name = canvas.getByRole("textbox").getBoundingClientRect();

    for (const group of groups) {
      const frame = group.getBoundingClientRect();
      await expect(frame.left).toBeCloseTo(name.left, 0);
      await expect(frame.width).toBeLessThan(name.width);

      // 枠の余白と項目の間は 2px、項目は字の左右に 8px。 右に空きを作らない。
      let edge = frame.left;
      for (const item of within(group).getAllByRole("radio")) {
        const box = item.getBoundingClientRect();
        await expect(box.left - edge).toBeCloseTo(2, 0);
        await expect(box.height).toBeCloseTo(24, 0);
        await expect(getComputedStyle(item).paddingLeft).toBe("8px");
        await expect(getComputedStyle(item).paddingRight).toBe("8px");
        edge = box.right;
      }
      await expect(frame.right - edge).toBeCloseTo(2, 0);
    }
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

/** 鍵盤の鍵をまとめた矩形。 ツールバーの箱は、鍵が溢れても広がらない。 */
const keysRect = (bar: Element) => {
  const keys = [...bar.querySelectorAll("button")].map((key) => key.getBoundingClientRect());
  return new DOMRect(
    Math.min(...keys.map((k) => k.left)),
    Math.min(...keys.map((k) => k.top)),
    Math.max(...keys.map((k) => k.right)) - Math.min(...keys.map((k) => k.left)),
    Math.max(...keys.map((k) => k.bottom)) - Math.min(...keys.map((k) => k.top)),
  );
};

/** 鍵盤、送りのボタン、「⋮」、表、名前と方式が互いに重ならず、横にはみ出さない。 */
const 重ならない = async (canvasElement: HTMLElement) => {
  const canvas = within(canvasElement);
  const section = canvas.getByRole("region", { name: /サブバンク/ });
  const parts = [
    ...canvas.getAllByRole("toolbar").map(keysRect),
    ...[
      ...canvas.getAllByRole("button", { name: /^鍵盤を|の操作$/ }),
      ...canvas.getAllByRole("table"),
      ...canvas.getAllByRole("textbox"),
      ...canvas.getAllByRole("radiogroup"),
    ].map((el) => el.getBoundingClientRect()),
  ];
  const bounds = section.getBoundingClientRect();
  for (const [i, a] of parts.entries()) {
    await expect(a.right).toBeLessThanOrEqual(bounds.right + 0.5);
    for (const b of parts.slice(i + 1)) {
      const width = Math.min(a.right, b.right) - Math.max(a.left, b.left);
      const height = Math.min(a.bottom, b.bottom) - Math.max(a.top, b.top);
      await expect(Math.min(width, height)).toBeLessThanOrEqual(0.5);
    }
  }
  await expect(section.scrollWidth).toBeLessThanOrEqual(section.clientWidth);
};

/** 進みの表が鍵盤の右に並び、列の見出しが表の列とそろう。 */
const 表が右に並ぶ = async (canvasElement: HTMLElement) => {
  const canvas = within(canvasElement);
  const keys = canvas.getAllByRole("toolbar").map(keysRect);
  const tables = canvas.getAllByRole("table");
  for (const table of tables) {
    await expect(table.getBoundingClientRect().left).toBeGreaterThanOrEqual(
      Math.max(...keys.map((k) => k.right)),
    );
  }
  const header = canvasElement.querySelector("[data-columns]");
  await expect(header).toBeVisible();
  const titles = [...(header?.children ?? [])].map((el) => el.getBoundingClientRect());
  await expect(titles).toHaveLength(4);
  for (const table of tables) {
    const cells = [...(table.querySelector("tbody tr")?.children ?? [])].map((el) =>
      el.getBoundingClientRect(),
    );
    for (const i of [0, 1, 2]) {
      await expect(titles[i]?.left).toBeCloseTo(cells[i]?.left ?? Number.NaN, 0);
    }
    await expect(titles[3]?.right).toBeCloseTo(cells[3]?.right ?? Number.NaN, 0);
  }
};

/** 鍵盤の窓が、指定の鍵まで描かれている。 幅を測ってから詰めるので待つ。 */
const 窓の右端 = async (canvasElement: HTMLElement, name: string) => {
  const bars = within(canvasElement).getAllByRole("toolbar");
  await waitFor(() =>
    expect(
      bars.map((bar) => [...bar.querySelectorAll("button")].at(-1)?.textContent ?? ""),
    ).toEqual(bars.map(() => expect.stringContaining(name))),
  );
};

/** 既定の窓（幅 1280）でサイドバーを開いたときの置き場。 表は鍵盤の右。 */
export const 既定の窓の幅: Story = {
  args: { defaultDraft: true },
  decorators: [(Story) => <div className="w-236">{Story()}</div>],
  play: async ({ canvasElement }) => {
    await 窓の右端(canvasElement, "F5");
    await 重ならない(canvasElement);
    await 表が右に並ぶ(canvasElement);
  },
};

/** いちばん狭い窓（幅 960）の置き場。 表は鍵盤の下、名前は鍵盤の上。 */
export const 最小の窓の幅: Story = {
  args: { defaultDraft: true },
  decorators: [(Story) => <div className="w-156">{Story()}</div>],
  play: async ({ canvasElement }) => {
    await 窓の右端(canvasElement, "F5");
    await 重ならない(canvasElement);
  },
};

/** 18 の白鍵が並ばない置き場。 窓を右端から詰め、送れば残りが見える。 */
export const 鍵が入り切らない幅: Story = {
  args: { defaultDraft: true },
  decorators: [(Story) => <div className="w-116">{Story()}</div>],
  play: async ({ args, canvasElement }) => {
    const canvas = within(canvasElement);
    await 窓の右端(canvasElement, "B4");
    await 重ならない(canvasElement);
    await userEvent.click(canvas.getByRole("button", { name: "鍵盤を右へ送る" }));
    // 返す窓の幅は元のまま。 広げたら C4–F6 になる。
    await expect(args.onViewChange).toHaveBeenLastCalledWith([60, 89]);
    await 窓の右端(canvasElement, "B5");
    await 重ならない(canvasElement);
  },
};

/** 送りは帯をまたぐ1組。 鍵盤の両脇に立ち、全部の鍵盤が一緒に動く。 */
export const 送りは一組: Story = {
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    await 窓の右端(canvasElement, "F5");
    const left = canvas.getByRole("button", { name: "鍵盤を左へ送る" });
    const right = canvas.getByRole("button", { name: "鍵盤を右へ送る" });
    const bars = canvas.getAllByRole("toolbar");
    for (const bar of bars) {
      const keys = keysRect(bar);
      await expect(left.getBoundingClientRect().right).toBeLessThanOrEqual(keys.left);
      await expect(right.getBoundingClientRect().left).toBeGreaterThanOrEqual(keys.right);
      await expect(left.getBoundingClientRect().top).toBeLessThanOrEqual(keys.top);
      await expect(right.getBoundingClientRect().bottom).toBeGreaterThanOrEqual(keys.bottom);
    }
    for (const button of [left, right]) {
      await expect(button.getBoundingClientRect().width).toBeGreaterThanOrEqual(24);
    }
    // Tab は左、右と1回ずつ通って帯に入る。
    left.focus();
    await userEvent.tab();
    await expect(right).toHaveFocus();
    await userEvent.tab();
    await expect(canvas.getAllByRole("textbox", { name: "声色の名前" })[0]).toHaveFocus();
    await userEvent.click(right);
    for (const bar of bars) {
      await expect(within(bar).getByRole("button", { name: "F6 を足す" })).toBeVisible();
    }
  },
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
