import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect, waitFor } from "storybook/test";

import { PackageContents } from ".";
import { PackageContentsDocument } from "~/gql/graphql";
import { on } from "~/lib/graphql/bridge.mock";
import type { ByteCount } from "~/lib/graphql/scalars";
import { 配布の面, 開いた音源の中 } from "~/lib/distribution.mock";

const meta = {
  title: "領域/PackageContents",
  component: PackageContents,
  beforeEach: () => 配布の面(),
  decorators: [
    開いた音源の中,
    (Story) => <div className="flex w-72 flex-col gap-3">{Story()}</div>,
  ],
} satisfies Meta<typeof PackageContents>;

export default meta;
type Story = StoryObj<typeof meta>;

export const 入るものがある: Story = {
  beforeEach: () =>
    配布の面({
      contents: (
        [
          ["character.txt", 48],
          ["character.yaml", 132],
          ["readme.txt", 620],
          ["icon.bmp", 30_054],
          ["oto.ini", 4_210],
          ["s001.wav", 705_600],
          ["s001_wav.frq", 22_080],
          ["s002.wav", 705_600],
          ["s002_wav.frq", 22_080],
          ["s003.wav", 705_600],
        ] as const
      ).map(([name, bytes]) => ({ name, bytes: bytes as number as ByteCount })),
    }),
  play: async ({ canvasElement }) => {
    // 中断しない読みなので、出るまで待つ（`useQuery`）。
    await waitFor(async () => {
      // 全部は並べない。残りは数でまとめる。
      await expect(canvasElement.textContent).toContain("ほかに");
    });
  },
};

const 出せない = async ({ canvasElement }: { canvasElement: HTMLElement }) => {
  await waitFor(async () => {
    await expect(canvasElement.textContent).toContain("いまは中身を出せません");
  });
};

/** 組み立てられないときは空で返る。 */
export const まだ何も無い: Story = { play: 出せない };

export const いまは出せない: Story = {
  beforeEach: () => {
    配布の面();
    // 読みが失敗しても、経路ごと落とさない（`REQ-1CK36H` の直し途中）。
    on(PackageContentsDocument).fail({ message: "この符号化で書けない文字がある" });
  },
  play: 出せない,
};
