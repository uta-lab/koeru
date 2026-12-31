import type { Meta, StoryObj } from "@storybook/react-vite";
import { fn } from "storybook/test";

import { VoiceTile } from ".";
import { makeFragmentData } from "~/gql";
import { VoiceTile_ProjectListingFragmentDoc } from "~/gql/graphql";

const meta = {
  title: "声/VoiceTile",
  component: VoiceTile,
  args: { onOpen: fn() },
} satisfies Meta<typeof VoiceTile>;

export default meta;
type Story = StoryObj<typeof meta>;

export const 育っている途中: Story = {
  args: {
    project: makeFragmentData(
      {
        __typename: "ProjectSummary",
        displayName: "ミナ",
        method: "SINGLE",
        voice: {
          covered: 30,
          required: 102,
          singableSongs: 2,
          songsInBank: 4,
          rings: [
            { covered: 6, total: 6 },
            { covered: 8, total: 8 },
            { covered: 8, total: 8 },
            { covered: 8, total: 8 },
            { covered: 0, total: 8 },
          ],
          color: { hue: 318, chroma: 0.6, lightness: 0.45 },
        },
      },
      VoiceTile_ProjectListingFragmentDoc,
    ),
  },
};

export const 閉じた: Story = {
  args: {
    project: makeFragmentData(
      {
        __typename: "ProjectSummary",
        displayName: "みなも",
        method: "SINGLE",
        voice: {
          covered: 102,
          required: 102,
          singableSongs: 4,
          songsInBank: 4,
          rings: Array.from({ length: 15 }, () => ({ covered: 8, total: 8 })),
          color: { hue: 196, chroma: 0.5, lightness: 0.6 },
        },
      },
      VoiceTile_ProjectListingFragmentDoc,
    ),
  },
};

export const 読めなかった: Story = {
  args: {
    project: makeFragmentData(
      {
        __typename: "UnreadableProject",
        unreadableName: null,
        message: "音源の情報を読めない",
      },
      VoiceTile_ProjectListingFragmentDoc,
    ),
  },
};

/** 名前は読める。 開くと台帳が今の形へ移る。 */
export const 開くと移行する: Story = {
  args: {
    project: makeFragmentData(
      {
        __typename: "UnreadableProject",
        unreadableName: "ミナ",
        message: "音源を開くと、記録が新しい形に移る",
      },
      VoiceTile_ProjectListingFragmentDoc,
    ),
  },
};
