import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect, userEvent, waitFor, within } from "storybook/test";

import { StudioShell } from ".";
import { ProjectGate, ProjectSession } from "~/components/project-gate";
import { 開いた回数, 開ける } from "~/components/project-gate/open.mock";
import { LibraryDocument, SubbanksDocument } from "~/gql/graphql";
import { on } from "~/lib/graphql/bridge.mock";
import { 一覧, 声 } from "~/lib/library.mock";
import { withRouter } from "~/lib/story-router";
import { type MockSubbank, 枠を返す } from "~/lib/subbanks.mock";

const NAGI = "11111111-1111-4111-8111-111111111111";
const HARUKAZE = "22222222-2222-4222-8222-222222222222";

const voice = (id: string, name: string, hue: number) =>
  声(id, name, {
    covered: 30,
    required: 102,
    singableSongs: 2,
    songsInBank: 4,
    rings: [],
    color: { hue, chroma: 0.6, lightness: 0.5 },
  });

const subbank = (
  id: string,
  voiceColor: string | null,
  tone: string,
  method: MockSubbank["method"],
): MockSubbank => ({
  id,
  voiceColor,
  method,
  tone: { midi: 57, name: tone },
  progress: { recordedRows: 0, rows: 131 },
  hasTakes: false,
});

const 棚 = () => {
  一覧([voice(NAGI, "ナギ", 175), voice(HARUKAZE, "ハルカゼ", 290)]);
};

const 開く = () => {
  棚();
  開ける();
  枠を返す(() => [
    subbank("sb-1", "Normal", "A3", "CVVC"),
    subbank("sb-2", "Whisper", "A3", "CVVC"),
  ]);
};

/** 場の画面の代わり。 `<main>` と見出しは場の画面が持つ。 */
const Screen = () => (
  <main className="h-full p-8">
    <h1 className="text-xl font-semibold">収録</h1>
  </main>
);

const shell = (id: string | undefined, path: string) =>
  withRouter(
    <ProjectSession id={id}>
      <StudioShell id={id}>
        <ProjectGate>
          <Screen />
        </ProjectGate>
      </StudioShell>
    </ProjectSession>,
    path,
  );

const meta = {
  title: "画面/StudioShell",
  component: StudioShell,
  parameters: { layout: "fullscreen" },
  args: { id: NAGI, children: null },
  render: () => <div className="h-160 w-240">{shell(NAGI, `/record?id=${NAGI}`)}</div>,
} satisfies Meta<typeof StudioShell>;

export default meta;
type Story = StoryObj<typeof meta>;

/** 棚は実データ、木は音源を開いたあとに読んだ枠。 */
export const 音源を開いた: Story = {
  beforeEach: 開く,
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    await canvas.findByRole("list", { name: "Normal" });
    await expect(canvas.getByRole("list", { name: "Whisper" })).toBeVisible();
    await expect(canvas.getByRole("link", { name: "ハルカゼ" })).toBeVisible();
    // 枠が木に出てから、音源を開いたのは1回だけ。
    await expect(開いた回数()).toBe(1);
  },
};

/**
 * 外枠を畳んで開き直しても、音源を開き直さない。
 *
 * 開く指示を出すのが木の側だと、木が付き直すたびに指示が飛ぶ（`REQ-RJ3JMN`）。
 */
export const 畳んで開き直す: Story = {
  beforeEach: 開く,
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    await canvas.findByRole("list", { name: "Normal" });
    const toggle = canvas.getByRole("button", { name: "サイドバー" });
    await userEvent.click(toggle);
    await userEvent.click(toggle);
    await canvas.findByRole("list", { name: "Normal" });
    await expect(開いた回数()).toBe(1);
  },
};

/** 音源を開く途中。 枠はまだ読みに行かない。 外枠は先に出ている。 */
export const 開く途中: Story = {
  beforeEach: () => {
    棚();
    // 解決しない。 開く前に枠を引くと `app.no_project` になる。
  },
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    await canvas.findByRole("link", { name: "ハルカゼ" });
    await expect(canvas.getByText("サブバンクを読んでいます")).toBeVisible();
    await expect(on(SubbanksDocument).sent()).toHaveLength(0);
  },
};

/** 枠を読めなかった。 外枠と棚は残る。 */
export const 枠を読めなかった: Story = {
  beforeEach: () => {
    開く();
    on(SubbanksDocument).fail({ message: "音源が開かれていません" });
  },
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    await waitFor(() => expect(canvas.getByText("サブバンクを読めませんでした")).toBeVisible());
    await expect(canvas.getByRole("link", { name: "ハルカゼ" })).toBeVisible();
  },
};

/** 棚を読めなかった。 場の画面は出られる。 */
export const 棚を読めなかった: Story = {
  beforeEach: () => {
    on(LibraryDocument).fail({ message: "一覧を読めませんでした" });
  },
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    await waitFor(() => expect(canvas.getByText("音源の一覧を読めませんでした")).toBeVisible());
  },
};

/** 音源を選ばない画面（新しい音源）。 開かず、枠も読まない。 */
export const 新しい音源: Story = {
  beforeEach: 棚,
  render: () => <div className="h-160 w-240">{shell(undefined, "/new")}</div>,
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    const fresh = await canvas.findByRole("link", { name: "新しい音源" });
    await expect(fresh.getAttribute("aria-current")).toBe("page");
    await expect(開いた回数()).toBe(0);
    await expect(on(SubbanksDocument).sent()).toHaveLength(0);
  },
};
