import { existsSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";

/*
 * Storybook が読む story の範囲。 安定（stable）と workbench の2つがある。
 *
 * 安定は試作（`src/experiments/`）を含まない。 検査（`bun run test`）が当たるのはこちら。
 * workbench は、安定に加えて、名指しした問い1つの試作を読む。 決まりは
 * `src/experiments/README.md`。
 */
export const storyGlobs = (question: string | undefined): string[] => {
  // `src` 直下と下の階層を1つの形にまとめる。 分けると、直下に story が無いあいだ
  // Storybook が毎回「見つからない」と警告する。
  const stable = ["../src/{*,!(experiments)/**/*}.story.tsx"];
  if (question === undefined || question === "") return stable;

  if (!/^Q-[0-9A-HJKMNP-TV-Z]{6}$/.test(question)) {
    throw new Error(`KOERU_WORKBENCH は問いの ID（Q- で始まる）: ${question}`);
  }
  // 打ち間違えると、安定だけが立って、試作が無いように見える。
  // 試作の場所を `new URL` に書かない。 境界の検査が、依存先として読んで落とす。
  const src = fileURLToPath(new URL("../src", import.meta.url));
  if (!existsSync(join(src, "experiments", question))) {
    throw new Error(`src/experiments/${question}/ が無い`);
  }
  return [...stable, `../src/experiments/${question}/**/*.story.tsx`];
};
