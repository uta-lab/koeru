import { useEffect, useEffectEvent } from "react";

import type { TypedDocumentString } from "~/gql/graphql";

import { subscribe } from "./client";

type SubscriptionOptions<TResult> = {
  onData: (data: TResult) => void;
  /** 想定外の失敗と、始められなかったとき。 省くと黙る。 */
  onError?: (cause: unknown) => void;
};

/**
 * 部品が出ているあいだ購読する（`DEC-RM0QCP`）。 外れたらやめる。
 *
 * `variables` が `null` のあいだは購読しない。 中身が変われば、前のをやめて始め直す。
 * 同じ中身なら、描画のたびに作り直したものを渡しても続ける。 `onData` も替わってよい。
 */
export const useSubscription = <TResult, TVariables extends Record<string, unknown>>(
  document: TypedDocumentString<TResult, TVariables>,
  variables: TVariables | null,
  { onData, onError }: SubscriptionOptions<TResult>,
) => {
  const deliver = useEffectEvent(onData);
  const fail = useEffectEvent((cause: unknown) => onError?.(cause));
  const key = variables === null ? null : JSON.stringify(variables);

  useEffect(() => {
    if (key === null) return undefined;
    return subscribe(document, JSON.parse(key) as TVariables, { next: deliver, error: fail });
  }, [document, key]);
};
