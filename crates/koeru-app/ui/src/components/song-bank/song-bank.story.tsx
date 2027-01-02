import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect, userEvent, waitFor, within } from "storybook/test";

import { SongBank } from ".";
import { leaseOf } from "~/components/project-gate/open.mock";
import {
  ImportSongsDocument,
  SongBankSongsDocument,
  type SongBankSongsQuery,
  SongFileDraftsDocument,
} from "~/gql/graphql";
import { on } from "~/lib/graphql/bridge.mock";
import type { SongId } from "~/lib/graphql/scalars";

type Song = Extract<
  SongBankSongsQuery["project"],
  { __typename: "Project" }
>["repertoire"]["songs"][number];

const songs: Song[] = [
  {
    id: "b1" as SongId,
    title: "さくらさくら",
    noteCount: 14,
    inBank: true,
    license: "パブリックドメイン",
  },
  {
    id: "b2" as SongId,
    title: "New Project — 主旋律",
    noteCount: 96,
    inBank: true,
    license: "不明（配布物には含めない）",
  },
  {
    id: "b3" as SongId,
    title: "New Project — ハモリ",
    noteCount: 96,
    inBank: false,
    license: "不明（配布物には含めない）",
  },
];

const 並べる = (list: Song[]) => {
  on(SongBankSongsDocument).respond(() => ({
    project: { __typename: "Project", repertoire: { songs: list } },
  }));
};

/** どの story でも要る読み。story ごとの `beforeEach` は meta のあとに走る。 */
const 台帳 = () => 並べる(songs);

const meta = {
  title: "領域/SongBank",
  component: SongBank,
  args: { lease: leaseOf("v1") },
  beforeEach: 台帳,
  decorators: [(Story) => <div className="w-120">{Story()}</div>],
} satisfies Meta<typeof SongBank>;

export default meta;
type Story = StoryObj<typeof meta>;

export const 持ち込んだ曲が並ぶ: Story = {
  play: async ({ canvasElement }) => {
    await waitFor(() => expect(canvasElement.textContent).toContain("さくらさくら"));

    /*
      外した曲も一覧に残る（`REQ-HY9FJS`）。
      消すと、間違えて外した曲を戻す的がどこにも無くなる。
    */
    await expect(canvasElement.textContent).toContain("New Project — ハモリ");
    // 状態を字でも出す（`docs/reports/ux/direction.md`）。的の名前だけで言わない。
    await expect(canvasElement.textContent).toContain("外してあります");
    const labels = [...canvasElement.querySelectorAll("[aria-label]")].map((e) =>
      e.getAttribute("aria-label"),
    );
    await expect(labels).toContain("New Project — ハモリ を目標に戻す");
    await expect(labels).toContain("さくらさくら を目標から外す");
  },
};

/** 題はファイル名から採るので、そのままでは並べられないことがある。 */
export const 題を打ち直す: Story = {
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    const open = await canvas.findByLabelText("New Project — 主旋律 の題を変える");
    await userEvent.click(open);

    // 名札は見える字で置く（`REQ-E65GR8`）。`placeholder` は名前にならない。
    const field = await canvas.findByLabelText("題");
    await expect(field).toHaveValue("New Project — 主旋律");

    // 変えていないうちは押せない。同じ題で書き戻さない。
    await expect(canvas.getByRole("button", { name: "変える" })).toBeDisabled();
  },
};

/**
 * 題を決めてから入れる（`REQ-HY9FJS`）。
 *
 * **選んだ瞬間に台帳へ入れない。** ファイル名がそのまま題になると、
 * `New Project` のような行が黙って並ぶ。
 */
export const 題を決めてから入れる: Story = {
  beforeEach: () => {
    台帳();
    on(SongFileDraftsDocument).respond(() => ({
      songFileDrafts: {
        __typename: "SongFileDrafts",
        drafts: [
          {
            titleHint: "New Project — 主旋律",
            noteCount: 96,
            lowest: { name: "A3" },
            highest: { name: "D4" },
          },
          // 候補が空のこともある。 そのときは欄も空で、本人が打つまで進めない。
          { titleHint: "", noteCount: 96, lowest: { name: "D3" }, highest: { name: "A3" } },
        ],
      },
    }));
    on(ImportSongsDocument).respond(() => ({
      importSongs: { outcome: { __typename: "SongsImported", songs: [{ id: "n1" as SongId }] } },
    }));
  },
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    const file = new File(["name: x\n"], "New Project.ustx", { type: "text/yaml" });
    await userEvent.upload(await canvas.findByLabelText("UST / USTX のファイル"), file);

    await waitFor(() => expect(canvasElement.textContent).toContain("題を決めると入ります"));
    const fields = await canvas.findAllByLabelText("題");
    await expect(fields).toHaveLength(2);
    await expect(fields[0]).toHaveValue("New Project — 主旋律");
    await expect(fields[1]).toHaveValue("");

    // 空の題があるうちは入れられない。
    await expect(canvas.getByRole("button", { name: "取り込む" })).toBeDisabled();
    await userEvent.type(fields[1] as HTMLInputElement, "ハモリ");
    await expect(canvas.getByRole("button", { name: "取り込む" })).toBeEnabled();
  },
};

export const まだ一曲も無い: Story = {
  beforeEach: () => 並べる([]),
  play: async ({ canvasElement }) => {
    // バンクが空でも成立する（`REQ-HY9FJS`）。欠けを失敗として描かない。
    await waitFor(() => expect(canvasElement.textContent).toContain("まだ1曲もありません"));
  },
};
