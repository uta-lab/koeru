// 語の指摘は warning で dekc は 0 で終わるので、ここで落とす。
// 語のプラグインが走らなかったときも落とす。調べずに緑にしないため。
import config from "../dek.toml";

type Lint = {
  ok: boolean;
  diagnostics: { id: string; path?: string; line?: number; message: string }[];
  skipped: { check: string; plugin?: string; reason: string }[];
};

const root = `${import.meta.dir}/..`;
const run = Bun.spawnSync([`${root}/node_modules/.bin/dekc`, "lint", "--json"], {
  cwd: root,
  stderr: "inherit",
});
const lint = JSON.parse(run.stdout.toString()) as Lint;

const failures = [
  ...((config as { plugins?: { words?: unknown } }).plugins?.words
    ? []
    : ["dek.toml に [plugins.words] が無い"]),
  ...lint.skipped
    .filter((skipped) => skipped.check === "plugin")
    .map((skipped) => `プラグイン ${skipped.plugin} が走らなかった: ${skipped.reason}`),
  ...lint.diagnostics
    .filter((found) => found.id.startsWith("WORDS"))
    .map((found) => `${found.path}:${found.line ?? 1}: ${found.id} ${found.message}`),
  ...(lint.ok ? [] : ["dekc lint が失敗した"]),
];

if (failures.length > 0) {
  process.stderr.write(`${failures.join("\n")}\n語の検査で ${failures.length} 件落ちた\n`);
  process.exit(1);
}
process.stdout.write("語の検査: 指摘なし\n");
