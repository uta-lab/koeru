/*
 * 切り出しと確認の読みと指示（`REQ-585TAP`, `REQ-2MGP75`）。 音源の面とテイクの面が
 * 同じものを読む。
 */
import { type QueryClient, queryOptions } from "@tanstack/react-query";

import { graphql } from "~/gql";
import type {
  BoundarySlot,
  ReviewMode,
  ReviewQueueQuery,
  ReviewSummaryQuery,
  TakeCutsQuery,
} from "~/gql/graphql";
import { execute, newOperationId } from "~/lib/graphql/client";
import type {
  EditingSessionId,
  EntryId,
  OperationId,
  ProjectLease,
  Revision,
  TakeId,
  TargetId,
} from "~/lib/graphql/scalars";
import { keyOf, opened, read, readAll } from "~/lib/recording";

const TakeCutsDocument = graphql(`
  query TakeCuts($lease: ProjectLease!, $take: TakeId!) {
    application {
      masterSampleRate
    }
    project(lease: $lease) {
      __typename
      ... on Project {
        revision
        recording {
          take(id: $take) {
            entries {
              id
              alias
              target {
                id
              }
              boundaries {
                offset {
                  position
                  pinned
                }
                consonant {
                  position
                  pinned
                }
                cutoff {
                  position
                  pinned
                }
                preutterance {
                  position
                  pinned
                }
                overlap {
                  position
                  pinned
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

/** テイクから取れた1音の切り出し（`REQ-N1HMCP`）。 */
export type Cut = {
  id: EntryId;
  target: TargetId;
  alias: string;
  /** 5値の位置。 テイクの先頭からのミリ秒（`DEC-VGD9QK`）。 */
  at: Readonly<Record<BoundarySlot, number>>;
  /** 人が決めた値（`REQ-SPXC84`）。 */
  pinned: readonly BoundarySlot[];
};

type Entry = NonNullable<
  Extract<TakeCutsQuery["project"], { __typename: "Project" }>["recording"]["take"]
>["entries"][number];

const cutOf = ({ id, alias, target, boundaries }: Entry, rate: number): Cut => {
  const bySlot = {
    OFFSET: boundaries.offset,
    CONSONANT: boundaries.consonant,
    CUTOFF: boundaries.cutoff,
    PREUTTERANCE: boundaries.preutterance,
    OVERLAP: boundaries.overlap,
  } satisfies Record<BoundarySlot, unknown>;
  const ms = (slot: BoundarySlot) => (bySlot[slot].position * 1000) / rate;
  return {
    id,
    alias,
    target: target.id,
    at: {
      OFFSET: ms("OFFSET"),
      CONSONANT: ms("CONSONANT"),
      CUTOFF: ms("CUTOFF"),
      PREUTTERANCE: ms("PREUTTERANCE"),
      OVERLAP: ms("OVERLAP"),
    },
    pinned: (Object.keys(bySlot) as BoundarySlot[]).filter((slot) => bySlot[slot].pinned),
  };
};

/**
 * 切り出して使う区間（テイクの先頭からのミリ秒）。
 *
 * 終わりが始まりより前に置かれた音は、長さ 0 にする。
 */
export const usableSpan = ({ at }: Cut): [number, number] => [
  at.OFFSET,
  Math.max(at.OFFSET, at.CUTOFF),
];

const readCuts = async (lease: ProjectLease, take: TakeId) => {
  const { application, project } = await execute(TakeCutsDocument, { lease, take });
  const { revision, recording } = opened(project);
  const entries = recording.take?.entries ?? [];
  return { revision, cuts: entries.map((e) => cutOf(e, application.masterSampleRate)) };
};

/** テイクから取れた音の切り出し。 行を読む順。 読んだ版も持つ。 */
export const cutsQuery = (lease: ProjectLease, take: TakeId) =>
  queryOptions({
    queryKey: keyOf(TakeCutsDocument, { lease, take }),
    queryFn: () => readCuts(lease, take),
  });

const ReviewSummaryDocument = graphql(`
  query ReviewSummary($lease: ProjectLease!) {
    project(lease: $lease) {
      __typename
      ... on Project {
        revision
        review {
          mode
          summary {
            pending
            blocked
            estimatedSeconds
            budgetSeconds
            exceedsBudget
            missing
            conflicting
            unestimated
            allowsSkipping
            mayExport
          }
        }
      }
      ... on Problem {
        message
      }
    }
  }
`);

const summaryOf = ({ project }: ReviewSummaryQuery) => {
  const { revision, review } = opened(project);
  return { revision, mode: review.mode, ...review.summary };
};

/** 確認の進み具合（`REQ-585TAP`）。 */
export const reviewSummaryQuery = (lease: ProjectLease) =>
  read(ReviewSummaryDocument, { lease }, summaryOf);

const ReviewQueueDocument = graphql(`
  query ReviewQueue($lease: ProjectLease!, $offset: Int!) {
    project(lease: $lease) {
      __typename
      ... on Project {
        revision
        review {
          queue(window: { offset: $offset, limit: 1000 }) {
            total
            items {
              state
              cause
              entry {
                id
                row
                target {
                  id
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

export type ReviewItem = Extract<
  ReviewQueueQuery["project"],
  { __typename: "Project" }
>["review"]["queue"]["items"][number];

/**
 * 採用しているテイクの音の全部（`REQ-2MGP75`）。 確認待ちが先。
 *
 * 一覧の絞り込みもここを読む。 どの行が確認待ちかは、音の状態からしか分からない
 * （`DEC-M2SG2E`）。
 */
export const reviewQueueQuery = (lease: ProjectLease) =>
  queryOptions({
    queryKey: keyOf(ReviewQueueDocument, { lease, offset: 0 }),
    queryFn: async () => {
      const { items } = await readAll(async (offset) => {
        const { project } = await execute(ReviewQueueDocument, { lease, offset });
        const { revision, review } = opened(project);
        return { revision, ...review.queue };
      });
      return items;
    },
  });

/** 確認を待っている音か。 直せない違反で止まっているものも、手を待っている。 */
export const awaitsReview = ({ state }: Pick<ReviewItem, "state">) =>
  state === "IN_QUEUE" || state === "BLOCKED";

const OutdatedRowsDocument = graphql(`
  query OutdatedRows($lease: ProjectLease!) {
    project(lease: $lease) {
      __typename
      ... on Project {
        review {
          outdatedRows
        }
      }
      ... on Problem {
        message
      }
    }
  }
`);

/** モデルが変わって古くなった推定を持つ行（`REQ-75FAYQ`）。 */
export const outdatedRowsQuery = (lease: ProjectLease) =>
  read(OutdatedRowsDocument, { lease }, ({ project }) => opened(project).review.outdatedRows);

const BeginEditingDocument = graphql(`
  mutation BeginEditing($lease: ProjectLease!) {
    beginEditing(input: { lease: $lease }) {
      outcome {
        __typename
        ... on EditingBegan {
          session {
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

const EndEditingDocument = graphql(`
  mutation EndEditing($lease: ProjectLease!, $session: EditingSessionId!) {
    endEditing(input: { lease: $lease, session: $session }) {
      outcome {
        __typename
      }
    }
  }
`);

/** 編集の区間を開いて走らせ、終わったら閉じる（`DEC-VGD9QK`）。 */
const whileEditing = async <T>(
  lease: ProjectLease,
  run: (session: EditingSessionId) => Promise<T>,
): Promise<T> => {
  const { outcome } = (await execute(BeginEditingDocument, { lease })).beginEditing;
  if (outcome.__typename !== "EditingBegan") throw new Error(outcome.message);
  const session = outcome.session.id;
  try {
    return await run(session);
  } finally {
    try {
      await execute(EndEditingDocument, { lease, session });
    } catch {
      // 閉じられなくても、`run` の結果は変わらない。 残った区間は貸与と一緒に終わる。
    }
  }
};

/**
 * 版を送る直前に読んで送る。
 *
 * 画面を開いたときの版は送らない。 マイクを開くだけでも版は進む。 それでも衝突したら、
 * 1回だけ読み直して送り直す。 中身の違う指示になるので、2回目は別の `operationId` で送る。
 */
const atLatest = async <T extends { __typename: string }>(
  operationId: OperationId,
  latest: () => Promise<Revision>,
  send: (at: { operationId: OperationId; baseRevision: Revision }) => Promise<T>,
): Promise<T> => {
  const outcome = await send({ operationId, baseRevision: await latest() });
  if (outcome.__typename !== "RevisionConflict") return outcome;
  return send({ operationId: newOperationId(), baseRevision: await latest() });
};

const ConfirmEntryDocument = graphql(`
  mutation ConfirmEntry(
    $lease: ProjectLease!
    $session: EditingSessionId!
    $operationId: OperationId!
    $baseRevision: Revision!
    $entry: EntryId!
  ) {
    confirmEntry(
      input: {
        lease: $lease
        session: $session
        operationId: $operationId
        baseRevision: $baseRevision
        entry: $entry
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
 * 1件を確かめて確定する（`OBL-ACQ1GX`）。 確定できなかった理由は投げる。
 *
 * 見ていた切り出しのままのときだけ送る。 推定し直しは背後でも走るので、確かめないと
 * 見ていない値が確定する。
 */
export const confirmEntry = async (
  queryClient: QueryClient,
  {
    lease,
    take,
    cut,
    operationId,
  }: { lease: ProjectLease; take: TakeId; cut: Cut; operationId: OperationId },
): Promise<void> => {
  const latest = async () => {
    const now = await readCuts(lease, take);
    queryClient.setQueryData(cutsQuery(lease, take).queryKey, now);
    const same = now.cuts.find(({ id }) => id === cut.id);
    if (JSON.stringify(same) !== JSON.stringify(cut)) {
      throw new Error("見ているあいだに、この音の切り出しが変わりました。見直してください。");
    }
    return now.revision;
  };
  const outcome = await whileEditing(lease, (session) =>
    atLatest(
      operationId,
      latest,
      async (at) =>
        (await execute(ConfirmEntryDocument, { lease, session, entry: cut.id, ...at })).confirmEntry
          .outcome,
    ),
  );
  if (outcome.__typename !== "EntryConfirmed") throw new Error(outcome.message);
};

/** 確認の意図に添える版。 */
const latestRevision = async (lease: ProjectLease) =>
  opened((await execute(ReviewSummaryDocument, { lease })).project).revision;

const ConfirmPendingEntriesDocument = graphql(`
  mutation ConfirmPendingEntries(
    $lease: ProjectLease!
    $session: EditingSessionId!
    $operationId: OperationId!
    $baseRevision: Revision!
  ) {
    confirmPendingEntries(
      input: {
        lease: $lease
        session: $session
        operationId: $operationId
        baseRevision: $baseRevision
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

/** 確認待ちをまとめて確定する（`OBL-2D74VR`）。 確定できなかった理由は投げる。 */
export const confirmPendingEntries = async ({
  lease,
  operationId,
}: {
  lease: ProjectLease;
  operationId: OperationId;
}): Promise<void> => {
  const outcome = await whileEditing(lease, (session) =>
    atLatest(
      operationId,
      () => latestRevision(lease),
      async (at) =>
        (await execute(ConfirmPendingEntriesDocument, { lease, session, ...at }))
          .confirmPendingEntries.outcome,
    ),
  );
  if (outcome.__typename !== "PendingEntriesConfirmed") throw new Error(outcome.message);
};

const SwitchReviewModeDocument = graphql(`
  mutation SwitchReviewMode($lease: ProjectLease!, $operationId: OperationId!, $mode: ReviewMode!) {
    switchReviewMode(input: { lease: $lease, operationId: $operationId, mode: $mode }) {
      outcome {
        __typename
        ... on Problem {
          message
        }
      }
    }
  }
`);

/** 個別確認をやめた先。 個別確認へは戻れない（`INV-PA4P17`）。 */
export type LeavingMode = Exclude<ReviewMode, "INDIVIDUAL">;

/** 個別確認をやめる（`OBL-2D74VR`）。 やめられなかった理由は投げる。 */
export const switchReviewMode = async (variables: {
  lease: ProjectLease;
  operationId: OperationId;
  mode: LeavingMode;
}): Promise<void> => {
  const { outcome } = (await execute(SwitchReviewModeDocument, variables)).switchReviewMode;
  if (outcome.__typename !== "ReviewModeSwitched") throw new Error(outcome.message);
};

const RequestRetakeDocument = graphql(`
  mutation RequestRetake(
    $lease: ProjectLease!
    $operationId: OperationId!
    $baseRevision: Revision!
    $entry: EntryId!
  ) {
    requestRetake(
      input: {
        lease: $lease
        operationId: $operationId
        baseRevision: $baseRevision
        entry: $entry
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
 * 値を直さずに録り直しへ回す（`OBL-8XMT2S`）。 回せなかった理由は投げる。
 *
 * 音を未推定へ戻すだけで、録り始めはしない。
 */
export const requestRetake = async ({
  lease,
  operationId,
  entry,
}: {
  lease: ProjectLease;
  operationId: OperationId;
  entry: EntryId;
}): Promise<void> => {
  const outcome = await atLatest(
    operationId,
    () => latestRevision(lease),
    async (at) =>
      (await execute(RequestRetakeDocument, { lease, entry, ...at })).requestRetake.outcome,
  );
  if (outcome.__typename !== "RetakeRequested") throw new Error(outcome.message);
};

const RevertBoundaryDocument = graphql(`
  mutation RevertBoundary(
    $lease: ProjectLease!
    $session: EditingSessionId!
    $operationId: OperationId!
    $baseRevision: Revision!
    $entry: EntryId!
    $slot: BoundarySlot!
  ) {
    revertBoundary(
      input: {
        lease: $lease
        session: $session
        operationId: $operationId
        baseRevision: $baseRevision
        entry: $entry
        slot: $slot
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

/** 固定を解いて推定へ戻す（`OBL-1KF4J4`）。 戻せなかった理由は投げる。 */
export const revertBoundary = async ({
  lease,
  operationId,
  entry,
  slot,
}: {
  lease: ProjectLease;
  operationId: OperationId;
  entry: EntryId;
  slot: BoundarySlot;
}): Promise<void> => {
  const outcome = await whileEditing(lease, (session) =>
    atLatest(
      operationId,
      () => latestRevision(lease),
      async (at) =>
        (await execute(RevertBoundaryDocument, { lease, session, entry, slot, ...at }))
          .revertBoundary.outcome,
    ),
  );
  if (outcome.__typename !== "BoundaryReverted") throw new Error(outcome.message);
};

const ValidateEntriesDocument = graphql(`
  mutation ValidateEntries($lease: ProjectLease!, $operationId: OperationId!) {
    validateEntries(input: { lease: $lease, operationId: $operationId }) {
      outcome {
        __typename
        ... on EntriesValidated {
          repaired
          blocked
        }
        ... on Problem {
          message
        }
      }
    }
  }
`);

/**
 * 書き出す前の検証（`REQ-JM8TNV`）。 直せるものは直し、直せないものは止める。
 * 検証できなかった理由は投げる。
 */
export const validateEntries = async (lease: ProjectLease) => {
  const { outcome } = (
    await execute(ValidateEntriesDocument, { lease, operationId: newOperationId() })
  ).validateEntries;
  if (outcome.__typename !== "EntriesValidated") throw new Error(outcome.message);
  return { repaired: outcome.repaired, blocked: outcome.blocked };
};
