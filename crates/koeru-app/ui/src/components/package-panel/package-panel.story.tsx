import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect, fn, mocked, waitFor } from "storybook/test";

import { PackagePanel } from ".";
import { ReviewPanel } from "~/components/review-panel";
import { api, type ReviewSummaryView } from "~/lib/ipc";
import type { RowId } from "~/lib/graphql/scalars";
import { type Readiness, ready as base, 配布の面, 開いた音源の中 } from "~/lib/distribution.mock";

const rows = [{ id: "s002", prompt: "か き く け こ" }];

const ready: Readiness = { ...base, fileCount: 12, aliasCount: 5 };

const S002 = "s002" as RowId;

/** 書き出せるかの答えを、この形にする。 */
const 答え = (over: Partial<Readiness>) => () => 配布の面({ readiness: { ...ready, ...over } });

const 面 = (canvasElement: HTMLElement) =>
  waitFor(() => expect(canvasElement.textContent).toContain("書き出す前に見ること"));

const meta = {
  title: "領域/PackagePanel",
  component: PackagePanel,
  args: { rows, onOpenRow: fn() },
  beforeEach: 答え({}),
  decorators: [
    開いた音源の中,
    (Story) => <div className="flex w-96 flex-col gap-5">{Story()}</div>,
  ],
} satisfies Meta<typeof PackagePanel>;

export default meta;
type Story = StoryObj<typeof meta>;

export const 引っかかるものが無い: Story = {
  play: async ({ canvasElement }) => {
    await 面(canvasElement);
    // 配ることを必須にしない（`REQ-CWYFK3`）。
    const text = canvasElement.textContent ?? "";
    for (const word of ["公開", "作者", "規約"]) {
      await expect(text).not.toContain(word);
    }
  },
};

export const 割れたテイクがある: Story = {
  beforeEach: 答え({
    materials: { nonNfcNames: [], clippedTakes: [{ row: S002, clippedRuns: 4 }] },
  }),
  play: async ({ canvasElement }) => {
    await 面(canvasElement);
    // 行 ID ではなく読み上げ文字列で指す（`REQ-VCSD03`）。
    await expect(canvasElement.textContent).not.toContain("s002");
    await expect(canvasElement.textContent).toContain("か き く け こ");
  },
};

export const 書き出せない名前がある: Story = {
  beforeEach: 答え({
    mayExport: false,
    materials: { nonNfcNames: ["が"], clippedTakes: [] },
  }),
  play: async ({ canvasElement }) => {
    await 面(canvasElement);
    await expect(canvasElement.textContent).toContain("この状態では書き出せません");
  },
};

export const 検証で止まっている: Story = {
  beforeEach: 答え({
    mayExport: false,
    findings: [
      {
        file: "s002.wav",
        alias: "か",
        row: S002,
        code: "package.duplicate_alias",
        detail: null,
      },
      {
        file: "s002.wav",
        alias: null,
        row: S002,
        code: "package.wrong_sample_rate",
        detail: "22050 Hz",
      },
    ],
  }),
  play: async ({ canvasElement }) => {
    await 面(canvasElement);
    // どこを直せばよいかまで出す（`REQ-96JNRE`）。種別だけで終わらせない。
    await expect(canvasElement.textContent).toContain("同じ呼び名が2つあります");
    await expect(canvasElement.textContent).toContain("22050 Hz");
    await expect(canvasElement.querySelectorAll("button").length).toBeGreaterThan(0);
  },
};

export const 録りきっていない: Story = {
  beforeEach: 答え({
    mayExport: false,
    // 足りない対象は音高ごとに並ぶ。同じ呼び名は1回だけ出す。
    missingTargets: ["き", "く", "け", "き"].map((renderedAlias) => ({ renderedAlias })),
  }),
  play: async ({ canvasElement }) => {
    await 面(canvasElement);
    // 全件並べる（`REQ-D0H2D5`）。数だけでは何を録れば済むのか分からない。
    await expect(canvasElement.textContent).toContain("まだ録れていない音が 3 あります");
    await expect(canvasElement.textContent).toContain("き、く、け");
  },
};

export const 見ておく音が残っている: Story = {
  beforeEach: 答え({ mayExport: false, settingsReviewed: false }),
  play: async ({ canvasElement }) => {
    await 面(canvasElement);
    // 出せない理由を必ず1つは出す（数えていない関門があると無言で止まる）。
    await expect(canvasElement.textContent).toContain("見ておく音が残っています");
    await expect(canvasElement.textContent).not.toContain("引っかかるものはありません");
  },
};

export const 必要な音の表が無い: Story = {
  beforeEach: 答え({ mayExport: false, requiredTableKnown: false }),
  play: async ({ canvasElement }) => {
    await 面(canvasElement);
    await expect(canvasElement.textContent).toContain("必要な音の一覧を、まだ持っていません");
  },
};

export const 書けない文字がある: Story = {
  beforeEach: 答え({
    mayExport: false,
    unencodable: [
      {
        place: "VOICE_NAME",
        label: null,
        chars: ["🎤"],
        suggestion: "こえる",
        row: null,
      },
      {
        place: "ALIAS",
        label: "か",
        chars: ["🎤"],
        suggestion: null,
        row: S002,
      },
    ],
  }),
  play: async ({ canvasElement }) => {
    await 面(canvasElement);
    // 置き換えず、代替案を出す（`REQ-1CK36H`）。
    await expect(canvasElement.textContent).toContain("こえる");
  },
};

const summary: ReviewSummaryView = {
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
};

/** 読む前の検証が直せない値を止めた。 先に出ていた確認の面も、止まった件数へ変わる。 */
export const 検証で止まった音を確認の面にも出す: Story = {
  render: (args) => (
    <>
      <ReviewPanel voiceId="11111111-1111-4111-8111-111111111111" />
      <PackagePanel {...args} />
    </>
  ),
  beforeEach: () => {
    配布の面({ readiness: { ...ready, mayExport: false, settingsReviewed: false } });
    mocked(api.reviewSummary).mockResolvedValue(summary);
    mocked(api.validateOtos).mockImplementation(async () => {
      mocked(api.reviewSummary).mockResolvedValue({
        ...summary,
        pending: 1,
        blocked: 1,
        may_export: false,
      });
      return [0, ["か"]];
    });
  },
  play: async ({ canvasElement }) => {
    await 面(canvasElement);
    await waitFor(() =>
      expect(canvasElement.textContent).toContain("切り出しが直せなかった音が 1 件"),
    );
    // 取り直しが自分へ戻ると、検証が止まらなくなる。
    await expect(api.validateOtos).toHaveBeenCalledTimes(1);
  },
};
