import { useState } from "react";

import { Chip } from "~/components/chip";
import { type FragmentType, getFragmentData, graphql } from "~/gql";
import type { ItemList_RecordingRowFragment } from "~/gql/graphql";
import type { RowId } from "~/lib/graphql/scalars";

// 回数だけを別名で数える。 画面の文書は同じ `takes` を別の窓で読むので、名前が同じだと1つにできない。
export const ItemListFragment = graphql(`
  fragment ItemList_RecordingRow on RecordingRow {
    id
    prompt
    unitCount
    taken: takes(window: { offset: 0, limit: 1 }) {
      total
    }
  }
`);

/** 絞り込みの軸（`DEC-M2SG2E`）。確認待ちは面ではなく、ここに畳む。 */
const FILTERS = [
  { id: "all", label: "すべて" },
  { id: "unrecorded", label: "まだ録っていない" },
  { id: "recorded", label: "録った" },
  { id: "pending", label: "確認待ち" },
] as const;

type Filter = (typeof FILTERS)[number]["id"];

type ItemListProps = {
  rows: readonly FragmentType<typeof ItemListFragment>[];
  /** 次に読む行。ここだけ印を付ける。 */
  nextRowId: RowId | null;
  /**
   * 確認待ちの行（`REQ-585TAP`）。
   *
   * 行ではなくエイリアスに付いた状態を畳んだもの（`REQ-3JFQPK`）。
   * 1行から複数の音が取れるので、1つでも確認待ちならその行は確認待ち。
   */
  pendingRowIds: readonly string[];
  /** 行を開く。テイクの面へ入る。 */
  onOpen: (rowId: RowId) => void;
};

const matches = (
  row: ItemList_RecordingRowFragment,
  filter: Filter,
  pending: ReadonlySet<string>,
) => {
  if (filter === "unrecorded") return row.taken.total === 0;
  if (filter === "recorded") return row.taken.total > 0;
  if (filter === "pending") return pending.has(row.id);
  return true;
};

/**
 * 録るものの一覧（`DEC-M2SG2E`）。
 *
 * 録る単位は行で、1音ではない（`REQ-QX54CN`）。 「か き く け こ」の1行から
 * CV のエイリアスが5つ出るので、行ごとに「そこから何音取れるか」を書く。
 * 被覆は音で数え、行の消化率では数えない（`REQ-TX88WX`）。
 *
 * 行 ID を出さない（`Q-GF7EWF`、`REQ-VCSD03`）。 読み上げにも入れない。
 * 行を指すのはテキストと並び順で、内部の識別子は経路の引数として持つだけ。
 *
 * まだ録っていない行を薄くしない（`docs/reports/ux/direction.md`）。
 * 欠けは不足ではなく「まだ」なので、灰色にも警告色にもしない。
 */
export const ItemList = ({ rows: masked, nextRowId, pendingRowIds, onOpen }: ItemListProps) => {
  const rows = getFragmentData(ItemListFragment, masked);
  const [filter, setFilter] = useState<Filter>("all");
  const pending = new Set(pendingRowIds);
  const shown = rows.filter((r) => matches(r, filter, pending));
  const recorded = rows.filter((r) => r.taken.total > 0).length;

  return (
    <>
      <div className="flex items-center justify-between gap-3">
        <p className="font-mono text-xs text-slate-11 tabular-nums">
          {recorded} / {rows.length} 行
        </p>
      </div>

      <div className="flex flex-wrap gap-2">
        {FILTERS.map((f) => (
          <Chip key={f.id} pressed={f.id === filter} onClick={() => setFilter(f.id)}>
            {f.label}
          </Chip>
        ))}
      </div>

      {shown.length === 0 ? (
        <p className="text-sm text-slate-11">この絞り込みに当たる行はありません。</p>
      ) : (
        <ul className="flex min-h-0 flex-1 flex-col gap-2 overflow-y-auto">
          {shown.map((row) => (
            <li key={row.id}>
              {/*
                名前は中身から作る。 `aria-label` で包むと、見えている「5 音」が
                名前から落ちる（WCAG 2.5.3）。読ませたい語は `sr-only` で足す。
              */}
              <button
                type="button"
                onClick={() => onOpen(row.id)}
                className={`flex w-full flex-col gap-2 rounded-lg border p-3 text-left hover:bg-slate-4 ${
                  row.id === nextRowId
                    ? "border-slate-12 bg-slate-4"
                    : "border-transparent bg-slate-3"
                }`}
              >
                <span className="select-text text-sm text-slate-12">{row.prompt}</span>
                <span className="flex items-center justify-between gap-3">
                  <span className="font-mono text-xs text-slate-11 tabular-nums">
                    {row.unitCount} 音
                  </span>
                  {/*
                    色を持たせない。 欠けを失敗として描かない
                    （`docs/reports/ux/direction.md`）ので、状態は語だけで言う。
                  */}
                  {pending.has(row.id) && <span className="text-xs text-slate-11">確認待ち</span>}
                  {row.taken.total === 0 && <span className="sr-only">まだ録っていません</span>}
                  {row.taken.total > 0 && (
                    <span className="flex items-center gap-2 font-mono text-xs text-slate-12 tabular-nums">
                      <svg
                        width="16"
                        height="16"
                        viewBox="0 0 16 16"
                        fill="none"
                        stroke="currentColor"
                        strokeWidth="1.6"
                        strokeLinecap="round"
                        strokeLinejoin="round"
                        aria-hidden="true"
                      >
                        <path d="M3 8.5 6.5 12 13 4.5" />
                      </svg>
                      {row.taken.total} 回<span className="sr-only">録りました</span>
                    </span>
                  )}
                </span>
              </button>
            </li>
          ))}
        </ul>
      )}
    </>
  );
};
