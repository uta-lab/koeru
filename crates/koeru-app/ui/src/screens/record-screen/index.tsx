import { useMutation, useQuery, useQueryClient, useSuspenseQueries } from "@tanstack/react-query";
import { useSearch } from "@tanstack/react-router";
import { Suspense, useState } from "react";

import { ShellToolbarEnd, useSidebarCollapsedWhile } from "~/components/app-shell";
import { Breath } from "~/components/breath";
import { useProjectLease } from "~/components/project-gate";
import { RecordSidebar } from "~/components/record-sidebar";
import { rowItem, songItem } from "~/components/record-sidebar/from-views";
import { RecordStage, type StagePhase } from "~/components/record-stage";
import { RecordToolbar } from "~/components/record-toolbar";
import { TakeSwitch, takeName } from "~/components/take-switch";
import { graphql } from "~/gql";
import type {
  ChooseRecordingOrderMutationVariables,
  RenameTakeMutationVariables,
  SetGuideTempoMutationVariables,
} from "~/gql/graphql";
import { graphqlQuery, newOperationId } from "~/lib/graphql/client";
import type {
  DeviceId,
  OperationId,
  ProjectLease,
  RowId,
  SubbankId,
  TakeId,
} from "~/lib/graphql/scalars";
import { ensureInput, inputDevicesQuery, inputQuery, openInput } from "~/lib/input-lease";
import { api, errorMessage } from "~/lib/ipc";
<<<<<<< HEAD
import { playTake, singing } from "~/lib/playback";
import { ledgerKey, songPlanQuery, songStatusQuery } from "~/lib/queries";
=======
import { ledgerKey } from "~/lib/queries";
>>>>>>> origin/feat/gql-repertoire
import {
  adoptTake,
  chooseRecordingOrder,
  guideQuery,
  pitchQuery,
  progressQuery,
  type RecordingProgress,
  renameTake,
  rowsQuery,
  setGuideTempo,
} from "~/lib/recording";
import { singSong, songPlanQuery } from "~/lib/songs";
import { subbanksQuery } from "~/lib/subbanks";
import { useRecorder } from "~/lib/use-recorder";
import { useScreenFocus } from "~/lib/use-screen-focus";

const RecordScreenDocument = graphql(`
  query RecordScreen($lease: ProjectLease!) {
    project(lease: $lease) {
      __typename
      ... on Project {
        repertoire {
          bank {
            ...RecordSidebar_Song
          }
        }
      }
      ... on Problem {
        message
      }
    }
  }
`);

/**
 * 収録の画面（S04）。 左に曲と行、中央に録る行と波形と F0、ツールバーの右に
 * カバレッジ・録る順・テンポ・マイク。
 *
 * 音源を開くのは外枠（`ProjectSession`）で、ここでは開かない（`REQ-RJ3JMN`）。
 * 開き直すと収録セッションが始め直しになる。
 *
 * 見出しは読み上げのためだけに置く。 どこにいるかはツールバーのパンくずが見せている。
 */
export const RecordScreen = () => {
  const heading = useScreenFocus();
  const { id, subbank, row } = useSearch({ strict: false });
  const lease = useProjectLease();

  const reading = (
    <p role="status" className="m-auto flex items-center gap-2 text-sm text-2">
      <Breath size="sm" />
      読んでいます
    </p>
  );
  return (
    <main className="flex h-full min-h-0">
      <h1 ref={heading} tabIndex={-1} className="sr-only">
        収録
      </h1>
      {id === undefined ? (
        <p className="m-auto text-sm text-2">音源を選ぶと録れます。</p>
      ) : lease === null ? (
        reading
      ) : (
        <Suspense fallback={reading}>
          {/* 音源を替えたら、選んでいた行やマイクを持ち越さない。 */}
          <RecordBody
            key={id}
            lease={lease}
            subbank={(subbank ?? null) as SubbankId | null}
            initialRow={row ?? null}
          />
        </Suspense>
      )}
    </main>
  );
};

type RecordBodyProps = {
  lease: ProjectLease;
  /** 録る枠。 `null` なら全部の枠を通した録る順。 */
  subbank: SubbankId | null;
  /** 開いた直後に中央へ置く行。 原音設定の「録り直す」から来るときに要る。 */
  initialRow: string | null;
};

const RecordBody = ({ lease, subbank, initialRow }: RecordBodyProps) => {
  const queryClient = useQueryClient();

  /*
   * まとめて並行に取る。 `useSuspenseQuery` を並べると直列になる（`EVID-M9YWQK`）。
   */
  const [
    { data: progress },
    {
      data: { items: allRows },
    },
    { data: opened },
    { data: subbanks, isFetching: readingSubbanks },
    { data: devices },
    { data: chosen },
    {
      data: { guideTempo: tempo, autoAdvanceMs: advanceMs },
    },
  ] = useSuspenseQueries({
    queries: [
      progressQuery(lease, subbank),
      rowsQuery(lease),
      graphqlQuery(RecordScreenDocument, { lease }),
      subbanksQuery(lease),
      inputDevicesQuery(),
      inputQuery(lease),
      guideQuery(lease),
    ],
  });
  if (opened.project.__typename !== "Project") throw new Error(opened.project.message);
  const songs = opened.project.repertoire.bank;

  const box = subbank === null ? undefined : subbanks.find((s) => s.id === subbank);
  // 消した枠を指していると一覧が空になるだけで、理由が分からない。 枠を足した直後は
  // 前の一覧が先に出るので、読み終えてから決める。
  if (subbank !== null && box === undefined && !readingSubbanks) {
    throw new Error("指した枠がこの版に無い");
  }

  const [error, setError] = useState<string | null>(null);
  const [status, setStatus] = useState("");
  /**
   * 本人が選んだ行。 `null` なら次に録る行を追う。
   *
   * 追っているあいだは、確定するたびに中央が次の行へ進む。 選んだ行は、
   * 録り直しても動かない——録ったものをその場で確かめられる。
   */
  const [chosenRow, setChosenRow] = useState<string | null>(initialRow);
  /** 目標にしている曲。 */
  const [songId, setSongId] = useState<string | null>(null);
  /**
   * 選んでいるマイク（`REQ-4GQKKD`）。 初期値は Rust から取る。 画面だけで持つと、
   * 別の場から戻るたびに選択が消える。
   */
  const [deviceId, setDeviceId] = useState<DeviceId | undefined>(chosen.chosenDevice ?? undefined);

  const fail = (e: unknown) => setError(errorMessage(e));

  /** 録る前にマイクを開き直す（`REQ-4GQKKD`）。 手順は音源の面と同じ。 */
  const ensureArmed = async () => {
    await ensureInput(queryClient, lease, deviceId, "マイクを選ぶと録れます。");
  };

  /**
   * 確定したら、進み具合を先に書く。 `useRecorder` の無効化だけだと、
   * 取り直しが返るまで数が一拍遅れて動く。
   */
  const onSettled = ({ progress: p }: { progress: RecordingProgress }) => {
    queryClient.setQueryData(progressQuery(lease, subbank).queryKey, p);
  };

  const recorder = useRecorder({
    lease,
    advanceMs,
    onSettled,
    onStatus: setStatus,
    onError: fail,
    onRetry: () => setError(null),
    ensureArmed,
    initiallyRecording: chosen.recording,
    subbank,
    leadInMs: tempo.leadInMs,
    beatMs: tempo.beatMs,
  });

  const phase: StagePhase = recorder.settling
    ? "settling"
    : recorder.recording
      ? "recording"
      : recorder.count !== null
        ? "countdown"
        : "idle";
  const busy = phase !== "idle";
  // 録っているあいだはサイドバーを畳み、中央を広げる。 止めたら本人の開閉へ戻る。
  useSidebarCollapsedWhile(busy);

  /** 枠の行だけ。 並びは台帳のまま。 */
  const rows = subbank === null ? allRows : allRows.filter((r) => r.subbank === subbank);
  /*
   * 目標の曲に要る行（`REQ-WP18MC`）。 その曲を歌うために、あと録る行。 一覧は絞らず、
   * 印を付ける——並びと位置が変わらないので、録っている場所を見失わない（S04）。
   *
   * 読めなくても一覧は成り立つので `useQuery`。 読んでいるあいだは印を付けない。
   */
  const plan = useQuery({ ...songPlanQuery(lease, songId ?? ""), enabled: songId !== null });
  const songRowIds = new Set<string>(
    songId === null ? [] : (plan.data?.rows.map((p) => p.id) ?? []),
  );

  /*
   * 次に録る行は Rust が決める。 枠を指していれば、その枠の録る順の先頭。
   * 指していなければ、版全体の録る順の先頭。 ここで2つ目の規則を書かない。
   */
  const nextRowId = progress.next?.id ?? null;
  const center =
    rows.find((r) => r.id === chosenRow) ?? rows.find((r) => r.id === nextRowId) ?? null;
  const takes = center?.takes.items ?? [];
  const adopted = takes.find((t) => t.id === center?.adoptedTake) ?? null;
  const tone = subbanks.find((s) => s.id === center?.subbank)?.tone.midi ?? null;

  const pitch = useQuery({
    ...pitchQuery(lease, adopted?.id ?? ("" as TakeId)),
    enabled: adopted !== null,
  });

  const invalidate = () => queryClient.invalidateQueries({ queryKey: ledgerKey });

  /** 採用を切り替える（`REQ-TZ67WK`）。 前のテイクへいつでも戻せる。 */
  const adopt = useMutation({
    mutationFn: (variables: { operationId: OperationId; row: RowId; take: TakeId }) =>
      adoptTake(queryClient, { lease, ...variables }),
    onMutate: () => setError(null),
    onError: fail,
    onSettled: invalidate,
  });

  const rename = useMutation({
    mutationFn: (variables: RenameTakeMutationVariables) => renameTake(variables),
    onMutate: () => setError(null),
    onError: fail,
    onSettled: () => void invalidate(),
  });

  /** 録る順を切り替える（`REQ-H7KYYF` の (b)）。可逆。 */
  const switchOrder = useMutation({
    mutationFn: (variables: ChooseRecordingOrderMutationVariables) =>
      chooseRecordingOrder(variables),
    onMutate: () => setError(null),
    onError: fail,
    onSettled: invalidate,
  });

  /** テンポを変える（`DEC-0XVAY6`）。 返ってきた値をそのまま入れる。 */
  const changeTempo = useMutation({
    mutationFn: (variables: SetGuideTempoMutationVariables) => setGuideTempo(variables),
    onMutate: () => setError(null),
    onError: fail,
    onSuccess: (guideTempo) => {
      queryClient.setQueryData(
        guideQuery(lease).queryKey,
        (guide) => guide && { ...guide, guideTempo },
      );
    },
    onSettled: () => void invalidate(),
  });

  /** マイクを替える。 開いて、届いているかを確かめるところまで（`REQ-4GQKKD`）。 */
  const switchDevice = useMutation({
    mutationFn: async (next: DeviceId) => {
      const { input } = await openInput(queryClient, lease, next);
      if (input === null) throw new Error("マイクから音が届いていません。");
    },
    onMutate: (next) => {
      setDeviceId(next);
      setError(null);
    },
    onError: fail,
  });

  const play = useMutation({
    mutationFn: (take: TakeId) => playTake(queryClient, lease, take),
    onMutate: () => setError(null),
    onError: fail,
  });

  /** 曲を歌わせる（`REQ-0QA00K`）。 */
  const sing = useMutation({
<<<<<<< HEAD
    mutationFn: (song: string) => singing(queryClient, api.singSong(song)),
=======
    mutationFn: (song: string) => singSong(lease, song),
>>>>>>> origin/feat/gql-repertoire
    onMutate: () => setError(null),
    onError: fail,
  });

  /**
   * 中央の行を録る。 次に録る行なら、選ぶのを Rust に任せる（`start_take`）。
   * 別の行なら、その行を指して録る（`start_retake`）。
   */
  const record = () => {
    if (center === null) return;
    if (center.id === nextRowId) recorder.start();
    else recorder.retake(center.id);
  };

  const coverage =
    box === undefined
      ? { done: progress.covered, total: progress.required }
      : { done: box.progress.recordedRows, total: box.progress.rows };

  return (
    <>
      <ShellToolbarEnd>
        <RecordToolbar
          coverage={coverage}
          mode={progress.mode}
          onModeChange={(mode) =>
            switchOrder.mutate({ lease, operationId: newOperationId(), mode })
          }
          tempo={tempo}
          onTempoChange={(bpm) => changeTempo.mutate({ lease, operationId: newOperationId(), bpm })}
          devices={devices}
          deviceId={deviceId}
          onDeviceChange={(next) => switchDevice.mutate(next as DeviceId)}
          locked={busy}
          pending={switchOrder.isPending || changeTempo.isPending || switchDevice.isPending}
        />
      </ShellToolbarEnd>

      {/* 状態の変化を支援技術へ通知する（`REQ-E65GR8`）。 */}
      <p aria-live="polite" aria-atomic="true" className="sr-only">
        {status}
      </p>

      <RecordSidebar
        songs={songs.map(songItem)}
        rows={rows.map(rowItem)}
        selectedRowId={center?.id ?? null}
        onSelectRow={setChosenRow}
        selectedSongId={songId}
        songRowIds={songRowIds}
        onSelectSong={setSongId}
        onPlaySong={(song) => sing.mutate(song)}
      />

      <RecordStage
        lease={lease}
        rowText={center?.prompt ?? null}
        aliases={center?.targets.map((t) => t.renderedAlias) ?? []}
        phase={phase}
        count={recorder.count}
        beatMs={tempo.beatMs}
        take={
          adopted === null
            ? null
            : {
                id: adopted.id,
                durationMs: adopted.durationMs,
                name: takeName({ generation: adopted.generation, label: adopted.label ?? null }),
              }
        }
        pitch={adopted === null ? undefined : pitch.data}
        tone={tone}
        ready={deviceId !== undefined}
        takes={
          center !== null && (
            <TakeSwitch
              takes={takes.map((t) => ({
                id: t.id,
                generation: t.generation,
                label: t.label ?? null,
                invalid: t.validity === "INVALIDATED_BY_DROPOUT",
              }))}
              adopted={center.adoptedTake ?? null}
              disabled={busy || adopt.isPending || rename.isPending}
              cannotRecord={deviceId === undefined}
              onAdopt={(take) =>
                adopt.mutate({ operationId: newOperationId(), row: center.id, take })
              }
              onRename={(take, label) =>
                rename.mutate({ lease, operationId: newOperationId(), take, label })
              }
              onNew={record}
            />
          )
        }
        notice={
          error !== null && (
            <p role="alert" className="mt-4 rounded-lg bg-red-3 px-3 py-2 text-sm text-red-11">
              {error}
            </p>
          )
        }
        onRecord={record}
        onStop={recorder.stop}
        onCancel={recorder.cancel}
        onPlay={() => {
          if (adopted !== null) play.mutate(adopted.id);
        }}
      />
    </>
  );
};
