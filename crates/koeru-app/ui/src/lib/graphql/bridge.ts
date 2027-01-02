import { Channel, invoke } from "@tauri-apps/api/core";

/*
 * GraphQL の運び口。 `invoke` を呼び、`Channel` を開くのはここだけ。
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

/** 購読が届けるもの。 `complete` は流れの終わりで、これが最後。 */
type StreamMessage = { type: "next"; payload: ExecuteResponse } | { type: "complete" };

/** 購読の受け口。 `refused` は始められなかった（続いている購読が多すぎる）。 */
export type StreamReceiver = {
  next: (response: ExecuteResponse) => void;
  complete?: () => void;
  refused?: (cause: unknown) => void;
};

/**
 * 購読する（`DEC-RM0QCP`）。 返すのは観測をやめる関数で、呼んだあとは何も届かない。
 *
 * 届くたびに、受け取った数を返す。 返さないと Rust は窓のぶんで送るのをやめる。
 * 番号は始まってから返るので、それより先に届いたぶんは、番号が分かったときに返す。
 */
export const open = (request: ExecuteRequest, { next, complete, refused }: StreamReceiver) => {
  let alive = true;
  let id: number | null = null;
  let received = 0;
  // どれも、行き違いで終わった購読に届くことがある。 Rust は捨てるので、騒がない。
  const acknowledge = (running: number) =>
    void invoke("graphql_ack", { id: running, received }).catch(() => {});
  const close = (running: number) =>
    void invoke("graphql_unsubscribe", { id: running }).catch(() => {});

  const channel = new Channel<StreamMessage>();
  channel.onmessage = (message) => {
    if (!alive) return;
    if (message.type === "complete") {
      alive = false;
      complete?.();
      return;
    }
    received += 1;
    if (id !== null) acknowledge(id);
    next(message.payload);
  };

  invoke<number>("graphql_subscribe", { request, onEvent: channel }).then(
    (running) => {
      id = running;
      // 番号が返る前にやめていたら、ここで止める。 止めないと Rust の側に残り続ける。
      if (!alive) close(running);
      else if (received > 0) acknowledge(running);
    },
    (cause: unknown) => {
      if (!alive) return;
      alive = false;
      refused?.(cause);
    },
  );

  return () => {
    if (!alive) return;
    alive = false;
    if (id !== null) close(id);
  };
};
