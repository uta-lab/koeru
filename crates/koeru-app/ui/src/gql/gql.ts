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
    "\n  mutation CalibrateInput(\n    $lease: ProjectLease!\n    $operationId: OperationId!\n    $input: InputLeaseId!\n    $durationMs: Int!\n  ) {\n    calibrateInput(\n      input: { lease: $lease, operationId: $operationId, input: $input, durationMs: $durationMs }\n    ) {\n      outcome {\n        __typename\n        ... on InputCalibrated {\n          gain\n          control\n          peakDbfs\n          settled\n        }\n        ... on Problem {\n          message\n        }\n      }\n    }\n  }\n": typeof types.CalibrateInputDocument,
    "\n  query GainDrift($lease: ProjectLease!) {\n    project(lease: $lease) {\n      __typename\n      ... on Project {\n        recording {\n          input {\n            id\n            gainDrift {\n              savedGain\n              currentGain\n            }\n          }\n        }\n      }\n      ... on Problem {\n        message\n      }\n    }\n  }\n": typeof types.GainDriftDocument,
    "\n  mutation RestoreSavedGain($input: InputLeaseId!) {\n    restoreSavedGain(input: { input: $input }) {\n      outcome {\n        __typename\n        ... on Problem {\n          message\n        }\n      }\n    }\n  }\n": typeof types.RestoreSavedGainDocument,
    "\n  mutation CheckGuideLeak($input: InputLeaseId!, $tone: Int!) {\n    checkGuideLeak(input: { input: $input, tone: $tone }) {\n      outcome {\n        __typename\n        ... on GuideLeakChecked {\n          check {\n            leaking\n          }\n        }\n        ... on Problem {\n          message\n        }\n      }\n    }\n  }\n": typeof types.CheckGuideLeakDocument,
    "\n  query MethodPresets($toneCount: Int!) {\n    catalog {\n      methodPresets(toneCount: $toneCount) {\n        id\n        label\n        summary\n        rowCount\n        unitCount\n        estimatedSeconds\n        passes\n        reach\n        reading\n      }\n    }\n  }\n": typeof types.MethodPresetsDocument,
    "\n  query ProjectNotices($lease: ProjectLease!) {\n    project(lease: $lease) {\n      __typename\n      ... on Project {\n        notices {\n          kind\n          ... on RulesFileRestored {\n            keptAs\n          }\n        }\n      }\n    }\n  }\n": typeof types.ProjectNoticesDocument,
    "\n  mutation DismissProjectNotice($lease: ProjectLease!, $operationId: OperationId!) {\n    dismissProjectNotice(\n      input: { lease: $lease, operationId: $operationId, kind: RULES_FILE_RESTORED }\n    ) {\n      outcome {\n        __typename\n        ... on Problem {\n          message\n        }\n      }\n    }\n  }\n": typeof types.DismissProjectNoticeDocument,
    "\n  fragment PrivacyPanel_PrivacySettings on PrivacySettings {\n    usage\n    crashReports\n    lastSentAt\n  }\n": typeof types.PrivacyPanel_PrivacySettingsFragmentDoc,
    "\n  mutation OpenProject($project: ProjectId!) {\n    openProject(input: { project: $project }) {\n      outcome {\n        __typename\n        ... on ProjectOpened {\n          lease\n        }\n        ... on Problem {\n          message\n        }\n      }\n    }\n  }\n": typeof types.OpenProjectDocument,
    "\n  query ToneCatalog {\n    catalog {\n      toneOptions {\n        midi\n        name\n      }\n      toneSuggestions {\n        label\n        tones {\n          midi\n          name\n        }\n      }\n    }\n  }\n": typeof types.ToneCatalogDocument,
    "\n  fragment VoiceTile_ProjectListing on ProjectListing {\n    __typename\n    ... on ProjectSummary {\n      displayName\n      method\n      voice {\n        covered\n        required\n        singableSongs\n        songsInBank\n        rings {\n          covered\n          total\n        }\n        color {\n          hue\n          chroma\n          lightness\n        }\n      }\n    }\n    ... on UnreadableProject {\n      unreadableName: displayName\n      message\n    }\n  }\n": typeof types.VoiceTile_ProjectListingFragmentDoc,
    "\n  query InputDevices {\n    audio {\n      __typename\n      ... on AudioEnvironment {\n        inputDevices {\n          id\n          name\n        }\n      }\n      ... on Problem {\n        message\n      }\n    }\n  }\n": typeof types.InputDevicesDocument,
    "\n  query CurrentInput($lease: ProjectLease!) {\n    project(lease: $lease) {\n      __typename\n      ... on Project {\n        recording {\n          chosenDevice\n          input {\n            id\n            device\n          }\n        }\n      }\n      ... on Problem {\n        message\n      }\n    }\n  }\n": typeof types.CurrentInputDocument,
    "\n  query CurrentCapture($lease: ProjectLease!) {\n    project(lease: $lease) {\n      __typename\n      ... on Project {\n        recording {\n          activeCapture {\n            id\n          }\n        }\n      }\n      ... on Problem {\n        message\n      }\n    }\n  }\n": typeof types.CurrentCaptureDocument,
    "\n  mutation ArmInput($lease: ProjectLease!, $operationId: OperationId!, $device: DeviceId!) {\n    armInput(input: { lease: $lease, operationId: $operationId, device: $device }) {\n      outcome {\n        __typename\n        ... on InputArmed {\n          input {\n            id\n            processing\n          }\n        }\n        ... on Problem {\n          message\n        }\n      }\n    }\n  }\n": typeof types.ArmInputDocument,
    "\n  mutation ProbeInput($input: InputLeaseId!, $durationMs: Int!) {\n    probeInput(input: { input: $input, durationMs: $durationMs }) {\n      outcome {\n        __typename\n        ... on InputProbed {\n          peak\n        }\n        ... on Problem {\n          message\n        }\n      }\n    }\n  }\n": typeof types.ProbeInputDocument,
    "\n  query Library {\n    library {\n      projects {\n        ...VoiceTile_ProjectListing\n        __typename\n        ... on ProjectSummary {\n          id\n          displayName\n          voice {\n            color {\n              hue\n              chroma\n              lightness\n            }\n            imageColor\n          }\n        }\n        ... on UnreadableProject {\n          id\n          unreadableName: displayName\n        }\n      }\n    }\n  }\n": typeof types.LibraryDocument,
    "\n  mutation RenameProject($operationId: OperationId!, $project: ProjectId!, $displayName: String!) {\n    renameProject(\n      input: { operationId: $operationId, project: $project, displayName: $displayName }\n    ) {\n      outcome {\n        __typename\n        ... on Problem {\n          message\n        }\n      }\n    }\n  }\n": typeof types.RenameProjectDocument,
    "\n  mutation PlayTake($lease: ProjectLease!, $take: TakeId!) {\n    playTake(input: { lease: $lease, take: $take }) {\n      outcome {\n        __typename\n        ... on PlaybackStarted {\n          playback\n        }\n        ... on Problem {\n          message\n        }\n      }\n    }\n  }\n": typeof types.PlayTakeDocument,
    "\n  mutation AuditionTake($lease: ProjectLease!, $take: TakeId!, $tone: Int!, $lengthMs: Float!) {\n    auditionTake(input: { lease: $lease, take: $take, tone: $tone, lengthMs: $lengthMs }) {\n      outcome {\n        __typename\n        ... on PlaybackStarted {\n          playback\n        }\n        ... on Problem {\n          message\n        }\n      }\n    }\n  }\n": typeof types.AuditionTakeDocument,
    "\n  mutation PlayGuidePitch($input: InputLeaseId!, $tone: Int!) {\n    playGuidePitch(input: { input: $input, tone: $tone }) {\n      outcome {\n        __typename\n        ... on PlaybackStarted {\n          playback\n        }\n        ... on Problem {\n          message\n        }\n      }\n    }\n  }\n": typeof types.PlayGuidePitchDocument,
    "\n  mutation StopPlayback($playback: PlaybackId!) {\n    stopPlayback(input: { playback: $playback }) {\n      outcome {\n        __typename\n      }\n    }\n  }\n": typeof types.StopPlaybackDocument,
    "\n  query Subbanks($lease: ProjectLease!) {\n    project(lease: $lease) {\n      __typename\n      ... on Project {\n        revision\n        recording {\n          subbanks {\n            id\n            voiceColor\n            method\n            tone {\n              midi\n              name\n            }\n            hasTakes\n            progress {\n              recordedRows\n              rows\n            }\n          }\n        }\n      }\n      ... on Problem {\n        message\n      }\n    }\n  }\n": typeof types.SubbanksDocument,
    "\n  mutation CreateProject(\n    $operationId: OperationId!\n    $displayName: String!\n    $preset: MethodPresetId!\n    $tones: [Int!]!\n    $rules: FileInput\n  ) {\n    createProject(\n      input: {\n        operationId: $operationId\n        displayName: $displayName\n        preset: $preset\n        tones: $tones\n        rules: $rules\n      }\n    ) {\n      outcome {\n        __typename\n        ... on ProjectCreated {\n          project {\n            id\n          }\n        }\n        ... on Problem {\n          message\n        }\n      }\n    }\n  }\n": typeof types.CreateProjectDocument,
    "\n  query Privacy {\n    privacy {\n      ...PrivacyPanel_PrivacySettings\n    }\n  }\n": typeof types.PrivacyDocument,
    "\n  mutation ChoosePrivacyConsent(\n    $operationId: OperationId!\n    $subject: ConsentSubject!\n    $granted: Boolean!\n  ) {\n    choosePrivacyConsent(\n      input: { operationId: $operationId, subject: $subject, granted: $granted }\n    ) {\n      outcome {\n        __typename\n        ... on PrivacyConsentChosen {\n          privacy {\n            ...PrivacyPanel_PrivacySettings\n          }\n        }\n        ... on Problem {\n          message\n        }\n      }\n    }\n  }\n": typeof types.ChoosePrivacyConsentDocument,
    "\n  mutation ChooseImageColor($lease: ProjectLease!, $operationId: OperationId!, $color: ImageColor) {\n    chooseImageColor(input: { lease: $lease, operationId: $operationId, color: $color }) {\n      outcome {\n        __typename\n        ... on Problem {\n          message\n        }\n      }\n    }\n  }\n": typeof types.ChooseImageColorDocument,
    "\n  mutation AddSubbank(\n    $lease: ProjectLease!\n    $operationId: OperationId!\n    $voiceColor: String\n    $preset: MethodPresetId!\n    $tone: Int!\n  ) {\n    addSubbank(\n      input: {\n        lease: $lease\n        operationId: $operationId\n        voiceColor: $voiceColor\n        preset: $preset\n        tone: $tone\n      }\n    ) {\n      outcome {\n        __typename\n        ... on Problem {\n          message\n        }\n      }\n    }\n  }\n": typeof types.AddSubbankDocument,
    "\n  mutation ReviseSubbank(\n    $lease: ProjectLease!\n    $operationId: OperationId!\n    $baseRevision: Revision!\n    $subbank: SubbankId!\n    $voiceColor: String\n    $clearVoiceColor: Boolean\n    $preset: MethodPresetId\n  ) {\n    reviseSubbank(\n      input: {\n        lease: $lease\n        operationId: $operationId\n        baseRevision: $baseRevision\n        subbank: $subbank\n        voiceColor: $voiceColor\n        clearVoiceColor: $clearVoiceColor\n        preset: $preset\n      }\n    ) {\n      receipt {\n        revision\n      }\n      outcome {\n        __typename\n        ... on Problem {\n          message\n        }\n      }\n    }\n  }\n": typeof types.ReviseSubbankDocument,
    "\n  mutation RemoveSubbank(\n    $lease: ProjectLease!\n    $operationId: OperationId!\n    $baseRevision: Revision!\n    $subbank: SubbankId!\n    $acknowledgedTakes: Int!\n  ) {\n    removeSubbank(\n      input: {\n        lease: $lease\n        operationId: $operationId\n        baseRevision: $baseRevision\n        subbank: $subbank\n        acknowledgedTakes: $acknowledgedTakes\n      }\n    ) {\n      outcome {\n        __typename\n        ... on Problem {\n          message\n        }\n      }\n    }\n  }\n": typeof types.RemoveSubbankDocument,
};
const documents: Documents = {
    "\n  mutation CalibrateInput(\n    $lease: ProjectLease!\n    $operationId: OperationId!\n    $input: InputLeaseId!\n    $durationMs: Int!\n  ) {\n    calibrateInput(\n      input: { lease: $lease, operationId: $operationId, input: $input, durationMs: $durationMs }\n    ) {\n      outcome {\n        __typename\n        ... on InputCalibrated {\n          gain\n          control\n          peakDbfs\n          settled\n        }\n        ... on Problem {\n          message\n        }\n      }\n    }\n  }\n": types.CalibrateInputDocument,
    "\n  query GainDrift($lease: ProjectLease!) {\n    project(lease: $lease) {\n      __typename\n      ... on Project {\n        recording {\n          input {\n            id\n            gainDrift {\n              savedGain\n              currentGain\n            }\n          }\n        }\n      }\n      ... on Problem {\n        message\n      }\n    }\n  }\n": types.GainDriftDocument,
    "\n  mutation RestoreSavedGain($input: InputLeaseId!) {\n    restoreSavedGain(input: { input: $input }) {\n      outcome {\n        __typename\n        ... on Problem {\n          message\n        }\n      }\n    }\n  }\n": types.RestoreSavedGainDocument,
    "\n  mutation CheckGuideLeak($input: InputLeaseId!, $tone: Int!) {\n    checkGuideLeak(input: { input: $input, tone: $tone }) {\n      outcome {\n        __typename\n        ... on GuideLeakChecked {\n          check {\n            leaking\n          }\n        }\n        ... on Problem {\n          message\n        }\n      }\n    }\n  }\n": types.CheckGuideLeakDocument,
    "\n  query MethodPresets($toneCount: Int!) {\n    catalog {\n      methodPresets(toneCount: $toneCount) {\n        id\n        label\n        summary\n        rowCount\n        unitCount\n        estimatedSeconds\n        passes\n        reach\n        reading\n      }\n    }\n  }\n": types.MethodPresetsDocument,
    "\n  query ProjectNotices($lease: ProjectLease!) {\n    project(lease: $lease) {\n      __typename\n      ... on Project {\n        notices {\n          kind\n          ... on RulesFileRestored {\n            keptAs\n          }\n        }\n      }\n    }\n  }\n": types.ProjectNoticesDocument,
    "\n  mutation DismissProjectNotice($lease: ProjectLease!, $operationId: OperationId!) {\n    dismissProjectNotice(\n      input: { lease: $lease, operationId: $operationId, kind: RULES_FILE_RESTORED }\n    ) {\n      outcome {\n        __typename\n        ... on Problem {\n          message\n        }\n      }\n    }\n  }\n": types.DismissProjectNoticeDocument,
    "\n  fragment PrivacyPanel_PrivacySettings on PrivacySettings {\n    usage\n    crashReports\n    lastSentAt\n  }\n": types.PrivacyPanel_PrivacySettingsFragmentDoc,
    "\n  mutation OpenProject($project: ProjectId!) {\n    openProject(input: { project: $project }) {\n      outcome {\n        __typename\n        ... on ProjectOpened {\n          lease\n        }\n        ... on Problem {\n          message\n        }\n      }\n    }\n  }\n": types.OpenProjectDocument,
    "\n  query ToneCatalog {\n    catalog {\n      toneOptions {\n        midi\n        name\n      }\n      toneSuggestions {\n        label\n        tones {\n          midi\n          name\n        }\n      }\n    }\n  }\n": types.ToneCatalogDocument,
    "\n  fragment VoiceTile_ProjectListing on ProjectListing {\n    __typename\n    ... on ProjectSummary {\n      displayName\n      method\n      voice {\n        covered\n        required\n        singableSongs\n        songsInBank\n        rings {\n          covered\n          total\n        }\n        color {\n          hue\n          chroma\n          lightness\n        }\n      }\n    }\n    ... on UnreadableProject {\n      unreadableName: displayName\n      message\n    }\n  }\n": types.VoiceTile_ProjectListingFragmentDoc,
    "\n  query InputDevices {\n    audio {\n      __typename\n      ... on AudioEnvironment {\n        inputDevices {\n          id\n          name\n        }\n      }\n      ... on Problem {\n        message\n      }\n    }\n  }\n": types.InputDevicesDocument,
    "\n  query CurrentInput($lease: ProjectLease!) {\n    project(lease: $lease) {\n      __typename\n      ... on Project {\n        recording {\n          chosenDevice\n          input {\n            id\n            device\n          }\n        }\n      }\n      ... on Problem {\n        message\n      }\n    }\n  }\n": types.CurrentInputDocument,
    "\n  query CurrentCapture($lease: ProjectLease!) {\n    project(lease: $lease) {\n      __typename\n      ... on Project {\n        recording {\n          activeCapture {\n            id\n          }\n        }\n      }\n      ... on Problem {\n        message\n      }\n    }\n  }\n": types.CurrentCaptureDocument,
    "\n  mutation ArmInput($lease: ProjectLease!, $operationId: OperationId!, $device: DeviceId!) {\n    armInput(input: { lease: $lease, operationId: $operationId, device: $device }) {\n      outcome {\n        __typename\n        ... on InputArmed {\n          input {\n            id\n            processing\n          }\n        }\n        ... on Problem {\n          message\n        }\n      }\n    }\n  }\n": types.ArmInputDocument,
    "\n  mutation ProbeInput($input: InputLeaseId!, $durationMs: Int!) {\n    probeInput(input: { input: $input, durationMs: $durationMs }) {\n      outcome {\n        __typename\n        ... on InputProbed {\n          peak\n        }\n        ... on Problem {\n          message\n        }\n      }\n    }\n  }\n": types.ProbeInputDocument,
    "\n  query Library {\n    library {\n      projects {\n        ...VoiceTile_ProjectListing\n        __typename\n        ... on ProjectSummary {\n          id\n          displayName\n          voice {\n            color {\n              hue\n              chroma\n              lightness\n            }\n            imageColor\n          }\n        }\n        ... on UnreadableProject {\n          id\n          unreadableName: displayName\n        }\n      }\n    }\n  }\n": types.LibraryDocument,
    "\n  mutation RenameProject($operationId: OperationId!, $project: ProjectId!, $displayName: String!) {\n    renameProject(\n      input: { operationId: $operationId, project: $project, displayName: $displayName }\n    ) {\n      outcome {\n        __typename\n        ... on Problem {\n          message\n        }\n      }\n    }\n  }\n": types.RenameProjectDocument,
    "\n  mutation PlayTake($lease: ProjectLease!, $take: TakeId!) {\n    playTake(input: { lease: $lease, take: $take }) {\n      outcome {\n        __typename\n        ... on PlaybackStarted {\n          playback\n        }\n        ... on Problem {\n          message\n        }\n      }\n    }\n  }\n": types.PlayTakeDocument,
    "\n  mutation AuditionTake($lease: ProjectLease!, $take: TakeId!, $tone: Int!, $lengthMs: Float!) {\n    auditionTake(input: { lease: $lease, take: $take, tone: $tone, lengthMs: $lengthMs }) {\n      outcome {\n        __typename\n        ... on PlaybackStarted {\n          playback\n        }\n        ... on Problem {\n          message\n        }\n      }\n    }\n  }\n": types.AuditionTakeDocument,
    "\n  mutation PlayGuidePitch($input: InputLeaseId!, $tone: Int!) {\n    playGuidePitch(input: { input: $input, tone: $tone }) {\n      outcome {\n        __typename\n        ... on PlaybackStarted {\n          playback\n        }\n        ... on Problem {\n          message\n        }\n      }\n    }\n  }\n": types.PlayGuidePitchDocument,
    "\n  mutation StopPlayback($playback: PlaybackId!) {\n    stopPlayback(input: { playback: $playback }) {\n      outcome {\n        __typename\n      }\n    }\n  }\n": types.StopPlaybackDocument,
    "\n  query Subbanks($lease: ProjectLease!) {\n    project(lease: $lease) {\n      __typename\n      ... on Project {\n        revision\n        recording {\n          subbanks {\n            id\n            voiceColor\n            method\n            tone {\n              midi\n              name\n            }\n            hasTakes\n            progress {\n              recordedRows\n              rows\n            }\n          }\n        }\n      }\n      ... on Problem {\n        message\n      }\n    }\n  }\n": types.SubbanksDocument,
    "\n  mutation CreateProject(\n    $operationId: OperationId!\n    $displayName: String!\n    $preset: MethodPresetId!\n    $tones: [Int!]!\n    $rules: FileInput\n  ) {\n    createProject(\n      input: {\n        operationId: $operationId\n        displayName: $displayName\n        preset: $preset\n        tones: $tones\n        rules: $rules\n      }\n    ) {\n      outcome {\n        __typename\n        ... on ProjectCreated {\n          project {\n            id\n          }\n        }\n        ... on Problem {\n          message\n        }\n      }\n    }\n  }\n": types.CreateProjectDocument,
    "\n  query Privacy {\n    privacy {\n      ...PrivacyPanel_PrivacySettings\n    }\n  }\n": types.PrivacyDocument,
    "\n  mutation ChoosePrivacyConsent(\n    $operationId: OperationId!\n    $subject: ConsentSubject!\n    $granted: Boolean!\n  ) {\n    choosePrivacyConsent(\n      input: { operationId: $operationId, subject: $subject, granted: $granted }\n    ) {\n      outcome {\n        __typename\n        ... on PrivacyConsentChosen {\n          privacy {\n            ...PrivacyPanel_PrivacySettings\n          }\n        }\n        ... on Problem {\n          message\n        }\n      }\n    }\n  }\n": types.ChoosePrivacyConsentDocument,
    "\n  mutation ChooseImageColor($lease: ProjectLease!, $operationId: OperationId!, $color: ImageColor) {\n    chooseImageColor(input: { lease: $lease, operationId: $operationId, color: $color }) {\n      outcome {\n        __typename\n        ... on Problem {\n          message\n        }\n      }\n    }\n  }\n": types.ChooseImageColorDocument,
    "\n  mutation AddSubbank(\n    $lease: ProjectLease!\n    $operationId: OperationId!\n    $voiceColor: String\n    $preset: MethodPresetId!\n    $tone: Int!\n  ) {\n    addSubbank(\n      input: {\n        lease: $lease\n        operationId: $operationId\n        voiceColor: $voiceColor\n        preset: $preset\n        tone: $tone\n      }\n    ) {\n      outcome {\n        __typename\n        ... on Problem {\n          message\n        }\n      }\n    }\n  }\n": types.AddSubbankDocument,
    "\n  mutation ReviseSubbank(\n    $lease: ProjectLease!\n    $operationId: OperationId!\n    $baseRevision: Revision!\n    $subbank: SubbankId!\n    $voiceColor: String\n    $clearVoiceColor: Boolean\n    $preset: MethodPresetId\n  ) {\n    reviseSubbank(\n      input: {\n        lease: $lease\n        operationId: $operationId\n        baseRevision: $baseRevision\n        subbank: $subbank\n        voiceColor: $voiceColor\n        clearVoiceColor: $clearVoiceColor\n        preset: $preset\n      }\n    ) {\n      receipt {\n        revision\n      }\n      outcome {\n        __typename\n        ... on Problem {\n          message\n        }\n      }\n    }\n  }\n": types.ReviseSubbankDocument,
    "\n  mutation RemoveSubbank(\n    $lease: ProjectLease!\n    $operationId: OperationId!\n    $baseRevision: Revision!\n    $subbank: SubbankId!\n    $acknowledgedTakes: Int!\n  ) {\n    removeSubbank(\n      input: {\n        lease: $lease\n        operationId: $operationId\n        baseRevision: $baseRevision\n        subbank: $subbank\n        acknowledgedTakes: $acknowledgedTakes\n      }\n    ) {\n      outcome {\n        __typename\n        ... on Problem {\n          message\n        }\n      }\n    }\n  }\n": types.RemoveSubbankDocument,
};

/**
 * The graphql function is used to parse GraphQL queries into a document that can be used by GraphQL clients.
 */
export function graphql(source: "\n  mutation CalibrateInput(\n    $lease: ProjectLease!\n    $operationId: OperationId!\n    $input: InputLeaseId!\n    $durationMs: Int!\n  ) {\n    calibrateInput(\n      input: { lease: $lease, operationId: $operationId, input: $input, durationMs: $durationMs }\n    ) {\n      outcome {\n        __typename\n        ... on InputCalibrated {\n          gain\n          control\n          peakDbfs\n          settled\n        }\n        ... on Problem {\n          message\n        }\n      }\n    }\n  }\n"): typeof import('./graphql').CalibrateInputDocument;
/**
 * The graphql function is used to parse GraphQL queries into a document that can be used by GraphQL clients.
 */
export function graphql(source: "\n  query GainDrift($lease: ProjectLease!) {\n    project(lease: $lease) {\n      __typename\n      ... on Project {\n        recording {\n          input {\n            id\n            gainDrift {\n              savedGain\n              currentGain\n            }\n          }\n        }\n      }\n      ... on Problem {\n        message\n      }\n    }\n  }\n"): typeof import('./graphql').GainDriftDocument;
/**
 * The graphql function is used to parse GraphQL queries into a document that can be used by GraphQL clients.
 */
export function graphql(source: "\n  mutation RestoreSavedGain($input: InputLeaseId!) {\n    restoreSavedGain(input: { input: $input }) {\n      outcome {\n        __typename\n        ... on Problem {\n          message\n        }\n      }\n    }\n  }\n"): typeof import('./graphql').RestoreSavedGainDocument;
/**
 * The graphql function is used to parse GraphQL queries into a document that can be used by GraphQL clients.
 */
export function graphql(source: "\n  mutation CheckGuideLeak($input: InputLeaseId!, $tone: Int!) {\n    checkGuideLeak(input: { input: $input, tone: $tone }) {\n      outcome {\n        __typename\n        ... on GuideLeakChecked {\n          check {\n            leaking\n          }\n        }\n        ... on Problem {\n          message\n        }\n      }\n    }\n  }\n"): typeof import('./graphql').CheckGuideLeakDocument;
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
export function graphql(source: "\n  query ToneCatalog {\n    catalog {\n      toneOptions {\n        midi\n        name\n      }\n      toneSuggestions {\n        label\n        tones {\n          midi\n          name\n        }\n      }\n    }\n  }\n"): typeof import('./graphql').ToneCatalogDocument;
/**
 * The graphql function is used to parse GraphQL queries into a document that can be used by GraphQL clients.
 */
export function graphql(source: "\n  fragment VoiceTile_ProjectListing on ProjectListing {\n    __typename\n    ... on ProjectSummary {\n      displayName\n      method\n      voice {\n        covered\n        required\n        singableSongs\n        songsInBank\n        rings {\n          covered\n          total\n        }\n        color {\n          hue\n          chroma\n          lightness\n        }\n      }\n    }\n    ... on UnreadableProject {\n      unreadableName: displayName\n      message\n    }\n  }\n"): typeof import('./graphql').VoiceTile_ProjectListingFragmentDoc;
/**
 * The graphql function is used to parse GraphQL queries into a document that can be used by GraphQL clients.
 */
export function graphql(source: "\n  query InputDevices {\n    audio {\n      __typename\n      ... on AudioEnvironment {\n        inputDevices {\n          id\n          name\n        }\n      }\n      ... on Problem {\n        message\n      }\n    }\n  }\n"): typeof import('./graphql').InputDevicesDocument;
/**
 * The graphql function is used to parse GraphQL queries into a document that can be used by GraphQL clients.
 */
export function graphql(source: "\n  query CurrentInput($lease: ProjectLease!) {\n    project(lease: $lease) {\n      __typename\n      ... on Project {\n        recording {\n          chosenDevice\n          input {\n            id\n            device\n          }\n        }\n      }\n      ... on Problem {\n        message\n      }\n    }\n  }\n"): typeof import('./graphql').CurrentInputDocument;
/**
 * The graphql function is used to parse GraphQL queries into a document that can be used by GraphQL clients.
 */
export function graphql(source: "\n  query CurrentCapture($lease: ProjectLease!) {\n    project(lease: $lease) {\n      __typename\n      ... on Project {\n        recording {\n          activeCapture {\n            id\n          }\n        }\n      }\n      ... on Problem {\n        message\n      }\n    }\n  }\n"): typeof import('./graphql').CurrentCaptureDocument;
/**
 * The graphql function is used to parse GraphQL queries into a document that can be used by GraphQL clients.
 */
export function graphql(source: "\n  mutation ArmInput($lease: ProjectLease!, $operationId: OperationId!, $device: DeviceId!) {\n    armInput(input: { lease: $lease, operationId: $operationId, device: $device }) {\n      outcome {\n        __typename\n        ... on InputArmed {\n          input {\n            id\n            processing\n          }\n        }\n        ... on Problem {\n          message\n        }\n      }\n    }\n  }\n"): typeof import('./graphql').ArmInputDocument;
/**
 * The graphql function is used to parse GraphQL queries into a document that can be used by GraphQL clients.
 */
export function graphql(source: "\n  mutation ProbeInput($input: InputLeaseId!, $durationMs: Int!) {\n    probeInput(input: { input: $input, durationMs: $durationMs }) {\n      outcome {\n        __typename\n        ... on InputProbed {\n          peak\n        }\n        ... on Problem {\n          message\n        }\n      }\n    }\n  }\n"): typeof import('./graphql').ProbeInputDocument;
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
export function graphql(source: "\n  mutation PlayTake($lease: ProjectLease!, $take: TakeId!) {\n    playTake(input: { lease: $lease, take: $take }) {\n      outcome {\n        __typename\n        ... on PlaybackStarted {\n          playback\n        }\n        ... on Problem {\n          message\n        }\n      }\n    }\n  }\n"): typeof import('./graphql').PlayTakeDocument;
/**
 * The graphql function is used to parse GraphQL queries into a document that can be used by GraphQL clients.
 */
export function graphql(source: "\n  mutation AuditionTake($lease: ProjectLease!, $take: TakeId!, $tone: Int!, $lengthMs: Float!) {\n    auditionTake(input: { lease: $lease, take: $take, tone: $tone, lengthMs: $lengthMs }) {\n      outcome {\n        __typename\n        ... on PlaybackStarted {\n          playback\n        }\n        ... on Problem {\n          message\n        }\n      }\n    }\n  }\n"): typeof import('./graphql').AuditionTakeDocument;
/**
 * The graphql function is used to parse GraphQL queries into a document that can be used by GraphQL clients.
 */
export function graphql(source: "\n  mutation PlayGuidePitch($input: InputLeaseId!, $tone: Int!) {\n    playGuidePitch(input: { input: $input, tone: $tone }) {\n      outcome {\n        __typename\n        ... on PlaybackStarted {\n          playback\n        }\n        ... on Problem {\n          message\n        }\n      }\n    }\n  }\n"): typeof import('./graphql').PlayGuidePitchDocument;
/**
 * The graphql function is used to parse GraphQL queries into a document that can be used by GraphQL clients.
 */
export function graphql(source: "\n  mutation StopPlayback($playback: PlaybackId!) {\n    stopPlayback(input: { playback: $playback }) {\n      outcome {\n        __typename\n      }\n    }\n  }\n"): typeof import('./graphql').StopPlaybackDocument;
/**
 * The graphql function is used to parse GraphQL queries into a document that can be used by GraphQL clients.
 */
export function graphql(source: "\n  query Subbanks($lease: ProjectLease!) {\n    project(lease: $lease) {\n      __typename\n      ... on Project {\n        revision\n        recording {\n          subbanks {\n            id\n            voiceColor\n            method\n            tone {\n              midi\n              name\n            }\n            hasTakes\n            progress {\n              recordedRows\n              rows\n            }\n          }\n        }\n      }\n      ... on Problem {\n        message\n      }\n    }\n  }\n"): typeof import('./graphql').SubbanksDocument;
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
/**
 * The graphql function is used to parse GraphQL queries into a document that can be used by GraphQL clients.
 */
export function graphql(source: "\n  mutation AddSubbank(\n    $lease: ProjectLease!\n    $operationId: OperationId!\n    $voiceColor: String\n    $preset: MethodPresetId!\n    $tone: Int!\n  ) {\n    addSubbank(\n      input: {\n        lease: $lease\n        operationId: $operationId\n        voiceColor: $voiceColor\n        preset: $preset\n        tone: $tone\n      }\n    ) {\n      outcome {\n        __typename\n        ... on Problem {\n          message\n        }\n      }\n    }\n  }\n"): typeof import('./graphql').AddSubbankDocument;
/**
 * The graphql function is used to parse GraphQL queries into a document that can be used by GraphQL clients.
 */
export function graphql(source: "\n  mutation ReviseSubbank(\n    $lease: ProjectLease!\n    $operationId: OperationId!\n    $baseRevision: Revision!\n    $subbank: SubbankId!\n    $voiceColor: String\n    $clearVoiceColor: Boolean\n    $preset: MethodPresetId\n  ) {\n    reviseSubbank(\n      input: {\n        lease: $lease\n        operationId: $operationId\n        baseRevision: $baseRevision\n        subbank: $subbank\n        voiceColor: $voiceColor\n        clearVoiceColor: $clearVoiceColor\n        preset: $preset\n      }\n    ) {\n      receipt {\n        revision\n      }\n      outcome {\n        __typename\n        ... on Problem {\n          message\n        }\n      }\n    }\n  }\n"): typeof import('./graphql').ReviseSubbankDocument;
/**
 * The graphql function is used to parse GraphQL queries into a document that can be used by GraphQL clients.
 */
export function graphql(source: "\n  mutation RemoveSubbank(\n    $lease: ProjectLease!\n    $operationId: OperationId!\n    $baseRevision: Revision!\n    $subbank: SubbankId!\n    $acknowledgedTakes: Int!\n  ) {\n    removeSubbank(\n      input: {\n        lease: $lease\n        operationId: $operationId\n        baseRevision: $baseRevision\n        subbank: $subbank\n        acknowledgedTakes: $acknowledgedTakes\n      }\n    ) {\n      outcome {\n        __typename\n        ... on Problem {\n          message\n        }\n      }\n    }\n  }\n"): typeof import('./graphql').RemoveSubbankDocument;


export function graphql(source: string) {
  return (documents as any)[source] ?? {};
}
