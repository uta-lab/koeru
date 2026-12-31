/*
 * ライブラリ（声の一覧）の読みと、開かずに効く指示。 一覧は複数の画面が読む。
 */
import { graphql } from "~/gql";
import { execute, graphqlQuery, newOperationId } from "~/lib/graphql/client";
import type { ProjectId } from "~/lib/graphql/scalars";

/*
 * `displayName` は枝で型が違う（読めない音源は `null` がある）ので、別名で引く。
 */
export const LibraryDocument = graphql(`
  query Library {
    library {
      projects {
        ...VoiceTile_ProjectListing
        __typename
        ... on ProjectSummary {
          id
          displayName
          voice {
            color {
              hue
              chroma
              lightness
            }
            imageColor
          }
        }
        ... on UnreadableProject {
          id
          unreadableName: displayName
        }
      }
    }
  }
`);

/** 一覧の読み。 テイクが確定すると到達度が動くので、台帳の鍵の下に置く。 */
export const libraryQuery = () => graphqlQuery(LibraryDocument, {}, { onLedger: true });

export const RenameProjectDocument = graphql(`
  mutation RenameProject($operationId: OperationId!, $project: ProjectId!, $displayName: String!) {
    renameProject(
      input: { operationId: $operationId, project: $project, displayName: $displayName }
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

/** 表示名を変える（`DEC-DC5MGR`）。 変えられなかった理由は投げる。 */
export const renameProject = async (id: string, displayName: string): Promise<void> => {
  const { renameProject: payload } = await execute(RenameProjectDocument, {
    operationId: newOperationId(),
    project: id as ProjectId,
    displayName,
  });
  const { outcome } = payload;
  if (outcome.__typename !== "ProjectRenamed") throw new Error(outcome.message);
};
