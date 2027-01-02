import { useQuery } from "@tanstack/react-query";

import { Button } from "~/components/button";
import { Card } from "~/components/card";
import { TakeWaveform } from "~/components/take-waveform";
import type { ProjectLease } from "~/lib/graphql/scalars";
import { type FinishedTake, isInvalidated } from "~/lib/recording";
import { cutsQuery } from "~/lib/review";

type LastTakeProps = {
  lease: ProjectLease;
  take: FinishedTake;
  /** その行の読み上げ文字列。行 ID は出さない（`REQ-VCSD03`）。 */
  rowText: string;
  /** この行から取れた音の数。 */
  units: number;
  /** 収録中は録り直しを出さない。 */
  busy: boolean;
  onListen: () => void;
  onRetake: () => void;
  onOpen: () => void;
};

/**
 * いま録れたもの。
 *
 * 測った値をそのまま出す（`REQ-XBTGR5`、`DEC-9RGPBB`）。
 * 「小さすぎます」「歪んでいます」「うまくなりました」を書かない。
 *
 * 単位を省かない（`docs/reports/ux/direction.md`）。 数字だけを置かない。
 *
 * 取りこぼしは事実として出す（`REQ-H70YXC`）。 勧めるのではなく、
 * もう一度同じ行が出てくることを書く。 途中でやめた回（`REQ-9CQ937`）は本人が選んだ
 * ことなので、失敗の色にしない。
 *
 * 波形は録った回の面と同じものを描く。 サムネイル（512 バケットのピーク）で
 * 済ませない——**録れた直後にいちばん見たいのは、声が入っているかと、
 * 自動で決めた切り出しがどこに来たか**で、粗い包絡ではどちらも読めない。
 */
export const LastTake = ({
  lease,
  take,
  rowText,
  units,
  busy,
  onListen,
  onRetake,
  onOpen,
}: LastTakeProps) => {
  /*
   * 自動で決めた切り出し（`REQ-N1HMCP`）。
   *
   * `useSuspenseQuery` にしない。 波形に重ねる目盛りで、取れなくても
   * 波形は読める。中断させると、これを待つあいだ波形が消える。
   */
  const { data: { cuts } = { cuts: [] } } = useQuery(cutsQuery(lease, take.id));

  const { peakDbfs, leadingMarginMs, trailingMarginMs, discontinuities } = take.capture;
  const peak = peakDbfs == null ? 0 : 10 ** (peakDbfs / 20);

  return (
    <Card title={busy ? "ひとつ前に録れたもの" : "いま録れたもの"}>
      <p className="select-text text-sm text-slate-12">{rowText}</p>

      <TakeWaveform
        // テイクが変わったら作り直す。描画の途中経過を持ち越さない。
        key={take.id}
        lease={lease}
        takeId={take.id}
        durationMs={take.durationMs}
        peak={peak}
        cuts={cuts}
        selected={null}
        height="sm"
      />

      <dl className="grid grid-cols-[auto_1fr] gap-x-3 gap-y-2 font-mono text-xs text-slate-11 tabular-nums">
        <dt>長さ</dt>
        <dd className="m-0 select-text text-slate-12">{(take.durationMs / 1000).toFixed(2)} 秒</dd>
        <dt>いちばん大きいところ</dt>
        <dd className="m-0 select-text text-slate-12">{Math.round(peak * 100)}%</dd>
        <dt>この行から取れた音</dt>
        <dd className="m-0 select-text text-slate-12">{units} 音</dd>
        <dt>前の余白</dt>
        <dd className="m-0 select-text text-slate-12">{(leadingMarginMs / 1000).toFixed(2)} 秒</dd>
        <dt>後の余白</dt>
        <dd className="m-0 select-text text-slate-12">{(trailingMarginMs / 1000).toFixed(2)} 秒</dd>
      </dl>

      {take.validity === "INTERRUPTED" && (
        <p className="text-sm text-2">
          途中でやめた回です。使わずに残してあり、同じ行がもう一度出てきます。
          {discontinuities > 0 && `音も ${discontinuities} 回とぎれました。`}
        </p>
      )}

      {take.validity === "INVALIDATED_BY_DROPOUT" && (
        <p role="alert" className="text-sm text-red-11">
          音が {discontinuities} 回とぎれました。この回は使わず、同じ行がもう一度出てきます。
        </p>
      )}

      {take.voiced === false && !isInvalidated(take) && (
        <p className="text-sm text-slate-11">
          声を見つけられませんでした。もう一度録ると、この行から音が取れます。
        </p>
      )}

      <div className="flex flex-wrap gap-2">
        <Button variant="secondary" size="sm" onClick={onListen} disabled={busy}>
          聴く
        </Button>
        <Button variant="secondary" size="sm" onClick={onRetake} disabled={busy}>
          録り直す
        </Button>
        <Button variant="ghost" size="sm" onClick={onOpen}>
          くわしく
        </Button>
      </div>
    </Card>
  );
};
