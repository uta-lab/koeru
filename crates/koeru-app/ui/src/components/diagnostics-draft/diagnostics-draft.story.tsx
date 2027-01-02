import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect, mocked, userEvent, waitFor, within } from "storybook/test";

import { DiagnosticsDraft } from ".";
import { ReadDiagnosticsDraftDocument, SaveDiagnosticsDocument } from "~/gql/graphql";
import { on } from "~/lib/graphql/bridge.mock";
import type { DiagnosticsId } from "~/lib/graphql/scalars";
import { host } from "~/lib/host";

const 中身 = [
  '{"version":"0.0.0","contract_hash":"5b1f0c7e","os":"macos","unreadable_lines":0,"unreadable_files":0,"omitted_lines":0}',
  '{"at":"2027-01-01T09:00:00Z","level":"INFO","target":"koeru_app_lib","message":"起動した","fields":{},"spans":[]}',
  '{"at":"2027-01-01T09:12:31Z","level":"WARN","target":"koeru_failure","message":"操作が失敗した","fields":{"code":"audio.device_lost","class":"device_unavailable"},"spans":[{"name":"graphql","fields":{"operation":"StartTake"}}]}',
  "",
].join("\n");

const meta = {
  title: "領域/DiagnosticsDraft",
  component: DiagnosticsDraft,
  parameters: { layout: "padded" },
  beforeEach: () => {
    let reads = 0;
    on(ReadDiagnosticsDraftDocument).respond(() => {
      reads += 1;
      return { diagnosticsDraft: { id: `d${reads}` as DiagnosticsId, text: 中身 } };
    });
    on(SaveDiagnosticsDocument).respond(() => ({
      saveDiagnostics: {
        outcome: { __typename: "DiagnosticsSaved", fileName: "koeru-diagnostics.txt" },
      },
    }));
  },
} satisfies Meta<typeof DiagnosticsDraft>;

export default meta;
type Story = StoryObj<typeof meta>;

const press = async (canvas: HTMLElement, name: string) =>
  userEvent.click(await within(canvas).findByRole("button", { name }));

/** 押すまで読まず、見るまで保存できない。 */
export const 既定: Story = {
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    await expect(canvas.getByRole("button", { name: "中身を見る" })).toBeEnabled();
    await expect(canvas.queryByRole("button", { name: "この中身を保存する" })).toBeNull();
    await expect(on(ReadDiagnosticsDraftDocument).sent()).toHaveLength(0);
  },
};

export const 中身を見ている: Story = {
  play: async ({ canvasElement }) => {
    await press(canvasElement, "中身を見る");
    const shown = await within(canvasElement).findByRole("textbox", {
      name: "保存する中身。これがすべてです",
    });
    // 省かず、整えず、そのまま出す。
    await expect(shown).toHaveValue(中身);
    await expect(shown).toHaveAttribute("readonly");
    await expect(on(SaveDiagnosticsDocument).sent()).toHaveLength(0);
  },
};

export const 保存した: Story = {
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    await press(canvasElement, "中身を見る");
    await press(canvasElement, "見直す");
    await waitFor(() => expect(on(ReadDiagnosticsDraftDocument).sent()).toHaveLength(2));
    await press(canvasElement, "この中身を保存する");
    await waitFor(() => expect(canvas.getByRole("status")).toHaveTextContent("保存しました"));
    // 保存するのは、いま見えているもの。
    await expect(on(SaveDiagnosticsDocument).sent()).toEqual([
      { operationId: expect.any(String), draft: "d2" },
    ]);
    await press(canvasElement, "置き場所を開く");
    await waitFor(() => expect(host.revealDiagnostics).toHaveBeenCalledOnce());
  },
};

export const 置き場所を開けなかった: Story = {
  beforeEach: () => {
    mocked(host.revealDiagnostics).mockRejectedValue({
      code: "diagnostics.not_saved",
      class: "rejected",
      outcome: "not_committed",
      action: "meet_condition",
      message: "保存した控えが見つからない",
    });
  },
  play: async ({ canvasElement }) => {
    await press(canvasElement, "中身を見る");
    await press(canvasElement, "この中身を保存する");
    await press(canvasElement, "置き場所を開く");
    await expect(await within(canvasElement).findByRole("alert")).toHaveTextContent(
      "保存した控えが見つからない",
    );
  },
};

/** 見直したら、前に保存したことを新しい中身の下に残さない。 */
export const 保存したあとに見直した: Story = {
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    await press(canvasElement, "中身を見る");
    await press(canvasElement, "この中身を保存する");
    await waitFor(() => expect(canvas.getByRole("status")).toHaveTextContent("保存しました"));
    await press(canvasElement, "見直す");
    await waitFor(() => expect(canvas.getByRole("status")).toBeEmptyDOMElement());
    await expect(canvas.queryByRole("button", { name: "置き場所を開く" })).toBeNull();
  },
};

export const 保存できなかった: Story = {
  beforeEach: () => {
    on(SaveDiagnosticsDocument).respond(() => ({
      saveDiagnostics: {
        outcome: { __typename: "StorageProblem", message: "診断の控えを保存できない" },
      },
    }));
  },
  play: async ({ canvasElement }) => {
    await press(canvasElement, "中身を見る");
    await press(canvasElement, "この中身を保存する");
    await expect(await within(canvasElement).findByRole("alert")).toHaveTextContent(
      "診断の控えを保存できない",
    );
    await expect(within(canvasElement).getByRole("textbox")).toHaveValue(中身);
  },
};

export const 読めなかった: Story = {
  beforeEach: () => {
    on(ReadDiagnosticsDraftDocument).fail({
      message: "端末内の記録を読めない",
      extensions: {
        code: "diagnostics.unreadable",
        class: "storage",
        outcome: "not_committed",
        action: "free_space",
      },
    });
  },
  play: async ({ canvasElement }) => {
    await press(canvasElement, "中身を見る");
    await expect(await within(canvasElement).findByRole("alert")).toHaveTextContent(
      "端末内の記録を読めない",
    );
    await expect(within(canvasElement).queryByRole("textbox")).toBeNull();
  },
};
