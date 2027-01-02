import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect, waitFor, within } from "storybook/test";

import { PackageImage } from ".";
import { ReplacePackageImageDocument } from "~/gql/graphql";
import { on } from "~/lib/graphql/bridge.mock";
import { 配布の面, 開いた音源の中 } from "~/lib/distribution.mock";

/** 1×1 の赤い PNG。story で絵を出すために、最小のものを埋め込む。 */
const RED_DOT =
  "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAIAAACQd1PeAAAADElEQVQI12P4z8AAAAMBAQAY3Y2bAAAAAElFTkSuQmCC";

const meta = {
  title: "部品/PackageImage",
  component: PackageImage,
  args: {
    slot: "ICON" as const,
    label: "一覧に出る絵",
    hint: "正方形に切って、100×100 にして入れます。PNG か JPEG。",
  },
  beforeEach: () => 配布の面(),
  decorators: [
    開いた音源の中,
    (Story) => <div className="flex w-96 flex-col gap-3">{Story()}</div>,
  ],
} satisfies Meta<typeof PackageImage>;

export default meta;
type Story = StoryObj<typeof meta>;

const picker = (canvasElement: HTMLElement) =>
  within(canvasElement).findByLabelText("一覧に出る絵");

export const まだ選んでいない: Story = {
  play: async ({ canvasElement }) => {
    await picker(canvasElement);
    // 選んでいなければ「外す」を出さない。
    await expect(canvasElement.textContent).not.toContain("外す");
  },
};

export const 選んである: Story = {
  beforeEach: () => 配布の面({ icon: RED_DOT }),
  play: async ({ canvasElement }) => {
    // 絵には名前を付ける。装飾ではなく、選んだものの確認なので。
    // 読みは中断しないので（`useQuery`）、出るまで待つ。
    await waitFor(async () => {
      const alt = canvasElement.querySelector("img")?.getAttribute("alt");
      await expect(alt).toContain("一覧に出る絵");
    });
  },
};

export const 立ち絵: Story = {
  args: { slot: "PORTRAIT" as const, label: "立ち絵", hint: "OpenUtau でだけ出ます。" },
  play: async ({ canvasElement }) => {
    await within(canvasElement).findByLabelText("立ち絵");
  },
};

/** 受け付けない絵は、選んだ時点で理由を出す（`REQ-350GRR`）。 */
export const 画像として読めない: Story = {
  beforeEach: () => {
    配布の面();
    on(ReplacePackageImageDocument).respond(() => ({
      replaceDistributionImage: {
        outcome: {
          __typename: "InvalidRequest",
          message: "この内容では受け付けられません。入力を確かめてください。",
          violations: [{ code: "icon.undecodable" }],
        },
      },
    }));
  },
  play: async ({ canvasElement, userEvent }) => {
    const file = new File(["絵ではない"], "a.png", { type: "image/png" });
    await userEvent.upload(await picker(canvasElement), file);
    await expect(await within(canvasElement).findByRole("alert")).toHaveTextContent(
      "画像として読めない",
    );
  },
};
