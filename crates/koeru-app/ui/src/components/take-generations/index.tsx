import { Button } from "~/components/button";
import { Card } from "~/components/card";
import { type FragmentType, getFragmentData, graphql } from "~/gql";
import type { TakeValidity } from "~/gql/graphql";
import type { TakeId } from "~/lib/graphql/scalars";

export const TakeGenerationsFragment = graphql(`
  fragment TakeGenerations_Take on Take {
    id
    generation
    recordedAt
    durationMs
    validity
  }
`);

type TakeGenerationsProps = {
  takes: readonly FragmentType<typeof TakeGenerationsFragment>[];
  /** いま採用しているテイク。 */
  adoptedId: TakeId | null;
  /** いま見ているテイク。 */
  shownId: TakeId | null;
  onShow: (takeId: TakeId) => void;
  onAdopt: (takeId: TakeId) => void;
  onRetake: () => void;
  busy: boolean;
};

/**
 * RFC 3339 を「9月21日 18:24」にする。
 *
 * 年を出さない。 テイクの並びは同じ行のものなので、年が違うことはまず無い。
 * 読めない文字列はそのまま返す——握りつぶすと、何が来ているか分からなくなる。
 */
const when = (rfc3339: string) => {
  const t = new Date(rfc3339);
  if (Number.isNaN(t.getTime())) return rfc3339;
  return `${t.getMonth() + 1}月${t.getDate()}日 ${String(t.getHours()).padStart(2, "0")}:${String(
    t.getMinutes(),
  ).padStart(2, "0")}`;
};

/** 採用できない回の理由。 「使えません」の前に読ませる。 */
const UNUSABLE: Record<TakeValidity, string | null> = {
  VALID: null,
  INVALIDATED_BY_DROPOUT: "音がとぎれているので",
  INTERRUPTED: "途中でやめたので",
};

/**
 * 録った回（`REQ-TZ67WK`、`REQ-XZ0PTZ`）。
 *
 * 録り直しは上書きではなく世代。 過去のものは非採用として残り、
 * いつでも採用を戻せる。
 *
 * **切り替えても被覆は変わらない**（`REQ-XZ0PTZ`）。変わるのは原音設定の値だけ。
 * だから壊れない操作で、恐れずいじれる——ここが「声の表情を選ぶ」ところになる
 * （`DEC-ZKQGJ0`）。
 *
 * 見ることと採ることを分ける。 押して見るだけなら何も変わらない。
 * 採るのは別の的にする——聴き比べているつもりで採用が動くと、
 * 「壊れない操作」でなくなる。
 *
 * **録った日時を出す**（`DEC-7RA3B1`）。 事実だけを置く——「何日空いたから
 * 声が揃っていない」のような示唆は出さない。KOERU は声質に関与しない。
 * どう読むかは本人が決める。
 */

export const TakeGenerations = ({
  takes,
  adoptedId,
  shownId,
  onShow,
  onAdopt,
  onRetake,
  busy,
}: TakeGenerationsProps) => (
  <Card title="録った回">
    <ul className="flex flex-col gap-2">
      {getFragmentData(TakeGenerationsFragment, takes).map((t) => {
        const adopted = t.id === adoptedId;
        const unusable = UNUSABLE[t.validity];
        const seconds = (t.durationMs / 1000).toFixed(2);
        const at = when(t.recordedAt);
        return (
          <li key={t.id} className="flex items-center gap-2">
            <button
              type="button"
              aria-pressed={t.id === shownId}
              onClick={() => onShow(t.id)}
              className={`flex min-w-0 flex-1 items-center gap-3 rounded-lg border p-3 text-left hover:bg-slate-4 ${
                t.id === shownId ? "border-slate-7 bg-slate-4" : "border-transparent bg-slate-3"
              }`}
            >
              <span className="flex min-w-0 flex-col">
                <span className="font-mono text-sm text-slate-12 tabular-nums">
                  {t.generation} 回目
                </span>
                <span className="font-mono text-xs text-slate-11 tabular-nums">
                  {at} <span aria-hidden="true">·</span> {seconds} 秒
                </span>
              </span>
              {/*
                名前は中身から作る。 `aria-label` で包むと、見えている字と読まれる名前が
                食い違う（WCAG 2.5.3）。読ませたい語は `sr-only` で足す。
              */}
              {adopted && (
                <>
                  <span className="sr-only">これを使っています</span>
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
                    className="ml-auto text-slate-12"
                  >
                    <path d="M3 8.5 6.5 12 13 4.5" />
                  </svg>
                </>
              )}
              {unusable !== null && (
                <span className="ml-auto text-xs text-red-11">
                  <span className="sr-only">{unusable}</span>使えません
                </span>
              )}
            </button>

            {!adopted && unusable === null && (
              <Button variant="secondary" size="sm" onClick={() => onAdopt(t.id)} disabled={busy}>
                これを使う
              </Button>
            )}
          </li>
        );
      })}
    </ul>

    <hr className="h-px border-0 bg-slate-6" />

    <Button variant="secondary" size="sm" onClick={onRetake} disabled={busy}>
      もう一度録る
    </Button>
    <p className="text-xs text-slate-11">
      録り直しても、前のものは残ります。この行から取れる音は変わりません。
    </p>
  </Card>
);
