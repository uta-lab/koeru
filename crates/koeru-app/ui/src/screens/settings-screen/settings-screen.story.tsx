import type { Meta, StoryObj } from "@storybook/react-vite";
import { onlineManager } from "@tanstack/react-query";
import { expect, userEvent, waitFor, within } from "storybook/test";

import { SettingsScreen } from ".";
import { makeFragmentData } from "~/gql";
import {
  ChoosePrivacyConsentDocument,
  PrivacyDocument,
  PrivacyPanel_PrivacySettingsFragmentDoc,
  type PrivacyPanel_PrivacySettingsFragment,
  ReadDiagnosticsDraftDocument,
} from "~/gql/graphql";
import { on } from "~/lib/graphql/bridge.mock";
import type { DiagnosticsId } from "~/lib/graphql/scalars";
import { withRouter } from "~/lib/story-router";

/** 訊いていないのが製品の既定（`REQ-3QBQDJ`）。 */
const settings = (changed: Partial<PrivacyPanel_PrivacySettingsFragment> = {}) =>
  makeFragmentData(
    { usage: "NOT_ASKED", crashReports: "NOT_ASKED", lastSentAt: null, ...changed },
    PrivacyPanel_PrivacySettingsFragmentDoc,
  );

const meta = {
  title: "画面/SettingsScreen",
  component: SettingsScreen,
  parameters: { layout: "fullscreen" },
  // 画面は窓いっぱいに置くもの。 高さを持たない枠に入れると、中身の面が潰れる。
  decorators: [(Story) => <div className="h-screen">{Story()}</div>],
  beforeEach: () => {
    on(PrivacyDocument).respond(() => ({ privacy: settings() }));
  },
} satisfies Meta<typeof SettingsScreen>;

export default meta;
type Story = StoryObj<typeof meta>;

const selectedTab = (canvas: ReturnType<typeof within>) =>
  canvas.getByRole("tab", { selected: true });

export const 既定: Story = {
  render: () => withRouter(<SettingsScreen />, "/settings?tab=privacy"),
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    await expect(await canvas.findByRole("heading", { name: "プライバシー" })).toBeVisible();
    await expect(selectedTab(canvas)).toHaveAccessibleName("プライバシー");
    await expect(canvas.getByText("既定はどちらもオフ")).toBeVisible();
    await expect(
      canvas.getByRole("switch", { name: "利用状況" }).getAttribute("aria-checked"),
    ).toBe("false");
    await expect(
      canvas.getByRole("switch", { name: "クラッシュ報告" }).getAttribute("aria-checked"),
    ).toBe("false");
    await expect(canvas.getByText("まだ送っていません")).toBeVisible();
    await expect(canvas.getByRole("button", { name: "記録を開く…" })).toBeDisabled();
  },
};

export const 利用状況だけオン: Story = {
  render: () => withRouter(<SettingsScreen />, "/settings?tab=privacy"),
  beforeEach: () => {
    on(PrivacyDocument).respond(() => ({ privacy: settings({ usage: "GRANTED" }) }));
  },
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    const usage = await canvas.findByRole("switch", { name: "利用状況" });
    await expect(usage.getAttribute("aria-checked")).toBe("true");
    await expect(
      canvas.getByRole("switch", { name: "クラッシュ報告" }).getAttribute("aria-checked"),
    ).toBe("false");
  },
};

/** 同意とは関係なく、自分の端末の記録を見られる（`REQ-VJPVP3`）。 */
export const 診断の控えを見ている: Story = {
  render: () => withRouter(<SettingsScreen />, "/settings?tab=privacy"),
  beforeEach: () => {
    on(ReadDiagnosticsDraftDocument).respond(() => ({
      diagnosticsDraft: {
        id: "d1" as DiagnosticsId,
        text: '{"version":"0.0.0","contract_hash":"5b1f0c7e","os":"macos","unreadable_lines":0,"unreadable_files":0,"omitted_lines":0}\n{"at":"2027-01-01T09:00:00Z","level":"INFO","target":"koeru_app_lib","message":"起動した","fields":{},"spans":[]}\n',
      },
    }));
  },
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    await userEvent.click(await canvas.findByRole("button", { name: "中身を見る" }));
    await expect(await canvas.findByRole("textbox")).toBeVisible();
    await expect(on(ChoosePrivacyConsentDocument).sent()).toHaveLength(0);
  },
};

export const 他のタブを選んだ: Story = {
  render: () => withRouter(<SettingsScreen />, "/settings?tab=tools"),
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    await expect(await canvas.findByRole("heading", { name: "外部ツール" })).toBeVisible();
    await expect(selectedTab(canvas)).toHaveAccessibleName("外部ツール");
    await expect(canvas.getByText("まだありません")).toBeVisible();
    // 中身を作っていないタブは、同意を読みにも行かない。
    await expect(canvas.queryByRole("switch")).toBeNull();
    await expect(on(PrivacyDocument).sent()).toHaveLength(0);
  },
};

/** `tab` が無い経路は一般。 */
export const 既定のタブ: Story = {
  render: () => withRouter(<SettingsScreen />, "/settings"),
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    await expect(await canvas.findByRole("heading", { name: "一般" })).toBeVisible();
    await expect(selectedTab(canvas)).toHaveAccessibleName("一般");
  },
};

export const 矢印でタブを移る: Story = {
  render: () => withRouter(<SettingsScreen />, "/settings?tab=general"),
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    const general = await canvas.findByRole("tab", { name: "一般" });
    general.focus();

    await userEvent.keyboard("{ArrowDown}");
    // 選びは URL が持つので、見えている選びが変わったなら URL が変わっている。
    await waitFor(() => expect(selectedTab(canvas)).toHaveAccessibleName("収録"));
    await expect(await canvas.findByRole("heading", { name: "収録" })).toBeVisible();
    await expect(canvas.getByRole("tab", { name: "収録" })).toHaveFocus();

    await userEvent.keyboard("{End}");
    await waitFor(() => expect(selectedTab(canvas)).toHaveAccessibleName("プライバシー"));
    await expect(await canvas.findByRole("switch", { name: "利用状況" })).toBeVisible();
  },
};

export const 切り替えを保存する: Story = {
  render: () => withRouter(<SettingsScreen />, "/settings?tab=privacy"),
  beforeEach: () => {
    on(ChoosePrivacyConsentDocument).respond(() => ({
      choosePrivacyConsent: {
        outcome: { __typename: "PrivacyConsentChosen", privacy: settings({ usage: "GRANTED" }) },
      },
    }));
  },
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    await userEvent.click(await canvas.findByRole("switch", { name: "利用状況" }));
    // 押したスイッチだけが、その1回の名前と一緒に運ばれる。 もう片方は動かさない。
    await expect(on(ChoosePrivacyConsentDocument).sent()).toEqual([
      {
        operationId: expect.stringMatching(/^[\da-f]{8}-[\da-f]{4}-4[\da-f]{3}-[89ab][\da-f]{3}-/),
        subject: "USAGE",
        granted: true,
      },
    ]);
    await waitFor(() =>
      expect(canvas.getByRole("switch", { name: "利用状況" }).getAttribute("aria-checked")).toBe(
        "true",
      ),
    );
    await expect(
      canvas.getByRole("switch", { name: "クラッシュ報告" }).getAttribute("aria-checked"),
    ).toBe("false");
    // 返ってきた値がそのまま入る。 取り直さない。
    await expect(on(PrivacyDocument).sent()).toHaveLength(1);
  },
};

export const 保存できなかった: Story = {
  render: () => withRouter(<SettingsScreen />, "/settings?tab=privacy"),
  beforeEach: () => {
    on(ChoosePrivacyConsentDocument).respond(() => ({
      choosePrivacyConsent: {
        outcome: {
          __typename: "StorageProblem",
          message: "設定を保存できませんでした。もう一度お試しください。",
        },
      },
    }));
  },
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    await userEvent.click(await canvas.findByRole("switch", { name: "利用状況" }));
    await waitFor(() =>
      expect(canvas.getByRole("status")).toHaveTextContent("設定を保存できませんでした"),
    );
    // 保存されていないものを、保存されたように見せない。
    await expect(
      canvas.getByRole("switch", { name: "利用状況" }).getAttribute("aria-checked"),
    ).toBe("false");
  },
};

/** 相手は同じ端末の中なので、回線が切れていても読めて、保存もできる。 */
export const 回線が切れている: Story = {
  render: () => withRouter(<SettingsScreen />, "/settings?tab=privacy"),
  beforeEach: () => {
    onlineManager.setOnline(false);
    on(ChoosePrivacyConsentDocument).respond(() => ({
      choosePrivacyConsent: {
        outcome: {
          __typename: "PrivacyConsentChosen",
          privacy: settings({ usage: "GRANTED", crashReports: "GRANTED" }),
        },
      },
    }));
    return () => onlineManager.setOnline(true);
  },
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    await userEvent.click(await canvas.findByRole("switch", { name: "利用状況" }));
    // 押した側は、送らずに止まっていても押した向きを出す。 押していない側で、返事が
    // 届いたことを見る。
    await waitFor(() =>
      expect(
        canvas.getByRole("switch", { name: "クラッシュ報告" }).getAttribute("aria-checked"),
      ).toBe("true"),
    );
    await expect(
      canvas.getByRole("switch", { name: "利用状況" }).getAttribute("aria-checked"),
    ).toBe("true");
    await expect(on(ChoosePrivacyConsentDocument).sent()).toHaveLength(1);
  },
};

/** 返事が失敗でも保存は済んでいることがある。 読み直した同意を出す。 */
export const 保存は済んだのに返事が失敗だった: Story = {
  render: () => withRouter(<SettingsScreen />, "/settings?tab=privacy"),
  beforeEach: () => {
    on(PrivacyDocument).respond(() => ({
      privacy: settings({
        usage: on(ChoosePrivacyConsentDocument).sent().length === 0 ? "GRANTED" : "REVOKED",
      }),
    }));
    on(ChoosePrivacyConsentDocument).fail({
      message: "想定していない失敗が起きました。もう一度やっても直らないときは、報告してください。",
      extensions: {
        code: "graphql.internal",
        class: "internal",
        outcome: "unknown",
        action: "report",
      },
    });
  },
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    const usage = await canvas.findByRole("switch", { name: "利用状況" });
    await expect(usage.getAttribute("aria-checked")).toBe("true");
    await userEvent.click(usage);
    await waitFor(() =>
      expect(canvas.getByRole("status")).toHaveTextContent(
        "想定していない失敗が起きました。もう一度やっても直らないときは、報告してください。",
      ),
    );
    await expect(
      canvas.getByRole("switch", { name: "利用状況" }).getAttribute("aria-checked"),
    ).toBe("false");
  },
};

/** 結果の枝ではなく `errors` で返る失敗も、同じ場所に出る。 */
export const 想定外の失敗: Story = {
  render: () => withRouter(<SettingsScreen />, "/settings?tab=privacy"),
  beforeEach: () => {
    on(ChoosePrivacyConsentDocument).fail({
      message: "想定していない失敗が起きました。もう一度やっても直らないときは、報告してください。",
      extensions: {
        code: "graphql.internal",
        class: "internal",
        outcome: "unknown",
        action: "report",
      },
    });
  },
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    await userEvent.click(await canvas.findByRole("switch", { name: "利用状況" }));
    await waitFor(() =>
      expect(canvas.getByRole("status")).toHaveTextContent(
        "想定していない失敗が起きました。もう一度やっても直らないときは、報告してください。",
      ),
    );
    await expect(
      canvas.getByRole("switch", { name: "利用状況" }).getAttribute("aria-checked"),
    ).toBe("false");
  },
};
