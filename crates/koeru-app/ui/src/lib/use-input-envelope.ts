import { useQuery, useQueryClient } from "@tanstack/react-query";

import { graphql } from "~/gql";
import type { ProjectLease } from "~/lib/graphql/scalars";
import { useSubscription } from "~/lib/graphql/use-subscription";
import { dropInput, inputQuery } from "~/lib/input-lease";

const InputEnvelope = graphql(`
  subscription InputEnvelope($input: InputLeaseId!) {
    inputEnvelope(input: $input) {
      __typename
      ... on InputEnvelopeFrame {
        steps {
          low
          high
        }
        clippedRuns
      }
    }
  }
`);

/** 包絡の1枚。 `steps` は目盛りごとの最小と最大で、古いものが先頭。 */
export type EnvelopeFrame = {
  steps: [number, number][];
  /** この入力で割れた回数（`REQ-XBTGR5`）。 数えるのは Rust。 */
  clippedRuns: number;
};

/** 入力が閉じているあいだ、開き直されたかを見に行く間隔。 */
const REOPENED_MS = 1000;

/**
 * いま入ってきている音の包絡を受け続ける（`REQ-H6C037`）。 届くたびに `onFrame` を呼ぶ。
 *
 * 間隔は Rust 側が刻むので、画面の都合や IPC の混み具合で速度が変わらない（`DEC-RM0QCP`）。
 *
 * 購読は入力の貸与ごと。 挿し直しやマイクの選び直しで貸与が切れたら、新しい貸与で
 * 始め直す。 抜けたマイクが戻ると Rust が自分で開き直すが、その知らせは来ないので、
 * 閉じているあいだだけ見に行く。 見に行かないと、戻ったあとも波形が止まったままになる。
 */
export const useInputEnvelope = (
  project: ProjectLease,
  onFrame: (frame: EnvelopeFrame) => void,
) => {
  const queryClient = useQueryClient();
  const { data } = useQuery({
    ...inputQuery(project),
    refetchInterval: ({ state }) => (state.data?.input === null ? REOPENED_MS : false),
  });
  const input = data?.input?.id ?? null;

  useSubscription(InputEnvelope, input === null ? null : { input }, {
    onData: ({ inputEnvelope: seen }) => {
      if (seen.__typename === "InputEnvelopeFrame") {
        onFrame({
          steps: seen.steps.map(({ low, high }) => [low, high]),
          clippedRuns: seen.clippedRuns,
        });
      } else if (seen.__typename === "InputLeaseEnded" && input !== null) {
        void dropInput(queryClient, project, input);
      }
    },
  });
};
