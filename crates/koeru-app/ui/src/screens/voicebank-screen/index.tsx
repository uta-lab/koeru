import {
  useMutation,
  useQueries,
  useQuery,
  useQueryClient,
  useSuspenseQueries,
} from "@tanstack/react-query";
import { useNavigate, useSearch } from "@tanstack/react-router";
import { Suspense, useEffect, useMemo, useRef, useState } from "react";

import { subbankLabel } from "~/components/app-shell/subbank";
import { Breath } from "~/components/breath";
import { useProjectLease } from "~/components/project-gate";
import { songState } from "~/components/record-sidebar/from-views";
import { type Band, type BandSubbank, SubbankBands } from "~/components/subbank-bands";
import type { ToneSpan } from "~/components/lane-keyboard/geometry";
import { VoiceIdentity } from "~/components/voice-identity";
import { type VoiceSong, VoiceSongs } from "~/components/voice-songs";
import { graphql } from "~/gql";
import type { RenameProjectMutationVariables } from "~/gql/graphql";
import { execute, graphqlQuery, newOperationId } from "~/lib/graphql/client";
import type {
  MethodPresetId,
  OperationId,
  ProjectId,
  ProjectLease,
  Revision,
  SubbankId,
} from "~/lib/graphql/scalars";
import { imageUrl, packageImageQuery, putPackageImage } from "~/lib/distribution";
import { api, errorMessage } from "~/lib/ipc";
import { renameProject } from "~/lib/library";
<<<<<<< HEAD
import { ledgerKey, songPlanQuery, songStatusQuery, voiceStateQuery } from "~/lib/queries";
=======
import { ledgerKey, packageImageQuery } from "~/lib/queries";
>>>>>>> origin/feat/gql-repertoire
import { progressQuery, type RecordingRow, rowsQuery } from "~/lib/recording";
import { singSong, songPlanQuery } from "~/lib/songs";
import { readSubbanks, type Subbank, SubbanksDocument, subbanksQuery } from "~/lib/subbanks";
import { useScreenFocus } from "~/lib/use-screen-focus";
import { type ImageColor, imageColorFromWire, imageColorToWire } from "~/lib/voice-color";

/** 鍵盤で選べる範囲（C1–B7、P4e）。 */
const RANGE: ToneSpan = [24, 107];
/**
 * 開いたときに見せる窓（C3–F5）。 ボードの鍵盤の幅。 鍵は 24px より細くしない
 * （`REQ-JCWB6W`）ので、これより広げると既定の窓の幅で表の横に入り切らない。
 */
const INITIAL_VIEW: ToneSpan = [48, 77];
/** 立ち絵の大きさの上限（バイト）。 `package-image` と同じ。 */
const MAX_PORTRAIT_BYTES = 8 * 1024 * 1024;
/** 枠の操作が済んだ枝。 */
const SUBBANK_DONE = new Set(["SubbankAdded", "SubbankRemoved", "SubbankRevised"]);

/**
 * 音源のページ（S06）。 上に身元、中央にサブバンクの帯、下に歌える曲。
 *
 * 音源を開くのは外枠（`ProjectSession`）で、ここでは開かない（`REQ-RJ3JMN`）。
 *
 * 見出しは音源の名前（`VoiceIdentity` の `h1`）。 画面が変わったら焦点をそこへ移す。
 */
export const VoicebankScreen = () => {
  const { id } = useSearch({ strict: false });
  const lease = useProjectLease();

  const reading = (
    <p role="status" className="flex items-center gap-2 p-10 text-sm text-2">
      <Breath size="sm" />
      読んでいます
    </p>
  );
  return (
    <main className="h-full overflow-y-auto">
      {id === undefined ? (
        <p className="m-auto p-10 text-sm text-2">音源を選ぶと、ここに出ます。</p>
      ) : lease === null ? (
        reading
      ) : (
        <Suspense fallback={reading}>
          {/* 音源を替えたら、窓や鳴らしている曲を持ち越さない。 */}
          <VoicebankBody key={id} id={id} lease={lease} />
        </Suspense>
      )}
    </main>
  );
};

/** 枠を声色ごとの帯へ束ねる。 並びは枠の並び（録る順の既定）で、帯の順は最初に現れた順。 */
const toBands = (subbanks: readonly Subbank[], rows: readonly RecordingRow[]): Band[] => {
  const takes = new Map<string, number>();
  for (const r of rows) {
    takes.set(r.subbank, (takes.get(r.subbank) ?? 0) + r.takes.items.length);
  }

  const bands: Band[] = [];
  for (const s of subbanks) {
    const item: BandSubbank = {
      id: s.id,
      tone: s.tone.midi,
      method: s.method,
      hasTakes: s.hasTakes,
      takes: takes.get(s.id) ?? 0,
      recordedRows: s.progress.recordedRows,
      rows: s.progress.rows,
    };
    const band = bands.find((b) => b.voiceColor === s.voiceColor);
    if (band) band.subbanks.push(item);
    else bands.push({ voiceColor: s.voiceColor, subbanks: [item] });
  }
  return bands;
};

const ChooseImageColor = graphql(`
  mutation ChooseImageColor($lease: ProjectLease!, $operationId: OperationId!, $color: ImageColor) {
    chooseImageColor(input: { lease: $lease, operationId: $operationId, color: $color }) {
      outcome {
        __typename
        ... on Problem {
          message
        }
      }
    }
  }
`);

const VoicebankDocument = graphql(`
  query Voicebank($lease: ProjectLease!) {
    project(lease: $lease) {
      __typename
      ... on Project {
        displayName
        voice {
          color {
            hue
            chroma
            lightness
          }
          imageColor
          songsInBank
          singableSongs
        }
        repertoire {
          bank {
            id
            title
            singability
            range {
              low {
                name
              }
              high {
                name
              }
            }
            coverage {
              missingRows
            }
            key {
              rescuingTone {
                name
              }
            }
          }
        }
      }
      ... on Problem {
        message
      }
    }
  }
`);

const AddSubbank = graphql(`
  mutation AddSubbank(
    $lease: ProjectLease!
    $operationId: OperationId!
    $voiceColor: String
    $preset: MethodPresetId!
    $tone: Int!
  ) {
    addSubbank(
      input: {
        lease: $lease
        operationId: $operationId
        voiceColor: $voiceColor
        preset: $preset
        tone: $tone
      }
    ) {
      outcome {
        __typename
        ... on Problem {
          message
        }
      }
    }
  }
`);

const ReviseSubbank = graphql(`
  mutation ReviseSubbank(
    $lease: ProjectLease!
    $operationId: OperationId!
    $baseRevision: Revision!
    $subbank: SubbankId!
    $voiceColor: String
    $clearVoiceColor: Boolean
    $preset: MethodPresetId
  ) {
    reviseSubbank(
      input: {
        lease: $lease
        operationId: $operationId
        baseRevision: $baseRevision
        subbank: $subbank
        voiceColor: $voiceColor
        clearVoiceColor: $clearVoiceColor
        preset: $preset
      }
    ) {
      receipt {
        revision
      }
      outcome {
        __typename
        ... on Problem {
          message
        }
        ... on RevisionConflict {
          code
          actual
        }
      }
    }
  }
`);

const RemoveSubbank = graphql(`
  mutation RemoveSubbank(
    $lease: ProjectLease!
    $operationId: OperationId!
    $baseRevision: Revision!
    $subbank: SubbankId!
    $acknowledgedTakes: Int!
  ) {
    removeSubbank(
      input: {
        lease: $lease
        operationId: $operationId
        baseRevision: $baseRevision
        subbank: $subbank
        acknowledgedTakes: $acknowledgedTakes
      }
    ) {
      outcome {
        __typename
        ... on Problem {
          message
        }
        ... on RevisionConflict {
          code
          actual
        }
      }
    }
  }
`);

/**
 * 今の版。 付け替えと削除はこれを `baseRevision` にする。
 *
 * 画面の読みの版は使わない。 枠と関係の無い書き込み（入力の選択など）でも版は進み、
 * 読み直しが起きないまま押すと、中身が同じでも衝突で断られる。 消えるテイクの数は
 * `acknowledgedTakes` が照らす。
 */
const currentRevision = async (lease: ProjectLease) =>
  readSubbanks(await execute(SubbanksDocument, { lease })).revision;

type Intent = { operationId: OperationId; baseRevision: Revision };

/**
 * 版が古いと断られたら、返ってきた版と新しい `operationId` で1回だけ送り直す。
 *
 * 版の読みは書き込みのロックを待たないので、テイクの確定中に押すと、待つあいだに版が進む。
 * `subbank.takes_changed` は送り直さない。 本人に示したテイク数と違う。
 */
const onCurrentRevision = async <
  T extends { outcome: { __typename: string; code?: string; actual?: Revision } },
>(
  intent: Intent,
  send: (intent: Intent) => Promise<T>,
) => {
  const first = await send(intent);
  const { code, actual } = first.outcome;
  if (code !== "project.revision_conflict" || actual === undefined) return first;
  return send({ operationId: newOperationId(), baseRevision: actual });
};

/** 枠の名乗り（声色と音階。 「Normal A3」）。 歌えない曲の「どの枠の」に使う。 */
const whereLabel = (s: Subbank) =>
  [s.voiceColor, s.tone.name].filter((p) => p !== null && p !== "").join(" ");

const VoicebankBody = ({ id, lease }: { id: string; lease: ProjectLease }) => {
  const heading = useScreenFocus();
  const navigate = useNavigate();
  const queryClient = useQueryClient();

  /*
   * まとめて並行に取る。 `useSuspenseQuery` を並べると直列になる（`EVID-M9YWQK`）。
   */
  const [
    { data: voicebank },
    { data: progress },
    { data: subbanks },
    {
      data: { items: rows },
    },
  ] = useSuspenseQueries({
    queries: [
      graphqlQuery(VoicebankDocument, { lease }),
      progressQuery(lease),
      subbanksQuery(lease),
      rowsQuery(lease),
    ],
  });
  if (voicebank.project.__typename !== "Project") throw new Error(voicebank.project.message);
  const { displayName, voice } = voicebank.project;
  const songs = voicebank.project.repertoire.bank;

  const [notice, setNotice] = useState<string | null>(null);
  /** 枠の操作の失敗。 帯の上に出す。 上の段に出すと、帯まで送った画面では見えない。 */
  const [subbankNotice, setSubbankNotice] = useState<string | null>(null);
  const [view, setView] = useState<ToneSpan>(INITIAL_VIEW);
  /** 鳴らしている曲。 鳴り終わる時刻が来たら外す。 */
  const [playing, setPlaying] = useState<string | null>(null);
  const stopTimer = useRef<ReturnType<typeof setTimeout> | null>(null);

  const fail = (e: unknown) => setNotice(errorMessage(e));
  const failSubbank = (e: unknown) => setSubbankNotice(errorMessage(e));
  const invalidate = () => queryClient.invalidateQueries({ queryKey: ledgerKey });

  /*
   * 立ち絵は無くても画面が成り立つので `useQuery`。 待つあいだは「立ち絵を置く」のまま。
   */
  const portraitContent = useQuery(packageImageQuery(lease, "PORTRAIT")).data ?? null;
  const portrait = useMemo(
    () => (portraitContent === null ? null : imageUrl(portraitContent)),
    [portraitContent],
  );
  useEffect(() => {
    if (portrait === null) return;
    return () => URL.revokeObjectURL(portrait);
  }, [portrait]);

  // 画面を離れたら、鳴り終わりの待ちを捨てる。
  useEffect(
    () => () => {
      if (stopTimer.current !== null) clearTimeout(stopTimer.current);
    },
    [],
  );

  /** 貸与。 `ProjectGate` の中なので、開いていないことは起きない。 */
  const opened = (): ProjectLease => {
    if (lease === null) throw new Error("音源が開かれていません");
    return lease;
  };

  const rename = useMutation({
    mutationFn: (variables: RenameProjectMutationVariables) => renameProject(variables),
    onMutate: () => setNotice(null),
    onError: fail,
    onSettled: invalidate,
  });

  const chooseColor = useMutation({
    mutationFn: async (variables: { operationId: OperationId; color: ImageColor | null }) => {
      const { chooseImageColor } = await execute(ChooseImageColor, {
        lease,
        operationId: variables.operationId,
        color: imageColorToWire(variables.color),
      });
      return chooseImageColor.outcome;
    },
    onMutate: () => setNotice(null),
    onError: fail,
    onSuccess: (outcome) => {
      if (outcome.__typename !== "ImageColorChosen") setNotice(outcome.message);
    },
    // 取り直しを待たない。 待つと、そのあいだ次の色を選べない。
    onSettled: () => void invalidate(),
  });

  const putPortrait = useMutation({
    mutationFn: async (file: File | null) => {
      if (file !== null && file.size > MAX_PORTRAIT_BYTES) {
        throw new Error("画像が大きすぎます。8 MB までにしてください。");
      }
      await putPackageImage(opened(), "PORTRAIT", file);
    },
    onMutate: () => setNotice(null),
    onError: fail,
    onSettled: invalidate,
  });

  const reveal = useMutation({
    mutationFn: () => api.revealProject(),
    onMutate: () => setNotice(null),
    onError: fail,
  });

  /**
   * 枠の操作は、結果の枝で断られたら理由をその場に出す（`DEC-F4THVT`）。 断られた枝は
   * どれも `message` を持つ。
   *
   * 読み直しは成否に依らず `onSettled` で起こす。 束の付け替えは枠ごとに保存するので、
   * 途中で断られても前の枠は変わっている。
   */
  const settleSubbank = ({ outcome }: { outcome: { __typename: string; message?: string } }) => {
    if (SUBBANK_DONE.has(outcome.__typename)) return;
    setSubbankNotice(outcome.message ?? "枠を変えられませんでした。");
  };

  const add = useMutation({
    mutationFn: async (input: {
      operationId: OperationId;
      voiceColor: string | null;
      preset: string;
      tone: number;
    }) => {
      const { addSubbank } = await execute(AddSubbank, {
        ...input,
        preset: input.preset as MethodPresetId,
        lease: opened(),
      });
      return addSubbank;
    },
    onMutate: () => setSubbankNotice(null),
    onError: failSubbank,
    onSuccess: settleSubbank,
    onSettled: invalidate,
  });

  const remove = useMutation({
    mutationFn: async ({
      operationId,
      subbank,
    }: {
      operationId: OperationId;
      subbank: BandSubbank;
    }) => {
      return onCurrentRevision(
        { operationId, baseRevision: await currentRevision(opened()) },
        async (intent) => {
          const { removeSubbank } = await execute(RemoveSubbank, {
            ...intent,
            lease: opened(),
            subbank: subbank.id as SubbankId,
            acknowledgedTakes: subbank.takes,
          });
          return removeSubbank;
        },
      );
    },
    onMutate: () => setSubbankNotice(null),
    onError: failSubbank,
    onSuccess: settleSubbank,
    onSettled: invalidate,
  });

  /** 束の枠をまとめて付け替える。 1つ断られたら、そこで止めて理由を出す。 */
  const revise = useMutation({
    mutationFn: async (
      changes: readonly { subbank: string; voiceColor?: string | null; preset?: string }[],
    ) => {
      let baseRevision = await currentRevision(opened());
      for (const change of changes) {
        const clear = change.voiceColor === null;
        const revised = await onCurrentRevision(
          { operationId: newOperationId(), baseRevision },
          async (intent) => {
            const { reviseSubbank } = await execute(ReviseSubbank, {
              ...intent,
              lease: opened(),
              subbank: change.subbank as SubbankId,
              voiceColor: change.voiceColor ?? null,
              clearVoiceColor: clear ? true : null,
              preset: (change.preset ?? null) as MethodPresetId | null,
            });
            return reviseSubbank;
          },
        );
        const { outcome } = revised;
        if (outcome.__typename !== "SubbankRevised") return { outcome };
        baseRevision = revised.receipt.revision;
      }
      return { outcome: { __typename: "SubbankRevised" } };
    },
    onMutate: () => setSubbankNotice(null),
    onError: failSubbank,
    onSuccess: settleSubbank,
    onSettled: invalidate,
  });

  const stopPreview = useMutation({
    mutationFn: () => api.stopPreview(),
    onSettled: () => {
      if (stopTimer.current !== null) clearTimeout(stopTimer.current);
      setPlaying(null);
    },
  });

  /** 曲を歌わせる（`REQ-0QA00K`）。 鳴り終わる長さは返事が言う。 */
  const sing = useMutation({
    mutationFn: (songId: string) => singSong(lease, songId),
    onMutate: () => setNotice(null),
    onError: fail,
    onSuccess: (sung, songId) => {
      if (stopTimer.current !== null) clearTimeout(stopTimer.current);
      setPlaying(songId);
      stopTimer.current = setTimeout(() => setPlaying(null), sung.durationMs);
    },
  });

  /*
   * 歌えない曲の「どの枠の」。 その曲に要る行（`REQ-WP18MC`）のうち、いちばん多い枠を言う。
   * 読めなくてもカードは成り立つので `useQueries`。 読めるまでは行数だけ出す。
   */
  const remainingSongs = songs.filter((s) => songState(s).status === "remaining");
  const plans = useQueries({ queries: remainingSongs.map((s) => songPlanQuery(lease, s.id)) });
  const rowSubbank = new Map<string, string>(rows.map((r) => [r.id, r.subbank]));
  const busiest = (songId: string): string | null => {
    const plan = plans[remainingSongs.findIndex((s) => s.id === songId)]?.data;
    if (plan === undefined) return null;
    const counts = new Map<string, number>();
    for (const p of plan.rows) {
      const sb = rowSubbank.get(p.id);
      if (sb !== undefined) counts.set(sb, (counts.get(sb) ?? 0) + 1);
    }
    const top = [...counts].toSorted((a, b) => b[1] - a[1])[0]?.[0];
    const found = subbanks.find((s) => s.id === top);
    return found === undefined ? null : whereLabel(found);
  };

  const voiceSongs: VoiceSong[] = songs.map((s) => {
    const state = songState(s);
    return {
      id: s.id,
      title: s.title,
      range: s.range === null ? null : `${s.range.low.name}–${s.range.high.name}`,
      status: state.status,
      ...(state.status === "remaining"
        ? { remaining: { rows: state.rows, subbank: busiest(s.id) } }
        : {}),
    };
  });

  // 次に録る枠。 次に録る行が属する枠で、その名乗りを主ボタンに書く（P4e）。
  const nextSubbankId = rows.find((r) => r.id === progress.next?.id)?.subbank;
  const nextSubbank = subbanks.find((s) => s.id === nextSubbankId);
  const recordedRows = subbanks.reduce((n, s) => n + s.progress.recordedRows, 0);

  const busy = add.isPending || remove.isPending || revise.isPending;

  return (
    <div className="flex flex-col gap-10 p-10">
      <VoiceIdentity
        name={displayName}
        headingRef={heading}
        portrait={portrait}
        color={voice.color}
        imageColor={imageColorFromWire(voice.imageColor)}
        counts={{
          subbanks: subbanks.length,
          recordedRows,
          rows: subbanks.reduce((n, s) => n + s.progress.rows, 0),
          singableSongs: voice.singableSongs,
          songs: voice.songsInBank,
        }}
        next={
          nextSubbank === undefined
            ? null
            : {
                label: subbankLabel({ ...nextSubbank, tone: nextSubbank.tone.name }),
                started: recordedRows > 0,
              }
        }
        onRename={(displayName) =>
          rename.mutate({ operationId: newOperationId(), project: id as ProjectId, displayName })
        }
        onImageColor={(color) => {
          // 返事を待つあいだの押し直しは受けない。 どちらの返事が最後に着くかで色が決まってしまう。
          if (chooseColor.isPending) return;
          chooseColor.mutate({ operationId: newOperationId(), color });
        }}
        onPortraitFile={(file) => putPortrait.mutate(file)}
        onPortraitClear={() => putPortrait.mutate(null)}
        onReveal={() => reveal.mutate()}
        onContinue={() =>
          void navigate({ to: "/record", search: { id, subbank: nextSubbank?.id } })
        }
        pending={{
          rename: rename.isPending,
          imageColor: chooseColor.isPending,
          portrait: putPortrait.isPending,
        }}
        notice={
          notice !== null && (
            <p role="alert" className="rounded-lg bg-red-3 px-3 py-2 text-sm text-red-11">
              {notice}
            </p>
          )
        }
      />

      <SubbankBands
        bands={toBands(subbanks, rows)}
        range={RANGE}
        view={view}
        onViewChange={setView}
        pending={busy}
        notice={
          subbankNotice !== null && (
            <p role="alert" className="rounded-lg bg-red-3 px-3 py-2 text-sm text-red-11">
              {subbankNotice}
            </p>
          )
        }
        onAdd={(input) => add.mutate({ ...input, operationId: newOperationId() })}
        onRemove={(subbank) => remove.mutate({ operationId: newOperationId(), subbank })}
        onChangeMethod={(items, preset) =>
          revise.mutate(items.map((s) => ({ subbank: s.id, preset })))
        }
        onRenameVoiceColor={(items, voiceColor) =>
          revise.mutate(items.map((s) => ({ subbank: s.id, voiceColor })))
        }
      />

      <VoiceSongs
        songs={voiceSongs}
        playing={playing}
        preparing={sing.isPending ? (sing.variables ?? null) : null}
        onPlay={(songId) => sing.mutate(songId)}
        onStop={() => stopPreview.mutate()}
      />
    </div>
  );
};
