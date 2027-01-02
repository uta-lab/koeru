import { useSuspenseQueries } from "@tanstack/react-query";
import { useState } from "react";

import { Button } from "~/components/button";
import { Card } from "~/components/card";
import { graphql } from "~/gql";
import { graphqlQuery } from "~/lib/graphql/client";
import type { ProjectLease, RowId } from "~/lib/graphql/scalars";
import { outdatedRowsQuery } from "~/lib/review";

const BundledModelNoticeDocument = graphql(`
  query BundledModelNotice {
    application {
      bundledModelNotice
    }
  }
`);

/**
 * 同梱しているモデルのライセンス表記（`REQ-PK0Y62`）。
 *
 * 台帳ではない。 実行ファイルに焼き込んだ台帳から作るので、起動中は変わらない。
 */
const modelNoticeQuery = () => ({
  ...graphqlQuery(BundledModelNoticeDocument, {}),
  staleTime: Number.POSITIVE_INFINITY,
});

type AlignCardProps = {
  lease: ProjectLease;
  /** その行の録った回へ入る。 */
  onOpenRow: (rowId: RowId) => void;
  /** 行 ID から読み上げ文字列を引く。行 ID は画面に出さない（`DEC-P21MMF`）。 */
  textOf: (rowId: RowId) => string;
};

/**
 * 自動で決めた切り出しの出どころ（`REQ-75FAYQ`, `REQ-PK0Y62`）。
 *
 * **モデルが変わっても作り直さない。** アプリを更新したら、昨日確認し終えた
 * 切り出しが全部作り直されている、は事故（`REQ-75FAYQ`）。ここが出すのは
 * 「前の版で作られたものがある」という事実だけで、録り直すかは本人が決める。
 *
 * 帰属表示をアプリの中に置く（`REQ-PK0Y62`）。 同梱しているモデルは CC BY 系で、
 * 帰属表示・ライセンス・変更の明示が義務（`DEC-5G2CEN`）。台帳に留めると
 * 義務を果たしたことにならない。
 *
 * 既定では畳んでおく。 収録している最中に読ませるものではない。
 */
export const AlignCard = ({ lease, onOpenRow, textOf }: AlignCardProps) => {
  const [{ data: outdated }, { data: notice }] = useSuspenseQueries({
    queries: [outdatedRowsQuery(lease), modelNoticeQuery()],
  });
  const [open, setOpen] = useState(false);

  return (
    <Card title="切り出しの出どころ">
      {outdated.length === 0 ? (
        <p className="text-sm text-slate-12">切り出しは、いま入っているモデルで作られています。</p>
      ) : (
        <>
          <p className="text-sm text-slate-12">
            {outdated.length} 行の切り出しは、前の版のモデルで作られています。
            そのままでも使えます。
          </p>
          <ul className="flex flex-col gap-2">
            {outdated.map((rowId) => (
              <li key={rowId} className="flex items-center justify-between gap-3">
                <span className="select-text text-sm text-slate-12">{textOf(rowId)}</span>
                <Button
                  variant="secondary"
                  size="sm"
                  onClick={() => onOpenRow(rowId)}
                  aria-label={`${textOf(rowId)} の録った回を見る`}
                >
                  見る
                </Button>
              </li>
            ))}
          </ul>
        </>
      )}

      <div className="flex flex-col items-start gap-3">
        <Button variant="ghost" size="sm" aria-expanded={open} onClick={() => setOpen(!open)}>
          同梱しているモデル
        </Button>
        {open && (
          /*
            中で改めてスクロールさせない。 押せるものを持たない領域を
            スクロールさせると、キーボードだけでは下まで読めなくなる
            （`REQ-15PZAJ`）。面ごと伸ばして、外側のスクロールに任せる。
          */
          <pre className="w-full select-text whitespace-pre-wrap font-mono text-xs text-slate-11">
            {notice.application.bundledModelNotice}
          </pre>
        )}
      </div>
    </Card>
  );
};
