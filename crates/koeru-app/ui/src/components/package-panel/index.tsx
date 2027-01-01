import { DowngradeNotice } from "~/components/downgrade-notice";
import { useSuspenseQuery } from "@tanstack/react-query";

import { Button } from "~/components/button";
import { Card } from "~/components/card";
import { packageReadinessQuery, useOpenedLease } from "~/lib/distribution";
import type { RowTakesView } from "~/lib/ipc";
import { detailLabel, findingLabel, placeLabel } from "~/lib/labels";

type PackagePanelProps = {
  rows: readonly RowTakesView[];
  /** その行の録った回へ入る（`REQ-96JNRE` の横移動）。 */
  onOpenRow: (rowId: string) => void;
};

/**
 * 書き出す前に見ること（`REQ-PE3VX3`, `REQ-31YX7E`, `REQ-1CK36H`, `REQ-96JNRE`）。
 *
 * 1件でも止まるものが残っていれば書き出さない（`OBL-7SQXD3`）。
 * 割れているテイクだけは止めない——本人が承知のうえで配ることはある。
 *
 * どこを直せばよいかまで出す（`REQ-96JNRE`）。 ファイル名と行番号だけを
 * 出して終わらない。見つかった行へは、ここから1操作で入れる。
 *
 * 原音設定の確認は隣の `ReviewPanel` が持つ（`REQ-6H4HS6`）。 あちらは
 * 確認が済んだかを関門にしていて（`INV-4Q5G7H`）、ここが見る名前・割れ・
 * 符号化とは別の条件で止まる。
 *
 * 配ることを必須にしない（`REQ-CWYFK3`）。 「公開」「配布」「作者」「規約」を
 * 通常モードの必須ステップとして出さない。非公開のまま完成できる。
 */
export const PackagePanel = ({ rows, onOpenRow }: PackagePanelProps) => {
  const lease = useOpenedLease();
  const { data: readiness } = useSuspenseQuery(packageReadinessQuery(lease));
  const { materials } = readiness;

  const textOf = (rowId: string) => rows.find((r) => r.row_id === rowId)?.text ?? "この行";
  /*
   * 足りない対象は枠と音高ごとに並ぶので、呼び名で重ねを除く。 必要な音の表が無い方式が
   * 混じるときは、足りない数を言えない。
   */
  const missingAliases = readiness.requiredTableKnown
    ? [...new Set(readiness.missingTargets.map((t) => t.renderedAlias))].toSorted()
    : [];
  const missing = missingAliases.length;
  /*
   * 関門ごとに1件として数える。
   *
   * **出せない理由を必ず1つは出す。** 数えていない関門があると、
   * 「引っかかるものはありません」と出ているのに作れない状態になる。
   */
  const blockers = [
    missing > 0,
    !readiness.requiredTableKnown,
    !readiness.settingsReviewed,
    materials.nonNfcNames.length > 0,
  ].filter(Boolean).length;
  const stopping = readiness.findings.length + readiness.unencodable.length + blockers;
  const total = stopping + materials.clippedTakes.length;

  return (
    <Card title="書き出す前に見ること">
      <p className="font-mono text-xs text-slate-11 tabular-nums">{total} 件</p>

      {total === 0 ? (
        <p className="text-sm text-slate-12">いまのところ、引っかかるものはありません。</p>
      ) : (
        <ul className="flex flex-col gap-3">
          {/*
            部分的なパッケージを出さない（`REQ-D0H2D5`、`INV-GN3Q8A`）。
            件数だけを出す。 100 件並べても読まないし、どれを録るかは
            左の一覧が持っている。
          */}
          {missing > 0 && (
            <li className="flex gap-3">
              <Stop />
              <span className="flex min-w-0 flex-col gap-2">
                <span className="text-sm text-slate-12">
                  まだ録れていない音が <span className="font-mono tabular-nums">{missing}</span>{" "}
                  あります。全部録れるまで配り物は作れません。
                </span>
                {/*
                  全件並べる（`REQ-D0H2D5` の「不足エイリアスを全件列挙する」）。
                  数だけでは、何を録れば済むのかが分からない。高さは抑える
                  ——100 件を超えると、面がそれだけになる。
                */}
                <span className="max-h-40 select-text overflow-y-auto font-mono text-xs text-slate-11">
                  {missingAliases.join("、")}
                </span>
              </span>
            </li>
          )}

          {/* 必要な音の表を持っていない作り方（`REQ-MGBR8R`）。CVVC がこれ。 */}
          {!readiness.requiredTableKnown && (
            <li className="flex gap-3">
              <Stop />
              <span className="text-sm text-slate-12">
                この作り方に必要な音の一覧を、まだ持っていません。配り物は作れません。
              </span>
            </li>
          )}

          {/* 原音設定の確認が残っている（`INV-4Q5G7H`）。 */}
          {!readiness.settingsReviewed && (
            <li className="flex gap-3">
              <Stop />
              <span className="text-sm text-slate-12">
                見ておく音が残っています。上の「見ておく音」を片付けると作れます。
              </span>
            </li>
          )}

          {/* 書けない文字（`REQ-1CK36H`）。勝手に置き換えないので、本人が直す。 */}
          {readiness.unencodable.map((u) => (
            <li key={`${u.place}-${u.label ?? ""}`} className="flex gap-3">
              <Stop />
              <span className="flex min-w-0 flex-col gap-2">
                <span className="select-text text-sm text-slate-12">
                  {`${placeLabel(u.place)}${(u.label ?? null) === null ? "" : `「${u.label}」`}に、この形では書けない字があります。`}
                </span>
                <span className="select-text font-mono text-sm text-slate-12">
                  {u.chars.join(" ")}
                </span>
                {(u.suggestion ?? null) !== null && (
                  <span className="select-text text-xs text-slate-11">
                    たとえば「{u.suggestion}」にすると書けます。
                  </span>
                )}
                {(u.row ?? null) !== null && (
                  <Open label={textOf(u.row ?? "")} onClick={() => onOpenRow(u.row ?? "")} />
                )}
              </span>
            </li>
          ))}

          {/* 検証で止まるもの（`REQ-PE3VX3`）。 */}
          {readiness.findings.map((f, i) => (
            <li key={`${f.file}-${f.alias ?? ""}-${f.code}-${i}`} className="flex gap-3">
              <Stop />
              <span className="flex min-w-0 flex-col gap-2">
                <span className="select-text text-sm text-slate-12">
                  {findingLabel(f.code)}
                  {(f.alias ?? null) === null ? "" : `（呼び名「${f.alias}」）`}
                </span>
                {/* どの値がどうおかしいのかまで出す（`REQ-96JNRE`）。 */}
                {(f.detail ?? null) !== null && (
                  <span className="select-text text-xs text-slate-11">
                    {detailLabel(f.detail ?? null)}
                  </span>
                )}
                {(f.row ?? null) !== null && (
                  <Open label={textOf(f.row ?? "")} onClick={() => onOpenRow(f.row ?? "")} />
                )}
              </span>
            </li>
          ))}

          {/* 止めないもの（`REQ-PE3VX3` の関門、`REQ-XBTGR5`）。 */}
          {materials.clippedTakes.map(({ row, clippedRuns }) => (
            <li key={row} className="flex gap-3">
              <Warn />
              <span className="flex min-w-0 flex-col gap-2">
                <span className="select-text text-sm text-slate-12">
                  「{textOf(row)}」で音が {clippedRuns} 回いちばん上まで届いています。
                </span>
                <Open label={textOf(row)} onClick={() => onOpenRow(row)} />
              </span>
            </li>
          ))}

          {materials.nonNfcNames.length > 0 && (
            <li className="flex gap-3">
              <Stop />
              <span className="text-sm text-slate-12">
                受け取った人の環境で見つからなくなる名前が{" "}
                <span className="font-mono tabular-nums">{materials.nonNfcNames.length}</span>{" "}
                件あります。この状態では書き出せません。
              </span>
            </li>
          )}
        </ul>
      )}

      {/* 下位方式へ降りられるなら、容量と由来を書き出し前に出す（`REQ-Z29XFW`）。 */}
      <DowngradeNotice downgrades={readiness.downgrades} />
    </Card>
  );
};

/** 止まるもの。色だけで伝えないので、文面の側に「書き出せません」を書く。 */
const Stop = () => (
  <svg
    width="16"
    height="16"
    viewBox="0 0 16 16"
    fill="none"
    stroke="var(--koeru-rec)"
    strokeWidth="1.6"
    strokeLinecap="round"
    className="mt-1 flex-shrink-0"
    aria-hidden="true"
  >
    <circle cx="8" cy="8" r="6" />
    <path d="M8 5v4M8 11.2v.1" />
  </svg>
);

/** 止めないもの。 */
const Warn = () => (
  <svg
    width="16"
    height="16"
    viewBox="0 0 16 16"
    fill="none"
    stroke="var(--koeru-attention)"
    strokeWidth="1.6"
    strokeLinecap="round"
    className="mt-1 flex-shrink-0"
    aria-hidden="true"
  >
    <path d="M8 2.5 14.5 13.5h-13z" />
    <path d="M8 6.5v3M8 11.6v.1" />
  </svg>
);

/** その行の録った回へ入る（`REQ-96JNRE`）。 */
const Open = ({ label, onClick }: { label: string; onClick: () => void }) => (
  <Button
    variant="secondary"
    size="sm"
    className="self-start"
    onClick={onClick}
    aria-label={`${label} の録った回を見る`}
  >
    見る
  </Button>
);
