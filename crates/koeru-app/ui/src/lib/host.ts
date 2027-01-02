/*
 * OS の側で起こす操作の口（desktop host、`DEC-R9D5SA`）。
 *
 * application の契約（SDL）に載らないものだけを置く。 型は手で書く。 コマンドと引数の名前が
 * Rust の定義（`host_shell.rs`）とずれると、`tests/offline.rs` が落ちる。
 *
 * 失敗は `AppError` の形で投げられる。 `errorMessage` がそのまま読める。
 *
 * story では `.storybook/main.ts` の別名が `host.mock.ts` を読ませる。
 */
import { invoke } from "@tauri-apps/api/core";

export const host = {
  /**
   * 書き出したものを、OS のファイルマネージャで見せる（`REQ-KW0AR4`）。
   *
   * 場所は返らない。 渡すのも記録の識別子だけで、在り処は Rust が引く。
   */
  revealRelease: (release: string) => invoke<null>("reveal_release", { release }),

  /** 開いている音源のフォルダを、OS のファイルマネージャで見せる（`REQ-KW0AR4`）。 */
  revealProject: () => invoke<null>("reveal_project"),

  /** 保存した診断の控えを、OS のファイルマネージャで見せる（`DEC-BNKG6C`）。 */
  revealDiagnostics: () => invoke<null>("reveal_diagnostics"),
};
