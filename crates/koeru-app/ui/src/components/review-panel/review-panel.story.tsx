import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect, userEvent, waitFor } from "storybook/test";

import { ReviewPanel } from ".";
import { 開ける } from "~/components/project-gate/open.mock";
import {
  ConfirmPendingEntriesDocument,
  EndEditingDocument,
  ExportSettingsFileDocument,
  SwitchReviewModeDocument,
} from "~/gql/graphql";
import { 開いた音源の中 } from "~/lib/distribution.mock";
import { on } from "~/lib/graphql/bridge.mock";
import type { EditingSessionId, Revision } from "~/lib/graphql/scalars";
import { 確認の進み具合を答える, 編集できる } from "~/lib/review.mock";

/** その要約を返させる。既定は「呼ばれたら待ち続ける」なので、毎回置く。 */
const summary = (over: Parameters<typeof 確認の進み具合を答える>[0] = {}) => {
  開ける();
  確認の進み具合を答える({ pending: 12, estimatedSeconds: 120, mayExport: false, ...over });
};

const 押せる = (canvasElement: HTMLElement, name: string) =>
  waitFor(() => {
    const found = [...canvasElement.querySelectorAll("button")].find((b) => b.textContent === name);
    if (found === undefined || found.disabled) throw new Error("まだ押せない");
    return found;
  });

const meta = {
  title: "領域/ReviewPanel",
  component: ReviewPanel,
  decorators: [
    開いた音源の中,
    (Story) => <div className="flex w-160 flex-col gap-5">{Story()}</div>,
  ],
} satisfies Meta<typeof ReviewPanel>;

export default meta;
type Story = StoryObj<typeof meta>;

export const 上限の中: Story = {
  beforeEach: () => summary(),
  play: async ({ canvasElement }) => {
    await waitFor(() => expect(canvasElement.textContent).toContain("2 分"));
    // 超えていないうちは切り替えを出さない（`INV-PA4P17`）。
    await expect(canvasElement.textContent).not.toContain("まとめて確認する");
  },
};

export const 上限を超えた: Story = {
  beforeEach: () => summary({ pending: 48, estimatedSeconds: 480, exceedsBudget: true }),
  play: async ({ canvasElement }) => {
    await waitFor(() => expect(canvasElement.textContent).toContain("まとめて確認する"));
  },
};

export const まとめて確認へ切り替えたあと: Story = {
  beforeEach: () =>
    summary({ mode: "BATCH", pending: 48, estimatedSeconds: 480, exceedsBudget: true }),
  play: async ({ canvasElement }) => {
    await waitFor(() => expect(canvasElement.textContent).toContain("残りをまとめて確認する"));
  },
};

/** 個別確認をやめられなかった理由を出す。 */
export const 個別確認をやめられない: Story = {
  beforeEach: () => {
    summary({ pending: 48, estimatedSeconds: 480, exceedsBudget: true });
    on(SwitchReviewModeDocument).respond(() => ({
      switchReviewMode: {
        outcome: { __typename: "ActionRejected", message: "確認の上限を超えていない" },
      },
    }));
  },
  play: async ({ canvasElement }) => {
    await userEvent.click(await 押せる(canvasElement, "録り直しをすすめてもらう"));
    await waitFor(() => expect(canvasElement.textContent).toContain("確認の上限を超えていない"));
    await expect(on(SwitchReviewModeDocument).sent()).toMatchObject([{ mode: "SUGGEST_RERECORD" }]);
  },
};

/**
 * まとめて確定する。 読んでから送るまでに版が進んだら、読み直して1回だけ送り直す。
 * 区間は、衝突しても1つで済ませて閉じる（`DEC-VGD9QK`）。
 */
export const 残りをまとめて確定する: Story = {
  beforeEach: () => {
    summary({ mode: "BATCH", pending: 48, estimatedSeconds: 480, exceedsBudget: true });
    編集できる();
    on(ConfirmPendingEntriesDocument).respond(({ baseRevision }) => {
      if (baseRevision === "1") {
        確認の進み具合を答える({ mode: "BATCH", pending: 48 }, "2" as Revision);
        return {
          confirmPendingEntries: {
            outcome: { __typename: "RevisionConflict", message: "読んだあとに中身が変わった" },
          },
        };
      }
      確認の進み具合を答える({ mode: "BATCH" }, "3" as Revision);
      return { confirmPendingEntries: { outcome: { __typename: "PendingEntriesConfirmed" } } };
    });
  },
  play: async ({ canvasElement }) => {
    await userEvent.click(await 押せる(canvasElement, "残りをまとめて確認する"));
    await waitFor(() =>
      expect(canvasElement.textContent).toContain("確認の済んでいない音はありません"),
    );
    await expect(canvasElement.textContent).not.toContain("読んだあとに中身が変わった");
    const session = "session" as EditingSessionId;
    const sent = on(ConfirmPendingEntriesDocument).sent();
    await expect(sent).toMatchObject([
      { session, baseRevision: "1" },
      { session, baseRevision: "2" },
    ]);
    // 中身の違う指示なので、同じ名前では送らない。
    await expect(sent[0]?.operationId).not.toBe(sent[1]?.operationId);
    await expect(on(EndEditingDocument).sent()).toMatchObject([{ session }]);
  },
};

export const 直せない違反がある: Story = {
  beforeEach: () => summary({ pending: 3, blocked: 2, estimatedSeconds: 30 }),
  play: async ({ canvasElement }) => {
    await waitFor(() => expect(canvasElement.textContent).toContain("録り直すと直ります"));
  },
};

export const 確認が済んだ: Story = {
  beforeEach: () => summary({ pending: 0, estimatedSeconds: 0, mayExport: true }),
  play: async ({ canvasElement }) => {
    // 済んでいれば書き出せる（`INV-4Q5G7H` の裏）。
    await waitFor(async () => {
      const button = [...canvasElement.querySelectorAll("button")].find((b) =>
        b.textContent?.includes("書き出す"),
      );
      await expect(button?.disabled).toBe(false);
    });
  },
};

export const 確認が残っている間は書き出せない: Story = {
  beforeEach: () => summary(),
  play: async ({ canvasElement }) => {
    await waitFor(async () => {
      const button = [...canvasElement.querySelectorAll("button")].find((b) =>
        b.textContent?.includes("書き出す"),
      );
      await expect(button?.disabled).toBe(true);
    });
  },
};

export const 発声が見つからなかった行がある: Story = {
  beforeEach: () => summary({ pending: 0, estimatedSeconds: 0, missing: 2 }),
  play: async ({ canvasElement }) => {
    await waitFor(() => expect(canvasElement.textContent).toContain("録り直すまで書き出せません"));
    // キューは空でも書き出させない（`INV-4Q5G7H` の趣旨）。
    const button = [...canvasElement.querySelectorAll("button")].find((b) =>
      b.textContent?.includes("書き出す"),
    );
    await expect(button?.disabled).toBe(true);
  },
};

export const 録り直しを待っている音がある: Story = {
  beforeEach: () => summary({ pending: 0, estimatedSeconds: 0, unestimated: 2 }),
  play: async ({ canvasElement }) => {
    await waitFor(() => expect(canvasElement.textContent).toContain("録り直しを待っている音"));
    // 上で「済んでいない音はありません」と言わない。
    await expect(canvasElement.textContent).not.toContain("済んでいない音はありません");
    /*
      件数から組み立て直さない。 `pending` は未推定を数えないので、
      ここで組み立てると「済んだ」と出して押させ、押すと断られる。
    */
    const button = [...canvasElement.querySelectorAll("button")].find((b) =>
      b.textContent?.includes("書き出す"),
    );
    await expect(button?.disabled).toBe(true);
  },
};

export const 文字コードを選べる: Story = {
  beforeEach: () => summary({ pending: 0, estimatedSeconds: 0, mayExport: true }),
  play: async ({ canvasElement }) => {
    // 固定にすると、CP932 で表せない名前が1つあるだけで書き出せなくなる（`REQ-6H4HS6`）。
    const chips = await waitFor(() => {
      const found = [...canvasElement.querySelectorAll("button")].filter(
        (b) => b.textContent === "Shift-JIS" || b.textContent === "UTF-8",
      );
      if (found.length !== 2) throw new Error("まだ出ていない");
      return found;
    });
    const jis = chips.find((c) => c.textContent === "Shift-JIS");
    const utf = chips.find((c) => c.textContent === "UTF-8");
    // 既定は UTAU 本体互換の側。選択は `aria-pressed` で言う。
    await expect(jis?.getAttribute("aria-pressed")).toBe("true");
    await expect(utf?.getAttribute("aria-pressed")).toBe("false");
    if (utf !== undefined) await userEvent.click(utf);
    await waitFor(() => expect(utf?.getAttribute("aria-pressed")).toBe("true"));
  },
};

export const 別の回と同じ名前の音がある: Story = {
  beforeEach: () => summary({ pending: 0, estimatedSeconds: 0, conflicting: 2 }),
  play: async ({ canvasElement }) => {
    await waitFor(() => expect(canvasElement.textContent).toContain("別の回と同じ名前の音"));
    // キューが片方を落とすので、確認が空でも書き出させない。
    await expect(canvasElement.textContent).not.toContain("済んでいない音はありません");
  },
};

export const 原音設定を書き出した: Story = {
  beforeEach: () => {
    summary({ pending: 0, estimatedSeconds: 0, mayExport: true });
    on(ExportSettingsFileDocument).respond(() => ({
      exportSettingsFile: { outcome: { __typename: "SettingsFileExported" } },
    }));
  },
  play: async ({ canvasElement }) => {
    await userEvent.click(await 押せる(canvasElement, "原音設定を書き出す"));
    await waitFor(() => expect(canvasElement.textContent).toContain("書き出しました。"));
    await expect(on(ExportSettingsFileDocument).sent()[0]?.encoding).toBe("CP932");
  },
};

export const 書き出し済み: Story = {
  // 済んでいないものが無いのに書き出せないのは、もう書き出したとき。
  beforeEach: () => summary({ pending: 0, estimatedSeconds: 0, mayExport: false }),
  play: async ({ canvasElement }) => {
    const button = await waitFor(() => {
      const found = [...canvasElement.querySelectorAll("button")].find(
        (b) => b.textContent === "書き出し済み",
      );
      if (found === undefined) throw new Error("まだ出ていない");
      return found;
    });
    await expect(button.disabled).toBe(true);
  },
};

export const 確認が空にならない作り方: Story = {
  beforeEach: () => summary({ allowsSkipping: true }),
  play: async ({ canvasElement }) => {
    await waitFor(() => expect(canvasElement.textContent).toContain("まとめて引き受けて"));
  },
};
