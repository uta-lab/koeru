/*
 * story 用の、枠の読みの答え。
 */
import { SubbanksDocument } from "~/gql/graphql";
import { on } from "~/lib/graphql/bridge.mock";
import type { Revision, SubbankId } from "~/lib/graphql/scalars";
import type { Subbank } from "~/lib/subbanks";

/** story に書く枠。 識別子は素の文字列で書く。 */
export type MockSubbank = Omit<Subbank, "id"> & { id: string };

/** `list` は読むたびに呼ぶので、途中で中身を変えられる。 */
export const 枠を返す = (list: () => readonly MockSubbank[]) => {
  on(SubbanksDocument).respond(() => ({
    project: {
      __typename: "Project",
      revision: "1" as Revision,
      recording: { subbanks: list().map((s) => ({ ...s, id: s.id as SubbankId })) },
    },
  }));
};
