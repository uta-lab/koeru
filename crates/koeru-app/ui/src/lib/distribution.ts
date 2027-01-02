/*
 * 配布の面の読みと書き。 音源の画面の配り物の部品と、立ち絵が同じものを読む。
 */
import {
  hashKey,
  queryOptions,
  useMutation,
  useMutationState,
  useQueryClient,
} from "@tanstack/react-query";

import { useProjectLease } from "~/components/project-gate";
import { graphql } from "~/gql";
import type {
  ImageRole,
  PackageContentsQuery,
  PackageImageQuery,
  PackageReadinessQuery,
  PackageReleasesQuery,
  PackageSettingsQuery,
  RecordingMethod,
} from "~/gql/graphql";
import { execute, graphqlQuery, newOperationId } from "~/lib/graphql/client";
import type { ProjectLease } from "~/lib/graphql/scalars";
import { api } from "~/lib/ipc";
import { ledgerKey } from "~/lib/queries";

/** 貸与。 配り物の部品は `ProjectGate` の中にあるので、開いていないことは起きない。 */
export const useOpenedLease = (): ProjectLease => {
  const lease = useProjectLease();
  if (lease === null) throw new Error("音源が開かれていません");
  return lease;
};

const SettingsDocument = graphql(`
  query PackageSettings($lease: ProjectLease!) {
    project(lease: $lease) {
      __typename
      ... on Project {
        distribution {
          settings {
            distributionName
            profile
            author
            voice
            sample
            web
            version
            portraitOpacity
            toneRangeNote
            terms
            creditExample
            contact
            disclaimer
            characterNote
          }
        }
      }
      ... on Problem {
        message
      }
    }
  }
`);

const ReadinessDocument = graphql(`
  query PackageReadiness($lease: ProjectLease!) {
    project(lease: $lease) {
      __typename
      ... on Project {
        distribution {
          readiness {
            mayExport
            availableProfiles
            fileCount
            aliasCount
            missingTargets {
              renderedAlias
            }
            requiredTableKnown
            settingsReviewed
            findings {
              code
              file
              alias
              row
              detail
            }
            unencodable {
              place
              label
              chars
              suggestion
              row
            }
            downgrades {
              method
              duplicatedBytes
            }
            materials {
              nonNfcNames
              clippedTakes {
                row
                clippedRuns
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

const ImageDocument = graphql(`
  query PackageImage($lease: ProjectLease!, $icon: Boolean!, $portrait: Boolean!) {
    project(lease: $lease) {
      __typename
      ... on Project {
        distribution {
          icon @include(if: $icon) {
            content
          }
          portrait @include(if: $portrait) {
            content
          }
        }
      }
      ... on Problem {
        message
      }
    }
  }
`);

const ContentsDocument = graphql(`
  query PackageContents($lease: ProjectLease!) {
    project(lease: $lease) {
      __typename
      ... on Project {
        distribution {
          contents {
            name
            bytes
          }
        }
      }
      ... on Problem {
        message
      }
    }
  }
`);

const ReleasesDocument = graphql(`
  query PackageReleases($lease: ProjectLease!) {
    project(lease: $lease) {
      __typename
      ... on Project {
        distribution {
          releases {
            id
            version
            aliasCount
            archiveName
            releasedAt
          }
        }
      }
      ... on Problem {
        message
      }
    }
  }
`);

/** 配布の面を取り出す。 開き直して貸与が切れていれば投げる。 */
const facet = <F>({
  project,
}: {
  project:
    | { __typename: "Project"; distribution: F }
    | { __typename: "ProjectLeaseExpired"; message: string };
}): F => {
  if (project.__typename !== "Project") throw new Error(project.message);
  return project.distribution;
};

export type PackageSettings = Extract<
  PackageSettingsQuery["project"],
  { __typename: "Project" }
>["distribution"]["settings"];

export const packageSettingsQuery = (lease: ProjectLease) =>
  queryOptions({
    ...graphqlQuery(SettingsDocument, { lease }),
    select: (data: PackageSettingsQuery) => facet(data).settings,
  });

/**
 * いま書き出せるか（`REQ-PE3VX3`）。
 *
 * 読む前に旧い検証を通す。 SDL の `mayExport` は直すところが残った5値を書き出せないと
 * 答えるが、直す口が GraphQL にまだ無い。 通さないと、押せば直って出せるものが押せなくなる。
 */
export const packageReadinessQuery = (lease: ProjectLease) =>
  queryOptions({
    ...graphqlQuery(ReadinessDocument, { lease }),
    queryFn: async ({ client, queryKey }) => {
      const [fixed, blocked] = await api.validateOtos();
      try {
        return await execute(ReadinessDocument, { lease });
      } finally {
        // 検証は台帳を書く。 先に読んだ確認の件数などを取り直す。 自分は外す——直せない値は
        // 読むたびに返るので、含めると読み直しが止まらない。 読み終えてから頼むのは、
        // 最初の読みが飛んでいる間の無効化は、その古い答えで消えるため。
        if (fixed > 0 || blocked.length > 0) {
          const own = hashKey(queryKey);
          void client.invalidateQueries({
            queryKey: ledgerKey,
            predicate: (q) => q.queryHash !== own,
          });
        }
      }
    },
    select: (data: PackageReadinessQuery) => facet(data).readiness,
  });

/** 選んである絵の中身（base64）。 選んでいなければ `null`。 */
export const packageImageQuery = (lease: ProjectLease | null, role: ImageRole) =>
  queryOptions({
    ...graphqlQuery(ImageDocument, {
      lease: lease as ProjectLease,
      icon: role === "ICON",
      portrait: role === "PORTRAIT",
    }),
    select: (data: PackageImageQuery) => {
      const { icon, portrait } = facet(data);
      return (role === "ICON" ? icon : portrait)?.content ?? null;
    },
  });

export const packageContentsQuery = (lease: ProjectLease) =>
  queryOptions({
    ...graphqlQuery(ContentsDocument, { lease }),
    select: (data: PackageContentsQuery) => facet(data).contents,
  });

export const releasesQuery = (lease: ProjectLease) =>
  queryOptions({
    ...graphqlQuery(ReleasesDocument, { lease }),
    select: (data: PackageReleasesQuery) => facet(data).releases,
  });

const ReplaceImage = graphql(`
  mutation ReplacePackageImage(
    $lease: ProjectLease!
    $operationId: OperationId!
    $role: ImageRole!
    $file: FileInput!
  ) {
    replaceDistributionImage(
      input: { lease: $lease, operationId: $operationId, role: $role, file: $file }
    ) {
      outcome {
        __typename
        ... on Problem {
          message
        }
        ... on InvalidRequest {
          violations {
            code
          }
        }
      }
    }
  }
`);

const RemoveImage = graphql(`
  mutation RemovePackageImage(
    $lease: ProjectLease!
    $operationId: OperationId!
    $role: ImageRole!
  ) {
    removeDistributionImage(input: { lease: $lease, operationId: $operationId, role: $role }) {
      outcome {
        __typename
        ... on Problem {
          message
        }
      }
    }
  }
`);

/** base64 の絵を、画面に出せる URL にする。 使い終わったら剥がす。 */
export const imageUrl = (content: string) =>
  URL.createObjectURL(new Blob([Uint8Array.from(atob(content), (c) => c.charCodeAt(0))]));

/** 受け付けない絵の言い方。 契約の `InvalidRequest` は理由を code で持つ。 */
const IMAGE_REJECTIONS: Record<string, string> = {
  "icon.undecodable": "画像として読めない",
  "icon.too_large": "絵が大きすぎる",
};

const base64Of = (file: File): Promise<string> =>
  new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.addEventListener("load", () => {
      // `readAsDataURL` の結果は文字列。
      const url = reader.result as string;
      resolve(url.slice(url.indexOf(",") + 1));
    });
    reader.addEventListener("error", () => reject(new Error("画像を読めませんでした。")));
    reader.readAsDataURL(file);
  });

/** 絵を入れ替える。 `null` は外す。 断られたら、理由を持って投げる。 */
export const putPackageImage = async (
  lease: ProjectLease,
  role: ImageRole,
  file: File | null,
): Promise<void> => {
  const common = { lease, operationId: newOperationId(), role };
  if (file === null) {
    const { outcome } = (await execute(RemoveImage, common)).removeDistributionImage;
    if (outcome.__typename !== "DistributionImageRemoved") throw new Error(outcome.message);
    return;
  }
  const { outcome } = (
    await execute(ReplaceImage, {
      ...common,
      file: { name: file.name, content: await base64Of(file) },
    })
  ).replaceDistributionImage;
  if (outcome.__typename === "DistributionImageReplaced") return;
  const code = outcome.__typename === "InvalidRequest" ? outcome.violations[0]?.code : undefined;
  throw new Error(IMAGE_REJECTIONS[code ?? ""] ?? outcome.message);
};

const PrepareExport = graphql(`
  mutation PrepareExport($lease: ProjectLease!, $method: RecordingMethod) {
    prepareExport(input: { lease: $lease, method: $method }) {
      outcome {
        __typename
        ... on ExportPrepared {
          plan {
            id
            normalizedNames
          }
        }
        ... on Problem {
          message
        }
      }
    }
  }
`);

const CommitExport = graphql(`
  mutation CommitExport($lease: ProjectLease!, $operationId: OperationId!, $plan: ExportPlanId!) {
    commitExport(input: { lease: $lease, operationId: $operationId, plan: $plan }) {
      outcome {
        __typename
        ... on ReleasePublished {
          release {
            id
            archiveName
          }
        }
        ... on Problem {
          message
        }
      }
    }
  }
`);

/** 計画と確定のあいだに台帳が進んだときに、作り直す回数の上限。 */
const PLAN_ATTEMPTS = 3;

/**
 * 書き出す（`OBL-7ZW7JC`）。 `method` が `null` なら音源の方式で、そうでなければ下位方式で
 * （`REQ-Z29XFW`）。
 *
 * 先に旧い検証を通す。 計画は何も直さないので、直すところが残っていると断られる。
 * 台帳が進んで確定できなかったときは、何も出ていないので計画から作り直す。
 */
const exportRelease = async (lease: ProjectLease, method: RecordingMethod | null) => {
  await api.validateOtos();
  for (let attempt = 1; ; attempt++) {
    const prepared = (await execute(PrepareExport, { lease, method })).prepareExport.outcome;
    if (prepared.__typename !== "ExportPrepared") throw new Error(prepared.message);
    const { outcome } = (
      await execute(CommitExport, {
        lease,
        operationId: newOperationId(),
        plan: prepared.plan.id,
      })
    ).commitExport;
    if (outcome.__typename === "ReleasePublished") {
      return { release: outcome.release, renamed: prepared.plan.normalizedNames };
    }
    if (outcome.__typename !== "RevisionConflict" || attempt === PLAN_ATTEMPTS) {
      throw new Error(outcome.message);
    }
  }
};

/**
 * 書き出しの1回と、いま走っている書き出し。
 *
 * 走っているかは部品の状態ではなく、キャッシュに訊く。 途中で画面を離れて戻ると
 * 部品は作り直され、自分の状態だけを見ると2回目が押せてしまう。
 */
export const useExportRelease = () => {
  const lease = useOpenedLease();
  const queryClient = useQueryClient();
  const mutationKey = ["export-release", lease];
  const run = useMutation({
    mutationKey,
    mutationFn: (method: RecordingMethod | null) => exportRelease(lease, method),
    onSettled: () => void queryClient.invalidateQueries({ queryKey: ledgerKey }),
  });
  const running = useMutationState({
    filters: { mutationKey, status: "pending" },
    select: (m) => m.state.variables as RecordingMethod | null,
  });
  return { run, running };
};
