/*
 * story 用の、音源を開く指示の答え。
 *
 * `ProjectSession` を含む story は、これを呼ばないと開き終わらない
 * （`~/lib/graphql/bridge.mock` の既定は「待ち続ける」）。
 */
import { OpenProjectDocument } from "~/gql/graphql";
import { on } from "~/lib/graphql/bridge.mock";
import type { ProjectLease } from "~/lib/graphql/scalars";

/** 開けたときに配る貸与。 音源ごとに違う値にする。 */
export const leaseOf = (project: string) => `lease-of-${project}` as ProjectLease;

export const 開ける = () => {
  on(OpenProjectDocument).respond(({ project }) => ({
    openProject: { outcome: { __typename: "ProjectOpened", lease: leaseOf(project) } },
  }));
};

/** 開く指示を送った回数。 */
export const 開いた回数 = () => on(OpenProjectDocument).sent().length;
