import { queryOptions, useMutation, useQueryClient, useSuspenseQuery } from "@tanstack/react-query";

import { Card } from "~/components/card";
import { SongRange } from "~/components/song-range";
import { graphql } from "~/gql";
import { execute, newOperationId } from "~/lib/graphql/client";
import type { OperationId, ProjectLease, SongId } from "~/lib/graphql/scalars";
import { ledgerKey } from "~/lib/queries";

const SongNotesDocument = graphql(`
  query SongNotes($lease: ProjectLease!, $song: SongId!, $window: WindowInput!) {
    project(lease: $lease) {
      __typename
      ... on Project {
        repertoire {
          song(id: $song) {
            notes(window: $window) {
              total
              items {
                id
                lyric
                tone {
                  name
                }
              }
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

/** 一度に読む数。 契約の窓の上限（`ContractLimits.maxWindow`）。 */
const PAGE = 1000;

/** 曲のノート列を、窓に分けて全部読む（`REQ-HY9FJS`）。 */
const songNotesQuery = (lease: ProjectLease, song: string) =>
  queryOptions({
    queryKey: [...ledgerKey, "song-notes", lease, song],
    queryFn: async () => {
      const page = async (offset: number) => {
        const { project } = await execute(SongNotesDocument, {
          lease,
          song: song as SongId,
          window: { offset, limit: PAGE },
        });
        if (project.__typename !== "Project") throw new Error(project.message);
        const found = project.repertoire.song;
        if (found === null) throw new Error("その曲はバンクに無い");
        return found.notes;
      };
      const first = await page(0);
      const notes = [...first.items];
      while (notes.length < first.total) {
        const { items } = await page(notes.length);
        if (items.length === 0) break;
        notes.push(...items);
      }
      return notes;
    },
  });

const RepackRecordingListDocument = graphql(`
  mutation RepackRecordingList(
    $lease: ProjectLease!
    $operationId: OperationId!
    $selections: [SongSelectionInput!]!
  ) {
    repackRecordingList(
      input: { lease: $lease, operationId: $operationId, selections: $selections }
    ) {
      outcome {
        __typename
        ... on RecordingListRepacked {
          addedRows
        }
        ... on Problem {
          message
        }
      }
    }
  }
`);

type SongTargetProps = {
  /** いま開いている音源の貸与。 ノートを読み、行を足す。 */
  lease: ProjectLease;
  songId: string;
  title: string;
};

/**
 * 歌いたいところを目標にする（`REQ-HY9FJS`, `REQ-3C7JZY`）。
 *
 * 選んだ拍を歌えるようにする行を、その場で組み直して台帳へ足す
 * （`DEC-1PBZ93`）。既にある行は消さない——録ったものが消える。
 */
export const SongTarget = ({ lease, songId, title }: SongTargetProps) => {
  const queryClient = useQueryClient();
  const { data: notes } = useSuspenseQuery(songNotesQuery(lease, songId));

  const repack = useMutation({
    mutationFn: async ({
      operationId,
      ranges,
    }: {
      operationId: OperationId;
      ranges: { from: number; to: number }[];
    }) => {
      // 画面は添字の `[from, to)` で選ぶ。 契約は両端を含むノートの識別子。
      const spans = ranges.flatMap(({ from, to }) => {
        const first = notes[from];
        const last = notes[to - 1];
        return first === undefined || last === undefined
          ? []
          : [{ first: first.id, last: last.id }];
      });
      const { repackRecordingList } = await execute(RepackRecordingListDocument, {
        lease,
        operationId,
        selections: [{ song: songId as SongId, spans }],
      });
      const { outcome } = repackRecordingList;
      if (outcome.__typename !== "RecordingListRepacked") throw new Error(outcome.message);
      return outcome.addedRows;
    },
    onSettled: () => queryClient.invalidateQueries({ queryKey: ledgerKey }),
  });

  return (
    <Card title={`${title} のどこを歌うか`}>
      {/*
        曲が変わったら選び直しから始める。 **鍵を付けていなかった。**
        React は同じ位置の部品を使い回すので、選んだ添字が次の曲へ持ち越され、
        押すと別の曲の無関係なところを目標にしていた。

        effect で消さない（`react-conventions`）。 鍵を変えれば、
        持ち越しうる状態そのものが無くなる。
      */}
      <SongRange
        key={songId}
        notes={notes.map((n) => ({ lyric: n.lyric, tone: n.tone.name }))}
        building={repack.isPending}
        onRepack={(ranges) => repack.mutate({ operationId: newOperationId(), ranges })}
      />
      {repack.data !== undefined && (
        <p role="status" className="text-xs text-slate-11">
          <span className="font-mono tabular-nums">{repack.data}</span> 行を足しました。
        </p>
      )}
    </Card>
  );
};
