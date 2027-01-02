/*
 * 試作の境界の検査が、引き方のどれでも落ちること。 実装計画の 8.2
 * 「production imports experiment → fail」の試験。
 */
import { mkdirSync, mkdtempSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { normalizeStories } from "storybook/internal/common";
import { afterEach, describe, expect, test } from "vite-plus/test";

import { storyGlobs } from "../.storybook/stories";
import { scanExperimentImports } from "./experiment-boundary";

const EXPERIMENT = "src/experiments/Q-000000/idea.tsx";

const BASE: Record<string, string> = {
  "tsconfig.app.json": `{
    // 注釈と、文字列の中の記号を混ぜる。
    "include": ["src/**/*.ts"],
    "compilerOptions": { "paths": { "~/*": ["./src/*"] } }
  }`,
  [EXPERIMENT]: `export const Idea = () => null;\nexport type Shape = { a: string };\n`,
  "src/lib/used.ts": `export const used = 1;\n`,
};

let roots: string[] = [];

afterEach(() => {
  for (const root of roots) rmSync(root, { recursive: true, force: true });
  roots = [];
});

const tree = (files: Record<string, string>): string => {
  const root = mkdtempSync(join(tmpdir(), "koeru-boundary-"));
  roots.push(root);
  for (const [path, text] of Object.entries({ ...BASE, ...files })) {
    mkdirSync(dirname(join(root, path)), { recursive: true });
    writeFileSync(join(root, path), text);
  }
  return root;
};

const violations = (files: Record<string, string>) =>
  scanExperimentImports(tree(files)).violations.map((v) => `${v.file}:${v.line} ${v.specifier}`);

const FILE = "src/screens/record/index.tsx";

describe("製品のコードが試作を引くと落ちる", () => {
  test.each([
    ["相対パス", `import { Idea } from "../../experiments/Q-000000/idea";`],
    ["拡張子つきの相対パス", `import { Idea } from "../../experiments/Q-000000/idea.tsx";`],
    ["ディレクトリ", `import * as all from "../../experiments";`],
    ["別名", `import { Idea } from "~/experiments/Q-000000/idea";`],
    ["回り道した別名", `import { Idea } from "~/lib/../experiments/Q-000000/idea";`],
    ["根からのパス", `import { Idea } from "/src/experiments/Q-000000/idea";`],
    ["知らない別名", `import { Idea } from "@lab/experiments/idea";`],
    ["読み方の指定つき", `import raw from "~/experiments/Q-000000/idea.tsx?raw";`],
    ["副作用だけ", `import "~/experiments/Q-000000/idea";`],
    ["型だけ", `import type { Shape } from "~/experiments/Q-000000/idea";`],
    ["型の中の import", `export type S = import("~/experiments/Q-000000/idea").Shape;`],
    ["動的な import", `export const load = () => import("~/experiments/Q-000000/idea");`],
    ["動的な import（テンプレート）", "export const load = () => import(`../../experiments/x`);"],
    ["require", `export const a = require("~/experiments/Q-000000/idea");`],
    ["再 export", `export { Idea } from "~/experiments/Q-000000/idea";`],
    ["まとめた再 export", `export * from "~/experiments/Q-000000/idea";`],
    ["型の再 export", `export type { Shape } from "~/experiments/Q-000000/idea";`],
    ["URL", `export const u = new URL("../../experiments/Q-000000/idea.tsx", import.meta.url);`],
  ])("%s", (_, line) => {
    expect(violations({ [FILE]: `// 1行目\n${line}\n` })).toHaveLength(1);
  });

  test.each([
    ["行き先が変数", `export const load = (p: string) => import(p);`],
    ["行き先の頭が変数", "export const load = (p: string) => import(`${p}/idea`);"],
    ["届きうるテンプレート", "export const load = (p: string) => import(`../../${p}.tsx`);"],
    ["届きうる glob", `export const all = import.meta.glob("../../**/*.tsx");`],
    ["glob の配列", `export const all = import.meta.glob(["~/experiments/*/*.tsx"]);`],
  ])("読めないものは落とす: %s", (_, line) => {
    expect(violations({ [FILE]: `${line}\n` })).toHaveLength(1);
  });

  test("CSS の @import", () => {
    expect(
      violations({
        "src/styles/globals.css": `/* @import "../experiments/note.css"; */\n@import "../experiments/Q-000000/a.css";\n`,
      }),
    ).toEqual(["src/styles/globals.css:2 ../experiments/Q-000000/a.css"]);
  });

  test("安定した story", () => {
    expect(
      violations({
        "src/screens/record/record.story.tsx": `import { Idea } from "~/experiments/Q-000000/idea";\n`,
      }),
    ).toEqual(["src/screens/record/record.story.tsx:1 ~/experiments/Q-000000/idea"]);
  });

  test("間に再 export を挟むと、挟んだ所が落ちる", () => {
    expect(
      violations({
        [FILE]: `import { Idea } from "~/lib/barrel";\n`,
        "src/lib/barrel.ts": `export { Idea } from "~/experiments/Q-000000/idea";\n`,
      }),
    ).toEqual(["src/lib/barrel.ts:1 ~/experiments/Q-000000/idea"]);
  });

  test("UI の外のファイルを挟んでも落ちる", () => {
    // 木の外に置くので、UI の根を一段下げる。
    const outer = tree({
      "ui/tsconfig.app.json": BASE["tsconfig.app.json"] ?? "",
      "ui/src/lib/a.ts": `export * from "../../../shared";\n`,
      "shared.ts": `export * from "./ui/src/experiments/Q-000000/idea";\n`,
    });
    expect(scanExperimentImports(join(outer, "ui")).violations.map((v) => v.file)).toEqual([
      "../shared.ts",
    ]);
  });

  test("試作を指すリンク", () => {
    const root = tree({});
    symlinkSync(join(root, EXPERIMENT), join(root, "src/lib/linked.tsx"));
    expect(scanExperimentImports(root).violations.map((v) => v.file)).toEqual([
      "src/lib/linked.tsx",
    ]);
  });
});

describe("落とさないもの", () => {
  test("試作が、製品のコードと別の試作を引く", () => {
    expect(
      violations({
        "src/experiments/Q-000000/other.tsx": `import { used } from "~/lib/used";\nimport { Idea } from "./idea";\n`,
      }),
    ).toEqual([]);
  });

  test("製品どうし、パッケージ、届かない動的な import", () => {
    const scan = scanExperimentImports(
      tree({
        [FILE]: [
          `import { used } from "~/lib/used";`,
          `import { useState } from "react";`,
          `// import { Idea } from "~/experiments/Q-000000/idea";`,
          `export const text = "~/experiments/Q-000000/idea";`,
          "export const load = (p: string) => import(`./parts/${p}.tsx`);",
          `export const all = import.meta.glob("./parts/*.tsx");`,
        ].join("\n"),
      }),
    );
    expect(scan.violations).toEqual([]);
    expect(scan.files).toBeGreaterThan(1);
  });

  test("構文として読めないファイルは、緑にしない", () => {
    expect(() => violations({ [FILE]: `import {` })).toThrow(/構文として読めない/);
  });
});

describe("story の範囲", () => {
  // Storybook が story を選ぶのと同じ正規表現で見る。
  const matched = (globs: string[], path: string): boolean =>
    normalizeStories(globs, { configDir: "/ui/.storybook", workingDir: "/ui" }).some((s) =>
      s.importPathMatcher.test(path),
    );

  const STABLE = [
    "./src/components/button/button.story.tsx",
    "./src/components/app-shell/sidebar/sidebar.story.tsx",
    "./src/styles/palette.story.tsx",
    "./src/top.story.tsx",
  ];
  const TRIAL = "./src/experiments/Q-000000/deep/idea.story.tsx";

  test("安定は試作を含まず、ほかは全部含む", () => {
    const globs = storyGlobs(undefined);
    for (const path of STABLE) expect(matched(globs, path), path).toBe(true);
    expect(matched(globs, TRIAL)).toBe(false);
    expect(matched(globs, "./src/experiments/idea.story.tsx")).toBe(false);
  });

  test("名指しは問いの ID で、置き場所があるものだけ", () => {
    expect(() => storyGlobs("../components")).toThrow(/問いの ID/);
    expect(() => storyGlobs("Q-ZZZZZZ")).toThrow(/が無い/);
    expect(storyGlobs("")).toEqual(storyGlobs(undefined));
  });
});
