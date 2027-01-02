import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect, fn } from "storybook/test";

import { ReviewEntry } from ".";
import type { ReviewItem } from "~/lib/review";

const item: Pick<ReviewItem, "state" | "cause"> = { state: "IN_QUEUE", cause: "SHARPNESS" };

const meta = {
  title: "部品/ReviewEntry",
  component: ReviewEntry,
  args: { item, adopted: true, individual: true, onConfirm: fn(), onRerecord: fn(), busy: false },
  decorators: [(Story) => <div className="w-96">{Story()}</div>],
} satisfies Meta<typeof ReviewEntry>;

export default meta;
type Story = StoryObj<typeof meta>;

export const 境界が曖昧: Story = {
  play: async ({ canvasElement }) => {
    // 成分の名前を出さない（`REQ-2MGP75` (3)）。
    await expect(canvasElement.textContent).not.toContain("境界鋭さ");
    await expect(canvasElement.textContent).not.toContain("SHARPNESS");
  },
};

export const ほかの回と違う: Story = {
  args: { item: { ...item, cause: "PRIOR" } },
};

export const 音が割れている: Story = {
  args: { item: { ...item, cause: "ACOUSTIC" } },
};

export const 手前で途切れていない: Story = {
  args: { item: { ...item, cause: "BRANCH_MISMATCH" } },
  play: async ({ canvasElement }) => {
    // 用語を出さない（`REQ-2MGP75` (3)）。
    await expect(canvasElement.textContent).not.toContain("閉鎖");
    await expect(canvasElement.textContent).not.toContain("BRANCH");
  },
};

export const 理由が分からない: Story = {
  args: { item: { ...item, cause: null } },
};

export const 直せない違反: Story = {
  args: { item: { ...item, state: "BLOCKED", cause: null } },
  play: async ({ canvasElement }) => {
    // 直せないものを「これでよい」で通させない（`REQ-JM8TNV`）。
    await expect(canvasElement.textContent).not.toContain("これでよい");
    await expect(canvasElement.textContent).toContain("録り直す");
  },
};

export const まとめて確認へ切り替えたあと: Story = {
  args: { individual: false },
  play: async ({ canvasElement }) => {
    // 1件ずつ確定できるのは個別確認のときだけ（`OBL-ACQ1GX`）。
    await expect(canvasElement.textContent).not.toContain("これでよい");
  },
};

export const 確認が済んでいる: Story = {
  args: { item: { ...item, state: "AUTO_CONFIRMED" } },
  play: async ({ canvasElement }) => {
    await expect(canvasElement.textContent).not.toContain("これでよい");
  },
};

export const 切り出しがまだ無い: Story = {
  args: { item: null },
};

export const 使っていない回を見ている: Story = {
  args: { adopted: false },
  play: async ({ canvasElement }) => {
    /*
      押す的を出さない。 確認も録り直しも採用中の回のものに効くので、
      見ている波形と食い違う。
    */
    await expect(canvasElement.textContent).not.toContain("これでよい");
    await expect(canvasElement.textContent).not.toContain("録り直す");
  },
};

export const 走っている間: Story = {
  args: { busy: true },
};
