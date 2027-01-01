import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect, mocked, userEvent, waitFor, within } from "storybook/test";

import { TakeScreen } from ".";
import { leaseOf, 開ける } from "~/components/project-gate/open.mock";
import { AdoptTakeDocument } from "~/gql/graphql";
import { on } from "~/lib/graphql/bridge.mock";
import type { Revision, TakeId } from "~/lib/graphql/scalars";
import { api } from "~/lib/ipc";
import type { OtoView } from "~/lib/ipc";
import { テイク, 五つの山, 波形を答える, 行, 行を答える } from "~/lib/recording.mock";
import { withRouter } from "~/lib/story-router";

const ID = "11111111-1111-4111-8111-111111111111";

const otos: OtoView[] = ["か", "き", "く", "け", "こ"].map((alias, i) => ({
  alias,
  offset_ms: 120 + i * 600,
  consonant_ms: 92,
  cutoff_ms: -420,
  preutterance_ms: 152,
  overlap_ms: 48,
}));

const ADOPTED = "11" as TakeId;

const rows = [
  行("s001", "あ い う え お", { takes: [テイク(9, 1, { durationMs: 2900 })] }),
  行("s002", "か き く け こ", {
    takes: [
      テイク(10, 1, { durationMs: 3020 }),
      テイク(11, 2),
      テイク(12, 3, { durationMs: 2940 }),
    ],
    adopted: ADOPTED,
  }),
  行("s003", "さ し す せ そ"),
];

const 台帳 = () => {
  開ける();
  行を答える(rows);
  // 確認キュー（`REQ-585TAP`）。既定は「見るものが無い」。
  mocked(api.reviewSummary).mockResolvedValue({
    mode: "individual",
    pending: 0,
    blocked: 0,
    estimated_seconds: 0,
    budget_seconds: 300,
    exceeds_budget: false,
    missing: 0,
    conflicting: 0,
    unestimated: 0,
    may_export: true,
    allows_skipping: false,
    reach: "reach.undeclared",
    exported: false,
  });
  mocked(api.reviewQueue).mockResolvedValue([]);

  mocked(api.otosOfTake).mockResolvedValue(otos);
  // 大きさは波形から測る。 いちばん大きいところを 71% にする。
  波形を答える(() => 五つの山.map(([low, high]) => [low * 0.71, high * 0.71]));
};

const meta = {
  title: "画面/TakeScreen",
  component: TakeScreen,
  parameters: { layout: "fullscreen" },
  beforeEach: 台帳,
} satisfies Meta<typeof TakeScreen>;

export default meta;
type Story = StoryObj<typeof meta>;

export const 三回録った行: Story = {
  render: () => withRouter(<TakeScreen />, `/take?id=${ID}&row=s002`),
  play: async ({ canvasElement }) => {
    // 描けたことを先に確かめる。無いものを数える検査は、失敗の面でも通る。
    await waitFor(() => expect(canvasElement.textContent).toContain("録った回"));
    // 行 ID を面に出さない（`Q-GF7EWF`、`REQ-VCSD03`）。
    await expect(canvasElement.textContent).not.toContain("s002");
  },
};

/**
 * 採用を切り替える（`REQ-XZ0PTZ`）。 送る版は、画面を開いたときのものではなく
 * 押したあとに読んだもの。 マイクを開くだけでも版は進む。
 */
export const 採用を切り替える: Story = {
  render: () => withRouter(<TakeScreen />, `/take?id=${ID}&row=s002`),
  beforeEach: () => {
    台帳();
    on(AdoptTakeDocument).respond(() => ({
      adoptTake: {
        outcome: { __typename: "RevisionConflict", message: "ほかの変更が先に入りました。" },
      },
    }));
  },
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    const [adopt] = await canvas.findAllByRole("button", { name: /使う/ });
    行を答える(rows, "7" as Revision);
    await userEvent.click(adopt as HTMLElement);
    // 断られた理由を出す。
    await expect(await canvas.findByRole("alert")).toHaveTextContent(
      "ほかの変更が先に入りました。",
    );
    await expect(on(AdoptTakeDocument).sent()).toMatchObject([
      { lease: leaseOf(ID), row: "s002", baseRevision: "7" },
      { lease: leaseOf(ID), row: "s002", baseRevision: "7" },
    ]);
  },
};

export const まだ録っていない行: Story = {
  render: () => withRouter(<TakeScreen />, `/take?id=${ID}&row=s003`),
  play: async ({ canvasElement }) => {
    await waitFor(() => expect(canvasElement.textContent).toContain("まだ録っていません"));
  },
};

export const どの回か分からない: Story = {
  render: () => withRouter(<TakeScreen />, "/take"),
  play: async ({ canvasElement }) => {
    await expect(canvasElement.textContent).toContain("声へ戻る");
  },
};
