import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect, fn, userEvent, waitFor, within } from "storybook/test";

import { VoiceSettings } from ".";
import { RenameProjectDocument } from "~/gql/graphql";
import { on } from "~/lib/graphql/bridge.mock";

const meta = {
  title: "領域/VoiceSettings",
  component: VoiceSettings,
  args: {
    id: "11111111-1111-4111-8111-111111111111",
    name: "ミナ",
    method: "single",
    rows: 21,
    onRenamed: fn(),
  },
  // 置く側の領域の中に入る部品なので、story でも同じ枠に入れて見る。
  decorators: [
    (Story) => (
      <div className="flex w-96 flex-col gap-3 rounded-xl border border-slate-7 bg-slate-2 p-5">
        {Story()}
      </div>
    ),
  ],
} satisfies Meta<typeof VoiceSettings>;

export default meta;
type Story = StoryObj<typeof meta>;

export const 名前を変える前: Story = {
  play: async ({ canvasElement }) => {
    // 変えていないうちは押せない。押しても何も起きない的を出さない。
    const button = [...canvasElement.querySelectorAll("button")].find(
      (b) => b.textContent === "名前を変える",
    );
    await expect(button?.hasAttribute("disabled")).toBe(true);
  },
};

export const 作り方が読めない: Story = { args: { method: null } };

const 名前を打って変える = async (canvasElement: HTMLElement) => {
  const canvas = within(canvasElement);
  const field = canvas.getByLabelText("名前");
  await userEvent.clear(field);
  await userEvent.type(field, "みなも");
  await userEvent.click(canvas.getByRole("button", { name: "名前を変える" }));
};

export const 名前を変えた: Story = {
  beforeEach: () => {
    on(RenameProjectDocument).respond(() => ({
      renameProject: { outcome: { __typename: "ProjectRenamed" } },
    }));
  },
  play: async ({ args, canvasElement }) => {
    await 名前を打って変える(canvasElement);
    await waitFor(() => expect(args.onRenamed).toHaveBeenCalledWith("みなも"));
    await expect(on(RenameProjectDocument).sent()).toMatchObject([
      { project: args.id, displayName: "みなも" },
    ]);
  },
};

/** 変えられなかった理由をその場に出す。 名前は前のまま。 */
export const 名前を変えられなかった: Story = {
  beforeEach: () => {
    on(RenameProjectDocument).respond(() => ({
      renameProject: {
        outcome: { __typename: "ReferenceNotFound", message: "その声が見つからない" },
      },
    }));
  },
  play: async ({ args, canvasElement }) => {
    await 名前を打って変える(canvasElement);
    await expect(await within(canvasElement).findByRole("alert")).toHaveTextContent(
      "その声が見つからない",
    );
    await expect(args.onRenamed).not.toHaveBeenCalled();
  },
};
