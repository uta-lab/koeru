/*
 * 製品のコードと安定した story が、試作を引いていないことを検査する。
 *
 * 見方は `experiment-boundary.ts`。
 */
import { EXPERIMENTS_DIR, scanExperimentImports } from "./experiment-boundary";

// `pathname` にしない。空白や非 ASCII が `%20` のまま残る。
const UI = Bun.fileURLToPath(new URL("..", import.meta.url));

const { files, violations } = scanExperimentImports(UI);

console.log(`── 試作の境界 ── ファイル ${files} 件`);

if (files === 0) {
  console.error("\n1件も見ていない。 置き場所を確かめる。");
  process.exit(1);
}
if (violations.length > 0) {
  console.error(`\n試作の外から ${EXPERIMENTS_DIR} を引いている所が ${violations.length} 件。`);
  for (const v of violations) {
    console.error(`  NG  ${v.file}:${v.line}  ${v.specifier}  （${v.reason}）`);
  }
  console.error(
    `\n使うものは ${EXPERIMENTS_DIR} の外へ移して、story を付ける。 試作の側からは引いてよい。`,
  );
  process.exit(1);
}
console.log("\n試作を引いている所は無い。");
