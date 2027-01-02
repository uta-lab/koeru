import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect, fn, mocked } from "storybook/test";

import { LastTake } from ".";
import { leaseOf } from "~/components/project-gate/open.mock";
import { api } from "~/lib/ipc";
import type { OtoView } from "~/lib/ipc";
import { 波形を答える, 録れたテイク } from "~/lib/recording.mock";

/** 1行から5音取れた（`REQ-QX54CN`）。 */
const otos: OtoView[] = ["た", "ち", "つ", "て", "と"].map((alias, i) => ({
  alias,
  offset_ms: 120 + i * 600,
  consonant_ms: 92,
  cutoff_ms: -420,
  preutterance_ms: 152,
  overlap_ms: 48,
}));

const meta = {
  title: "領域/LastTake",
  component: LastTake,
  args: {
    lease: leaseOf("11111111-1111-4111-8111-111111111111"),
    voiceId: "11111111-1111-4111-8111-111111111111",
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
    mocked(api.otosOfTake).mockResolvedValue(otos);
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
  },
};

export const 声を見つけられなかった: Story = {
  args: { take: 録れたテイク({ voiced: false }) },
  beforeEach: () => {
    // 切り出しが1つも取れていないので、帯は出ない。
    mocked(api.otosOfTake).mockResolvedValue([]);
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

export const 収録中: Story = { args: { busy: true } };
