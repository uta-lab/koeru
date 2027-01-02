import { useSuspenseQuery } from "@tanstack/react-query";

import { Button } from "~/components/button";
import { Card } from "~/components/card";
import { type FragmentType, getFragmentData, graphql } from "~/gql";
import type { ProjectLease } from "~/lib/graphql/scalars";
import { songPlanQuery } from "~/lib/songs";

/** この部品が読む欄。 使う側はこれを operation に並べ、中身には触らない（`DEC-582HQC`）。 */
const SongDetailFragment = graphql(`
  fragment SongDetail_Song on Song {
    id
    title
  }
`);

type SongDetailProps = {
  /** いま開いている音源の貸与。 録る行を引く。 */
  lease: ProjectLease;
  song: FragmentType<typeof SongDetailFragment>;
  /** その行から録りはじめる。曲から収録へ直接入る（`REQ-WP18MC`）。 */
  onRecordFrom: (rowId: string) => void;
};

/**
 * 選んだ曲の、あと録る行（`REQ-3C7JZY`、`REQ-WP18MC`）。
 *
 * 行はフルリストの部分集合。 詰め直さないので、ここで録った分は
 * そのままフル方式の被覆になる。
 *
 * **曲から、その行の収録へ直接入る**（`DEC-M2SG2E` の横移動）。
 * コレクションを経由せず、別のオブジェクトの詳細へ入る経路。
 */
export const SongDetail = ({ lease, song: ref, onRecordFrom }: SongDetailProps) => {
  const song = getFragmentData(SongDetailFragment, ref);
  const { data: plan } = useSuspenseQuery(songPlanQuery(lease, song.id));
  /*
   * 同じ読みの行は1つにまとめる。 行は枠ごとに別の行なので、収録音高を足した音源では
   * 同じ読みが枠の数だけ届く。 本人が読むのは読み1つぶん。
   */
  const rows = [...new Map(plan.rows.map((r) => [r.prompt, r])).values()];
  const first = plan.rows[0];

  return (
    <Card title={song.title}>
      {plan.rows.length === 0 ? (
        <p className="text-sm text-slate-12">この曲に要る音は、すべて録れています。</p>
      ) : (
        <>
          {/*
            単位を1つの節に混ぜない。 録るのは行、そこから取れるのが音。

            「あと」ではなく「この」。 すぐ下に行が並んでいるので、
            一覧の側と同じ文にすると、同じ面に同じ文が2回出る。
          */}
          <p className="text-sm text-slate-12">
            この <span className="font-mono tabular-nums">{rows.length}</span> 行（
            <span className="font-mono tabular-nums">{plan.covers}</span> 音）を録ると歌えます。
          </p>
          <p className="text-xs text-slate-11">
            読むのに{" "}
            <span className="font-mono tabular-nums">
              約 {Math.max(1, Math.round(plan.estimatedSeconds / 60))}
            </span>{" "}
            分。
          </p>

          <ul className="flex flex-col gap-2">
            {rows.map((r) => (
              <li
                key={r.id}
                className="flex h-9 items-center justify-between gap-3 rounded-lg bg-slate-3 px-3"
              >
                <span className="select-text text-sm text-slate-12">{r.prompt}</span>
                {/* `unitCount` は同じ仮名を1つに数えるので、連続音の行では読む音の数より少ない。 */}
                <span className="font-mono text-xs text-slate-11 tabular-nums">
                  {r.moraCount} 音
                </span>
              </li>
            ))}
          </ul>

          {plan.unreachable > 0 && (
            <p className="text-sm text-slate-11">
              このうち <span className="font-mono tabular-nums">{plan.unreachable}</span>{" "}
              音は、いまの作り方の録音リストに入っていません。近い音で置き換えて歌います。
            </p>
          )}

          {/*
            どの行から始まるかを名指す。 「この行から録る」では、上の一覧の
            どれを指しているのか分からなかった——印の付いた行が無い。
          */}
          {first !== undefined && (
            <Button variant="primary" onClick={() => onRecordFrom(first.id)}>
              「{first.prompt}」から録る
            </Button>
          )}
        </>
      )}
    </Card>
  );
};
