/*
 * いま鳴らしている再生を画面で持つ場所。 鳴らすのも止めるのもここを通す。
 *
 * 出力は1つ（`DEC-7E2BE7`）なので、持つのも1つ。 どの画面から止めても、最後に鳴らしたものが
 * 止まる。 画面ごとに持つと、別の画面で鳴らしたものを止められない。
 *
 * `stopPlayback` は名指しした再生しか止めない。 画面が名前を持たないもの（旧コマンドで歌わせた
 * 曲、Rust が自分で鳴らす基準音）は、旧 `stop_preview` で丸ごと止める。
 */
import type { QueryClient } from "@tanstack/react-query";

import { graphql } from "~/gql";
import { execute, GraphqlFailure } from "~/lib/graphql/client";
import type { PlaybackId, ProjectLease, TakeId } from "~/lib/graphql/scalars";
import { dropInput, openedInput } from "~/lib/input-lease";
import { api } from "~/lib/ipc";

const PlayTake = graphql(`
  mutation PlayTake($lease: ProjectLease!, $take: TakeId!) {
    playTake(input: { lease: $lease, take: $take }) {
      outcome {
        __typename
        ... on PlaybackStarted {
          playback
        }
        ... on Problem {
          message
        }
      }
    }
  }
`);

const AuditionTake = graphql(`
  mutation AuditionTake($lease: ProjectLease!, $take: TakeId!, $tone: Int!, $lengthMs: Float!) {
    auditionTake(input: { lease: $lease, take: $take, tone: $tone, lengthMs: $lengthMs }) {
      outcome {
        __typename
        ... on PlaybackStarted {
          playback
        }
        ... on Problem {
          message
        }
      }
    }
  }
`);

const PlayGuidePitch = graphql(`
  mutation PlayGuidePitch($input: InputLeaseId!, $tone: Int!) {
    playGuidePitch(input: { input: $input, tone: $tone }) {
      outcome {
        __typename
        ... on PlaybackStarted {
          playback
        }
        ... on Problem {
          message
        }
      }
    }
  }
`);

const StopPlayback = graphql(`
  mutation StopPlayback($playback: PlaybackId!) {
    stopPlayback(input: { playback: $playback }) {
      outcome {
        __typename
      }
    }
  }
`);

/*
 * `playTake` と `auditionTake` の union には台帳とファイルの失敗が無く、`errors[]` に出る。
 * 録れた音を読めないときは、旧コマンドと同じ文にする。
 */
const UNREADABLE: Partial<Record<string, string>> = {
  "wav.io_failed": "WAV の読み書きが失敗した",
  "wav.malformed": "WAV として読めない",
};

const readable = async <T>(sent: Promise<T>) => {
  try {
    return await sent;
  } catch (e) {
    const message = e instanceof GraphqlFailure ? UNREADABLE[e.code] : undefined;
    throw message === undefined ? e : new Error(message);
  }
};

/** 最後に鳴らしたもの。 */
type Held = PlaybackId | "unknown";

const held = new WeakMap<QueryClient, Promise<Held>>();

/* 呼んだ時点で持ち替える。 鳴り出す前に押された「止める」が、鳴り出すのを待てる。 */
const hold = (client: QueryClient, play: Promise<PlaybackId>) => {
  held.set(
    client,
    play.catch(() => "unknown" as const),
  );
  return play;
};

const opened = (lease: ProjectLease | null): ProjectLease => {
  if (lease === null) throw new Error("音源が開かれていません");
  return lease;
};

/* 旧いコマンドから来る番号と、GraphQL の `TakeId`（同じ番号を字にしたもの）の両方を受ける。 */
type Take = number | TakeId;

const startTake = async (lease: ProjectLease | null, take: Take) => {
  const { playTake: payload } = await readable(
    execute(PlayTake, { lease: opened(lease), take: String(take) as TakeId }),
  );
  if (payload.outcome.__typename !== "PlaybackStarted") throw new Error(payload.outcome.message);
  return payload.outcome.playback;
};

/** 録れたものをそのまま鳴らす（`REQ-H6C037`）。 鳴らせなかった理由は投げる。 */
export const playTake = (client: QueryClient, lease: ProjectLease | null, take: Take) =>
  hold(client, startTake(lease, take));

const startAudition = async (
  lease: ProjectLease | null,
  { take, tone, lengthMs }: { take: Take; tone: number; lengthMs: number },
) => {
  const { auditionTake: payload } = await readable(
    execute(AuditionTake, {
      lease: opened(lease),
      take: String(take) as TakeId,
      tone,
      lengthMs,
    }),
  );
  if (payload.outcome.__typename !== "PlaybackStarted") throw new Error(payload.outcome.message);
  return payload.outcome.playback;
};

/** テイクを指定した音高で鳴らす。 鳴らせなかった理由は投げる。 */
export const auditionTake = (
  client: QueryClient,
  lease: ProjectLease | null,
  audition: { take: Take; tone: number; lengthMs: number },
) => hold(client, startAudition(lease, audition));

const startGuidePitch = async (client: QueryClient, project: ProjectLease, tone: number) => {
  const input = await openedInput(client, project);
  const { playGuidePitch: payload } = await execute(PlayGuidePitch, { input, tone });
  if (payload.outcome.__typename === "InputLeaseEnded") void dropInput(client, project, input);
  if (payload.outcome.__typename !== "PlaybackStarted") throw new Error(payload.outcome.message);
  return payload.outcome.playback;
};

/** 音の高さを鳴らす（`REQ-XED0WY`）。 鳴らせなかった理由は投げる。 */
export const playGuidePitch = (client: QueryClient, project: ProjectLease, tone: number) =>
  hold(client, startGuidePitch(client, project, tone));

/**
 * 曲を歌わせる呼び出しを渡す。 id が返らないので、次の「止める」は丸ごと止める。
 * 歌い出すのは待たない。 旧 `stop_preview` は Rust のロックで順に並ぶ。
 */
export const singing = <T>(client: QueryClient, sung: Promise<T>) => {
  held.set(client, Promise.resolve("unknown"));
  return sung;
};

/** 鳴っている音を止める。 鳴り終わっていても失敗にしない。 */
export const stopPlayback = async (client: QueryClient) => {
  const target = held.get(client);
  const playback = await (target ?? "unknown");
  if (playback !== "unknown") {
    const { stopPlayback: payload } = await execute(StopPlayback, { playback });
    if (payload.outcome.__typename === "PlaybackStopped") return;
  }
  // 待つあいだに鳴らしたものは、止めない。
  if (held.get(client) !== target) return;
  await api.stopPreview();
};
