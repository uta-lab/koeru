import { useState } from "react";

import { graphql } from "~/gql";
import type { ProjectLease } from "~/lib/graphql/scalars";
import { useSubscription } from "~/lib/graphql/use-subscription";

const JobQueue = graphql(`
  subscription JobQueue($lease: ProjectLease!) {
    jobQueue(lease: $lease) {
      __typename
      ... on JobQueueCounts {
        pending
      }
    }
  }
`);

type PendingWorkProps = {
  /** 開いている音源の貸与。 */
  project: ProjectLease;
};

/**
 * 背後で待っている仕事（`REQ-JB00FB`、`REQ-2BNB31`）。
 *
 * 「録音終了 → 歌わせられる」の間に、無言の待ち時間を作らない。
 * 初回は前処理を含むので、中央値の目標が6秒ある——何も出ないまま
 * 6秒待たされると、壊れたと思われる。
 */
export const PendingWork = ({ project }: PendingWorkProps) => {
  const [pending, setPending] = useState(0);

  useSubscription(
    JobQueue,
    { lease: project },
    {
      // 貸与が切れたら、待っている仕事ももう無い。
      onData: ({ jobQueue }) =>
        setPending(jobQueue.__typename === "JobQueueCounts" ? jobQueue.pending : 0),
      // 読めなくても画面は成り立つ。0 として黙る。
      onError: () => setPending(0),
    },
  );

  /*
   * 領域は常に置き、中身だけを差し替える。 文言と一緒に挿し込むと、
   * 支援技術が変化として拾えず読まれない（`REQ-E65GR8`）。
   */
  return (
    <p aria-live="polite" aria-atomic="true" className="text-center text-xs text-slate-11">
      {pending > 0
        ? `録った音を整えています（残り ${pending} 件）。いま歌わせても鳴りますが、少し待ちます。`
        : ""}
    </p>
  );
};
