/*
 * GraphQL の実行。 領域を知らない。 操作が増えてもここは変わらない。
 *
 * 結果の寿命は TanStack Query が持つ（`DEC-582HQC`）。 ここは運んで、想定外の
 * 失敗を投げるだけで、結果を溜めない。
 */
import { queryOptions } from "@tanstack/react-query";

import type { TypedDocumentString } from "~/gql/graphql";
// 相対で書かない。 story が別名で差し替えるので、`./bridge` では本物に当たる。
import { type ResponseError, open, send } from "~/lib/graphql/bridge";
import type { AppError } from "~/lib/ipc";
import { ledgerKey } from "~/lib/queries";

import { operationHash } from "./operation-hash";
import type { OperationId } from "./scalars";

/**
 * 想定外の失敗。 `AppError` と同じ形を持つので、`errorMessage` と `RouteError` が
 * そのまま受ける。
 *
 * 予期できる失敗はここへ来ない。 結果の union の枝として `data` に入っている
 * （`DEC-F4THVT`）。
 */
export class GraphqlFailure extends Error implements AppError {
  readonly code: AppError["code"];
  readonly class: AppError["class"];
  readonly outcome: AppError["outcome"];
  readonly action: AppError["action"];
  /**
   * 読めた欄だけが入った結果。 読めなかった欄は欠けているので、結果の型では渡さない。
   *
   * `outcome` が `unknown` でも、ここに受領証があれば、確定したかどうかがそこから分かる。
   */
  readonly data: unknown;
  /** 失敗した欄の位置。 実行に入る前に断られたら空。 */
  readonly path: readonly (string | number)[];

  constructor({ message, path = [], extensions }: ResponseError, data: unknown) {
    super(message);
    this.name = "GraphqlFailure";
    this.data = data;
    this.path = path;
    // 語彙は Rust の `koeru-failure` が1つだけ持ち、どちらの運び口も同じ字で運ぶ。
    const known = extensions as Partial<AppError> | undefined;
    this.code = known?.code ?? "graphql.unclassified";
    this.class = known?.class ?? "internal";
    this.outcome = known?.outcome ?? "unknown";
    this.action = known?.action ?? "report";
  }
}

/**
 * 1つ実行する。
 *
 * `errors` が1つでもあれば投げる。 欠けた `data` を、結果として半端に描かせない。
 */
export const execute = async <TResult, TVariables extends Record<string, unknown>>(
  document: TypedDocumentString<TResult, TVariables>,
  variables: TVariables,
): Promise<TResult> => {
  const { data, errors } = await send({ operation: operationHash(document), variables });
  const first = errors?.[0];
  if (first !== undefined) throw new GraphqlFailure(first, data);
  return data as TResult;
};

/**
 * 購読する。 返すのは観測をやめる関数。 やめても、見ていた作業は止まらない（`DEC-RM0QCP`）。
 *
 * 部品からは `useSubscription` を使う。 予期できる終わり（貸与が切れたなど）は結果の union の
 * 枝として `next` に届く。 `error` へ行くのは想定外の失敗と、始められなかったとき。
 */
export const subscribe = <TResult, TVariables extends Record<string, unknown>>(
  document: TypedDocumentString<TResult, TVariables>,
  variables: TVariables,
  { next, error }: { next: (data: TResult) => void; error?: (cause: unknown) => void },
) =>
  open(
    { operation: operationHash(document), variables },
    {
      next: ({ data, errors }) => {
        const first = errors?.[0];
        if (first === undefined) next(data as TResult);
        else error?.(new GraphqlFailure(first, data));
      },
      ...(error === undefined ? {} : { refused: error }),
    },
  );

/** 変数のどこかに貸与（`lease`）があるか。 入力型の中に持つ operation もある。 */
const hasLease = (value: unknown): boolean =>
  typeof value === "object" &&
  value !== null &&
  ("lease" in value || Object.values(value).some(hasLease));

/**
 * 読みの問い合わせ。 `useSuspenseQuery` と `ensureQueryData` に渡す。
 *
 * 鍵は operation の hash と変数。 project の読みは貸与を変数に取るので、別の project を
 * 開けば別の鍵になる。 文書を直せば hash が変わり、古い形の結果を引き当てることも無い。
 *
 * 貸与を取る読みは `ledgerKey` の下に置く。 台帳を変えるものは、旧コマンドでも
 * Mutation でも `ledgerKey` を無効化するので、どちらの運び口の読みもまとめて取り直る。
 * 貸与を取らなくても台帳から読むもの（声の一覧）は、`onLedger` で同じ鍵の下に置く。
 */
export const graphqlQuery = <TResult, TVariables extends Record<string, unknown>>(
  document: TypedDocumentString<TResult, TVariables>,
  variables: TVariables,
  { onLedger = hasLease(variables) }: { onLedger?: boolean } = {},
) => {
  const scope = onLedger ? ledgerKey : [];
  return queryOptions({
    queryKey: [...scope, "graphql", operationHash(document), variables] as const,
    queryFn: () => execute(document, variables),
  });
};

/**
 * 書き込み1回の名前。 本人が1回押すごとに1つ作り、再送では同じものを使う。
 *
 * `crypto.randomUUID` は使わない。 あれは https か localhost でしか生えず、WebView の
 * 独自の scheme では無いことがある。
 */
export const newOperationId = (): OperationId => {
  const bytes = crypto.getRandomValues(new Uint8Array(16));
  bytes[6] = ((bytes[6] ?? 0) & 0x0f) | 0x40;
  bytes[8] = ((bytes[8] ?? 0) & 0x3f) | 0x80;
  const hex = Array.from(bytes, (byte) => byte.toString(16).padStart(2, "0")).join("");
  return [
    hex.slice(0, 8),
    hex.slice(8, 12),
    hex.slice(12, 16),
    hex.slice(16, 20),
    hex.slice(20),
  ].join("-") as OperationId;
};
