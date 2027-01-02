/*
 * host の口と GraphQL の呼び出しを、問い合わせと指示の口に閉じ込める（`DEC-FKB574`）。
 *
 * 見るのは1つだけ。 `host.…()`、`execute()`、`execute` を包んだ `~/lib` の関数に `.then` / `.catch` / `.finally` を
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
// `pathname` にしない。空白や非 ASCII が `%20` のまま残る。
const SRC = Bun.fileURLToPath(new URL("../src", import.meta.url));

/** 繋いでよいもの。理由を書いて足す。 */
const EXEMPT = new Map([
  [
    "src/components/take-waveform/index.tsx",
    "波形の窓。幅を canvas の実測から決めるので、問い合わせの鍵を描画前に作れない",
  ],
]);

/** GraphQL を実行する口。 ここから取り込んだ関数の結果も、`host` と同じに扱う。 */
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

/** `host.name(` の引数を閉じる位置を返す。 */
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

/** `host.…()` か `names` の呼び出しに、約束を繋いでいる所。 */
const chained = (source: string, names: string[]): { at: number; call: string }[] => {
  // `host.foo(` と、改行で折り返した `host\n  .foo(` の両方。
  const calls = ["host\\s*\\.\\s*[a-zA-Z]\\w*", ...names].join("|");
  return [...source.matchAll(new RegExp(`(?<![\\w.])(${calls})\\s*\\(`, "g"))].flatMap((m) => {
    const close = closeOf(source, m.index + m[0].length - 1);
    if (close < 0) return [];
    const after = source.slice(close + 1).match(/^\s*\.\s*(then|catch|finally)\b/);
    if (after === null) return [];
    return [{ at: m.index, call: `${m[1]?.replaceAll(/\s/g, "")} … .${after[1]}` }];
  });
};

/*
 * 読み方そのものを先に試す。 読み方が壊れると、下は「繋いでいる所は無い」と言って通る。
 */
const sample = `import { execute } from "${CLIENT}";
host.reveal(a(1)).then(x);
host
  .reveal()
  .catch(x);
execute(Doc, { a }).finally(x);
await host.reveal();
ghost.reveal().then(x);`;
const seen = chained(sample, carried(sample)).map(({ call }) => call);
const expected = ["host.reveal … .then", "host.reveal … .catch", "execute … .finally"];
if (seen.join("|") !== expected.join("|")) {
  console.error(`読み方が壊れている。 見つけたもの: ${seen.join("、") || "無し"}`);
  process.exit(1);
}

const files = [...new Bun.Glob("**/*.{ts,tsx}").scanSync({ cwd: SRC })]
  .filter((f) => !f.endsWith(".story.tsx"))
  // 境界そのものと、story 用の差し替えは対象外。
  .filter((f) => !/^lib\/host(\.mock)?\.ts$/.test(f))
  .sort();

const found: string[] = [];
let hosts = 0;
let graphqls = 0;

for (const rel of files) {
  const path = `src/${rel}`;
  const source = await Bun.file(`${SRC}/${rel}`).text();
  const names = carried(source);
  if (/\bhost\s*\./.test(source)) hosts += 1;
  if (names.length > 0) graphqls += 1;
  if (EXEMPT.has(path)) continue;

  for (const { at, call } of chained(source, names)) {
    found.push(`${path}:${source.slice(0, at).split("\n").length}  ${call}`);
  }
}

console.log(
  `── ipc ── \`host\` を呼ぶファイル ${hosts} 件 / GraphQL を呼ぶファイル ${graphqls} 件 / 免除 ${EXEMPT.size} 件`,
);

// どちらも画面が使っている。 0 件は、置き場所か取り込み方が変わって読めていない。
if (hosts === 0 || graphqls === 0) {
  console.error("\n呼ぶファイルを1つも見つけられない口がある。 この検査の読み方を直す。");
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
