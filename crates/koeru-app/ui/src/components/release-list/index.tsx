import { useMutation, useSuspenseQuery } from "@tanstack/react-query";

import { Button } from "~/components/button";
import { releasesQuery, useOpenedLease } from "~/lib/distribution";
import { host } from "~/lib/host";
import { errorMessage } from "~/lib/ipc";

/**
 * これまでに作った配り物（`REQ-DVG4ZR`）。
 *
 * 記録は消えない。 一度書いたものは変わらない（スキーマのトリガが止める）。
 * 同じ呼び名で2回作っても、連番が違うので別のものとして残る。
 *
 * 場所は出さない（`REQ-KW0AR4`）。 名前だけを出し、置き場所は OS の
 * ファイルマネージャに見せてもらう——**フォルダ操作を要求しないが、
 * 到達経路は残す。** 作れるのに手が届かないと、配り物として成立しない。
 *
 * 枠を持たない。 置く側の領域が枠になる（`docs/reports/ux/direction.md`）。
 */
export const ReleaseList = () => {
  const lease = useOpenedLease();
  const { data: releases } = useSuspenseQuery(releasesQuery(lease));
  const reveal = useMutation({ mutationFn: (release: string) => host.revealRelease(release) });

  if (releases.length === 0) {
    return <p className="text-sm text-slate-11">まだ作っていません。</p>;
  }

  return (
    <>
      <ul className="flex flex-col gap-3">
        {releases.map((r) => (
          <li key={r.id} className="flex flex-col gap-1">
            <span className="select-text font-mono text-xs text-slate-12">{r.archiveName}</span>
            <span className="text-xs text-slate-11">
              {/*
                本人が付けた札を出す（`REQ-DVG4ZR`）。 ファイル名は ASCII に
                落とすので、`正式版` のような札は名前の側から消える
                ——**そうすると、日本語の札を付けた回は連番でしか見分けられない。**
              */}
              {r.version === "" ? "呼び名なし" : r.version} · {shortDate(r.releasedAt)} ·{" "}
              <span className="font-mono tabular-nums">{r.aliasCount}</span> 音
            </span>
            <Button
              variant="ghost"
              size="sm"
              className="self-start"
              onClick={() => reveal.mutate(r.id)}
              aria-label={`${r.archiveName} の置き場所を開く`}
            >
              置き場所を開く
            </Button>
          </li>
        ))}
      </ul>
      {reveal.error !== null && (
        <p role="alert" className="text-sm text-red-11">
          {errorMessage(reveal.error)}
        </p>
      )}
    </>
  );
};

/**
 * 日付だけを、手元の時間帯で出す。
 *
 * Rust が返すのは UTC の RFC 3339。 **先頭 10 文字を切ると UTC の日付が
 * 出る**ので、日本時間の朝に作ったものが前日として並ぶ。
 *
 * 時刻まで出さない。 1日に何度も作った人の一覧が数字で埋まる——
 * 見分けたいのは「いつ作ったか」なので、日で足りる。
 */
const shortDate = (rfc3339: string): string => {
  const at = new Date(rfc3339);
  if (Number.isNaN(at.getTime())) {
    // 読めない値でも一覧を壊さない。書いたものをそのまま出す。
    return rfc3339;
  }
  const pad = (n: number) => String(n).padStart(2, "0");
  return `${at.getFullYear()}-${pad(at.getMonth() + 1)}-${pad(at.getDate())}`;
};
