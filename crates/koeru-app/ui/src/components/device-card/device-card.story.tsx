import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect, fn, mocked, userEvent, waitFor, within } from "storybook/test";

import { DeviceCard } from ".";
import { leaseOf } from "~/components/project-gate/open.mock";
import { ArmInputDocument, ProbeInputDocument } from "~/gql/graphql";
import { on } from "~/lib/graphql/bridge.mock";
import type { DeviceId } from "~/lib/graphql/scalars";
import { 入力 } from "~/lib/input-lease.mock";
import { api } from "~/lib/ipc";
import { 空きを答える } from "~/lib/recording.mock";

const マイク二つ = (options: Parameters<typeof 入力>[0] = {}) =>
  入力({
    devices: [
      { id: "builtin", name: "MacBook Pro のマイク" },
      { id: "usb", name: "USB オーディオ" },
    ],
    ...options,
  });

const USBを選ぶ = async (canvasElement: HTMLElement) => {
  const trigger = await within(canvasElement).findByRole("combobox", { name: "マイク" });
  trigger.focus();
  await userEvent.keyboard("{Enter}");
  const option = await within(document.body).findByRole("option", { name: "USB オーディオ" });
  await userEvent.click(option);
  // 開いたままだと、Radix が残りを `aria-hidden` にした状態で axe に当たる。
  await waitFor(() => expect(within(document.body).queryByRole("listbox")).toBeNull());
};

const meta = {
  title: "領域/DeviceCard",
  component: DeviceCard,
  args: {
    project: leaseOf("声"),
    deviceId: undefined,
    armed: false,
    onDeviceChange: fn(),
    onStatus: fn(),
  },
  decorators: [(Story) => <div className="w-96">{Story()}</div>],
  beforeEach: () => {
    マイク二つ();
    空きを答える({ remainingRows: 10, rowsThatFit: 10, sufficient: true });
    mocked(api.streamEnvelope).mockResolvedValue(1);
    mocked(api.stopEnvelopeStream).mockResolvedValue(undefined);
  },
} satisfies Meta<typeof DeviceCard>;

export default meta;
type Story = StoryObj<typeof meta>;

export const 選ぶ前: Story = {};

export const 選んだあと: Story = { args: { deviceId: "builtin" as DeviceId, armed: true } };

/**
 * 選ばれているが、まだ開いていない。
 *
 * 起動し直した直後の姿（`REQ-4GQKKD`）。 選択は音源に残るが、
 * ストリームは閉じている——波形を出さない。
 */
export const 選ばれているが開いていない: Story = {
  args: { deviceId: "builtin" as DeviceId, armed: false },
};

/** 選んだマイクを開いて、届いているかを確かめる。 */
export const 音が届く: Story = {
  play: async ({ canvasElement, args }) => {
    await USBを選ぶ(canvasElement);
    await waitFor(() => expect(args.onStatus).toHaveBeenLastCalledWith("音が届いています"));
    await expect(on(ArmInputDocument).sent()).toMatchObject([
      { lease: leaseOf("声"), device: "usb" },
    ]);
    await expect(on(ProbeInputDocument).sent()).toEqual([{ input: "input-1", durationMs: 400 }]);
  },
};

/** 音が届かないマイクを選ぶと、Rust はストリームを閉じる。 開いたとは扱わない。 */
export const 音が届かない: Story = {
  args: { deviceId: "builtin" as DeviceId, armed: true },
  beforeEach: () => {
    マイク二つ({ peak: 0 });
  },
  play: async ({ canvasElement, args }) => {
    await USBを選ぶ(canvasElement);
    await waitFor(() => expect(args.onStatus).toHaveBeenLastCalledWith("音が届いていません"));
  },
};

/** OS 側の加工が残っていれば、事実として出す（`REQ-6TJV2S`）。 */
export const OS側の加工が入っている: Story = {
  beforeEach: () => {
    マイク二つ({ processing: "VOICE_ISOLATION" });
  },
  play: async ({ canvasElement }) => {
    await USBを選ぶ(canvasElement);
    await waitFor(() => expect(canvasElement.textContent).toContain("声を強調する処理"));
  },
};

/** 開けなかった理由を出す。 */
export const 収録中は選び直せない: Story = {
  beforeEach: () => {
    マイク二つ({ recording: true });
  },
  play: async ({ canvasElement }) => {
    await USBを選ぶ(canvasElement);
    await expect(await within(canvasElement).findByRole("alert")).toHaveTextContent(
      "収録中はマイクを変えられない",
    );
  },
};

/** 保存先に残り全部は入らない。 あと何行録れるかを言う（`REQ-GF2NTS`）。 */
export const 空きが足りない: Story = {
  args: { deviceId: "builtin" as DeviceId, armed: true },
  beforeEach: () => {
    空きを答える({ remainingRows: 72, rowsThatFit: 31, sufficient: false });
  },
  play: async ({ canvasElement }) => {
    await USBを選ぶ(canvasElement);
    await expect(await within(canvasElement).findByRole("alert")).toHaveTextContent(
      "保存先の残りでは、あと 72 行のうち 31 行までしか録れません。",
    );
  },
};
