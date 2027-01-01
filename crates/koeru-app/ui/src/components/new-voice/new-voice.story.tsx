import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect, fn, userEvent, within } from "storybook/test";

import { NewVoice } from ".";
import { 音高の一覧 } from "~/components/tone-picker/catalog.mock";
import { MethodPresetsDocument } from "~/gql/graphql";
import { on } from "~/lib/graphql/bridge.mock";
import type { MethodPresetId } from "~/lib/graphql/scalars";

const 単独音 = {
  id: "single" as MethodPresetId,
  label: "単独音",
  summary: "1音ずつ、間をあけて読む",
  rowCount: 21,
  unitCount: 102,
  estimatedSeconds: 265,
  passes: 1,
  reach: "ゆっくりした曲が歌えます。",
  reading: "1音ずつ読むので、読み間違えにくい。",
};

const 連続音 = {
  id: "sequential" as MethodPresetId,
  label: "連続音",
  summary: "続けて読む。音のつながりが滑らかになる",
  rowCount: 312,
  unitCount: 1176,
  estimatedSeconds: 4140,
  passes: 1,
  reach: "言葉のつながりが自然になります。",
  reading: "続けて読みます。行は短めです。",
};

const cvvc = {
  id: "cvvc" as MethodPresetId,
  label: "CVVC",
  summary: "短い並びを読む。音のつなぎ目も録る",
  rowCount: 180,
  unitCount: 720,
  estimatedSeconds: 2400,
  passes: 1,
  reach: "速い曲でも言葉が聞き取れます。",
  reading: "続けて読みます。読みにくい並びが混ざります。",
};

const meta = {
  title: "領域/NewVoice",
  component: NewVoice,
  args: { onCreate: fn(), onClose: fn(), creating: false },
  beforeEach: () => {
    on(MethodPresetsDocument).respond(() => ({
      catalog: { methodPresets: [単独音, cvvc, 連続音] },
    }));
    // 収録音高は作り方とは別に選ぶ（`REQ-QSVF0D`）。
    音高の一覧(
      [
        { midi: 55, name: "G3" },
        { midi: 57, name: "A3" },
        { midi: 62, name: "D4" },
        { midi: 69, name: "A4" },
      ],
      [
        { label: "1本で始める", midi: [57] },
        { label: "女声の目安", midi: [55, 62, 69] },
      ],
    );
  },
} satisfies Meta<typeof NewVoice>;

export default meta;
type Story = StoryObj<typeof meta>;

export const 名前を打つ前: Story = {
  play: async ({ canvasElement }) => {
    // 名前が空のうちは作れない。押せる的として出しておくと、押して失敗する。
    const create = [...canvasElement.querySelectorAll("button")].find(
      (b) => b.textContent === "作る",
    );
    await expect(create?.hasAttribute("disabled")).toBe(true);
  },
};

/**
 * 先頭が選ばれている（`REQ-2X53XQ`）。
 *
 * Rust 側が所要時間の短い順に並べるので、いちばん軽いものが初期値になる。
 * どれも選ばれていない状態を作らない——作るボタンが押せないまま止まる。
 */
export const 作り方を選ぶ: Story = {
  play: async ({ canvasElement }) => {
    const c = within(canvasElement);
    const radios = await c.findAllByRole("radio");
    await expect(radios).toHaveLength(3);
    await expect((radios[0] as HTMLInputElement).checked).toBe(true);

    // 選び直せる。 矢印キーでも行き来できることは役割が担保する。
    await userEvent.click(radios[2] as HTMLInputElement);
    await expect((radios[2] as HTMLInputElement).checked).toBe(true);
    await expect((radios[0] as HTMLInputElement).checked).toBe(false);
  },
};

/** 名前と作り方の両方が揃って初めて作れる。 */
export const 選んで作る: Story = {
  play: async ({ canvasElement, args }) => {
    const c = within(canvasElement);
    await userEvent.type(await c.findByLabelText("名前"), "ミナ");
    await userEvent.click((await c.findAllByRole("radio"))[2] as HTMLInputElement);
    await userEvent.click(await c.findByRole("button", { name: "作る" }));
    // 既定は1本（A3）。音高は作り方とは別に渡る（`REQ-QSVF0D`）。
    await expect(args.onCreate).toHaveBeenCalledWith("ミナ", "sequential", [57], null);
  },
};

/**
 * 収録音高は作り方とは別に選ぶ（`REQ-QSVF0D`）。
 *
 * 「多音階連続音」という組で固定しない。 固定すると、本数も音高も
 * こちらの決め打ちになる。
 */
export const 音高を選んで作る: Story = {
  play: async ({ canvasElement, args }) => {
    const c = within(canvasElement);
    await userEvent.type(await c.findByLabelText("名前"), "ミナ");
    await userEvent.click(await c.findByRole("button", { name: /女声の目安/ }));
    await userEvent.click(await c.findByRole("button", { name: "作る" }));
    await expect(args.onCreate).toHaveBeenCalledWith("ミナ", "single", [55, 62, 69], null);
  },
};

/**
 * 綴りの表は作るときにだけ選べる（`DEC-99N2X1`）。 選んだ中身がそのまま渡る。
 */
export const 綴りの表を選んで作る: Story = {
  play: async ({ canvasElement, args }) => {
    const c = within(canvasElement);
    await userEvent.type(await c.findByLabelText("名前"), "ミナ");
    await userEvent.upload(
      await c.findByLabelText("綴りの表（presamp.ini）"),
      new File(["[BEGINING_CV]"], "presamp.ini"),
    );
    await expect(await c.findByText("presamp.ini")).toBeVisible();
    await userEvent.click(await c.findByRole("button", { name: "作る" }));
    await expect(args.onCreate).toHaveBeenCalledWith("ミナ", "single", [57], {
      name: "presamp.ini",
      content: btoa("[BEGINING_CV]"),
    });
  },
};

export const 作っている: Story = { args: { creating: true } };
