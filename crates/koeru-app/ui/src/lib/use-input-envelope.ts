import { useQuery, useQueryClient } from "@tanstack/react-query";
import { useState } from "react";

import { graphql } from "~/gql";
import type { InputLeaseId, ProjectLease } from "~/lib/graphql/scalars";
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

/**
 * いま入ってきている音の包絡を受け続ける（`REQ-H6C037`）。 届くたびに `onFrame` を呼ぶ。
 *
 * 間隔は Rust 側が刻むので、画面の都合や IPC の混み具合で速度が変わらない（`DEC-RM0QCP`）。
 *
 * 購読は入力の貸与ごと。 挿し直しやマイクの選び直しで貸与が切れたら、新しい貸与で
 * 始め直す。 抜けたマイクが戻ったことは `inputQuery` が見つける。
 */
export const useInputEnvelope = (
  project: ProjectLease,
  onFrame: (frame: EnvelopeFrame) => void,
) => {
  const queryClient = useQueryClient();
  const { data } = useQuery(inputQuery(project));
  /** 終わったと届いた貸与。 読み直しても同じものなら付け直さない。 付けると休みなく繰り返す。 */
  const [ended, setEnded] = useState<InputLeaseId | null>(null);
  const opened = data?.input?.id ?? null;
  const input = opened === ended ? null : opened;

  useSubscription(InputEnvelope, input === null ? null : { input }, {
    onData: ({ inputEnvelope: seen }) => {
      if (seen.__typename === "InputEnvelopeFrame") {
        onFrame({
          steps: seen.steps.map(({ low, high }) => [low, high]),
          clippedRuns: seen.clippedRuns,
        });
      } else if (seen.__typename === "InputLeaseEnded" && input !== null) {
        setEnded(input);
        void dropInput(queryClient, project, input);
      }
    },
  });
};
