/*
 * Rust から届く失敗の形と、その読み方。
 *
 * 型は手で書く。 綴りや欄が Rust の直列化（`crates/koeru-app/src/error.rs`）とずれると、
 * 同じファイルの試験が落ちる。
 */

/** 失敗の分類（`DEC-F4THVT`）。 */
export type FailureClass =
  | "invalid_input"
  | "rejected"
  | "conflict"
  | "cancelled"
  | "already_committed"
  | "busy"
  | "device_unavailable"
  | "transient_io"
  | "storage"
  | "corrupt"
  | "unsupported"
  | "engine_failed"
  | "internal";

/** 操作が確定したかどうか。 */
export type FailureOutcome = "not_started" | "not_committed" | "committed" | "unknown";

/** 次の手。 */
export type FailureAction =
  | "fix_input"
  | "meet_condition"
  | "refresh"
  | "nothing"
  | "show_receipt"
  | "wait"
  | "reconnect"
  | "grant"
  | "retry_same"
  | "free_space"
  | "recover"
  | "use_available"
  | "rebuild"
  | "report";

/** 画面へ返る失敗。 */
export type AppError = {
  code: string;
  class: FailureClass;
  outcome: FailureOutcome;
  action: FailureAction;
  message: string;
};

/**
 * Rust 側の失敗かどうか。
 *
 * 分岐は `class` と `action` で行い、`message` を解析しない（`DEC-F4THVT`）。
 */
export const isAppError = (e: unknown): e is AppError =>
  typeof e === "object" &&
  e !== null &&
  "code" in e &&
  typeof (e as { code: unknown }).code === "string" &&
  "class" in e &&
  typeof (e as { class: unknown }).class === "string" &&
  "message" in e &&
  typeof (e as { message: unknown }).message === "string";

/** 画面に出す文言へ直す。素の例外をそのまま出さない。 */
export const errorMessage = (e: unknown): string => {
  if (isAppError(e)) return e.message;
  if (e instanceof Error) return e.message;
  // Tauri のランタイムは文字列で reject することがある（引数のデシリアライズ失敗、
  // 未登録のコマンド、Rust 側の panic）。落とすと原因が消える。
  if (typeof e === "string" && e !== "") return e;
  return "想定していない失敗が起きました。もう一度やっても直らないときは、報告してください。";
};
