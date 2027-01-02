/*
 * story 用の、配布の面の答え。
 */
import type { Decorator } from "@storybook/react-vite";
import { mocked } from "storybook/test";

import { ProjectGate, ProjectSession } from "~/components/project-gate";
import { 開ける } from "~/components/project-gate/open.mock";
import {
  PackageContentsDocument,
  PackageImageDocument,
  PackageReadinessDocument,
  PackageReleasesDocument,
  PackageSettingsDocument,
} from "~/gql/graphql";
import type {
  PackageContentsQuery,
  PackageReadinessQuery,
  PackageReleasesQuery,
  PackageSettingsQuery,
} from "~/gql/graphql";
import { on } from "~/lib/graphql/bridge.mock";
import { api } from "~/lib/ipc";

type Opened<Q extends { project: unknown }> = Extract<Q["project"], { distribution: unknown }>;

export type Settings = Opened<PackageSettingsQuery>["distribution"]["settings"];
export type Readiness = Opened<PackageReadinessQuery>["distribution"]["readiness"];
export type Contents = Opened<PackageContentsQuery>["distribution"]["contents"];
export type Releases = Opened<PackageReleasesQuery>["distribution"]["releases"];

export const settings: Settings = {
  distributionName: "koeru",
  profile: "BOTH",
  author: null,
  voice: null,
  sample: null,
  web: null,
  version: "1.0",
  portraitOpacity: 1,
  toneRangeNote: null,
  terms: null,
  creditExample: null,
  contact: null,
  disclaimer: null,
  characterNote: null,
};

export const ready: Readiness = {
  mayExport: true,
  availableProfiles: ["CLASSIC", "OPEN_UTAU", "BOTH"],
  fileCount: 210,
  aliasCount: 102,
  missingTargets: [],
  requiredTableKnown: true,
  settingsReviewed: true,
  findings: [],
  unencodable: [],
  downgrades: [],
  materials: { nonNfcNames: [], clippedTakes: [] },
};

const project = <D,>(distribution: D) => ({
  project: { __typename: "Project" as const, distribution },
});

type Answers = {
  settings?: Settings;
  readiness?: Readiness;
  contents?: Contents;
  releases?: Releases;
  /** base64。 */
  icon?: string | null;
  portrait?: string | null;
};

/** 配布の面の読みすべてに答える。 */
export const 配布の面 = (answers: Answers = {}) => {
  開ける();
  // 書き出せるかを読む前と、書き出す前に通る旧い検証。
  mocked(api.validateOtos).mockResolvedValue([0, []]);
  on(PackageSettingsDocument).respond(() => project({ settings: answers.settings ?? settings }));
  on(PackageReadinessDocument).respond(() => project({ readiness: answers.readiness ?? ready }));
  on(PackageContentsDocument).respond(() => project({ contents: answers.contents ?? [] }));
  on(PackageReleasesDocument).respond(() => project({ releases: answers.releases ?? [] }));
  on(PackageImageDocument).respond(({ icon, portrait }) => {
    const image = (content: string | null | undefined) => (content == null ? null : { content });
    return project({
      ...(icon && { icon: image(answers.icon) }),
      ...(portrait && { portrait: image(answers.portrait) }),
    });
  });
};

const VOICE = "11111111-1111-4111-8111-111111111111";

/** 配り物の部品は、開いた音源の中で読む。 */
export const 開いた音源の中: Decorator = (Story) => (
  <ProjectSession id={VOICE}>
    <ProjectGate>{Story()}</ProjectGate>
  </ProjectSession>
);
