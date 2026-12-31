import type { Meta, StoryObj } from "@storybook/react-vite";
import { StrictMode, useState } from "react";
import { expect, userEvent, waitFor, within } from "storybook/test";

import { ProjectGate, ProjectSession, useProjectLease } from ".";
import { leaseOf, 開いた回数, 開ける } from "./open.mock";
import { OpenProjectDocument } from "~/gql/graphql";
import { on } from "~/lib/graphql/bridge.mock";

const ID = "11111111-1111-4111-8111-111111111111";
const OTHER = "22222222-2222-4222-8222-222222222222";

/** 中身の代わり。 届いた貸与を見せる。 */
const 中身 = () => <p>中身 {useProjectLease() ?? "貸与なし"}</p>;

const Harness = ({ id }: { id: string | undefined }) => (
  <ProjectSession id={id}>
    <ProjectGate>
      <中身 />
    </ProjectGate>
  </ProjectSession>
);

const meta = {
  title: "部品/ProjectGate",
  component: Harness,
  args: { id: ID },
} satisfies Meta<typeof Harness>;

export default meta;
type Story = StoryObj<typeof meta>;

export const 開いている途中: Story = {};

export const 開いたあと: Story = {
  beforeEach: 開ける,
  play: async ({ canvasElement }) => {
    await waitFor(() => expect(canvasElement.textContent).toContain(leaseOf(ID)));
  },
};

/**
 * 本体の開発ビルドは `StrictMode` で、effect を付け外して2回走らせる。 そこで指示の
 * 返事を取りこぼすと、「開いています」のまま進まなくなる。
 */
export const 開いたあと_StrictMode: Story = {
  beforeEach: 開ける,
  render: (args) => (
    <StrictMode>
      <Harness {...args} />
    </StrictMode>
  ),
  play: async ({ canvasElement }) => {
    await waitFor(() => expect(canvasElement.textContent).toContain(leaseOf(ID)));
  },
};

export const 音源なし: Story = {
  args: { id: undefined },
  play: async ({ canvasElement }) => {
    await expect(canvasElement.textContent).toContain("貸与なし");
    await expect(開いた回数()).toBe(0);
  },
};

export const 開けなかった: Story = {
  beforeEach: () => {
    on(OpenProjectDocument).respond(() => ({
      openProject: {
        outcome: { __typename: "ReferenceNotFound", message: "その声が見つからない" },
      },
    }));
  },
  play: async ({ canvasElement }) => {
    await within(canvasElement).findByRole("alert");
    await expect(canvasElement.textContent).toContain("その声が見つからない");
    await expect(canvasElement.textContent).not.toContain("中身");
  },
};

/** 場を移るのと同じ形。 外枠は残り、中身だけが差し替わる。 */
const 場を移る = () => {
  const [place, setPlace] = useState<"収録" | "曲バンク">("収録");
  return (
    <ProjectSession id={ID}>
      <ProjectGate>
        <p>{place}</p>
        <button type="button" onClick={() => setPlace("曲バンク")}>
          曲バンクへ
        </button>
      </ProjectGate>
    </ProjectSession>
  );
};

export const 場を移っても開き直さない: Story = {
  beforeEach: 開ける,
  render: () => <場を移る />,
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    await userEvent.click(await canvas.findByRole("button", { name: "曲バンクへ" }));
    await waitFor(() => expect(canvasElement.textContent).toContain("曲バンク"));
    // 開き直すと、収録セッションが録音の途中で切り替わりうる。
    await expect(開いた回数()).toBe(1);
  },
};

const 音源を替える = () => {
  const [id, setId] = useState(ID);
  return (
    <>
      <button type="button" onClick={() => setId(OTHER)}>
        別の音源へ
      </button>
      <Harness id={id} />
    </>
  );
};

/** 音源を替えると開き直し、前の音源の貸与は渡らない。 */
export const 音源を替える_開き直す: Story = {
  beforeEach: 開ける,
  render: () => <音源を替える />,
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    await waitFor(() => expect(canvasElement.textContent).toContain(leaseOf(ID)));
    await userEvent.click(canvas.getByRole("button", { name: "別の音源へ" }));
    await waitFor(() => expect(canvasElement.textContent).toContain(leaseOf(OTHER)));
    await expect(canvasElement.textContent).not.toContain(leaseOf(ID));
    await expect(開いた回数()).toBe(2);
  },
};
