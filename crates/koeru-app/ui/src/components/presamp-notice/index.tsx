import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";

import { Button } from "~/components/button";
import { useProjectLease } from "~/components/project-gate";
import { graphql } from "~/gql";
import { execute, graphqlQuery, newOperationId } from "~/lib/graphql/client";
import type { OperationId, ProjectLease } from "~/lib/graphql/scalars";
import { errorMessage } from "~/lib/ipc";

const ProjectNotices = graphql(`
  query ProjectNotices($lease: ProjectLease!) {
    project(lease: $lease) {
      __typename
      ... on Project {
        notices {
          kind
          ... on RulesFileRestored {
            keptAs
          }
        }
      }
    }
  }
`);

const DismissProjectNotice = graphql(`
  mutation DismissProjectNotice($lease: ProjectLease!, $operationId: OperationId!) {
    dismissProjectNotice(
      input: { lease: $lease, operationId: $operationId, kind: RULES_FILE_RESTORED }
    ) {
      outcome {
        __typename
        ... on Problem {
          message
        }
      }
    }
  }
`);

/**
 * 書き換えられていた綴りの表を戻したことの知らせ（`DEC-99N2X1`）。
 *
 * 綴りの表は作るときに選んで固定する。 開いたときに声のフォルダの
 * `presamp.ini` が書き換えられていれば、作ったときの中身へ戻し、
 * 書き換えられた中身は別の名前で残してある。**黙って戻さない**——
 * 本人が書いたものなので、どこへ行ったかを伝える。
 *
 * 置き場所は出さない（`REQ-KW0AR4`）。 残したファイルの名前だけを出す。
 *
 * 中断させない。 知らせが読めなくても、声の面は成り立つ。
 */
export const PresampNotice = () => {
  const lease = useProjectLease();
  return lease === null ? null : <Notice lease={lease} />;
};

const Notice = ({ lease }: { lease: ProjectLease }) => {
  const queryClient = useQueryClient();
  const read = graphqlQuery(ProjectNotices, { lease });
  const { data } = useQuery(read);
  const dismiss = useMutation({
    mutationFn: async (operationId: OperationId) => {
      const { dismissProjectNotice } = await execute(DismissProjectNotice, { lease, operationId });
      const { outcome } = dismissProjectNotice;
      if (outcome.__typename !== "ProjectNoticeDismissed") throw new Error(outcome.message);
    },
    onSettled: () => void queryClient.invalidateQueries({ queryKey: read.queryKey }),
  });
  const kept = data?.project.__typename === "Project" ? data.project.notices[0]?.keptAs : undefined;

  if (kept === undefined) return null;

  return (
    <div
      role="status"
      className="flex flex-col gap-2 rounded-lg border border-slate-7 bg-slate-3 p-3"
    >
      <p className="text-sm text-slate-12">
        綴りの表（presamp.ini）が書き換えられていたので、この声を作ったときの中身に戻しました。
      </p>
      <p className="text-xs text-slate-11">
        書き換えられていた中身は、声のフォルダに「
        <span className="font-mono select-text">{kept}</span>
        」として残してあります。綴りの表は、声を作るときにだけ選べます。
      </p>
      <Button
        variant="secondary"
        size="sm"
        className="self-start"
        onClick={() => dismiss.mutate(newOperationId())}
        disabled={dismiss.isPending}
      >
        分かった
      </Button>
      {dismiss.error !== null && (
        <p role="alert" className="text-xs text-red-11">
          {errorMessage(dismiss.error)}
        </p>
      )}
    </div>
  );
};
