import { useMutation, useSuspenseQueries } from "@tanstack/react-query";

import { Button } from "~/components/button";
import { Card } from "~/components/card";
import {
  packageReadinessQuery,
  packageSettingsQuery,
  useExportRelease,
  useOpenedLease,
} from "~/lib/distribution";
import { host } from "~/lib/host";
import { errorMessage } from "~/lib/ipc";

/**
 * 書き出す（`OBL-7ZW7JC`, `OBL-1MTJD6`, `DEC-7VG621`）。
 *
 * 検証を通っていない間は押せない（`FB-J6NJV7`）。 押せない的を灰色で
 * 置いているのは、何を直せば押せるようになるかが上の面に出ているため。
 *
 * 2つ出る。 どこでも開ける ZIP と、UTAU 本体へ落とせる UAR（`DEC-7VG621`）。
 * 中身は同じ。
 *
 * 場所は出さない（`REQ-KW0AR4`）。 保存先もファイル名も見せず、
 * 「できました」とだけ言う。
 */
export const PackageExport = () => {
  const lease = useOpenedLease();
  /*
   * 名前の関門は `mayExport` に入っている（`REQ-BF3CAC`）。 直せない名前が残っていれば
   * 偽で、直せる名前は書き出すときに直る。
   */
  const [{ data: readiness }, { data: settings }] = useSuspenseQueries({
    queries: [packageReadinessQuery(lease), packageSettingsQuery(lease)],
  });

  const reveal = useMutation({ mutationFn: (release: string) => host.revealRelease(release) });

  const { run, running } = useExportRelease();
  // 下位方式の書き出しが走っている間も押させない。 言い方を変えるのは自分の分だけ。
  const making = running.includes(null);
  const ready = readiness.mayExport && running.length === 0;

  return (
    <Card title="配り物をつくる">
      <p className="text-sm text-slate-12">
        <span className="font-mono tabular-nums">{readiness.fileCount}</span> 個のファイルと{" "}
        <span className="font-mono tabular-nums">{readiness.aliasCount}</span>{" "}
        個の呼び名が入ります。
      </p>

      {/*
        札は上の面（「説明書に載せること」）で決めたものを使う。
        **ここで別に打たせない**——2箇所あると、配布物と履歴で違う値になる。
      */}
      <p className="text-xs text-slate-11">
        {(settings.version ?? null) === null
          ? "この回の呼び名は付いていません。上で決めると、名前と履歴に出ます。"
          : `この回の呼び名は「${settings.version}」です。`}
      </p>

      <Button variant="primary" onClick={() => run.mutate(null)} disabled={!ready}>
        {making ? "つくっています" : "つくる"}
      </Button>

      {!readiness.mayExport && (
        <p className="text-xs text-slate-11">
          上に出ていることを直すと、ここから作れるようになります。
        </p>
      )}

      {run.data !== undefined && (
        <div className="flex flex-col gap-2 rounded-lg bg-slate-3 px-3 py-2">
          <p className="text-sm text-slate-12">
            できました。
            <span className="select-text font-mono"> {run.data.release.archiveName}</span>{" "}
            と、同じ中身の UAR を書き出しました。
          </p>
          {run.data.renamed > 0 && (
            <p className="text-xs text-slate-11">
              <span className="font-mono tabular-nums">{run.data.renamed}</span>{" "}
              件の名前は、受け取る側で読める形に直してあります。
            </p>
          )}
          {/* 作れるのに手が届かない状態にしない（`REQ-KW0AR4`）。 */}
          <Button
            variant="secondary"
            size="sm"
            className="self-start"
            onClick={() => reveal.mutate(run.data.release.id)}
          >
            置き場所を開く
          </Button>
        </div>
      )}

      {reveal.error !== null && (
        <p role="alert" className="text-sm text-red-11">
          {errorMessage(reveal.error)}
        </p>
      )}

      {run.error !== null && (
        <p role="alert" className="rounded-lg bg-red-3 px-3 py-2 text-sm text-red-11">
          {errorMessage(run.error)}
        </p>
      )}
    </Card>
  );
};
