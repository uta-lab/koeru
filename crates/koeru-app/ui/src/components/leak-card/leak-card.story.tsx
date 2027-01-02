import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect, fn, userEvent, waitFor, within } from "storybook/test";

import { LeakCard } from ".";
import { CheckGuideLeakDocument, PlayGuidePitchDocument } from "~/gql/graphql";
import { on } from "~/lib/graphql/bridge.mock";
import type { PlaybackId, ProjectLease } from "~/lib/graphql/scalars";
import { 入力 } from "~/lib/input-lease.mock";

const meta = {
  title: "領域/LeakCard",
  component: LeakCard,
  args: {
    project: "lease" as ProjectLease,
    ready: true,
    midi: 60,
    onStatus: fn(),
    onChecked: fn(),
  },
  decorators: [(Story) => <div className="w-96">{Story()}</div>],
} satisfies Meta<typeof LeakCard>;

export default meta;
type Story = StoryObj<typeof meta>;

let rust: ReturnType<typeof 入力> | undefined;

const answers = (leaking: boolean) => {
  rust = 入力({ chosen: "builtin", open: true });
  on(CheckGuideLeakDocument).respond(() => ({
    checkGuideLeak: { outcome: { __typename: "GuideLeakChecked", check: { leaking } } },
  }));
};

const press = (canvasElement: HTMLElement, name: string) =>
  userEvent.click(within(canvasElement).getByRole("button", { name }));

export const 確かめる前: Story = {};

export const 入っていない: Story = {
  beforeEach: () => {
    answers(false);
    on(PlayGuidePitchDocument).respond(() => ({
      playGuidePitch: {
        outcome: { __typename: "PlaybackStarted", playback: "p1" as PlaybackId },
      },
    }));
  },
  play: async ({ canvasElement }) => {
    await press(canvasElement, "確かめる");
    await waitFor(() => expect(canvasElement.textContent).toContain("入っていません"));
    await expect(on(CheckGuideLeakDocument).sent()).toEqual([{ input: "input-1", tone: 60 }]);
    await press(canvasElement, "音の高さを聞く");
    await waitFor(() =>
      expect(on(PlayGuidePitchDocument).sent()).toEqual([{ input: "input-1", tone: 60 }]),
    );
  },
};

export const 入っている: Story = {
  beforeEach: () => {
    answers(true);
  },
  play: async ({ canvasElement }) => {
    await press(canvasElement, "確かめる");
    // 止めない。回り込んでいても録れることを、その場に書く。
    await waitFor(() => expect(canvasElement.textContent).toContain("このままでも録れます"));
  },
};

export const マイクが抜けた: Story = {
  beforeEach: () => {
    answers(false);
  },
  play: async ({ canvasElement }) => {
    rust?.閉じる();
    await press(canvasElement, "確かめる");
    await waitFor(() =>
      expect(canvasElement.textContent).toContain(
        "マイクを見失った。つながっているか確かめてほしい",
      ),
    );
    await expect(on(CheckGuideLeakDocument).sent()).toEqual([]);
  },
};
