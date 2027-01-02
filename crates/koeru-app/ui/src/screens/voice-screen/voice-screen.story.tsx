import type { Meta, StoryObj } from "@storybook/react-vite";
import { useState } from "react";
import { expect, userEvent, waitFor, within } from "storybook/test";

import { VoiceScreen } from ".";
import { leaseOf, 開ける } from "~/components/project-gate/open.mock";
import { makeFragmentData } from "~/gql";
import {
  ArmInputDocument,
  BundledModelNoticeDocument,
  ChooseRecordingOrderDocument,
  CurrentCaptureDocument,
  type CurrentCaptureQuery,
  FinishTakeDocument,
  InputEnvelopeDocument,
  ReviewQueueDocument,
  SongBankSongsDocument,
  SongNotesDocument,
  SongPlanDocument,
  StartTakeDocument,
  VoicePortrait_VoiceSummaryFragmentDoc,
  type VoicePortrait_VoiceSummaryFragment,
  VoiceScreenDocument,
  type VoiceScreenQuery,
} from "~/gql/graphql";
import { 配布の面 } from "~/lib/distribution.mock";
import { on, stream } from "~/lib/graphql/bridge.mock";
import type { CaptureId, NoteId, RowId, SongId } from "~/lib/graphql/scalars";
import { 入力 } from "~/lib/input-lease.mock";
import {
  ガイドを答える,
  テイク,
  行,
  行を答える,
  進み具合を答える,
  途中でやめて残った,
  順を答える,
} from "~/lib/recording.mock";
import { 古い行を答える, 確認の列を答える, 確認の進み具合を答える } from "~/lib/review.mock";
import { withRouter } from "~/lib/story-router";

const ID = "11111111-1111-4111-8111-111111111111";
// 取得した値は音源ごとに残る。 途中で変わる場面は、ほかの story と分ける。
const REOPENED_ID = "11111111-1111-4111-8111-111111111112";
const SILENT_ID = "11111111-1111-4111-8111-111111111113";
const SHORT_ID = "11111111-1111-4111-8111-111111111114";

type Opened = Extract<VoiceScreenQuery["project"], { __typename: "Project" }>;

const summary: VoicePortrait_VoiceSummaryFragment = {
  covered: 30,
  required: 102,
  singableSongs: 2,
  songsInBank: 4,
  // 五十音の行（内側から あ か が さ ざ た だ な は ば ぱ ま や ら わ）。30 音ぶん。
  rings: [
    { covered: 6, total: 6 },
    { covered: 8, total: 8 },
    { covered: 8, total: 8 },
    { covered: 8, total: 8 },
    { covered: 0, total: 8 },
    { covered: 0, total: 8 },
    { covered: 0, total: 3 },
    { covered: 0, total: 8 },
    { covered: 0, total: 8 },
    { covered: 0, total: 8 },
    { covered: 0, total: 8 },
    { covered: 0, total: 8 },
    { covered: 0, total: 3 },
    { covered: 0, total: 8 },
    { covered: 0, total: 2 },
  ],
  color: { hue: 318, chroma: 0.6, lightness: 0.45 },
};

const row = (id: string, prompt: string, takes: number) =>
  行(id, prompt, { takes: Array.from({ length: takes }, (_, i) => テイク(i + 1, i + 1)) });

const rows = [
  row("s001", "あ い う え お", 2),
  row("s002", "か き く け こ", 1),
  row("s003", "が ぎ ぐ げ ご", 1),
  row("s004", "さ し す せ そ", 0),
  row("s005", "ざ じ ず ぜ ぞ", 0),
];

/*
 * 曲は一覧・詳細・キーの3つの fragment を同じ `Song` に重ねる。 `makeFragmentData` は
 * 1つずつしか包めないので、欄をまとめて作ってから operation の型に合わせる。
 */
const song = (
  id: string,
  title: string,
  singable: boolean,
  missingUnits: number,
  missingRows: number,
) =>
  ({
    id,
    title,
    singable,
    coverage: { missingUnits, missingRows },
    key: {
      transpose: 0,
      recommendedTranspose: 0,
      nearRecordedTones: true,
      rescuingTone: null,
    },
  }) as unknown as Opened["repertoire"]["bank"][number];

const songs = [song("s1", "かえるの合唱", true, 0, 0), song("s2", "さくらさくら", false, 12, 3)];

const bankSong = (id: string, title: string, noteCount: number, license: string) => ({
  id: id as SongId,
  title,
  noteCount,
  inBank: true,
  license,
});

const note = (id: string, lyric: string, tone: string) => ({
  id: id as NoteId,
  lyric,
  tone: { name: tone },
});

/** 面が変わっても中央が動かないことを見るので、4つとも出す。 */
const 台帳 = () => {
  開ける();
  // 録る順は曲バンク優先から始まる（`REQ-H7KYYF`）。
  進み具合を答える(() => ({
    covered: 30,
    required: 102,
    mode: "SONG_BANK_FIRST",
    next: { id: "s004", prompt: "さ し す せ そ" },
    remaining: { seconds: 600, rows: 72 },
    subbanks: [],
  }));
  on(VoiceScreenDocument).respond(() => ({
    project: {
      __typename: "Project",
      displayName: "ミナ",
      method: "SINGLE",
      voice: {
        required: summary.required,
        ...makeFragmentData(summary, VoicePortrait_VoiceSummaryFragmentDoc),
      },
      recording: { subbanks: [{ progress: { rows: 21 } }] },
      repertoire: { bank: songs },
    },
  }));
  行を答える(rows);
  順を答える(rows.map((r) => r.id));
  ガイドを答える();
  // 歌いたいところを選ぶ（`REQ-HY9FJS`）。
  on(SongNotesDocument).respond(() => ({
    project: {
      __typename: "Project",
      repertoire: {
        song: {
          notes: {
            total: 3,
            items: [note("n0", "さ", "A4"), note("n1", "く", "A4"), note("n2", "ら", "B4")],
          },
        },
      },
    },
  }));
  // 曲バンクを組み替える一覧（`REQ-HY9FJS`）。外した曲も並ぶ。
  on(SongBankSongsDocument).respond(() => ({
    project: {
      __typename: "Project",
      repertoire: {
        songs: [
          bankSong("s1", "かえるの合唱", 24, "パブリックドメイン"),
          bankSong("s2", "さくらさくら", 14, "不明（配布物には含めない）"),
        ],
      },
    },
  }));
  // 確認キュー（`REQ-585TAP`）。既定は「見るものが無い」。
  確認の進み具合を答える();
  確認の列を答える();
  古い行を答える();
  on(BundledModelNoticeDocument).respond(() => ({
    application: { bundledModelNotice: "# 同梱しているモデルと辞書\n" },
  }));

  // まだ一度も選んでいない音源（`REQ-4GQKKD`）。「録る」は押せない姿で出る。
  入力();
};

const meta = {
  title: "画面/VoiceScreen",
  component: VoiceScreen,
  parameters: { layout: "fullscreen" },
  beforeEach: 台帳,
} satisfies Meta<typeof VoiceScreen>;

export default meta;
type Story = StoryObj<typeof meta>;

export const 音: Story = {
  render: () => withRouter(<VoiceScreen />, `/voice?id=${ID}&tab=sound`),
  play: async ({ canvasElement }) => {
    // 進み具合と歌える曲を、どちらも隠さない（`REQ-TX88WX`）。
    await waitFor(() => expect(canvasElement.textContent).toContain("102 音"));
    await expect(canvasElement.textContent).toContain("曲が歌える");
    // 準備は設定の面にある。収録の面に残すのは1行だけ（`DEC-M2SG2E`）。
    await expect(canvasElement.textContent).not.toContain("入力レベル");
  },
};

/** 確認を読めなくても、録れて、一覧も開ける。 */
export const 確認を読めない: Story = {
  render: () => withRouter(<VoiceScreen />, `/voice?id=${ID}&tab=sound`),
  beforeEach: () => {
    台帳();
    on(ReviewQueueDocument).fail({ message: "保存された内容が壊れていて、読めません。" });
  },
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    await expect(await canvas.findByRole("alert")).toHaveTextContent(
      "保存された内容が壊れていて、読めません。",
    );
    await expect(canvasElement.textContent).toContain("102 音");
  },
};

/** 録る順を変えられなかった理由を出す。 */
export const 録る順を変えられない: Story = {
  render: () => withRouter(<VoiceScreen />, `/voice?id=${ID}&tab=sound`),
  beforeEach: () => {
    台帳();
    on(ChooseRecordingOrderDocument).respond(() => ({
      chooseRecordingOrder: {
        outcome: { __typename: "ProjectLeaseExpired", message: "音源を開き直してください。" },
      },
    }));
  },
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    await userEvent.click(await canvas.findByRole("button", { name: /に変える$/ }));
    await expect(await canvas.findByText("音源を開き直してください。")).toBeVisible();
    await expect(on(ChooseRecordingOrderDocument).sent()).toMatchObject([
      { lease: leaseOf(ID), mode: "COVERAGE_EFFICIENCY" },
    ]);
  },
};

export const 曲: Story = {
  render: () => withRouter(<VoiceScreen />, `/voice?id=${ID}&tab=songs`),
  beforeEach: () => {
    台帳();
    on(SongPlanDocument).respond(() => ({
      project: {
        __typename: "Project",
        repertoire: {
          song: {
            plan: {
              rows: [{ id: "s018" as RowId, prompt: "ら り る れ ろ", moraCount: 5 }],
              covers: 5,
              unreachable: 0,
              estimatedSeconds: 12,
            },
          },
        },
      },
    }));
  },
  play: async ({ canvasElement }) => {
    await waitFor(() => expect(canvasElement.textContent).toContain("歌わせたい曲"));
  },
};

export const 配り物: Story = {
  render: () => withRouter(<VoiceScreen />, `/voice?id=${ID}&tab=package`),
  beforeEach: () => {
    台帳();
    配布の面();
  },
  play: async ({ canvasElement }) => {
    await waitFor(() => expect(canvasElement.textContent).toContain("書き出す前に見ること"));
  },
};

export const 設定: Story = {
  render: () => withRouter(<VoiceScreen />, `/voice?id=${ID}&tab=settings`),
  play: async ({ canvasElement }) => {
    await waitFor(() => expect(canvasElement.textContent).toContain("録るときの音"));
  },
};

/** story ごとの、入力を持つ Rust の代わり。 */
let mic: ReturnType<typeof 入力> | undefined;

/**
 * 抜けたマイクが戻ると、設定の面のままで「合わせる」が押せるようになり、波形も戻る。
 *
 * 閉じているあいだは波形の部品ごと外れる。 戻ったかを見に行くのが波形の側だと、一緒に止まる。
 */
export const 設定で抜けたマイクが戻る: Story = {
  render: () => withRouter(<VoiceScreen />, `/voice?id=${ID}&tab=settings`),
  beforeEach: () => {
    台帳();
    mic = 入力({ chosen: "builtin", open: true });
  },
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    const envelope = stream(InputEnvelopeDocument);
    await waitFor(() => expect(envelope.running()).toEqual([{ input: "input-1" }]));
    mic?.閉じる();
    envelope.push({ inputEnvelope: { __typename: "InputLeaseEnded" } });
    await waitFor(() => expect(canvas.getByRole("button", { name: "合わせる" })).toBeDisabled());

    mic?.開き直す("builtin");
    await waitFor(() => expect(envelope.running()).toEqual([{ input: "input-2" }]), {
      timeout: 3000,
    });
    await expect(canvas.getByRole("button", { name: "合わせる" })).toBeEnabled();
  },
};

/**
 * 収録中に面を移って戻ってきたとき。
 *
 * **「止める」が出ていること。** 画面の state だけで始めると
 * 「録っていない」から始まり、Rust は録り続けているので、
 * 止めることも録ることもできなくなる（`chosen_device` の `recording`）。
 */
export const 収録中に開き直した: Story = {
  render: () => withRouter(<VoiceScreen />, `/voice?id=${ID}&tab=sound`),
  beforeEach: () => {
    台帳();
    入力({ chosen: "builtin", open: true, recording: true });
  },
  play: async ({ canvasElement }) => {
    await waitFor(() => expect(canvasElement.textContent).toContain("止める"));
    // 収録中に「録る」を出さない（`REQ-F5HF3B`）。
    await expect(canvasElement.textContent).not.toContain("「録る」は止めるまで");
  },
};

/** 「止める」は試唱の側にもあるので、読む行の面に絞る。 */
const 続けて録り始める = async (canvasElement: HTMLElement) => {
  const canvas = within(await within(canvasElement).findByRole("region", { name: "次に読む" }));
  await userEvent.click(canvas.getByRole("button", { name: "続けて録る" }));
  await canvas.findByRole("button", { name: /^止める/ });
  return canvas;
};

/**
 * 連続収録をやめると、録っていた途中の1回は「途中で止めた」として確定する（`REQ-9CQ937`）。
 * 止めるべき録音も、もう一度の確定も残らない。
 */
export const 続けて録るのをやめる: Story = {
  render: () => withRouter(<VoiceScreen />, `/voice?id=${ID}&tab=sound`),
  beforeEach: () => {
    台帳();
    入力({ chosen: "builtin", open: true });
  },
  play: async ({ canvasElement }) => {
    const canvas = await 続けて録り始める(canvasElement);
    await userEvent.click(canvas.getByRole("button", { name: "続けて録るのをやめる" }));
    await waitFor(() =>
      expect(on(FinishTakeDocument).sent()).toMatchObject([
        { lease: leaseOf(ID), capture: "capture", interrupted: true },
      ]),
    );
    await waitFor(() => expect(canvas.getByRole("button", { name: "続けて録る" })).toBeEnabled());
    await expect(canvas.queryByRole("button", { name: /^止める/ })).toBeNull();
    await expect(on(FinishTakeDocument).sent()).toHaveLength(1);
    await expect(on(StartTakeDocument).sent()).toHaveLength(1);
    await expect(canvasElement).toHaveTextContent(
      "途中でやめたので、この回は使わずに残しました。同じ行から続けられます。",
    );

    // 次に録る回へ持ち越さない。
    await userEvent.click(canvas.getByRole("button", { name: "録る" }));
    await userEvent.click(await canvas.findByRole("button", { name: /^止める/ }));
    await waitFor(() => expect(on(FinishTakeDocument).sent()).toHaveLength(2));
    await expect(on(FinishTakeDocument).sent()[1]).toMatchObject({ interrupted: false });
  },
};

/** やめた直後に「止める」も押されても、確定は1回で、途中でやめた録音のまま。 */
export const やめてすぐ止める: Story = {
  render: () => withRouter(<VoiceScreen />, `/voice?id=${ID}&tab=sound`),
  beforeEach: () => {
    台帳();
    入力({ chosen: "builtin", open: true });
  },
  play: async ({ canvasElement }) => {
    const canvas = await 続けて録り始める(canvasElement);
    const stop = canvas.getByRole("button", { name: /^止める/ });
    // 待っている側が起きる前に、続けて押す。
    canvas.getByRole("button", { name: "続けて録るのをやめる" }).click();
    stop.click();
    await waitFor(() => expect(canvas.getByRole("button", { name: "続けて録る" })).toBeEnabled());
    await expect(on(FinishTakeDocument).sent()).toMatchObject([{ interrupted: true }]);
  },
};

/** 確定に失敗して「止める」が戻っても、途中でやめた録音のまま。 押すと、採用されずに残る。 */
export const やめたあとの確定に失敗する: Story = {
  render: () => withRouter(<VoiceScreen />, `/voice?id=${ID}&tab=sound`),
  beforeEach: () => {
    台帳();
    入力({ chosen: "builtin", open: true });
    on(FinishTakeDocument).respond(() => ({
      finishTake: {
        outcome: {
          __typename: "StorageProblem",
          commit: "NOT_COMMITTED",
          code: "ledger.db_failed",
          message: "保存先に読み書きできません。",
        },
      },
    }));
  },
  play: async ({ canvasElement }) => {
    const canvas = await 続けて録り始める(canvasElement);
    await userEvent.click(canvas.getByRole("button", { name: "続けて録るのをやめる" }));
    await waitFor(() => expect(canvasElement).toHaveTextContent("保存先に読み書きできません。"));
    on(FinishTakeDocument).respond(() => 途中でやめて残った);
    await userEvent.click(await canvas.findByRole("button", { name: /^止める/ }));
    await waitFor(() => expect(canvas.getByRole("button", { name: "続けて録る" })).toBeEnabled());
    await expect(on(FinishTakeDocument).sent()).toMatchObject([
      { capture: "capture", interrupted: true },
      { capture: "capture", interrupted: true },
    ]);
  },
};

/** 長さいっぱい録れた回を確かめている最中にやめても、その回は普通に採用される。 */
export const 録り終えた回を確かめている間にやめる: Story = {
  render: () => withRouter(<VoiceScreen />, `/voice?id=${SHORT_ID}&tab=sound`),
  beforeEach: () => {
    台帳();
    ガイドを答える(undefined, 500);
    入力({ chosen: "builtin", open: true });
  },
  play: async ({ canvasElement }) => {
    // 確定を送る前の、録っている1回を読むところで待たせる。
    const { promise, resolve } = Promise.withResolvers<CurrentCaptureQuery>();
    const canvas = await 続けて録り始める(canvasElement);
    on(CurrentCaptureDocument).respond(() => promise);
    await canvas.findByRole("button", { name: /確かめています/ });
    await userEvent.click(canvas.getByRole("button", { name: "続けて録るのをやめる" }));
    resolve({
      project: {
        __typename: "Project",
        recording: { activeCapture: { id: "capture" as CaptureId } },
      },
    });
    await waitFor(() => expect(canvas.getByRole("button", { name: "続けて録る" })).toBeEnabled());
    await expect(on(FinishTakeDocument).sent()).toMatchObject([{ interrupted: false }]);
    await expect(on(StartTakeDocument).sent()).toHaveLength(1);
  },
};

const 離れられる面 = () => {
  const [open, setOpen] = useState(true);
  return (
    <>
      <button type="button" onClick={() => setOpen(false)}>
        面を離れる
      </button>
      {open && <VoiceScreen />}
    </>
  );
};

/** 続けて録っている途中で面を離れたら、途中だった回は採用しない。 */
export const 続けて録る途中で面を離れる: Story = {
  render: () => withRouter(<離れられる面 />, `/voice?id=${ID}&tab=sound`),
  beforeEach: () => {
    台帳();
    入力({ chosen: "builtin", open: true });
  },
  play: async ({ canvasElement }) => {
    await 続けて録り始める(canvasElement);
    await userEvent.click(within(canvasElement).getByRole("button", { name: "面を離れる" }));
    await waitFor(() =>
      expect(on(FinishTakeDocument).sent()).toMatchObject([{ interrupted: true }]),
    );
    await expect(on(StartTakeDocument).sent()).toHaveLength(1);
  },
};

let rust: ReturnType<typeof 入力> | undefined;

/** 面を開いたあとに、Rust の側でマイクが開いた・閉じた。 */
const マイクが変わる面 = (open: boolean, peak: number) => () => {
  台帳();
  rust = 入力({ chosen: "builtin", open, peak });
};

const 録ってから設定を開く = async (
  canvasElement: HTMLElement,
  changed: () => void,
  recorded: () => void,
) => {
  const canvas = within(canvasElement);
  const record = await canvas.findByRole("button", { name: "録る" });
  changed();
  await userEvent.click(record);
  await waitFor(recorded);
  await userEvent.click(await canvas.findByRole("button", { name: "設定" }));
  return canvas.findByRole("button", { name: "合わせる" });
};

/** 挿し直したマイクは Rust が開き直す。 録れるなら、レベルも合わせられる。 */
export const 挿し直しで開いた: Story = {
  render: () => withRouter(<VoiceScreen />, `/voice?id=${REOPENED_ID}&tab=sound`),
  beforeEach: マイクが変わる面(false, 0.1),
  play: async ({ canvasElement }) => {
    const calibrate = await 録ってから設定を開く(
      canvasElement,
      () => rust?.開き直す("builtin"),
      () => expect(on(StartTakeDocument).sent()).toMatchObject([{ input: "input-1" }]),
    );
    await expect(calibrate).toBeEnabled();
    // 開いていたので、画面からは開き直さない。
    await expect(on(ArmInputDocument).sent()).toHaveLength(0);
  },
};

/** 抜けたマイクを開き直しても音が届かなければ、レベルは合わせられない。 */
export const 抜けたあと音が届かない: Story = {
  render: () => withRouter(<VoiceScreen />, `/voice?id=${SILENT_ID}&tab=sound`),
  beforeEach: マイクが変わる面(true, 0),
  play: async ({ canvasElement }) => {
    const calibrate = await 録ってから設定を開く(
      canvasElement,
      () => rust?.閉じる(),
      () => expect(canvasElement.textContent).toContain("音が届いていません"),
    );
    await expect(calibrate).toBeDisabled();
    await expect(on(StartTakeDocument).sent()).toHaveLength(0);
  },
};

/** 識別子が無いまま開かれたとき。落とさず、戻る道を出す。 */
export const どの声か分からない: Story = {
  render: () => withRouter(<VoiceScreen />, "/voice"),
  play: async ({ canvasElement }) => {
    await expect(canvasElement.textContent).toContain("声へ戻る");
  },
};
