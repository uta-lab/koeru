/*
 * story 用の、収録の読みの答え。
 */
import {
  type FinishTakeMutation,
  RecordingGuideDocument,
  type RecordingGuideQuery,
  RecordingProgressDocument,
  type RecordingProgressQuery,
  RecordingRowsDocument,
  type RecordingRowsQuery,
  RecordingSpaceDocument,
  type RecordingSpaceQuery,
  type RowState,
  TakeDerivationDocument,
  type TakeDerivationQuery,
  type TakeValidity,
  TakePitchDocument,
  type TakePitchQuery,
  TakeWaveDocument,
  type TakeWaveQuery,
  UpcomingRowsDocument,
  type UpcomingRowsQuery,
} from "~/gql/graphql";
import { on } from "~/lib/graphql/bridge.mock";
import type { EntryId, Revision, RowId, SubbankId, TakeId } from "~/lib/graphql/scalars";
import type { FinishedTake, RecordingProgress } from "~/lib/recording";

/*
 * fragment の型は、中身を見せたまま組み立てられない。 組み立てた後で答えの型に当てる。
 */

const REVISION = "1" as Revision;

const project = (fields: object, revision = REVISION) => ({
  project: { __typename: "Project", revision, ...fields },
});

export const テイク = (
  id: number,
  generation: number,
  over: { label?: string; durationMs?: number; validity?: TakeValidity } = {},
) => ({
  id: String(id) as TakeId,
  generation,
  durationMs: 3100,
  validity: "VALID" as TakeValidity,
  recordedAt: "2026-09-21T18:24:00Z",
  label: null as string | null,
  ...over,
});

type Take = ReturnType<typeof テイク>;

const 確定したテイク = {
  id: "21" as TakeId,
  row: "n2" as RowId,
  durationMs: 3100,
  validity: "VALID" as TakeValidity,
  capture: { discontinuities: 0, peakDbfs: -3, leadingMarginMs: 420, trailingMarginMs: 380 },
};

/** 録り終えて確定したテイクを、画面が持つ形で。 */
export const 録れたテイク = (over: Partial<FinishedTake> = {}): FinishedTake => ({
  ...確定したテイク,
  followup: null,
  voiced: true,
  ...over,
});

export const 録れた: FinishTakeMutation = {
  finishTake: { outcome: { __typename: "TakeCommitted", take: 確定したテイク } },
};

export const 途中でやめて残った: FinishTakeMutation = {
  finishTake: {
    outcome: {
      __typename: "TakeCommitted",
      take: { ...確定したテイク, durationMs: 900, validity: "INTERRUPTED" },
    },
  },
};

type Derivation = NonNullable<
  Extract<TakeDerivationQuery["project"], { __typename: "Project" }>["recording"]["take"]
>;

/** 確定したテイクの派生物。 渡さなければ、切り出しが1つできている。 */
export const 派生物を答える = ({
  analysis = { __typename: "AnalysisReady" },
  entries = [{ id: "21/0" as EntryId }],
}: Partial<Derivation> = {}) =>
  on(TakeDerivationDocument).respond(() => ({
    project: { __typename: "Project", recording: { take: { analysis, entries } } },
  }));

/** 行。 採用は、渡さなければ最後のテイク。 */
export const 行 = (
  id: string,
  prompt: string,
  {
    subbank = "1",
    takes = [],
    adopted = takes.at(-1)?.id ?? null,
    aliases = [],
  }: {
    subbank?: string;
    takes?: Take[];
    adopted?: TakeId | null;
    aliases?: readonly string[];
  } = {},
) => ({
  id: id as RowId,
  subbank: subbank as SubbankId,
  prompt,
  state: (takes.length > 0 ? "RECORDED" : "UNRECORDED") as RowState,
  unitCount: prompt.split(" ").length,
  moraCount: prompt.split(" ").length,
  hardMoraCount: 0,
  targets: aliases.map((renderedAlias) => ({ renderedAlias })),
  adoptedTake: adopted,
  taken: { total: takes.length },
  takes: { items: takes },
});

type Row = ReturnType<typeof 行>;

export const 行を答える = (rows: readonly Row[], revision = REVISION) => {
  on(RecordingRowsDocument).respond(
    () =>
      project(
        { recording: { rows: { total: rows.length, items: rows } } },
        revision,
      ) as unknown as RecordingRowsQuery,
  );
};

/** 録る順の全部。 */
export const 順を答える = (ids: readonly string[]) => {
  on(UpcomingRowsDocument).respond(
    () =>
      project({
        recording: { order: { upcoming: { total: ids.length, items: ids.map((id) => ({ id })) } } },
      }) as unknown as UpcomingRowsQuery,
  );
};

type Progress = Omit<RecordingProgress, "next"> & { next: { id: string; prompt: string } | null };

/** 進み具合。 次の行は枠で変わるので、枠を受けて答える。 */
export const 進み具合を答える = (answer: (subbank: SubbankId | null) => Progress) => {
  on(RecordingProgressDocument).respond(({ subbank }) => {
    const { covered, required, mode, next, remaining, subbanks } = answer(subbank ?? null);
    return project({
      voice: { covered, required },
      recording: {
        order: { mode, upcoming: { items: next === null ? [] : [next] } },
        remaining,
        subbanks,
      },
    }) as unknown as RecordingProgressQuery;
  });
};

export const テンポ = {
  bpm: 120,
  beatMs: 500,
  minBpm: 60,
  maxBpm: 180,
  stepBpm: 5,
  leadInMs: 1250,
};

export const ガイドを答える = (guideTempo: typeof テンポ = テンポ, autoAdvanceMs = 3000) => {
  on(RecordingGuideDocument).respond(
    () => project({ recording: { autoAdvanceMs, guideTempo } }) as unknown as RecordingGuideQuery,
  );
};

/** 山が5つ並ぶ包絡。 上下対称にしない——実際の min/max を描いていることが分かる。 */
export const 五つの山 = Array.from({ length: 600 }, (_, i): readonly [number, number] => {
  const env = Math.exp(-((((i / 600) % 0.2) - 0.1) ** 2) / 0.002);
  return [-env * 0.8, env];
});

export const 波形を答える = (
  points: (pixels: number) => readonly (readonly [number, number])[] = () => 五つの山,
) => {
  on(TakeWaveDocument).respond(
    ({ input }) =>
      ({
        waveformWindow: {
          __typename: "WaveformWindow",
          columns: points(input.pixels).map(([low, high]) => ({ low, high })),
        },
      }) as TakeWaveQuery,
  );
};

export const 音高を答える = (pitch: object | null) => {
  on(TakePitchDocument).respond(
    () => project({ recording: { take: { pitch } } }) as unknown as TakePitchQuery,
  );
};

export const 空きを答える = (space: {
  remainingRows: number;
  rowsThatFit: number;
  sufficient: boolean;
}) => {
  on(RecordingSpaceDocument).respond(
    () => project({ recording: { space } }) as unknown as RecordingSpaceQuery,
  );
};
