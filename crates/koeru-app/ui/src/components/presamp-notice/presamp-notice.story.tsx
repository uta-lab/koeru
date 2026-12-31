import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect, userEvent, waitFor, within } from "storybook/test";

import { ProjectSession } from "~/components/project-gate";
import { leaseOf, 開ける } from "~/components/project-gate/open.mock";
import { DismissProjectNoticeDocument, ProjectNoticesDocument } from "~/gql/graphql";
import { on } from "~/lib/graphql/bridge.mock";

import { PresampNotice } from ".";

const meta = {
  title: "部品/PresampNotice",
  component: PresampNotice,
  decorators: [
    (Story) => (
      <div className="w-160">
        <ProjectSession id="v1">{Story()}</ProjectSession>
      </div>
    ),
  ],
} satisfies Meta<typeof PresampNotice>;

export default meta;
type Story = StoryObj<typeof meta>;

const 知らせ = (keptAs: string | null) => {
  開ける();
  on(ProjectNoticesDocument).respond(() => ({
    project: {
      __typename: "Project",
      notices: keptAs === null ? [] : [{ kind: "RULES_FILE_RESTORED", keptAs }],
    },
  }));
};

/**
 * 戻したことと、書き換えられた中身の行き先を伝える（`DEC-99N2X1`）。
 *
 * 置き場所は出さない（`REQ-KW0AR4`）。 名前だけ。
 */
export const 戻した: Story = {
  beforeEach: () => 知らせ("presamp-1a2b3c4d.ini"),
  play: async ({ canvasElement }) => {
    await waitFor(() => expect(canvasElement.textContent).toContain("presamp-1a2b3c4d.ini"));
    await expect(canvasElement.textContent).not.toContain("/");
    await expect(canvasElement.querySelector("button")?.textContent).toBe("分かった");
  },
};

/** 読んだので下ろす。 送ったあと、知らせを読み直す。 */
export const 下ろす: Story = {
  beforeEach: () => {
    知らせ("presamp-1a2b3c4d.ini");
    on(DismissProjectNoticeDocument).respond(() => {
      知らせ(null);
      return { dismissProjectNotice: { outcome: { __typename: "ProjectNoticeDismissed" } } };
    });
  },
  play: async ({ canvasElement }) => {
    await userEvent.click(await within(canvasElement).findByRole("button", { name: "分かった" }));
    await waitFor(() => expect(canvasElement.textContent).toBe(""));
    await expect(on(DismissProjectNoticeDocument).sent()).toMatchObject([{ lease: leaseOf("v1") }]);
  },
};

/** 戻していなければ何も出さない。 */
export const 戻していない: Story = {
  beforeEach: () => 知らせ(null),
  play: async ({ canvasElement }) => {
    await waitFor(() => expect(on(ProjectNoticesDocument).sent()).toHaveLength(1));
    await expect(canvasElement.textContent).toBe("");
  },
};
