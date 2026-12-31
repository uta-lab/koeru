import { useMutation } from "@tanstack/react-query";
import { Suspense, createContext, use, useEffect, type ReactNode } from "react";

import { Breath } from "~/components/breath";
import { graphql } from "~/gql";
import { execute } from "~/lib/graphql/client";
import type { ProjectId, ProjectLease } from "~/lib/graphql/scalars";

const OpenProject = graphql(`
  mutation OpenProject($project: ProjectId!) {
    openProject(input: { project: $project }) {
      outcome {
        __typename
        ... on ProjectOpened {
          lease
        }
        ... on Problem {
          message
        }
      }
    }
  }
`);

/** 開いて、貸与を受け取る。 開けなかった理由は投げる。 */
const open = async (id: string): Promise<ProjectLease> => {
  const { openProject } = await execute(OpenProject, { project: id as ProjectId });
  const { outcome } = openProject;
  if (outcome.__typename !== "ProjectOpened") throw new Error(outcome.message);
  return outcome.lease;
};

type Session = {
  /** 指している音源。 */
  id: string | undefined;
  /** 開き終わるまで `null`。 */
  lease: ProjectLease | null;
  failure: Error | null;
};

const SessionContext = createContext<Session>({ id: undefined, lease: null, failure: null });

/**
 * 開いている音源の貸与。 音源を指していないときと、開き終わるまでは `null`。
 *
 * `ProjectGate` の中では `null` にならない。 貸与を変数に取る読みは、そこに置く。
 */
export const useProjectLease = () => use(SessionContext).lease;

/**
 * `id` の音源を開き、貸与を下へ配る。 待ちと失敗は描かない（`ProjectGate` が持つ）。
 *
 * 開くのは読みではなく指示（Mutation）にする（`DEC-582HQC`）。 読みの寿命に載せると、
 * 取り直しのたびに収録の区間が始め直しになる（`REQ-RJ3JMN`）。 走るのは、ここが
 * 付いたときと `id` が替わったときだけ。
 *
 * 置くのは、場をまたいで描かれたままの層。 場の画面ごとに置くと、収録から
 * 曲バンクへ移るたびに開く指示が飛ぶ。
 */
export const ProjectSession = ({
  id,
  children,
}: {
  id: string | undefined;
  children: ReactNode;
}) => {
  const { mutate, reset, data, error, variables } = useMutation({
    mutationFn: open,
    // 続けて音源を移っても、指した順に開く。 追い越すと、最後に指したものと違う
    // 音源が開いたまま残る。
    scope: { id: "open-project" },
  });

  useEffect(() => {
    if (id === undefined) reset();
    else mutate(id);
  }, [id, mutate, reset]);

  // 前に指していた音源の貸与と失敗は渡さない。
  const current = id !== undefined && variables === id;
  return (
    <SessionContext
      value={{ id, lease: current ? (data ?? null) : null, failure: current ? error : null }}
    >
      {children}
    </SessionContext>
  );
};

const Opening = (
  <main className="flex h-full flex-col items-center justify-center p-8">
    <p role="status" className="flex items-center gap-2 text-sm text-slate-11">
      <Breath size="sm" />
      開いています
    </p>
  </main>
);

/**
 * 音源が開くまで、中身を描かない。 台帳を読む子が先に走ると `app.no_project` を受ける。
 *
 * 開けなかった失敗はここで投げ、経路の受け口が受ける。
 *
 * 音源を指していなければ、待たずに中身を出す。 殻を先に出す段階（prerender）と、
 * 音源を選ぶ前の画面（新しい音源、設定）がそれにあたる。
 */
export const ProjectGate = ({
  fallback = Opening,
  children,
}: {
  /** 待つあいだに出すもの。 */
  fallback?: ReactNode;
  children: ReactNode;
}) => {
  const { id, lease, failure } = use(SessionContext);
  if (id === undefined) return <>{children}</>;
  if (failure !== null) throw failure;
  if (lease === null) return <>{fallback}</>;
  return <Suspense fallback={fallback}>{children}</Suspense>;
};
