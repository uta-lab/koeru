import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect, fn, userEvent, within } from "storybook/test";

import { RecordToolbar, RecordToolbarTempoFragment } from ".";
import { makeFragmentData } from "~/gql";

const tempoAt = (bpm: number) =>
  makeFragmentData(
    { __typename: "GuideTempo", bpm, minBpm: 60, maxBpm: 180, stepBpm: 5 },
    RecordToolbarTempoFragment,
  );

const meta = {
  title: "部品/RecordToolbar",
  component: RecordToolbar,
  // ツールバーの帯（高さ 52px、13px の `text-2`）の中に置く。 字の大きさと色はそこから受ける。
  decorators: [
    (Story) => (
      <div className="flex h-13 items-center justify-end bg-surface-1 px-7 text-md text-2">
        <Story />
      </div>
    ),
  ],
  args: {
    coverage: { done: 71, total: 100 },
    mode: "SONG_BANK_FIRST",
    onModeChange: fn(),
    tempo: tempoAt(120),
    onTempoChange: fn(),
    devices: [
      { id: "mic-1", name: "内蔵マイク" },
      { id: "mic-2", name: "USB Audio CODEC" },
    ],
    deviceId: "mic-2",
    onDeviceChange: fn(),
    locked: false,
  },
} satisfies Meta<typeof RecordToolbar>;

export default meta;
type Story = StoryObj<typeof meta>;

/** 待機中（S04）。 どれも変えられる。 */
export const 待機: Story = {
  play: async ({ canvasElement }) => {
    const c = within(canvasElement);
    await expect(c.getByText("71%")).toBeVisible();
    await expect(c.getByRole("combobox", { name: "収録順" })).toHaveTextContent("曲バンク優先");
    await expect(c.getByRole("combobox", { name: "入力デバイス" })).toHaveTextContent(
      "USB Audio CODEC",
    );
    await expect(c.getByRole("group", { name: "BPM" })).toHaveTextContent("120");
  },
};

/** テンポは刻みで上げ下げする。 数は Rust から受けた刻みで動く。 */
export const テンポ: Story = {
  play: async ({ canvasElement, args }) => {
    const c = within(canvasElement);
    await userEvent.click(c.getByRole("button", { name: "BPM を上げる" }));
    await expect(args.onTempoChange).toHaveBeenLastCalledWith(125);
    await userEvent.click(c.getByRole("button", { name: "BPM を下げる" }));
    await expect(args.onTempoChange).toHaveBeenLastCalledWith(115);
  },
};

/** 範囲の端では、その向きへは押せない（`DEC-0XVAY6`）。 */
export const テンポの端: Story = {
  args: { tempo: tempoAt(180) },
  play: async ({ canvasElement }) => {
    const c = within(canvasElement);
    await expect(c.getByRole("button", { name: "BPM を上げる" })).toBeDisabled();
    await expect(c.getByRole("button", { name: "BPM を下げる" })).toBeEnabled();
  },
};

/** 録っているあいだは、どれも変えさせない（`REQ-RJ3JMN`）。 */
export const 録音中: Story = {
  args: { locked: true },
  play: async ({ canvasElement }) => {
    const c = within(canvasElement);
    await expect(c.getByRole("button", { name: "BPM を上げる" })).toBeDisabled();
    await expect(c.getByRole("button", { name: "BPM を下げる" })).toBeDisabled();
    await expect(c.getByRole("combobox", { name: "収録順" })).toBeDisabled();
    await expect(c.getByRole("combobox", { name: "入力デバイス" })).toBeDisabled();
  },
};

/** マイクが1つも無い。 選ぶ的を出さず、無いことを言う。 */
export const マイク無し: Story = {
  args: { devices: [], deviceId: undefined, coverage: { done: 0, total: 0 } },
  play: async ({ canvasElement }) => {
    const c = within(canvasElement);
    await expect(c.getByRole("combobox", { name: "入力デバイス" })).toHaveTextContent(
      "マイクがありません",
    );
    await expect(c.getByText("0%")).toBeVisible();
  },
};
