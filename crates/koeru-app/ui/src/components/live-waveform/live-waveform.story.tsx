import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect, waitFor } from "storybook/test";

import { LiveWaveform } from ".";
import { leaseOf } from "~/components/project-gate/open.mock";
import { InputEnvelopeDocument } from "~/gql/graphql";
import { stream } from "~/lib/graphql/bridge.mock";
import { 入力 } from "~/lib/input-lease.mock";

const meta = {
  title: "部品/LiveWaveform",
  component: LiveWaveform,
  args: { project: leaseOf("声") },
  decorators: [(Story) => <div className="w-96">{Story()}</div>],
  beforeEach: () => {
    入力({ chosen: "builtin", open: true });
  },
} satisfies Meta<typeof LiveWaveform>;

export default meta;
type Story = StoryObj<typeof meta>;

export const 開いた直後: Story = {
  play: async ({ canvasElement }) => {
    // canvas は読み上げに何も出さない。値はメーターが持つ（`REQ-E65GR8`）。
    await expect(canvasElement.querySelector("canvas")?.getAttribute("role")).toBe("img");
    await expect(canvasElement.querySelector("meter")).not.toBeNull();
  },
};

/**
 * 音が届いていて、割れた回もある。
 *
 * **割れた回数は Rust が数えた値をそのまま出す。** 画面で通知を数えていた
 * ときは、1つの割れが窓に残っているあいだ約 30 回に膨らんでいた
 * （`REQ-XBTGR5` の定義は3サンプル以上の連続）。ここが通れば、
 * 届いた値を足し込んでいないことが分かる。
 */
export const 割れた回がある: Story = {
  play: async ({ canvasElement }) => {
    const envelope = stream(InputEnvelopeDocument);
    await waitFor(() => expect(envelope.running()).toEqual([{ input: "input-1" }]));
    const frame = {
      inputEnvelope: {
        __typename: "InputEnvelopeFrame" as const,
        steps: Array.from({ length: 300 }, (_, i) => {
          const v = Math.abs(Math.sin(i / 6) * 0.9);
          return { low: -v, high: v };
        }),
        clippedRuns: 2,
      },
    };
    envelope.push(frame);
    envelope.push(frame);
    await waitFor(() => expect(canvasElement.textContent).toContain("2 回"));
    // 足し込んでいたら、通知の数だけ増えて 2 のままにはならない。
    await expect(canvasElement.textContent).not.toContain("4 回");
  },
};
