import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect, waitFor } from "storybook/test";

import { TakeWaveform } from ".";
import { leaseOf } from "~/components/project-gate/open.mock";
import { TakeWaveDocument } from "~/gql/graphql";
import { on } from "~/lib/graphql/bridge.mock";
import type { EntryId, TakeId } from "~/lib/graphql/scalars";
import { 五つの山, 波形を答える } from "~/lib/recording.mock";
import { 切り出し } from "~/lib/review.mock";

const cuts = 切り出し(["か", "き", "く", "け", "こ"]);

const meta = {
  title: "領域/TakeWaveform",
  component: TakeWaveform,
  args: {
    lease: leaseOf("v1"),
    takeId: "12" as TakeId,
    durationMs: 3100,
    peak: 0.71,
    cuts,
    selected: "11/き" as EntryId,
  },
  decorators: [(Story) => <div className="w-160">{Story()}</div>],
  beforeEach: () => 波形を答える(),
} satisfies Meta<typeof TakeWaveform>;

export default meta;
type Story = StoryObj<typeof meta>;

export const 五音取れた: Story = {
  play: async ({ canvasElement }) => {
    // canvas は名前で中身を伝える。数と単位を含める（`REQ-5AXVRG`）。
    const label = canvasElement.querySelector("canvas")?.getAttribute("aria-label") ?? "";
    await expect(label).toContain("秒");
    await expect(label).toContain("%");
  },
};

export const 割れている: Story = { args: { peak: 1 } };

export const 音が取れなかった: Story = { args: { cuts: [], selected: null } };

const labelOf = (canvasElement: HTMLElement) =>
  canvasElement.querySelector("canvas")?.getAttribute("aria-label");

/** 大きさを渡さなければ、描く波形から測る。 測るまでは言わない。 */
export const 大きさを測る: Story = {
  args: { peak: undefined },
  beforeEach: () => 波形を答える(() => 五つの山.map(([low, high]) => [low * 0.5, high * 0.5])),
  play: async ({ canvasElement }) => {
    await waitFor(() =>
      expect(labelOf(canvasElement)).toBe("録れた音の形。長さ 3.10 秒、いちばん大きいところ 50%"),
    );
  },
};

/** 測った値が割れていれば、そう言う。 */
export const 測ったら割れている: Story = {
  args: { peak: undefined },
  beforeEach: () => 波形を答える(() => 五つの山.map(([, high]) => [-high, high * 0.9])),
  play: async ({ canvasElement }) => {
    await waitFor(() => expect(labelOf(canvasElement)).toContain("音が割れている"));
  },
};

/** 読めなかった理由を出す。 */
export const 読めない: Story = {
  beforeEach: () => {
    on(TakeWaveDocument).respond(() => ({
      waveformWindow: {
        __typename: "ReferenceNotFound",
        message: "そのテイクはもうありません。画面を読み込み直してください。",
      },
    }));
  },
  play: async ({ canvasElement }) => {
    await waitFor(() =>
      expect(canvasElement.querySelector("[role='alert']")).toHaveTextContent(
        "そのテイクはもうありません。画面を読み込み直してください。",
      ),
    );
  },
};
