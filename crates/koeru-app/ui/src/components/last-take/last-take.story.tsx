import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect, fn, mocked } from "storybook/test";

import { LastTake } from ".";
import { leaseOf } from "~/components/project-gate/open.mock";
import { api } from "~/lib/ipc";
import type { OtoView, TakeView } from "~/lib/ipc";
import { 波形を答える } from "~/lib/recording.mock";

/** 1行から5音取れた（`REQ-QX54CN`）。 */
const otos: OtoView[] = ["た", "ち", "つ", "て", "と"].map((alias, i) => ({
  alias,
  offset_ms: 120 + i * 600,
  consonant_ms: 92,
  cutoff_ms: -420,
  preutterance_ms: 152,
  overlap_ms: 48,
}));

const thumbnail = Array.from({ length: 512 }, (_, i) => {
  const t = i / 512;
  return Math.round(255 * Math.exp(-((t - 0.45) ** 2) / 0.02));
});

const take: TakeView = {
  take_id: 12,
  row_id: "s006",
  duration_ms: 3100,
  peak: 0.71,
  thumbnail,
  has_oto: true,
  confidence: 0.82,
  discontinuities: 0,
  invalidated: false,
  preroll_ms: 500,
  peak_dbfs: -3.0,
  leading_margin_ms: 420,
  trailing_margin_ms: 380,
  has_required_margins: true,
  followup: null,
};

const meta = {
  title: "領域/LastTake",
  component: LastTake,
  args: {
    lease: leaseOf("11111111-1111-4111-8111-111111111111"),
    voiceId: "11111111-1111-4111-8111-111111111111",
    take,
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
  },
};

export const 声を見つけられなかった: Story = {
  args: { take: { ...take, has_oto: false, confidence: null } },
  beforeEach: () => {
    // 切り出しが1つも取れていないので、帯は出ない。
    mocked(api.otosOfTake).mockResolvedValue([]);
    波形を答える();
  },
};

export const とぎれた: Story = {
  args: { take: { ...take, invalidated: true, discontinuities: 3, has_oto: false } },
  play: async ({ canvasElement }) => {
    await expect(canvasElement.querySelector("[role='alert']")).not.toBeNull();
  },
};

export const 収録中: Story = { args: { busy: true } };
