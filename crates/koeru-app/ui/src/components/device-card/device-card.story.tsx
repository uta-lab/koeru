import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect, fn, mocked, userEvent, waitFor, within } from "storybook/test";

import { DeviceCard } from ".";
import { api } from "~/lib/ipc";

const meta = {
  title: "領域/DeviceCard",
  component: DeviceCard,
  args: {
    deviceId: undefined,
    armed: false,
    onDeviceChange: fn(),
    onArmedChange: fn(),
    onStatus: fn(),
  },
  decorators: [(Story) => <div className="w-96">{Story()}</div>],
  beforeEach: () => {
    mocked(api.listDevices).mockResolvedValue([
      { id: "builtin", name: "MacBook Pro のマイク" },
      { id: "usb", name: "USB オーディオ" },
    ]);
    mocked(api.streamEnvelope).mockResolvedValue(1);
    mocked(api.stopEnvelopeStream).mockResolvedValue(undefined);
  },
} satisfies Meta<typeof DeviceCard>;

export default meta;
type Story = StoryObj<typeof meta>;

export const 選ぶ前: Story = {};

export const 選んだあと: Story = { args: { deviceId: "builtin", armed: true } };

/**
 * 選ばれているが、まだ開いていない。
 *
 * 起動し直した直後の姿（`REQ-4GQKKD`）。 選択は音源に残るが、
 * ストリームは閉じている——波形を出さない。
 */
export const 選ばれているが開いていない: Story = {
  args: { deviceId: "builtin", armed: false },
};

/** 音が届かないマイクを選ぶと、Rust はストリームを閉じる。 開いたとは扱わない。 */
export const 音が届かない: Story = {
  args: { deviceId: "builtin", armed: true },
  beforeEach: () => {
    mocked(api.armDevice).mockResolvedValue("Standard");
    mocked(api.probeInput).mockResolvedValue(0);
    mocked(api.estimateSpace).mockResolvedValue({
      remaining_rows: 10,
      rows_that_fit: 10,
      sufficient: true,
      required_bytes: 1,
      available_bytes: 2,
    });
  },
  play: async ({ canvasElement, args }) => {
    const trigger = await within(canvasElement).findByRole("combobox", { name: "マイク" });
    trigger.focus();
    await userEvent.keyboard("{Enter}");
    const option = await within(document.body).findByRole("option", { name: "USB オーディオ" });
    await userEvent.click(option);
    await waitFor(() => expect(args.onStatus).toHaveBeenLastCalledWith("音が届いていません"));
    await expect(args.onArmedChange).toHaveBeenLastCalledWith(false);
    // 開いたままだと、Radix が残りを `aria-hidden` にした状態で axe に当たる。
    await waitFor(() => expect(within(document.body).queryByRole("listbox")).toBeNull());
  },
};
