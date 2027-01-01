/*
 * サブバンクの枠の読み。 外枠の木、音源の画面、収録の画面が同じ1つを読む。
 */
import { queryOptions } from "@tanstack/react-query";

import { graphql } from "~/gql";
import type { RecordingMethod, SubbanksQuery } from "~/gql/graphql";
import { graphqlQuery } from "~/lib/graphql/client";
import type { ProjectLease, Revision, SubbankId } from "~/lib/graphql/scalars";

export const SubbanksDocument = graphql(`
  query Subbanks($lease: ProjectLease!) {
    project(lease: $lease) {
      __typename
      ... on Project {
        revision
        recording {
          subbanks {
            id
            voiceColor
            method
            tone {
              midi
              name
            }
            hasTakes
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

export type Subbank = {
  id: SubbankId;
  voiceColor: string | null;
  method: RecordingMethod;
  tone: { midi: number; name: string };
  hasTakes: boolean;
  progress: { recordedRows: number; rows: number };
};

/** 枠と、それを読んだ版。 開き直して貸与が切れていれば投げる。 */
export const readSubbanks = ({
  project,
}: SubbanksQuery): { revision: Revision; subbanks: Subbank[] } => {
  if (project.__typename !== "Project") throw new Error(project.message);
  return {
    revision: project.revision,
    subbanks: project.recording.subbanks.map((s) => ({ ...s, voiceColor: s.voiceColor ?? null })),
  };
};

/**
 * `lease` が `null` のまま走らせない。 呼ぶ側は `ProjectGate` の中に置くか、`enabled` で止める。
 */
export const subbanksQuery = (lease: ProjectLease | null) =>
  queryOptions({
    ...graphqlQuery(SubbanksDocument, { lease: lease as ProjectLease }),
    select: (data) => readSubbanks(data).subbanks,
  });
