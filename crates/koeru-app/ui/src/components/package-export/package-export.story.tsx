import type { Meta, StoryObj } from "@storybook/react-vite";
import { useState } from "react";
import { expect, waitFor, within } from "storybook/test";

import { PackageExport } from ".";
import {
  CommitExportDocument,
  PrepareExportDocument,
  ValidateEntriesDocument,
} from "~/gql/graphql";
import { on } from "~/lib/graphql/bridge.mock";
import type { ExportPlanId, ReleaseId } from "~/lib/graphql/scalars";
import { ready, settings, 配布の面, 開いた音源の中 } from "~/lib/distribution.mock";

/** 計画はできる。 名前を `renamed` 件直して包む。 */
const 計画できる = (renamed = 0) => {
  on(PrepareExportDocument).respond(() => ({
    prepareExport: {
      outcome: {
        __typename: "ExportPrepared",
        plan: { id: "plan-1" as ExportPlanId, normalizedNames: renamed },
      },
    },
  }));
};

const published = {
  commitExport: {
    outcome: {
      __typename: "ReleasePublished" as const,
      release: { id: "1" as ReleaseId, archiveName: "000001-v1.0.zip" },
    },
  },
};

const meta = {
  title: "領域/PackageExport",
  component: PackageExport,
  beforeEach: () => 配布の面(),
  decorators: [
    開いた音源の中,
    (Story) => <div className="flex w-96 flex-col gap-5">{Story()}</div>,
  ],
} satisfies Meta<typeof PackageExport>;

export default meta;
type Story = StoryObj<typeof meta>;

const makeButton = (canvasElement: HTMLElement) =>
  within(canvasElement).findByRole("button", { name: /つくる|つくっています/ });

export const つくれる: Story = {
  play: async ({ canvasElement }) => {
    await expect(await makeButton(canvasElement)).toBeEnabled();
  },
};

export const まだつくれない: Story = {
  beforeEach: () => 配布の面({ readiness: { ...ready, mayExport: false } }),
  play: async ({ canvasElement }) => {
    // 検証を通らないまま押せない（`FB-J6NJV7`）。
    await expect(await makeButton(canvasElement)).toBeDisabled();
  },
};

export const 名前が直らないと作れない: Story = {
  beforeEach: () =>
    // 名前の関門は `mayExport` に入っている（`REQ-BF3CAC`）。 画面で数え直さない。
    配布の面({
      readiness: {
        ...ready,
        mayExport: false,
        materials: { nonNfcNames: ["が"], clippedTakes: [] },
      },
    }),
  play: async ({ canvasElement }) => {
    await expect(await makeButton(canvasElement)).toBeDisabled();
  },
};

export const 呼び名を付けていない: Story = {
  beforeEach: () => 配布の面({ settings: { ...settings, version: null } }),
  play: async ({ canvasElement }) => {
    await makeButton(canvasElement);
    // 札は上の面で決める。ここで打たせない（2箇所あると食い違う）。
    await expect(canvasElement.querySelectorAll("input").length).toBe(0);
    await expect(canvasElement.textContent).toContain("呼び名は付いていません");
  },
};

export const つくったあと: Story = {
  beforeEach: () => {
    配布の面();
    計画できる();
    on(CommitExportDocument).respond(() => published);
  },
  play: async ({ canvasElement, userEvent }) => {
    await userEvent.click(await makeButton(canvasElement));
    // 作れるのに手が届かない状態にしない（`REQ-KW0AR4`）。
    await waitFor(async () => {
      await expect(canvasElement.textContent).toContain("置き場所を開く");
    });
  },
};

export const 名前を直して作った: Story = {
  beforeEach: () => {
    配布の面();
    計画できる(2);
    on(CommitExportDocument).respond(() => published);
  },
  play: async ({ canvasElement, userEvent }) => {
    await userEvent.click(await makeButton(canvasElement));
    await waitFor(() =>
      expect(canvasElement.textContent).toContain("2 件の名前は、受け取る側で読める形に"),
    );
  },
};

/** 計画を作ったあとに台帳が進んだ。 何も出ていないので、計画から作り直す。 */
export const 途中で中身が変わった: Story = {
  beforeEach: () => {
    配布の面();
    計画できる();
    on(CommitExportDocument).respond(() => ({
      commitExport: {
        outcome:
          on(CommitExportDocument).sent().length === 1
            ? {
                __typename: "RevisionConflict",
                message: "計画を作ったあとに中身が変わった。作り直してほしい",
              }
            : published.commitExport.outcome,
      },
    }));
  },
  play: async ({ canvasElement, userEvent }) => {
    await userEvent.click(await makeButton(canvasElement));
    await waitFor(() => expect(canvasElement.textContent).toContain("000001-v1.0.zip"));
    await expect(on(PrepareExportDocument).sent().length).toBe(2);
  },
};

/** 作り直しは3回まで。 続けて断られたら、理由を出して止まる。 */
export const 何度作り直しても中身が変わる: Story = {
  beforeEach: () => {
    配布の面();
    計画できる();
    on(CommitExportDocument).respond(() => ({
      commitExport: {
        outcome: {
          __typename: "RevisionConflict",
          message: "計画を作ったあとに中身が変わった。作り直してほしい",
        },
      },
    }));
  },
  play: async ({ canvasElement, userEvent }) => {
    await userEvent.click(await makeButton(canvasElement));
    await waitFor(() => expect(canvasElement.textContent).toContain("作り直してほしい"));
    await expect(on(PrepareExportDocument).sent().length).toBe(3);
  },
};

/** 計画は何も直さない。 作る前に検証を通さないと、直せる値でも断られる。 */
export const 作る前に検証を通す: Story = {
  beforeEach: () => {
    配布の面();
    計画できる();
    on(CommitExportDocument).respond(() => published);
  },
  play: async ({ canvasElement, userEvent }) => {
    const make = await makeButton(canvasElement);
    await expect(make).toBeEnabled();
    // 検証を通せなければ、計画も頼まない。
    on(ValidateEntriesDocument).respond(() => ({
      validateEntries: {
        outcome: { __typename: "ProjectLeaseExpired", message: "音源を開き直してください。" },
      },
    }));
    await userEvent.click(make);
    await waitFor(() => expect(canvasElement.textContent).toContain("音源を開き直してください。"));
    await expect(on(PrepareExportDocument).sent().length).toBe(0);
  },
};

/** 場を移って戻ってきたように、部品を外して付け直せるようにする。 */
const 出入りできる = () => {
  const [shown, setShown] = useState(true);
  return (
    <>
      <button type="button" className="text-sm text-slate-12" onClick={() => setShown((s) => !s)}>
        {shown ? "ほかの場へ" : "戻る"}
      </button>
      {shown && <PackageExport />}
    </>
  );
};

/** 書き出している途中で離れて戻っても、2回目は押せない。 */
export const 作っている途中で戻る: Story = {
  render: () => <出入りできる />,
  beforeEach: () => {
    配布の面();
    計画できる();
    // 確定は返さない（`on` の既定）。
  },
  play: async ({ canvasElement, userEvent }) => {
    const canvas = within(canvasElement);
    const committed = () => on(CommitExportDocument).sent().length;
    await userEvent.click(await makeButton(canvasElement));
    await waitFor(() => expect(committed()).toBe(1));

    await userEvent.click(canvas.getByRole("button", { name: "ほかの場へ" }));
    await userEvent.click(canvas.getByRole("button", { name: "戻る" }));
    const again = await canvas.findByRole("button", { name: "つくっています" });
    await expect(again).toBeDisabled();
    await expect(committed()).toBe(1);
  },
};
