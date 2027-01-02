import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect, fn } from "storybook/test";

import { TakeGenerations, TakeGenerationsFragment } from ".";
import { makeFragmentData } from "~/gql";
import type { TakeValidity } from "~/gql/graphql";
import type { TakeId } from "~/lib/graphql/scalars";

const take = (generation: number, durationMs: number, validity: TakeValidity = "VALID") =>
  makeFragmentData(
    {
      __typename: "Take",
      id: String(generation) as TakeId,
      generation,
      durationMs,
      validity,
      recordedAt: "2026-09-21T18:24:00Z",
    },
    TakeGenerationsFragment,
  );

const takes = [take(1, 3020), take(2, 3100), take(3, 2940)];

const meta = {
  title: "領域/TakeGenerations",
  component: TakeGenerations,
  args: {
    takes,
    adoptedId: "2" as TakeId,
    shownId: "2" as TakeId,
    onShow: fn(),
    onAdopt: fn(),
    onRetake: fn(),
    busy: false,
  },
  decorators: [(Story) => <div className="w-80">{Story()}</div>],
} satisfies Meta<typeof TakeGenerations>;

export default meta;
type Story = StoryObj<typeof meta>;

export const 三回録った: Story = {
  play: async ({ canvasElement }) => {
    /*
     * 行 ID を読み上げに入れない（`Q-GF7EWF`、`REQ-VCSD03`）。
     * 切り替えても被覆が変わらないことを、その場に書く（`REQ-XZ0PTZ`）。
     */
    await expect(canvasElement.textContent).toContain("取れる音は変わりません");
    const labels = [...canvasElement.querySelectorAll("[aria-label]")].map((e) =>
      e.getAttribute("aria-label"),
    );
    await expect(labels.some((l) => l?.includes("s0") === true)).toBe(false);
  },
};

export const 使えない回がある: Story = {
  args: {
    takes: [...takes, take(4, 1200, "INVALIDATED_BY_DROPOUT"), take(5, 900, "INTERRUPTED")],
  },
  play: async ({ canvas }) => {
    // どちらも採れない。 理由は読み上げで分ける。
    await expect(canvas.getByRole("button", { name: /^4 回目/ })).toHaveAccessibleName(
      /音がとぎれているので\s*使えません$/,
    );
    await expect(canvas.getByRole("button", { name: /^5 回目/ })).toHaveAccessibleName(
      /途中でやめたので\s*使えません$/,
    );
    await expect(canvas.getAllByRole("button", { name: "これを使う" })).toHaveLength(2);
  },
};

export const 一回だけ: Story = {
  args: { takes: takes.slice(0, 1), adoptedId: "1" as TakeId, shownId: "1" as TakeId },
};

export const 収録中: Story = { args: { busy: true } };
