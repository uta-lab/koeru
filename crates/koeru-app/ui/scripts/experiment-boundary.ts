/*
 * 試作（`src/experiments/`）を、試作の外から引いていないかを見る。
 *
 * 試作は枝の中だけのもので、main へ入る前に消える。 製品のコードや安定した story が引くと、
 * 試作が消せなくなる。 決まりは `src/experiments/README.md`。
 *
 * 試作の外にあるファイルすべての、直接の依存先を見る。 間に `export … from` を挟んでも、
 * 挟んだファイルがその直接の依存先を持つので、落ちる。
 *
 * 型だけの依存（`import type`）も落とす。 試作を消すと型検査が壊れる。
 *
 * Node の API だけを使う。 試験（`vp test`）は Bun ではなく Node で走る。
 */
import { existsSync, readdirSync, readFileSync, realpathSync, statSync } from "node:fs";
import { dirname, isAbsolute, join, relative, resolve, sep } from "node:path";
import { parseSync } from "vite-plus";

/** 試作の置き場所。 UI の根からの相対。 */
export const EXPERIMENTS_DIR = "src/experiments";

export type Violation = {
  /** UI の根からの相対。 */
  file: string;
  line: number;
  specifier: string;
  reason: string;
};

export type Scan = {
  /** 依存先を読んだファイルの数。 0 なら、何も見ていない。 */
  files: number;
  violations: Violation[];
};

const CODE = /\.(?:[cm]?[jt]sx?)$/;
const SOURCE = /\.(?:[cm]?[jt]sx?|css)$/;
/** 生成物と取ってきたもの。 走査の起点にしない。 */
const SKIPPED = new Set(["node_modules", "dist", ".output", "storybook-static", ".tanstack"]);
const EXTENSIONS = [".ts", ".tsx", ".js", ".jsx", ".mjs", ".cjs", ".mts", ".cts", ".css", ".json"];

const UNREADABLE = "行き先を読めない。 試作を引いていないと言えない";
const EXPERIMENT = "試作を引いている";

/** 依存先1つ。 `specifier` が `null` なら、行き先が文字から読めない。 */
type Dependency = {
  specifier: string | null;
  /** 行き先が後ろで足される（`` `./pages/${name}` `` や glob）。 */
  prefix: boolean;
  /** ソース上の位置。 */
  at: number;
  text: string;
};

type Node = { type?: string; start?: number; end?: number } & Record<string, unknown>;

const isNode = (value: unknown): value is Node =>
  typeof value === "object" && value !== null && !Array.isArray(value);

const literal = (node: unknown): string | null => {
  if (!isNode(node)) return null;
  if (node.type === "Literal" && typeof node["value"] === "string") return node["value"];
  // `import("…")` の型は、版によって行き先を1段包む。
  if (node.type === "TSLiteralType") return literal(node["literal"]);
  return null;
};

/** 書いた式から、行き先を読む。 */
const specifierOf = (node: unknown): Pick<Dependency, "specifier" | "prefix"> => {
  const text = literal(node);
  if (text !== null) return { specifier: text, prefix: false };
  if (isNode(node) && node.type === "TemplateLiteral") {
    const quasis = node["quasis"] as { value: { cooked?: string | null } }[];
    const head = quasis[0]?.value.cooked ?? "";
    if (head !== "") return { specifier: head, prefix: quasis.length > 1 };
  }
  return { specifier: null, prefix: false };
};

const isImportMeta = (node: unknown, property: string): boolean =>
  isNode(node) &&
  node.type === "MemberExpression" &&
  isNode(node["object"]) &&
  node["object"].type === "MetaProperty" &&
  isNode(node["property"]) &&
  node["property"]["name"] === property;

/** `import.meta.glob` の型引数つき（`glob<T>(…)`）も同じ形になる。 */
const isGlob = (callee: unknown): boolean =>
  isImportMeta(callee, "glob") || isImportMeta(callee, "globEager");

const dependenciesOfCode = (file: string, code: string): Dependency[] => {
  const parsed = parseSync(file, code);
  if (parsed.errors.length > 0) {
    throw new Error(`${file} を構文として読めない: ${parsed.errors[0]?.message ?? ""}`);
  }
  const out: Dependency[] = [];
  const add = (node: unknown, found = specifierOf(node)): void => {
    const at = isNode(node) ? (node.start ?? 0) : 0;
    const end = isNode(node) ? (node.end ?? at) : at;
    out.push({ ...found, at, text: found.specifier ?? code.slice(at, end) });
  };

  const visit = (node: unknown): void => {
    if (Array.isArray(node)) {
      for (const child of node) visit(child);
      return;
    }
    if (!isNode(node)) return;
    switch (node.type ?? "") {
      case "ImportDeclaration":
      case "ExportAllDeclaration":
        add(node["source"]);
        break;
      case "ExportNamedDeclaration":
        if (node["source"] != null) add(node["source"]);
        break;
      case "ImportExpression":
        add(node["source"]);
        break;
      case "TSImportType":
        add(node["source"] ?? node["argument"]);
        break;
      case "TSExternalModuleReference":
        add(node["expression"]);
        break;
      case "CallExpression": {
        const callee = node["callee"];
        const [first] = node["arguments"] as unknown[];
        if (isNode(callee) && callee.type === "Identifier" && callee["name"] === "require") {
          add(first);
        } else if (isGlob(callee)) {
          const patterns =
            isNode(first) && first.type === "ArrayExpression"
              ? (first["elements"] as unknown[])
              : [first];
          for (const pattern of patterns) {
            const text = literal(pattern);
            // `!` で始まる pattern は、外すほう。
            if (text?.startsWith("!")) continue;
            add(pattern, { specifier: text, prefix: true });
          }
        }
        break;
      }
      case "NewExpression": {
        const callee = node["callee"];
        const [first, second] = node["arguments"] as unknown[];
        if (isNode(callee) && callee["name"] === "URL" && isImportMeta(second, "url")) {
          // 変数を渡した形は、束ねる側も行き先を辿らない。
          const found = specifierOf(first);
          if (found.specifier !== null) add(first, found);
        }
        break;
      }
      default:
        break;
    }
    for (const [key, child] of Object.entries(node)) {
      if (key !== "type" && typeof child === "object") visit(child);
    }
  };
  visit(parsed.program);
  return out;
};

const dependenciesOfCss = (code: string): Dependency[] => {
  // 注釈の中の例を拾わない。 行の番号が変わらないよう、改行は残す。
  const stripped = code.replaceAll(/\/\*[\s\S]*?\*\//g, (c) => c.replaceAll(/[^\n]/g, " "));
  return [...stripped.matchAll(/@(?:import|reference)\s+(?:url\(\s*)?["']([^"']+)["']/g)].map(
    (m) => ({ specifier: m[1] ?? null, prefix: false, at: m.index, text: m[1] ?? "" }),
  );
};

/** `tsconfig.app.json` の `paths`。 別名の正本はここで、束ねる側の別名も同じ形に揃えてある。 */
const readAliases = (root: string): [string, string][] => {
  const text = readFileSync(join(root, "tsconfig.app.json"), "utf8");
  // 注釈を落とす。 文字列の中の `//` は残す。
  const json = text.replaceAll(
    /("(?:\\.|[^"\\])*")|\/\*[\s\S]*?\*\/|\/\/[^\n]*/g,
    (_, string: string | undefined) => string ?? "",
  );
  const paths = (JSON.parse(json) as { compilerOptions: { paths: Record<string, string[]> } })
    .compilerOptions.paths;
  return Object.entries(paths).flatMap(([from, targets]) =>
    targets.map((to): [string, string] => [from.replace(/\*$/, ""), to.replace(/\*$/, "")]),
  );
};

/** 書いた行き先が指しうる場所。 パッケージの名前なら空。 */
const targetsOf = (
  root: string,
  aliases: [string, string][],
  from: string,
  specifier: string,
): string[] => {
  // `?raw` や `#hash` は、読み方の指定。 先頭の `#` は別名なので残す。
  const path = specifier.replace(/(?<=.)[?#].*$/, "");
  // 末尾の `/` は前方一致の意味を持つので、`resolve` に落とさせない。
  const slash = path.endsWith("/") ? sep : "";
  if (path.startsWith(".")) return [resolve(dirname(from), path) + slash];
  const aliased = aliases
    .filter(([prefix]) => path.startsWith(prefix))
    .map(([prefix, to]) => resolve(root, to, path.slice(prefix.length)) + slash);
  if (aliased.length > 0) return aliased;
  if (isAbsolute(path)) {
    // Vite は `/` 始まりを UI の根から読む。
    return [join(root, path) + slash, path];
  }
  return [];
};

const isWithin = (dir: string, path: string): boolean => path === dir || path.startsWith(dir + sep);

/** 実際に読まれるファイル。 無ければ `null`。 */
const fileOf = (target: string): string | null => {
  const candidates = [
    target,
    ...EXTENSIONS.map((ext) => target + ext),
    // 書いた `.js` が、隣の `.ts` を指すことがある。
    target.replace(/\.js$/, ".ts"),
    target.replace(/\.js$/, ".tsx"),
    ...EXTENSIONS.map((ext) => join(target, `index${ext}`)),
  ];
  const found = candidates.find((c) => existsSync(c) && statSync(c).isFile());
  return found === undefined ? null : realpathSync(found);
};

const sourcesUnder = (dir: string, experiments: string): string[] =>
  readdirSync(dir, { withFileTypes: true }).flatMap((entry) => {
    const path = join(dir, entry.name);
    if (SKIPPED.has(entry.name) || path === experiments) return [];
    if (entry.isDirectory()) return sourcesUnder(path, experiments);
    return SOURCE.test(entry.name) ? [path] : [];
  });

/** `uiRoot` の下を見て、試作の外から試作を引いている所を返す。 */
export const scanExperimentImports = (uiRoot: string): Scan => {
  const root = realpathSync(uiRoot);
  const experiments = join(root, EXPERIMENTS_DIR);
  const realExperiments = existsSync(experiments) ? realpathSync(experiments) : experiments;
  const isExperiment = (path: string): boolean =>
    isWithin(experiments, path) || isWithin(realExperiments, path);
  const aliases = readAliases(root);
  const violations: Violation[] = [];

  // UI の外にあるファイルも、引かれていれば辿る。 そこを経由した再 export を見落とさない。
  const queue = sourcesUnder(root, experiments);
  const seen = new Set(queue);
  for (const file of queue) {
    const real = realpathSync(file);
    const name = relative(root, file).split(sep).join("/");
    if (isExperiment(real)) {
      violations.push({ file: name, line: 1, specifier: name, reason: "試作を指すリンク" });
      continue;
    }
    const code = readFileSync(file, "utf8");
    const dependencies = CODE.test(file) ? dependenciesOfCode(file, code) : dependenciesOfCss(code);

    for (const { specifier, prefix, at, text } of dependencies) {
      const report = (reason: string): void => {
        const line = code.slice(0, at).split("\n").length;
        violations.push({ file: name, line, specifier: text, reason });
      };
      if (specifier === null) {
        report(UNREADABLE);
        continue;
      }
      // glob は、記号の手前までが読める分。
      const readable = prefix ? (specifier.split(/[*?{[(]/)[0] ?? "") : specifier;
      const targets = targetsOf(root, aliases, file, readable);
      if (targets.length === 0) {
        // 知らない別名でも、名前に出ていれば落とす。
        if (specifier.split("/").includes("experiments")) report(EXPERIMENT);
        else if (prefix && readable === "") report(UNREADABLE);
        continue;
      }
      if (prefix) {
        // 後ろに何が足されるかは分からない。 届きうるなら落とす。
        const reaches = targets.some(
          (t) => experiments.startsWith(t) || isWithin(experiments, t.replace(/[/\\]$/, "")),
        );
        if (reaches) report(UNREADABLE);
        continue;
      }
      for (const target of targets) {
        const resolved = fileOf(target);
        if (isExperiment(target) || (resolved !== null && isExperiment(resolved))) {
          report(EXPERIMENT);
          break;
        }
        if (
          resolved !== null &&
          !seen.has(resolved) &&
          SOURCE.test(resolved) &&
          !resolved.split(sep).includes("node_modules")
        ) {
          seen.add(resolved);
          queue.push(resolved);
        }
      }
    }
  }
  return { files: seen.size, violations };
};
