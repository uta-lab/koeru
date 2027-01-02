import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect, waitFor, within } from "storybook/test";

import { CommitExportDocument, PrepareExportDocument } from "~/gql/graphql";
import { on } from "~/lib/graphql/bridge.mock";
import type { ExportPlanId, ReleaseId } from "~/lib/graphql/scalars";
import { 配布の面, 開いた音源の中 } from "~/lib/distribution.mock";

import { DowngradeNotice } from ".";

const meta = {
  title: "部品/DowngradeNotice",
  component: DowngradeNotice,
  beforeEach: () => 配布の面(),
  decorators: [開いた音源の中],
} satisfies Meta<typeof DowngradeNotice>;

export default meta;
type Story = StoryObj<typeof meta>;

/**
 * 容量を書き出し前に出す（`REQ-Z29XFW`）。
 *
 * **素材の由来は出さない**（`DEC-7RA3B1`）。 跨いだ収録セッションの数や
 * 期間から読めるのは「声が揃っていないかもしれない」だけで、
 * 検知しないと言いながら判断材料を置くことになる。
 */
export const 単独音へ降りられる: Story = {
  args: {
    downgrades: [{ method: "SINGLE", duplicatedBytes: 288_358_400 }],
  },
  play: async ({ canvasElement }) => {
    await waitFor(() => expect(canvasElement.querySelector("button")).not.toBeNull());
    // 「oto.ini 1ファイル分」ではないことが、容量の数で分かる。
    await expect(canvasElement.textContent).toContain("約 275 MB");
    // 声質に関与しない。推測材料も置かない。
    await expect(canvasElement.textContent).not.toContain("録った回");
    await expect(canvasElement.textContent).not.toContain("声の揃い");
    // 「出せます」と書いたら、出す口も置く（`REQ-Z29XFW`）。
    await expect(canvasElement.querySelector("button")?.textContent).toContain("単独音");
  },
};

/** 出したあとは、置き場所へ行ける（`REQ-KW0AR4`）。 */
export const 書き出したあと: Story = {
  args: {
    downgrades: [{ method: "SINGLE", duplicatedBytes: 288_358_400 }],
  },
  beforeEach: () => {
    配布の面();
    on(PrepareExportDocument).respond(() => ({
      prepareExport: {
        outcome: {
          __typename: "ExportPrepared",
          plan: { id: "plan-1" as ExportPlanId, normalizedNames: 0 },
        },
      },
    }));
    on(CommitExportDocument).respond(() => ({
      commitExport: {
        outcome: {
          __typename: "ReleasePublished",
          release: { id: "3" as ReleaseId, archiveName: "000003-v1-single.zip" },
        },
      },
    }));
  },
  play: async ({ canvasElement, userEvent }) => {
    await userEvent.click(
      await within(canvasElement).findByRole("button", { name: "単独音でつくる" }),
    );
    // 独立した ZIP になる（`REQ-T5MVAR`）。名前が元と違うことが見える。
    await waitFor(() => expect(canvasElement.textContent).toContain("000003-v1-single.zip"));
    // 指した作り方で出す。
    await expect(on(PrepareExportDocument).sent()[0]?.method).toBe("SINGLE");
  },
};

/** 降りられる先が無ければ、何も置かない。 */
export const 降りられない: Story = {
  args: { downgrades: [] },
  play: async ({ canvasElement }) => {
    await waitFor(() => expect(canvasElement.textContent?.trim()).toBe(""));
  },
};
