import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect, userEvent, waitFor, within } from "storybook/test";

import { SongKey } from ".";
import { leaseOf } from "~/components/project-gate/open.mock";
import { makeFragmentData } from "~/gql";
import {
  SongKey_SongFragmentDoc,
  type SongKey_SongFragment,
  TransposeSongDocument,
} from "~/gql/graphql";
import { on } from "~/lib/graphql/bridge.mock";
import type { SongId } from "~/lib/graphql/scalars";

const song = (key: Partial<SongKey_SongFragment["key"]> = {}) =>
  makeFragmentData(
    {
      id: "s1" as SongId,
      title: "さくらさくら",
      key: {
        transpose: 0,
        recommendedTranspose: 0,
        nearRecordedTones: true,
        rescuingTone: null,
        ...key,
      },
    },
    SongKey_SongFragmentDoc,
  );

const meta = {
  title: "領域/SongKey",
  component: SongKey,
  args: { lease: leaseOf("v1"), song: song() },
  beforeEach: () => {
    on(TransposeSongDocument).respond(() => ({
      transposeSong: { outcome: { __typename: "SongTransposed" } },
    }));
  },
  decorators: [(Story) => <div className="w-120">{Story()}</div>],
} satisfies Meta<typeof SongKey>;

export default meta;
type Story = StoryObj<typeof meta>;

export const 届いている: Story = {
  play: async ({ canvasElement }) => {
    await expect(canvasElement.textContent).toContain("収録した高さの近くで鳴らせます");
    // 届いているときに移調を勧めない。
    await expect(canvasElement.textContent).not.toContain("そのキーにする");
  },
};

/**
 * 遠くても押せなくしない（`DEC-0578FF`）。
 *
 * 基準の ±7 半音・二乗平均 4 半音に実測の裏付けが無い。
 * 出すのは「何が起きるか」と「どうすれば近づくか」。
 */
export const 遠いので道を出す: Story = {
  args: {
    song: song({
      nearRecordedTones: false,
      recommendedTranspose: -12,
      rescuingTone: { name: "D4" },
    }),
  },
  play: async ({ canvasElement }) => {
    await expect(canvasElement.textContent).toContain("引き伸ばすぶん、声が変わって聞こえます");
    // 2つの道を出す。キーを動かすか、次に作るとき音高を足すか。
    await expect(canvasElement.textContent).toContain("-12 半音にすると");
    await expect(canvasElement.textContent).toContain("D4");
    // 「歌えない」と言わない。
    await expect(canvasElement.textContent).not.toContain("歌えません");
  },
};

/** 当てるのは本人の操作だけ（`DEC-0578FF`）。 */
export const 勧めたキーにする: Story = {
  args: { song: song({ nearRecordedTones: false, recommendedTranspose: -12 }) },
  play: async ({ canvasElement }) => {
    const c = within(canvasElement);
    await userEvent.click(await c.findByRole("button", { name: "そのキーにする" }));
    await waitFor(() =>
      expect(on(TransposeSongDocument).sent()).toMatchObject([
        { lease: leaseOf("v1"), song: "s1", semitones: -12 },
      ]),
    );
  },
};

/** すでに動かしてあるときは、その値が出ている。 */
export const キーを動かしてある: Story = {
  args: { song: song({ transpose: -12, recommendedTranspose: -12 }) },
  play: async ({ canvasElement }) => {
    const c = within(canvasElement);
    await expect(await c.findByLabelText("この曲を動かす")).toHaveValue("-12");
  },
};
