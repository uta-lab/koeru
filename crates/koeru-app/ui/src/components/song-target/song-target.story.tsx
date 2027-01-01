import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect, userEvent, within } from "storybook/test";

import { SongTarget } from ".";
import { leaseOf } from "~/components/project-gate/open.mock";
import { RepackRecordingListDocument, SongNotesDocument } from "~/gql/graphql";
import { on } from "~/lib/graphql/bridge.mock";
import type { NoteId } from "~/lib/graphql/scalars";

const note = (id: string, lyric: string, tone: string) => ({
  id: id as NoteId,
  lyric,
  tone: { name: tone },
});

const meta = {
  title: "領域/SongTarget",
  component: SongTarget,
  args: { lease: leaseOf("v1"), songId: "s1", title: "さくらさくら" },
  beforeEach: () => {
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
    on(RepackRecordingListDocument).respond(() => ({
      repackRecordingList: {
        outcome: { __typename: "RecordingListRepacked", addedRows: 2 },
      },
    }));
  },
} satisfies Meta<typeof SongTarget>;

export default meta;
type Story = StoryObj<typeof meta>;

export const 拍を選ぶ: Story = {
  play: async ({ canvasElement }) => {
    const c = within(canvasElement);
    await expect(await c.findAllByRole("button", { pressed: false })).toHaveLength(3);
  },
};

/** 選んだ範囲を渡して、足した行数を返す（`REQ-3C7JZY`）。 */
export const 歌えるようにする: Story = {
  play: async ({ canvasElement }) => {
    const c = within(canvasElement);
    const beats = await c.findAllByRole("button", { pressed: false });
    await userEvent.click(beats[0] as HTMLElement);
    await userEvent.click(await c.findByRole("button", { name: "ここを歌えるようにする" }));
    await expect(await c.findByText(/行を足しました/)).toBeTruthy();
    // 選んだ拍は、両端を含むノートの識別子で送る。
    await expect(on(RepackRecordingListDocument).sent()).toMatchObject([
      { lease: leaseOf("v1"), selections: [{ song: "s1", spans: [{ first: "n0", last: "n0" }] }] },
    ]);
  },
};
