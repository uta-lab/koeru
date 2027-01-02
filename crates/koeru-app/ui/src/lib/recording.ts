/*
 * 収録の読みと指示。 収録・音源・テイクの画面が同じものを読む。
 */
import { type QueryClient, queryOptions } from "@tanstack/react-query";

import { graphql } from "~/gql";
import type {
  AdoptTakeMutationVariables,
  ChooseRecordingOrderMutationVariables,
  CommitState,
  FinishTakeMutation,
  RenameTakeMutationVariables,
  SetGuideTempoMutationVariables,
  StartTakeMutation,
  TakeWaveQuery,
  TypedDocumentString,
} from "~/gql/graphql";
import { execute, GraphqlFailure, graphqlQuery, newOperationId } from "~/lib/graphql/client";
import type {
  CaptureId,
  InputLeaseId,
  OperationId,
  ProjectLease,
  Revision,
  RowId,
  SubbankId,
  TakeId,
} from "~/lib/graphql/scalars";
import { dropInput, readCapture } from "~/lib/input-lease";

/** 開いている音源。 貸与が切れていれば、その理由を投げる。 */
export const opened = <T extends { __typename: string }>(project: T) => {
  if (project.__typename !== "Project") {
    throw new Error((project as { message?: string }).message ?? "音源が開かれていません");
  }
  return project as Extract<T, { __typename: "Project" }>;
};

/** `graphqlQuery` と同じ鍵。 結果の形が違うので、生の結果の型は外す。 */
export const keyOf = <TResult, TVariables extends Record<string, unknown>>(
  document: TypedDocumentString<TResult, TVariables>,
  variables: TVariables,
) => [...graphqlQuery(document, variables).queryKey];

/**
 * 結果を使う形へほどく読み。
 *
 * ほどくのは `select` ではなく取得の中。 `select` が投げた失敗は、取得できた結果が
 * 手元にあるので境界へ届かず、`data` が `undefined` のまま描かれる。
 */
export const read = <TResult, TVariables extends Record<string, unknown>, T>(
  document: TypedDocumentString<TResult, TVariables>,
  variables: TVariables,
  open: (result: TResult) => T,
) =>
  queryOptions({
    queryKey: keyOf(document, variables),
    queryFn: async () => open(await execute(document, variables)),
  });

/**
 * 窓を進めながら全部読む。 1回に読む数は、文書に書いた契約の上限（`WindowInput.limit`）。
 *
 * 途中で版が動いたら先頭から読み直す。 つなぎ目で行が抜けたり重なったりした一覧を作らない。
 */
export const readAll = async <T>(
  page: (offset: number) => Promise<{ revision: Revision; total: number; items: readonly T[] }>,
): Promise<{ revision: Revision; items: T[] }> => {
  let items: T[] = [];
  let revision: Revision | null = null;
  for (;;) {
    // 次の窓は前の窓の長さと版で決まるので、並べて読めない。
    // oxlint-disable-next-line no-await-in-loop
    const next = await page(items.length);
    if (revision !== null && next.revision !== revision) {
      items = [];
      revision = null;
      continue;
    }
    revision = next.revision;
    items = [...items, ...next.items];
    if (next.items.length === 0 || items.length >= next.total) return { revision, items };
  }
};

const RecordingProgressDocument = graphql(`
  query RecordingProgress($lease: ProjectLease!, $subbank: SubbankId) {
    project(lease: $lease) {
      __typename
      ... on Project {
        voice {
          covered
          required
        }
        recording {
          order {
            mode
            upcoming(window: { offset: 0, limit: 1 }, subbank: $subbank) {
              items {
                id
                prompt
              }
            }
          }
          remaining {
            seconds
            rows
          }
          subbanks {
            tone {
              midi
              name
            }
            progress {
              recordedRows
              rows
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

/**
 * 進み具合を、溜めたものを通さずに読む。 確定の直後と、連続収録の1周ごとに要る。
 *
 * `fetchQuery` にしない。 確定より前に始まった取得が走っていると、それに相乗りして
 * 確定する前の台帳の答えを受け取る。
 */
export const readProgress = async (lease: ProjectLease, subbank: SubbankId | null) => {
  const { project } = await execute(RecordingProgressDocument, { lease, subbank });
  const { voice, recording } = opened(project);
  return {
    covered: voice.covered,
    required: voice.required,
    mode: recording.order.mode,
    next: recording.order.upcoming.items[0] ?? null,
    remaining: recording.remaining,
    subbanks: recording.subbanks,
  };
};

/**
 * いまの進み具合と、次に録る行。
 *
 * `subbank` を指すと、次の行だけがその枠の録る順の先頭になる（`DEC-SN979J`）。 ほかの数は
 * 版全体のまま。 次に録る行は録る順の先頭で、どこから読んでも同じ規則になる。
 */
export const progressQuery = (lease: ProjectLease, subbank: SubbankId | null = null) =>
  queryOptions({
    queryKey: keyOf(RecordingProgressDocument, { lease, subbank }),
    queryFn: () => readProgress(lease, subbank),
  });

export type RecordingProgress = Awaited<ReturnType<typeof readProgress>>;

/** 音高ごとの消化率（`REQ-M5YW6F`）。 同じ音高の枠は足し、低い順に並べる。 */
export const progressByTone = ({ subbanks }: Pick<RecordingProgress, "subbanks">) => {
  const tones = new Map<number, { tone: string; done: number; total: number }>();
  for (const { tone, progress } of subbanks) {
    const sum = tones.get(tone.midi) ?? { tone: tone.name, done: 0, total: 0 };
    sum.done += progress.recordedRows;
    sum.total += progress.rows;
    tones.set(tone.midi, sum);
  }
  return [...tones].toSorted(([a], [b]) => a - b).map(([, sum]) => sum);
};

const RecordingRowsDocument = graphql(`
  query RecordingRows($lease: ProjectLease!, $offset: Int!) {
    project(lease: $lease) {
      __typename
      ... on Project {
        revision
        recording {
          rows(window: { offset: $offset, limit: 1000 }) {
            total
            items {
              ...ItemList_RecordingRow
              id
              subbank
              prompt
              state
              unitCount
              moraCount
              hardMoraCount
              targets {
                renderedAlias
              }
              adoptedTake
              takes(window: { offset: 0, limit: 1000 }) {
                items {
                  ...TakeGenerations_Take
                  id
                  generation
                  durationMs
                  validity
                  label
                }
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

const readRows = (lease: ProjectLease) =>
  readAll(async (offset) => {
    const { project } = await execute(RecordingRowsDocument, { lease, offset });
    const { revision, recording } = opened(project);
    return { revision, total: recording.rows.total, items: recording.rows.items };
  });

/** 行と、その行のテイク。 読んだ版も持つ。 */
export const rowsQuery = (lease: ProjectLease) =>
  queryOptions({
    queryKey: keyOf(RecordingRowsDocument, { lease, offset: 0 }),
    queryFn: () => readRows(lease),
  });

export type RecordingRow = Awaited<ReturnType<typeof readRows>>["items"][number];

const UpcomingRowsDocument = graphql(`
  query UpcomingRows($lease: ProjectLease!, $offset: Int!) {
    project(lease: $lease) {
      __typename
      ... on Project {
        revision
        recording {
          order {
            upcoming(window: { offset: $offset, limit: 1000 }) {
              total
              items {
                id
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

/** 録る順の全部（`REQ-H7KYYF`）。 収録済みの行は入らない。 */
export const upcomingQuery = (lease: ProjectLease) =>
  queryOptions({
    queryKey: keyOf(UpcomingRowsDocument, { lease, offset: 0 }),
    queryFn: async () => {
      const { items } = await readAll(async (offset) => {
        const { project } = await execute(UpcomingRowsDocument, { lease, offset });
        const { revision, recording } = opened(project);
        return { revision, ...recording.order.upcoming };
      });
      return items.map((row) => row.id);
    },
  });

const RecordingGuideDocument = graphql(`
  query RecordingGuide($lease: ProjectLease!) {
    project(lease: $lease) {
      __typename
      ... on Project {
        recording {
          autoAdvanceMs
          guideTempo {
            ...RecordToolbar_GuideTempo
            beatMs
            leadInMs
          }
        }
      }
      ... on Problem {
        message
      }
    }
  }
`);

/** ガイドのテンポ（`REQ-XED0WY`、`DEC-0XVAY6`）と、1フレーズの長さ（`REQ-9CQ937`）。 */
export const guideQuery = (lease: ProjectLease) =>
  read(RecordingGuideDocument, { lease }, ({ project }) => opened(project).recording);

const TakePitchDocument = graphql(`
  query TakePitch($lease: ProjectLease!, $take: TakeId!) {
    project(lease: $lease) {
      __typename
      ... on Project {
        recording {
          take(id: $take) {
            pitch {
              ...RecordTimeline_PitchTrack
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

/**
 * 確定したテイクの F0。 解析がまだなら `null`。
 *
 * 録っている途中には引かない（`DEC-RM0QCP`）。
 */
export const pitchQuery = (lease: ProjectLease, take: TakeId) =>
  read(TakePitchDocument, { lease, take }, ({ project }) => {
    const found = opened(project).recording.take;
    if (found === null || found === undefined)
      throw new Error("そのテイクはもうありません。画面を読み込み直してください。");
    return found.pitch ?? null;
  });

const TakeWaveDocument = graphql(`
  query TakeWave($input: WaveformWindowInput!) {
    waveformWindow(input: $input) {
      __typename
      ... on WaveformWindow {
        columns {
          low
          high
        }
      }
      ... on Problem {
        message
      }
    }
  }
`);

type Wave = { lease: ProjectLease; take: TakeId; durationMs: number; pixels: number };

const waveVariables = ({ lease, take, durationMs, pixels }: Wave) => ({
  input: { lease, take, fromMs: 0, toMs: durationMs, pixels },
});

const WAVE_UNREAD = "録音は保存できています。ただ、波形を読み込めませんでした。";
const WAVE_BROKEN =
  "この録音のファイルが壊れているか、見つからないので、波形を出せません。保存先のディスクがつながっていても出ないときは、別の回を使うか、録り直してください。";

/**
 * 波形を読めなかったときの文。 録音そのものが無事かどうかから言う。
 *
 * 分類の文のままだと、録れた直後の「もう一度試してください」や「保存先に読み書きできません」が、
 * 録り直しの勧めか、保存の失敗に読める。 ここに無い分類（音源が閉じられた、など）は元の文を出す。
 *
 * 録れた直後の面は、離れると消える。 その面へ戻ることを次の手にしない。
 */
const WAVE_FAILURES: Partial<Record<GraphqlFailure["class"], string>> = {
  transient_io: `${WAVE_UNREAD}あとでこの行を開くと、もう一度読み込みます。`,
  internal:
    "録音は保存できています。ただ、波形を読む途中で、想定していない失敗が起きました。あとでこの行を開いても波形が出ないときは、報告してください。",
};

/**
 * 録音のファイルを読めなかったときだけの文。
 *
 * 波形を読む前に台帳も読むので、同じ分類が台帳の失敗でも届く。 そのときは録音が無事かも
 * しれないので、ファイルのことは言わない。
 */
const WAVE_FILE_FAILURES: typeof WAVE_FAILURES = {
  corrupt: WAVE_BROKEN,
  // KOERU が書く形式は1つだけ。 ほかの形式は再生も書き出しもできない。
  unsupported: WAVE_BROKEN,
  storage: `${WAVE_UNREAD}保存先のフォルダの権限を確かめてください。`,
};

const waveUnread = (failure: unknown) => {
  if (!(failure instanceof GraphqlFailure)) return failure;
  const message =
    WAVE_FAILURES[failure.class] ??
    (failure.code.startsWith("wav.") ? WAVE_FILE_FAILURES[failure.class] : undefined);
  return message === undefined ? failure : new Error(message, { cause: failure });
};

/** テイクの全長を `pixels` 本に畳んだ min/max（`REQ-BV92MN`）。 */
export const readWave = async (wave: Wave) => {
  let waveformWindow: TakeWaveQuery["waveformWindow"];
  try {
    ({ waveformWindow } = await execute(TakeWaveDocument, waveVariables(wave)));
  } catch (failure) {
    throw waveUnread(failure);
  }
  if (waveformWindow.__typename !== "WaveformWindow") throw new Error(waveformWindow.message);
  return waveformWindow.columns.map(({ low, high }): readonly [number, number] => [low, high]);
};

export const waveQuery = (wave: Wave) =>
  queryOptions({
    queryKey: keyOf(TakeWaveDocument, waveVariables(wave)),
    queryFn: () => readWave(wave),
  });

const RecordingSpaceDocument = graphql(`
  query RecordingSpace($lease: ProjectLease!) {
    project(lease: $lease) {
      __typename
      ... on Project {
        recording {
          space {
            remainingRows
            rowsThatFit
            sufficient
          }
        }
      }
      ... on Problem {
        message
      }
    }
  }
`);

/** 残り全部を録り切れるか（`REQ-GF2NTS`）。 保存先の空きはいつでも動くので、溜めない。 */
export const readSpace = async (lease: ProjectLease) => {
  const { project } = await execute(RecordingSpaceDocument, { lease });
  return opened(project).recording.space;
};

const StartTakeDocument = graphql(`
  mutation StartTake(
    $lease: ProjectLease!
    $input: InputLeaseId!
    $row: RowId
    $subbank: SubbankId
  ) {
    startTake(input: { lease: $lease, input: $input, row: $row, subbank: $subbank }) {
      outcome {
        __typename
        ... on TakeStarted {
          capture {
            id
          }
        }
        ... on Problem {
          commit
          message
        }
      }
    }
  }
`);

/** 投げられた失敗のあとで、確定していることがあるか。 運び口の失敗は確定の状態を持たない。 */
const mayHaveCommitted = (failure: unknown) =>
  !(failure instanceof GraphqlFailure) ||
  failure.outcome === "committed" ||
  failure.outcome === "unknown";

/** 失敗の枝が、確定したと名乗っているか、分からないと言っているか。 */
const isUnsettled = (commit: CommitState) => commit === "COMMITTED" || commit === "UNKNOWN";

/** 録るもの。 行を指すか、枠の録る順の先頭。 枠が `null` なら全部の枠の録る順の先頭。 */
export type TakeTarget = { row: RowId } | { subbank: SubbankId | null };

/**
 * 録り始めて、その1回の識別子を返す。 始められなかった理由は投げる。
 *
 * `startTake` は `operationId` を取らないので、送り直さない。 送り直すと、始まっていた
 * ときに「すでに収録中」と断られる。 始まったか分からない失敗なら、録っているかを読み、
 * 録っていれば始まったものとして扱う。 投げたままにすると、録っているのに止められない。
 */
export const startTake = async (
  queryClient: QueryClient,
  { lease, input, ...target }: { lease: ProjectLease; input: InputLeaseId } & TakeTarget,
): Promise<CaptureId> => {
  const startedDespite = async (failure: unknown) => {
    let capture: CaptureId | null = null;
    try {
      capture = await readCapture(lease);
    } catch {
      // この読みも落ちたら、見せるのは録り始めの失敗のほう。
    }
    if (capture === null) throw failure;
    return capture;
  };

  let outcome: StartTakeMutation["startTake"]["outcome"];
  try {
    outcome = (await execute(StartTakeDocument, { lease, input, ...target })).startTake.outcome;
  } catch (failure) {
    if (!mayHaveCommitted(failure)) throw failure;
    return startedDespite(failure);
  }

  if (outcome.__typename === "TakeStarted") return outcome.capture.id;
  if (outcome.__typename === "InputLeaseEnded") void dropInput(queryClient, lease, input);
  const failure = new Error(outcome.message);
  // 書きかけを開いたあとに台帳を読めなかった失敗は、確定したと名乗って枝で返る。
  if (isUnsettled(outcome.commit)) {
    return startedDespite(failure);
  }
  throw failure;
};

const FinishTakeDocument = graphql(`
  mutation FinishTake(
    $lease: ProjectLease!
    $operationId: OperationId!
    $capture: CaptureId!
    $interrupted: Boolean
  ) {
    finishTake(
      input: {
        lease: $lease
        operationId: $operationId
        capture: $capture
        interrupted: $interrupted
      }
    ) {
      outcome {
        __typename
        ... on TakeCommitted {
          take {
            id
            row
            durationMs
            validity
            capture {
              discontinuities
              peakDbfs
              leadingMarginMs
              trailingMarginMs
            }
          }
        }
        ... on Problem {
          code
          commit
          message
        }
      }
    }
  }
`);

const TakeDerivationDocument = graphql(`
  query TakeDerivation($lease: ProjectLease!, $take: TakeId!) {
    project(lease: $lease) {
      __typename
      ... on Project {
        recording {
          take(id: $take) {
            analysis {
              __typename
              ... on AnalysisFailed {
                message
              }
            }
            entries {
              id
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

/** 録り終えて確定したテイク。 */
export type FinishedTake = Extract<
  FinishTakeMutation["finishTake"]["outcome"],
  { __typename: "TakeCommitted" }
>["take"] & {
  /** 確定のあとで落ちた工程の文。 テイクは保存できている（`DEC-F4THVT`）。 */
  followup: string | null;
  /** 声を見つけて切り出せたか。 読めなかったら `null`。 */
  voiced: boolean | null;
};

/**
 * 使わない回として残ったか。 取りこぼしがあったか（`REQ-H70YXC`）、途中でやめた
 * （`REQ-9CQ937`）。 同じ行がもう一度出てくる。
 */
export const isInvalidated = (take: FinishedTake) => take.validity !== "VALID";

/**
 * 確定したテイクの派生物。 読めなくても投げず、落ちた工程として返す。
 *
 * 読めなかった理由の文はそのまま出さない。 「もう一度試してください」が「保存はできて
 * います」に続き、録り直しを勧めているように読める。
 *
 * 確定の答えと一緒に読まない。 読めない欄が1つあると答えが丸ごと失敗になり、保存できた
 * のに録れなかったと出る。
 */
const readDerivation = async (
  lease: ProjectLease,
  take: TakeId,
): Promise<Pick<FinishedTake, "followup" | "voiced">> => {
  try {
    const { project } = await execute(TakeDerivationDocument, { lease, take });
    const read = opened(project).recording.take;
    if (read == null) return { followup: null, voiced: null };
    const { analysis, entries } = read;
    return {
      followup: analysis.__typename === "AnalysisFailed" ? analysis.message : null,
      voiced: entries.length > 0,
    };
  } catch {
    return { followup: "ただ、音を整えた結果を読み込めませんでした。", voiced: null };
  }
};

/** 確定を断られた。 どの枝かと `code` で、次に何をするかが分かれる。 */
export class FinishRefused extends Error {
  readonly kind: string;
  readonly code: string;

  constructor(outcome: { __typename: string; code: string; message: string }) {
    super(outcome.message);
    this.kind = outcome.__typename;
    this.code = outcome.code;
  }
}

/** 保存できたテイクを読み返せない。 起きたことだけを言い、録り直しを勧めない。 */
export class SavedButUnread extends Error {
  constructor() {
    super("録れました。保存はできています。ただ、録れたものを読み込めませんでした。");
  }
}

/** テイクを確定したあとの失敗か。 結果の中の `take` は、確定した枝だけが持つ。 */
const isAfterCommit = (failure: unknown) =>
  failure instanceof GraphqlFailure && failure.path[2] === "take";

/**
 * 録っている1回を止めて、確定する。 確定できなかった理由は投げる。
 *
 * `interrupted` は、フレーズの途中でやめたか。 音は残るが、採用されない。
 *
 * 確定したかが分からない失敗なら、同じ識別子で1回だけ送り直す。 Rust は受領証で答える
 * ので、テイクは増えない。 それでも読めず、確定したことだけが分かるなら、そう言う。
 */
export const finishTake = async (
  lease: ProjectLease,
  capture: CaptureId,
  interrupted: boolean,
): Promise<FinishedTake> => {
  const variables = { lease, operationId: newOperationId(), capture, interrupted };
  const send = async () => (await execute(FinishTakeDocument, variables)).finishTake.outcome;
  let saved = false;
  const first = await send().catch((failure: unknown) => {
    if (!mayHaveCommitted(failure)) throw failure;
    saved = isAfterCommit(failure);
    return null;
  });
  const settled =
    first !== null && (first.__typename === "TakeCommitted" || !isUnsettled(first.commit));
  if (first !== null && first.__typename !== "TakeCommitted" && first.commit === "COMMITTED") {
    saved = true;
  }
  const outcome = settled
    ? first
    : await send().catch((failure: unknown) => {
        throw saved || isAfterCommit(failure) ? new SavedButUnread() : failure;
      });
  if (outcome.__typename !== "TakeCommitted") {
    throw saved || outcome.commit === "COMMITTED"
      ? new SavedButUnread()
      : new FinishRefused(outcome);
  }
  return { ...outcome.take, ...(await readDerivation(lease, outcome.take.id)) };
};

const AdoptTakeDocument = graphql(`
  mutation AdoptTake(
    $lease: ProjectLease!
    $operationId: OperationId!
    $baseRevision: Revision!
    $row: RowId!
    $take: TakeId!
  ) {
    adoptTake(
      input: {
        lease: $lease
        operationId: $operationId
        baseRevision: $baseRevision
        row: $row
        take: $take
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

/**
 * 採用するテイクを切り替える（`REQ-XZ0PTZ`）。 切り替えられなかった理由は投げる。
 *
 * 版は送る直前に読み直し、読んだ一覧は画面にも出す。 マイクを開くだけでも収録セッションが
 * 始まって版が進むので、画面を開いたときの版を送ると、行もテイクも変わっていないのに断られる。
 *
 * それでも衝突したら、1回だけ読み直して送り直す。 読みはテイクの確定を待たないが、採用は
 * 待つので、確定の途中に押すと、待つあいだに版が進む。 中身の違う指示になるので、
 * 2回目は別の `operationId` で送る。
 */
export const adoptTake = async (
  queryClient: QueryClient,
  variables: Omit<AdoptTakeMutationVariables, "baseRevision">,
): Promise<void> => {
  const send = async (operationId: OperationId) => {
    const rows = await readRows(variables.lease);
    queryClient.setQueryData(rowsQuery(variables.lease).queryKey, rows);
    const { adoptTake: payload } = await execute(AdoptTakeDocument, {
      ...variables,
      operationId,
      baseRevision: rows.revision,
    });
    return payload.outcome;
  };
  let outcome = await send(variables.operationId);
  if (outcome.__typename === "RevisionConflict") outcome = await send(newOperationId());
  if (outcome.__typename !== "TakeAdopted") throw new Error(outcome.message);
};

const RenameTakeDocument = graphql(`
  mutation RenameTake(
    $lease: ProjectLease!
    $operationId: OperationId!
    $take: TakeId!
    $label: String
  ) {
    renameTake(input: { lease: $lease, operationId: $operationId, take: $take, label: $label }) {
      outcome {
        __typename
        ... on Problem {
          message
        }
      }
    }
  }
`);

/** テイクに名前を付ける・変える・消す。 変えられなかった理由は投げる。 */
export const renameTake = async (variables: RenameTakeMutationVariables): Promise<void> => {
  const { outcome } = (await execute(RenameTakeDocument, variables)).renameTake;
  if (outcome.__typename !== "TakeRenamed") throw new Error(outcome.message);
};

const ChooseRecordingOrderDocument = graphql(`
  mutation ChooseRecordingOrder(
    $lease: ProjectLease!
    $operationId: OperationId!
    $mode: RecordingOrderMode!
  ) {
    chooseRecordingOrder(input: { lease: $lease, operationId: $operationId, mode: $mode }) {
      outcome {
        __typename
        ... on Problem {
          message
        }
      }
    }
  }
`);

/** 録る順を切り替える（`REQ-H7KYYF` の (b)）。 切り替えられなかった理由は投げる。 */
export const chooseRecordingOrder = async (
  variables: ChooseRecordingOrderMutationVariables,
): Promise<void> => {
  const { outcome } = (await execute(ChooseRecordingOrderDocument, variables)).chooseRecordingOrder;
  if (outcome.__typename !== "RecordingOrderChosen") throw new Error(outcome.message);
};

const SetGuideTempoDocument = graphql(`
  mutation SetGuideTempo($lease: ProjectLease!, $operationId: OperationId!, $bpm: Int!) {
    setGuideTempo(input: { lease: $lease, operationId: $operationId, bpm: $bpm }) {
      outcome {
        __typename
        ... on GuideTempoSet {
          tempo {
            ...RecordToolbar_GuideTempo
            beatMs
            leadInMs
          }
        }
        ... on Problem {
          message
        }
      }
    }
  }
`);

/** テンポを変えて、変えたあとの値を返す（`DEC-0XVAY6`）。 変えられなかった理由は投げる。 */
export const setGuideTempo = async (variables: SetGuideTempoMutationVariables) => {
  const { outcome } = (await execute(SetGuideTempoDocument, variables)).setGuideTempo;
  if (outcome.__typename !== "GuideTempoSet") throw new Error(outcome.message);
  return outcome.tempo;
};
