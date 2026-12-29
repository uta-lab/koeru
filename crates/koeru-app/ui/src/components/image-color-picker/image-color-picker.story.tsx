import type { Meta, StoryObj } from "@storybook/react-vite";
import { type ComponentProps, useState } from "react";
import { expect, fn, userEvent, within } from "storybook/test";

import { ImageColorPicker } from ".";

type Props = ComponentProps<typeof ImageColorPicker>;

/** 選びを story の中で持つ。 部品は値を制御されるので、無いと押しても変わらない。 */
const Picker = ({ value: initial, onValueChange, ...rest }: Props) => {
  const [value, setValue] = useState(initial);
  return (
    <ImageColorPicker
      {...rest}
      value={value}
      onValueChange={(next) => {
        setValue(next);
        onValueChange(next);
      }}
    />
  );
};

const meta = {
  title: "声/ImageColorPicker",
  component: ImageColorPicker,
  render: (args) => <Picker {...args} />,
  args: { value: null, onValueChange: fn() },
} satisfies Meta<typeof ImageColorPicker>;

export default meta;
type Story = StoryObj<typeof meta>;

/** 選んでいない。 声から作る色で塗っている。 */
export const 声から: Story = {
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    const pressed = canvas
      .getAllByRole("button")
      .filter((b) => b.getAttribute("aria-pressed") === "true");
    await expect(pressed).toHaveLength(0);
    await expect(canvas.getByText("声から")).toBeVisible();
  },
};

/** 選んでいる色をもう一度押すと、声から作る色へ戻る（`DEC-PLT-065`）。 */
export const 選んで戻す: Story = {
  args: { value: "teal" },
  play: async ({ args, canvasElement }) => {
    const canvas = within(canvasElement);
    const teal = canvas.getByRole("button", { name: /ティール/ });
    await expect(teal).toHaveAttribute("aria-pressed", "true");
    // 名前が戻し方を言う。
    await expect(teal).toHaveAccessibleName("ティール（もう一度押すと声の色に戻す）");

    await userEvent.click(canvas.getByRole("button", { name: "ピンク" }));
    await expect(args.onValueChange).toHaveBeenLastCalledWith("pink");
    await expect(canvas.getByText("ピンク")).toBeVisible();

    await userEvent.click(canvas.getByRole("button", { name: /ピンク/ }));
    await expect(args.onValueChange).toHaveBeenLastCalledWith(null);
    await expect(canvas.getByText("声から")).toBeVisible();
  },
};

/** 保存を待っているあいだ。 */
export const 保存中: Story = {
  args: { value: "violet", disabled: true },
};
