import type { Meta, StoryObj } from "@storybook/react-vite";
import { useState } from "react";
import { expect, userEvent, waitFor, within } from "storybook/test";

import { Button } from "~/components/button";
import { leaseOf } from "~/components/project-gate/open.mock";
import { CurrentInputDocument, InputEnvelopeDocument } from "~/gql/graphql";
import { on, stream } from "~/lib/graphql/bridge.mock";

import { 入力 } from "./input-lease.mock";
import { useInputEnvelope } from "./use-input-envelope";

/*
 * 購読をどの入力へ付けるかの約束を、実ブラウザで見る。 部品ではないので `components/` に置かない。
 */
const Frames = () => {
  const [frames, setFrames] = useState(0);
  useInputEnvelope(leaseOf("声"), () => setFrames((n) => n + 1));
  return <p role="status">{frames} 枚</p>;
};

const Stage = () => {
  const [shown, setShown] = useState(true);
  return (
    <div className="flex flex-col gap-3 p-4 text-1">
      <Button onClick={() => setShown(false)}>外す</Button>
      {shown && <Frames />}
    </div>
  );
};

/** story ごとの、入力を持つ Rust の代わり。 読みは描いた直後に走るので、描く前に用意する。 */
let mic: ReturnType<typeof 入力>;

const meta = {
  title: "運び口/入力の包絡",
  render: () => <Stage />,
  beforeEach: () => {
    mic = 入力({ chosen: "builtin", open: true });
  },
} satisfies Meta;
export default meta;
type Story = StoryObj<typeof meta>;

const envelope = () => stream(InputEnvelopeDocument);
const FRAME = {
  inputEnvelope: { __typename: "InputEnvelopeFrame" as const, steps: [], clippedRuns: 0 },
};
const ENDED = { inputEnvelope: { __typename: "InputLeaseEnded" as const } };

/** 部品が外れたら購読をやめる。 やめないと、画面を移るたびに Rust の側に残る。 */
export const 外れたらやめる: Story = {
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    await waitFor(() => expect(envelope().running()).toEqual([{ input: "input-1" }]));
    envelope().push(FRAME);
    await expect(await canvas.findByText("1 枚")).toBeVisible();
    await userEvent.click(canvas.getByRole("button", { name: "外す" }));
    await expect(envelope().running()).toEqual([]);
  },
};

/** 挿し直しで貸与が切れたら、新しい貸与で始め直す。 */
export const 開き直されたら付け直す: Story = {
  play: async () => {
    await waitFor(() => expect(envelope().running()).toEqual([{ input: "input-1" }]));
    mic.開き直す("builtin");
    envelope().push(ENDED);
    await waitFor(() => expect(envelope().running()).toEqual([{ input: "input-2" }]));
  },
};

/** 閉じていない貸与の流れが終わっても、同じ貸与へは付け直さない。 付けると休みなく繰り返す。 */
export const 終わった貸与へ付け直さない: Story = {
  play: async () => {
    await waitFor(() => expect(envelope().running()).toEqual([{ input: "input-1" }]));
    const read = on(CurrentInputDocument).sent().length;
    envelope().push(ENDED);
    await waitFor(() => expect(on(CurrentInputDocument).sent().length).toBeGreaterThan(read));
    await waitFor(() => expect(envelope().running()).toEqual([]));
    await new Promise((r) => setTimeout(r, 200));
    await expect(envelope().running()).toEqual([]);
  },
};

/** 抜けているあいだは購読しない。 戻って Rust が開き直したら、知らせが無くても始める。 */
export const 抜けたマイクが戻ったら始める: Story = {
  play: async () => {
    await waitFor(() => expect(envelope().running()).toEqual([{ input: "input-1" }]));
    mic.閉じる();
    envelope().push(ENDED);
    await waitFor(() => expect(envelope().running()).toEqual([]));
    mic.開き直す("builtin");
    await waitFor(() => expect(envelope().running()).toEqual([{ input: "input-2" }]), {
      timeout: 3000,
    });
  },
};
