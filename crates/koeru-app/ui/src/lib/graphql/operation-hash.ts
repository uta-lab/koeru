import type { TypedDocumentString } from "~/gql/graphql";

/**
 * 一覧の中での operation の名前。 生成物が文書と一緒に持っている。
 *
 * fragment だけの文書には無い。 fragment は単独では実行できないので、渡したら投げる。
 */
export const operationHash = <TResult, TVariables>(
  document: TypedDocumentString<TResult, TVariables>,
): string => {
  const hash: unknown = document.__meta__?.["hash"];
  if (typeof hash !== "string") throw new Error("実行できるのは query と mutation だけ");
  return hash;
};
