/*
 * 旧コマンドと GraphQL の呼び出しを、問い合わせと指示の口に閉じ込める（`DEC-FKB574`）。
 *
 * 見るのは1つだけ。 `api.…()`、`execute()`、`execute` を包んだ `~/lib` の関数に `.then` / `.catch` / `.finally` を
 * 繋いでいないか。繋いでいたら、その場で「走っている最中か」「結果」
 * 「失敗した」を state で持ち直しているということで、どれか1つを
 * 消し忘れる形になる——成功したのに前の赤字が残る、という不具合が実際に出た。
 *
 * `queryFn` と `mutationFn` の中では繋がない。 約束をそのまま返せばよく、
 * 状態は TanStack Query が持つ。だから「繋いでいる＝手で持ち直している」で
 * ほぼ言い切れて、構文木を組まずに見つけられる。
 *
 * `await` は見ない。 順序が要る手続き（収録の状態機械）は `await` で書くのが
 * 自然で、そこは state を持ち直していない。
 */
import { LEGACY_CALLERS, PRIVATE_HOOK_IMPORTERS } from "./import-exemptions";

// `pathname` にしない。空白や非 ASCII が `%20` のまま残る。
const SRC = Bun.fileURLToPath(new URL("../src", import.meta.url));

/** 繋いでよいもの。理由を書いて足す。 */
const EXEMPT = new Map([
  [
    "src/components/take-waveform/index.tsx",
    "波形の窓。幅を canvas の実測から決めるので、問い合わせの鍵を描画前に作れない",
  ],
]);

/** GraphQL を実行する口。 ここから取り込んだ関数の結果も、`api` と同じに扱う。 */
const CLIENT = "~/lib/graphql/client";

/** `~/lib` のうち、GraphQL を実行する口を取り込んでいるもの。 */
const carriers = new Set([CLIENT]);
for (const rel of new Bun.Glob("lib/*.ts").scanSync({ cwd: SRC })) {
  if (rel.endsWith(".mock.ts")) continue;
  const source = await Bun.file(`${SRC}/${rel}`).text();
  if (source.includes(`from "${CLIENT}"`)) carriers.add(`~/${rel.slice(0, -".ts".length)}`);
}

/** そのファイルが取り込んだ、GraphQL を実行しうる関数の名前。 */
const carried = (source: string): string[] =>
  [...source.matchAll(/import\s*\{([^}]*)\}\s*from\s*"([^"]+)"/g)]
    .filter(([, , from]) => carriers.has(from ?? ""))
    .flatMap(([, names]) => (names ?? "").split(","))
    .map((name) => name.trim())
    .filter((name) => /^[a-z]\w*$/.test(name));

/** `api.name(` の引数を閉じる位置を返す。 */
const closeOf = (text: string, open: number): number => {
  let depth = 0;
  for (let i = open; i < text.length; i += 1) {
    const c = text[i];
    if (c === "(") depth += 1;
    else if (c === ")") {
      depth -= 1;
      if (depth === 0) return i;
    }
  }
  return -1;
};

const files = [...new Bun.Glob("**/*.{ts,tsx}").scanSync({ cwd: SRC })]
  .filter((f) => !f.endsWith(".story.tsx"))
  // 境界そのものと、story 用の差し替えは対象外。
  .filter((f) => !/^lib\/(ipc|host)(\.mock)?\.ts$/.test(f))
  .sort();

const found: string[] = [];
let scanned = 0;

for (const rel of files) {
  const path = `src/${rel}`;
  const source = await Bun.file(`${SRC}/${rel}`).text();
  const names = carried(source);
  if (names.length === 0 && !/\b(api|host)\s*\./.test(source)) continue;
  scanned += 1;
  if (EXEMPT.has(path)) continue;

  // `api.foo(` と、改行で折り返した `api\n  .foo(` の両方。 `host`（`~/lib/host`）も同じに見る。
  const calls = ["(?:api|host)\\s*\\.\\s*[a-zA-Z]\\w*", ...names].join("|");
  for (const m of source.matchAll(new RegExp(`(?<![\\w.])(${calls})\\s*\\(`, "g"))) {
    const open = m.index + m[0].length - 1;
    const close = closeOf(source, open);
    if (close < 0) continue;
    const after = source.slice(close + 1).match(/^\s*\.\s*(then|catch|finally)\b/);
    if (after === null) continue;
    const line = source.slice(0, m.index).split("\n").length;
    found.push(`${path}:${line}  ${m[1]?.replaceAll(/\s/g, "")} … .${after[1]}`);
  }
}

console.log(`── ipc ── \`api\` か GraphQL を呼ぶファイル ${scanned} 件 / 免除 ${EXEMPT.size} 件`);

// 走査の先や `CLIENT` の綴りが変わると、1つも見ずに通る（`DEC-60V7MK`）。
if (scanned <= EXEMPT.size) {
  console.error("\n呼び出すファイルが見つからない。 読み方が壊れていないか。");
  process.exit(1);
}

/** もう当てはまらないのに、取り込みの境界を外してあるファイル。 */
const stale: string[] = [];
for (const [paths, still] of [
  [LEGACY_CALLERS, /import\s*\{[^}]*\bapi\b[^}]*\}\s*from\s*"[^"]*\/ipc"/],
  [PRIVATE_HOOK_IMPORTERS, /from\s*"(~\/components|\.\.)\/[^/"]+\/use-/],
] as const) {
  for (const path of paths) {
    const file = Bun.file(`${SRC}/../${path}`);
    if (!(await file.exists()) || !still.test(await file.text())) stale.push(path);
  }
}
if (stale.length > 0) {
  console.error("\n`import-exemptions.ts` に、もう要らない行がある。");
  for (const path of stale) console.error(`  NG  ${path}`);
  process.exit(1);
}

if (found.length > 0) {
  console.error(`\n呼び出しに約束を繋いでいる箇所が ${found.length} 件。`);
  for (const f of found) console.error(`  NG  ${f}`);
  console.error(
    "\n押して走るものは `useMutation`、読みは `~/lib/queries` へ。" +
      "\nどちらでもないなら EXEMPT へ理由つきで足す。",
  );
  process.exit(1);
}
console.log("\n呼び出しはすべて問い合わせと指示の口を通っている。");
