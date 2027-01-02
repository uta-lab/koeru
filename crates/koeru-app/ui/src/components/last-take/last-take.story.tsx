import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect, fn, waitFor } from "storybook/test";

import { LastTake } from ".";
import { leaseOf } from "~/components/project-gate/open.mock";
import { 波形を答える, 録れたテイク } from "~/lib/recording.mock";
import { 切り出し, 切り出しを答える } from "~/lib/review.mock";

const meta = {
  title: "領域/LastTake",
  component: LastTake,
  args: {
    lease: leaseOf("11111111-1111-4111-8111-111111111111"),
    take: 録れたテイク(),
    rowText: "た ち つ て と",
    units: 5,
    busy: false,
    onListen: fn(),
    onRetake: fn(),
    onOpen: fn(),
  },
  decorators: [(Story) => <div className="w-80">{Story()}</div>],
  beforeEach: () => {
    切り出しを答える(切り出し(["た", "ち", "つ", "て", "と"]));
    波形を答える();
  },
} satisfies Meta<typeof LastTake>;

export default meta;
type Story = StoryObj<typeof meta>;

export const 録れた: Story = {
  play: async ({ canvasElement }) => {
    /*
     * 評価語を出さない（`DEC-9RGPBB`）。測った値だけを出す。
     * 単位も省かない（`docs/reports/ux/direction.md`）。
     */
    const text = canvasElement.textContent ?? "";
    for (const word of ["小さすぎ", "歪ん", "ちょうどよい", "うまく"]) {
      await expect(text).not.toContain(word);
    }
    await expect(text).toContain("秒");
    // ピーク -3 dBFS を割合で、前後の余白を秒で出す。
    await expect(text).toContain("71%");
    await expect(text).toContain("0.42 秒");
    await expect(text).toContain("0.38 秒");
    // 取れた音の帯を、波形の下に読む順で並べる（`REQ-QX54CN`）。
    await waitFor(() => expect(canvasElement.textContent).toContain("たちつてと"));
  },
};

export const 声を見つけられなかった: Story = {
  args: { take: 録れたテイク({ voiced: false }) },
  beforeEach: () => {
    // 切り出しが1つも取れていないので、帯は出ない。
    切り出しを答える([]);
    波形を答える();
  },
};

export const とぎれた: Story = {
  args: {
    take: 録れたテイク({
      validity: "INVALIDATED_BY_DROPOUT",
      capture: { discontinuities: 3, peakDbfs: -3, leadingMarginMs: 420, trailingMarginMs: 380 },
      voiced: false,
    }),
  },
  play: async ({ canvasElement }) => {
    await expect(canvasElement.querySelector("[role='alert']")).toHaveTextContent(
      "音が 3 回とぎれました。",
    );
  },
};

/** 本人がやめた回。 失敗として出さず、録れたとも言わない。 */
export const 途中でやめた: Story = {
  args: { take: 録れたテイク({ durationMs: 900, validity: "INTERRUPTED", voiced: false }) },
  play: async ({ canvas, canvasElement }) => {
    await expect(canvas.queryByRole("alert")).toBeNull();
    await expect(canvasElement).toHaveTextContent(
      "途中でやめた回です。使わずに残してあり、同じ行がもう一度出てきます。",
    );
    await expect(canvasElement).not.toHaveTextContent("とぎれました");
    await expect(canvasElement).not.toHaveTextContent("声を見つけられませんでした");
  },
};

/** 途中でやめたことを言っても、とぎれていたことは隠さない。 */
export const 途中でやめた回がとぎれていた: Story = {
  args: {
    take: 録れたテイク({
      durationMs: 900,
      validity: "INTERRUPTED",
      capture: { discontinuities: 2, peakDbfs: -3, leadingMarginMs: 420, trailingMarginMs: 0 },
    }),
  },
  play: async ({ canvasElement }) => {
    await expect(canvasElement).toHaveTextContent("途中でやめた回です。");
    await expect(canvasElement).toHaveTextContent("音も 2 回とぎれました。");
  },
};

export const 収録中: Story = { args: { busy: true } };
