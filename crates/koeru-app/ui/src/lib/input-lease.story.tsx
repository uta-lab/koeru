import type { Meta, StoryObj } from "@storybook/react-vite";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { expect, userEvent, waitFor, within } from "storybook/test";

import { Button } from "~/components/button";
import { ArmInputDocument, CurrentInputDocument, ProbeInputDocument } from "~/gql/graphql";
import { on } from "~/lib/graphql/bridge.mock";
import type { DeviceId, ProjectLease } from "~/lib/graphql/scalars";
import { dropInput, ensureInput, inputQuery, openedInput } from "~/lib/input-lease";
import { 入力 } from "~/lib/input-lease.mock";

/*
 * 入力の持ち場所の約束を見る。 部品ではないので `components/` に置かない。
 */
const meta = { title: "運び口/入力の貸与" } satisfies Meta;
export default meta;
type Story = StoryObj<typeof meta>;

const PROJECT = "lease" as ProjectLease;

let rust: ReturnType<typeof 入力> | undefined;

const Holder = ({ preferred }: { preferred?: string }) => {
  const queryClient = useQueryClient();
  const { data, refetch } = useQuery(inputQuery(PROJECT));
  const ensure = useMutation({
    mutationFn: () =>
      ensureInput(queryClient, PROJECT, preferred as DeviceId | undefined, "未選択"),
  });

  const opened = useMutation({ mutationFn: () => openedInput(queryClient, PROJECT) });

  return (
    <div className="flex flex-col gap-3 p-4 text-slate-12">
      <Button onClick={() => void refetch()}>読み直す</Button>
      <Button onClick={() => ensure.mutate()}>録る前</Button>
      <Button onClick={() => opened.mutate()}>鳴らす前</Button>
      <Button
        onClick={() => {
          if (data?.input) void dropInput(queryClient, PROJECT, data.input.id);
        }}
      >
        切れた
      </Button>
      <p role="status">いま {data === undefined ? "読んでいる" : (data.input?.id ?? "なし")}</p>
      <p role="log">
        {ensure.error?.message ?? ensure.data ?? opened.error?.message ?? opened.data ?? ""}
      </p>
    </div>
  );
};

const press = (canvasElement: HTMLElement, name: string) =>
  userEvent.click(within(canvasElement).getByRole("button", { name }));

const shows = (canvasElement: HTMLElement, now: string, result = "") =>
  waitFor(async () => {
    const canvas = within(canvasElement);
    await expect(canvas.getByRole("status")).toHaveTextContent(`いま ${now}`);
    await expect(canvas.getByRole("log").textContent).toBe(result);
  });

const 開いた数 = () => on(ArmInputDocument).sent().length;

/** 読み直しではマイクを開かない。 */
export const 読むだけでは開かない: Story = {
  render: () => <Holder />,
  beforeEach: () => {
    入力({ chosen: "builtin" });
  },
  play: async ({ canvasElement }) => {
    await shows(canvasElement, "なし");
    // 閉じているあいだは、開き直されたかも見に行く。 ちょうど何回かは決まらない。
    const read = on(CurrentInputDocument).sent().length;
    await press(canvasElement, "読み直す");
    await waitFor(() => expect(on(CurrentInputDocument).sent().length).toBeGreaterThan(read));
    await expect(開いた数()).toBe(0);
  },
};

export const 開いていれば開き直さない: Story = {
  render: () => <Holder />,
  beforeEach: () => {
    入力({ chosen: "builtin", open: true });
  },
  play: async ({ canvasElement }) => {
    await shows(canvasElement, "input-1");
    await press(canvasElement, "録る前");
    await shows(canvasElement, "input-1", "input-1");
    await expect(開いた数()).toBe(0);
    await expect(on(ProbeInputDocument).sent()).toHaveLength(0);
  },
};

/** 画面で選んでいるマイクを、Rust が覚えているものより先に開く。 */
export const 閉じていれば開いて確かめる: Story = {
  render: () => <Holder preferred="usb" />,
  beforeEach: () => {
    入力({ chosen: "builtin" });
  },
  play: async ({ canvasElement }) => {
    await shows(canvasElement, "なし");
    await press(canvasElement, "録る前");
    await shows(canvasElement, "input-1", "input-1");
    await expect(on(ArmInputDocument).sent()).toMatchObject([{ lease: PROJECT, device: "usb" }]);
    await expect(on(ProbeInputDocument).sent()).toEqual([{ input: "input-1", durationMs: 400 }]);
  },
};

/**
 * 画面で選んでいるマイクと違うマイクでは録らせない。
 *
 * 収録中に別のマイクを選ぶと、Rust は断って前のマイクを開けたままにする。 画面の選択は
 * 新しいほうになるので、次に録る前に開き直す（`REQ-4GQKKD`）。
 */
export const 選んでいるマイクと違えば開き直す: Story = {
  render: () => <Holder preferred="usb" />,
  beforeEach: () => {
    rust = 入力({ chosen: "builtin", open: true, recording: true });
  },
  play: async ({ canvasElement }) => {
    await shows(canvasElement, "input-1");
    await press(canvasElement, "録る前");
    await shows(canvasElement, "input-1", "収録中はマイクを変えられない");

    rust?.録り終える();
    await press(canvasElement, "録る前");
    await shows(canvasElement, "input-2", "input-2");
    await expect(on(ArmInputDocument).sent()).toMatchObject([{ device: "usb" }, { device: "usb" }]);
  },
};

/** 選んだマイクを開けなければ、前のマイクも残っていない。 */
export const 開けなければ前の入力も残らない: Story = {
  render: () => <Holder preferred="usb" />,
  beforeEach: () => {
    入力({ chosen: "builtin", open: true, unopenable: ["usb"] });
  },
  play: async ({ canvasElement }) => {
    await shows(canvasElement, "input-1");
    await press(canvasElement, "録る前");
    await shows(canvasElement, "なし", "マイクを開けない");
  },
};

export const 届かなければ貸与を返さない: Story = {
  render: () => <Holder />,
  beforeEach: () => {
    入力({ chosen: "builtin", peak: 0 });
  },
  play: async ({ canvasElement }) => {
    await shows(canvasElement, "なし");
    await press(canvasElement, "録る前");
    await shows(canvasElement, "なし", "マイクから音が届いていません。設定で確かめてください。");
  },
};

export const 選んでいなければ開かない: Story = {
  render: () => <Holder />,
  beforeEach: () => {
    入力();
  },
  play: async ({ canvasElement }) => {
    await shows(canvasElement, "なし");
    await press(canvasElement, "録る前");
    await shows(canvasElement, "なし", "未選択");
    await expect(開いた数()).toBe(0);
  },
};

/** 切れた貸与は残さず、Rust が開き直していれば新しいものを引く。 */
export const 切れた貸与は引き直す: Story = {
  render: () => <Holder />,
  beforeEach: () => {
    rust = 入力({ chosen: "builtin", open: true });
  },
  play: async ({ canvasElement }) => {
    await shows(canvasElement, "input-1");
    rust?.開き直す("builtin");
    await press(canvasElement, "切れた");
    await shows(canvasElement, "input-2");

    rust?.閉じる();
    await press(canvasElement, "切れた");
    await shows(canvasElement, "なし");
    await expect(開いた数()).toBe(0);
  },
};

/** 抜けているあいだに押しても、挿し直したあとにもう一度押せる。 */
export const 抜けても開いていたことは残し_挿し直せば新しい貸与を返す: Story = {
  render: () => <Holder />,
  beforeEach: () => {
    rust = 入力({ chosen: "builtin", open: true });
  },
  play: async ({ canvasElement }) => {
    await shows(canvasElement, "input-1");
    rust?.閉じる();
    await press(canvasElement, "鳴らす前");
    await shows(canvasElement, "input-1", "マイクを見失った。つながっているか確かめてほしい");

    rust?.開き直す("builtin");
    await press(canvasElement, "鳴らす前");
    await shows(canvasElement, "input-2", "input-2");
    await expect(開いた数()).toBe(0);
  },
};
