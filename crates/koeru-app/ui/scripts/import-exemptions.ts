/*
 * 取り込みの境界（`vite.config.ts` の `no-restricted-imports`）を、まだ守れていないファイル。
 *
 * 足さない。 直したら、その行を消す。 もう要らない行が残ると、そこへ書き戻しても
 * 落ちないので、`check-ipc-calls.ts` が落とす。
 */

/**
 * 旧コマンドを呼ぶファイル。 `.story.tsx` と `.mock.ts` は、画面が呼ぶものを差し替えるだけ
 * なので並べない。
 */
export const LEGACY_CALLERS = [
  "src/components/downgrade-notice/index.tsx",
  "src/components/package-export/index.tsx",
  "src/components/release-list/index.tsx",
  "src/lib/playback.ts",
  "src/screens/voicebank-screen/index.tsx",
];

/** ほかの部品の中の hook を取り込むファイル。 */
export const PRIVATE_HOOK_IMPORTERS = ["src/components/record-stage/index.tsx"];
