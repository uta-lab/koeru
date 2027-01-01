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
    "\n  fragment ItemList_RecordingRow on RecordingRow {\n    id\n    prompt\n    unitCount\n    taken: takes(window: { offset: 0, limit: 1 }) {\n      total\n    }\n  }\n": typeof types.ItemList_RecordingRowFragmentDoc,
    "\n  query MethodPresets($toneCount: Int!) {\n    catalog {\n      methodPresets(toneCount: $toneCount) {\n        id\n        label\n        summary\n        rowCount\n        unitCount\n        estimatedSeconds\n        passes\n        reach\n        reading\n      }\n    }\n  }\n": typeof types.MethodPresetsDocument,
    "\n  query ProjectNotices($lease: ProjectLease!) {\n    project(lease: $lease) {\n      __typename\n      ... on Project {\n        notices {\n          kind\n          ... on RulesFileRestored {\n            keptAs\n          }\n        }\n      }\n    }\n  }\n": typeof types.ProjectNoticesDocument,
    "\n  mutation DismissProjectNotice($lease: ProjectLease!, $operationId: OperationId!) {\n    dismissProjectNotice(\n      input: { lease: $lease, operationId: $operationId, kind: RULES_FILE_RESTORED }\n    ) {\n      outcome {\n        __typename\n        ... on Problem {\n          message\n        }\n      }\n    }\n  }\n": typeof types.DismissProjectNoticeDocument,
    "\n  fragment PrivacyPanel_PrivacySettings on PrivacySettings {\n    usage\n    crashReports\n    lastSentAt\n  }\n": typeof types.PrivacyPanel_PrivacySettingsFragmentDoc,
    "\n  mutation OpenProject($project: ProjectId!) {\n    openProject(input: { project: $project }) {\n      outcome {\n        __typename\n        ... on ProjectOpened {\n          lease\n        }\n        ... on Problem {\n          message\n        }\n      }\n    }\n  }\n": typeof types.OpenProjectDocument,
    "\n  fragment RecordTimeline_PitchTrack on PitchTrack {\n    hop\n    hz\n  }\n": typeof types.RecordTimeline_PitchTrackFragmentDoc,
    "\n  fragment RecordToolbar_GuideTempo on GuideTempo {\n    bpm\n    minBpm\n    maxBpm\n    stepBpm\n  }\n": typeof types.RecordToolbar_GuideTempoFragmentDoc,
    "\n  fragment TakeGenerations_Take on Take {\n    id\n    generation\n    recordedAt\n    durationMs\n    validity\n  }\n": typeof types.TakeGenerations_TakeFragmentDoc,
    "\n  query ToneCatalog {\n    catalog {\n      toneOptions {\n        midi\n        name\n      }\n      toneSuggestions {\n        label\n        tones {\n          midi\n          name\n        }\n      }\n    }\n  }\n": typeof types.ToneCatalogDocument,
    "\n  fragment VoiceTile_ProjectListing on ProjectListing {\n    __typename\n    ... on ProjectSummary {\n      displayName\n      method\n      voice {\n        covered\n        required\n        singableSongs\n        songsInBank\n        rings {\n          covered\n          total\n        }\n        color {\n          hue\n          chroma\n          lightness\n        }\n      }\n    }\n    ... on UnreadableProject {\n      unreadableName: displayName\n      message\n    }\n  }\n": typeof types.VoiceTile_ProjectListingFragmentDoc,
    "\n  query Library {\n    library {\n      projects {\n        ...VoiceTile_ProjectListing\n        __typename\n        ... on ProjectSummary {\n          id\n          displayName\n          voice {\n            color {\n              hue\n              chroma\n              lightness\n            }\n            imageColor\n          }\n        }\n        ... on UnreadableProject {\n          id\n          unreadableName: displayName\n        }\n      }\n    }\n  }\n": typeof types.LibraryDocument,
    "\n  mutation RenameProject($operationId: OperationId!, $project: ProjectId!, $displayName: String!) {\n    renameProject(\n      input: { operationId: $operationId, project: $project, displayName: $displayName }\n    ) {\n      outcome {\n        __typename\n        ... on Problem {\n          message\n        }\n      }\n    }\n  }\n": typeof types.RenameProjectDocument,
    "\n  query RecordingProgress($lease: ProjectLease!, $subbank: SubbankId) {\n    project(lease: $lease) {\n      __typename\n      ... on Project {\n        voice {\n          covered\n          required\n        }\n        recording {\n          order {\n            mode\n            upcoming(window: { offset: 0, limit: 1 }, subbank: $subbank) {\n              items {\n                id\n                prompt\n              }\n            }\n          }\n          remaining {\n            seconds\n            rows\n          }\n          subbanks {\n            tone {\n              midi\n              name\n            }\n            progress {\n              recordedRows\n              rows\n            }\n          }\n        }\n      }\n      ... on Problem {\n        message\n      }\n    }\n  }\n": typeof types.RecordingProgressDocument,
    "\n  query RecordingRows($lease: ProjectLease!, $offset: Int!) {\n    project(lease: $lease) {\n      __typename\n      ... on Project {\n        revision\n        recording {\n          rows(window: { offset: $offset, limit: 1000 }) {\n            total\n            items {\n              ...ItemList_RecordingRow\n              id\n              subbank\n              prompt\n              state\n              unitCount\n              moraCount\n              hardMoraCount\n              targets {\n                renderedAlias\n              }\n              adoptedTake\n              takes(window: { offset: 0, limit: 1000 }) {\n                items {\n                  ...TakeGenerations_Take\n                  id\n                  generation\n                  durationMs\n                  validity\n                  label\n                }\n              }\n            }\n          }\n        }\n      }\n      ... on Problem {\n        message\n      }\n    }\n  }\n": typeof types.RecordingRowsDocument,
    "\n  query UpcomingRows($lease: ProjectLease!, $offset: Int!) {\n    project(lease: $lease) {\n      __typename\n      ... on Project {\n        revision\n        recording {\n          order {\n            upcoming(window: { offset: $offset, limit: 1000 }) {\n              total\n              items {\n                id\n              }\n            }\n          }\n        }\n      }\n      ... on Problem {\n        message\n      }\n    }\n  }\n": typeof types.UpcomingRowsDocument,
    "\n  query RecordingGuide($lease: ProjectLease!) {\n    project(lease: $lease) {\n      __typename\n      ... on Project {\n        recording {\n          autoAdvanceMs\n          guideTempo {\n            ...RecordToolbar_GuideTempo\n            beatMs\n            leadInMs\n          }\n        }\n      }\n      ... on Problem {\n        message\n      }\n    }\n  }\n": typeof types.RecordingGuideDocument,
    "\n  query TakePitch($lease: ProjectLease!, $take: TakeId!) {\n    project(lease: $lease) {\n      __typename\n      ... on Project {\n        recording {\n          take(id: $take) {\n            pitch {\n              ...RecordTimeline_PitchTrack\n            }\n          }\n        }\n      }\n      ... on Problem {\n        message\n      }\n    }\n  }\n": typeof types.TakePitchDocument,
    "\n  query TakeWave($input: WaveformWindowInput!) {\n    waveformWindow(input: $input) {\n      __typename\n      ... on WaveformWindow {\n        columns {\n          low\n          high\n        }\n      }\n      ... on Problem {\n        message\n      }\n    }\n  }\n": typeof types.TakeWaveDocument,
    "\n  query RecordingSpace($lease: ProjectLease!) {\n    project(lease: $lease) {\n      __typename\n      ... on Project {\n        recording {\n          space {\n            remainingRows\n            rowsThatFit\n            sufficient\n          }\n        }\n      }\n      ... on Problem {\n        message\n      }\n    }\n  }\n": typeof types.RecordingSpaceDocument,
    "\n  mutation AdoptTake(\n    $lease: ProjectLease!\n    $operationId: OperationId!\n    $baseRevision: Revision!\n    $row: RowId!\n    $take: TakeId!\n  ) {\n    adoptTake(\n      input: {\n        lease: $lease\n        operationId: $operationId\n        baseRevision: $baseRevision\n        row: $row\n        take: $take\n      }\n    ) {\n      outcome {\n        __typename\n        ... on Problem {\n          message\n        }\n      }\n    }\n  }\n": typeof types.AdoptTakeDocument,
    "\n  mutation RenameTake(\n    $lease: ProjectLease!\n    $operationId: OperationId!\n    $take: TakeId!\n    $label: String\n  ) {\n    renameTake(input: { lease: $lease, operationId: $operationId, take: $take, label: $label }) {\n      outcome {\n        __typename\n        ... on Problem {\n          message\n        }\n      }\n    }\n  }\n": typeof types.RenameTakeDocument,
    "\n  mutation ChooseRecordingOrder(\n    $lease: ProjectLease!\n    $operationId: OperationId!\n    $mode: RecordingOrderMode!\n  ) {\n    chooseRecordingOrder(input: { lease: $lease, operationId: $operationId, mode: $mode }) {\n      outcome {\n        __typename\n        ... on Problem {\n          message\n        }\n      }\n    }\n  }\n": typeof types.ChooseRecordingOrderDocument,
    "\n  mutation SetGuideTempo($lease: ProjectLease!, $operationId: OperationId!, $bpm: Int!) {\n    setGuideTempo(input: { lease: $lease, operationId: $operationId, bpm: $bpm }) {\n      outcome {\n        __typename\n        ... on GuideTempoSet {\n          tempo {\n            ...RecordToolbar_GuideTempo\n            beatMs\n            leadInMs\n          }\n        }\n        ... on Problem {\n          message\n        }\n      }\n    }\n  }\n": typeof types.SetGuideTempoDocument,
    "\n  mutation CreateProject(\n    $operationId: OperationId!\n    $displayName: String!\n    $preset: MethodPresetId!\n    $tones: [Int!]!\n    $rules: FileInput\n  ) {\n    createProject(\n      input: {\n        operationId: $operationId\n        displayName: $displayName\n        preset: $preset\n        tones: $tones\n        rules: $rules\n      }\n    ) {\n      outcome {\n        __typename\n        ... on ProjectCreated {\n          project {\n            id\n          }\n        }\n        ... on Problem {\n          message\n        }\n      }\n    }\n  }\n": typeof types.CreateProjectDocument,
    "\n  query Privacy {\n    privacy {\n      ...PrivacyPanel_PrivacySettings\n    }\n  }\n": typeof types.PrivacyDocument,
    "\n  mutation ChoosePrivacyConsent(\n    $operationId: OperationId!\n    $subject: ConsentSubject!\n    $granted: Boolean!\n  ) {\n    choosePrivacyConsent(\n      input: { operationId: $operationId, subject: $subject, granted: $granted }\n    ) {\n      outcome {\n        __typename\n        ... on PrivacyConsentChosen {\n          privacy {\n            ...PrivacyPanel_PrivacySettings\n          }\n        }\n        ... on Problem {\n          message\n        }\n      }\n    }\n  }\n": typeof types.ChoosePrivacyConsentDocument,
    "\n  mutation ChooseImageColor($lease: ProjectLease!, $operationId: OperationId!, $color: ImageColor) {\n    chooseImageColor(input: { lease: $lease, operationId: $operationId, color: $color }) {\n      outcome {\n        __typename\n        ... on Problem {\n          message\n        }\n      }\n    }\n  }\n": typeof types.ChooseImageColorDocument,
};
const documents: Documents = {
    "\n  fragment ItemList_RecordingRow on RecordingRow {\n    id\n    prompt\n    unitCount\n    taken: takes(window: { offset: 0, limit: 1 }) {\n      total\n    }\n  }\n": types.ItemList_RecordingRowFragmentDoc,
    "\n  query MethodPresets($toneCount: Int!) {\n    catalog {\n      methodPresets(toneCount: $toneCount) {\n        id\n        label\n        summary\n        rowCount\n        unitCount\n        estimatedSeconds\n        passes\n        reach\n        reading\n      }\n    }\n  }\n": types.MethodPresetsDocument,
    "\n  query ProjectNotices($lease: ProjectLease!) {\n    project(lease: $lease) {\n      __typename\n      ... on Project {\n        notices {\n          kind\n          ... on RulesFileRestored {\n            keptAs\n          }\n        }\n      }\n    }\n  }\n": types.ProjectNoticesDocument,
    "\n  mutation DismissProjectNotice($lease: ProjectLease!, $operationId: OperationId!) {\n    dismissProjectNotice(\n      input: { lease: $lease, operationId: $operationId, kind: RULES_FILE_RESTORED }\n    ) {\n      outcome {\n        __typename\n        ... on Problem {\n          message\n        }\n      }\n    }\n  }\n": types.DismissProjectNoticeDocument,
    "\n  fragment PrivacyPanel_PrivacySettings on PrivacySettings {\n    usage\n    crashReports\n    lastSentAt\n  }\n": types.PrivacyPanel_PrivacySettingsFragmentDoc,
    "\n  mutation OpenProject($project: ProjectId!) {\n    openProject(input: { project: $project }) {\n      outcome {\n        __typename\n        ... on ProjectOpened {\n          lease\n        }\n        ... on Problem {\n          message\n        }\n      }\n    }\n  }\n": types.OpenProjectDocument,
    "\n  fragment RecordTimeline_PitchTrack on PitchTrack {\n    hop\n    hz\n  }\n": types.RecordTimeline_PitchTrackFragmentDoc,
    "\n  fragment RecordToolbar_GuideTempo on GuideTempo {\n    bpm\n    minBpm\n    maxBpm\n    stepBpm\n  }\n": types.RecordToolbar_GuideTempoFragmentDoc,
    "\n  fragment TakeGenerations_Take on Take {\n    id\n    generation\n    recordedAt\n    durationMs\n    validity\n  }\n": types.TakeGenerations_TakeFragmentDoc,
    "\n  query ToneCatalog {\n    catalog {\n      toneOptions {\n        midi\n        name\n      }\n      toneSuggestions {\n        label\n        tones {\n          midi\n          name\n        }\n      }\n    }\n  }\n": types.ToneCatalogDocument,
    "\n  fragment VoiceTile_ProjectListing on ProjectListing {\n    __typename\n    ... on ProjectSummary {\n      displayName\n      method\n      voice {\n        covered\n        required\n        singableSongs\n        songsInBank\n        rings {\n          covered\n          total\n        }\n        color {\n          hue\n          chroma\n          lightness\n        }\n      }\n    }\n    ... on UnreadableProject {\n      unreadableName: displayName\n      message\n    }\n  }\n": types.VoiceTile_ProjectListingFragmentDoc,
    "\n  query Library {\n    library {\n      projects {\n        ...VoiceTile_ProjectListing\n        __typename\n        ... on ProjectSummary {\n          id\n          displayName\n          voice {\n            color {\n              hue\n              chroma\n              lightness\n            }\n            imageColor\n          }\n        }\n        ... on UnreadableProject {\n          id\n          unreadableName: displayName\n        }\n      }\n    }\n  }\n": types.LibraryDocument,
    "\n  mutation RenameProject($operationId: OperationId!, $project: ProjectId!, $displayName: String!) {\n    renameProject(\n      input: { operationId: $operationId, project: $project, displayName: $displayName }\n    ) {\n      outcome {\n        __typename\n        ... on Problem {\n          message\n        }\n      }\n    }\n  }\n": types.RenameProjectDocument,
    "\n  query RecordingProgress($lease: ProjectLease!, $subbank: SubbankId) {\n    project(lease: $lease) {\n      __typename\n      ... on Project {\n        voice {\n          covered\n          required\n        }\n        recording {\n          order {\n            mode\n            upcoming(window: { offset: 0, limit: 1 }, subbank: $subbank) {\n              items {\n                id\n                prompt\n              }\n            }\n          }\n          remaining {\n            seconds\n            rows\n          }\n          subbanks {\n            tone {\n              midi\n              name\n            }\n            progress {\n              recordedRows\n              rows\n            }\n          }\n        }\n      }\n      ... on Problem {\n        message\n      }\n    }\n  }\n": types.RecordingProgressDocument,
    "\n  query RecordingRows($lease: ProjectLease!, $offset: Int!) {\n    project(lease: $lease) {\n      __typename\n      ... on Project {\n        revision\n        recording {\n          rows(window: { offset: $offset, limit: 1000 }) {\n            total\n            items {\n              ...ItemList_RecordingRow\n              id\n              subbank\n              prompt\n              state\n              unitCount\n              moraCount\n              hardMoraCount\n              targets {\n                renderedAlias\n              }\n              adoptedTake\n              takes(window: { offset: 0, limit: 1000 }) {\n                items {\n                  ...TakeGenerations_Take\n                  id\n                  generation\n                  durationMs\n                  validity\n                  label\n                }\n              }\n            }\n          }\n        }\n      }\n      ... on Problem {\n        message\n      }\n    }\n  }\n": types.RecordingRowsDocument,
    "\n  query UpcomingRows($lease: ProjectLease!, $offset: Int!) {\n    project(lease: $lease) {\n      __typename\n      ... on Project {\n        revision\n        recording {\n          order {\n            upcoming(window: { offset: $offset, limit: 1000 }) {\n              total\n              items {\n                id\n              }\n            }\n          }\n        }\n      }\n      ... on Problem {\n        message\n      }\n    }\n  }\n": types.UpcomingRowsDocument,
    "\n  query RecordingGuide($lease: ProjectLease!) {\n    project(lease: $lease) {\n      __typename\n      ... on Project {\n        recording {\n          autoAdvanceMs\n          guideTempo {\n            ...RecordToolbar_GuideTempo\n            beatMs\n            leadInMs\n          }\n        }\n      }\n      ... on Problem {\n        message\n      }\n    }\n  }\n": types.RecordingGuideDocument,
    "\n  query TakePitch($lease: ProjectLease!, $take: TakeId!) {\n    project(lease: $lease) {\n      __typename\n      ... on Project {\n        recording {\n          take(id: $take) {\n            pitch {\n              ...RecordTimeline_PitchTrack\n            }\n          }\n        }\n      }\n      ... on Problem {\n        message\n      }\n    }\n  }\n": types.TakePitchDocument,
    "\n  query TakeWave($input: WaveformWindowInput!) {\n    waveformWindow(input: $input) {\n      __typename\n      ... on WaveformWindow {\n        columns {\n          low\n          high\n        }\n      }\n      ... on Problem {\n        message\n      }\n    }\n  }\n": types.TakeWaveDocument,
    "\n  query RecordingSpace($lease: ProjectLease!) {\n    project(lease: $lease) {\n      __typename\n      ... on Project {\n        recording {\n          space {\n            remainingRows\n            rowsThatFit\n            sufficient\n          }\n        }\n      }\n      ... on Problem {\n        message\n      }\n    }\n  }\n": types.RecordingSpaceDocument,
    "\n  mutation AdoptTake(\n    $lease: ProjectLease!\n    $operationId: OperationId!\n    $baseRevision: Revision!\n    $row: RowId!\n    $take: TakeId!\n  ) {\n    adoptTake(\n      input: {\n        lease: $lease\n        operationId: $operationId\n        baseRevision: $baseRevision\n        row: $row\n        take: $take\n      }\n    ) {\n      outcome {\n        __typename\n        ... on Problem {\n          message\n        }\n      }\n    }\n  }\n": types.AdoptTakeDocument,
    "\n  mutation RenameTake(\n    $lease: ProjectLease!\n    $operationId: OperationId!\n    $take: TakeId!\n    $label: String\n  ) {\n    renameTake(input: { lease: $lease, operationId: $operationId, take: $take, label: $label }) {\n      outcome {\n        __typename\n        ... on Problem {\n          message\n        }\n      }\n    }\n  }\n": types.RenameTakeDocument,
    "\n  mutation ChooseRecordingOrder(\n    $lease: ProjectLease!\n    $operationId: OperationId!\n    $mode: RecordingOrderMode!\n  ) {\n    chooseRecordingOrder(input: { lease: $lease, operationId: $operationId, mode: $mode }) {\n      outcome {\n        __typename\n        ... on Problem {\n          message\n        }\n      }\n    }\n  }\n": types.ChooseRecordingOrderDocument,
    "\n  mutation SetGuideTempo($lease: ProjectLease!, $operationId: OperationId!, $bpm: Int!) {\n    setGuideTempo(input: { lease: $lease, operationId: $operationId, bpm: $bpm }) {\n      outcome {\n        __typename\n        ... on GuideTempoSet {\n          tempo {\n            ...RecordToolbar_GuideTempo\n            beatMs\n            leadInMs\n          }\n        }\n        ... on Problem {\n          message\n        }\n      }\n    }\n  }\n": types.SetGuideTempoDocument,
    "\n  mutation CreateProject(\n    $operationId: OperationId!\n    $displayName: String!\n    $preset: MethodPresetId!\n    $tones: [Int!]!\n    $rules: FileInput\n  ) {\n    createProject(\n      input: {\n        operationId: $operationId\n        displayName: $displayName\n        preset: $preset\n        tones: $tones\n        rules: $rules\n      }\n    ) {\n      outcome {\n        __typename\n        ... on ProjectCreated {\n          project {\n            id\n          }\n        }\n        ... on Problem {\n          message\n        }\n      }\n    }\n  }\n": types.CreateProjectDocument,
    "\n  query Privacy {\n    privacy {\n      ...PrivacyPanel_PrivacySettings\n    }\n  }\n": types.PrivacyDocument,
    "\n  mutation ChoosePrivacyConsent(\n    $operationId: OperationId!\n    $subject: ConsentSubject!\n    $granted: Boolean!\n  ) {\n    choosePrivacyConsent(\n      input: { operationId: $operationId, subject: $subject, granted: $granted }\n    ) {\n      outcome {\n        __typename\n        ... on PrivacyConsentChosen {\n          privacy {\n            ...PrivacyPanel_PrivacySettings\n          }\n        }\n        ... on Problem {\n          message\n        }\n      }\n    }\n  }\n": types.ChoosePrivacyConsentDocument,
    "\n  mutation ChooseImageColor($lease: ProjectLease!, $operationId: OperationId!, $color: ImageColor) {\n    chooseImageColor(input: { lease: $lease, operationId: $operationId, color: $color }) {\n      outcome {\n        __typename\n        ... on Problem {\n          message\n        }\n      }\n    }\n  }\n": types.ChooseImageColorDocument,
};

/**
 * The graphql function is used to parse GraphQL queries into a document that can be used by GraphQL clients.
 */
export function graphql(source: "\n  fragment ItemList_RecordingRow on RecordingRow {\n    id\n    prompt\n    unitCount\n    taken: takes(window: { offset: 0, limit: 1 }) {\n      total\n    }\n  }\n"): typeof import('./graphql').ItemList_RecordingRowFragmentDoc;
/**
 * The graphql function is used to parse GraphQL queries into a document that can be used by GraphQL clients.
 */
export function graphql(source: "\n  query MethodPresets($toneCount: Int!) {\n    catalog {\n      methodPresets(toneCount: $toneCount) {\n        id\n        label\n        summary\n        rowCount\n        unitCount\n        estimatedSeconds\n        passes\n        reach\n        reading\n      }\n    }\n  }\n"): typeof import('./graphql').MethodPresetsDocument;
/**
 * The graphql function is used to parse GraphQL queries into a document that can be used by GraphQL clients.
 */
export function graphql(source: "\n  query ProjectNotices($lease: ProjectLease!) {\n    project(lease: $lease) {\n      __typename\n      ... on Project {\n        notices {\n          kind\n          ... on RulesFileRestored {\n            keptAs\n          }\n        }\n      }\n    }\n  }\n"): typeof import('./graphql').ProjectNoticesDocument;
/**
 * The graphql function is used to parse GraphQL queries into a document that can be used by GraphQL clients.
 */
export function graphql(source: "\n  mutation DismissProjectNotice($lease: ProjectLease!, $operationId: OperationId!) {\n    dismissProjectNotice(\n      input: { lease: $lease, operationId: $operationId, kind: RULES_FILE_RESTORED }\n    ) {\n      outcome {\n        __typename\n        ... on Problem {\n          message\n        }\n      }\n    }\n  }\n"): typeof import('./graphql').DismissProjectNoticeDocument;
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
export function graphql(source: "\n  fragment RecordTimeline_PitchTrack on PitchTrack {\n    hop\n    hz\n  }\n"): typeof import('./graphql').RecordTimeline_PitchTrackFragmentDoc;
/**
 * The graphql function is used to parse GraphQL queries into a document that can be used by GraphQL clients.
 */
export function graphql(source: "\n  fragment RecordToolbar_GuideTempo on GuideTempo {\n    bpm\n    minBpm\n    maxBpm\n    stepBpm\n  }\n"): typeof import('./graphql').RecordToolbar_GuideTempoFragmentDoc;
/**
 * The graphql function is used to parse GraphQL queries into a document that can be used by GraphQL clients.
 */
export function graphql(source: "\n  fragment TakeGenerations_Take on Take {\n    id\n    generation\n    recordedAt\n    durationMs\n    validity\n  }\n"): typeof import('./graphql').TakeGenerations_TakeFragmentDoc;
/**
 * The graphql function is used to parse GraphQL queries into a document that can be used by GraphQL clients.
 */
export function graphql(source: "\n  query ToneCatalog {\n    catalog {\n      toneOptions {\n        midi\n        name\n      }\n      toneSuggestions {\n        label\n        tones {\n          midi\n          name\n        }\n      }\n    }\n  }\n"): typeof import('./graphql').ToneCatalogDocument;
/**
 * The graphql function is used to parse GraphQL queries into a document that can be used by GraphQL clients.
 */
export function graphql(source: "\n  fragment VoiceTile_ProjectListing on ProjectListing {\n    __typename\n    ... on ProjectSummary {\n      displayName\n      method\n      voice {\n        covered\n        required\n        singableSongs\n        songsInBank\n        rings {\n          covered\n          total\n        }\n        color {\n          hue\n          chroma\n          lightness\n        }\n      }\n    }\n    ... on UnreadableProject {\n      unreadableName: displayName\n      message\n    }\n  }\n"): typeof import('./graphql').VoiceTile_ProjectListingFragmentDoc;
/**
 * The graphql function is used to parse GraphQL queries into a document that can be used by GraphQL clients.
 */
export function graphql(source: "\n  query Library {\n    library {\n      projects {\n        ...VoiceTile_ProjectListing\n        __typename\n        ... on ProjectSummary {\n          id\n          displayName\n          voice {\n            color {\n              hue\n              chroma\n              lightness\n            }\n            imageColor\n          }\n        }\n        ... on UnreadableProject {\n          id\n          unreadableName: displayName\n        }\n      }\n    }\n  }\n"): typeof import('./graphql').LibraryDocument;
/**
 * The graphql function is used to parse GraphQL queries into a document that can be used by GraphQL clients.
 */
export function graphql(source: "\n  mutation RenameProject($operationId: OperationId!, $project: ProjectId!, $displayName: String!) {\n    renameProject(\n      input: { operationId: $operationId, project: $project, displayName: $displayName }\n    ) {\n      outcome {\n        __typename\n        ... on Problem {\n          message\n        }\n      }\n    }\n  }\n"): typeof import('./graphql').RenameProjectDocument;
/**
 * The graphql function is used to parse GraphQL queries into a document that can be used by GraphQL clients.
 */
export function graphql(source: "\n  query RecordingProgress($lease: ProjectLease!, $subbank: SubbankId) {\n    project(lease: $lease) {\n      __typename\n      ... on Project {\n        voice {\n          covered\n          required\n        }\n        recording {\n          order {\n            mode\n            upcoming(window: { offset: 0, limit: 1 }, subbank: $subbank) {\n              items {\n                id\n                prompt\n              }\n            }\n          }\n          remaining {\n            seconds\n            rows\n          }\n          subbanks {\n            tone {\n              midi\n              name\n            }\n            progress {\n              recordedRows\n              rows\n            }\n          }\n        }\n      }\n      ... on Problem {\n        message\n      }\n    }\n  }\n"): typeof import('./graphql').RecordingProgressDocument;
/**
 * The graphql function is used to parse GraphQL queries into a document that can be used by GraphQL clients.
 */
export function graphql(source: "\n  query RecordingRows($lease: ProjectLease!, $offset: Int!) {\n    project(lease: $lease) {\n      __typename\n      ... on Project {\n        revision\n        recording {\n          rows(window: { offset: $offset, limit: 1000 }) {\n            total\n            items {\n              ...ItemList_RecordingRow\n              id\n              subbank\n              prompt\n              state\n              unitCount\n              moraCount\n              hardMoraCount\n              targets {\n                renderedAlias\n              }\n              adoptedTake\n              takes(window: { offset: 0, limit: 1000 }) {\n                items {\n                  ...TakeGenerations_Take\n                  id\n                  generation\n                  durationMs\n                  validity\n                  label\n                }\n              }\n            }\n          }\n        }\n      }\n      ... on Problem {\n        message\n      }\n    }\n  }\n"): typeof import('./graphql').RecordingRowsDocument;
/**
 * The graphql function is used to parse GraphQL queries into a document that can be used by GraphQL clients.
 */
export function graphql(source: "\n  query UpcomingRows($lease: ProjectLease!, $offset: Int!) {\n    project(lease: $lease) {\n      __typename\n      ... on Project {\n        revision\n        recording {\n          order {\n            upcoming(window: { offset: $offset, limit: 1000 }) {\n              total\n              items {\n                id\n              }\n            }\n          }\n        }\n      }\n      ... on Problem {\n        message\n      }\n    }\n  }\n"): typeof import('./graphql').UpcomingRowsDocument;
/**
 * The graphql function is used to parse GraphQL queries into a document that can be used by GraphQL clients.
 */
export function graphql(source: "\n  query RecordingGuide($lease: ProjectLease!) {\n    project(lease: $lease) {\n      __typename\n      ... on Project {\n        recording {\n          autoAdvanceMs\n          guideTempo {\n            ...RecordToolbar_GuideTempo\n            beatMs\n            leadInMs\n          }\n        }\n      }\n      ... on Problem {\n        message\n      }\n    }\n  }\n"): typeof import('./graphql').RecordingGuideDocument;
/**
 * The graphql function is used to parse GraphQL queries into a document that can be used by GraphQL clients.
 */
export function graphql(source: "\n  query TakePitch($lease: ProjectLease!, $take: TakeId!) {\n    project(lease: $lease) {\n      __typename\n      ... on Project {\n        recording {\n          take(id: $take) {\n            pitch {\n              ...RecordTimeline_PitchTrack\n            }\n          }\n        }\n      }\n      ... on Problem {\n        message\n      }\n    }\n  }\n"): typeof import('./graphql').TakePitchDocument;
/**
 * The graphql function is used to parse GraphQL queries into a document that can be used by GraphQL clients.
 */
export function graphql(source: "\n  query TakeWave($input: WaveformWindowInput!) {\n    waveformWindow(input: $input) {\n      __typename\n      ... on WaveformWindow {\n        columns {\n          low\n          high\n        }\n      }\n      ... on Problem {\n        message\n      }\n    }\n  }\n"): typeof import('./graphql').TakeWaveDocument;
/**
 * The graphql function is used to parse GraphQL queries into a document that can be used by GraphQL clients.
 */
export function graphql(source: "\n  query RecordingSpace($lease: ProjectLease!) {\n    project(lease: $lease) {\n      __typename\n      ... on Project {\n        recording {\n          space {\n            remainingRows\n            rowsThatFit\n            sufficient\n          }\n        }\n      }\n      ... on Problem {\n        message\n      }\n    }\n  }\n"): typeof import('./graphql').RecordingSpaceDocument;
/**
 * The graphql function is used to parse GraphQL queries into a document that can be used by GraphQL clients.
 */
export function graphql(source: "\n  mutation AdoptTake(\n    $lease: ProjectLease!\n    $operationId: OperationId!\n    $baseRevision: Revision!\n    $row: RowId!\n    $take: TakeId!\n  ) {\n    adoptTake(\n      input: {\n        lease: $lease\n        operationId: $operationId\n        baseRevision: $baseRevision\n        row: $row\n        take: $take\n      }\n    ) {\n      outcome {\n        __typename\n        ... on Problem {\n          message\n        }\n      }\n    }\n  }\n"): typeof import('./graphql').AdoptTakeDocument;
/**
 * The graphql function is used to parse GraphQL queries into a document that can be used by GraphQL clients.
 */
export function graphql(source: "\n  mutation RenameTake(\n    $lease: ProjectLease!\n    $operationId: OperationId!\n    $take: TakeId!\n    $label: String\n  ) {\n    renameTake(input: { lease: $lease, operationId: $operationId, take: $take, label: $label }) {\n      outcome {\n        __typename\n        ... on Problem {\n          message\n        }\n      }\n    }\n  }\n"): typeof import('./graphql').RenameTakeDocument;
/**
 * The graphql function is used to parse GraphQL queries into a document that can be used by GraphQL clients.
 */
export function graphql(source: "\n  mutation ChooseRecordingOrder(\n    $lease: ProjectLease!\n    $operationId: OperationId!\n    $mode: RecordingOrderMode!\n  ) {\n    chooseRecordingOrder(input: { lease: $lease, operationId: $operationId, mode: $mode }) {\n      outcome {\n        __typename\n        ... on Problem {\n          message\n        }\n      }\n    }\n  }\n"): typeof import('./graphql').ChooseRecordingOrderDocument;
/**
 * The graphql function is used to parse GraphQL queries into a document that can be used by GraphQL clients.
 */
export function graphql(source: "\n  mutation SetGuideTempo($lease: ProjectLease!, $operationId: OperationId!, $bpm: Int!) {\n    setGuideTempo(input: { lease: $lease, operationId: $operationId, bpm: $bpm }) {\n      outcome {\n        __typename\n        ... on GuideTempoSet {\n          tempo {\n            ...RecordToolbar_GuideTempo\n            beatMs\n            leadInMs\n          }\n        }\n        ... on Problem {\n          message\n        }\n      }\n    }\n  }\n"): typeof import('./graphql').SetGuideTempoDocument;
/**
 * The graphql function is used to parse GraphQL queries into a document that can be used by GraphQL clients.
 */
export function graphql(source: "\n  mutation CreateProject(\n    $operationId: OperationId!\n    $displayName: String!\n    $preset: MethodPresetId!\n    $tones: [Int!]!\n    $rules: FileInput\n  ) {\n    createProject(\n      input: {\n        operationId: $operationId\n        displayName: $displayName\n        preset: $preset\n        tones: $tones\n        rules: $rules\n      }\n    ) {\n      outcome {\n        __typename\n        ... on ProjectCreated {\n          project {\n            id\n          }\n        }\n        ... on Problem {\n          message\n        }\n      }\n    }\n  }\n"): typeof import('./graphql').CreateProjectDocument;
/**
 * The graphql function is used to parse GraphQL queries into a document that can be used by GraphQL clients.
 */
export function graphql(source: "\n  query Privacy {\n    privacy {\n      ...PrivacyPanel_PrivacySettings\n    }\n  }\n"): typeof import('./graphql').PrivacyDocument;
/**
 * The graphql function is used to parse GraphQL queries into a document that can be used by GraphQL clients.
 */
export function graphql(source: "\n  mutation ChoosePrivacyConsent(\n    $operationId: OperationId!\n    $subject: ConsentSubject!\n    $granted: Boolean!\n  ) {\n    choosePrivacyConsent(\n      input: { operationId: $operationId, subject: $subject, granted: $granted }\n    ) {\n      outcome {\n        __typename\n        ... on PrivacyConsentChosen {\n          privacy {\n            ...PrivacyPanel_PrivacySettings\n          }\n        }\n        ... on Problem {\n          message\n        }\n      }\n    }\n  }\n"): typeof import('./graphql').ChoosePrivacyConsentDocument;
/**
 * The graphql function is used to parse GraphQL queries into a document that can be used by GraphQL clients.
 */
export function graphql(source: "\n  mutation ChooseImageColor($lease: ProjectLease!, $operationId: OperationId!, $color: ImageColor) {\n    chooseImageColor(input: { lease: $lease, operationId: $operationId, color: $color }) {\n      outcome {\n        __typename\n        ... on Problem {\n          message\n        }\n      }\n    }\n  }\n"): typeof import('./graphql').ChooseImageColorDocument;


export function graphql(source: string) {
  return (documents as any)[source] ?? {};
}
