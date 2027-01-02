import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect, fn, within } from "storybook/test";

import { ItemList, ItemListFragment } from ".";
import { makeFragmentData } from "~/gql";
import type { RowId } from "~/lib/graphql/scalars";

const ROWS = [
  ["s001", "あ い う え お", 2],
  ["s002", "か き く け こ", 1],
  ["s003", "が ぎ ぐ げ ご", 1],
  ["s004", "さ し す せ そ", 0],
  ["s005", "ざ じ ず ぜ ぞ", 0],
] as const;

const row = (id: string, prompt: string, takes: number) =>
  makeFragmentData(
    {
      __typename: "RecordingRow",
      id: id as RowId,
      prompt,
      unitCount: prompt.split(" ").length,
      taken: { __typename: "TakePage", total: takes },
    },
    ItemListFragment,
  );

const rows = ROWS.map(([id, prompt, takes]) => row(id, prompt, takes));

const meta = {
  title: "領域/ItemList",
  component: ItemList,
  args: { rows, nextRowId: "s004" as RowId, pendingRowIds: [], onOpen: fn() },
} satisfies Meta<typeof ItemList>;

export default meta;
type Story = StoryObj<typeof meta>;

export const 途中まで録れている: Story = {
  play: async ({ canvasElement }) => {
    /*
     * 行 ID を出さない（`Q-GF7EWF`、`REQ-VCSD03`）。
     * 見える字にも、読み上げの名前にも入れない。
     */
    await expect(canvasElement.textContent).not.toContain("s001");
    const labels = [...canvasElement.querySelectorAll("[aria-label]")].map((e) =>
      e.getAttribute("aria-label"),
    );
    await expect(labels.some((l) => l?.includes("s001") === true)).toBe(false);
  },
};

export const 一つも録っていない: Story = {
  args: { rows: ROWS.map(([id, prompt]) => row(id, prompt, 0)), nextRowId: "s001" as RowId },
};

export const 確認待ちがある: Story = {
  args: { pendingRowIds: ["s001", "s003"] },
  play: async ({ canvasElement }) => {
    // 色だけで言わない。語も並べる（`docs/reports/ux/direction.md`）。
    await expect(canvasElement.textContent).toContain("確認待ち");
    const list = within(within(canvasElement).getByRole("list"));
    await expect(list.getAllByRole("button", { name: /確認待ち/ })).toHaveLength(2);
  },
};

export const 全部録れている: Story = {
  args: { rows: ROWS.map(([id, prompt]) => row(id, prompt, 1)), nextRowId: null },
};
