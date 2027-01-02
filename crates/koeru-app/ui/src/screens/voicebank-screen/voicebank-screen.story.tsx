import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect, mocked, userEvent, waitFor, within } from "storybook/test";

import { VoicebankScreen } from ".";
import { AppShell } from "~/components/app-shell";
import { NAGI, NEW_VOICE_2, 棚_三つ } from "~/components/app-shell/fixtures";
import { ProjectGate, ProjectSession } from "~/components/project-gate";
import { leaseOf, 開ける } from "~/components/project-gate/open.mock";
import { 配布の面 } from "~/lib/distribution.mock";
import {
  ChooseImageColorDocument,
  type RecordingMethod,
  RemoveSubbankDocument,
  ReviseSubbankDocument,
  SongPlanDocument,
  type SongPlanQuery,
  VoicebankDocument,
  type VoicebankQuery,
} from "~/gql/graphql";
import { on } from "~/lib/graphql/bridge.mock";
import type { Revision, RowId, SongId } from "~/lib/graphql/scalars";
import { api } from "~/lib/ipc";
import { テイク, 行, 行を答える, 進み具合を答える } from "~/lib/recording.mock";
import { withRouter } from "~/lib/story-router";
import { type MockSubbank, 枠を返す } from "~/lib/subbanks.mock";
import type { ImageColor } from "~/lib/voice-color";

const tone = (midi: number, name: string) => ({ midi, name });

const subbank = (
  id: string,
  voiceColor: string,
  t: ReturnType<typeof tone>,
  method: RecordingMethod,
  done: number,
  total: number,
): MockSubbank => ({
  id,
  voiceColor,
  method,
  tone: t,
  progress: { recordedRows: done, rows: total },
  hasTakes: done > 0,
});

const A3 = tone(57, "A3");
const G4 = tone(67, "G4");
const C5 = tone(72, "C5");

/** ボード（S06-Voice）の7枠。 */
const SUBBANKS: MockSubbank[] = [
  subbank("sb-normal-a3", "Normal", A3, "CVVC", 93, 131),
  subbank("sb-normal-g4", "Normal", G4, "CVVC", 31, 131),
  subbank("sb-whisper-a3", "Whisper", A3, "CVVC", 10, 131),
  subbank("sb-whisper-g4", "Whisper", G4, "CVVC", 0, 131),
  subbank("sb-whisper-c5", "Whisper", C5, "SEQUENTIAL", 0, 261),
  subbank("sb-growl-a3", "Growl", A3, "SINGLE", 29, 29),
  subbank("sb-growl-c5", "Growl", C5, "SINGLE", 13, 29),
];

const row = (id: string, subbankId: string, takes: number) =>
  行(id, "か き く け こ", {
    subbank: subbankId,
    takes: Array.from({ length: takes }, (_, i) => テイク(Number(`${id.length}${i}`), i + 1)),
    adopted: null,
  });

const ROWS = [
  row("n-a3-1", "sb-normal-a3", 2),
  row("n-a3-2", "sb-normal-a3", 0),
  row("w-a3-1", "sb-whisper-a3", 1),
  row("w-a3-2", "sb-whisper-a3", 0),
  row("g-a3-1", "sb-growl-a3", 1),
];

type Opened = Extract<VoicebankQuery["project"], { __typename: "Project" }>;
type Voice = Opened["voice"];
type Song = Opened["repertoire"]["bank"][number];
type PlanRow = NonNullable<
  Extract<SongPlanQuery["project"], { __typename: "Project" }>["repertoire"]["song"]
>["plan"]["rows"][number];

const voice: Voice = {
  singableSongs: 2,
  songsInBank: 4,
  color: { hue: 175, chroma: 0.6, lightness: 0.5 },
  imageColor: null,
};

/** 次に録る行だけが、音源ごとに違う。 */
const 次に録る行 = (id: string) =>
  進み具合を答える(() => ({
    covered: 412,
    required: 1290,
    mode: "SONG_BANK_FIRST",
    next: { id, prompt: "か き く け こ" },
    remaining: { seconds: 8000, rows: 667 },
    subbanks: [],
  }));

const song = (
  id: string,
  title: string,
  low: string,
  high: string,
  over: { singability?: Song["singability"]; missingRows?: number; rescuingTone?: string } = {},
): Song => ({
  id: id as SongId,
  title,
  singability: over.singability ?? "COMPLETE",
  range: { low: { name: low }, high: { name: high } },
  coverage: { missingRows: over.missingRows ?? 0 },
  key: {
    rescuingTone: over.rescuingTone === undefined ? null : { name: over.rescuingTone },
  },
});

const SONGS: Song[] = [
  song("s1", "さくらさくら", "A3", "D4"),
  song("s2", "帰り道ワルツ", "G3", "E4"),
  song("s3", "ひかりのあと", "A3", "F4", { singability: "UNAVAILABLE", missingRows: 4 }),
  song("s4", "夜明けのテスト", "D4", "A5", {
    singability: "UNAVAILABLE",
    missingRows: 6,
    rescuingTone: "D4",
  }),
];

const planRow = (id: string): PlanRow => ({
  id: id as RowId,
  prompt: "か き く け こ",
  unitCount: 5,
});

const 段取り = (rows: PlanRow[], covers: number, estimatedSeconds: number) => {
  on(SongPlanDocument).respond(() => ({
    project: {
      __typename: "Project",
      repertoire: { song: { plan: { rows, covers, unreachable: 0, estimatedSeconds } } },
    },
  }));
};

const 台帳 = (
  over: {
    displayName?: string;
    voice?: Partial<Voice>;
    subbanks?: MockSubbank[];
    songs?: Song[];
  } = {},
) => {
  開ける();
  on(VoicebankDocument).respond(() => ({
    project: {
      __typename: "Project",
      displayName: over.displayName ?? "ナギ",
      voice: { ...voice, ...over.voice },
      repertoire: { bank: over.songs ?? SONGS },
    },
  }));
  次に録る行("w-a3-2");
  枠を返す(() => over.subbanks ?? SUBBANKS);
  行を答える(ROWS);
<<<<<<< HEAD
  mocked(api.songStatus).mockResolvedValue(over.songs ?? SONGS);
  配布の面();
  mocked(api.songPlan).mockResolvedValue({
    rows: [
      { row_id: "n-a3-2", text: "か き く け こ", units: 5 },
      { row_id: "n-a3-2", text: "か き く け こ", units: 5 },
      { row_id: "w-a3-2", text: "か き く け こ", units: 5 },
    ],
    covers: 12,
    unreachable: 0,
    seconds: 40,
  });
=======
  mocked(api.packagePortrait).mockResolvedValue(null);
  段取り([planRow("n-a3-2"), planRow("n-a3-2"), planRow("w-a3-2")], 12, 40);
>>>>>>> origin/feat/gql-repertoire
};

/**
 * 外枠の中に置く。 サイドバーと声の色の地も一緒に見る（ボードと並べる写真）。
 *
 * 外枠の色は、本物では音源の一覧（`StudioShell`）が渡す。 イメージカラーを選んだ story では
 * ここでも渡す——渡さないと、顔だけ選んだ色で、聴くボタンと外枠は声の色のままになる。
 */
const inShell = (
  imageColor: ImageColor | null = null,
  selectedId: string = NAGI,
  subbanks: readonly MockSubbank[] = SUBBANKS,
) =>
  withRouter(
    <ProjectSession id={selectedId}>
      <AppShell
        voices={棚_三つ.map((v) => (v.id === selectedId ? { ...v, imageColor } : v))}
        voicesFailed={false}
        selectedId={selectedId}
        subbanks={subbanks.map((s) => ({ ...s, tone: s.tone.name }))}
        subbanksFailed={false}
      >
        <ProjectGate>
          <VoicebankScreen />
        </ProjectGate>
      </AppShell>
    </ProjectSession>,
    `/voicebank?id=${selectedId}`,
  );

/** まだ1行も録っていない音源の枠。 */
const FIRST_SUBBANK = subbank("sb-a3", "", A3, "CVVC", 0, 131);

const meta = {
  title: "画面/VoicebankScreen",
  component: VoicebankScreen,
  parameters: { layout: "fullscreen" },
  decorators: [(Story) => <div className="h-225 w-360">{Story()}</div>],
  render: () => inShell(),
} satisfies Meta<typeof VoicebankScreen>;

export default meta;
type Story = StoryObj<typeof meta>;

/** ボードと同じ。 7枠・4曲で、イメージカラーはティール。 */
export const ボードと同じ: Story = {
  render: () => inShell("teal"),
  beforeEach: () => 台帳({ voice: { imageColor: "TEAL" } }),
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    await expect(await canvas.findByRole("heading", { level: 1, name: /ナギ/ })).toBeVisible();
    await expect(
      canvas.getByRole("button", { name: "収録を続ける · Whisper A3 CVVC" }),
    ).toBeVisible();
    await expect(canvas.getByRole("heading", { name: "サブバンク 7" })).toBeVisible();
    // 歌えない曲は、要る行がいちばん多い枠を言う。
    await waitFor(() =>
      expect(canvas.getByRole("link", { name: /ひかりのあと/ })).toHaveTextContent(
        "Normal A3 · あと 4 行",
      ),
    );
  },
};

/** 選んだイメージカラーが声の色に勝つ。 */
export const イメージカラーを選んでいる: Story = {
  render: () => inShell("pink"),
  beforeEach: () => 台帳({ voice: { imageColor: "PINK" } }),
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    const pink = await canvas.findByRole("button", { name: /ピンク/ });
    await expect(pink).toHaveAttribute("aria-pressed", "true");
  },
};

/** 色を押すと保存する。 選んでいる色をもう一度押すと声の色へ戻す（`DEC-DE1SN0`）。 */
export const 色を選ぶ: Story = {
  beforeEach: () => {
    台帳();
    on(ChooseImageColorDocument).respond(() => ({
      chooseImageColor: { outcome: { __typename: "ImageColorChosen" } },
    }));
  },
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    await userEvent.click(await canvas.findByRole("button", { name: "ティール" }));
    await waitFor(() =>
      expect(on(ChooseImageColorDocument).sent()).toMatchObject([
        { lease: leaseOf(NAGI), color: "TEAL" },
      ]),
    );
  },
};

/** 1行も録っていない音源。 色は無く、主ボタンは「収録をはじめる」。 */
export const 声がまだ無い: Story = {
  render: () => inShell(null, NEW_VOICE_2, [FIRST_SUBBANK]),
  beforeEach: () => {
    台帳({
      displayName: "新しい音源 2",
      voice: { color: null, singableSongs: 0 },
      subbanks: [FIRST_SUBBANK],
      songs: SONGS.map((s) => ({
        ...s,
        singability: "UNAVAILABLE",
        coverage: { missingRows: 9 },
      })),
    });
    // 次に録る行と、曲に要る行は、この音源の枠の行にする。
    次に録る行("a3-1");
    行を答える([row("a3-1", "sb-a3", 0)]);
    段取り([planRow("a3-1")], 5, 12);
  },
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    await expect(
      await canvas.findByRole("heading", { level: 1, name: /新しい音源 2/ }),
    ).toBeVisible();
    await expect(canvas.getByRole("button", { name: "収録をはじめる · A3 CVVC" })).toBeVisible();
  },
};

/**
 * 声色の改名が2つ目の枠で断られる。 1つ目はもう保存されているので、読み直して今の姿を出し、
 * 欄には打った名前を残さない。 理由は帯の側に出す。
 */
export const 改名が途中で断られる: Story = {
  beforeEach: () => {
    台帳();
    let list = SUBBANKS;
    枠を返す(() => list);
    on(ReviseSubbankDocument).respond(({ subbank: target }) => {
      // 1つ目は保存し、2つ目は断る。
      if (target !== "sb-normal-a3") {
        return {
          reviseSubbank: {
            receipt: { revision: "2" as Revision },
            outcome: { __typename: "SubbankConflict", message: "同じ枠がもうあります。" },
          },
        };
      }
      list = list.map((s) => (s.id === target ? { ...s, voiceColor: "Soft" } : s));
      return {
        reviseSubbank: {
          receipt: { revision: "2" as Revision },
          outcome: { __typename: "SubbankRevised" },
        },
      };
    });
  },
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    const bands = within(await canvas.findByRole("region", { name: /サブバンク/ }));
    // 先頭の帯（Normal）の欄。
    const field = bands.getByDisplayValue("Normal");
    await userEvent.clear(field);
    await userEvent.type(field, "Soft{Enter}");
    await expect(await bands.findByRole("alert")).toHaveTextContent("同じ枠がもうあります。");
    // 保存できたぶんが帯に出る。
    await expect(await bands.findByRole("toolbar", { name: "Soft CVVC の鍵盤" })).toBeVisible();
    // 残った帯の欄は、保存されている名前に戻る。
    await waitFor(() =>
      expect(
        bands
          .getAllByRole("textbox", { name: "声色の名前" })
          .map((f) => (f as HTMLInputElement).value),
      ).toEqual(["Soft", "Normal", "Whisper", "Growl"]),
    );
    // Return で送ったあと、欄から外れてもう一度送らない。
    // 2つ目は、1つ目の受領証の版を読んでいた版にする。
    await expect(on(ReviseSubbankDocument).sent()).toMatchObject([
      { subbank: "sb-normal-a3", baseRevision: "1", voiceColor: "Soft" },
      { subbank: "sb-normal-g4", baseRevision: "2", voiceColor: "Soft" },
    ]);
  },
};

/** ⋮ から Normal A3 を消す。 ROWS ではテイクが 2 つある。 */
const 消す = async (canvasElement: HTMLElement) => {
  const canvas = within(canvasElement);
  const body = within(canvasElement.ownerDocument.body);
  const bands = within(await canvas.findByRole("region", { name: /サブバンク/ }));
  await userEvent.click(bands.getByRole("button", { name: "Normal CVVC の操作" }));
  await userEvent.click(bands.getByRole("button", { name: "Normal A3 CVVC を消す" }));
  const dialog = await body.findByRole("dialog", { name: "Normal A3 CVVC を消しますか？" });
  await expect(dialog).toHaveTextContent("録ったテイク 2 個も一緒に消えます。");
  await userEvent.click(within(dialog).getByRole("button", { name: "消す" }));
  return bands;
};

const 消えた = { removeSubbank: { outcome: { __typename: "SubbankRemoved" as const } } };

const 断り = (code: string, message: string) => ({
  __typename: "RevisionConflict" as const,
  code,
  message,
  actual: "2" as Revision,
});

const 版が古い = 断り("project.revision_conflict", "読んだあとに中身が変わった。読み直してほしい");

export const 消すときは出したテイク数を送る: Story = {
  beforeEach: () => {
    台帳();
    on(RemoveSubbankDocument).respond(() => 消えた);
  },
  play: async ({ canvasElement }) => {
    await 消す(canvasElement);
    await waitFor(() =>
      expect(on(RemoveSubbankDocument).sent()).toMatchObject([
        { subbank: "sb-normal-a3", baseRevision: "1", acknowledgedTakes: 2 },
      ]),
    );
  },
};

/** テイクの確定を待つあいだに版が進んだ。 返ってきた版で送り直し、理由は出さない。 */
export const 版が進んでいたら送り直して消す: Story = {
  beforeEach: () => {
    台帳();
    let sent = 0;
    on(RemoveSubbankDocument).respond(() => {
      sent += 1;
      return sent === 1 ? { removeSubbank: { outcome: 版が古い } } : 消えた;
    });
  },
  play: async ({ canvasElement }) => {
    const bands = await 消す(canvasElement);
    await waitFor(() => expect(on(RemoveSubbankDocument).sent()).toHaveLength(2));
    const [first, second] = on(RemoveSubbankDocument).sent();
    await expect(second).toMatchObject({ baseRevision: "2", acknowledgedTakes: 2 });
    await expect(second?.operationId).not.toBe(first?.operationId);
    await expect(bands.queryByRole("alert")).toBeNull();
  },
};

/** 示した数と違うテイクは消さない。 送り直さず、理由を出す。 */
export const テイク数が変わったら送り直さない: Story = {
  beforeEach: () => {
    台帳();
    on(RemoveSubbankDocument).respond(() => ({
      removeSubbank: {
        outcome: 断り("subbank.takes_changed", "消えるテイクの数が変わった。読み直してほしい"),
      },
    }));
  },
  play: async ({ canvasElement }) => {
    const bands = await 消す(canvasElement);
    await expect(await bands.findByRole("alert")).toHaveTextContent("消えるテイクの数が変わった。");
    await expect(on(RemoveSubbankDocument).sent()).toHaveLength(1);
  },
};

/** 送り直しは1回だけ。 2回目も断られたら理由を出す。 */
export const 付け替えを送り直しても断られる: Story = {
  beforeEach: () => {
    台帳();
    on(ReviseSubbankDocument).respond(() => ({
      reviseSubbank: { receipt: { revision: "2" as Revision }, outcome: 版が古い },
    }));
  },
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    const bands = within(await canvas.findByRole("region", { name: /サブバンク/ }));
    const field = bands.getByDisplayValue("Normal");
    await userEvent.clear(field);
    await userEvent.type(field, "Soft{Enter}");
    await expect(await bands.findByRole("alert")).toHaveTextContent("読んだあとに中身が変わった。");
    await expect(on(ReviseSubbankDocument).sent()).toMatchObject([
      { subbank: "sb-normal-a3", baseRevision: "1" },
      { subbank: "sb-normal-a3", baseRevision: "2" },
    ]);
  },
};

/** 読んでいるあいだ。 */
export const 読んでいる: Story = {
  beforeEach: 開ける,
  play: async ({ canvasElement }) => {
    await expect(await within(canvasElement).findByRole("status")).toHaveTextContent(
      "読んでいます",
    );
  },
};
