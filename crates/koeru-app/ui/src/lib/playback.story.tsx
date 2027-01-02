import type { Meta, StoryObj } from "@storybook/react-vite";
import { useMutation, useQueryClient } from "@tanstack/react-query";
import { expect, mocked, userEvent, waitFor, within } from "storybook/test";

import { Button } from "~/components/button";
import { PlayTakeDocument, SingSongDocument, StopPlaybackDocument } from "~/gql/graphql";
import { on, send } from "~/lib/graphql/bridge.mock";
import type { PlaybackId, ProjectLease, TakeId } from "~/lib/graphql/scalars";
import { api, errorMessage } from "~/lib/ipc";
import { playTake, stopPlayback } from "~/lib/playback";
import { singSong } from "~/lib/songs";

/*
 * 再生の持ち場所の約束を見る。 部品ではないので `components/` に置かない。
 */
const meta = { title: "運び口/再生" } satisfies Meta;
export default meta;
type Story = StoryObj<typeof meta>;

const PROJECT = "lease" as ProjectLease;

const Holder = () => {
  const queryClient = useQueryClient();
  const play = useMutation({ mutationFn: () => playTake(queryClient, PROJECT, "1" as TakeId) });
  const sing = useMutation({ mutationFn: () => singSong(queryClient, PROJECT, "s1") });
  const stop = useMutation({ mutationFn: () => stopPlayback(queryClient) });

  return (
    <div className="flex flex-col gap-3 p-4 text-slate-12">
      <Button onClick={() => play.mutate()}>鳴らす</Button>
      <Button onClick={() => sing.mutate()}>歌わせる</Button>
      <Button onClick={() => stop.mutate()}>止める</Button>
      <p role="log">{play.error === null ? "" : errorMessage(play.error)}</p>
    </div>
  );
};

const press = (canvasElement: HTMLElement, name: string) =>
  userEvent.click(within(canvasElement).getByRole("button", { name }));

const started = (playback: string) => ({
  playTake: {
    outcome: { __typename: "PlaybackStarted" as const, playback: playback as PlaybackId },
  },
});

const stopped = (answer: "PlaybackStopped" | "PlaybackAlreadyEnded") => {
  on(StopPlaybackDocument).respond(() => ({ stopPlayback: { outcome: { __typename: answer } } }));
  mocked(api.stopPreview).mockResolvedValue(null);
};

const 名指しした数 = () => on(StopPlaybackDocument).sent();

export const 鳴らしたものを名指しで止める: Story = {
  render: () => <Holder />,
  beforeEach: () => {
    on(PlayTakeDocument).respond(() => started("p1"));
    stopped("PlaybackStopped");
  },
  play: async ({ canvasElement }) => {
    await press(canvasElement, "鳴らす");
    await press(canvasElement, "止める");
    await waitFor(() => expect(名指しした数()).toEqual([{ playback: "p1" }]));
    await expect(api.stopPreview).not.toHaveBeenCalled();
  },
};

export const 歌わせた曲も名指しで止める: Story = {
  render: () => <Holder />,
  beforeEach: () => {
    on(PlayTakeDocument).respond(() => started("p1"));
    on(SingSongDocument).respond(() => ({
      singSong: {
        outcome: {
          __typename: "SongPlaybackStarted",
          playback: "s1p" as PlaybackId,
          durationMs: 1000,
          pitchRegionSwitches: [],
        },
      },
    }));
    stopped("PlaybackStopped");
  },
  play: async ({ canvasElement }) => {
    await press(canvasElement, "鳴らす");
    await press(canvasElement, "歌わせる");
    await press(canvasElement, "止める");
    await waitFor(() => expect(名指しした数()).toEqual([{ playback: "s1p" }]));
    await expect(api.stopPreview).not.toHaveBeenCalled();
  },
};

/** 収録の始めに Rust が鳴らす基準音は、名指ししたものと差し替わる。 */
export const 名指ししたものが鳴っていなければ丸ごと止める: Story = {
  render: () => <Holder />,
  beforeEach: () => {
    on(PlayTakeDocument).respond(() => started("p1"));
    stopped("PlaybackAlreadyEnded");
  },
  play: async ({ canvasElement }) => {
    await press(canvasElement, "鳴らす");
    await press(canvasElement, "止める");
    await waitFor(() => expect(api.stopPreview).toHaveBeenCalledTimes(1));
  },
};

/** 断られた操作は前の音を止めない。 止めるときに名指すのは、まだ鳴っている前のもの。 */
export const 次が断られても前に鳴らしたものを止める: Story = {
  render: () => <Holder />,
  beforeEach: () => {
    let plays = 0;
    on(PlayTakeDocument).respond(() => {
      plays += 1;
      return plays === 1
        ? started("p1")
        : {
            playTake: { outcome: { __typename: "ReferenceNotFound", message: "そのテイクが無い" } },
          };
    });
    stopped("PlaybackStopped");
  },
  play: async ({ canvasElement }) => {
    await press(canvasElement, "鳴らす");
    await press(canvasElement, "鳴らす");
    await press(canvasElement, "止める");
    await waitFor(() => expect(名指しした数()).toEqual([{ playback: "p1" }]));
    await expect(api.stopPreview).not.toHaveBeenCalled();
  },
};

let 鳴り出す = () => {};

/** 最初の operation の答えを、`鳴り出す` まで返さない。 */
const 最初の答えを待たせる = () => {
  const answer = send.getMockImplementation();
  if (answer === undefined) throw new Error("operation の答えを決めていない");
  const gate = new Promise<void>((resolve) => {
    鳴り出す = resolve;
  });
  let first = true;
  send.mockImplementation(async (request) => {
    if (first) {
      first = false;
      await gate;
    }
    return answer(request);
  });
};

export const 鳴り出す前に押した止めるは鳴り出してから効く: Story = {
  render: () => <Holder />,
  beforeEach: () => {
    stopped("PlaybackStopped");
    on(PlayTakeDocument).respond(() => started("p1"));
    最初の答えを待たせる();
  },
  play: async ({ canvasElement }) => {
    await press(canvasElement, "鳴らす");
    await press(canvasElement, "止める");
    await expect(名指しした数()).toEqual([]);
    鳴り出す();
    await waitFor(() => expect(名指しした数()).toEqual([{ playback: "p1" }]));
    await expect(api.stopPreview).not.toHaveBeenCalled();
  },
};

export const 止めるを押したあとに鳴らしたものは止めない: Story = {
  render: () => <Holder />,
  beforeEach: () => {
    stopped("PlaybackAlreadyEnded");
    // 先に押したほうは `鳴り出す` まで答えないので、あとに押したほうが p1 になる。
    let n = 0;
    on(PlayTakeDocument).respond(() => started(`p${++n}`));
    最初の答えを待たせる();
  },
  play: async ({ canvasElement }) => {
    await press(canvasElement, "鳴らす");
    await press(canvasElement, "止める");
    await press(canvasElement, "鳴らす");
    鳴り出す();
    await waitFor(() => expect(名指しした数()).toEqual([{ playback: "p2" }]));
    await expect(api.stopPreview).not.toHaveBeenCalled();
  },
};

export const 読めないテイクは理由を言う: Story = {
  render: () => <Holder />,
  beforeEach: () => {
    on(PlayTakeDocument).fail({
      message: "保存された内容が壊れていて、読めません。",
      extensions: { code: "wav.malformed", class: "corrupt" },
    });
  },
  play: async ({ canvasElement }) => {
    await press(canvasElement, "鳴らす");
    await waitFor(() =>
      expect(within(canvasElement).getByRole("log")).toHaveTextContent(
        "保存された内容が壊れていて、読めません。",
      ),
    );
  },
};
