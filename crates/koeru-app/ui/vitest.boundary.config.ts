// 検査の道具（`scripts/`）の試験。 ブラウザを使わないので、story の試験とは別の設定にする。
// story の側の名前と混ざらないよう、`vitest.config.ts` とは名乗らない。
import { defineConfig } from "vite-plus/test/config";

export default defineConfig({
  test: {
    name: "boundary",
    environment: "node",
    include: ["scripts/**/*.test.ts"],
  },
});
