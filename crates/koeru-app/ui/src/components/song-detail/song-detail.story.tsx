import type { Meta, StoryObj } from "@storybook/react-vite";
import { fn } from "storybook/test";

import { SongDetail } from ".";
import { leaseOf } from "~/components/project-gate/open.mock";
import { makeFragmentData } from "~/gql";
import { SongDetail_SongFragmentDoc, SongPlanDocument, type SongPlanQuery } from "~/gql/graphql";
import { on } from "~/lib/graphql/bridge.mock";
import type { RowId, SongId } from "~/lib/graphql/scalars";

type Plan = NonNullable<
  Extract<SongPlanQuery["project"], { __typename: "Project" }>["repertoire"]["song"]
>["plan"];

const row = (id: string, prompt: string, moraCount: number): Plan["rows"][number] => ({
  id: id as RowId,
  prompt,
  moraCount,
});

const 段取り = (plan: Plan) => () => {
  on(SongPlanDocument).respond(() => ({
    project: { __typename: "Project", repertoire: { song: { plan } } },
  }));
};

const song = makeFragmentData(
  { id: "s2" as SongId, title: "さくらさくら" },
  SongDetail_SongFragmentDoc,
);

const meta = {
  title: "領域/SongDetail",
  component: SongDetail,
  args: { lease: leaseOf("v1"), song, onRecordFrom: fn() },
  decorators: [(Story) => <div className="w-96">{Story()}</div>],
} satisfies Meta<typeof SongDetail>;

export default meta;
type Story = StoryObj<typeof meta>;

export const あと三行: Story = {
  beforeEach: 段取り({
    rows: [
      row("s018", "ら り る れ ろ", 5),
      row("s019", "りゃ りゅ りょ", 3),
      row("s020", "わ を ん", 3),
    ],
    covers: 11,
    unreachable: 0,
    estimatedSeconds: 36,
  }),
};

export const 届かない音がある: Story = {
  beforeEach: 段取り({
    rows: [row("s018", "ら り る れ ろ", 5)],
    covers: 5,
    unreachable: 2,
    estimatedSeconds: 12,
  }),
};

export const 全部録れている: Story = {
  beforeEach: 段取り({ rows: [], covers: 0, unreachable: 0, estimatedSeconds: 0 }),
};
