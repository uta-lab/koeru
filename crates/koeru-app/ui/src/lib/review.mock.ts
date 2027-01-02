/*
 * story 用の、切り出しと確認の読みの答え。
 */
import {
  BeginEditingDocument,
  type BoundarySlot,
  type ConfidenceCause,
  EndEditingDocument,
  OutdatedRowsDocument,
  ReviewQueueDocument,
  type ReviewState,
  ReviewSummaryDocument,
  TakeCutsDocument,
  type TakeCutsQuery,
  ValidateEntriesDocument,
} from "~/gql/graphql";
import { on } from "~/lib/graphql/bridge.mock";
import type {
  EditingSessionId,
  EntryId,
  Revision,
  RowId,
  SamplePosition,
  TakeId,
  TargetId,
} from "~/lib/graphql/scalars";
import type { Cut } from "~/lib/review";

const REVISION = "1" as Revision;

const project = <F extends object>(fields: F, revision = REVISION) => ({
  project: { __typename: "Project" as const, revision, ...fields },
});

/** 1行から取れた音の切り出し（`REQ-QX54CN`）。 6百ミリ秒ずつ後ろへ並ぶ。 */
export const 切り出し = (
  aliases: readonly string[],
  { take = "11", pinned = [] }: { take?: string; pinned?: readonly BoundarySlot[] } = {},
): Cut[] =>
  aliases.map((alias, i) => {
    const OFFSET = 120 + i * 600;
    return {
      id: `${take}/${alias}` as EntryId,
      target: `60/${alias}` as TargetId,
      alias,
      at: {
        OFFSET,
        CONSONANT: OFFSET + 92,
        CUTOFF: OFFSET + 420,
        PREUTTERANCE: OFFSET + 152,
        OVERLAP: OFFSET + 48,
      },
      pinned,
    };
  });

/** 契約が運ぶ形へ。 [`Cut`] を作る側の逆。 */
const entryOf = ({ id, target, alias, at, pinned }: Cut) => {
  const boundary = (slot: BoundarySlot) => ({
    position: Math.round((at[slot] * 44_100) / 1000) as SamplePosition,
    pinned: pinned.includes(slot),
  });
  return {
    id,
    alias,
    target: { id: target },
    boundaries: {
      offset: boundary("OFFSET"),
      consonant: boundary("CONSONANT"),
      cutoff: boundary("CUTOFF"),
      preutterance: boundary("PREUTTERANCE"),
      overlap: boundary("OVERLAP"),
    },
  };
};

/** テイクの切り出しを答える。 テイクごとに変えるなら関数で渡す。 */
export const 切り出しを答える = (
  cuts: readonly Cut[] | ((take: TakeId) => readonly Cut[]),
  revision = REVISION,
) => {
  on(TakeCutsDocument).respond(({ take }): TakeCutsQuery => {
    const entries = (typeof cuts === "function" ? cuts(take) : cuts).map(entryOf);
    return {
      application: { masterSampleRate: 44_100 },
      ...project({ recording: { take: { entries } } }, revision),
    };
  });
};

const 見るものが無い = {
  mode: "INDIVIDUAL" as const,
  pending: 0,
  blocked: 0,
  estimatedSeconds: 0,
  budgetSeconds: 300,
  exceedsBudget: false,
  missing: 0,
  conflicting: 0,
  unestimated: 0,
  allowsSkipping: false,
  mayExport: true,
};

type Summary = Omit<typeof 見るものが無い, "mode"> & {
  mode: "INDIVIDUAL" | "BATCH" | "SUGGEST_RERECORD";
};

/** 確認の進み具合を答える。 渡さなければ、見るものが無く、書き出せる。 */
export const 確認の進み具合を答える = (over: Partial<Summary> = {}, revision = REVISION) => {
  const { mode, ...summary } = { ...見るものが無い, ...over };
  on(ReviewSummaryDocument).respond(() => project({ review: { mode, summary } }, revision));
};

/** 確認の列の1件。 `cut` は、その行が採用しているテイクの音。 */
export const 確認の音 = (
  row: string,
  cut: Cut,
  state: ReviewState = "IN_QUEUE",
  cause: ConfidenceCause | null = null,
) => ({ state, cause, entry: { id: cut.id, row: row as RowId, target: { id: cut.target } } });

/** 確認の列を答える。 渡さなければ空。 */
export const 確認の列を答える = (items: readonly ReturnType<typeof 確認の音>[] = []) => {
  on(ReviewQueueDocument).respond(() =>
    project({ review: { queue: { total: items.length, items: [...items] } } }),
  );
};

/** モデルが変わって古くなった行を答える。 渡さなければ、どれも今のモデルのもの。 */
export const 古い行を答える = (rows: readonly string[] = []) => {
  on(OutdatedRowsDocument).respond(() =>
    project({ review: { outdatedRows: rows.map((row) => row as RowId) } }),
  );
};

/** 編集の区間を開いて閉じられるようにする。 */
export const 編集できる = () => {
  const session = "session" as EditingSessionId;
  on(BeginEditingDocument).respond(() => ({
    beginEditing: { outcome: { __typename: "EditingBegan", session: { id: session } } },
  }));
  on(EndEditingDocument).respond(() => ({
    endEditing: { outcome: { __typename: "EditingEnded" } },
  }));
  return session;
};

/** 書き出す前の検証に答える。 渡さなければ、直すところも止まるものも無い。 */
export const 検証に答える = (done: { repaired?: number; blocked?: readonly string[] } = {}) => {
  on(ValidateEntriesDocument).respond(() => ({
    validateEntries: {
      outcome: {
        __typename: "EntriesValidated",
        repaired: done.repaired ?? 0,
        blocked: (done.blocked ?? []).map((id) => id as EntryId),
      },
    },
  }));
};
