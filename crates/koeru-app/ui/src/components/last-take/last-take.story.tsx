import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect, fn, waitFor } from "storybook/test";

import { LastTake } from ".";
import { leaseOf } from "~/components/project-gate/open.mock";
import { TakeWaveDocument } from "~/gql/graphql";
import { on, type ResponseError } from "~/lib/graphql/bridge.mock";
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

const 波形を読めない =
  (error: ResponseError, shown: string): NonNullable<Story["play"]> =>
  async ({ canvasElement }) => {
    await waitFor(() =>
      expect(canvasElement.querySelector("[role='alert']")).toHaveTextContent(shown),
    );
    await expect(canvasElement.textContent).not.toContain(error.message);
  };

const 一時的: ResponseError = {
  message: "ファイルを読み書きできませんでした。もう一度試してください。",
  extensions: { code: "wav.io_failed", class: "transient_io" },
};

/** 録音は保存できている。 録り直しを勧めているように読ませない。 */
export const 波形だけ読めない: Story = {
  beforeEach: () => on(TakeWaveDocument).fail(一時的),
  play: 波形を読めない(
    一時的,
    "録音は保存できています。ただ、波形を読み込めませんでした。画面を開き直すと、もう一度読み込みます。",
  ),
};

const 権限が無い: ResponseError = {
  message: "保存先に読み書きできません。空き容量と、フォルダの権限を確かめてください。",
  extensions: { code: "wav.io_failed", class: "storage" },
};

export const 波形を読む権限が無い: Story = {
  beforeEach: () => on(TakeWaveDocument).fail(権限が無い),
  play: 波形を読めない(
    権限が無い,
    "録音は保存できています。ただ、波形を読み込めませんでした。保存先のフォルダの権限を確かめてください。",
  ),
};

const 理由が言えない: ResponseError = {
  message: "想定していない失敗が起きました。もう一度やっても直らないときは、報告してください。",
  extensions: { code: "runtime.poisoned", class: "internal" },
};

export const 波形を読めない理由が言えない: Story = {
  beforeEach: () => on(TakeWaveDocument).fail(理由が言えない),
  play: 波形を読めない(
    理由が言えない,
    "録音は保存できています。ただ、波形を読む途中で、想定していない失敗が起きました。画面を開き直しても直らないときは、報告してください。",
  ),
};

const 壊れている: ResponseError = {
  message: "保存された内容が壊れていて、読めません。",
  extensions: { code: "wav.io_failed", class: "corrupt" },
};

/** 開き直しても直らない。 使える音が無いことと、次の手を言う。 */
export const 録音のファイルが壊れている: Story = {
  beforeEach: () => on(TakeWaveDocument).fail(壊れている),
  play: 波形を読めない(
    壊れている,
    "この録音のファイルが壊れているか、足りないので、波形を出せません。別の回を使うか、録り直してください。",
  ),
};

export const 収録中: Story = { args: { busy: true } };
