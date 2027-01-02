/* eslint-disable */
import type { Base64Bytes, ByteCount, CaptureId, DateTime, DeviceId, DiagnosticsId, EditingSessionId, EntryId, ExportPlanId, InputLeaseId, MethodPresetId, NoteId, OperationId, PlaybackId, ProjectId, ProjectLease, ReleaseId, Revision, RowId, SampleCount, SamplePosition, SongId, SubbankId, TakeId, TargetId } from '../lib/graphql/scalars';
import type { DocumentTypeDecoration } from '@graphql-typed-document-node/core';
/** Internal type. DO NOT USE DIRECTLY. */
type Exact<T extends { [key: string]: unknown }> = { [K in keyof T]: T[K] };
/** Internal type. DO NOT USE DIRECTLY. */
export type Incremental<T> = T | { [P in keyof T]?: P extends ' $fragmentName' | '__typename' ? T[P] : never };
export type BoundarySlot =
  | 'CONSONANT'
  | 'CUTOFF'
  | 'OFFSET'
  | 'OVERLAP'
  | 'PREUTTERANCE';

/** 確定の状態。 */
export type CommitState =
  | 'COMMITTED'
  | 'NOT_COMMITTED'
  | 'NOT_STARTED'
  | 'UNKNOWN';

/** 低確信度の主因。 成分から選ぶときは、閾値を下回ったもののうち、いちばん低いもの。 */
export type ConfidenceCause =
  /** 音が割れている、または小さすぎる。 */
  | 'ACOUSTIC'
  /** アライメントの解が競っている。 */
  | 'ALIGNMENT'
  /** 無声破裂音の閉鎖とみなした区間が、実際には静かでない（`REQ-5AMRFW`, `DEC-TBV1Q1`）。 確信度の成分ではない。 */
  | 'BRANCH_MISMATCH'
  /** 期待した位置や、他のテイクと違う。 */
  | 'PRIOR'
  /** 境界が曖昧。 */
  | 'SHARPNESS';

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

/** 画像と、画像から決まる値はここで触らない。 */
export type DistributionSettingsInput = {
  author?: string | null | undefined;
  characterNote?: string | null | undefined;
  contact?: string | null | undefined;
  creditExample?: string | null | undefined;
  disclaimer?: string | null | undefined;
  /** 先頭の配布物のフォルダ名に書く。 配布物ごとの名前は `reviseDistribution`（`REQ-J4D5M9`）。 */
  distributionName: string;
  portraitOpacity: number;
  profile: ExportProfile;
  sample?: string | null | undefined;
  terms?: string | null | undefined;
  toneRangeNote?: string | null | undefined;
  /** @deprecated 配布物ごとに数える（`REQ-X1F7AX`）。 `reviseDistribution` の `draftVersion` で書く。 */
  version?: string | null | undefined;
  voice?: string | null | undefined;
  web?: string | null | undefined;
};

/** 書き出しのプロファイル（`REQ-P17Y7Y`）。 */
export type ExportProfile =
  | 'BOTH'
  | 'CLASSIC'
  | 'OPEN_UTAU';

/** consumer が選んだファイル。 */
export type FileInput = {
  content: Base64Bytes;
  /** 題の候補を作るための名前。 ディレクトリを含めない。 */
  name: string;
};

export type GainControl =
  | 'HARDWARE'
  /** 校正に使わない（`REQ-XT9T78`）。 */
  | 'SOFTWARE'
  | 'UNAVAILABLE';

/**
 * 本人が選べる11色。 色の値は画面が持つ。 赤系と琥珀系は入れない（`DEC-W0WJQA`）。
 * 並びは判断記録の表の順。
 */
export type ImageColor =
  | 'BLUE'
  | 'CYAN'
  | 'GREEN'
  | 'INDIGO'
  | 'LIME'
  | 'PINK'
  | 'PLUM'
  | 'PURPLE'
  | 'SKY'
  | 'TEAL'
  | 'VIOLET';

/** 役割（`REQ-350GRR`）。 */
export type ImageRole =
  | 'ICON'
  | 'PORTRAIT';

export type MicProcessing =
  | 'STANDARD'
  /** 判定できなかった。 加工が無いことの根拠にしない。 */
  | 'UNKNOWN'
  | 'VOICE_ISOLATION'
  | 'WIDE_SPECTRUM';

/** ノートの範囲。 両端を含む。 */
export type NoteSpanInput = {
  first: NoteId;
  last: NoteId;
};

export type ProjectNoticeKind =
  | 'RULES_FILE_RESTORED';

/** 作り方。 */
export type RecordingMethod =
  | 'CVVC'
  | 'MULTI_PITCH_SEQUENTIAL'
  | 'SEQUENTIAL'
  | 'SINGLE';

export type RecordingOrderMode =
  | 'COVERAGE_EFFICIENCY'
  | 'SONG_BANK_FIRST';

/** 確認のやり方（`REQ-585TAP`）。 */
export type ReviewMode =
  | 'BATCH'
  | 'INDIVIDUAL'
  | 'SUGGEST_RERECORD';

export type ReviewState =
  | 'AUTO_CONFIRMED'
  | 'BLOCKED'
  | 'IN_QUEUE'
  | 'NOT_ESTIMATED';

export type RowState =
  | 'EXCLUDED'
  | 'NEEDS_RETAKE'
  | 'RECORDED'
  | 'UNRECORDED';

export type Singability =
  | 'COMPLETE'
  | 'UNAVAILABLE'
  | 'WITH_FALLBACK';

export type SongFileDraftsInput = {
  file: FileInput;
};

export type SongSelectionInput = {
  song: SongId;
  /** 空なら曲全体。 */
  spans: Array<NoteSpanInput>;
};

export type TakeValidity =
  /** 取りこぼしで自動的に無効にした（`REQ-H70YXC`）。 同じ行がもう一度出てくる。 */
  | 'INVALIDATED_BY_DROPOUT'
  | 'VALID';

export type TextEncoding =
  | 'CP932'
  | 'UTF8';

export type UnencodablePlace =
  | 'ALIAS'
  | 'CHARACTER_FIELD'
  | 'README_SECTION'
  | 'RULES_FILE'
  | 'VOICE_NAME';

export type WaveformWindowInput = {
  fromMs: number;
  lease: ProjectLease;
  pixels: number;
  take: TakeId;
  toMs: number;
};

/**
 * 一覧の窓。 `limit` の上限は `ContractLimits.maxWindow` で、公開してある。 上限を超えた要求と
 * 負の値は consumer の欠陥なので、結果ではなく要求の誤りとして `errors[]` で断る（`DEC-F4THVT`）。
 */
export type WindowInput = {
  limit: number;
  offset: number;
};

export type BundledModelNoticeQueryVariables = Exact<{ [key: string]: never; }>;


export type BundledModelNoticeQuery = { application: { bundledModelNotice: string } };

export type CalibrateInputMutationVariables = Exact<{
  lease: ProjectLease;
  operationId: OperationId;
  input: InputLeaseId;
  durationMs: number;
}>;


export type CalibrateInputMutation = { calibrateInput: { outcome:
      | { __typename: 'ActionRejected', message: string }
      | { __typename: 'DeviceUnavailable', message: string }
      | { __typename: 'InputCalibrated', gain: number | null, control: GainControl, peakDbfs: number | null, settled: boolean }
      | { __typename: 'InputLeaseEnded', message: string }
      | { __typename: 'OperationIdReused', message: string }
      | { __typename: 'ProjectLeaseExpired', message: string }
      | { __typename: 'StorageProblem', message: string }
     } };

export type GainDriftQueryVariables = Exact<{
  lease: ProjectLease;
}>;


export type GainDriftQuery = { project:
    | { __typename: 'Project', recording: { input: { id: InputLeaseId, gainDrift: { savedGain: number, currentGain: number } | null } | null } }
    | { __typename: 'ProjectLeaseExpired', message: string }
   };

export type RestoreSavedGainMutationVariables = Exact<{
  input: InputLeaseId;
}>;


export type RestoreSavedGainMutation = { restoreSavedGain: { outcome:
      | { __typename: 'ActionRejected', message: string }
      | { __typename: 'DeviceUnavailable', message: string }
      | { __typename: 'InputLeaseEnded', message: string }
      | { __typename: 'SavedGainRestored' }
     } };

export type ReadDiagnosticsDraftQueryVariables = Exact<{ [key: string]: never; }>;


export type ReadDiagnosticsDraftQuery = { diagnosticsDraft: { id: DiagnosticsId, text: string } };

export type SaveDiagnosticsMutationVariables = Exact<{
  operationId: OperationId;
  draft: DiagnosticsId;
}>;


export type SaveDiagnosticsMutation = { saveDiagnostics: { outcome:
      | { __typename: 'DiagnosticsSaved', fileName: string }
      | { __typename: 'OperationIdReused', message: string }
      | { __typename: 'ReferenceNotFound', message: string }
      | { __typename: 'StorageProblem', message: string }
     } };

export type ItemList_RecordingRowFragment = { id: RowId, prompt: string, unitCount: number, taken: { total: number } } & { ' $fragmentName'?: 'ItemList_RecordingRowFragment' };

export type CheckGuideLeakMutationVariables = Exact<{
  input: InputLeaseId;
  tone: number;
}>;


export type CheckGuideLeakMutation = { checkGuideLeak: { outcome:
      | { __typename: 'ActionRejected', message: string }
      | { __typename: 'DeviceUnavailable', message: string }
      | { __typename: 'GuideLeakChecked', check: { leaking: boolean } }
      | { __typename: 'InputLeaseEnded', message: string }
     } };

export type MethodPresetsQueryVariables = Exact<{
  toneCount: number;
}>;


export type MethodPresetsQuery = { catalog: { methodPresets: Array<{ id: MethodPresetId, label: string, summary: string, rowCount: number, unitCount: number, estimatedSeconds: number, passes: number, reach: string, reading: string }> } };

export type SavePackageSettingsMutationVariables = Exact<{
  lease: ProjectLease;
  operationId: OperationId;
  settings: DistributionSettingsInput;
}>;


export type SavePackageSettingsMutation = { saveDistributionSettings: { outcome:
      | { __typename: 'DistributionSettingsSaved' }
      | { __typename: 'InvalidRequest', message: string, violations: Array<{ code: string }> }
      | { __typename: 'OperationIdReused', message: string }
      | { __typename: 'ProjectLeaseExpired', message: string }
     } };

export type JobQueueSubscriptionVariables = Exact<{
  lease: ProjectLease;
}>;


export type JobQueueSubscription = { jobQueue:
    | { __typename: 'JobQueueCounts', pending: number }
    | { __typename: 'ProjectLeaseExpired' }
   };

export type ProjectNoticesQueryVariables = Exact<{
  lease: ProjectLease;
}>;


export type ProjectNoticesQuery = { project:
    | { __typename: 'Project', notices: Array<{ keptAs: string, kind: ProjectNoticeKind }> }
    | { __typename: 'ProjectLeaseExpired' }
   };

export type DismissProjectNoticeMutationVariables = Exact<{
  lease: ProjectLease;
  operationId: OperationId;
}>;


export type DismissProjectNoticeMutation = { dismissProjectNotice: { outcome:
      | { __typename: 'OperationIdReused', message: string }
      | { __typename: 'ProjectLeaseExpired', message: string }
      | { __typename: 'ProjectNoticeDismissed' }
     } };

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

export type RecordSidebar_SongFragment = { id: SongId, title: string, singability: Singability, range: { low: { name: string }, high: { name: string } } | null, coverage: { covered: number, required: number, missingRows: number }, key: { rescuingTone: { name: string } | null } } & { ' $fragmentName'?: 'RecordSidebar_SongFragment' };

export type RecordTimeline_PitchTrackFragment = { hop: SampleCount, hz: Array<number | null> } & { ' $fragmentName'?: 'RecordTimeline_PitchTrackFragment' };

export type RecordToolbar_GuideTempoFragment = { bpm: number, minBpm: number, maxBpm: number, stepBpm: number } & { ' $fragmentName'?: 'RecordToolbar_GuideTempoFragment' };

export type ExportSettingsFileMutationVariables = Exact<{
  lease: ProjectLease;
  operationId: OperationId;
  encoding: TextEncoding;
}>;


export type ExportSettingsFileMutation = { exportSettingsFile: { outcome:
      | { __typename: 'ActionRejected', message: string }
      | { __typename: 'OperationIdReused', message: string }
      | { __typename: 'ProjectLeaseExpired', message: string }
      | { __typename: 'SettingsFileExported' }
      | { __typename: 'StorageProblem', message: string }
     } };

export type SongBankSongsQueryVariables = Exact<{
  lease: ProjectLease;
}>;


export type SongBankSongsQuery = { project:
    | { __typename: 'Project', repertoire: { songs: Array<{ id: SongId, title: string, inBank: boolean, license: string, noteCount: number }> } }
    | { __typename: 'ProjectLeaseExpired', message: string }
   };

export type SongFileDraftsQueryVariables = Exact<{
  input: SongFileDraftsInput;
}>;


export type SongFileDraftsQuery = { songFileDrafts:
    | { __typename: 'InvalidRequest', message: string }
    | { __typename: 'SongFileDrafts', drafts: Array<{ titleHint: string, noteCount: number, lowest: { name: string } | null, highest: { name: string } | null }> }
   };

export type ImportSongsMutationVariables = Exact<{
  lease: ProjectLease;
  operationId: OperationId;
  file: FileInput;
  titles: Array<string> | string;
}>;


export type ImportSongsMutation = { importSongs: { outcome:
      | { __typename: 'InvalidRequest', message: string }
      | { __typename: 'OperationIdReused', message: string }
      | { __typename: 'ProjectLeaseExpired', message: string }
      | { __typename: 'SongsImported', songs: Array<{ id: SongId }> }
      | { __typename: 'StorageProblem', message: string }
     } };

export type RenameSongMutationVariables = Exact<{
  lease: ProjectLease;
  operationId: OperationId;
  song: SongId;
  title: string;
}>;


export type RenameSongMutation = { renameSong: { outcome:
      | { __typename: 'InvalidRequest', message: string }
      | { __typename: 'OperationIdReused', message: string }
      | { __typename: 'ProjectLeaseExpired', message: string }
      | { __typename: 'ReferenceNotFound', message: string }
      | { __typename: 'SongRenamed' }
     } };

export type AddSongToBankMutationVariables = Exact<{
  lease: ProjectLease;
  operationId: OperationId;
  song: SongId;
}>;


export type AddSongToBankMutation = { addSongToBank: { outcome:
      | { __typename: 'OperationIdReused', message: string }
      | { __typename: 'ProjectLeaseExpired', message: string }
      | { __typename: 'ReferenceNotFound', message: string }
      | { __typename: 'SongBankChanged' }
     } };

export type RemoveSongFromBankMutationVariables = Exact<{
  lease: ProjectLease;
  operationId: OperationId;
  song: SongId;
}>;


export type RemoveSongFromBankMutation = { removeSongFromBank: { outcome:
      | { __typename: 'OperationIdReused', message: string }
      | { __typename: 'ProjectLeaseExpired', message: string }
      | { __typename: 'ReferenceNotFound', message: string }
      | { __typename: 'SongBankChanged' }
     } };

export type SongDetail_SongFragment = { id: SongId, title: string } & { ' $fragmentName'?: 'SongDetail_SongFragment' };

export type SongKey_SongFragment = { id: SongId, title: string, key: { transpose: number, recommendedTranspose: number, nearRecordedTones: boolean, rescuingTone: { name: string } | null } } & { ' $fragmentName'?: 'SongKey_SongFragment' };

export type TransposeSongMutationVariables = Exact<{
  lease: ProjectLease;
  operationId: OperationId;
  song: SongId;
  semitones: number;
}>;


export type TransposeSongMutation = { transposeSong: { outcome:
      | { __typename: 'OperationIdReused', message: string }
      | { __typename: 'ProjectLeaseExpired', message: string }
      | { __typename: 'ReferenceNotFound', message: string }
      | { __typename: 'SongTransposed' }
     } };

export type SongList_SongFragment = { id: SongId, title: string, singable: boolean, coverage: { missingUnits: number, missingRows: number }, key: { nearRecordedTones: boolean } } & { ' $fragmentName'?: 'SongList_SongFragment' };

export type SongNotesQueryVariables = Exact<{
  lease: ProjectLease;
  song: SongId;
  window: WindowInput;
}>;


export type SongNotesQuery = { project:
    | { __typename: 'Project', repertoire: { song: { notes: { total: number, items: Array<{ id: NoteId, lyric: string, tone: { name: string } }> } } | null } }
    | { __typename: 'ProjectLeaseExpired', message: string }
   };

export type RepackRecordingListMutationVariables = Exact<{
  lease: ProjectLease;
  operationId: OperationId;
  selections: Array<SongSelectionInput> | SongSelectionInput;
}>;


export type RepackRecordingListMutation = { repackRecordingList: { outcome:
      | { __typename: 'InvalidRequest', message: string }
      | { __typename: 'OperationIdReused', message: string }
      | { __typename: 'ProjectLeaseExpired', message: string }
      | { __typename: 'RecordingListRepacked', addedRows: number }
      | { __typename: 'ReferenceNotFound', message: string }
     } };

export type TakeGenerations_TakeFragment = { id: TakeId, generation: number, recordedAt: DateTime, durationMs: number, validity: TakeValidity } & { ' $fragmentName'?: 'TakeGenerations_TakeFragment' };

export type ToneCatalogQueryVariables = Exact<{ [key: string]: never; }>;


export type ToneCatalogQuery = { catalog: { toneOptions: Array<{ midi: number, name: string }>, toneSuggestions: Array<{ label: string, tones: Array<{ midi: number, name: string }> }> } };

export type VoicePortrait_VoiceSummaryFragment = { covered: number, required: number, singableSongs: number, songsInBank: number, rings: Array<{ covered: number, total: number }>, color: { hue: number, chroma: number, lightness: number } | null } & { ' $fragmentName'?: 'VoicePortrait_VoiceSummaryFragment' };

type VoiceTile_ProjectListing_ProjectSummary_Fragment = { __typename: 'ProjectSummary', displayName: string, method: RecordingMethod, voice: { covered: number, required: number, singableSongs: number, songsInBank: number, rings: Array<{ covered: number, total: number }>, color: { hue: number, chroma: number, lightness: number } | null } } & { ' $fragmentName'?: 'VoiceTile_ProjectListing_ProjectSummary_Fragment' };

type VoiceTile_ProjectListing_UnreadableProject_Fragment = { __typename: 'UnreadableProject', message: string, unreadableName: string | null } & { ' $fragmentName'?: 'VoiceTile_ProjectListing_UnreadableProject_Fragment' };

export type VoiceTile_ProjectListingFragment =
  | VoiceTile_ProjectListing_ProjectSummary_Fragment
  | VoiceTile_ProjectListing_UnreadableProject_Fragment
;

export type PackageSettingsQueryVariables = Exact<{
  lease: ProjectLease;
}>;


export type PackageSettingsQuery = { project:
    | { __typename: 'Project', distribution: { settings: { distributionName: string, profile: ExportProfile, author: string | null, voice: string | null, sample: string | null, web: string | null, version: string | null, portraitOpacity: number, toneRangeNote: string | null, terms: string | null, creditExample: string | null, contact: string | null, disclaimer: string | null, characterNote: string | null } } }
    | { __typename: 'ProjectLeaseExpired', message: string }
   };

export type PackageReadinessQueryVariables = Exact<{
  lease: ProjectLease;
}>;


export type PackageReadinessQuery = { project:
    | { __typename: 'Project', distribution: { readiness: { mayExport: boolean, availableProfiles: Array<ExportProfile>, fileCount: number, aliasCount: number, requiredTableKnown: boolean, settingsReviewed: boolean, missingTargets: Array<{ renderedAlias: string }>, findings: Array<{ code: string, file: string, alias: string | null, row: RowId | null, detail: string | null }>, unencodable: Array<{ place: UnencodablePlace, label: string | null, chars: Array<string>, suggestion: string | null, row: RowId | null }>, downgrades: Array<{ method: RecordingMethod, duplicatedBytes: ByteCount }>, materials: { nonNfcNames: Array<string>, clippedTakes: Array<{ row: RowId, clippedRuns: number }> } } } }
    | { __typename: 'ProjectLeaseExpired', message: string }
   };

export type PackageImageQueryVariables = Exact<{
  lease: ProjectLease;
  icon: boolean;
  portrait: boolean;
}>;


export type PackageImageQuery = { project:
    | { __typename: 'Project', distribution: { icon?: { content: Base64Bytes } | null, portrait?: { content: Base64Bytes } | null } }
    | { __typename: 'ProjectLeaseExpired', message: string }
   };

export type PackageContentsQueryVariables = Exact<{
  lease: ProjectLease;
}>;


export type PackageContentsQuery = { project:
    | { __typename: 'Project', distribution: { contents: Array<{ name: string, bytes: ByteCount }> } }
    | { __typename: 'ProjectLeaseExpired', message: string }
   };

export type PackageReleasesQueryVariables = Exact<{
  lease: ProjectLease;
}>;


export type PackageReleasesQuery = { project:
    | { __typename: 'Project', distribution: { releases: Array<{ id: ReleaseId, version: string, aliasCount: number, archiveName: string, releasedAt: DateTime }> } }
    | { __typename: 'ProjectLeaseExpired', message: string }
   };

export type ReplacePackageImageMutationVariables = Exact<{
  lease: ProjectLease;
  operationId: OperationId;
  role: ImageRole;
  file: FileInput;
}>;


export type ReplacePackageImageMutation = { replaceDistributionImage: { outcome:
      | { __typename: 'DistributionImageReplaced' }
      | { __typename: 'InvalidRequest', message: string, violations: Array<{ code: string }> }
      | { __typename: 'OperationIdReused', message: string }
      | { __typename: 'ProjectLeaseExpired', message: string }
     } };

export type RemovePackageImageMutationVariables = Exact<{
  lease: ProjectLease;
  operationId: OperationId;
  role: ImageRole;
}>;


export type RemovePackageImageMutation = { removeDistributionImage: { outcome:
      | { __typename: 'DistributionImageRemoved' }
      | { __typename: 'OperationIdReused', message: string }
      | { __typename: 'ProjectLeaseExpired', message: string }
     } };

export type PrepareExportMutationVariables = Exact<{
  lease: ProjectLease;
  method?: RecordingMethod | null | undefined;
}>;


export type PrepareExportMutation = { prepareExport: { outcome:
      | { __typename: 'CapabilityUnavailable', message: string }
      | { __typename: 'ExportBlocked', message: string }
      | { __typename: 'ExportPrepared', plan: { id: ExportPlanId, normalizedNames: number } }
      | { __typename: 'InvalidRequest', message: string }
      | { __typename: 'ProjectLeaseExpired', message: string }
     } };

export type CommitExportMutationVariables = Exact<{
  lease: ProjectLease;
  operationId: OperationId;
  plan: ExportPlanId;
}>;


export type CommitExportMutation = { commitExport: { outcome:
      | { __typename: 'OperationIdReused', message: string }
      | { __typename: 'ProjectLeaseExpired', message: string }
      | { __typename: 'RecoveryRequired', message: string }
      | { __typename: 'ReferenceNotFound', message: string }
      | { __typename: 'ReleasePublished', release: { id: ReleaseId, archiveName: string } }
      | { __typename: 'RevisionConflict', message: string }
      | { __typename: 'StorageProblem', message: string }
     } };

export type InputDevicesQueryVariables = Exact<{ [key: string]: never; }>;


export type InputDevicesQuery = { audio:
    | { __typename: 'AudioEnvironment', inputDevices: Array<{ id: DeviceId, name: string }> }
    | { __typename: 'CapabilityUnavailable', message: string }
    | { __typename: 'DeviceUnavailable', message: string }
   };

export type CurrentInputQueryVariables = Exact<{
  lease: ProjectLease;
}>;


export type CurrentInputQuery = { project:
    | { __typename: 'Project', recording: { chosenDevice: DeviceId | null, input: { id: InputLeaseId, device: DeviceId } | null } }
    | { __typename: 'ProjectLeaseExpired', message: string }
   };

export type CurrentCaptureQueryVariables = Exact<{
  lease: ProjectLease;
}>;


export type CurrentCaptureQuery = { project:
    | { __typename: 'Project', recording: { activeCapture: { id: CaptureId } | null } }
    | { __typename: 'ProjectLeaseExpired', message: string }
   };

export type ArmInputMutationVariables = Exact<{
  lease: ProjectLease;
  operationId: OperationId;
  device: DeviceId;
}>;


export type ArmInputMutation = { armInput: { outcome:
      | { __typename: 'CapabilityUnavailable', message: string }
      | { __typename: 'DeviceUnavailable', message: string }
      | { __typename: 'InputArmed', input: { id: InputLeaseId, processing: MicProcessing } }
      | { __typename: 'OperationIdReused', message: string }
      | { __typename: 'ProjectLeaseExpired', message: string }
      | { __typename: 'ResourceBusy', message: string }
      | { __typename: 'StorageProblem', message: string }
     } };

export type ProbeInputMutationVariables = Exact<{
  input: InputLeaseId;
  durationMs: number;
}>;


export type ProbeInputMutation = { probeInput: { outcome:
      | { __typename: 'DeviceUnavailable', message: string }
      | { __typename: 'InputLeaseEnded', message: string }
      | { __typename: 'InputProbed', peak: number }
     } };

export type LibraryQueryVariables = Exact<{ [key: string]: never; }>;


export type LibraryQuery = { library: { projects: Array<
      | (
        { __typename: 'ProjectSummary', id: ProjectId, displayName: string, voice: { imageColor: ImageColor | null, color: { hue: number, chroma: number, lightness: number } | null } }
        & { ' $fragmentRefs'?: { 'VoiceTile_ProjectListing_ProjectSummary_Fragment': VoiceTile_ProjectListing_ProjectSummary_Fragment } }
      )
      | (
        { __typename: 'UnreadableProject', id: ProjectId, unreadableName: string | null }
        & { ' $fragmentRefs'?: { 'VoiceTile_ProjectListing_UnreadableProject_Fragment': VoiceTile_ProjectListing_UnreadableProject_Fragment } }
      )
    > } };

export type RenameProjectMutationVariables = Exact<{
  operationId: OperationId;
  project: ProjectId;
  displayName: string;
}>;


export type RenameProjectMutation = { renameProject: { outcome:
      | { __typename: 'InvalidRequest', message: string }
      | { __typename: 'OperationIdReused', message: string }
      | { __typename: 'ProjectRenamed' }
      | { __typename: 'ReferenceNotFound', message: string }
      | { __typename: 'StorageProblem', message: string }
     } };

export type PlayTakeMutationVariables = Exact<{
  lease: ProjectLease;
  take: TakeId;
}>;


export type PlayTakeMutation = { playTake: { outcome:
      | { __typename: 'DeviceUnavailable', message: string }
      | { __typename: 'PlaybackStarted', playback: PlaybackId }
      | { __typename: 'ProjectLeaseExpired', message: string }
      | { __typename: 'ReferenceNotFound', message: string }
     } };

export type AuditionTakeMutationVariables = Exact<{
  lease: ProjectLease;
  take: TakeId;
  tone: number;
  lengthMs: number;
}>;


export type AuditionTakeMutation = { auditionTake: { outcome:
      | { __typename: 'ActionRejected', message: string }
      | { __typename: 'DeviceUnavailable', message: string }
      | { __typename: 'EngineFailed', message: string }
      | { __typename: 'PlaybackStarted', playback: PlaybackId }
      | { __typename: 'ProjectLeaseExpired', message: string }
      | { __typename: 'ReferenceNotFound', message: string }
     } };

export type PlayGuidePitchMutationVariables = Exact<{
  input: InputLeaseId;
  tone: number;
}>;


export type PlayGuidePitchMutation = { playGuidePitch: { outcome:
      | { __typename: 'ActionRejected', message: string }
      | { __typename: 'DeviceUnavailable', message: string }
      | { __typename: 'InputLeaseEnded', message: string }
      | { __typename: 'PlaybackStarted', playback: PlaybackId }
     } };

export type StopPlaybackMutationVariables = Exact<{
  playback: PlaybackId;
}>;


export type StopPlaybackMutation = { stopPlayback: { outcome:
      | { __typename: 'PlaybackAlreadyEnded' }
      | { __typename: 'PlaybackStopped' }
     } };

export type RecordingProgressQueryVariables = Exact<{
  lease: ProjectLease;
  subbank?: SubbankId | null | undefined;
}>;


export type RecordingProgressQuery = { project:
    | { __typename: 'Project', voice: { covered: number, required: number }, recording: { order: { mode: RecordingOrderMode, upcoming: { items: Array<{ id: RowId, prompt: string }> } }, remaining: { seconds: number, rows: number }, subbanks: Array<{ tone: { midi: number, name: string }, progress: { recordedRows: number, rows: number } }> } }
    | { __typename: 'ProjectLeaseExpired', message: string }
   };

export type RecordingRowsQueryVariables = Exact<{
  lease: ProjectLease;
  offset: number;
}>;


export type RecordingRowsQuery = { project:
    | { __typename: 'Project', revision: Revision, recording: { rows: { total: number, items: Array<(
            { id: RowId, subbank: SubbankId, prompt: string, state: RowState, unitCount: number, moraCount: number, hardMoraCount: number, adoptedTake: TakeId | null, targets: Array<{ renderedAlias: string }>, takes: { items: Array<(
                { id: TakeId, generation: number, durationMs: number, validity: TakeValidity, label: string | null }
                & { ' $fragmentRefs'?: { 'TakeGenerations_TakeFragment': TakeGenerations_TakeFragment } }
              )> } }
            & { ' $fragmentRefs'?: { 'ItemList_RecordingRowFragment': ItemList_RecordingRowFragment } }
          )> } } }
    | { __typename: 'ProjectLeaseExpired', message: string }
   };

export type UpcomingRowsQueryVariables = Exact<{
  lease: ProjectLease;
  offset: number;
}>;


export type UpcomingRowsQuery = { project:
    | { __typename: 'Project', revision: Revision, recording: { order: { upcoming: { total: number, items: Array<{ id: RowId }> } } } }
    | { __typename: 'ProjectLeaseExpired', message: string }
   };

export type RecordingGuideQueryVariables = Exact<{
  lease: ProjectLease;
}>;


export type RecordingGuideQuery = { project:
    | { __typename: 'Project', recording: { autoAdvanceMs: number, guideTempo: (
          { beatMs: number, leadInMs: number }
          & { ' $fragmentRefs'?: { 'RecordToolbar_GuideTempoFragment': RecordToolbar_GuideTempoFragment } }
        ) } }
    | { __typename: 'ProjectLeaseExpired', message: string }
   };

export type TakePitchQueryVariables = Exact<{
  lease: ProjectLease;
  take: TakeId;
}>;


export type TakePitchQuery = { project:
    | { __typename: 'Project', recording: { take: { pitch: { ' $fragmentRefs'?: { 'RecordTimeline_PitchTrackFragment': RecordTimeline_PitchTrackFragment } } | null } | null } }
    | { __typename: 'ProjectLeaseExpired', message: string }
   };

export type TakeWaveQueryVariables = Exact<{
  input: WaveformWindowInput;
}>;


export type TakeWaveQuery = { waveformWindow:
    | { __typename: 'InvalidRequest', message: string }
    | { __typename: 'ProjectLeaseExpired', message: string }
    | { __typename: 'ReferenceNotFound', message: string }
    | { __typename: 'WaveformWindow', columns: Array<{ low: number, high: number }> }
   };

export type RecordingSpaceQueryVariables = Exact<{
  lease: ProjectLease;
}>;


export type RecordingSpaceQuery = { project:
    | { __typename: 'Project', recording: { space: { remainingRows: number, rowsThatFit: number, sufficient: boolean } } }
    | { __typename: 'ProjectLeaseExpired', message: string }
   };

export type StartTakeMutationVariables = Exact<{
  lease: ProjectLease;
  input: InputLeaseId;
  row?: RowId | null | undefined;
  subbank?: SubbankId | null | undefined;
}>;


export type StartTakeMutation = { startTake: { outcome:
      | { __typename: 'ActionRejected', commit: CommitState, message: string }
      | { __typename: 'DeviceUnavailable', commit: CommitState, message: string }
      | { __typename: 'InputLeaseEnded', commit: CommitState, message: string }
      | { __typename: 'ProjectLeaseExpired', commit: CommitState, message: string }
      | { __typename: 'ReferenceNotFound', commit: CommitState, message: string }
      | { __typename: 'ResourceBusy', commit: CommitState, message: string }
      | { __typename: 'StorageProblem', commit: CommitState, message: string }
      | { __typename: 'TakeStarted', capture: { id: CaptureId } }
     } };

export type FinishTakeMutationVariables = Exact<{
  lease: ProjectLease;
  operationId: OperationId;
  capture: CaptureId;
}>;


export type FinishTakeMutation = { finishTake: { outcome:
      | { __typename: 'ActionRejected', code: string, commit: CommitState, message: string }
      | { __typename: 'DeviceUnavailable', code: string, commit: CommitState, message: string }
      | { __typename: 'OperationIdReused', code: string, commit: CommitState, message: string }
      | { __typename: 'ProjectLeaseExpired', code: string, commit: CommitState, message: string }
      | { __typename: 'RecoveryRequired', code: string, commit: CommitState, message: string }
      | { __typename: 'StorageProblem', code: string, commit: CommitState, message: string }
      | { __typename: 'TakeCommitted', take: { id: TakeId, row: RowId, durationMs: number, validity: TakeValidity, capture: { discontinuities: number, peakDbfs: number | null, leadingMarginMs: number, trailingMarginMs: number } } }
     } };

export type TakeDerivationQueryVariables = Exact<{
  lease: ProjectLease;
  take: TakeId;
}>;


export type TakeDerivationQuery = { project:
    | { __typename: 'Project', recording: { take: { analysis:
            | { __typename: 'AnalysisAbsent' }
            | { __typename: 'AnalysisFailed', message: string }
            | { __typename: 'AnalysisPending' }
            | { __typename: 'AnalysisReady' }
            | { __typename: 'AnalysisUnavailable' }
          , entries: Array<{ id: EntryId }> } | null } }
    | { __typename: 'ProjectLeaseExpired', message: string }
   };

export type AdoptTakeMutationVariables = Exact<{
  lease: ProjectLease;
  operationId: OperationId;
  baseRevision: Revision;
  row: RowId;
  take: TakeId;
}>;


export type AdoptTakeMutation = { adoptTake: { outcome:
      | { __typename: 'ActionRejected', message: string }
      | { __typename: 'OperationIdReused', message: string }
      | { __typename: 'ProjectLeaseExpired', message: string }
      | { __typename: 'ReferenceNotFound', message: string }
      | { __typename: 'RevisionConflict', message: string }
      | { __typename: 'TakeAdopted' }
     } };

export type RenameTakeMutationVariables = Exact<{
  lease: ProjectLease;
  operationId: OperationId;
  take: TakeId;
  label?: string | null | undefined;
}>;


export type RenameTakeMutation = { renameTake: { outcome:
      | { __typename: 'OperationIdReused', message: string }
      | { __typename: 'ProjectLeaseExpired', message: string }
      | { __typename: 'ReferenceNotFound', message: string }
      | { __typename: 'TakeRenamed' }
     } };

export type ChooseRecordingOrderMutationVariables = Exact<{
  lease: ProjectLease;
  operationId: OperationId;
  mode: RecordingOrderMode;
}>;


export type ChooseRecordingOrderMutation = { chooseRecordingOrder: { outcome:
      | { __typename: 'OperationIdReused', message: string }
      | { __typename: 'ProjectLeaseExpired', message: string }
      | { __typename: 'RecordingOrderChosen' }
     } };

export type SetGuideTempoMutationVariables = Exact<{
  lease: ProjectLease;
  operationId: OperationId;
  bpm: number;
}>;


export type SetGuideTempoMutation = { setGuideTempo: { outcome:
      | { __typename: 'ActionRejected', message: string }
      | { __typename: 'GuideTempoSet', tempo: (
          { beatMs: number, leadInMs: number }
          & { ' $fragmentRefs'?: { 'RecordToolbar_GuideTempoFragment': RecordToolbar_GuideTempoFragment } }
        ) }
      | { __typename: 'InvalidRequest', message: string }
      | { __typename: 'OperationIdReused', message: string }
      | { __typename: 'ProjectLeaseExpired', message: string }
      | { __typename: 'StorageProblem', message: string }
     } };

export type TakeCutsQueryVariables = Exact<{
  lease: ProjectLease;
  take: TakeId;
}>;


export type TakeCutsQuery = { application: { masterSampleRate: number }, project:
    | { __typename: 'Project', revision: Revision, recording: { take: { entries: Array<{ id: EntryId, alias: string, target: { id: TargetId }, boundaries: { offset: { position: SamplePosition, pinned: boolean }, consonant: { position: SamplePosition, pinned: boolean }, cutoff: { position: SamplePosition, pinned: boolean }, preutterance: { position: SamplePosition, pinned: boolean }, overlap: { position: SamplePosition, pinned: boolean } } }> } | null } }
    | { __typename: 'ProjectLeaseExpired', message: string }
   };

export type ReviewSummaryQueryVariables = Exact<{
  lease: ProjectLease;
}>;


export type ReviewSummaryQuery = { project:
    | { __typename: 'Project', revision: Revision, review: { mode: ReviewMode, summary: { pending: number, blocked: number, estimatedSeconds: number, budgetSeconds: number, exceedsBudget: boolean, missing: number, conflicting: number, unestimated: number, allowsSkipping: boolean, mayExport: boolean } } }
    | { __typename: 'ProjectLeaseExpired', message: string }
   };

export type ReviewQueueQueryVariables = Exact<{
  lease: ProjectLease;
  offset: number;
}>;


export type ReviewQueueQuery = { project:
    | { __typename: 'Project', revision: Revision, review: { queue: { total: number, items: Array<{ state: ReviewState, cause: ConfidenceCause | null, entry: { id: EntryId, row: RowId, target: { id: TargetId } } }> } } }
    | { __typename: 'ProjectLeaseExpired', message: string }
   };

export type OutdatedRowsQueryVariables = Exact<{
  lease: ProjectLease;
}>;


export type OutdatedRowsQuery = { project:
    | { __typename: 'Project', review: { outdatedRows: Array<RowId> } }
    | { __typename: 'ProjectLeaseExpired', message: string }
   };

export type BeginEditingMutationVariables = Exact<{
  lease: ProjectLease;
}>;


export type BeginEditingMutation = { beginEditing: { outcome:
      | { __typename: 'EditingBegan', session: { id: EditingSessionId } }
      | { __typename: 'ProjectLeaseExpired', message: string }
     } };

export type EndEditingMutationVariables = Exact<{
  lease: ProjectLease;
  session: EditingSessionId;
}>;


export type EndEditingMutation = { endEditing: { outcome:
      | { __typename: 'EditingEnded' }
      | { __typename: 'EditingSessionEnded' }
      | { __typename: 'ProjectLeaseExpired' }
     } };

export type ConfirmEntryMutationVariables = Exact<{
  lease: ProjectLease;
  session: EditingSessionId;
  operationId: OperationId;
  baseRevision: Revision;
  entry: EntryId;
}>;


export type ConfirmEntryMutation = { confirmEntry: { outcome:
      | { __typename: 'ActionRejected', message: string }
      | { __typename: 'EditingSessionEnded', message: string }
      | { __typename: 'EntryConfirmed' }
      | { __typename: 'OperationIdReused', message: string }
      | { __typename: 'ProjectLeaseExpired', message: string }
      | { __typename: 'ReferenceNotFound', message: string }
      | { __typename: 'RevisionConflict', message: string }
     } };

export type ConfirmPendingEntriesMutationVariables = Exact<{
  lease: ProjectLease;
  session: EditingSessionId;
  operationId: OperationId;
  baseRevision: Revision;
}>;


export type ConfirmPendingEntriesMutation = { confirmPendingEntries: { outcome:
      | { __typename: 'ActionRejected', message: string }
      | { __typename: 'EditingSessionEnded', message: string }
      | { __typename: 'OperationIdReused', message: string }
      | { __typename: 'PendingEntriesConfirmed' }
      | { __typename: 'ProjectLeaseExpired', message: string }
      | { __typename: 'RevisionConflict', message: string }
     } };

export type SwitchReviewModeMutationVariables = Exact<{
  lease: ProjectLease;
  operationId: OperationId;
  mode: ReviewMode;
}>;


export type SwitchReviewModeMutation = { switchReviewMode: { outcome:
      | { __typename: 'ActionRejected', message: string }
      | { __typename: 'OperationIdReused', message: string }
      | { __typename: 'ProjectLeaseExpired', message: string }
      | { __typename: 'ReviewModeSwitched' }
     } };

export type RequestRetakeMutationVariables = Exact<{
  lease: ProjectLease;
  operationId: OperationId;
  baseRevision: Revision;
  entry: EntryId;
}>;


export type RequestRetakeMutation = { requestRetake: { outcome:
      | { __typename: 'ActionRejected', message: string }
      | { __typename: 'OperationIdReused', message: string }
      | { __typename: 'ProjectLeaseExpired', message: string }
      | { __typename: 'ReferenceNotFound', message: string }
      | { __typename: 'RetakeRequested' }
      | { __typename: 'RevisionConflict', message: string }
     } };

export type RevertBoundaryMutationVariables = Exact<{
  lease: ProjectLease;
  session: EditingSessionId;
  operationId: OperationId;
  baseRevision: Revision;
  entry: EntryId;
  slot: BoundarySlot;
}>;


export type RevertBoundaryMutation = { revertBoundary: { outcome:
      | { __typename: 'ActionRejected', message: string }
      | { __typename: 'BoundaryReverted' }
      | { __typename: 'EditingSessionEnded', message: string }
      | { __typename: 'OperationIdReused', message: string }
      | { __typename: 'ProjectLeaseExpired', message: string }
      | { __typename: 'ReferenceNotFound', message: string }
      | { __typename: 'RevisionConflict', message: string }
     } };

export type ValidateEntriesMutationVariables = Exact<{
  lease: ProjectLease;
  operationId: OperationId;
}>;


export type ValidateEntriesMutation = { validateEntries: { outcome:
      | { __typename: 'EntriesValidated', repaired: number, blocked: Array<EntryId> }
      | { __typename: 'OperationIdReused', message: string }
      | { __typename: 'ProjectLeaseExpired', message: string }
     } };

export type SongPlanQueryVariables = Exact<{
  lease: ProjectLease;
  song: SongId;
}>;


export type SongPlanQuery = { project:
    | { __typename: 'Project', repertoire: { song: { plan: { covers: number, unreachable: number, estimatedSeconds: number, rows: Array<{ id: RowId, prompt: string, moraCount: number }> } } | null } }
    | { __typename: 'ProjectLeaseExpired', message: string }
   };

export type SingSongMutationVariables = Exact<{
  lease: ProjectLease;
  song: SongId;
}>;


export type SingSongMutation = { singSong: { outcome:
      | { __typename: 'ActionRejected', message: string }
      | { __typename: 'DeviceUnavailable', message: string }
      | { __typename: 'EngineFailed', message: string }
      | { __typename: 'ProjectLeaseExpired', message: string }
      | { __typename: 'ReferenceNotFound', message: string }
      | { __typename: 'SongPlaybackStarted', playback: PlaybackId, durationMs: number, pitchRegionSwitches: Array<{ note: NoteId }> }
     } };

export type SubbanksQueryVariables = Exact<{
  lease: ProjectLease;
}>;


export type SubbanksQuery = { project:
    | { __typename: 'Project', revision: Revision, recording: { subbanks: Array<{ id: SubbankId, voiceColor: string | null, method: RecordingMethod, hasTakes: boolean, tone: { midi: number, name: string }, progress: { recordedRows: number, rows: number } }> } }
    | { __typename: 'ProjectLeaseExpired', message: string }
   };

export type InputEnvelopeSubscriptionVariables = Exact<{
  input: InputLeaseId;
}>;


export type InputEnvelopeSubscription = { inputEnvelope:
    | { __typename: 'InputEnvelopeFrame', clippedRuns: number, steps: Array<{ low: number, high: number }> }
    | { __typename: 'InputLeaseEnded' }
    | { __typename: 'StorageProblem' }
   };

export type RecordingInputSubscriptionVariables = Exact<{
  input: InputLeaseId;
}>;


export type RecordingInputSubscription = { inputEnvelope:
    | { __typename: 'InputEnvelopeFrame' }
    | { __typename: 'InputLeaseEnded' }
    | { __typename: 'StorageProblem' }
   };

export type CreateProjectMutationVariables = Exact<{
  operationId: OperationId;
  displayName: string;
  preset: MethodPresetId;
  tones: Array<number> | number;
  rules?: FileInput | null | undefined;
}>;


export type CreateProjectMutation = { createProject: { outcome:
      | { __typename: 'InvalidRequest', message: string }
      | { __typename: 'OperationIdReused', message: string }
      | { __typename: 'ProjectCreated', project: { id: ProjectId } }
      | { __typename: 'StorageProblem', message: string }
     } };

export type RecordScreenQueryVariables = Exact<{
  lease: ProjectLease;
}>;


export type RecordScreenQuery = { project:
    | { __typename: 'Project', repertoire: { bank: Array<{ ' $fragmentRefs'?: { 'RecordSidebar_SongFragment': RecordSidebar_SongFragment } }> } }
    | { __typename: 'ProjectLeaseExpired', message: string }
   };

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

export type VoiceScreenQueryVariables = Exact<{
  lease: ProjectLease;
}>;


export type VoiceScreenQuery = { project:
    | { __typename: 'Project', displayName: string, method: RecordingMethod, voice: (
        { required: number }
        & { ' $fragmentRefs'?: { 'VoicePortrait_VoiceSummaryFragment': VoicePortrait_VoiceSummaryFragment } }
      ), recording: { subbanks: Array<{ progress: { rows: number } }> }, repertoire: { bank: Array<(
          { id: SongId, title: string, singable: boolean, coverage: { missingUnits: number } }
          & { ' $fragmentRefs'?: { 'SongList_SongFragment': SongList_SongFragment;'SongDetail_SongFragment': SongDetail_SongFragment;'SongKey_SongFragment': SongKey_SongFragment } }
        )> } }
    | { __typename: 'ProjectLeaseExpired', message: string }
   };

export type ChooseImageColorMutationVariables = Exact<{
  lease: ProjectLease;
  operationId: OperationId;
  color?: ImageColor | null | undefined;
}>;


export type ChooseImageColorMutation = { chooseImageColor: { outcome:
      | { __typename: 'ImageColorChosen' }
      | { __typename: 'OperationIdReused', message: string }
      | { __typename: 'ProjectLeaseExpired', message: string }
      | { __typename: 'StorageProblem', message: string }
     } };

export type VoicebankQueryVariables = Exact<{
  lease: ProjectLease;
}>;


export type VoicebankQuery = { project:
    | { __typename: 'Project', displayName: string, voice: { imageColor: ImageColor | null, songsInBank: number, singableSongs: number, color: { hue: number, chroma: number, lightness: number } | null }, repertoire: { bank: Array<{ id: SongId, title: string, singability: Singability, range: { low: { name: string }, high: { name: string } } | null, coverage: { missingRows: number }, key: { rescuingTone: { name: string } | null } }> } }
    | { __typename: 'ProjectLeaseExpired', message: string }
   };

export type AddSubbankMutationVariables = Exact<{
  lease: ProjectLease;
  operationId: OperationId;
  voiceColor?: string | null | undefined;
  preset: MethodPresetId;
  tone: number;
}>;


export type AddSubbankMutation = { addSubbank: { outcome:
      | { __typename: 'InvalidRequest', message: string }
      | { __typename: 'OperationIdReused', message: string }
      | { __typename: 'ProjectLeaseExpired', message: string }
      | { __typename: 'ReferenceNotFound', message: string }
      | { __typename: 'StorageProblem', message: string }
      | { __typename: 'SubbankAdded' }
      | { __typename: 'SubbankConflict', message: string }
     } };

export type ReviseSubbankMutationVariables = Exact<{
  lease: ProjectLease;
  operationId: OperationId;
  baseRevision: Revision;
  subbank: SubbankId;
  voiceColor?: string | null | undefined;
  clearVoiceColor?: boolean | null | undefined;
  preset?: MethodPresetId | null | undefined;
}>;


export type ReviseSubbankMutation = { reviseSubbank: { receipt: { revision: Revision }, outcome:
      | { __typename: 'ActionRejected', message: string }
      | { __typename: 'InvalidRequest', message: string }
      | { __typename: 'OperationIdReused', message: string }
      | { __typename: 'ProjectLeaseExpired', message: string }
      | { __typename: 'ReferenceNotFound', message: string }
      | { __typename: 'RevisionConflict', message: string, code: string, actual: Revision }
      | { __typename: 'StorageProblem', message: string }
      | { __typename: 'SubbankConflict', message: string }
      | { __typename: 'SubbankRevised' }
     } };

export type RemoveSubbankMutationVariables = Exact<{
  lease: ProjectLease;
  operationId: OperationId;
  baseRevision: Revision;
  subbank: SubbankId;
  acknowledgedTakes: number;
}>;


export type RemoveSubbankMutation = { removeSubbank: { outcome:
      | { __typename: 'ActionRejected', message: string }
      | { __typename: 'OperationIdReused', message: string }
      | { __typename: 'ProjectLeaseExpired', message: string }
      | { __typename: 'ReferenceNotFound', message: string }
      | { __typename: 'ResourceBusy', message: string }
      | { __typename: 'RevisionConflict', message: string, code: string, actual: Revision }
      | { __typename: 'StorageProblem', message: string }
      | { __typename: 'SubbankRemoved' }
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
export const ItemList_RecordingRowFragmentDoc = new TypedDocumentString(`
    fragment ItemList_RecordingRow on RecordingRow {
  id
  prompt
  unitCount
  taken: takes(window: {offset: 0, limit: 1}) {
    total
  }
}
    `, {"fragmentName":"ItemList_RecordingRow"}) as unknown as TypedDocumentString<ItemList_RecordingRowFragment, unknown>;
export const PrivacyPanel_PrivacySettingsFragmentDoc = new TypedDocumentString(`
    fragment PrivacyPanel_PrivacySettings on PrivacySettings {
  usage
  crashReports
  lastSentAt
}
    `, {"fragmentName":"PrivacyPanel_PrivacySettings"}) as unknown as TypedDocumentString<PrivacyPanel_PrivacySettingsFragment, unknown>;
export const RecordSidebar_SongFragmentDoc = new TypedDocumentString(`
    fragment RecordSidebar_Song on Song {
  id
  title
  singability
  range {
    low {
      name
    }
    high {
      name
    }
  }
  coverage {
    covered
    required
    missingRows
  }
  key {
    rescuingTone {
      name
    }
  }
}
    `, {"fragmentName":"RecordSidebar_Song"}) as unknown as TypedDocumentString<RecordSidebar_SongFragment, unknown>;
export const RecordTimeline_PitchTrackFragmentDoc = new TypedDocumentString(`
    fragment RecordTimeline_PitchTrack on PitchTrack {
  hop
  hz
}
    `, {"fragmentName":"RecordTimeline_PitchTrack"}) as unknown as TypedDocumentString<RecordTimeline_PitchTrackFragment, unknown>;
export const RecordToolbar_GuideTempoFragmentDoc = new TypedDocumentString(`
    fragment RecordToolbar_GuideTempo on GuideTempo {
  bpm
  minBpm
  maxBpm
  stepBpm
}
    `, {"fragmentName":"RecordToolbar_GuideTempo"}) as unknown as TypedDocumentString<RecordToolbar_GuideTempoFragment, unknown>;
export const SongDetail_SongFragmentDoc = new TypedDocumentString(`
    fragment SongDetail_Song on Song {
  id
  title
}
    `, {"fragmentName":"SongDetail_Song"}) as unknown as TypedDocumentString<SongDetail_SongFragment, unknown>;
export const SongKey_SongFragmentDoc = new TypedDocumentString(`
    fragment SongKey_Song on Song {
  id
  title
  key {
    transpose
    recommendedTranspose
    nearRecordedTones
    rescuingTone {
      name
    }
  }
}
    `, {"fragmentName":"SongKey_Song"}) as unknown as TypedDocumentString<SongKey_SongFragment, unknown>;
export const SongList_SongFragmentDoc = new TypedDocumentString(`
    fragment SongList_Song on Song {
  id
  title
  singable
  coverage {
    missingUnits
    missingRows
  }
  key {
    nearRecordedTones
  }
}
    `, {"fragmentName":"SongList_Song"}) as unknown as TypedDocumentString<SongList_SongFragment, unknown>;
export const TakeGenerations_TakeFragmentDoc = new TypedDocumentString(`
    fragment TakeGenerations_Take on Take {
  id
  generation
  recordedAt
  durationMs
  validity
}
    `, {"fragmentName":"TakeGenerations_Take"}) as unknown as TypedDocumentString<TakeGenerations_TakeFragment, unknown>;
export const VoicePortrait_VoiceSummaryFragmentDoc = new TypedDocumentString(`
    fragment VoicePortrait_VoiceSummary on VoiceSummary {
  covered
  required
  singableSongs
  songsInBank
  rings {
    covered
    total
  }
  color {
    hue
    chroma
    lightness
  }
}
    `, {"fragmentName":"VoicePortrait_VoiceSummary"}) as unknown as TypedDocumentString<VoicePortrait_VoiceSummaryFragment, unknown>;
export const VoiceTile_ProjectListingFragmentDoc = new TypedDocumentString(`
    fragment VoiceTile_ProjectListing on ProjectListing {
  __typename
  ... on ProjectSummary {
    displayName
    method
    voice {
      covered
      required
      singableSongs
      songsInBank
      rings {
        covered
        total
      }
      color {
        hue
        chroma
        lightness
      }
    }
  }
  ... on UnreadableProject {
    unreadableName: displayName
    message
  }
}
    `, {"fragmentName":"VoiceTile_ProjectListing"}) as unknown as TypedDocumentString<VoiceTile_ProjectListingFragment, unknown>;
export const BundledModelNoticeDocument = new TypedDocumentString(`
    query BundledModelNotice {
  application {
    bundledModelNotice
  }
}
    `, {"hash":"sha256:d2e3df5dab486a0fb94f7dfa66327629078938dcf49bb2ba79d1fdefddc844b8"}) as unknown as TypedDocumentString<BundledModelNoticeQuery, BundledModelNoticeQueryVariables>;
export const CalibrateInputDocument = new TypedDocumentString(`
    mutation CalibrateInput($lease: ProjectLease!, $operationId: OperationId!, $input: InputLeaseId!, $durationMs: Int!) {
  calibrateInput(
    input: {lease: $lease, operationId: $operationId, input: $input, durationMs: $durationMs}
  ) {
    outcome {
      __typename
      ... on InputCalibrated {
        gain
        control
        peakDbfs
        settled
      }
      ... on Problem {
        message
      }
    }
  }
}
    `, {"hash":"sha256:079394a360c6b1461eea39dfd634a23d0aa590e1fad5dd47ae7423729b5267e3"}) as unknown as TypedDocumentString<CalibrateInputMutation, CalibrateInputMutationVariables>;
export const GainDriftDocument = new TypedDocumentString(`
    query GainDrift($lease: ProjectLease!) {
  project(lease: $lease) {
    __typename
    ... on Project {
      recording {
        input {
          id
          gainDrift {
            savedGain
            currentGain
          }
        }
      }
    }
    ... on Problem {
      message
    }
  }
}
    `, {"hash":"sha256:af341a5801cbac4439b6a0be5ddc2acbc5cb8d037fea348540b01c19a528eeec"}) as unknown as TypedDocumentString<GainDriftQuery, GainDriftQueryVariables>;
export const RestoreSavedGainDocument = new TypedDocumentString(`
    mutation RestoreSavedGain($input: InputLeaseId!) {
  restoreSavedGain(input: {input: $input}) {
    outcome {
      __typename
      ... on Problem {
        message
      }
    }
  }
}
    `, {"hash":"sha256:0b977853b888384fdb7b951053eff2b12d9f349decd4bd014a14e8e6e4e62a78"}) as unknown as TypedDocumentString<RestoreSavedGainMutation, RestoreSavedGainMutationVariables>;
export const ReadDiagnosticsDraftDocument = new TypedDocumentString(`
    query ReadDiagnosticsDraft {
  diagnosticsDraft {
    id
    text
  }
}
    `, {"hash":"sha256:a535cc3f14cadc010e425dfde9f79833a3240afcb2653d43c2a0b98437a89612"}) as unknown as TypedDocumentString<ReadDiagnosticsDraftQuery, ReadDiagnosticsDraftQueryVariables>;
export const SaveDiagnosticsDocument = new TypedDocumentString(`
    mutation SaveDiagnostics($operationId: OperationId!, $draft: DiagnosticsId!) {
  saveDiagnostics(input: {operationId: $operationId, draft: $draft}) {
    outcome {
      __typename
      ... on DiagnosticsSaved {
        fileName
      }
      ... on Problem {
        message
      }
    }
  }
}
    `, {"hash":"sha256:4d2523a7ea157e3edee177fba341a8915b28513c6eca359bb63578e08c0fda22"}) as unknown as TypedDocumentString<SaveDiagnosticsMutation, SaveDiagnosticsMutationVariables>;
export const CheckGuideLeakDocument = new TypedDocumentString(`
    mutation CheckGuideLeak($input: InputLeaseId!, $tone: Int!) {
  checkGuideLeak(input: {input: $input, tone: $tone}) {
    outcome {
      __typename
      ... on GuideLeakChecked {
        check {
          leaking
        }
      }
      ... on Problem {
        message
      }
    }
  }
}
    `, {"hash":"sha256:2782163ced521107e60cf31f0889efac790a579291a70ed7dccdd06f91a34738"}) as unknown as TypedDocumentString<CheckGuideLeakMutation, CheckGuideLeakMutationVariables>;
export const MethodPresetsDocument = new TypedDocumentString(`
    query MethodPresets($toneCount: Int!) {
  catalog {
    methodPresets(toneCount: $toneCount) {
      id
      label
      summary
      rowCount
      unitCount
      estimatedSeconds
      passes
      reach
      reading
    }
  }
}
    `, {"hash":"sha256:46a30c93770092054ab6fc2cb5e056b0f353b9cf080f1cc6c863e70299705e63"}) as unknown as TypedDocumentString<MethodPresetsQuery, MethodPresetsQueryVariables>;
export const SavePackageSettingsDocument = new TypedDocumentString(`
    mutation SavePackageSettings($lease: ProjectLease!, $operationId: OperationId!, $settings: DistributionSettingsInput!) {
  saveDistributionSettings(
    input: {lease: $lease, operationId: $operationId, settings: $settings}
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
    `, {"hash":"sha256:15f329d01c4e8cf0dd5f713a6f28b9c10e76e16d75b54f6a664f42a2399b037c"}) as unknown as TypedDocumentString<SavePackageSettingsMutation, SavePackageSettingsMutationVariables>;
export const JobQueueDocument = new TypedDocumentString(`
    subscription JobQueue($lease: ProjectLease!) {
  jobQueue(lease: $lease) {
    __typename
    ... on JobQueueCounts {
      pending
    }
  }
}
    `, {"hash":"sha256:6d65a5966028b91c86c15df642d2d51e34d51375472ce598ff7ef62bd1fcfc3f"}) as unknown as TypedDocumentString<JobQueueSubscription, JobQueueSubscriptionVariables>;
export const ProjectNoticesDocument = new TypedDocumentString(`
    query ProjectNotices($lease: ProjectLease!) {
  project(lease: $lease) {
    __typename
    ... on Project {
      notices {
        kind
        ... on RulesFileRestored {
          keptAs
        }
      }
    }
  }
}
    `, {"hash":"sha256:0422407a76d42b06c2bdd54a96b15b12672446b1e9e297eef443b320d8ed447f"}) as unknown as TypedDocumentString<ProjectNoticesQuery, ProjectNoticesQueryVariables>;
export const DismissProjectNoticeDocument = new TypedDocumentString(`
    mutation DismissProjectNotice($lease: ProjectLease!, $operationId: OperationId!) {
  dismissProjectNotice(
    input: {lease: $lease, operationId: $operationId, kind: RULES_FILE_RESTORED}
  ) {
    outcome {
      __typename
      ... on Problem {
        message
      }
    }
  }
}
    `, {"hash":"sha256:7eb798601a7359c9f3a2111fb8e0febc497caffa0864fdb4d4f3720c7d5d28b0"}) as unknown as TypedDocumentString<DismissProjectNoticeMutation, DismissProjectNoticeMutationVariables>;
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
export const ExportSettingsFileDocument = new TypedDocumentString(`
    mutation ExportSettingsFile($lease: ProjectLease!, $operationId: OperationId!, $encoding: TextEncoding!) {
  exportSettingsFile(
    input: {lease: $lease, operationId: $operationId, encoding: $encoding}
  ) {
    outcome {
      __typename
      ... on Problem {
        message
      }
    }
  }
}
    `, {"hash":"sha256:ef20ae0dd46e9699ea6169efa8453dbe34a3437bf13df8ac309c82dbf2fca7a8"}) as unknown as TypedDocumentString<ExportSettingsFileMutation, ExportSettingsFileMutationVariables>;
export const SongBankSongsDocument = new TypedDocumentString(`
    query SongBankSongs($lease: ProjectLease!) {
  project(lease: $lease) {
    __typename
    ... on Project {
      repertoire {
        songs {
          id
          title
          inBank
          license
          noteCount
        }
      }
    }
    ... on Problem {
      message
    }
  }
}
    `, {"hash":"sha256:dfff1118ac8091fbf6d045638031090312bd5dd58bd5265653fe47abc7ba0b79"}) as unknown as TypedDocumentString<SongBankSongsQuery, SongBankSongsQueryVariables>;
export const SongFileDraftsDocument = new TypedDocumentString(`
    query SongFileDrafts($input: SongFileDraftsInput!) {
  songFileDrafts(input: $input) {
    __typename
    ... on SongFileDrafts {
      drafts {
        titleHint
        noteCount
        lowest {
          name
        }
        highest {
          name
        }
      }
    }
    ... on Problem {
      message
    }
  }
}
    `, {"hash":"sha256:8dfb7558e4f37fcdefb646706f99fbc60169e030360e80f6313127595d00face"}) as unknown as TypedDocumentString<SongFileDraftsQuery, SongFileDraftsQueryVariables>;
export const ImportSongsDocument = new TypedDocumentString(`
    mutation ImportSongs($lease: ProjectLease!, $operationId: OperationId!, $file: FileInput!, $titles: [String!]!) {
  importSongs(
    input: {lease: $lease, operationId: $operationId, file: $file, titles: $titles}
  ) {
    outcome {
      __typename
      ... on SongsImported {
        songs {
          id
        }
      }
      ... on Problem {
        message
      }
    }
  }
}
    `, {"hash":"sha256:b389ccb11853e42250f00cae3355e57aae02f66fb3f2bc89942e867d9c22f6ea"}) as unknown as TypedDocumentString<ImportSongsMutation, ImportSongsMutationVariables>;
export const RenameSongDocument = new TypedDocumentString(`
    mutation RenameSong($lease: ProjectLease!, $operationId: OperationId!, $song: SongId!, $title: String!) {
  renameSong(
    input: {lease: $lease, operationId: $operationId, song: $song, title: $title}
  ) {
    outcome {
      __typename
      ... on Problem {
        message
      }
    }
  }
}
    `, {"hash":"sha256:0927d66bcee9419bf1c3597acb5756f66794d2dfa5f59e479dbbf8395d73b13f"}) as unknown as TypedDocumentString<RenameSongMutation, RenameSongMutationVariables>;
export const AddSongToBankDocument = new TypedDocumentString(`
    mutation AddSongToBank($lease: ProjectLease!, $operationId: OperationId!, $song: SongId!) {
  addSongToBank(input: {lease: $lease, operationId: $operationId, song: $song}) {
    outcome {
      __typename
      ... on Problem {
        message
      }
    }
  }
}
    `, {"hash":"sha256:982e70fbd70b5ae6439f6600d40be5786bd927e86803e2a1d61d3f92036051fa"}) as unknown as TypedDocumentString<AddSongToBankMutation, AddSongToBankMutationVariables>;
export const RemoveSongFromBankDocument = new TypedDocumentString(`
    mutation RemoveSongFromBank($lease: ProjectLease!, $operationId: OperationId!, $song: SongId!) {
  removeSongFromBank(
    input: {lease: $lease, operationId: $operationId, song: $song}
  ) {
    outcome {
      __typename
      ... on Problem {
        message
      }
    }
  }
}
    `, {"hash":"sha256:3370ac6e2b13aa02dbafe2ada065557b3c484de247362e1285cf972b5d6878f2"}) as unknown as TypedDocumentString<RemoveSongFromBankMutation, RemoveSongFromBankMutationVariables>;
export const TransposeSongDocument = new TypedDocumentString(`
    mutation TransposeSong($lease: ProjectLease!, $operationId: OperationId!, $song: SongId!, $semitones: Int!) {
  transposeSong(
    input: {lease: $lease, operationId: $operationId, song: $song, semitones: $semitones}
  ) {
    outcome {
      __typename
      ... on Problem {
        message
      }
    }
  }
}
    `, {"hash":"sha256:b1e61654b22f153bb7ff1d55cf1d26b95a83ec3b36d9c5565a1dcd41d12b28d9"}) as unknown as TypedDocumentString<TransposeSongMutation, TransposeSongMutationVariables>;
export const SongNotesDocument = new TypedDocumentString(`
    query SongNotes($lease: ProjectLease!, $song: SongId!, $window: WindowInput!) {
  project(lease: $lease) {
    __typename
    ... on Project {
      repertoire {
        song(id: $song) {
          notes(window: $window) {
            total
            items {
              id
              lyric
              tone {
                name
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
    `, {"hash":"sha256:642ee76aedb9de7072f22111bd8c0411f126b21394cc990fde102df51f33cd9c"}) as unknown as TypedDocumentString<SongNotesQuery, SongNotesQueryVariables>;
export const RepackRecordingListDocument = new TypedDocumentString(`
    mutation RepackRecordingList($lease: ProjectLease!, $operationId: OperationId!, $selections: [SongSelectionInput!]!) {
  repackRecordingList(
    input: {lease: $lease, operationId: $operationId, selections: $selections}
  ) {
    outcome {
      __typename
      ... on RecordingListRepacked {
        addedRows
      }
      ... on Problem {
        message
      }
    }
  }
}
    `, {"hash":"sha256:57a52587c92a6491400a577ffacb25a2aa23a2eab7baa2d5b9660c90d8bfe8ed"}) as unknown as TypedDocumentString<RepackRecordingListMutation, RepackRecordingListMutationVariables>;
export const ToneCatalogDocument = new TypedDocumentString(`
    query ToneCatalog {
  catalog {
    toneOptions {
      midi
      name
    }
    toneSuggestions {
      label
      tones {
        midi
        name
      }
    }
  }
}
    `, {"hash":"sha256:988cf529c806ac32a68013370bd28c489fad26b7cf254f0bbe1a7018df63b063"}) as unknown as TypedDocumentString<ToneCatalogQuery, ToneCatalogQueryVariables>;
export const PackageSettingsDocument = new TypedDocumentString(`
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
    `, {"hash":"sha256:b76bec759efb43b70c8bd77ec76be072b2ce59ccddd2eef3af38f683fd01c589"}) as unknown as TypedDocumentString<PackageSettingsQuery, PackageSettingsQueryVariables>;
export const PackageReadinessDocument = new TypedDocumentString(`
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
    `, {"hash":"sha256:ce65ac46a74fb900a8d1a6e0f4cdf91913f302a1f9b9e39906843d97ebd7c3cf"}) as unknown as TypedDocumentString<PackageReadinessQuery, PackageReadinessQueryVariables>;
export const PackageImageDocument = new TypedDocumentString(`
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
    `, {"hash":"sha256:93a104a1de10151bfbdab137fcc1034e343bf1bdd2cf50607d4f05446550e332"}) as unknown as TypedDocumentString<PackageImageQuery, PackageImageQueryVariables>;
export const PackageContentsDocument = new TypedDocumentString(`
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
    `, {"hash":"sha256:b02d8170ca4214d0b21dfa2558eb82179ef6bd2dc6d98c209607102e947e575e"}) as unknown as TypedDocumentString<PackageContentsQuery, PackageContentsQueryVariables>;
export const PackageReleasesDocument = new TypedDocumentString(`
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
    `, {"hash":"sha256:0d323acccb8964541cb959bc191d31c0c39491674721c3c8db55747a9a6f519d"}) as unknown as TypedDocumentString<PackageReleasesQuery, PackageReleasesQueryVariables>;
export const ReplacePackageImageDocument = new TypedDocumentString(`
    mutation ReplacePackageImage($lease: ProjectLease!, $operationId: OperationId!, $role: ImageRole!, $file: FileInput!) {
  replaceDistributionImage(
    input: {lease: $lease, operationId: $operationId, role: $role, file: $file}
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
    `, {"hash":"sha256:c56c6ebc776cb7c18c4ee4a20ac3816cfe60b0985c2a082303e629a3c0ea9b3d"}) as unknown as TypedDocumentString<ReplacePackageImageMutation, ReplacePackageImageMutationVariables>;
export const RemovePackageImageDocument = new TypedDocumentString(`
    mutation RemovePackageImage($lease: ProjectLease!, $operationId: OperationId!, $role: ImageRole!) {
  removeDistributionImage(
    input: {lease: $lease, operationId: $operationId, role: $role}
  ) {
    outcome {
      __typename
      ... on Problem {
        message
      }
    }
  }
}
    `, {"hash":"sha256:6afaa2ec2fc98b1026afc581aeae23620099f7d34bc66fd7ab869735b5c92da0"}) as unknown as TypedDocumentString<RemovePackageImageMutation, RemovePackageImageMutationVariables>;
export const PrepareExportDocument = new TypedDocumentString(`
    mutation PrepareExport($lease: ProjectLease!, $method: RecordingMethod) {
  prepareExport(input: {lease: $lease, method: $method}) {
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
    `, {"hash":"sha256:7955400d90c61d7d1f5e9859a4225f615ba5eb02edb0e349c91818330a977bc7"}) as unknown as TypedDocumentString<PrepareExportMutation, PrepareExportMutationVariables>;
export const CommitExportDocument = new TypedDocumentString(`
    mutation CommitExport($lease: ProjectLease!, $operationId: OperationId!, $plan: ExportPlanId!) {
  commitExport(input: {lease: $lease, operationId: $operationId, plan: $plan}) {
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
    `, {"hash":"sha256:008f2c5daa00c51ea4e1c9ff7672e918bbe57808c7bab846c5f2987d35d99d95"}) as unknown as TypedDocumentString<CommitExportMutation, CommitExportMutationVariables>;
export const InputDevicesDocument = new TypedDocumentString(`
    query InputDevices {
  audio {
    __typename
    ... on AudioEnvironment {
      inputDevices {
        id
        name
      }
    }
    ... on Problem {
      message
    }
  }
}
    `, {"hash":"sha256:4719c60c2c58be7cdee76071000b33daf584afbd4d1bb29943a263fa6b428da9"}) as unknown as TypedDocumentString<InputDevicesQuery, InputDevicesQueryVariables>;
export const CurrentInputDocument = new TypedDocumentString(`
    query CurrentInput($lease: ProjectLease!) {
  project(lease: $lease) {
    __typename
    ... on Project {
      recording {
        chosenDevice
        input {
          id
          device
        }
      }
    }
    ... on Problem {
      message
    }
  }
}
    `, {"hash":"sha256:8df261494191444480cfa4d7b8f46c63b09e6af59f7afabd2d04fbc3e7b7dba8"}) as unknown as TypedDocumentString<CurrentInputQuery, CurrentInputQueryVariables>;
export const CurrentCaptureDocument = new TypedDocumentString(`
    query CurrentCapture($lease: ProjectLease!) {
  project(lease: $lease) {
    __typename
    ... on Project {
      recording {
        activeCapture {
          id
        }
      }
    }
    ... on Problem {
      message
    }
  }
}
    `, {"hash":"sha256:e62fdf046ac9f93d62c99845590be52bcb522511157c9084d83579804ff39eb0"}) as unknown as TypedDocumentString<CurrentCaptureQuery, CurrentCaptureQueryVariables>;
export const ArmInputDocument = new TypedDocumentString(`
    mutation ArmInput($lease: ProjectLease!, $operationId: OperationId!, $device: DeviceId!) {
  armInput(input: {lease: $lease, operationId: $operationId, device: $device}) {
    outcome {
      __typename
      ... on InputArmed {
        input {
          id
          processing
        }
      }
      ... on Problem {
        message
      }
    }
  }
}
    `, {"hash":"sha256:0663a3e1d5f099fa9698eae4e0a83186c1b23db9f01e554190f85750a624fa03"}) as unknown as TypedDocumentString<ArmInputMutation, ArmInputMutationVariables>;
export const ProbeInputDocument = new TypedDocumentString(`
    mutation ProbeInput($input: InputLeaseId!, $durationMs: Int!) {
  probeInput(input: {input: $input, durationMs: $durationMs}) {
    outcome {
      __typename
      ... on InputProbed {
        peak
      }
      ... on Problem {
        message
      }
    }
  }
}
    `, {"hash":"sha256:25a5f739227f19c52be0a09da6962a02df7c010b2f93acf3b52635a83d662e7a"}) as unknown as TypedDocumentString<ProbeInputMutation, ProbeInputMutationVariables>;
export const LibraryDocument = new TypedDocumentString(`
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
    fragment VoiceTile_ProjectListing on ProjectListing {
  __typename
  ... on ProjectSummary {
    displayName
    method
    voice {
      covered
      required
      singableSongs
      songsInBank
      rings {
        covered
        total
      }
      color {
        hue
        chroma
        lightness
      }
    }
  }
  ... on UnreadableProject {
    unreadableName: displayName
    message
  }
}`, {"hash":"sha256:0acad0f935da82bfeedea7c636f40342e36941934e3acf1be8606f07ef9ff221"}) as unknown as TypedDocumentString<LibraryQuery, LibraryQueryVariables>;
export const RenameProjectDocument = new TypedDocumentString(`
    mutation RenameProject($operationId: OperationId!, $project: ProjectId!, $displayName: String!) {
  renameProject(
    input: {operationId: $operationId, project: $project, displayName: $displayName}
  ) {
    outcome {
      __typename
      ... on Problem {
        message
      }
    }
  }
}
    `, {"hash":"sha256:05a09603e6ef1564e4ca6511774d8ca94a0f449b73e2b5af4292dcaa458a59e4"}) as unknown as TypedDocumentString<RenameProjectMutation, RenameProjectMutationVariables>;
export const PlayTakeDocument = new TypedDocumentString(`
    mutation PlayTake($lease: ProjectLease!, $take: TakeId!) {
  playTake(input: {lease: $lease, take: $take}) {
    outcome {
      __typename
      ... on PlaybackStarted {
        playback
      }
      ... on Problem {
        message
      }
    }
  }
}
    `, {"hash":"sha256:3d0b4a708e293f403be8b78ba477d7933e20f6e116b4bb968672d81f81edd4c9"}) as unknown as TypedDocumentString<PlayTakeMutation, PlayTakeMutationVariables>;
export const AuditionTakeDocument = new TypedDocumentString(`
    mutation AuditionTake($lease: ProjectLease!, $take: TakeId!, $tone: Int!, $lengthMs: Float!) {
  auditionTake(
    input: {lease: $lease, take: $take, tone: $tone, lengthMs: $lengthMs}
  ) {
    outcome {
      __typename
      ... on PlaybackStarted {
        playback
      }
      ... on Problem {
        message
      }
    }
  }
}
    `, {"hash":"sha256:f006ce908a24fc430eb8438eb91ee475a2f900740e3e4f567ea1fa956beadbad"}) as unknown as TypedDocumentString<AuditionTakeMutation, AuditionTakeMutationVariables>;
export const PlayGuidePitchDocument = new TypedDocumentString(`
    mutation PlayGuidePitch($input: InputLeaseId!, $tone: Int!) {
  playGuidePitch(input: {input: $input, tone: $tone}) {
    outcome {
      __typename
      ... on PlaybackStarted {
        playback
      }
      ... on Problem {
        message
      }
    }
  }
}
    `, {"hash":"sha256:a07a797d3b0041b2d4fb075351cf8d7376367f394c6f068340bb72b1f8a6ebd2"}) as unknown as TypedDocumentString<PlayGuidePitchMutation, PlayGuidePitchMutationVariables>;
export const StopPlaybackDocument = new TypedDocumentString(`
    mutation StopPlayback($playback: PlaybackId!) {
  stopPlayback(input: {playback: $playback}) {
    outcome {
      __typename
    }
  }
}
    `, {"hash":"sha256:a5a86a982a172b1917c44373f64a4ac2ea0d9b62ce5507e98328fc1396239e8c"}) as unknown as TypedDocumentString<StopPlaybackMutation, StopPlaybackMutationVariables>;
export const RecordingProgressDocument = new TypedDocumentString(`
    query RecordingProgress($lease: ProjectLease!, $subbank: SubbankId) {
  project(lease: $lease) {
    __typename
    ... on Project {
      voice {
        covered
        required
      }
      recording {
        order {
          mode
          upcoming(window: {offset: 0, limit: 1}, subbank: $subbank) {
            items {
              id
              prompt
            }
          }
        }
        remaining {
          seconds
          rows
        }
        subbanks {
          tone {
            midi
            name
          }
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
    `, {"hash":"sha256:a401246620314951b562eaf6870cd17e0840bb980b14e136e95114539e0701dd"}) as unknown as TypedDocumentString<RecordingProgressQuery, RecordingProgressQueryVariables>;
export const RecordingRowsDocument = new TypedDocumentString(`
    query RecordingRows($lease: ProjectLease!, $offset: Int!) {
  project(lease: $lease) {
    __typename
    ... on Project {
      revision
      recording {
        rows(window: {offset: $offset, limit: 1000}) {
          total
          items {
            ...ItemList_RecordingRow
            id
            subbank
            prompt
            state
            unitCount
            moraCount
            hardMoraCount
            targets {
              renderedAlias
            }
            adoptedTake
            takes(window: {offset: 0, limit: 1000}) {
              items {
                ...TakeGenerations_Take
                id
                generation
                durationMs
                validity
                label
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
    fragment ItemList_RecordingRow on RecordingRow {
  id
  prompt
  unitCount
  taken: takes(window: {offset: 0, limit: 1}) {
    total
  }
}
fragment TakeGenerations_Take on Take {
  id
  generation
  recordedAt
  durationMs
  validity
}`, {"hash":"sha256:2584cdc6e24cc919af45239eef1e46dc9d8c238397c94b73203de78ed5a6eb40"}) as unknown as TypedDocumentString<RecordingRowsQuery, RecordingRowsQueryVariables>;
export const UpcomingRowsDocument = new TypedDocumentString(`
    query UpcomingRows($lease: ProjectLease!, $offset: Int!) {
  project(lease: $lease) {
    __typename
    ... on Project {
      revision
      recording {
        order {
          upcoming(window: {offset: $offset, limit: 1000}) {
            total
            items {
              id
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
    `, {"hash":"sha256:a8616c5edfdb20de4392b7248f89936756073f1b82f5bca37750409ed1502a4a"}) as unknown as TypedDocumentString<UpcomingRowsQuery, UpcomingRowsQueryVariables>;
export const RecordingGuideDocument = new TypedDocumentString(`
    query RecordingGuide($lease: ProjectLease!) {
  project(lease: $lease) {
    __typename
    ... on Project {
      recording {
        autoAdvanceMs
        guideTempo {
          ...RecordToolbar_GuideTempo
          beatMs
          leadInMs
        }
      }
    }
    ... on Problem {
      message
    }
  }
}
    fragment RecordToolbar_GuideTempo on GuideTempo {
  bpm
  minBpm
  maxBpm
  stepBpm
}`, {"hash":"sha256:19ec36fc312d08da2e0b37d8401fa769257283a2109bdd9230c955c7704b2cdf"}) as unknown as TypedDocumentString<RecordingGuideQuery, RecordingGuideQueryVariables>;
export const TakePitchDocument = new TypedDocumentString(`
    query TakePitch($lease: ProjectLease!, $take: TakeId!) {
  project(lease: $lease) {
    __typename
    ... on Project {
      recording {
        take(id: $take) {
          pitch {
            ...RecordTimeline_PitchTrack
          }
        }
      }
    }
    ... on Problem {
      message
    }
  }
}
    fragment RecordTimeline_PitchTrack on PitchTrack {
  hop
  hz
}`, {"hash":"sha256:94828ba308d28e1201fe8a0e1bfdb5f9ec7368ffaf7d6c07c4defb4c0c88968b"}) as unknown as TypedDocumentString<TakePitchQuery, TakePitchQueryVariables>;
export const TakeWaveDocument = new TypedDocumentString(`
    query TakeWave($input: WaveformWindowInput!) {
  waveformWindow(input: $input) {
    __typename
    ... on WaveformWindow {
      columns {
        low
        high
      }
    }
    ... on Problem {
      message
    }
  }
}
    `, {"hash":"sha256:254185815367d8611289a77945f027f8a3222bc7d5125e79bbf99076013558ed"}) as unknown as TypedDocumentString<TakeWaveQuery, TakeWaveQueryVariables>;
export const RecordingSpaceDocument = new TypedDocumentString(`
    query RecordingSpace($lease: ProjectLease!) {
  project(lease: $lease) {
    __typename
    ... on Project {
      recording {
        space {
          remainingRows
          rowsThatFit
          sufficient
        }
      }
    }
    ... on Problem {
      message
    }
  }
}
    `, {"hash":"sha256:53761e3c5458cfb73d90a6caa8dca45df84a01d7d2ea54894339ac3734657a3e"}) as unknown as TypedDocumentString<RecordingSpaceQuery, RecordingSpaceQueryVariables>;
export const StartTakeDocument = new TypedDocumentString(`
    mutation StartTake($lease: ProjectLease!, $input: InputLeaseId!, $row: RowId, $subbank: SubbankId) {
  startTake(input: {lease: $lease, input: $input, row: $row, subbank: $subbank}) {
    outcome {
      __typename
      ... on TakeStarted {
        capture {
          id
        }
      }
      ... on Problem {
        commit
        message
      }
    }
  }
}
    `, {"hash":"sha256:6196facf33f676025c49f500c8aa9059af7ca72980d03080a11acd22f3a77307"}) as unknown as TypedDocumentString<StartTakeMutation, StartTakeMutationVariables>;
export const FinishTakeDocument = new TypedDocumentString(`
    mutation FinishTake($lease: ProjectLease!, $operationId: OperationId!, $capture: CaptureId!) {
  finishTake(input: {lease: $lease, operationId: $operationId, capture: $capture}) {
    outcome {
      __typename
      ... on TakeCommitted {
        take {
          id
          row
          durationMs
          validity
          capture {
            discontinuities
            peakDbfs
            leadingMarginMs
            trailingMarginMs
          }
        }
      }
      ... on Problem {
        code
        commit
        message
      }
    }
  }
}
    `, {"hash":"sha256:855bae68b0b69f91bb787e0c038526eb87a41e673c31fdfcbf7c256e81e08f1c"}) as unknown as TypedDocumentString<FinishTakeMutation, FinishTakeMutationVariables>;
export const TakeDerivationDocument = new TypedDocumentString(`
    query TakeDerivation($lease: ProjectLease!, $take: TakeId!) {
  project(lease: $lease) {
    __typename
    ... on Project {
      recording {
        take(id: $take) {
          analysis {
            __typename
            ... on AnalysisFailed {
              message
            }
          }
          entries {
            id
          }
        }
      }
    }
    ... on Problem {
      message
    }
  }
}
    `, {"hash":"sha256:aa06574a84f9191b0a31ea382b0405ea3b2818a2e085fc75e5815f690dd66975"}) as unknown as TypedDocumentString<TakeDerivationQuery, TakeDerivationQueryVariables>;
export const AdoptTakeDocument = new TypedDocumentString(`
    mutation AdoptTake($lease: ProjectLease!, $operationId: OperationId!, $baseRevision: Revision!, $row: RowId!, $take: TakeId!) {
  adoptTake(
    input: {lease: $lease, operationId: $operationId, baseRevision: $baseRevision, row: $row, take: $take}
  ) {
    outcome {
      __typename
      ... on Problem {
        message
      }
    }
  }
}
    `, {"hash":"sha256:5f62d2398c12dab81b2b3e148818f09aa9286a1c7e5d02cfe68bec1c0cd03fe1"}) as unknown as TypedDocumentString<AdoptTakeMutation, AdoptTakeMutationVariables>;
export const RenameTakeDocument = new TypedDocumentString(`
    mutation RenameTake($lease: ProjectLease!, $operationId: OperationId!, $take: TakeId!, $label: String) {
  renameTake(
    input: {lease: $lease, operationId: $operationId, take: $take, label: $label}
  ) {
    outcome {
      __typename
      ... on Problem {
        message
      }
    }
  }
}
    `, {"hash":"sha256:d11df25b584b6227f39b0f8b7e947d8618fc7613e0c3f8620eca8cb3e7c98d29"}) as unknown as TypedDocumentString<RenameTakeMutation, RenameTakeMutationVariables>;
export const ChooseRecordingOrderDocument = new TypedDocumentString(`
    mutation ChooseRecordingOrder($lease: ProjectLease!, $operationId: OperationId!, $mode: RecordingOrderMode!) {
  chooseRecordingOrder(
    input: {lease: $lease, operationId: $operationId, mode: $mode}
  ) {
    outcome {
      __typename
      ... on Problem {
        message
      }
    }
  }
}
    `, {"hash":"sha256:413122ccbf0a102f10c7f70434d58cf7fc74ec74f3cd6ce84e05fd71301de412"}) as unknown as TypedDocumentString<ChooseRecordingOrderMutation, ChooseRecordingOrderMutationVariables>;
export const SetGuideTempoDocument = new TypedDocumentString(`
    mutation SetGuideTempo($lease: ProjectLease!, $operationId: OperationId!, $bpm: Int!) {
  setGuideTempo(input: {lease: $lease, operationId: $operationId, bpm: $bpm}) {
    outcome {
      __typename
      ... on GuideTempoSet {
        tempo {
          ...RecordToolbar_GuideTempo
          beatMs
          leadInMs
        }
      }
      ... on Problem {
        message
      }
    }
  }
}
    fragment RecordToolbar_GuideTempo on GuideTempo {
  bpm
  minBpm
  maxBpm
  stepBpm
}`, {"hash":"sha256:1489a380b956565c0302b9b8d12f372c8e63492e57b0b81f5e15acd554c75335"}) as unknown as TypedDocumentString<SetGuideTempoMutation, SetGuideTempoMutationVariables>;
export const TakeCutsDocument = new TypedDocumentString(`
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
    `, {"hash":"sha256:f9e9fd3bb94835362076a9711d92b456eb5aef4d8d65465b1feb218661504a4c"}) as unknown as TypedDocumentString<TakeCutsQuery, TakeCutsQueryVariables>;
export const ReviewSummaryDocument = new TypedDocumentString(`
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
    `, {"hash":"sha256:f84ea400a64846051cd6663f9e2c83baa0c7072c6f5bd3f6153a5507ff83b836"}) as unknown as TypedDocumentString<ReviewSummaryQuery, ReviewSummaryQueryVariables>;
export const ReviewQueueDocument = new TypedDocumentString(`
    query ReviewQueue($lease: ProjectLease!, $offset: Int!) {
  project(lease: $lease) {
    __typename
    ... on Project {
      revision
      review {
        queue(window: {offset: $offset, limit: 1000}) {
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
    `, {"hash":"sha256:6270850b7a5153fb982050f718ee4f35afd23070a7ea9c9f88823de43c704b41"}) as unknown as TypedDocumentString<ReviewQueueQuery, ReviewQueueQueryVariables>;
export const OutdatedRowsDocument = new TypedDocumentString(`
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
    `, {"hash":"sha256:1981f6172f3fbc02bbba600ce379f5aa5f4053cf50eb48e5f250297555f7ab67"}) as unknown as TypedDocumentString<OutdatedRowsQuery, OutdatedRowsQueryVariables>;
export const BeginEditingDocument = new TypedDocumentString(`
    mutation BeginEditing($lease: ProjectLease!) {
  beginEditing(input: {lease: $lease}) {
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
    `, {"hash":"sha256:6f074e5ef0827dde796e33c409372f8f9c7f06f70a3ebe2f6e3f15251f02c240"}) as unknown as TypedDocumentString<BeginEditingMutation, BeginEditingMutationVariables>;
export const EndEditingDocument = new TypedDocumentString(`
    mutation EndEditing($lease: ProjectLease!, $session: EditingSessionId!) {
  endEditing(input: {lease: $lease, session: $session}) {
    outcome {
      __typename
    }
  }
}
    `, {"hash":"sha256:c0416335d2a282ea1e94a1a4b4242f850a31521fad3b6e4c684764f2c885f3c6"}) as unknown as TypedDocumentString<EndEditingMutation, EndEditingMutationVariables>;
export const ConfirmEntryDocument = new TypedDocumentString(`
    mutation ConfirmEntry($lease: ProjectLease!, $session: EditingSessionId!, $operationId: OperationId!, $baseRevision: Revision!, $entry: EntryId!) {
  confirmEntry(
    input: {lease: $lease, session: $session, operationId: $operationId, baseRevision: $baseRevision, entry: $entry}
  ) {
    outcome {
      __typename
      ... on Problem {
        message
      }
    }
  }
}
    `, {"hash":"sha256:702836d61e13c1fce8b44c2f97ef7cff129a89bf0ba1d9560acfd8265c6ff28f"}) as unknown as TypedDocumentString<ConfirmEntryMutation, ConfirmEntryMutationVariables>;
export const ConfirmPendingEntriesDocument = new TypedDocumentString(`
    mutation ConfirmPendingEntries($lease: ProjectLease!, $session: EditingSessionId!, $operationId: OperationId!, $baseRevision: Revision!) {
  confirmPendingEntries(
    input: {lease: $lease, session: $session, operationId: $operationId, baseRevision: $baseRevision}
  ) {
    outcome {
      __typename
      ... on Problem {
        message
      }
    }
  }
}
    `, {"hash":"sha256:34a2df80573066587800d9d003bb0383a2973fb292e4dabc8a99bcbf60bd15d8"}) as unknown as TypedDocumentString<ConfirmPendingEntriesMutation, ConfirmPendingEntriesMutationVariables>;
export const SwitchReviewModeDocument = new TypedDocumentString(`
    mutation SwitchReviewMode($lease: ProjectLease!, $operationId: OperationId!, $mode: ReviewMode!) {
  switchReviewMode(input: {lease: $lease, operationId: $operationId, mode: $mode}) {
    outcome {
      __typename
      ... on Problem {
        message
      }
    }
  }
}
    `, {"hash":"sha256:ac9b5c8b5709531f05feb408c3b3f4f15dc89073443276faf3b58de592a24834"}) as unknown as TypedDocumentString<SwitchReviewModeMutation, SwitchReviewModeMutationVariables>;
export const RequestRetakeDocument = new TypedDocumentString(`
    mutation RequestRetake($lease: ProjectLease!, $operationId: OperationId!, $baseRevision: Revision!, $entry: EntryId!) {
  requestRetake(
    input: {lease: $lease, operationId: $operationId, baseRevision: $baseRevision, entry: $entry}
  ) {
    outcome {
      __typename
      ... on Problem {
        message
      }
    }
  }
}
    `, {"hash":"sha256:6e25109fa5d394df353f23ccbea2d33c53fb608b288330e92574c8d76e0515b0"}) as unknown as TypedDocumentString<RequestRetakeMutation, RequestRetakeMutationVariables>;
export const RevertBoundaryDocument = new TypedDocumentString(`
    mutation RevertBoundary($lease: ProjectLease!, $session: EditingSessionId!, $operationId: OperationId!, $baseRevision: Revision!, $entry: EntryId!, $slot: BoundarySlot!) {
  revertBoundary(
    input: {lease: $lease, session: $session, operationId: $operationId, baseRevision: $baseRevision, entry: $entry, slot: $slot}
  ) {
    outcome {
      __typename
      ... on Problem {
        message
      }
    }
  }
}
    `, {"hash":"sha256:dc413aa8d53317eae16a54035e1bcd82ff968312f1ef762541ef73426561555d"}) as unknown as TypedDocumentString<RevertBoundaryMutation, RevertBoundaryMutationVariables>;
export const ValidateEntriesDocument = new TypedDocumentString(`
    mutation ValidateEntries($lease: ProjectLease!, $operationId: OperationId!) {
  validateEntries(input: {lease: $lease, operationId: $operationId}) {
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
    `, {"hash":"sha256:38304db6af85ff0b644b47622a6f547952826e19fe47ab5fa0cc11594d4a7f01"}) as unknown as TypedDocumentString<ValidateEntriesMutation, ValidateEntriesMutationVariables>;
export const SongPlanDocument = new TypedDocumentString(`
    query SongPlan($lease: ProjectLease!, $song: SongId!) {
  project(lease: $lease) {
    __typename
    ... on Project {
      repertoire {
        song(id: $song) {
          plan {
            rows {
              id
              prompt
              moraCount
            }
            covers
            unreachable
            estimatedSeconds
          }
        }
      }
    }
    ... on Problem {
      message
    }
  }
}
    `, {"hash":"sha256:ad21729a32c7bcac2380fe6c450c00a8ef3a452e17ca6235f658a67584b19455"}) as unknown as TypedDocumentString<SongPlanQuery, SongPlanQueryVariables>;
export const SingSongDocument = new TypedDocumentString(`
    mutation SingSong($lease: ProjectLease!, $song: SongId!) {
  singSong(input: {lease: $lease, song: $song}) {
    outcome {
      __typename
      ... on SongPlaybackStarted {
        playback
        durationMs
        pitchRegionSwitches {
          note
        }
      }
      ... on Problem {
        message
      }
    }
  }
}
    `, {"hash":"sha256:6fb6059cf6841e0136daffd2321d2b2c7f3f74b1d429a0158cc243a7cc352be2"}) as unknown as TypedDocumentString<SingSongMutation, SingSongMutationVariables>;
export const SubbanksDocument = new TypedDocumentString(`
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
    `, {"hash":"sha256:d991c7b5400cfbcf169be562a9c059a092b9443584ee26c612485d49b13d4847"}) as unknown as TypedDocumentString<SubbanksQuery, SubbanksQueryVariables>;
export const InputEnvelopeDocument = new TypedDocumentString(`
    subscription InputEnvelope($input: InputLeaseId!) {
  inputEnvelope(input: $input) {
    __typename
    ... on InputEnvelopeFrame {
      steps {
        low
        high
      }
      clippedRuns
    }
  }
}
    `, {"hash":"sha256:5f4c3429dae1e550b20a616d7977a8749fc20594712520dd486adb8b41b405ab"}) as unknown as TypedDocumentString<InputEnvelopeSubscription, InputEnvelopeSubscriptionVariables>;
export const RecordingInputDocument = new TypedDocumentString(`
    subscription RecordingInput($input: InputLeaseId!) {
  inputEnvelope(input: $input) {
    __typename
  }
}
    `, {"hash":"sha256:722a1b33ff5cce5029948750d72158bcba43f2146f2d86bc57df4900e1d299bf"}) as unknown as TypedDocumentString<RecordingInputSubscription, RecordingInputSubscriptionVariables>;
export const CreateProjectDocument = new TypedDocumentString(`
    mutation CreateProject($operationId: OperationId!, $displayName: String!, $preset: MethodPresetId!, $tones: [Int!]!, $rules: FileInput) {
  createProject(
    input: {operationId: $operationId, displayName: $displayName, preset: $preset, tones: $tones, rules: $rules}
  ) {
    outcome {
      __typename
      ... on ProjectCreated {
        project {
          id
        }
      }
      ... on Problem {
        message
      }
    }
  }
}
    `, {"hash":"sha256:b76ae5485e7cdfc14ae2b9116118b6a0951f34fda29f28e9cce3f87e0bef091d"}) as unknown as TypedDocumentString<CreateProjectMutation, CreateProjectMutationVariables>;
export const RecordScreenDocument = new TypedDocumentString(`
    query RecordScreen($lease: ProjectLease!) {
  project(lease: $lease) {
    __typename
    ... on Project {
      repertoire {
        bank {
          ...RecordSidebar_Song
        }
      }
    }
    ... on Problem {
      message
    }
  }
}
    fragment RecordSidebar_Song on Song {
  id
  title
  singability
  range {
    low {
      name
    }
    high {
      name
    }
  }
  coverage {
    covered
    required
    missingRows
  }
  key {
    rescuingTone {
      name
    }
  }
}`, {"hash":"sha256:bde5cd6fec121d64b23a1d32ba863fecaf99b0c87a7a8f3cce740c49bfcb199f"}) as unknown as TypedDocumentString<RecordScreenQuery, RecordScreenQueryVariables>;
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
export const VoiceScreenDocument = new TypedDocumentString(`
    query VoiceScreen($lease: ProjectLease!) {
  project(lease: $lease) {
    __typename
    ... on Project {
      displayName
      method
      voice {
        required
        ...VoicePortrait_VoiceSummary
      }
      recording {
        subbanks {
          progress {
            rows
          }
        }
      }
      repertoire {
        bank {
          id
          title
          singable
          coverage {
            missingUnits
          }
          ...SongList_Song
          ...SongDetail_Song
          ...SongKey_Song
        }
      }
    }
    ... on Problem {
      message
    }
  }
}
    fragment SongDetail_Song on Song {
  id
  title
}
fragment SongKey_Song on Song {
  id
  title
  key {
    transpose
    recommendedTranspose
    nearRecordedTones
    rescuingTone {
      name
    }
  }
}
fragment SongList_Song on Song {
  id
  title
  singable
  coverage {
    missingUnits
    missingRows
  }
  key {
    nearRecordedTones
  }
}
fragment VoicePortrait_VoiceSummary on VoiceSummary {
  covered
  required
  singableSongs
  songsInBank
  rings {
    covered
    total
  }
  color {
    hue
    chroma
    lightness
  }
}`, {"hash":"sha256:8f42e74085a0061d90aca569e0556f76d9b5c9159d4b3a22589a85a739ef6412"}) as unknown as TypedDocumentString<VoiceScreenQuery, VoiceScreenQueryVariables>;
export const ChooseImageColorDocument = new TypedDocumentString(`
    mutation ChooseImageColor($lease: ProjectLease!, $operationId: OperationId!, $color: ImageColor) {
  chooseImageColor(
    input: {lease: $lease, operationId: $operationId, color: $color}
  ) {
    outcome {
      __typename
      ... on Problem {
        message
      }
    }
  }
}
    `, {"hash":"sha256:9ddddc7853f3aeef9c82140e305ee549a290fbf75b4f39f398dd9c2767485d48"}) as unknown as TypedDocumentString<ChooseImageColorMutation, ChooseImageColorMutationVariables>;
export const VoicebankDocument = new TypedDocumentString(`
    query Voicebank($lease: ProjectLease!) {
  project(lease: $lease) {
    __typename
    ... on Project {
      displayName
      voice {
        color {
          hue
          chroma
          lightness
        }
        imageColor
        songsInBank
        singableSongs
      }
      repertoire {
        bank {
          id
          title
          singability
          range {
            low {
              name
            }
            high {
              name
            }
          }
          coverage {
            missingRows
          }
          key {
            rescuingTone {
              name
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
    `, {"hash":"sha256:88c57b3ec8c3980193d91ea070c04e6fc54c275ad4817825393096c82551a9be"}) as unknown as TypedDocumentString<VoicebankQuery, VoicebankQueryVariables>;
export const AddSubbankDocument = new TypedDocumentString(`
    mutation AddSubbank($lease: ProjectLease!, $operationId: OperationId!, $voiceColor: String, $preset: MethodPresetId!, $tone: Int!) {
  addSubbank(
    input: {lease: $lease, operationId: $operationId, voiceColor: $voiceColor, preset: $preset, tone: $tone}
  ) {
    outcome {
      __typename
      ... on Problem {
        message
      }
    }
  }
}
    `, {"hash":"sha256:23de9326313f3220ae868102ebe8b5b4f1b33b01546d4e5a60b64619bb1eaa44"}) as unknown as TypedDocumentString<AddSubbankMutation, AddSubbankMutationVariables>;
export const ReviseSubbankDocument = new TypedDocumentString(`
    mutation ReviseSubbank($lease: ProjectLease!, $operationId: OperationId!, $baseRevision: Revision!, $subbank: SubbankId!, $voiceColor: String, $clearVoiceColor: Boolean, $preset: MethodPresetId) {
  reviseSubbank(
    input: {lease: $lease, operationId: $operationId, baseRevision: $baseRevision, subbank: $subbank, voiceColor: $voiceColor, clearVoiceColor: $clearVoiceColor, preset: $preset}
  ) {
    receipt {
      revision
    }
    outcome {
      __typename
      ... on Problem {
        message
      }
      ... on RevisionConflict {
        code
        actual
      }
    }
  }
}
    `, {"hash":"sha256:6f7efdd6c6d956509a5b077ce52d1401fdeb6e3c26ba69b10d2ab5f3030ca20e"}) as unknown as TypedDocumentString<ReviseSubbankMutation, ReviseSubbankMutationVariables>;
export const RemoveSubbankDocument = new TypedDocumentString(`
    mutation RemoveSubbank($lease: ProjectLease!, $operationId: OperationId!, $baseRevision: Revision!, $subbank: SubbankId!, $acknowledgedTakes: Int!) {
  removeSubbank(
    input: {lease: $lease, operationId: $operationId, baseRevision: $baseRevision, subbank: $subbank, acknowledgedTakes: $acknowledgedTakes}
  ) {
    outcome {
      __typename
      ... on Problem {
        message
      }
      ... on RevisionConflict {
        code
        actual
      }
    }
  }
}
    `, {"hash":"sha256:fb962d28a6b863d247d06759030a7fe553507c6e6c1fba3a954e35c683c37a48"}) as unknown as TypedDocumentString<RemoveSubbankMutation, RemoveSubbankMutationVariables>;