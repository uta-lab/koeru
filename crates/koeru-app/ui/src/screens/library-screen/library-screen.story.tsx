import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect, userEvent, waitFor, within } from "storybook/test";

import { LibraryScreen } from ".";
import { 音高の一覧 } from "~/components/tone-picker/catalog.mock";
import { CreateProjectDocument, MethodPresetsDocument } from "~/gql/graphql";
import { on } from "~/lib/graphql/bridge.mock";
import type { MethodPresetId } from "~/lib/graphql/scalars";
import { 一覧, 声, 読めない声 } from "~/lib/library.mock";
import { withRouter } from "~/lib/story-router";

/**
 * 単独音・中核セットの五十音の行（内側から あ か が さ ざ た だ な は ば ぱ ま や ら わ）。
 *
 * **15 本で、録っても増えない。** 作り話の本数で試さない——12 本のつもりで
 * 組んでいたときは、外側の環が `viewBox` を突き抜けて四角く切り取られていた。
 */
const 五十音の行 = [6, 8, 8, 8, 8, 8, 3, 8, 8, 8, 8, 8, 3, 8, 2];

/** 内側から順に埋めた環。合計が `covered` になる。 */
const rings = (covered: number) => {
  let left = covered;
  return 五十音の行.map((total) => {
    const c = Math.min(total, Math.max(0, left));
    left -= c;
    return { covered: c, total };
  });
};

/** 育ち具合の違う3つ。環の埋まり方が並んで見える。 */
const 声たち = [
  声("11111111-1111-4111-8111-111111111111", "ミナ", {
    covered: 30,
    required: 102,
    singableSongs: 2,
    songsInBank: 4,
    rings: rings(30),
    color: { hue: 318, chroma: 0.6, lightness: 0.45 },
  }),
  声("22222222-2222-4222-8222-222222222222", "そら", {
    covered: 8,
    required: 102,
    singableSongs: 0,
    songsInBank: 4,
    rings: rings(8),
    color: { hue: 258, chroma: 0.3, lightness: 0.2 },
  }),
  声("33333333-3333-4333-8333-333333333333", "みなも", {
    covered: 102,
    required: 102,
    singableSongs: 4,
    songsInBank: 4,
    rings: rings(102),
    color: { hue: 196, chroma: 0.5, lightness: 0.6 },
  }),
];

const meta = {
  title: "画面/LibraryScreen",
  component: LibraryScreen,
  parameters: { layout: "fullscreen" },
} satisfies Meta<typeof LibraryScreen>;

export default meta;
type Story = StoryObj<typeof meta>;

export const 三つの声: Story = {
  beforeEach: () => {
    一覧(声たち);
  },
  render: () => withRouter(<LibraryScreen />),
  play: async ({ canvasElement }) => {
    /*
     * 描けたことを確かめる。
     *
     * 画面の story に「出ているはずのもの」を1つ置く。 置かないと、
     * 描画で落ちて `ErrorBoundary` の面が出ていても axe は通る——
     * 失敗の面もアクセシブルに作ってあるので、**検査が緑のまま
     * 画面が壊れている**状態を作れる。踏んだ。
     */
    await waitFor(() => expect(canvasElement.textContent).toContain("ミナ"));
  },
};

/** まだ1つも無いとき。空いた席だけが並ぶ。 */
export const 何も無い: Story = {
  beforeEach: () => {
    一覧([]);
  },
  render: () => withRouter(<LibraryScreen />),
  play: async ({ canvasElement }) => {
    await waitFor(() => expect(canvasElement.textContent).toContain("新しく作る"));
    // 「まだ何もありません」と書かない。席がそのまま入口になる。
    await expect(canvasElement.textContent).not.toContain("ありません");
  },
};

/** 台帳を読めなかった音源も席を残す。 */
export const 読めない音源がある: Story = {
  beforeEach: () => {
    一覧([...声たち.slice(0, 1), 読めない声("44444444-4444-4444-8444-444444444444")]);
  },
  render: () => withRouter(<LibraryScreen />),
};

/** 作れなかった理由をその場に出す。 名前と作り方は打ち直させない。 */
export const 作れなかった: Story = {
  beforeEach: () => {
    一覧([]);
    音高の一覧([{ midi: 57, name: "A3" }], [{ label: "1本で始める", midi: [57] }]);
    on(MethodPresetsDocument).respond(() => ({
      catalog: {
        methodPresets: [
          {
            id: "single" as MethodPresetId,
            label: "単独音",
            summary: "1音ずつ、間をあけて読む",
            rowCount: 29,
            unitCount: 102,
            estimatedSeconds: 265,
            passes: 1,
            reach: "ゆっくりした曲が歌えます。",
            reading: "1音ずつ読むので、読み間違えにくい。",
          },
        ],
      },
    }));
    on(CreateProjectDocument).respond(() => ({
      createProject: {
        outcome: {
          __typename: "StorageProblem",
          message: "ファイルを読み書きできませんでした。もう一度試してください。",
        },
      },
    }));
  },
  render: () => withRouter(<LibraryScreen />),
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    await userEvent.click(await canvas.findByRole("button", { name: "新しく作る" }));
    await userEvent.type(await canvas.findByLabelText("名前"), "ミナ");
    await userEvent.click(canvas.getByRole("button", { name: "作る" }));
    await waitFor(() =>
      expect(canvasElement.textContent).toContain(
        "ファイルを読み書きできませんでした。もう一度試してください。",
      ),
    );
    await expect(canvas.getByLabelText("名前")).toHaveValue("ミナ");
    await expect(on(CreateProjectDocument).sent()).toMatchObject([
      { displayName: "ミナ", preset: "single", tones: [57], rules: null },
    ]);
  },
};

export const 読み込み中: Story = { render: () => withRouter(<LibraryScreen />) };
