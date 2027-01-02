import type { Meta, StoryObj } from "@storybook/react-vite";
import { useState } from "react";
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

const 読めなかった = { message: "一時的に読めない", extensions: { class: "transient_io" } };

/** 切り出しが変わると波形を読み直す。 読み直させる的を1つ添える。 */
const 読み直せる: NonNullable<Story["render"]> = (args) => {
  const [shown, setShown] = useState(cuts);
  return (
    <>
      <TakeWaveform {...args} cuts={shown} />
      <button type="button" onClick={() => setShown([...cuts])}>
        読み直す
      </button>
    </>
  );
};

/** 読み直して描けたら、前の失敗の文を残さない。 */
export const 読み直すと描ける: Story = {
  render: 読み直せる,
  beforeEach: () => on(TakeWaveDocument).fail(読めなかった),
  play: async ({ canvas, userEvent }) => {
    await expect(await canvas.findByRole("alert")).toHaveTextContent("波形を読み込めませんでした");
    波形を答える();
    await userEvent.click(canvas.getByRole("button", { name: "読み直す" }));
    await waitFor(() => expect(canvas.queryByRole("alert")).toBeNull());
  },
};

/** 先に頼んだ読みが遅れて失敗しても、あとから描けた波形に失敗の文を付けない。 */
export const 古い読みが遅れて失敗する: Story = {
  render: 読み直せる,
  args: { peak: undefined },
  play: async ({ canvas, canvasElement, userEvent }) => {
    await waitFor(() => expect(labelOf(canvasElement)).toContain("%"));
    const { promise, reject } = Promise.withResolvers<never>();
    on(TakeWaveDocument).respond(() => promise);
    await userEvent.click(canvas.getByRole("button", { name: "読み直す" }));
    await waitFor(() => expect(on(TakeWaveDocument).sent()).toHaveLength(2));
    波形を答える();
    await userEvent.click(canvas.getByRole("button", { name: "読み直す" }));
    await waitFor(() => expect(on(TakeWaveDocument).sent()).toHaveLength(3));
    reject(new Error("遅れて届いた失敗"));
    await new Promise((resolve) => setTimeout(resolve, 50));
    await expect(canvas.queryByRole("alert")).toBeNull();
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
