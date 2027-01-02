import { invoke } from "@tauri-apps/api/core";

/*
 * GraphQL の運び口。 `invoke` を呼ぶのはここだけ。
 *
 * story では `.storybook/main.ts` の別名が `bridge.mock.ts` を読ませる。 差し替わるのは
 * この1枚だけで、文書の hash も失敗の扱いも（`client.ts`）本物を通る。
 */

/** 送るのは一覧の hash で、文書は送らない（`DEC-NWRM7M`）。 */
export type ExecuteRequest = {
  operation: string;
  variables: Record<string, unknown>;
};

/** 想定外の失敗。 予期できる失敗は `data` の中の union で返る（`DEC-F4THVT`）。 */
export type ResponseError = {
  message: string;
  /** 失敗した欄の位置。 実行に入る前に断られたら無い。 */
  path?: readonly (string | number)[];
  extensions?: Record<string, unknown>;
};

export type ExecuteResponse = {
  data: unknown;
  errors?: readonly ResponseError[];
};

export const send = (request: ExecuteRequest): Promise<ExecuteResponse> =>
  invoke<ExecuteResponse>("graphql_execute", { request });
