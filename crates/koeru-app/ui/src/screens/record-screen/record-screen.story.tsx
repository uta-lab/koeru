import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect, userEvent, waitFor, within } from "storybook/test";

import { RecordScreen } from ".";
import { AppShell } from "~/components/app-shell";
import { NAGI, 棚_三つ } from "~/components/app-shell/fixtures";
import { ProjectGate, ProjectSession } from "~/components/project-gate";
import { leaseOf, 開ける } from "~/components/project-gate/open.mock";
import { boardPitch, boardWave } from "~/components/record-timeline/fixture";
import { makeFragmentData } from "~/gql";
import {
  AdoptTakeDocument,
  ChooseRecordingOrderDocument,
  CurrentCaptureDocument,
  CurrentInputDocument,
  FinishTakeDocument,
  type FinishTakeMutation,
  InputEnvelopeDocument,
  RecordingInputDocument,
  RecordingProgressDocument,
  RecordingRowsDocument,
  RecordScreenDocument,
  RecordSidebar_SongFragmentDoc,
  type RecordSidebar_SongFragment,
  RenameTakeDocument,
  SetGuideTempoDocument,
  SongPlanDocument,
  StartTakeDocument,
  TakeDerivationDocument,
  type StartTakeMutation,
} from "~/gql/graphql";
import { on, stream } from "~/lib/graphql/bridge.mock";
import type { CaptureId, Revision, RowId, SongId } from "~/lib/graphql/scalars";
import { 入力, 始まった, 確定できない, 貸与が切れていた } from "~/lib/input-lease.mock";
import {
  ガイドを答える,
  テイク,
  テンポ,
  波形を答える,
  派生物を答える,
  行,
  行を答える,
  進み具合を答える,
  録れた,
  音高を答える,
} from "~/lib/recording.mock";
import { withRouter } from "~/lib/story-router";
import { type MockSubbank, 枠を返す } from "~/lib/subbanks.mock";

const NORMAL = "1";
const WHISPER = "2";

const rows = [
  行("n1", "あ い う え お", {
    subbank: NORMAL,
    takes: [テイク(11, 1), テイク(12, 2, { label: "ちょい明め" })],
  }),
  行("n2", "か き く け こ", { subbank: NORMAL }),
  行("n3", "さ し す せ そ", { subbank: NORMAL }),
  行("w1", "た ち つ て と", { subbank: WHISPER }),
  行("w2", "な に ぬ ね の", { subbank: WHISPER }),
];

const subbank = (id: string, voiceColor: string, done: number, total: number): MockSubbank => ({
  id,
  voiceColor,
  method: "CVVC",
  tone: { midi: 57, name: "A3" },
  progress: { recordedRows: done, rows: total },
  hasTakes: done > 0,
});

/** 次に録る行。 枠を指していれば、その枠の録る順の先頭。 */
const 次は = (
  next: { id: string; prompt: string },
  mode: "COVERAGE_EFFICIENCY" | "SONG_BANK_FIRST" = "COVERAGE_EFFICIENCY",
) =>
  進み具合を答える((sb) => ({
    covered: 5,
    required: 25,
    mode,
    next: sb === WHISPER ? { id: "w1", prompt: "た ち つ て と" } : next,
    remaining: { seconds: 240, rows: 4 },
    subbanks: [],
  }));

const N2 = { id: "n2", prompt: "か き く け こ" };
const N3 = { id: "n3", prompt: "さ し す せ そ" };

const FIRST_SONG: RecordSidebar_SongFragment = {
  id: "s1" as SongId,
  title: "かえるの合唱",
  singability: "UNAVAILABLE",
  range: null,
  coverage: { covered: 5, required: 24, missingRows: 3 },
  key: { rescuingTone: null },
};

/** 左の列に出す曲を決める。 */
const 曲バンク = (bank: readonly RecordSidebar_SongFragment[]) => {
  on(RecordScreenDocument).respond(() => ({
    project: {
      __typename: "Project",
      repertoire: {
        bank: bank.map((s) => makeFragmentData(s, RecordSidebar_SongFragmentDoc)),
      },
    },
  }));
};

const pitch = {
  hop: 256,
  hz: Array.from({ length: 520 }, (_, i) =>
    i < 40 || i > 470 || i % 86 < 6 ? null : 220 * 2 ** (Math.sin(i / 60) / 12),
  ),
};

/** 外枠ごと出す。 サイドバーを畳むこととツールバーの右端は、外枠が無いと見えない。 */
const framed = (search: string) => (
  <div className="h-225 w-360">
    {withRouter(
      <ProjectSession id={NAGI}>
        <AppShell
          voices={棚_三つ}
          selectedId={NAGI}
          subbanks={[
            { id: NORMAL, voiceColor: "Normal", tone: "A3", method: "CVVC" },
            { id: WHISPER, voiceColor: "Whisper", tone: "A3", method: "CVVC" },
          ]}
        >
          <ProjectGate>
            <RecordScreen />
          </ProjectGate>
        </AppShell>
      </ProjectSession>,
      `/record?id=${NAGI}${search}`,
    )}
  </div>
);

let rust: ReturnType<typeof 入力> | undefined;

const meta = {
  title: "画面/RecordScreen",
  component: RecordScreen,
  parameters: { layout: "fullscreen" },
  render: () => framed(""),
  beforeEach: () => {
    開ける();
    次は(N2);
    行を答える(rows);
    ガイドを答える();
    波形を答える();
    音高を答える(pitch);
    曲バンク([FIRST_SONG]);
    枠を返す(() => [subbank(NORMAL, "Normal", 1, 3), subbank(WHISPER, "Whisper", 0, 2)]);
    rust = 入力({ devices: [{ id: "mic-1", name: "内蔵マイク" }], chosen: "mic-1", open: true });
  },
} satisfies Meta<typeof RecordScreen>;

export default meta;
type Story = StoryObj<typeof meta>;

const sidebarToggle = (canvasElement: HTMLElement) =>
  within(canvasElement).findByRole("button", { name: "サイドバー" });

/** 待機。 中央は次に録る行で、ツールバーの右端に録る道具が並ぶ。 */
export const 待機: Story = {
  play: async ({ canvasElement }) => {
    const c = within(canvasElement);
    await expect(await c.findByRole("img", { name: "か き く け こ" })).toBeVisible();
    const tempoUp = c.getByRole("button", { name: "BPM を上げる" });
    await expect(tempoUp.closest("header")).not.toBeNull();
    await expect(tempoUp).toBeEnabled();
    await expect((await sidebarToggle(canvasElement)).getAttribute("aria-expanded")).toBe("true");
  },
};

/**
 * Tab と Enter だけで録って止める。 ショートカットは持たない。
 *
 * 数えているあいだと録っているあいだはサイドバーを畳み、テンポを変えさせない。
 * 止めたら確定して、次の行へ進む。
 */
export const ボタンだけで録る: Story = {
  beforeEach: () => ガイドを答える({ ...テンポ, leadInMs: 300 }),
  play: async ({ canvasElement }) => {
    const c = within(canvasElement);
    const record = await c.findByRole("button", { name: "録る" });
    record.focus();
    await userEvent.keyboard("{Enter}");

    await waitFor(() => expect(c.getByRole("button", { name: "止める" })).toBeVisible());
    await expect(on(StartTakeDocument).sent()).toEqual([
      { lease: leaseOf(NAGI), input: "input-1", subbank: null },
    ]);
    await expect(c.getByRole("button", { name: "BPM を上げる" })).toBeDisabled();
    await expect((await sidebarToggle(canvasElement)).getAttribute("aria-expanded")).toBe("false");

    // 止めるのも Tab で届くボタン。 確定したら台帳を読み直し、次の行へ進む。
    次は(N3);
    c.getByRole("button", { name: "止める" }).focus();
    await userEvent.keyboard("{Enter}");
    await waitFor(() => expect(on(FinishTakeDocument).sent()).toHaveLength(1));
    await expect(await c.findByRole("img", { name: "さ し す せ そ" })).toBeVisible();
    await waitFor(async () =>
      expect((await sidebarToggle(canvasElement)).getAttribute("aria-expanded")).toBe("true"),
    );
  },
};

/** 録っている途中で開いた画面。 手元に録音の識別子が無い。 */
const 録っている途中 = () => {
  rust = 入力({
    devices: [{ id: "mic-1", name: "内蔵マイク" }],
    chosen: "mic-1",
    open: true,
    recording: true,
  });
};

/**
 * 確定は数秒かかる。 続けて押しても確定は1回（`REQ-F5HF3B`）。
 *
 * 進み具合を読むのは確定が返ってから。 先に読むと、確定する前の台帳の行へ進む。
 */
export const 確定を待つ: Story = {
  beforeEach: 録っている途中,
  play: async ({ canvasElement }) => {
    const c = within(canvasElement);
    const finishing = Promise.withResolvers<FinishTakeMutation>();
    on(FinishTakeDocument).respond(() => finishing.promise);
    const stop = await c.findByRole("button", { name: "止める" });
    const read = on(RecordingProgressDocument).sent().length;

    await userEvent.dblClick(stop);
    await expect(on(FinishTakeDocument).sent()).toHaveLength(1);
    await expect(on(RecordingProgressDocument).sent()).toHaveLength(read);
    await expect(c.getByRole("img", { name: N2.prompt })).toBeVisible();

    次は(N3);
    finishing.resolve(録れた);
    await expect(await c.findByRole("img", { name: N3.prompt })).toBeVisible();
    await expect(on(FinishTakeDocument).sent()).toHaveLength(1);
  },
};

const 止めるを押す = async (canvasElement: HTMLElement) =>
  userEvent.click(await within(canvasElement).findByRole("button", { name: "止める" }));

/** 途中で開いた画面からも、いま録っている1回を指して止められる。 */
export const 別の画面で始めた録音を止める: Story = {
  beforeEach: 録っている途中,
  play: async ({ canvasElement }) => {
    await 止めるを押す(canvasElement);
    await expect(
      await within(canvasElement).findByText("録れました。音高を選ぶと歌います"),
    ).toBeInTheDocument();
    await expect(on(FinishTakeDocument).sent()).toMatchObject([
      { lease: leaseOf(NAGI), capture: "capture" },
    ]);
  },
};

/** 一時的に読み書きできないときの文。 保存できたあとに出すと、録り直しの勧めに読める。 */
const もう一度 = "ファイルを読み書きできませんでした。もう一度試してください。";

/** 確定したかが分からなければ、同じ識別子で1回だけ送り直す。 テイクは増えない。 */
export const 確定の答えが届かない: Story = {
  beforeEach: () => {
    録っている途中();
    let lost = true;
    on(FinishTakeDocument).respond(() => {
      if (!lost) return 録れた;
      lost = false;
      throw new Error("届かなかった");
    });
  },
  play: async ({ canvasElement }) => {
    const c = within(canvasElement);
    await 止めるを押す(canvasElement);
    await expect(await c.findByText("録れました。音高を選ぶと歌います")).toBeInTheDocument();
    await expect(c.queryByRole("alert")).toBeNull();
    const sent = on(FinishTakeDocument).sent();
    await expect(sent).toHaveLength(2);
    await expect(sent[1]).toEqual(sent[0]);
  },
};

/** 確定していないと分かる失敗は送り直さず、理由を出す。 */
export const 確定していないと分かる: Story = {
  beforeEach: () => {
    録っている途中();
    on(FinishTakeDocument).fail({
      message: もう一度,
      extensions: { outcome: "not_committed" },
    });
  },
  play: async ({ canvasElement }) => {
    await 止めるを押す(canvasElement);
    await expect(await within(canvasElement).findByRole("alert")).toHaveTextContent(もう一度);
    await expect(on(FinishTakeDocument).sent()).toHaveLength(1);
  },
};

/** 録っている途中でマイクが外れ、録音が捨てられていた。 確定を送らない。 */
export const 止める前に録音が捨てられていた: Story = {
  beforeEach: 録っている途中,
  play: async ({ canvasElement }) => {
    const c = within(canvasElement);
    await c.findByRole("button", { name: "止める" });
    rust?.録り終える();
    await 止めるを押す(canvasElement);
    await expect(await c.findByRole("alert")).toHaveTextContent("収録していない");
    await expect(on(FinishTakeDocument).sent()).toHaveLength(0);
  },
};

/** 確定したテイクを2回とも読めない。 保存できたことを言い、録り直しを勧めない。 */
export const 保存できたが答えを読めない: Story = {
  beforeEach: () => {
    録っている途中();
    on(FinishTakeDocument).fail({
      message: もう一度,
      path: ["finishTake", "outcome", "take"],
      extensions: { outcome: "unknown" },
    });
  },
  play: async ({ canvasElement }) => {
    await 止めるを押す(canvasElement);
    await expect(await within(canvasElement).findByRole("alert")).toHaveTextContent(
      "録れました。保存はできています。ただ、録れたものを読み込めませんでした。",
    );
    await expect(on(FinishTakeDocument).sent()).toHaveLength(2);
  },
};

/** 保存できたあと、次に録る行だけを読めない。 */
export const 保存できたが次の行を読めない: Story = {
  beforeEach: 録っている途中,
  play: async ({ canvasElement }) => {
    const c = within(canvasElement);
    await c.findByRole("button", { name: "止める" });
    on(RecordingProgressDocument).fail({ message: もう一度 });
    await 止めるを押す(canvasElement);
    await expect(await c.findByRole("alert")).toHaveTextContent(
      "次に録る行を読み込めませんでした。",
    );
    await expect(c.queryByText(もう一度)).toBeNull();
  },
};

/** 止めたあとに出る1行。 */
const 止めると出る = (準備: () => void, 文: string): Story => ({
  beforeEach: () => {
    録っている途中();
    準備();
  },
  play: async ({ canvasElement }) => {
    const c = within(canvasElement);
    await 止めるを押す(canvasElement);
    await expect(await c.findByText(文)).toBeInTheDocument();
    await expect(c.queryByRole("alert")).toBeNull();
  },
});

/** テイクは保存できている。 落ちた工程の文を添え、録り直しを促さない（`DEC-F4THVT`）。 */
export const 確定のあとで解析が落ちた: Story = 止めると出る(
  () =>
    派生物を答える({
      analysis: { __typename: "AnalysisFailed", message: "解析が時間内に終わらなかった" },
      entries: [],
    }),
  "録れました。保存はできています。解析が時間内に終わらなかった",
);

/** 確定したテイクを読み返せなくても、録れなかったとは言わない。 */
export const 確定したテイクを読めない: Story = 止めると出る(
  () => on(TakeDerivationDocument).fail({ message: もう一度 }),
  "録れました。保存はできています。ただ、音を整えた結果を読み込めませんでした。",
);

export const 発声を見つけられない: Story = 止めると出る(
  () => 派生物を答える({ entries: [] }),
  "録れましたが、発声を見つけられませんでした",
);

/** 確定したか分からないと名乗る失敗の枝。 送り直すと、テイクが返る。 */
export const 確定したか分からない失敗: Story = 止めると出る(() => {
  let first = true;
  on(FinishTakeDocument).respond(() => {
    if (!first) return 録れた;
    first = false;
    return {
      finishTake: {
        outcome: {
          __typename: "StorageProblem",
          commit: "UNKNOWN",
          code: "ledger.db_failed",
          message: "台帳を読めない",
        },
      },
    };
  });
}, "録れました。音高を選ぶと歌います");

/** 録っているかを読めないうちは、録音は続いている。 「止める」を戻し、もう一度押せる。 */
export const 止めるときに読めない: Story = {
  beforeEach: 録っている途中,
  play: async ({ canvasElement }) => {
    const c = within(canvasElement);
    await c.findByRole("button", { name: "止める" });
    on(CurrentCaptureDocument).fail({ message: もう一度 });
    await 止めるを押す(canvasElement);
    await expect(await c.findByRole("alert")).toHaveTextContent(もう一度);
    await expect(await c.findByRole("button", { name: "止める" })).toBeEnabled();
    await expect(on(FinishTakeDocument).sent()).toHaveLength(0);
  },
};

const 断られた = (
  commit: "NOT_COMMITTED" | "UNKNOWN",
  code: string,
  message: string,
): FinishTakeMutation => ({
  finishTake: { outcome: { __typename: "StorageProblem", commit, code, message } },
});

/** 書き込みの失敗。 録音はそこで終わっている。 */
const 書けない = () => {
  rust?.録り終える();
  return 断られた("NOT_COMMITTED", "wav.io_failed", "テイクの書き込みに失敗した");
};

/** 確定の前に台帳が落ちた。 Rust は録り続けている。 確定したか分からないので、1回ずつ送り直す。 */
const 台帳に書けない = 断られた("UNKNOWN", "ledger.db_failed", "台帳に書けない");

/**
 * 録っている途中で保存先に書けなくなった。 止めるのを待たずに止まり、原因と戻り方が出る。
 *
 * 直したら、そのまま次を録れる。 前の文は残さない。
 */
export const 録音中に書けなくなる: Story = {
  beforeEach: () => {
    すぐ録り始める();
    on(FinishTakeDocument).respond(書けない);
  },
  play: async ({ canvasElement }) => {
    const c = within(canvasElement);
    const input = stream(RecordingInputDocument);
    await userEvent.click(await c.findByRole("button", { name: "録る" }));
    await expect(await c.findByRole("button", { name: "止める" })).toBeVisible();
    await waitFor(() => expect(input.running()).toEqual([{ input: "input-1" }]));
    input.push({ inputEnvelope: { __typename: "InputEnvelopeFrame" } });
    await expect(on(FinishTakeDocument).sent()).toHaveLength(0);

    input.push({ inputEnvelope: { __typename: "StorageProblem" } });
    const alert = await c.findByRole("alert");
    await expect(alert).toHaveTextContent("保存先に書き込めなくなったので、録音を止めました");
    await expect(on(FinishTakeDocument).sent()).toHaveLength(1);
    await waitFor(() => expect(input.running()).toEqual([]));

    await userEvent.click(await c.findByRole("button", { name: "録る" }));
    await expect(await c.findByRole("button", { name: "止める" })).toBeVisible();
    await expect(c.queryByRole("alert")).toBeNull();
  },
};

/**
 * 確定を頼む前に落ちて、Rust の側に録音が残った。 「止める」を戻し、同じ知らせでは止め直さない。
 * 直す前に押しても、また戻る。 直したあとに押せば止まる。
 */
export const 書けなくなった録音が残る: Story = {
  beforeEach: () => {
    すぐ録り始める();
    on(FinishTakeDocument).respond(() => 台帳に書けない);
  },
  play: async ({ canvasElement }) => {
    const c = within(canvasElement);
    const input = stream(RecordingInputDocument);
    await userEvent.click(await c.findByRole("button", { name: "録る" }));
    await waitFor(() => expect(input.running()).toHaveLength(1));
    input.push({ inputEnvelope: { __typename: "StorageProblem" } });
    await expect(await c.findByRole("alert")).toHaveTextContent("保存先に書き込めなくなった");

    await expect(await c.findByRole("button", { name: "止める" })).toBeVisible();
    await waitFor(() => expect(input.running()).toHaveLength(1));
    await expect(on(FinishTakeDocument).sent()).toHaveLength(2);
    input.push({ inputEnvelope: { __typename: "StorageProblem" } });
    // 止め直すなら、録っているかを読んでから送る。 読み終えるまで待って、送っていないことを見る。
    await new Promise((r) => setTimeout(r, 200));
    await expect(on(FinishTakeDocument).sent()).toHaveLength(2);

    await userEvent.click(c.getByRole("button", { name: "止める" }));
    await waitFor(() => expect(on(FinishTakeDocument).sent()).toHaveLength(4));
    await expect(await c.findByRole("button", { name: "止める" })).toBeVisible();
    await expect(c.getByRole("alert")).toHaveTextContent("保存先に書き込めなくなった");

    on(FinishTakeDocument).respond(書けない);
    await userEvent.click(c.getByRole("button", { name: "止める" }));
    await waitFor(() => expect(c.getByRole("button", { name: "録る" })).toBeEnabled());
  },
};

/**
 * 止めるのも、録音が残っているかを読むのも落ちた。 「止める」を戻し、直ってから押すと保存できる。
 * 保存できたら、前の理由は消える。
 */
export const 止め直すと保存できる: Story = {
  beforeEach: () => {
    すぐ録り始める();
    let broken = 2;
    on(FinishTakeDocument).respond(() => {
      if (broken === 0) return 録れた;
      broken -= 1;
      on(CurrentCaptureDocument).fail({ message: "想定外の失敗が起きた" });
      return 台帳に書けない;
    });
  },
  play: async ({ canvasElement }) => {
    const c = within(canvasElement);
    await userEvent.click(await c.findByRole("button", { name: "録る" }));
    await 止めるを押す(canvasElement);
    await expect(await c.findByRole("alert")).toHaveTextContent("台帳に書けない");

    on(CurrentCaptureDocument).respond(() => ({
      project: {
        __typename: "Project",
        recording: { activeCapture: { id: "capture" as CaptureId } },
      },
    }));
    await 止めるを押す(canvasElement);
    await waitFor(() => expect(c.getByRole("button", { name: "録る" })).toBeEnabled());
    await expect(c.queryByRole("alert")).toBeNull();
    await expect(on(FinishTakeDocument).sent()).toHaveLength(3);
  },
};

/** 戻した「止める」を押したら、Rust はもう録っていなかった。 先に出した戻り方を消さない。 */
export const 止め直すともう録っていない: Story = {
  beforeEach: () => {
    すぐ録り始める();
    on(FinishTakeDocument).respond(() => 台帳に書けない);
  },
  play: async ({ canvasElement }) => {
    const c = within(canvasElement);
    await userEvent.click(await c.findByRole("button", { name: "録る" }));
    await userEvent.click(await c.findByRole("button", { name: "止める" }));
    await expect(await c.findByRole("alert")).toHaveTextContent("台帳に書けない");

    await c.findByRole("button", { name: "止める" });
    rust?.録り終える();
    await 止めるを押す(canvasElement);
    await waitFor(() => expect(c.getByRole("button", { name: "録る" })).toBeEnabled());
    await expect(c.getByRole("alert")).toHaveTextContent("台帳に書けない");
  },
};

/** 音源が閉じていた。 止める相手がもう無いので、「止める」を戻さない。 */
export const 止める前に音源が閉じていた: Story = {
  beforeEach: 録っている途中,
  play: async ({ canvasElement }) => {
    const c = within(canvasElement);
    await c.findByRole("button", { name: "止める" });
    on(CurrentCaptureDocument).respond(() => ({
      project: { __typename: "ProjectLeaseExpired", message: "この音源はもう閉じている" },
    }));
    await 止めるを押す(canvasElement);
    await expect(await c.findByRole("alert")).toHaveTextContent("この音源はもう閉じている");
    await waitFor(() => expect(c.getByRole("button", { name: "録る" })).toBeEnabled());
    await expect(on(FinishTakeDocument).sent()).toHaveLength(0);
  },
};

/**
 * 録音は終わっていて、書きかけの予定だけが台帳に残っている。 「止める」を戻さない。
 * 戻すと、押しても消えない。
 */
export const 途中で止まった録音が残っている: Story = {
  beforeEach: () => {
    録っている途中();
    on(FinishTakeDocument).respond(() => 確定できない);
  },
  play: async ({ canvasElement }) => {
    const c = within(canvasElement);
    await 止めるを押す(canvasElement);
    await expect(await c.findByRole("alert")).toHaveTextContent("途中で止まった録音が残っている");
    await waitFor(() => expect(c.getByRole("button", { name: "録る" })).toBeEnabled());
  },
};

/** 本人が止めたあとに失敗が返っても、同じ文が出る。 */
export const 止めたら書けなかったと分かる: Story = {
  beforeEach: () => {
    すぐ録り始める();
    on(FinishTakeDocument).respond(書けない);
  },
  play: async ({ canvasElement }) => {
    const c = within(canvasElement);
    await userEvent.click(await c.findByRole("button", { name: "録る" }));
    await userEvent.click(await c.findByRole("button", { name: "止める" }));
    await expect(await c.findByRole("alert")).toHaveTextContent("保存先に書き込めなくなった");
    await expect(on(FinishTakeDocument).sent()).toHaveLength(1);
  },
};

/** 助走を数えている。 押すと取りやめ、録りはじめない。 */
export const カウント: Story = {
  beforeEach: () => ガイドを答える({ ...テンポ, leadInMs: 60_000 }),
  play: async ({ canvasElement }) => {
    const c = within(canvasElement);
    await userEvent.click(await c.findByRole("button", { name: "録る" }));
    const counting = await c.findByRole("button", { name: /^止める カウント \d+$/ });
    await expect((await sidebarToggle(canvasElement)).getAttribute("aria-expanded")).toBe("false");
    await userEvent.click(counting);
    await expect(await c.findByRole("button", { name: "録る" })).toBeVisible();
    await expect(on(StartTakeDocument).sent()).toHaveLength(0);
  },
};

/** 波形の部品は、付いた直後に入力を1回読み直す。 読んだ回数を数える前に、済むのを待つ。 */
const 波形が付く = () =>
  waitFor(() => expect(stream(InputEnvelopeDocument).running()).toHaveLength(1));

/** 助走を数えない。 押すとすぐ録り始める。 */
const すぐ録り始める = () => ガイドを答える({ ...テンポ, leadInMs: 0 });

const 録るを押す = async (canvasElement: HTMLElement) =>
  userEvent.click(await within(canvasElement).findByRole("button", { name: "録る" }));

/** 次に録る行でなければ、その行を指して録り直す（`REQ-TZ67WK`）。 */
export const 行を指して録り直す: Story = {
  render: () => framed("&row=n1"),
  beforeEach: すぐ録り始める,
  play: async ({ canvasElement }) => {
    await 録るを押す(canvasElement);
    await expect(
      await within(canvasElement).findByRole("button", { name: "止める" }),
    ).toBeVisible();
    await expect(on(StartTakeDocument).sent()).toEqual([
      { lease: leaseOf(NAGI), input: "input-1", row: "n1" },
    ]);
  },
};

/** 録り始めの答えを待つあいだに続けて押しても、始めるのは1回（`REQ-F5HF3B`）。 */
export const 続けて押しても1回だけ始まる: Story = {
  beforeEach: すぐ録り始める,
  play: async ({ canvasElement }) => {
    const c = within(canvasElement);
    const starting = Promise.withResolvers<StartTakeMutation>();
    on(StartTakeDocument).respond(() => starting.promise);
    const record = await c.findByRole("button", { name: "録る" });
    await userEvent.click(record);
    await waitFor(() => expect(on(StartTakeDocument).sent()).toHaveLength(1));
    await userEvent.dblClick(record);

    starting.resolve(始まった);
    await expect(await c.findByRole("button", { name: "止める" })).toBeVisible();
    await expect(on(StartTakeDocument).sent()).toHaveLength(1);
  },
};

/**
 * 貸与を確かめてから録り始めるまでに、入力が開き直された。 自動では録り直さず、理由を出す。
 * 切れた貸与は捨てて読み直し、次に押すと新しい貸与を送る。
 */
export const 録る直前に入力が開き直された: Story = {
  beforeEach: () => {
    すぐ録り始める();
    on(StartTakeDocument).respond(({ input }) => {
      if (input !== "input-1") return 始まった;
      rust?.開き直す("mic-1");
      return 貸与が切れていた;
    });
  },
  play: async ({ canvasElement }) => {
    const c = within(canvasElement);
    await c.findByRole("button", { name: "録る" });
    await 波形が付く();
    const read = on(CurrentInputDocument).sent().length;
    await 録るを押す(canvasElement);
    await expect(await c.findByRole("alert")).toHaveTextContent(
      "マイクが切り替わったか、外れています。つながっているか確かめて、もう一度押してください。",
    );
    await expect(c.queryByRole("button", { name: "止める" })).toBeNull();
    // 録る前に1回、切れたと分かってからもう1回。
    await waitFor(() => expect(on(CurrentInputDocument).sent()).toHaveLength(read + 2));

    await 録るを押す(canvasElement);
    await expect(await c.findByRole("button", { name: "止める" })).toBeVisible();
    await expect(c.queryByRole("alert")).toBeNull();
    await expect(on(StartTakeDocument).sent()).toMatchObject([
      { input: "input-1" },
      { input: "input-2" },
    ]);
  },
};

/** 始まったか分からない失敗のあと、録っていれば「止める」を出す。 送り直さない。 */
const 録っていれば止められる = (失敗を答える: () => void): Story => ({
  beforeEach: () => {
    すぐ録り始める();
    失敗を答える();
  },
  play: async ({ canvasElement }) => {
    const c = within(canvasElement);
    await c.findByRole("button", { name: "録る" });
    rust?.録り始める();
    await 録るを押す(canvasElement);
    await expect(await c.findByRole("button", { name: "止める" })).toBeVisible();
    await expect(c.queryByRole("alert")).toBeNull();
    await expect(on(StartTakeDocument).sent()).toHaveLength(1);
  },
});

export const 答えが届かないが録っている: Story = 録っていれば止められる(() =>
  on(StartTakeDocument).respond(() => {
    throw new Error("届かなかった");
  }),
);

export const 想定外の失敗だが録っている: Story = 録っていれば止められる(() =>
  on(StartTakeDocument).fail({
    message: "想定していない失敗が起きました。もう一度やっても直らないときは、報告してください。",
    extensions: { outcome: "unknown" },
  }),
);

/** 書きかけを開いたあとに台帳を読めなかった。 失敗の枝が、確定したと名乗って返る。 */
export const 録り始めたあとで台帳を読めない: Story = 録っていれば止められる(() =>
  on(StartTakeDocument).respond(() => ({
    startTake: {
      outcome: { __typename: "StorageProblem", commit: "COMMITTED", message: "台帳を読めない" },
    },
  })),
);

/** 始まったか分からない失敗でも、録っていなければ元の失敗を出す。 */
export const 答えが届かず録ってもいない: Story = {
  beforeEach: () => {
    すぐ録り始める();
    on(StartTakeDocument).respond(() => {
      throw new Error("届かなかった");
    });
  },
  play: async ({ canvasElement }) => {
    const c = within(canvasElement);
    await 録るを押す(canvasElement);
    await expect(await c.findByRole("alert")).toHaveTextContent("届かなかった");
    await expect(c.getByRole("button", { name: "録る" })).toBeVisible();
    await expect(on(StartTakeDocument).sent()).toHaveLength(1);
  },
};

/** 始まっていないと分かる失敗では、録っているかを読まない。 */
export const 録り始めを断られる: Story = {
  beforeEach: () => {
    すぐ録り始める();
    on(StartTakeDocument).respond(() => ({
      startTake: {
        outcome: {
          __typename: "ActionRejected",
          commit: "NOT_COMMITTED",
          message: "録るべき行がもう無い",
        },
      },
    }));
  },
  play: async ({ canvasElement }) => {
    const c = within(canvasElement);
    await c.findByRole("button", { name: "録る" });
    await 波形が付く();
    const read = on(CurrentCaptureDocument).sent().length;
    await 録るを押す(canvasElement);
    await expect(await c.findByRole("alert")).toHaveTextContent("録るべき行がもう無い");
    await expect(c.getByRole("button", { name: "録る" })).toBeVisible();
    // 録る前に入力を確かめる1回だけ。
    await expect(on(CurrentCaptureDocument).sent()).toHaveLength(read + 1);
  },
};

/** 録音中に入ってきた。 Rust が録っているので「止める」から始まる。 */
export const 録音中: Story = {
  beforeEach: () => {
    入力({
      devices: [{ id: "mic-1", name: "内蔵マイク" }],
      chosen: "mic-1",
      open: true,
      recording: true,
    });
  },
  play: async ({ canvasElement }) => {
    const c = within(canvasElement);
    await expect(await c.findByRole("button", { name: "止める" })).toBeVisible();
    await expect(c.getByRole("button", { name: "BPM を下げる" })).toBeDisabled();
    await expect(c.getByRole("combobox", { name: "入力デバイス" })).toBeDisabled();
    await waitFor(async () =>
      expect((await sidebarToggle(canvasElement)).getAttribute("aria-expanded")).toBe("false"),
    );
  },
};

/** 録った行を選ぶと、採用テイクの波形と F0、テイクの切り替えが出る。 名前も変えられる。 */
export const 確定後: Story = {
  render: () => framed("&row=n1"),
  beforeEach: () => {
    on(RenameTakeDocument).respond(() => ({
      renameTake: { outcome: { __typename: "TakeRenamed" } },
    }));
  },
  play: async ({ canvasElement }) => {
    const c = within(canvasElement);
    await expect(await c.findByRole("img", { name: /^音高の記録。 中央は / })).toBeVisible();
    await expect(c.getByRole("img", { name: "入力の波形。ちょい明め" })).toBeVisible();
    await expect(c.getByRole("radio", { name: "ちょい明め" }).getAttribute("aria-checked")).toBe(
      "true",
    );

    await userEvent.click(c.getByRole("button", { name: "ちょい明め の名前を変える" }));
    const field = c.getByRole("textbox");
    await userEvent.clear(field);
    await userEvent.type(field, "明るめ{Enter}");
    await waitFor(() =>
      expect(on(RenameTakeDocument).sent()).toMatchObject([
        { lease: leaseOf(NAGI), take: "12", label: "明るめ" },
      ]),
    );
  },
};

/**
 * 採用を戻す（`REQ-TZ67WK`）。 送る版は、押したあとに読んだもの。 マイクを開くだけでも
 * 版は進むので、画面を開いたときの版では断られる。
 */
export const 採用を戻す: Story = {
  render: () => framed("&row=n1"),
  beforeEach: () => {
    on(AdoptTakeDocument).respond(() => ({
      adoptTake: { outcome: { __typename: "TakeAdopted" } },
    }));
  },
  play: async ({ canvasElement }) => {
    const c = within(canvasElement);
    const first = await c.findByRole("radio", { name: "テイク 1" });
    行を答える(rows, "7" as Revision);
    await userEvent.click(first);
    await waitFor(() =>
      expect(on(AdoptTakeDocument).sent()).toMatchObject([
        { lease: leaseOf(NAGI), row: "n1", take: "11", baseRevision: "7" },
      ]),
    );
    await expect(c.queryByRole("alert")).toBeNull();
  },
};

const 版が動いた = {
  adoptTake: {
    outcome: { __typename: "RevisionConflict" as const, message: "ほかの操作で変わりました。" },
  },
};

/**
 * 別の画面の確定を待つあいだに版が進んだ。 読み直した版と新しい識別子で、1回だけ送り直す。
 */
export const 採用が確定と重なる: Story = {
  render: () => framed("&row=n1"),
  beforeEach: () => {
    on(AdoptTakeDocument).respond(({ baseRevision }) => {
      if (baseRevision === "8") return { adoptTake: { outcome: { __typename: "TakeAdopted" } } };
      行を答える(rows, "8" as Revision);
      return 版が動いた;
    });
  },
  play: async ({ canvasElement }) => {
    const c = within(canvasElement);
    await userEvent.click(await c.findByRole("radio", { name: "テイク 1" }));
    await waitFor(() => expect(on(AdoptTakeDocument).sent()).toHaveLength(2));
    const [one, two] = on(AdoptTakeDocument).sent();
    await expect(one).toMatchObject({ row: "n1", take: "11", baseRevision: "1" });
    await expect(two).toMatchObject({ row: "n1", take: "11", baseRevision: "8" });
    await expect(two?.operationId).not.toBe(one?.operationId);
    await waitFor(() => expect(c.getByRole("radio", { name: "テイク 1" })).toBeEnabled());
    await expect(c.queryByRole("alert")).toBeNull();
  },
};

/** 送り直しても衝突したら、そこで止めて理由を出す。 */
export const 採用が続けて衝突する: Story = {
  render: () => framed("&row=n1"),
  beforeEach: () => on(AdoptTakeDocument).respond(() => 版が動いた),
  play: async ({ canvasElement }) => {
    const c = within(canvasElement);
    await userEvent.click(await c.findByRole("radio", { name: "テイク 1" }));
    await expect(await c.findByRole("alert")).toHaveTextContent("ほかの操作で変わりました。");
    await expect(on(AdoptTakeDocument).sent()).toHaveLength(2);
  },
};

/** 消した枠を指している。 空の一覧にせず、理由を出す。 */
export const 枠が無い: Story = {
  render: () => framed("&subbank=99"),
  play: async ({ canvasElement }) => {
    await expect(await within(canvasElement).findByRole("alert")).toHaveTextContent(
      "指した枠がこの版に無い",
    );
  },
};

/** 確定のあとの読みが失敗しても、テイクは台帳にある。 一覧は読み直す。 */
export const 確定のあとの読みが失敗する: Story = {
  beforeEach: () => {
    入力({
      devices: [{ id: "mic-1", name: "内蔵マイク" }],
      chosen: "mic-1",
      open: true,
      recording: true,
    });
  },
  play: async ({ canvasElement }) => {
    const c = within(canvasElement);
    const stop = await c.findByRole("button", { name: "止める" });
    const read = on(RecordingRowsDocument).sent().length;
    on(RecordingProgressDocument).respond(() => ({
      project: { __typename: "ProjectLeaseExpired", message: "音源を開き直してください。" },
    }));
    await userEvent.click(stop);
    await expect(await c.findByRole("alert")).toHaveTextContent("音源を開き直してください。");
    await waitFor(() => expect(on(RecordingRowsDocument).sent().length).toBeGreaterThan(read));
  },
};

/** 断られた理由を出し、テンポは元のまま。 もう一度押すと、新しい指示として送る。 */
export const テンポを変えられない: Story = {
  beforeEach: () => {
    on(SetGuideTempoDocument).respond(() => ({
      setGuideTempo: {
        outcome: { __typename: "ActionRejected", message: "そのテンポにはできません。" },
      },
    }));
  },
  play: async ({ canvasElement }) => {
    const c = within(canvasElement);
    await userEvent.click(await c.findByRole("button", { name: "BPM を上げる" }));
    await expect(await c.findByRole("alert")).toHaveTextContent("そのテンポにはできません。");
    await expect(c.getByText("120")).toBeVisible();
    await waitFor(() => expect(c.getByRole("button", { name: "BPM を上げる" })).toBeEnabled());
    await userEvent.click(c.getByRole("button", { name: "BPM を上げる" }));
    await waitFor(() => expect(on(SetGuideTempoDocument).sent()).toHaveLength(2));
    const [one, two] = on(SetGuideTempoDocument).sent();
    await expect(one).toMatchObject({ lease: leaseOf(NAGI), bpm: 125 });
    await expect(two?.operationId).not.toBe(one?.operationId);
  },
};

/** 録る順を変えられなかった理由を出す。 */
export const 録る順を変えられない: Story = {
  beforeEach: () => {
    on(ChooseRecordingOrderDocument).respond(() => ({
      chooseRecordingOrder: {
        outcome: { __typename: "ProjectLeaseExpired", message: "音源を開き直してください。" },
      },
    }));
  },
  play: async ({ canvasElement }) => {
    const c = within(canvasElement);
    (await c.findByRole("combobox", { name: "収録順" })).focus();
    await userEvent.keyboard("{Enter}");
    await userEvent.click(
      await within(document.body).findByRole("option", { name: "曲バンク優先" }),
    );
    await expect(await c.findByRole("alert")).toHaveTextContent("音源を開き直してください。");
    await expect(on(ChooseRecordingOrderDocument).sent()).toMatchObject([
      { lease: leaseOf(NAGI), mode: "SONG_BANK_FIRST" },
    ]);
  },
};

/*
 * S04 のボードと同じ値の場面。 ボードと重ねて撮り、差が DEC-W0WJQA の差だけかを見る。
 *
 * ナギの Normal A3 CVVC、行は 93 / 131、いまの行は「ぱぱぴぷぺぽんば」でエイリアスは 15 個、
 * テイクは「テイク 1」と「ちょい弱め」、BPM 120、マイクは USB Audio CODEC。
 */
const BOARD_ROWS = [
  "な な に ぬ ね の ん は",
  "や や ゆ よ ん ま",
  "ら ら り る れ ろ ん わ",
  "ぱ ぱ ぴ ぷ ぺ ぽ ん ば",
  "ざ ざ じ ず ぜ ぞ ん だ",
  "ば ば び ぶ べ ぼ ん が",
  "が が ぎ ぐ げ ご ん ぱ",
  "きゃ きゃ きゅ きぇ きょ ん ぎゃ",
  "しゃ しゃ しゅ しぇ しょ ん じゃ",
  "ちゃ ちゃ ちゅ ちぇ ちょ ん にゃ",
  "ひゃ ひゃ ひゅ ひぇ ひょ ん びゃ",
  "みゃ みゃ みゅ みぇ みょ ん りゃ",
  "ふぁ ふぁ ふぃ ふぇ ふぉ ん ゔぁ",
  "つぁ つぁ つぃ つぇ つぉ ん てぃ",
  "うぃ うぃ うぇ うぉ ん いぇ",
  "でぃ でぃ どぅ でゅ ん とぅ",
];

const BOARD_ALIASES = [
  "- ぱ",
  "ぱ",
  "a p",
  "ぴ",
  "i p",
  "ぷ",
  "u p",
  "ぺ",
  "e p",
  "ぽ",
  "o n",
  "ん",
  "n b",
  "ば",
  "a -",
];

const boardRows = () => {
  const listed = BOARD_ROWS.map((prompt, i) =>
    i === 3
      ? {
          ...行(`b${i}`, prompt, {
            aliases: BOARD_ALIASES,
            takes: [
              テイク(11, 1, { durationMs: 4000 }),
              テイク(12, 2, { durationMs: 4000, label: "ちょい弱め" }),
            ],
          }),
          // 次に録る行なので、印は録っていない行のもの。
          state: "UNRECORDED" as const,
        }
      : 行(`b${i}`, prompt, { takes: i < 3 ? [テイク(100 + i, 1)] : [] }),
  );
  // 一覧の下は見えない。 数をボードに合わせるだけの行（録ったものを 90 行）。
  const rest = Array.from({ length: 131 - listed.length }, (_, i) =>
    行(`x${i}`, "あ い う え お", { takes: i < 90 ? [テイク(1000 + i, 1)] : [] }),
  );
  return [...listed, ...rest];
};

const boardSong = (
  id: string,
  title: string,
  low: string,
  high: string,
  over: { covered?: number; missingRows?: number; rescuingTone?: string } = {},
): RecordSidebar_SongFragment => ({
  id: id as SongId,
  title,
  singability: over.missingRows === undefined ? "COMPLETE" : "UNAVAILABLE",
  range: { low: { name: low }, high: { name: high } },
  coverage: { covered: over.covered ?? 24, required: 24, missingRows: over.missingRows ?? 0 },
  key: {
    rescuingTone: over.rescuingTone === undefined ? null : { name: over.rescuingTone },
  },
});

const BOARD_SONGS: RecordSidebar_SongFragment[] = [
  boardSong("s1", "さくらさくら", "A3", "D4"),
  boardSong("s2", "帰り道ワルツ", "G3", "E4"),
  boardSong("s3", "ひかりのあと", "A3", "F4", { covered: 16, missingRows: 4 }),
  boardSong("s4", "夜明けのテスト", "D4", "A5", {
    covered: 10,
    missingRows: 6,
    rescuingTone: "D4",
  }),
];

/** テイクの波形。 ボードの棒（2マス目から）が同じ高さで出る点の列。 */
const boardPoints = (pixels: number) => {
  const bars = boardWave(266);
  return Array.from({ length: pixels }, (_, j) => {
    const amp = bars[j + 30] ?? 0.02;
    return [-amp, amp] as [number, number];
  });
};

export const ボード: Story = {
  render: () => framed(`&subbank=${encodeURIComponent(JSON.stringify(NORMAL))}`),
  beforeEach: () => {
    次は({ id: "b3", prompt: "ぱ ぱ ぴ ぷ ぺ ぽ ん ば" }, "SONG_BANK_FIRST");
    行を答える(boardRows());
    波形を答える(boardPoints);
    音高を答える(boardPitch(8));
    曲バンク(BOARD_SONGS);
    枠を返す(() => [subbank(NORMAL, "Normal", 93, 131)]);
    入力({ devices: [{ id: "usb", name: "USB Audio CODEC" }], chosen: "usb", open: true });
    on(SongPlanDocument).respond(() => ({
      project: {
        __typename: "Project",
        repertoire: {
          song: {
            plan: {
              rows: ["b3", "b4", "b5", "b6"].map((id) => ({
                id: id as RowId,
                prompt: "",
                moraCount: 1,
              })),
              covers: 4,
              unreachable: 0,
              estimatedSeconds: 0,
            },
          },
        },
      },
    }));
  },
  play: async ({ canvasElement }) => {
    const c = within(canvasElement);
    await expect(await c.findByRole("img", { name: "ぱ ぱ ぴ ぷ ぺ ぽ ん ば" })).toBeVisible();
    await userEvent.click(c.getByRole("button", { name: /^ひかりのあと/ }));
    await waitFor(() =>
      expect(c.getAllByRole("option", { name: /ひかりのあと に要る行$/ })).toHaveLength(4),
    );
    await expect(c.getByText("71%")).toBeVisible();
    await expect(c.getByRole("list", { name: "この行のエイリアス" }).children).toHaveLength(15);
  },
};

/** 枠を選ぶと、その枠の行だけを並べ、その枠の録る順から録る（`DEC-SN979J`）。 */
export const 枠を選んだ: Story = {
  // 枠の識別子は数字だけの文字列。 ルータは数に読めるものを引用符で包んで運ぶ。
  render: () => framed(`&subbank=${encodeURIComponent(JSON.stringify(WHISPER))}`),
  play: async ({ canvasElement }) => {
    const c = within(canvasElement);
    await expect(await c.findByRole("img", { name: "た ち つ て と" })).toBeVisible();
    await expect(on(RecordingProgressDocument).sent()).toMatchObject([
      { lease: leaseOf(NAGI), subbank: WHISPER },
    ]);
    const list = c.getByRole("listbox");
    await expect(within(list).getAllByRole("option")).toHaveLength(2);
    // カバレッジは枠の行で数える。
    await expect(c.getByText("0%")).toBeVisible();

    await userEvent.click(c.getByRole("button", { name: "録る" }));
    // 助走（1250 ms）を数えてから録りはじめる。
    await waitFor(
      () => expect(on(StartTakeDocument).sent()).toMatchObject([{ subbank: WHISPER }]),
      { timeout: 3000 },
    );
  },
};
