import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect, fn, userEvent, waitFor, within } from "storybook/test";

import { CalibrationCard } from ".";
import { CalibrateInputDocument, GainDriftDocument, RestoreSavedGainDocument } from "~/gql/graphql";
import { on } from "~/lib/graphql/bridge.mock";
import type { InputLeaseId, ProjectLease } from "~/lib/graphql/scalars";
import { 入力 } from "~/lib/input-lease.mock";

const meta = {
  title: "領域/CalibrationCard",
  component: CalibrationCard,
  args: { project: "lease" as ProjectLease, ready: true, onStatus: fn() },
  decorators: [(Story) => <div className="w-96">{Story()}</div>],
} satisfies Meta<typeof CalibrationCard>;

export default meta;
type Story = StoryObj<typeof meta>;

const press = (canvasElement: HTMLElement, name: string) =>
  userEvent.click(within(canvasElement).getByRole("button", { name }));

export const 合わせる前: Story = {
  play: async ({ canvasElement }) => {
    // 関門にしない。合わせなくても進めることを、その場に書く。
    await expect(canvasElement.textContent).toContain("合わせなくても");
  },
};

export const マイクを選ぶ前: Story = { args: { ready: false } };

export const KOERUから動かせないマイク: Story = {
  beforeEach: () => {
    入力({ chosen: "builtin", open: true });
    on(CalibrateInputDocument).respond(() => ({
      calibrateInput: {
        outcome: {
          __typename: "InputCalibrated",
          gain: null,
          control: "SOFTWARE",
          peakDbfs: -14.2,
          settled: false,
        },
      },
    }));
  },
  play: async ({ canvasElement }) => {
    await press(canvasElement, "合わせる");
    // 自動調整しない相手には、どこを触ればよいかを書く（`REQ-XT9T78`）。
    await waitFor(() => expect(canvasElement.textContent).toContain("システム設定"));
    await expect(on(CalibrateInputDocument).sent()).toMatchObject([
      { lease: "lease", input: "input-1", durationMs: 4000 },
    ]);
  },
};

export const 前回の大きさへ戻す: Story = {
  beforeEach: () => {
    入力({ chosen: "builtin", open: true });
    on(GainDriftDocument).respond(() => ({
      project: {
        __typename: "Project",
        recording: {
          input: {
            id: "input-1" as InputLeaseId,
            gainDrift: { savedGain: 0.8, currentGain: 0.5 },
          },
        },
      },
    }));
    on(RestoreSavedGainDocument).respond(() => ({
      restoreSavedGain: { outcome: { __typename: "SavedGainRestored" } },
    }));
  },
  play: async ({ canvasElement, args }) => {
    await press(canvasElement, "前回との差を見る");
    await waitFor(() =>
      expect(canvasElement.textContent).toContain("前回は 80%、いまは 50% です。"),
    );
    await press(canvasElement, "前回へ戻す");
    await waitFor(() => expect(args.onStatus).toHaveBeenCalledWith("前回の大きさへ戻しました"));
    await expect(on(RestoreSavedGainDocument).sent()).toEqual([{ input: "input-1" }]);
  },
};
