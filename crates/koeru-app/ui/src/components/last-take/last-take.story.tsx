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

const ファイルを使えない文 =
  "この録音のファイルが壊れているか、見つからないので、波形を出せません。保存先のディスクがつながっていても出ないときは、別の回を使うか、録り直してください。";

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
    "録音は保存できています。ただ、波形を読み込めませんでした。あとでこの行を開くと、もう一度読み込みます。",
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
    "録音は保存できています。ただ、波形を読む途中で、想定していない失敗が起きました。あとでこの行を開いても波形が出ないときは、報告してください。",
  ),
};

const 壊れている: ResponseError = {
  message: "保存された内容が壊れていて、読めません。",
  extensions: { code: "wav.io_failed", class: "corrupt" },
};

/** 開き直しても直らない。 使える音が無いことと、次の手を言う。 */
export const 録音のファイルが壊れている: Story = {
  beforeEach: () => on(TakeWaveDocument).fail(壊れている),
  play: 波形を読めない(壊れている, ファイルを使えない文),
};

const 扱わない形式: ResponseError = {
  message: "想定していない失敗が起きました。もう一度やっても直らないときは、報告してください。",
  extensions: { code: "wav.unsupported_format", class: "unsupported" },
};

/** 再生も書き出しもできない。 保存できているとは言わない。 */
export const 扱わない形式の録音: Story = {
  beforeEach: () => on(TakeWaveDocument).fail(扱わない形式),
  play: 波形を読めない(扱わない形式, ファイルを使えない文),
};

/** 台帳の失敗では録音は無事かもしれない。 元の文のまま出し、録り直しを勧めない。 */
const 台帳を読めない =
  (error: ResponseError): NonNullable<Story["play"]> =>
  async ({ canvas }) => {
    await expect(await canvas.findByRole("alert")).toHaveTextContent(
      new RegExp(`^${error.message}$`),
    );
  };

const 台帳が壊れている: ResponseError = {
  message: "保存された内容が壊れていて、読めません。",
  extensions: { code: "ledger.db_failed", class: "corrupt" },
};

export const 波形の前に台帳が壊れている: Story = {
  beforeEach: () => on(TakeWaveDocument).fail(台帳が壊れている),
  play: 台帳を読めない(台帳が壊れている),
};

const 空きが無い: ResponseError = {
  message: "保存先に読み書きできません。空き容量と、フォルダの権限を確かめてください。",
  extensions: { code: "ledger.db_failed", class: "storage" },
};

export const 波形の前に台帳の空きが無い: Story = {
  beforeEach: () => on(TakeWaveDocument).fail(空きが無い),
  play: 台帳を読めない(空きが無い),
};

export const 収録中: Story = { args: { busy: true } };
