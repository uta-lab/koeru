import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect, userEvent, waitFor, within } from "storybook/test";

import { TakeScreen } from ".";
import { leaseOf, 開ける } from "~/components/project-gate/open.mock";
import {
  AdoptTakeDocument,
  ConfirmEntryDocument,
  RequestRetakeDocument,
  ReviewQueueDocument,
  RevertBoundaryDocument,
  TakeCutsDocument,
} from "~/gql/graphql";
import { on } from "~/lib/graphql/bridge.mock";
import type { Revision, TakeId } from "~/lib/graphql/scalars";
import { テイク, 五つの山, 波形を答える, 行, 行を答える } from "~/lib/recording.mock";
import {
  切り出し,
  切り出しを答える,
  確認の列を答える,
  確認の進み具合を答える,
  確認の音,
  編集できる,
} from "~/lib/review.mock";
import type { Cut } from "~/lib/review";
import { withRouter } from "~/lib/story-router";

const ID = "11111111-1111-4111-8111-111111111111";

const cuts = 切り出し(["か", "き", "く", "け", "こ"]);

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
  確認の進み具合を答える();
  確認の列を答える();

  切り出しを答える(cuts);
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

/** 採用している回の1音目が確認を待っている。 */
const 一音目を待つ = (shown = cuts) => {
  台帳();
  切り出しを答える(shown);
  確認の列を答える(
    shown.map((cut, i) =>
      i === 0
        ? 確認の音("s002", cut, "IN_QUEUE", "PRIOR")
        : 確認の音("s002", cut, "AUTO_CONFIRMED"),
    ),
  );
  編集できる();
};

const [first] = cuts as [Cut, ...Cut[]];

/** 見ている音を確定すると、確認の列を取り直す（`OBL-ACQ1GX`）。 */
export const 見ている音を確かめる: Story = {
  render: () => withRouter(<TakeScreen />, `/take?id=${ID}&row=s002`),
  beforeEach: () => {
    一音目を待つ();
    on(ConfirmEntryDocument).respond(() => {
      確認の列を答える(cuts.map((cut) => 確認の音("s002", cut, "AUTO_CONFIRMED")));
      return { confirmEntry: { outcome: { __typename: "EntryConfirmed" } } };
    });
  },
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    await expect(await canvas.findByText("ほかの回と切り方が違います")).toBeVisible();
    await userEvent.click(await canvas.findByRole("button", { name: "これでよい" }));
    await expect(await canvas.findByText("この音は確認が済んでいます。")).toBeVisible();
    await expect(on(ConfirmEntryDocument).sent()).toMatchObject([
      { lease: leaseOf(ID), session: "session", baseRevision: "1", entry: first.id },
    ]);
  },
};

/** 見ているあいだに推定し直されていたら、見ていない値は確定しない。 */
export const 確かめる前に切り出しが変わった: Story = {
  render: () => withRouter(<TakeScreen />, `/take?id=${ID}&row=s002`),
  beforeEach: () => 一音目を待つ(),
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    const confirm = await canvas.findByRole("button", { name: "これでよい" });
    await expect(await canvas.findByText("0.120 秒")).toBeVisible();
    切り出しを答える(
      cuts.map((cut) => ({ ...cut, at: { ...cut.at, OFFSET: cut.at.OFFSET + 30 } })),
      "2" as Revision,
    );
    await userEvent.click(confirm);
    await expect(await canvas.findByRole("alert")).toHaveTextContent(
      "この音の切り出しが変わりました",
    );
    // 変わったあとの値を出す。
    await expect(await canvas.findByText("0.150 秒")).toBeVisible();
    await expect(on(ConfirmEntryDocument).sent()).toHaveLength(0);
  },
};

/** 固定を解けなかった理由を出す（`OBL-1KF4J4`）。 */
export const 自動に戻せない: Story = {
  render: () => withRouter(<TakeScreen />, `/take?id=${ID}&row=s002`),
  beforeEach: () => {
    一音目を待つ([{ ...first, pinned: ["CONSONANT"] }, ...cuts.slice(1)]);
    on(RevertBoundaryDocument).respond(() => ({
      revertBoundary: { outcome: { __typename: "ActionRejected", message: "固定されていない" } },
    }));
  },
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    await userEvent.click(await canvas.findByRole("button", { name: "自動に戻す" }));
    await expect(await canvas.findByRole("alert")).toHaveTextContent("固定されていない");
    await expect(on(RevertBoundaryDocument).sent()).toMatchObject([
      { session: "session", entry: first.id, slot: "CONSONANT" },
    ]);
  },
};

/** 録り直しへ回せなければ、この面に留まって理由を出す（`OBL-8XMT2S`）。 */
export const 録り直しへ回せない: Story = {
  render: () => withRouter(<TakeScreen />, `/take?id=${ID}&row=s002`),
  beforeEach: () => {
    一音目を待つ();
    on(RequestRetakeDocument).respond(() => ({
      requestRetake: { outcome: { __typename: "ActionRejected", message: "書き出し済み" } },
    }));
  },
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    await canvas.findByRole("button", { name: "これでよい" });
    const retakes = await canvas.findAllByRole("button", { name: "録り直す" });
    await userEvent.click(retakes.at(-1) as HTMLElement);
    await expect(await canvas.findByRole("alert")).toHaveTextContent("書き出し済み");
    await expect(on(RequestRetakeDocument).sent()).toMatchObject([{ entry: first.id }]);
  },
};

/** 確認を読めなくても、録った回は聴いて選べる。 */
export const 確認を読めない: Story = {
  render: () => withRouter(<TakeScreen />, `/take?id=${ID}&row=s002`),
  beforeEach: () => {
    台帳();
    on(ReviewQueueDocument).fail({ message: "保存された内容が壊れていて、読めません。" });
  },
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    await expect(await canvas.findByRole("alert")).toHaveTextContent(
      "保存された内容が壊れていて、読めません。",
    );
    await expect(await canvas.findByRole("button", { name: "録った音を聴く" })).toBeEnabled();
    await expect(canvasElement.textContent).not.toContain("切り出しはまだありません");
  },
};

/** 切り出しを読めない回を、音が取れなかった回とは言わない。 鳴らすことはできる。 */
export const 切り出しを読めない: Story = {
  render: () => withRouter(<TakeScreen />, `/take?id=${ID}&row=s002`),
  beforeEach: () => {
    台帳();
    on(TakeCutsDocument).fail({ message: "保存された内容が壊れていて、読めません。" });
    on(ReviewQueueDocument).fail({ message: "保存された内容が壊れていて、読めません。" });
  },
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    await expect(await canvas.findByRole("alert")).toHaveTextContent(
      "保存された内容が壊れていて、読めません。",
    );
    await expect(canvasElement.textContent).not.toContain("0 音");
    await expect(canvasElement.textContent).not.toContain("音が取れませんでした");
    await expect(await canvas.findByRole("button", { name: "歌わせる" })).toBeEnabled();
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
