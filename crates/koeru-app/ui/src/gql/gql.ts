/* eslint-disable */
import * as types from './graphql';



/**
 * Map of all GraphQL operations in the project.
 *
 * This map has several performance disadvantages:
 * 1. It is not tree-shakeable, so it will include all operations in the project.
 * 2. It is not minifiable, so the string of a GraphQL query will be multiple times inside the bundle.
 * 3. It does not support dead code elimination, so it will add unused operations.
 *
 * Therefore it is highly recommended to use the babel or swc plugin for production.
 * Learn more about it here: https://the-guild.dev/graphql/codegen/plugins/presets/preset-client#reducing-bundle-size
 */
type Documents = {
    "\n  fragment PrivacyPanel_PrivacySettings on PrivacySettings {\n    usage\n    crashReports\n    lastSentAt\n  }\n": typeof types.PrivacyPanel_PrivacySettingsFragmentDoc,
    "\n  mutation OpenProject($project: ProjectId!) {\n    openProject(input: { project: $project }) {\n      outcome {\n        __typename\n        ... on ProjectOpened {\n          lease\n        }\n        ... on Problem {\n          message\n        }\n      }\n    }\n  }\n": typeof types.OpenProjectDocument,
    "\n  query Privacy {\n    privacy {\n      ...PrivacyPanel_PrivacySettings\n    }\n  }\n": typeof types.PrivacyDocument,
    "\n  mutation ChoosePrivacyConsent(\n    $operationId: OperationId!\n    $subject: ConsentSubject!\n    $granted: Boolean!\n  ) {\n    choosePrivacyConsent(\n      input: { operationId: $operationId, subject: $subject, granted: $granted }\n    ) {\n      outcome {\n        __typename\n        ... on PrivacyConsentChosen {\n          privacy {\n            ...PrivacyPanel_PrivacySettings\n          }\n        }\n        ... on Problem {\n          message\n        }\n      }\n    }\n  }\n": typeof types.ChoosePrivacyConsentDocument,
};
const documents: Documents = {
    "\n  fragment PrivacyPanel_PrivacySettings on PrivacySettings {\n    usage\n    crashReports\n    lastSentAt\n  }\n": types.PrivacyPanel_PrivacySettingsFragmentDoc,
    "\n  mutation OpenProject($project: ProjectId!) {\n    openProject(input: { project: $project }) {\n      outcome {\n        __typename\n        ... on ProjectOpened {\n          lease\n        }\n        ... on Problem {\n          message\n        }\n      }\n    }\n  }\n": types.OpenProjectDocument,
    "\n  query Privacy {\n    privacy {\n      ...PrivacyPanel_PrivacySettings\n    }\n  }\n": types.PrivacyDocument,
    "\n  mutation ChoosePrivacyConsent(\n    $operationId: OperationId!\n    $subject: ConsentSubject!\n    $granted: Boolean!\n  ) {\n    choosePrivacyConsent(\n      input: { operationId: $operationId, subject: $subject, granted: $granted }\n    ) {\n      outcome {\n        __typename\n        ... on PrivacyConsentChosen {\n          privacy {\n            ...PrivacyPanel_PrivacySettings\n          }\n        }\n        ... on Problem {\n          message\n        }\n      }\n    }\n  }\n": types.ChoosePrivacyConsentDocument,
};

/**
 * The graphql function is used to parse GraphQL queries into a document that can be used by GraphQL clients.
 */
export function graphql(source: "\n  fragment PrivacyPanel_PrivacySettings on PrivacySettings {\n    usage\n    crashReports\n    lastSentAt\n  }\n"): typeof import('./graphql').PrivacyPanel_PrivacySettingsFragmentDoc;
/**
 * The graphql function is used to parse GraphQL queries into a document that can be used by GraphQL clients.
 */
export function graphql(source: "\n  mutation OpenProject($project: ProjectId!) {\n    openProject(input: { project: $project }) {\n      outcome {\n        __typename\n        ... on ProjectOpened {\n          lease\n        }\n        ... on Problem {\n          message\n        }\n      }\n    }\n  }\n"): typeof import('./graphql').OpenProjectDocument;
/**
 * The graphql function is used to parse GraphQL queries into a document that can be used by GraphQL clients.
 */
export function graphql(source: "\n  query Privacy {\n    privacy {\n      ...PrivacyPanel_PrivacySettings\n    }\n  }\n"): typeof import('./graphql').PrivacyDocument;
/**
 * The graphql function is used to parse GraphQL queries into a document that can be used by GraphQL clients.
 */
export function graphql(source: "\n  mutation ChoosePrivacyConsent(\n    $operationId: OperationId!\n    $subject: ConsentSubject!\n    $granted: Boolean!\n  ) {\n    choosePrivacyConsent(\n      input: { operationId: $operationId, subject: $subject, granted: $granted }\n    ) {\n      outcome {\n        __typename\n        ... on PrivacyConsentChosen {\n          privacy {\n            ...PrivacyPanel_PrivacySettings\n          }\n        }\n        ... on Problem {\n          message\n        }\n      }\n    }\n  }\n"): typeof import('./graphql').ChoosePrivacyConsentDocument;


export function graphql(source: string) {
  return (documents as any)[source] ?? {};
}
