/*
 * 曲の読みと指示のうち、複数の画面が使うもの。 収録・声・音源の3画面が引く。
 */
import { type QueryClient, queryOptions } from "@tanstack/react-query";

import { graphql } from "~/gql";
import { execute } from "~/lib/graphql/client";
import type { ProjectLease, SongId } from "~/lib/graphql/scalars";
import { hold } from "~/lib/playback";
import { ledgerKey } from "~/lib/queries";

const SongPlanDocument = graphql(`
  query SongPlan($lease: ProjectLease!, $song: SongId!) {
    project(lease: $lease) {
      __typename
      ... on Project {
        repertoire {
          song(id: $song) {
            plan {
              rows {
                id
                prompt
                moraCount
              }
              covers
              unreachable
              estimatedSeconds
            }
          }
        }
      }
      ... on Problem {
        message
      }
    }
  }
`);

/**
 * その曲を歌うために、あと録る行（`REQ-WP18MC`）。
 *
 * 曲ごとに引く。 収録済み単位が増えるたびに変わるので、台帳の鍵の下に置く。
 * 行は枠ごとに別の行なので、同じ読みが枠の数だけ並ぶことがある。
 */
export const songPlanQuery = (lease: ProjectLease, song: string) =>
  queryOptions({
    queryKey: [...ledgerKey, "song-plan", lease, song],
    queryFn: async () => {
      const { project } = await execute(SongPlanDocument, { lease, song: song as SongId });
      if (project.__typename !== "Project") throw new Error(project.message);
      const found = project.repertoire.song;
      if (found === null) throw new Error("その曲はバンクに無い");
      return found.plan;
    },
  });

const SingSongDocument = graphql(`
  mutation SingSong($lease: ProjectLease!, $song: SongId!) {
    singSong(input: { lease: $lease, song: $song }) {
      outcome {
        __typename
        ... on SongPlaybackStarted {
          playback
          durationMs
          pitchRegionSwitches {
            note
          }
        }
        ... on Problem {
          message
        }
      }
    }
  }
`);

const startSong = async (lease: ProjectLease | null, song: string) => {
  if (lease === null) throw new Error("音源が開かれていません");
  const { singSong: payload } = await execute(SingSongDocument, { lease, song: song as SongId });
  const { outcome } = payload;
  if (outcome.__typename !== "SongPlaybackStarted") throw new Error(outcome.message);
  return outcome;
};

/**
 * 曲を歌わせる（`REQ-0QA00K`）。 先頭のフレーズができた時点で鳴りはじめる。
 * 鳴らせなかった理由は投げる。
 */
export const singSong = (client: QueryClient, lease: ProjectLease | null, song: string) =>
  hold(client, startSong(lease, song));
