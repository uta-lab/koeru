/*
 * story 用の、声の一覧の答え。
 */
import { LibraryDocument, type LibraryQuery } from "~/gql/graphql";
import { on } from "~/lib/graphql/bridge.mock";
import type { ProjectId } from "~/lib/graphql/scalars";

type Voice = {
  covered: number;
  required: number;
  singableSongs: number;
  songsInBank: number;
  rings: { covered: number; total: number }[];
  color: { hue: number; chroma: number; lightness: number } | null;
};

/*
 * fragment の型は、枝を混ぜた1件を作れない。 組み立てた後で答えの型に当てる。
 */

/** 読めた声。 */
export const 声 = (id: string, displayName: string, voice: Voice) => ({
  __typename: "ProjectSummary",
  id: id as ProjectId,
  displayName,
  method: "SINGLE",
  voice: { ...voice, imageColor: null },
});

/** 台帳も名前も読めない声。 */
export const 読めない声 = (id: string) => ({
  __typename: "UnreadableProject",
  id: id as ProjectId,
  unreadableName: null,
  message: "音源の情報を読めない",
});

export const 一覧 = (projects: (ReturnType<typeof 声> | ReturnType<typeof 読めない声>)[]) => {
  on(LibraryDocument).respond(() => ({ library: { projects } }) as unknown as LibraryQuery);
};
