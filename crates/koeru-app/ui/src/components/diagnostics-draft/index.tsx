import { useMutation } from "@tanstack/react-query";
import { useId } from "react";

import { Button } from "~/components/button";
import { graphql } from "~/gql";
import type { SaveDiagnosticsMutationVariables } from "~/gql/graphql";
import { execute, newOperationId } from "~/lib/graphql/client";
import { host } from "~/lib/host";
import { errorMessage } from "~/lib/ipc";

const ReadDiagnosticsDraft = graphql(`
  query ReadDiagnosticsDraft {
    diagnosticsDraft {
      id
      text
    }
  }
`);

const SaveDiagnostics = graphql(`
  mutation SaveDiagnostics($operationId: OperationId!, $draft: DiagnosticsId!) {
    saveDiagnostics(input: { operationId: $operationId, draft: $draft }) {
      outcome {
        __typename
        ... on DiagnosticsSaved {
          fileName
        }
        ... on Problem {
          message
        }
      }
    }
  }
`);

/**
 * 診断の控えを、本人が見てから保存する（`REQ-VJPVP3`、`DEC-BNKG6C`）。
 *
 * 保存のボタンは、中身を出すまで置かない。 出した文字は、保存されるものと同じ。
 *
 * 読みは押したときだけ走らせ、溜めない。 読むたびに別の控えになり、保存できるのは
 * 最後に読んだものだけ。
 */
export const DiagnosticsDraft = () => {
  const headingId = useId();
  const textId = useId();
  const save = useMutation({
    mutationFn: async (variables: SaveDiagnosticsMutationVariables) => {
      const { outcome } = (await execute(SaveDiagnostics, variables)).saveDiagnostics;
      if (outcome.__typename !== "DiagnosticsSaved") throw new Error(outcome.message);
      return outcome;
    },
  });
  const reveal = useMutation({ mutationFn: () => host.revealDiagnostics() });
  const read = useMutation({
    mutationFn: () => execute(ReadDiagnosticsDraft, {}),
    // 前の控えを保存したことを、新しい中身の下に残さない。
    onMutate: () => {
      save.reset();
      reveal.reset();
    },
  });
  const draft = read.data?.diagnosticsDraft;
  const error = read.error ?? save.error ?? reveal.error;

  return (
    <section aria-labelledby={headingId} className="flex flex-col gap-2">
      <h3 id={headingId} className="text-xs text-2">
        診断
      </h3>
      <div className="flex flex-col gap-3 rounded-xl border border-line bg-surface-1 px-4 py-3">
        <div className="flex items-center justify-between gap-4">
          <div className="flex min-w-0 flex-col gap-1">
            <span className="text-sm text-1">この端末に残っている記録</span>
            <span className="text-xs text-2">
              声、音源の名前、歌詞、置き場所は入りません。どこにも送りません
            </span>
          </div>
          <Button onClick={() => read.mutate()} disabled={read.isPending || save.isPending}>
            {draft === undefined ? "中身を見る" : "見直す"}
          </Button>
        </div>

        {draft !== undefined && (
          <>
            <p id={textId} className="text-xs text-2">
              保存する中身。これがすべてです
            </p>
            {/* 長いので枠の中で送る。 `textarea` は、キーボードだけでも送れて写せる。 */}
            <textarea
              readOnly
              aria-labelledby={textId}
              value={draft.text}
              className="h-64 w-full resize-none rounded-lg bg-surface-2 p-3 font-mono text-xs break-all text-1 select-text"
            />
            <div className="flex items-center gap-3">
              <Button
                onClick={() => save.mutate({ operationId: newOperationId(), draft: draft.id })}
                disabled={read.isPending || save.isPending}
              >
                この中身を保存する
              </Button>
              {save.data === undefined && (
                <span className="text-xs text-2">前に保存したものは置き換わります</span>
              )}
              {/* 保存する前から置く。 文と一緒に挿し込むと読まれない。 */}
              <p role="status" className="text-sm text-1">
                {save.data !== undefined && (
                  <>
                    保存しました。
                    <span className="select-text font-mono">{save.data.fileName}</span>
                  </>
                )}
              </p>
              {save.data !== undefined && (
                <Button onClick={() => reveal.mutate()}>置き場所を開く</Button>
              )}
            </div>
          </>
        )}

        {error !== null && (
          <p role="alert" className="text-sm text-rec">
            {errorMessage(error)}
          </p>
        )}
      </div>
    </section>
  );
};
