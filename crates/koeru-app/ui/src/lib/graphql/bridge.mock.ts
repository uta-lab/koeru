/*
 * story 用の運び口。 Storybook に Tauri は無いので、`invoke` は必ず失敗する。
 *
 * ```ts
 * beforeEach: () => {
 *   on(PrivacyDocument).respond(() => ({ privacy }));
 * },
 * ```
 *
 * 答えを決めていない operation は、呼ばれたら待ち続ける（`~/lib/ipc.mock` と同じ）。
 * 購読は `stream(文書)` で、始まったら届くものを決め、あとから流し、続いているかを見る。
 */
import { fn } from "storybook/test";

import type { TypedDocumentString } from "~/gql/graphql";

import type { ExecuteRequest, ExecuteResponse, ResponseError, StreamReceiver } from "./bridge";
import { operationHash } from "./operation-hash";

export type * from "./bridge";

const pending = (_request: ExecuteRequest): Promise<ExecuteResponse> => new Promise(() => {});

export const send = fn(pending).mockName("graphql.send");

/**
 * 1つの operation の答えを決め、送った変数を見る。 ほかの operation は変えない。
 *
 * 決めたことは story ごとに消える。 Storybook が story の前に `fn()` を戻す。
 *
 * 文書と答えを1つの呼び出しで受けない。 受けると型引数が答えからも推論され、
 * `__typename` がただの `string` に広がって型検査を通らない。
 */
export const on = <TResult, TVariables>(document: TypedDocumentString<TResult, TVariables>) => {
  const operation = operationHash(document);
  const answer = (make: (variables: TVariables) => ExecuteResponse | Promise<ExecuteResponse>) => {
    const others = send.getMockImplementation() ?? pending;
    send.mockImplementation(async (request) =>
      request.operation === operation ? make(request.variables as TVariables) : others(request),
    );
  };
  return {
    /**
     * 答える。 予期できる失敗も、結果の union の枝としてここで返す。
     *
     * 約束を返せば、解けるまで答えない。 投げれば、運び口で失敗したことになる。
     */
    respond: (data: (variables: TVariables) => TResult | Promise<TResult>) =>
      answer(async (variables) => ({ data: await data(variables) })),
    /** 想定外の失敗を返す。 読めた欄があるなら `data` に渡す。 */
    fail: (error: ResponseError, data: unknown = null) => answer(() => ({ data, errors: [error] })),
    /** 送った変数を、送った順に。 送っていなければ空。 */
    sent: () =>
      send.mock.calls
        .filter(([request]) => request.operation === operation)
        .map(([request]) => request.variables as TVariables),
  };
};

/** 始まるだけで、何も届かない購読。 */
const silent = (_request: ExecuteRequest, _receiver: StreamReceiver) => fn();

export const open = fn(silent).mockName("graphql.open");

/** 1つの購読に流す。 ほかの購読は変えない。 決めたことは `on` と同じく story ごとに消える。 */
export const stream = <TResult, TVariables>(document: TypedDocumentString<TResult, TVariables>) => {
  const operation = operationHash(document);
  const running = () =>
    open.mock.calls.flatMap(([request, receiver], i) => {
      const close = open.mock.results[i]?.value as ReturnType<typeof silent> | undefined;
      return request.operation === operation && close?.mock.calls.length === 0
        ? [{ variables: request.variables as TVariables, receiver }]
        : [];
    });
  return {
    /** 始まったら届く最初の1件。 いまの状態から始まる購読に使う。 */
    starts: (data: (variables: TVariables) => TResult) => {
      const others = open.getMockImplementation() ?? silent;
      open.mockImplementation((request, receiver) => {
        if (request.operation !== operation) return others(request, receiver);
        const close = fn();
        // 始めた側が受け取る用意を終えてから送る。
        queueMicrotask(() => {
          if (close.mock.calls.length === 0) {
            receiver.next({ data: data(request.variables as TVariables) });
          }
        });
        return close;
      });
    },
    /** いま続いている購読すべてへ1件流す。 */
    push: (data: TResult) => {
      for (const { receiver } of running()) receiver.next({ data });
    },
    /** 想定外の失敗を1件流す。 */
    fail: (error: ResponseError) => {
      for (const { receiver } of running()) receiver.next({ data: null, errors: [error] });
    },
    /** 続いている購読の変数。 やめたものは入らない。 */
    running: () => running().map(({ variables }) => variables),
  };
};
