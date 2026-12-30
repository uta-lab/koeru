import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect, fn, userEvent, within } from "storybook/test";

import { PortraitSlot } from ".";

/** 縦長の絵。 切り抜かずに縮めることを見る。 */
const TALL =
  "data:image/svg+xml;utf8," +
  encodeURIComponent(
    '<svg xmlns="http://www.w3.org/2000/svg" width="60" height="120"><rect width="60" height="120" fill="#7c6"/><circle cx="30" cy="30" r="18" fill="#fff"/></svg>',
  );

const meta = {
  title: "声/PortraitSlot",
  component: PortraitSlot,
  args: { image: null, onFile: fn(), onClear: fn() },
} satisfies Meta<typeof PortraitSlot>;

export default meta;
type Story = StoryObj<typeof meta>;

export const 画像なし: Story = {
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    await expect(canvas.getByRole("button", { name: "立ち絵を置く" })).toBeEnabled();
    await expect(canvas.queryByRole("button", { name: "立ち絵を外す" })).toBeNull();
  },
};

export const 画像あり: Story = {
  args: { image: TALL },
  play: async ({ args, canvasElement }) => {
    const canvas = within(canvasElement);
    await expect(canvas.getByRole("button", { name: "立ち絵を置き換える" })).toBeEnabled();
    await userEvent.click(canvas.getByRole("button", { name: "立ち絵を外す" }));
    await expect(args.onClear).toHaveBeenCalledOnce();
  },
};

export const 保存中: Story = {
  args: { image: TALL, busy: true },
};
