import {
  useMutation,
  usePrefetchQuery,
  useQuery,
  useQueryClient,
  useSuspenseQueries,
} from "@tanstack/react-query";
import { useNavigate, useSearch } from "@tanstack/react-router";
import { useState } from "react";

import { Breath } from "~/components/breath";
import { Button } from "~/components/button";
import { Card } from "~/components/card";
import { ProjectGate, ProjectSession, useProjectLease } from "~/components/project-gate";
import { ReviewEntry } from "~/components/review-entry";
import { TakeGenerations } from "~/components/take-generations";
import { TakeValues } from "~/components/take-values";
import { TakeWaveform } from "~/components/take-waveform";
import type { VoiceTab } from "~/components/voice-header";
import { newOperationId } from "~/lib/graphql/client";
import type { BoundarySlot } from "~/gql/graphql";
import type { EntryId, OperationId, ProjectLease, RowId, TakeId } from "~/lib/graphql/scalars";
import { errorMessage } from "~/lib/ipc";
import { auditionTake, playTake, stopPlayback } from "~/lib/playback";
import { ledgerKey } from "~/lib/queries";
import { adoptTake, rowsQuery } from "~/lib/recording";
import {
  confirmEntry,
  type Cut,
  cutsQuery,
  requestRetake,
  revertBoundary,
  reviewQueueQuery,
  reviewSummaryQuery,
} from "~/lib/review";
import { useScreenFocus } from "~/lib/use-screen-focus";

/**
 * 歌わせる高さ（MIDI）。
 *
 * 「そのまま」を持たない。 素の「歌わせる」が C4 で鳴らすので、
 * **同じ行に同じことをする的が2つ並んでいた**（しかも隣に、別の意味の
 * 「そのまま聴く」がいた）。**踏んだ。** ここは C4 から離す高さだけを置く。
 */
const PITCHES = [
  { midi: 55, label: "低く" },
  { midi: 67, label: "高く" },
] as const;

/** 素の「歌わせる」で鳴らす高さ（MIDI）。C4。 */
const BASE_MIDI = 60;

/** 試唱の長さ（ミリ秒）。 */
const PREVIEW_LENGTH_MS = 800;

/**
 * 録った回（`DEC-M2SG2E`）。
 *
 * 詳細の主語はテイク。 収録は行、原音設定は音、進捗も音と、3つの面が
 * 違う単位で同じ音源を語る。テイクを主語に置くと、**1回の録音から取れた音が
 * 波形1枚の上に並ぶ**——単位どうしの関係が同じ絵の中に入る。
 *
 * 2軸で動く。 左が録った回（テイク間）、波形の下が音（単位間）。
 *
 * 原音設定に独立した面を与えない。 ここを開けばそこにある——
 * 工程としての「原音設定をする」がナビゲーションの単位から消える。
 */
export const TakeScreen = () => {
  const navigate = useNavigate();
  const { id, row, from } = useSearch({ from: "/take" });

  if (id === undefined || row === undefined) {
    return (
      <main className="mx-auto flex h-full max-w-2xl flex-col items-center justify-center gap-3 p-8">
        <p className="text-sm text-slate-11">どの回を開くかが分かりませんでした。</p>
        <Button variant="primary" onClick={() => navigate({ to: "/" })}>
          声へ戻る
        </Button>
      </main>
    );
  }

  const opening = (
    <main
      role="status"
      className="mx-auto flex h-full max-w-2xl flex-col items-center justify-center gap-3 p-8 text-slate-11"
    >
      <Breath />
      <p className="text-sm text-slate-11">開いています</p>
    </main>
  );
  return (
    <ProjectSession id={id}>
      <ProjectGate fallback={opening}>
        <OpenTake id={id} rowId={row} from={from ?? "sound"} />
      </ProjectGate>
    </ProjectSession>
  );
};

type OpenTakeProps = { id: string; rowId: string; from: VoiceTab };

/** 開いた音源の貸与を受け取って、面を組む。 `ProjectGate` の中なので、貸与は必ずある。 */
const OpenTake = (props: OpenTakeProps) => {
  const lease = useProjectLease();
  return lease === null ? null : <TakeBody {...props} lease={lease} />;
};

const TakeBody = ({ id, lease, rowId, from }: OpenTakeProps & { lease: ProjectLease }) => {
  const navigate = useNavigate();
  const heading = useScreenFocus();
  const queryClient = useQueryClient();

  /*
   * 確認は、読めなくても録った回を聴いて選べるので、面を止めずに理由だけを出す。
   * 取り始めるのは下の読みと同時。
   */
  usePrefetchQuery(reviewQueueQuery(lease));
  const { data: queue, error: unreviewed } = useQuery(reviewQueueQuery(lease));

  const [
    {
      data: { items: rows },
    },
    { data: summary },
  ] = useSuspenseQueries({ queries: [rowsQuery(lease), reviewSummaryQuery(lease)] });

  const row = rows.find((r) => r.id === rowId) ?? null;
  const takes = row?.takes.items ?? [];
  const adopted = row?.adoptedTake ?? null;
  const [shownId, setShownId] = useState<TakeId | null>(adopted);
  const [selected, setSelected] = useState<EntryId | null>(null);
  const [raw, setRaw] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const fail = (e: unknown) => setError(errorMessage(e));

  /*
   * 見せる回。選んでいなければ、採用している回。
   *
   * **最後の回へ落とさない。** 行を移ると `shownId` は空に戻るので、
   * そこで末尾を選ぶと、見出しが「2 回目を使っています」と言いながら
   * 波形と試唱は3回目、という食い違いが出る（採用を古い回へ戻した行）。
   */
  const shown =
    takes.find((t) => t.id === shownId) ??
    takes.find((t) => t.id === adopted) ??
    takes.at(-1) ??
    null;

  /*
   * 重ねる目盛りは `useQuery` のまま。
   *
   * 取れなくても波形は読める。 中断させると、これを待つあいだ波形が消える。
   */
  const { data: { cuts } = { cuts: [] }, error: uncut } = useQuery({
    ...cutsQuery(lease, shown?.id ?? ("" as TakeId)),
    enabled: shown !== null,
  });

  const unread = uncut ?? unreviewed;
  const shownError = error ?? (unread === null ? null : errorMessage(unread));

  /** いま見ている回が採用中か。確認と編集は採用中の回にしか効かない。 */
  const isAdopted = shown !== null && shown.id === adopted;

  const afterReview = () => queryClient.invalidateQueries({ queryKey: ledgerKey });

  const confirm = useMutation({
    mutationFn: (variables: { operationId: OperationId; take: TakeId; cut: Cut }) =>
      confirmEntry(queryClient, { lease, ...variables }),
    onMutate: () => setError(null),
    onError: fail,
    onSettled: afterReview,
  });

  const revert = useMutation({
    mutationFn: (variables: { operationId: OperationId; entry: EntryId; slot: BoundarySlot }) =>
      revertBoundary({ lease, ...variables }),
    onMutate: () => setError(null),
    onError: fail,
    onSettled: afterReview,
  });

  /*
    録り直しは、状態を戻して収録へ送るところまでで1つ。

    **`requestRetake` だけだと何も録りはじめない。** エントリは `NOT_ESTIMATED`
    へ戻ってキューから消えるので、画面は「確認が済んでいます」と言う——
    録っていないのに済んだことになる。採用の切り替えと同じ経路へ送る。
  */
  const rerecordAndGo = useMutation({
    mutationFn: (variables: { operationId: OperationId; entry: EntryId }) =>
      requestRetake({ lease, ...variables }),
    onMutate: () => setError(null),
    onSuccess: async () => {
      await afterReview();
      await navigate({ to: "/voice", search: { id, tab: "sound", retake: rowId } });
    },
    onError: (e) => {
      fail(e);
      return afterReview();
    },
  });

  const reviewBusy = confirm.isPending || rerecordAndGo.isPending || revert.isPending;

  const adopt = useMutation({
    mutationFn: (variables: { operationId: OperationId; row: RowId; take: TakeId }) =>
      adoptTake(queryClient, { lease, ...variables }),
    onMutate: () => setError(null),
    onError: fail,
    onSettled: () => queryClient.invalidateQueries({ queryKey: ledgerKey }),
  });

  const playRaw = useMutation({
    mutationFn: (take: TakeId) => playTake(queryClient, lease, take),
    onMutate: () => setError(null),
    onError: fail,
  });

  const sing = useMutation({
    mutationFn: ({ take, midi }: { take: TakeId; midi: number }) =>
      auditionTake(queryClient, lease, { take, tone: midi, lengthMs: PREVIEW_LENGTH_MS }),
    onMutate: () => setError(null),
    onError: fail,
  });

  /** 鳴っている音を止める。失敗しても言わない——止まっているのが望みなので。 */
  const stopPreview = useMutation({ mutationFn: () => stopPlayback(queryClient) });

  /** いま見ている音。選ぶ前は、この回から取れた先頭。 */
  const active = cuts.find((cut) => cut.id === selected) ?? cuts[0] ?? null;

  /**
   * いま見ている音の確認（`REQ-2MGP75`）。 確認が済んだものも引ける。
   *
   * 使っていない回を見ているときは、使っている回の同じ音のもの。 確認の的はそのとき
   * 出ないが、済んでいるかは言える。
   */
  const review =
    queue?.find(({ entry }) => entry.row === rowId && entry.target.id === active?.target) ?? null;

  const index = rows.findIndex((r) => r.id === rowId);
  const prev = index > 0 ? rows[index - 1] : undefined;
  const next = index >= 0 ? rows[index + 1] : undefined;
  const goto = (target: string) => {
    setShownId(null);
    setSelected(null);
    // 来た面を持ち続ける。 落とすと、行を移ったあとの「戻る」が音の面へ行く。
    void navigate({ to: "/take", search: { id, row: target, from } });
  };

  if (row === null) {
    return (
      <main className="mx-auto flex h-full max-w-2xl flex-col items-center justify-center gap-3 p-8">
        <p className="text-sm text-slate-11">その行はこの声にありません。</p>
        <Button
          variant="primary"
          onClick={() => navigate({ to: "/voice", search: { id, tab: from } })}
        >
          音へ戻る
        </Button>
      </main>
    );
  }

  return (
    <main className="flex h-full flex-col overflow-hidden">
      <header className="flex h-16 flex-shrink-0 items-center gap-5 border-slate-6 border-b px-8">
        <Button
          variant="ghost"
          onClick={() => navigate({ to: "/voice", search: { id, tab: from } })}
        >
          <svg
            width="16"
            height="16"
            viewBox="0 0 16 16"
            fill="none"
            stroke="currentColor"
            strokeWidth="1.5"
            strokeLinecap="round"
            strokeLinejoin="round"
            aria-hidden="true"
          >
            <path d="M10 3 5 8l5 5" />
          </svg>
          音へ戻る
        </Button>

        <div className="flex items-baseline gap-3">
          <h1
            ref={heading}
            tabIndex={-1}
            className="select-text text-xl font-semibold text-slate-12 outline-none"
          >
            {row.prompt}
          </h1>
          <p className="font-mono text-xs text-slate-11 tabular-nums">
            {/*
              採用が無い行がある。 取りこぼしか途中でやめたかで無効になったテイクは
              `takes` に残るが採用されない（`REQ-H70YXC`）。番号を数えると
              **「1 回のうち 0 回目を使っています」**になっていた。
            */}
            {takes.length === 0
              ? "まだ録っていません"
              : adopted === null
                ? `${takes.length} 回録ったが、まだどれも使っていません`
                : `${takes.length} 回のうち ${takes.findIndex((t) => t.id === adopted) + 1} 回目を使っています`}
          </p>
        </div>

        <div className="ml-auto flex gap-2">
          {prev !== undefined && (
            <Button variant="ghost" size="sm" onClick={() => goto(prev.id)}>
              前の行
            </Button>
          )}
          {next !== undefined && (
            <Button variant="ghost" size="sm" onClick={() => goto(next.id)}>
              次の行
            </Button>
          )}
        </div>
      </header>

      <div className="flex min-h-0 flex-1 gap-8 p-8">
        <div className="w-72 flex-shrink-0 overflow-y-auto">
          <TakeGenerations
            takes={takes}
            adoptedId={adopted}
            shownId={shown?.id ?? null}
            onShow={(takeId) => {
              setShownId(takeId);
              setSelected(null);
            }}
            onAdopt={(take) => adopt.mutate({ operationId: newOperationId(), row: row.id, take })}
            /*
              録り直す行を運ぶ。 ただ戻るだけにしていたので、押した行が
              次に録る行でないときは**何も起きなかった**
              ——戻った先の「録る」は次の行を録りはじめる。
            */
            onRetake={() => {
              void navigate({ to: "/voice", search: { id, tab: "sound", retake: rowId } });
            }}
            busy={adopt.isPending}
          />
        </div>

        <div className="flex min-h-0 flex-1 flex-col gap-5 overflow-y-auto">
          {shown === null ? (
            <Card title="この行">
              <p className="text-sm text-slate-12">まだ録っていません。音の面で録れます。</p>
            </Card>
          ) : (
            <Card title={uncut === null ? `この 1 回から取れた ${cuts.length} 音` : "この 1 回"}>
              <TakeWaveform
                // テイクが変わったら作り直す。描画の途中経過を持ち越さない。
                key={shown.id}
                lease={lease}
                takeId={shown.id}
                durationMs={shown.durationMs}
                cuts={cuts}
                selected={active?.id ?? null}
                onSelect={setSelected}
              />

              {uncut === null && (
                <>
                  <hr className="h-px border-0 bg-slate-6" />

                  <TakeValues
                    cuts={cuts}
                    selected={active?.id ?? null}
                    durationMs={shown.durationMs}
                    raw={raw}
                    onRaw={setRaw}
                    /*
                      固定は、確認の列にある音だけに出す。 使っていない回のものなどは解けず、
                      押せない的を並べることになる。
                    */
                    pinned={active !== null && review?.entry.id === active.id ? active.pinned : []}
                    onRevert={(slot) =>
                      active !== null &&
                      revert.mutate({ operationId: newOperationId(), entry: active.id, slot })
                    }
                    busy={reviewBusy || !isAdopted}
                  />
                </>
              )}

              {/*
                原音設定に独立した面を与えない（`DEC-M2SG2E`）。
                確認はここ、テイクを開いたところにある。
              */}
              {queue !== undefined && uncut === null && (
                <>
                  <hr className="h-px border-0 bg-slate-6" />

                  <ReviewEntry
                    item={review}
                    adopted={isAdopted}
                    individual={summary.mode === "INDIVIDUAL"}
                    onConfirm={() =>
                      active !== null &&
                      confirm.mutate({ operationId: newOperationId(), take: shown.id, cut: active })
                    }
                    onRerecord={() =>
                      active !== null &&
                      rerecordAndGo.mutate({ operationId: newOperationId(), entry: active.id })
                    }
                    busy={reviewBusy}
                  />
                </>
              )}

              <hr className="h-px border-0 bg-slate-6" />

              <div className="flex flex-wrap items-center gap-2">
                <Button
                  variant="primary"
                  onClick={() => sing.mutate({ take: shown.id, midi: BASE_MIDI })}
                  disabled={uncut === null && cuts.length === 0}
                >
                  歌わせる
                </Button>
                <Button variant="secondary" onClick={() => playRaw.mutate(shown.id)}>
                  録った音を聴く
                </Button>
                <Button variant="ghost" onClick={() => stopPreview.mutate()}>
                  止める
                </Button>

                {/*
                  高さは押すたびに鳴るもので、状態ではない。 `Chip` にしない——
                  `aria-pressed` を持つと「いまこの高さが選ばれている」に見える。
                */}
                <span className="ml-auto flex items-center gap-2">
                  <span className="text-xs text-slate-11">別の高さで</span>
                  {PITCHES.map((p) => (
                    <Button
                      key={p.midi}
                      variant="secondary"
                      size="sm"
                      disabled={uncut === null && cuts.length === 0}
                      aria-label={`${p.label}歌わせる`}
                      onClick={() => sing.mutate({ take: shown.id, midi: p.midi })}
                    >
                      {p.label}
                    </Button>
                  ))}
                </span>
              </div>
            </Card>
          )}

          {/*
            まだ決めていないところを、そのまま穴として置く。
            `Q-S4JC9D` が閉じるまで、寄る／引くの段と、境界をつかんでいる
            あいだの描き直しは決めない（`DEC-M2SG2E`）。
            実測前の推測を構造に焼き付けない。
          */}
          <div className="flex flex-col gap-2 rounded-lg border border-slate-11 border-dashed p-5">
            <p className="text-sm font-semibold text-slate-11">ここは、まだ決めていない</p>
            <p className="text-xs text-slate-11">
              寄る／引くの段と、境界をつかんでいるあいだの描き直し。実測が出るまで決めません。
            </p>
          </div>

          {shownError !== null && (
            <p role="alert" className="rounded-lg bg-red-3 px-3 py-2 text-sm text-red-11">
              {shownError}
            </p>
          )}
        </div>
      </div>
    </main>
  );
};
