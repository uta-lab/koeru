import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect, waitFor } from "storybook/test";

import { PendingWork } from ".";
import { leaseOf } from "~/components/project-gate/open.mock";
import { JobQueueDocument } from "~/gql/graphql";
import { stream } from "~/lib/graphql/bridge.mock";

const 残り = (pending: number) => ({
  jobQueue: { __typename: "JobQueueCounts" as const, pending },
});

const meta = {
  title: "部品/PendingWork",
  component: PendingWork,
  args: { project: leaseOf("声") },
  decorators: [(Story) => <div className="w-96">{Story()}</div>],
} satisfies Meta<typeof PendingWork>;

export default meta;
type Story = StoryObj<typeof meta>;

/** 数は届くたびに替わる。 引きに行かない（`DEC-RM0QCP`）。 */
export const 待っている: Story = {
  beforeEach: () => stream(JobQueueDocument).starts(() => 残り(4)),
  play: async ({ canvasElement }) => {
    await waitFor(() => expect(canvasElement.textContent).toContain("残り 4 件"));
    await expect(stream(JobQueueDocument).running()).toEqual([{ lease: leaseOf("声") }]);
    stream(JobQueueDocument).push(残り(3));
    await waitFor(() => expect(canvasElement.textContent).toContain("残り 3 件"));
  },
};

export const 何も待っていない: Story = {
  beforeEach: () => stream(JobQueueDocument).starts(() => 残り(0)),
  play: async ({ canvasElement }) => {
    // 領域は常に置く。挿し込むと、支援技術が変化として拾えない。
    await expect(canvasElement.querySelector("[aria-live]")).not.toBeNull();
  },
};

/** 読めなくなったら、前の数を出したままにしない。 */
export const 読めなくなった: Story = {
  beforeEach: () => stream(JobQueueDocument).starts(() => 残り(2)),
  play: async ({ canvasElement }) => {
    await waitFor(() => expect(canvasElement.textContent).toContain("残り 2 件"));
    stream(JobQueueDocument).fail({ message: "想定外の失敗が起きた" });
    await waitFor(() => expect(canvasElement.textContent).not.toContain("残り"));
  },
};
