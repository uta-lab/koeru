import { readFileSync, readdirSync } from "node:fs";

import type { CodegenConfig } from "@graphql-codegen/cli";
import { preset } from "@graphql-codegen/client-preset";

/*
 * 画面の operation から、型と実行の一覧を作る（`DEC-4X2A9Q`）。
 *
 * 正本は canonical SDL と、部品と画面に書いた `graphql(…)`。 `src/gql/` は生成物で、
 * 手で直さない。 作り直すのは `bun run codegen`、古くないかは `check:static` が見る。
 *
 * **整形してから生成する。** 型は文書の文字列の完全一致で引く。 整形が後だと、
 * 文書の空白が変わって型を引けなくなる。
 */

const SCHEMA_DIR = "../../../meta/specs/application/schema";

/*
 * scalar の名前は SDL から取り、`src/lib/graphql/scalars.ts` の同じ名前の型に当てる。
 * SDL に足した scalar の型を書き忘れると、使ったところで型検査が落ちる。
 */
const scalars = Object.fromEntries(
  readdirSync(SCHEMA_DIR)
    .filter((file) => file.endsWith(".graphql"))
    .flatMap((file) => [
      ...readFileSync(`${SCHEMA_DIR}/${file}`, "utf8").matchAll(/^scalar (\w+)/gm),
    ])
    .map(([, name]) => [name, `../lib/graphql/scalars#${name}`]),
);

/*
 * `fragment-masking.ts` だけ、中身の型検査を外す。
 *
 * 生成物が索引の欄を `.` で引いており、`@tsconfig/strictest` の
 * `noPropertyAccessFromIndexSignature` で落ちる。 生成物のために画面全体の設定を
 * 緩めない。 外れるのは本体の検査だけで、輸出する型は使う側に効いたまま。
 */
const client: typeof preset = {
  ...preset,
  buildGeneratesSection: async (options) =>
    (await preset.buildGeneratesSection(options)).map((file) =>
      file.filename.endsWith("fragment-masking.ts")
        ? { ...file, plugins: [{ add: { content: "// @ts-nocheck" } }, ...file.plugins] }
        : file,
    ),
};

const config: CodegenConfig = {
  schema: `${SCHEMA_DIR}/*.graphql`,
  documents: ["src/**/*.{ts,tsx}", "!src/gql/**"],
  generates: {
    "src/gql/": {
      preset: client,
      presetConfig: {
        // 既定の `useFragment` は hook の名前に見えて、react の lint が呼び方を縛る。
        fragmentMasking: { unmaskFunctionName: "getFragmentData" },
        // `persisted-documents.json`（hash → 文書）。 アプリに埋め込み、ここにある
        // operation だけを実行する（`koeru-app` の `graphql.rs`）。
        persistedDocuments: { hashAlgorithm: "sha256" },
      },
      config: {
        documentMode: "string",
        strictScalars: true,
        useTypeImports: true,
        scalars,
      },
    },
  },
};

export default config;
