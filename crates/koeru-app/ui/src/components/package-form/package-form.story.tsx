import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect, within } from "storybook/test";

import { PackageForm } from ".";
import { SavePackageSettingsDocument } from "~/gql/graphql";
import { on } from "~/lib/graphql/bridge.mock";
import { ready, type Settings, settings, 配布の面, 開いた音源の中 } from "~/lib/distribution.mock";

const empty: Settings = { ...settings, version: null };

const meta = {
  title: "領域/PackageForm",
  component: PackageForm,
  beforeEach: () => 配布の面({ settings: empty }),
  decorators: [
    開いた音源の中,
    (Story) => <div className="flex w-96 flex-col gap-5">{Story()}</div>,
  ],
} satisfies Meta<typeof PackageForm>;

export default meta;
type Story = StoryObj<typeof meta>;

const saveButton = (canvasElement: HTMLElement) =>
  within(canvasElement).findByRole("button", { name: "書いたことを覚えさせる" });

export const まだ何も書いていない: Story = {
  play: async ({ canvasElement }) => {
    // 直していないうちは押させない。押すと同じものを書き直すだけ。
    await expect(await saveButton(canvasElement)).toBeDisabled();
  },
};

export const 書いてある: Story = {
  beforeEach: () =>
    配布の面({
      settings: {
        ...empty,
        distributionName: "koeru-mina",
        author: "しお",
        version: "1.0",
        terms: "商用利用もできます。クレジットは任意です。",
        contact: "@example",
      },
    }),
  play: async ({ canvasElement }) => {
    await saveButton(canvasElement);
  },
};

export const 書き出し方が減っている: Story = {
  beforeEach: () =>
    // CP932 が使えない環境では、classic 互換と両対応が消える（`REQ-AHWPJ5`）。
    配布の面({
      settings: { ...empty, profile: "OPEN_UTAU" },
      readiness: { ...ready, availableProfiles: ["OPEN_UTAU"] },
    }),
  play: async ({ canvasElement }) => {
    await saveButton(canvasElement);
  },
};

export const 別の配布物が使っている名前: Story = {
  beforeEach: () => {
    配布の面({ settings: empty });
    on(SavePackageSettingsDocument).respond(() => ({
      saveDistributionSettings: {
        outcome: {
          __typename: "InvalidRequest",
          message: "この内容では受け付けられません。入力を確かめてください。",
          violations: [{ code: "package.archive_name_taken" }],
        },
      },
    }));
  },
  play: async ({ canvasElement, userEvent }) => {
    const save = await saveButton(canvasElement);
    const name = within(canvasElement).getByDisplayValue("koeru");
    await userEvent.type(name, "-2");
    await userEvent.click(save);
    await expect(await within(canvasElement).findByRole("alert")).toHaveTextContent(
      "その配布名は別の配布物が使っている",
    );
  },
};
