import type { Meta, StoryObj } from "@storybook/react-vite";
import { type ComponentProps, useState } from "react";
import { expect, fn, userEvent, waitFor, within } from "storybook/test";

import { ConfirmDialog } from ".";
import { Button } from "~/components/button";

type Props = ComponentProps<typeof ConfirmDialog>;

/** 開閉を story の中で持つ。 開くボタンも置き、閉じたあと焦点がどこへ戻るかを見る。 */
const Harness = ({ open: initial, onCancel, onConfirm, ...rest }: Props) => {
  const [open, setOpen] = useState(initial);
  return (
    <>
      <Button onClick={() => setOpen(true)}>開く</Button>
      <ConfirmDialog
        {...rest}
        open={open}
        onCancel={() => {
          setOpen(false);
          onCancel();
        }}
        onConfirm={() => {
          setOpen(false);
          onConfirm();
        }}
      />
    </>
  );
};

const meta = {
  title: "部品/ConfirmDialog",
  component: ConfirmDialog,
  render: (args) => <Harness {...args} />,
  args: {
    open: true,
    title: "Normal A3 CVVC を消しますか？",
    children: "録ったテイク 12 個も一緒に消えます。",
    confirmLabel: "消す",
    onConfirm: fn(),
    onCancel: fn(),
  },
} satisfies Meta<typeof ConfirmDialog>;

export default meta;
type Story = StoryObj<typeof meta>;

/** 開いた直後の焦点は「やめる」。 Enter を押し続けても消すほうへ進まない。 */
export const 開いている: Story = {
  play: async ({ canvasElement }) => {
    const dialog = within(canvasElement.ownerDocument.body).getByRole("dialog", {
      name: "Normal A3 CVVC を消しますか？",
    });
    await expect(within(dialog).getByRole("button", { name: "やめる" })).toHaveFocus();
  },
};

/**
 * Esc でやめられる。 Esc を `cancel` に変えるのはブラウザで、試験の合成キーはそこへ届かない。
 * 届いた先（`cancel`）を直接起こし、置く側の値で閉じることを見る。
 */
export const Escでやめる: Story = {
  play: async ({ args, canvasElement }) => {
    const body = within(canvasElement.ownerDocument.body);
    const dialog = await body.findByRole("dialog");
    dialog.dispatchEvent(new Event("cancel", { cancelable: true }));
    await expect(args.onCancel).toHaveBeenCalledOnce();
    await waitFor(() => expect(body.queryByRole("dialog")).toBeNull());
  },
};

/** 焦点の置かれた「やめる」を Enter で押してやめる。 */
export const キーボードでやめる: Story = {
  play: async ({ args, canvasElement }) => {
    const body = within(canvasElement.ownerDocument.body);
    await body.findByRole("dialog");
    await userEvent.keyboard("{Enter}");
    await expect(args.onCancel).toHaveBeenCalledOnce();
    await expect(args.onConfirm).not.toHaveBeenCalled();
  },
};

/** Tab で「消す」へ移り、Enter で確かめる。 */
export const キーボードで消す: Story = {
  play: async ({ args, canvasElement }) => {
    const body = within(canvasElement.ownerDocument.body);
    await body.findByRole("dialog");
    await userEvent.tab();
    await expect(body.getByRole("button", { name: "消す" })).toHaveFocus();
    await userEvent.keyboard("{Enter}");
    await expect(args.onConfirm).toHaveBeenCalledOnce();
  },
};
