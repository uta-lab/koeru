import { useMutation, useQueryClient, useSuspenseQuery } from "@tanstack/react-query";
import { Link, useNavigate } from "@tanstack/react-router";
import { Suspense, useState } from "react";

import { AppMark } from "~/components/app-mark";
import { Breath } from "~/components/breath";
import { NewVoice } from "~/components/new-voice";
import { VoiceTile } from "~/components/voice-tile";
import { graphql } from "~/gql";
import type { CreateProjectMutationVariables } from "~/gql/graphql";
import { execute, newOperationId } from "~/lib/graphql/client";
import { errorMessage } from "~/lib/ipc";
import { libraryQuery } from "~/lib/library";
import { useScreenFocus } from "~/lib/use-screen-focus";

const CreateProject = graphql(`
  mutation CreateProject(
    $operationId: OperationId!
    $displayName: String!
    $preset: MethodPresetId!
    $tones: [Int!]!
    $rules: FileInput
  ) {
    createProject(
      input: {
        operationId: $operationId
        displayName: $displayName
        preset: $preset
        tones: $tones
        rules: $rules
      }
    ) {
      outcome {
        __typename
        ... on ProjectCreated {
          project {
            id
          }
        }
        ... on Problem {
          message
        }
      }
    }
  }
`);

/**
 * 声の並び（`DEC-M2SG2E`）。
 *
 * 一覧ではなく並び。 UTAU の音源はキャラクターとして記憶されている
 * （`EVID-KSNFA6`）。名前と数字の行に畳むと、その位置に何も座らない。
 *
 * 「作りかけ」の見出しを置かない。 完成しているかどうかは環が言う
 * （`DEC-ZKQGJ0`、`DEC-DC5MGR`）——被覆が満ちた瞬間には必ず完成しているので、
 * 別の印も、完成／未完成で分けた見出しも要らない。
 *
 * 書き出し・公開・作者の語を出さない（`REQ-CWYFK3`）。
 */
export const LibraryScreen = () => {
  const heading = useScreenFocus();
  const [creating, setCreating] = useState(false);

  return (
    <main className="flex h-full flex-col overflow-hidden">
      <header className="flex h-16 flex-shrink-0 items-center gap-5 border-slate-6 border-b px-8">
        <AppMark />
      </header>

      <div className="flex-1 overflow-y-auto p-8">
        <div className="mx-auto flex w-full max-w-288 flex-col gap-8">
          <div className="flex flex-col gap-2">
            <h1
              ref={heading}
              tabIndex={-1}
              className="text-xl font-semibold text-slate-12 outline-none"
            >
              声
            </h1>
            {/* 本文の段で置く。 補助の段（0.75rem）に落としていたので、
                この画面でいちばん小さい字が、製品の言いたいことになっていた。 */}
            <p className="text-sm text-slate-11">録っている途中でも、あなたの声が歌います。</p>
          </div>

          {/*
            並びを先に出す。 中身の取得を待たせない
            （`async-suspense-boundaries`）。まだ何も無い人にとっては、
            待つ意味のあるものが1つも無い画面になる。
          */}
          <Suspense
            fallback={
              <p role="status" className="flex items-center gap-2 py-8 text-sm text-slate-11">
                <Breath size="sm" />
                読み込んでいます
              </p>
            }
          >
            <Gallery creating={creating} onCreating={setCreating} />
            {import.meta.env.DEV && <DraftEntrance />}
          </Suspense>
        </div>
      </div>
    </main>
  );
};

/**
 * 刷新した画面への入口。 開発中だけ出す。
 *
 * 刷新した画面が旧い画面を置き換えたら、この画面ごと消える。
 */
const DraftEntrance = () => {
  const { data } = useSuspenseQuery(libraryQuery());
  return (
    <nav aria-label="作りかけの画面">
      <ul className="flex flex-col gap-2">
        {data.library.projects.map((p) => (
          <li key={p.id}>
            <Link
              to="/voicebank"
              search={{ id: p.id }}
              className="text-sm text-slate-12 underline underline-offset-4"
            >
              {p.__typename === "ProjectSummary" ? p.displayName : p.unreadableName}
              を新しい画面で開く
            </Link>
          </li>
        ))}
        <li>
          <Link to="/new" className="text-sm text-slate-12 underline underline-offset-4">
            新しい画面で音源を作る
          </Link>
        </li>
      </ul>
    </nav>
  );
};

/** 並びと、空いた席。失敗は上の `ErrorBoundary` が受ける。 */
const Gallery = ({
  creating,
  onCreating,
}: {
  creating: boolean;
  onCreating: (v: boolean) => void;
}) => {
  const navigate = useNavigate();
  const queryClient = useQueryClient();
  const { data } = useSuspenseQuery(libraryQuery());

  /**
   * 作って、その場で開く。
   *
   * 一覧の取り直しを待たずに移る。 待たせても、移った先の画面には
   * 一覧が出ていない——見えないものの更新のために足止めしない。
   */
  const create = useMutation({
    mutationFn: async (variables: CreateProjectMutationVariables) => {
      const { createProject } = await execute(CreateProject, variables);
      const { outcome } = createProject;
      if (outcome.__typename !== "ProjectCreated") throw new Error(outcome.message);
      return outcome.project.id;
    },
    onSuccess: async (id) => {
      onCreating(false);
      await navigate({ to: "/voice", search: { id, tab: "sound" } });
    },
    // 作りかけが残ったときも、一覧に席が増える。 待たせずに読み直す。
    onSettled: () => void queryClient.invalidateQueries({ queryKey: libraryQuery().queryKey }),
  });

  if (creating) {
    return (
      <div className="flex justify-center py-8">
        <Suspense
          fallback={
            <p role="status" className="flex items-center gap-2 text-sm text-slate-11">
              <Breath size="sm" />
              読み込んでいます
            </p>
          }
        >
          <NewVoice
            creating={create.isPending}
            onCreate={(displayName, preset, tones, rules) => {
              create.mutate({
                operationId: newOperationId(),
                displayName,
                preset: preset as CreateProjectMutationVariables["preset"],
                tones,
                rules,
              });
            }}
            onClose={() => onCreating(false)}
          />
        </Suspense>
        {create.error !== null && (
          <p role="alert" className="text-sm text-red-11">
            {errorMessage(create.error)}
          </p>
        )}
      </div>
    );
  }

  return (
    <ul className="grid grid-cols-3 gap-8">
      <li>
        {/*
          空いた席。 座っていないことを、そのまま席として置く。
          「まだ何もありません」と書かない——**欠けを不足として書かない**
          （`docs/reports/ux/direction.md`）。

          先頭に置く。 末尾に置いていたので、声が3つを超えると
          席が次の段へ回り、**作りはじめるのにスクロールが要った。**
        */}
        <button
          type="button"
          onClick={() => onCreating(true)}
          className="flex size-full min-h-70 flex-col items-center justify-center gap-3 rounded-xl border border-slate-11 p-5 text-sm text-slate-11 hover:bg-slate-2 hover:text-slate-12"
        >
          <svg
            width="24"
            height="24"
            viewBox="0 0 24 24"
            fill="none"
            stroke="currentColor"
            strokeWidth="1.6"
            strokeLinecap="round"
            aria-hidden="true"
          >
            <path d="M12 5v14M5 12h14" />
          </svg>
          新しく作る
        </button>
      </li>
      {data.library.projects.map((p) => (
        <li key={p.id}>
          <VoiceTile
            project={p}
            onOpen={() => void navigate({ to: "/voice", search: { id: p.id, tab: "sound" } })}
          />
        </li>
      ))}
    </ul>
  );
};
