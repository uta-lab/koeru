import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect, mocked, waitFor, within } from "storybook/test";

import { ReleaseList } from ".";
import type { ReleaseId } from "~/lib/graphql/scalars";
import { host } from "~/lib/host";
import { 配布の面, 開いた音源の中 } from "~/lib/distribution.mock";

const meta = {
  title: "領域/ReleaseList",
  component: ReleaseList,
  beforeEach: () => 配布の面(),
  decorators: [
    開いた音源の中,
    (Story) => <div className="flex w-72 flex-col gap-3">{Story()}</div>,
  ],
} satisfies Meta<typeof ReleaseList>;

export default meta;
type Story = StoryObj<typeof meta>;

export const つくったものがある: Story = {
  beforeEach: () => {
    配布の面({
      releases: [
        {
          id: "2" as ReleaseId,
          version: "v1.1",
          aliasCount: 102,
          archiveName: "000002-v1.1.zip",
          releasedAt: "2026-09-18T09:20:00Z",
        },
        {
          id: "1" as ReleaseId,
          version: "",
          aliasCount: 96,
          archiveName: "000001-v1.0.zip",
          releasedAt: "2026-09-12T18:04:00Z",
        },
      ],
    });
    mocked(host.revealRelease).mockResolvedValue(null);
  },
  play: async ({ canvasElement, userEvent }) => {
    const buttons = await within(canvasElement).findAllByRole("button");
    // 場所は出さない（`REQ-KW0AR4`）。名前だけを出し、置き場所は的で開かせる。
    await expect(canvasElement.textContent).not.toContain("/");
    await expect(buttons.length).toBe(2);
    // 本人が付けた札を出す。空なら、空だと言う。
    await expect(canvasElement.textContent).toContain("v1.1");
    await expect(canvasElement.textContent).toContain("呼び名なし");
    // 渡すのは記録の識別子だけ。
    await userEvent.click(buttons[0] as HTMLElement);
    await waitFor(() => expect(host.revealRelease).toHaveBeenCalledWith("2"));
  },
};

/** 断りは `Error` ではなく、Rust の失敗の形のまま投げられる。 */
export const 置き場所を開けないと理由を言う: Story = {
  beforeEach: () => {
    配布の面({
      releases: [
        {
          id: "1" as ReleaseId,
          version: "v1.0",
          aliasCount: 96,
          archiveName: "000001-v1.0.zip",
          releasedAt: "2026-09-12T18:04:00Z",
        },
      ],
    });
    mocked(host.revealRelease).mockRejectedValue({
      code: "package.archive_missing",
      class: "rejected",
      outcome: "not_committed",
      action: "meet_condition",
      message: "その配り物が見つからない",
    });
  },
  play: async ({ canvasElement, userEvent }) => {
    await userEvent.click(await within(canvasElement).findByRole("button"));
    await expect(await within(canvasElement).findByRole("alert")).toHaveTextContent(
      "その配り物が見つからない",
    );
  },
};

export const まだつくっていない: Story = {
  play: async ({ canvasElement }) => {
    await waitFor(() => expect(canvasElement.textContent).toContain("まだ作っていません"));
  },
};
