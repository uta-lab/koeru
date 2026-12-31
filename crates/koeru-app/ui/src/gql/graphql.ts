/* eslint-disable */
import type { DateTime, OperationId, ProjectId, ProjectLease } from '../lib/graphql/scalars';
import type { DocumentTypeDecoration } from '@graphql-typed-document-node/core';
/** Internal type. DO NOT USE DIRECTLY. */
type Exact<T extends { [key: string]: unknown }> = { [K in keyof T]: T[K] };
/** Internal type. DO NOT USE DIRECTLY. */
export type Incremental<T> = T | { [P in keyof T]?: P extends ' $fragmentName' | '__typename' ? T[P] : never };
/** 同意の状態。 送るのは `GRANTED` のときだけ。 */
export type ConsentState =
  | 'GRANTED'
  /** 訊いておらず、同意も無い。 */
  | 'NOT_ASKED'
  /** 同意を撤回した。 */
  | 'REVOKED';

/** 同意の単位。 */
export type ConsentSubject =
  | 'CRASH_REPORTS'
  | 'USAGE';

export type PrivacyPanel_PrivacySettingsFragment = { usage: ConsentState, crashReports: ConsentState, lastSentAt: DateTime | null } & { ' $fragmentName'?: 'PrivacyPanel_PrivacySettingsFragment' };

export type OpenProjectMutationVariables = Exact<{
  project: ProjectId;
}>;


export type OpenProjectMutation = { openProject: { outcome:
      | { __typename: 'CapabilityUnavailable', message: string }
      | { __typename: 'ProjectOpened', lease: ProjectLease }
      | { __typename: 'RecoveryRequired', message: string }
      | { __typename: 'ReferenceNotFound', message: string }
      | { __typename: 'ResourceBusy', message: string }
      | { __typename: 'StorageProblem', message: string }
     } };

export type PrivacyQueryVariables = Exact<{ [key: string]: never; }>;


export type PrivacyQuery = { privacy: { ' $fragmentRefs'?: { 'PrivacyPanel_PrivacySettingsFragment': PrivacyPanel_PrivacySettingsFragment } } };

export type ChoosePrivacyConsentMutationVariables = Exact<{
  operationId: OperationId;
  subject: ConsentSubject;
  granted: boolean;
}>;


export type ChoosePrivacyConsentMutation = { choosePrivacyConsent: { outcome:
      | { __typename: 'OperationIdReused', message: string }
      | { __typename: 'PrivacyConsentChosen', privacy: { ' $fragmentRefs'?: { 'PrivacyPanel_PrivacySettingsFragment': PrivacyPanel_PrivacySettingsFragment } } }
      | { __typename: 'StorageProblem', message: string }
     } };

export class TypedDocumentString<TResult, TVariables>
  extends String
  implements DocumentTypeDecoration<TResult, TVariables>
{
  __apiType?: NonNullable<DocumentTypeDecoration<TResult, TVariables>['__apiType']>;
  private value: string;
  public __meta__?: Record<string, any> | undefined;

  constructor(value: string, __meta__?: Record<string, any> | undefined) {
    super(value);
    this.value = value;
    this.__meta__ = __meta__;
  }

  override toString(): string & DocumentTypeDecoration<TResult, TVariables> {
    return this.value;
  }
}
export const PrivacyPanel_PrivacySettingsFragmentDoc = new TypedDocumentString(`
    fragment PrivacyPanel_PrivacySettings on PrivacySettings {
  usage
  crashReports
  lastSentAt
}
    `, {"fragmentName":"PrivacyPanel_PrivacySettings"}) as unknown as TypedDocumentString<PrivacyPanel_PrivacySettingsFragment, unknown>;
export const OpenProjectDocument = new TypedDocumentString(`
    mutation OpenProject($project: ProjectId!) {
  openProject(input: {project: $project}) {
    outcome {
      __typename
      ... on ProjectOpened {
        lease
      }
      ... on Problem {
        message
      }
    }
  }
}
    `, {"hash":"sha256:80582ed73fc561f37f3d47e7c665bfdce3a002857f8caab569f9f7836fa95a3c"}) as unknown as TypedDocumentString<OpenProjectMutation, OpenProjectMutationVariables>;
export const PrivacyDocument = new TypedDocumentString(`
    query Privacy {
  privacy {
    ...PrivacyPanel_PrivacySettings
  }
}
    fragment PrivacyPanel_PrivacySettings on PrivacySettings {
  usage
  crashReports
  lastSentAt
}`, {"hash":"sha256:f566dbde1960e5c49c94e393146af19092af9f5eaaf87fd829434f08cf2ea856"}) as unknown as TypedDocumentString<PrivacyQuery, PrivacyQueryVariables>;
export const ChoosePrivacyConsentDocument = new TypedDocumentString(`
    mutation ChoosePrivacyConsent($operationId: OperationId!, $subject: ConsentSubject!, $granted: Boolean!) {
  choosePrivacyConsent(
    input: {operationId: $operationId, subject: $subject, granted: $granted}
  ) {
    outcome {
      __typename
      ... on PrivacyConsentChosen {
        privacy {
          ...PrivacyPanel_PrivacySettings
        }
      }
      ... on Problem {
        message
      }
    }
  }
}
    fragment PrivacyPanel_PrivacySettings on PrivacySettings {
  usage
  crashReports
  lastSentAt
}`, {"hash":"sha256:c77419b175abbb0d4bd5b08a5f18ab97e24695128affa48609cedcb4567055a8"}) as unknown as TypedDocumentString<ChoosePrivacyConsentMutation, ChoosePrivacyConsentMutationVariables>;