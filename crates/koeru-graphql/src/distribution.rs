//! 配布（`distribution.graphql`）。 配布に出す値と配布物、書き出しの計画と確定。
//!
//! 断る理由は [`koeru_runtime::distribution`] が返し、ここはそれを union の枝と文に写す。 この領域の
//! union は書き出し以外に `StorageProblem` を持たないので、台帳やファイルの失敗は `errors[]` に出る。

use std::sync::{Arc, OnceLock};

use async_graphql::{
    Context, Enum, InputObject, MaybeUndefined, Object, Result, SimpleObject, Union,
};
use koeru_failure::{Class, Failure as _, Outcome};
use koeru_model::id::DistributionId as Id;
use koeru_runtime::distribution::export::{
    self, Committed, Place, PrepareRequest, Prepared, SettingsFile,
};
use koeru_runtime::distribution::intent::{self, ImageRequest, ReviseRequest, StoredImage};
use koeru_runtime::distribution::{
    self, DistributionDenied, DistributionRefusal, DistributionSummary, PackagedSubbankChange,
    PackagedSubbankSummary, SettingsInput, SettingsRejection, Validation, VersionInput,
};
use koeru_runtime::host::{Based, HostFailure};
use koeru_runtime::{ProjectReadSession, ProjectRuntime, RuntimeError};

use crate::Services;
use crate::intent::{Settled, invalid, settle, stale, storage, unhandled, unread};
use crate::problem::{
    ActionRejected, CapabilityUnavailable, Details, DistributionConflict, ExportBlocked,
    InvalidRequest, MutationReceipt, OperationIdReused, ProjectLeaseExpired, RecoveryRequired,
    ReferenceNotFound, RevisionConflict, Stated, StorageProblem, Unexpected,
};
use crate::scalars::{
    ByteCount, DateTime, DistributionId, ExportPlanId, OperationId, ProjectLease, ReleaseId,
    Revision, RowId, SubbankId, TakeId,
};
use crate::shared::{Base64Bytes, FileInput, RecordingMethod, Tone, int};
use crate::subbank::{Subbank, ToneRange, ToneRangeInput, subbank_id};
use crate::target::RecordingTarget;

/// `InvalidRequest` の code。
const INVALID: &str = "distribution.invalid_input";

const READ_PHASE: &str = "distribution.read";

// ## 読み

/// 配布の面。 版は [`ProjectReadSession`] に固定してある。
#[derive(Debug)]
pub(crate) struct DistributionFacet {
    session: Arc<ProjectReadSession>,
    /// 値と画像は1行に入っている。 欄ごとに読み直さない。
    settings: OnceLock<distribution::Distribution>,
}

impl DistributionFacet {
    pub(crate) fn of(session: Arc<ProjectReadSession>) -> Self {
        Self {
            session,
            settings: OnceLock::new(),
        }
    }

    fn stored(&self) -> std::result::Result<&distribution::Distribution, Unexpected> {
        if let Some(settings) = self.settings.get() {
            return Ok(settings);
        }
        let read = distribution::settings_of(&self.session).map_err(read_failed)?;
        Ok(self.settings.get_or_init(|| read))
    }
}

fn read_failed(e: HostFailure) -> Unexpected {
    unhandled(&e, READ_PHASE)
}

#[Object]
impl DistributionFacet {
    async fn settings(&self) -> Result<DistributionSettings> {
        Ok(DistributionSettings::of(self.stored()?, READ_PHASE)?)
    }

    async fn icon(&self) -> Result<Option<DistributionImage>> {
        Ok(self.stored()?.icon.clone().map(DistributionImage::of))
    }

    async fn portrait(&self) -> Result<Option<DistributionImage>> {
        Ok(self.stored()?.portrait.clone().map(DistributionImage::of))
    }

    async fn readiness(&self, ctx: &Context<'_>) -> Result<ExportReadiness> {
        let read = ctx.data::<Services>()?.exports.readiness(&self.session);
        Ok(ExportReadiness::of(read.map_err(read_failed)?))
    }

    async fn contents(&self, ctx: &Context<'_>) -> Result<Vec<PackageFile>> {
        let read = ctx.data::<Services>()?.exports.contents(&self.session);
        Ok(read
            .map_err(read_failed)?
            .into_iter()
            .map(|f| PackageFile {
                name: f.name,
                bytes: ByteCount(f.bytes),
            })
            .collect())
    }

    async fn distributions(&self) -> Result<Vec<Distribution>> {
        let all = distribution::list_of(&self.session).map_err(read_failed)?;
        Ok(all.iter().map(Distribution::of).collect())
    }

    async fn releases(&self) -> Result<Vec<Release>> {
        let all = distribution::releases_of(&self.session).map_err(read_failed)?;
        Ok(all.iter().rev().map(Release::of).collect())
    }
}

#[derive(Enum, Clone, Copy, Debug, PartialEq, Eq)]
enum ExportProfile {
    Classic,
    OpenUtau,
    Both,
}

impl From<export::Profile> for ExportProfile {
    fn from(p: export::Profile) -> Self {
        match p {
            export::Profile::Classic => Self::Classic,
            export::Profile::OpenUtau => Self::OpenUtau,
            export::Profile::Both => Self::Both,
        }
    }
}

impl From<ExportProfile> for export::Profile {
    fn from(p: ExportProfile) -> Self {
        match p {
            ExportProfile::Classic => Self::Classic,
            ExportProfile::OpenUtau => Self::OpenUtau,
            ExportProfile::Both => Self::Both,
        }
    }
}

#[derive(SimpleObject, Debug)]
struct DistributionSettings {
    #[graphql(
        deprecation = "配布物ごとに持つ（`REQ-J4D5M9`）。 `Distribution.archiveName` を読む。"
    )]
    distribution_name: String,
    profile: ExportProfile,
    author: Option<String>,
    voice: Option<String>,
    sample: Option<String>,
    web: Option<String>,
    #[graphql(
        deprecation = "配布物ごとに数える（`REQ-X1F7AX`）。 `Distribution.draftVersion` を読む。"
    )]
    version: Option<String>,
    portrait_opacity: f64,
    portrait_height: i32,
    tone_range_note: Option<String>,
    terms: Option<String>,
    credit_example: Option<String>,
    contact: Option<String>,
    disclaimer: Option<String>,
    character_note: Option<String>,
}

impl DistributionSettings {
    fn of(
        d: &distribution::Distribution,
        phase: &'static str,
    ) -> std::result::Result<Self, Unexpected> {
        let profile = distribution::profile_of(d)
            .map_err(|e| Unexpected::of(&e, Outcome::NotCommitted, phase))?;
        Ok(Self {
            distribution_name: d.distribution_name.clone(),
            profile: profile.into(),
            author: d.author.clone(),
            voice: d.voice.clone(),
            sample: d.sample.clone(),
            web: d.web.clone(),
            version: d.version.clone(),
            portrait_opacity: d.portrait_opacity,
            portrait_height: d.portrait_height,
            tone_range_note: d.tone_range_note.clone(),
            terms: d.terms.clone(),
            credit_example: d.credit_example.clone(),
            contact: d.contact.clone(),
            disclaimer: d.disclaimer.clone(),
            character_note: d.character_note.clone(),
        })
    }
}

/// 画像1つ。 base64 へ直すのは `content` を選んだときだけ。
#[derive(Debug)]
struct DistributionImage(StoredImage);

impl DistributionImage {
    fn of(bytes: Vec<u8>) -> Self {
        Self(StoredImage::of(bytes))
    }
}

#[Object]
impl DistributionImage {
    async fn byte_length(&self) -> ByteCount {
        ByteCount(u64::try_from(self.0.bytes.len()).unwrap_or(u64::MAX))
    }

    async fn media_type(&self) -> &str {
        self.0.media_type
    }

    async fn content(&self) -> Base64Bytes {
        Base64Bytes(self.0.bytes.to_vec())
    }
}

/// いま書き出せるか。
#[derive(SimpleObject, Debug, Clone)]
pub(crate) struct ExportReadiness {
    may_export: bool,
    available_profiles: Vec<ExportProfile>,
    file_count: i32,
    alias_count: i32,
    exportable_methods: Vec<RecordingMethod>,
    missing_targets: Vec<RecordingTarget>,
    required_table_known: bool,
    settings_reviewed: bool,
    findings: Vec<PackageFinding>,
    unencodable: Vec<UnencodableText>,
    downgrades: Vec<DowngradeOption>,
    materials: MaterialCheck,
}

impl ExportReadiness {
    fn of(r: export::ExportReadiness) -> Self {
        Self {
            may_export: r.may_export,
            available_profiles: r.available_profiles.into_iter().map(Into::into).collect(),
            file_count: int(r.file_count),
            alias_count: int(r.alias_count),
            exportable_methods: r.exportable_methods.into_iter().map(Into::into).collect(),
            missing_targets: r
                .missing_targets
                .iter()
                .map(|t| RecordingTarget::of(t.key, &t.alias))
                .collect(),
            required_table_known: r.required_table_known,
            settings_reviewed: r.settings_reviewed,
            findings: r
                .findings
                .into_iter()
                .map(|f| PackageFinding {
                    code: f.code.to_owned(),
                    file: f.file,
                    alias: f.alias,
                    row: f.row.map(|row| RowId(row.to_string())),
                    detail: f.detail,
                })
                .collect(),
            unencodable: r
                .unencodable
                .into_iter()
                .map(|u| UnencodableText {
                    place: u.place.into(),
                    label: u.label,
                    chars: u.chars.iter().map(char::to_string).collect(),
                    suggestion: u.suggestion,
                    row: u.row.map(|row| RowId(row.to_string())),
                })
                .collect(),
            downgrades: r
                .downgrades
                .into_iter()
                .map(|d| DowngradeOption {
                    method: d.method.into(),
                    duplicated_bytes: ByteCount(d.duplicated_bytes),
                })
                .collect(),
            materials: MaterialCheck {
                non_nfc_names: r.non_nfc_names,
                clipped_takes: r
                    .clipped_takes
                    .into_iter()
                    .map(|t| ClippedTake {
                        row: RowId(t.row.to_string()),
                        take: TakeId(t.take.to_string()),
                        clipped_runs: int(t.runs),
                    })
                    .collect(),
            },
        }
    }
}

#[derive(SimpleObject, Debug, Clone)]
struct PackageFinding {
    code: String,
    file: String,
    alias: Option<String>,
    row: Option<RowId>,
    detail: Option<String>,
}

#[derive(SimpleObject, Debug, Clone)]
struct UnencodableText {
    place: UnencodablePlace,
    label: Option<String>,
    chars: Vec<String>,
    suggestion: Option<String>,
    row: Option<RowId>,
}

#[derive(Enum, Clone, Copy, Debug, PartialEq, Eq)]
enum UnencodablePlace {
    VoiceName,
    CharacterField,
    ReadmeSection,
    Alias,
    RulesFile,
}

impl From<Place> for UnencodablePlace {
    fn from(p: Place) -> Self {
        match p {
            Place::VoiceName => Self::VoiceName,
            Place::CharacterField => Self::CharacterField,
            Place::ReadmeSection => Self::ReadmeSection,
            Place::Alias => Self::Alias,
            Place::RulesFile => Self::RulesFile,
        }
    }
}

#[derive(SimpleObject, Debug, Clone)]
struct DowngradeOption {
    method: RecordingMethod,
    duplicated_bytes: ByteCount,
}

#[derive(SimpleObject, Debug, Clone)]
struct MaterialCheck {
    non_nfc_names: Vec<String>,
    clipped_takes: Vec<ClippedTake>,
}

#[derive(SimpleObject, Debug, Clone)]
struct ClippedTake {
    row: RowId,
    take: TakeId,
    clipped_runs: i32,
}

#[derive(SimpleObject, Debug)]
struct PackageFile {
    name: String,
    bytes: ByteCount,
}

#[derive(SimpleObject, Debug)]
struct Distribution {
    id: DistributionId,
    name: String,
    archive_name: String,
    subbanks: Vec<PackagedSubbank>,
    uncovered: Vec<UncoveredRange>,
    terms: Option<String>,
    draft_version: Option<String>,
    releases: Vec<Release>,
    rows_changed_since_release: Option<i32>,
}

impl Distribution {
    fn of(d: &DistributionSummary) -> Self {
        Self {
            id: DistributionId(d.id.to_string()),
            name: d.name.clone(),
            archive_name: d.archive_name.clone(),
            subbanks: d.subbanks.iter().map(PackagedSubbank::of).collect(),
            uncovered: d
                .uncovered
                .iter()
                .map(|(color, range)| UncoveredRange {
                    voice_color: color.as_ref().map(|c| c.as_str().to_owned()),
                    low: Tone::of(range.low),
                    high: Tone::of(range.high),
                })
                .collect(),
            terms: d.terms.clone(),
            draft_version: d.draft_version.clone(),
            releases: d.releases.iter().rev().map(Release::of).collect(),
            rows_changed_since_release: d.rows_changed_since_release.map(int),
        }
    }
}

#[derive(SimpleObject, Debug)]
struct PackagedSubbank {
    subbank: Subbank,
    tone_range: ToneRange,
}

impl PackagedSubbank {
    fn of(m: &PackagedSubbankSummary) -> Self {
        Self {
            subbank: Subbank::of(&m.subbank),
            tone_range: ToneRange {
                low: Tone::of(m.range.low),
                high: Tone::of(m.range.high),
                edited: m.range_edited,
            },
        }
    }
}

#[derive(SimpleObject, Debug)]
struct UncoveredRange {
    voice_color: Option<String>,
    low: Tone,
    high: Tone,
}

#[derive(SimpleObject, Debug)]
struct Release {
    id: ReleaseId,
    distribution: DistributionId,
    version: String,
    method: RecordingMethod,
    alias_count: i32,
    validation: ReleaseValidation,
    archive_name: String,
    released_at: DateTime,
}

impl Release {
    fn of(r: &distribution::Release) -> Self {
        Self {
            id: ReleaseId(r.seq.to_string()),
            distribution: DistributionId(r.distribution.to_string()),
            version: r.version.clone(),
            method: r.method.into(),
            alias_count: r.alias_count,
            validation: match r.validation {
                Validation::Passed => ReleaseValidation::Passed,
                Validation::PassedWithWarnings => ReleaseValidation::PassedWithWarnings,
                Validation::NotRun => ReleaseValidation::NotRun,
            },
            archive_name: r.archive_name.clone(),
            released_at: DateTime(r.released_at.clone()),
        }
    }
}

#[derive(Enum, Clone, Copy, Debug, PartialEq, Eq)]
enum ReleaseValidation {
    Passed,
    PassedWithWarnings,
    NotRun,
}

#[derive(SimpleObject, Debug)]
struct ExportPlan {
    id: ExportPlanId,
    based_on: Revision,
    distribution: DistributionId,
    version: String,
    method: RecordingMethod,
    profile: ExportProfile,
    file_count: i32,
    alias_count: i32,
    total_bytes: ByteCount,
    normalized_names: i32,
}

impl ExportPlan {
    fn of(p: export::ExportPlan) -> Self {
        Self {
            id: ExportPlanId(p.id),
            based_on: Revision(p.based_on.to_string()),
            distribution: DistributionId(p.distribution.to_string()),
            version: p.version,
            method: p.method.into(),
            profile: p.profile.into(),
            file_count: int(p.file_count),
            alias_count: int(p.alias_count),
            total_bytes: ByteCount(p.total_bytes),
            normalized_names: int(p.normalized_names),
        }
    }
}

#[derive(Enum, Clone, Copy, Debug, PartialEq, Eq)]
enum TextEncoding {
    #[graphql(name = "CP932")]
    Cp932,
    #[graphql(name = "UTF8")]
    Utf8,
}

impl From<TextEncoding> for export::TextEncoding {
    fn from(e: TextEncoding) -> Self {
        match e {
            TextEncoding::Cp932 => Self::Cp932,
            TextEncoding::Utf8 => Self::Utf8,
        }
    }
}

// ## 断りの形

/// 指した配布物の識別子を読む。 読めない識別子は、この版に無いものとして扱う。
fn distribution_id(s: &str) -> Option<Id> {
    s.parse().ok().map(Id::new)
}

fn unknown_distribution() -> DistributionDenied {
    DistributionRefusal::UnknownDistribution.into()
}

fn not_found(phase: &'static str) -> std::result::Result<ReferenceNotFound, Unexpected> {
    Ok(ReferenceNotFound::new(Details::stated(
        "distribution.unknown",
        Class::Conflict,
        "その配布物はもう無い",
        phase,
    )?))
}

fn unknown_subbank(phase: &'static str) -> std::result::Result<InvalidRequest, Unexpected> {
    invalid(INVALID, "subbanks", "distribution.unknown_subbank", phase)
}

/// その操作の union に無い断りが来た。 実装の欠陥で、結果ではない（`DEC-F4THVT`）。
fn unexpected(phase: &'static str) -> Unexpected {
    Unexpected::of(
        &Stated {
            code: "distribution.unexpected_refusal",
            class: Class::Internal,
            message: "配布物の操作が想定していない理由で断られた",
        },
        Outcome::NotCommitted,
        phase,
    )
}

fn stale_revision(
    expected: String,
    actual: String,
    phase: &'static str,
) -> std::result::Result<RevisionConflict, Unexpected> {
    stale(
        "project.revision_conflict",
        "読んだあとに中身が変わった。読み直してほしい",
        expected,
        actual,
        phase,
    )
}

/// 意図を当てる project。 貸与は当てる側（書き手を取るとき）がもう一度確かめる。
fn opened(services: &Services) -> std::result::Result<Arc<ProjectRuntime>, HostFailure> {
    Ok(services
        .projects
        .current()
        .ok_or(RuntimeError::LeaseExpired)?)
}

// ## 配布に出す値

#[derive(InputObject, Debug)]
struct SaveDistributionSettingsInput {
    lease: ProjectLease,
    operation_id: OperationId,
    settings: DistributionSettingsInput,
}

#[derive(InputObject, Debug)]
struct DistributionSettingsInput {
    distribution_name: String,
    profile: ExportProfile,
    author: Option<String>,
    voice: Option<String>,
    sample: Option<String>,
    web: Option<String>,
    /// 省けば今の下書きのまま、`null` なら消す。 新しい画面はここで番号を書かないので、
    /// 省いたことを「消す」と読むと、設定を保存するたびに下書きが消える。
    #[graphql(
        deprecation = "配布物ごとに数える（`REQ-X1F7AX`）。 `reviseDistribution` の `draftVersion` で書く。"
    )]
    version: MaybeUndefined<String>,
    portrait_opacity: f64,
    tone_range_note: Option<String>,
    terms: Option<String>,
    credit_example: Option<String>,
    contact: Option<String>,
    disclaimer: Option<String>,
    character_note: Option<String>,
}

impl From<DistributionSettingsInput> for SettingsInput {
    fn from(i: DistributionSettingsInput) -> Self {
        Self {
            distribution_name: i.distribution_name,
            profile: export::Profile::from(i.profile).as_str().to_owned(),
            author: i.author,
            voice: i.voice,
            sample: i.sample,
            web: i.web,
            version: match i.version {
                MaybeUndefined::Undefined => VersionInput::Keep,
                MaybeUndefined::Null => VersionInput::Set(None),
                MaybeUndefined::Value(v) => VersionInput::Set(Some(v)),
            },
            portrait_opacity: Some(i.portrait_opacity),
            tone_range_note: i.tone_range_note,
            terms: i.terms,
            credit_example: i.credit_example,
            contact: i.contact,
            disclaimer: i.disclaimer,
            character_note: i.character_note,
        }
    }
}

#[derive(SimpleObject, Debug)]
struct SaveDistributionSettingsPayload {
    receipt: MutationReceipt,
    outcome: SaveDistributionSettingsOutcome,
}

#[derive(SimpleObject, Debug)]
struct DistributionSettingsSaved {
    settings: DistributionSettings,
}

#[derive(Union, Debug)]
enum SaveDistributionSettingsOutcome {
    DistributionSettingsSaved(DistributionSettingsSaved),
    InvalidRequest(InvalidRequest),
    ProjectLeaseExpired(ProjectLeaseExpired),
    OperationIdReused(OperationIdReused),
}

/// 保存を断った理由を、直す欄へ写す。
fn unsaved(
    r: SettingsRejection,
    phase: &'static str,
) -> std::result::Result<InvalidRequest, Unexpected> {
    let field = match r {
        SettingsRejection::BadName(_) | SettingsRejection::ArchiveNameTaken => {
            "settings.distributionName"
        }
        SettingsRejection::VersionTaken => "settings.version",
        SettingsRejection::UnknownProfile | SettingsRejection::Unexpected => {
            return Err(Unexpected::of(&r, Outcome::NotCommitted, phase));
        }
    };
    invalid(INVALID, field, r.code(), phase)
}

// ## 画像

#[derive(Enum, Clone, Copy, Debug, PartialEq, Eq)]
enum ImageRole {
    Icon,
    Portrait,
}

impl From<ImageRole> for distribution::ImageRole {
    fn from(r: ImageRole) -> Self {
        match r {
            ImageRole::Icon => Self::Icon,
            ImageRole::Portrait => Self::Portrait,
        }
    }
}

#[derive(InputObject, Debug)]
struct ReplaceDistributionImageInput {
    lease: ProjectLease,
    operation_id: OperationId,
    role: ImageRole,
    file: FileInput,
}

#[derive(SimpleObject, Debug)]
struct ReplaceDistributionImagePayload {
    receipt: MutationReceipt,
    outcome: ReplaceDistributionImageOutcome,
}

#[derive(SimpleObject, Debug)]
struct DistributionImageReplaced {
    role: ImageRole,
    image: DistributionImage,
}

#[derive(Union, Debug)]
enum ReplaceDistributionImageOutcome {
    DistributionImageReplaced(DistributionImageReplaced),
    InvalidRequest(InvalidRequest),
    ProjectLeaseExpired(ProjectLeaseExpired),
    OperationIdReused(OperationIdReused),
}

#[derive(InputObject, Debug)]
struct RemoveDistributionImageInput {
    lease: ProjectLease,
    operation_id: OperationId,
    role: ImageRole,
}

#[derive(SimpleObject, Debug)]
struct RemoveDistributionImagePayload {
    receipt: MutationReceipt,
    outcome: RemoveDistributionImageOutcome,
}

#[derive(SimpleObject, Debug)]
struct DistributionImageRemoved {
    role: ImageRole,
}

#[derive(Union, Debug)]
enum RemoveDistributionImageOutcome {
    DistributionImageRemoved(DistributionImageRemoved),
    ProjectLeaseExpired(ProjectLeaseExpired),
    OperationIdReused(OperationIdReused),
}

// ## 配布物

#[derive(InputObject, Debug)]
struct DuplicateDistributionInput {
    lease: ProjectLease,
    operation_id: OperationId,
    source: DistributionId,
}

#[derive(SimpleObject, Debug)]
struct DuplicateDistributionPayload {
    receipt: MutationReceipt,
    outcome: DuplicateDistributionOutcome,
}

#[derive(SimpleObject, Debug)]
struct DistributionAdded {
    distribution: Distribution,
}

#[derive(Union, Debug)]
enum DuplicateDistributionOutcome {
    DistributionAdded(DistributionAdded),
    ReferenceNotFound(ReferenceNotFound),
    ProjectLeaseExpired(ProjectLeaseExpired),
    OperationIdReused(OperationIdReused),
}

#[derive(InputObject, Debug)]
struct ReviseDistributionInput {
    lease: ProjectLease,
    operation_id: OperationId,
    base_revision: Revision,
    distribution: DistributionId,
    name: Option<String>,
    archive_name: Option<String>,
    subbanks: Option<Vec<PackagedSubbankInput>>,
    terms: Option<String>,
    clear_terms: Option<bool>,
    draft_version: Option<String>,
    clear_draft_version: Option<bool>,
}

#[derive(InputObject, Debug)]
struct PackagedSubbankInput {
    subbank: SubbankId,
    tone_range: Option<ToneRangeInput>,
}

/// 意図へ直す。 読めない識別子は、この版に無いものとして断る。
fn revision_of(
    i: ReviseDistributionInput,
) -> std::result::Result<ReviseRequest, DistributionDenied> {
    let distribution = distribution_id(&i.distribution.0).ok_or_else(unknown_distribution)?;
    let subbanks = i
        .subbanks
        .map(|all| {
            all.iter()
                .map(|m| {
                    Ok(PackagedSubbankChange {
                        subbank: subbank_id(&m.subbank.0)
                            .ok_or(DistributionRefusal::UnknownSubbank)?,
                        range: m.tone_range.map(|r| (r.low, r.high)),
                    })
                })
                .collect::<std::result::Result<Vec<_>, DistributionDenied>>()
        })
        .transpose()?;
    Ok(ReviseRequest {
        base_revision: i.base_revision.0,
        distribution,
        name: i.name,
        archive_name: i.archive_name,
        subbanks,
        terms: i.terms,
        clear_terms: i.clear_terms.unwrap_or(false),
        draft_version: i.draft_version,
        clear_draft_version: i.clear_draft_version.unwrap_or(false),
    })
}

#[derive(SimpleObject, Debug)]
struct ReviseDistributionPayload {
    receipt: MutationReceipt,
    outcome: ReviseDistributionOutcome,
}

#[derive(SimpleObject, Debug)]
struct DistributionRevised {
    distribution: Distribution,
}

#[derive(Union, Debug)]
enum ReviseDistributionOutcome {
    DistributionRevised(DistributionRevised),
    DistributionConflict(DistributionConflict),
    ActionRejected(ActionRejected),
    InvalidRequest(InvalidRequest),
    ReferenceNotFound(ReferenceNotFound),
    RevisionConflict(RevisionConflict),
    ProjectLeaseExpired(ProjectLeaseExpired),
    OperationIdReused(OperationIdReused),
}

fn unrevised(
    denied: DistributionDenied,
    phase: &'static str,
) -> std::result::Result<ReviseDistributionOutcome, Unexpected> {
    Ok(match denied {
        DistributionDenied::Invalid(v) => {
            ReviseDistributionOutcome::InvalidRequest(invalid(INVALID, v.field, v.code, phase)?)
        }
        DistributionDenied::Refused(DistributionRefusal::UnknownDistribution) => {
            ReviseDistributionOutcome::ReferenceNotFound(not_found(phase)?)
        }
        DistributionDenied::Refused(DistributionRefusal::UnknownSubbank) => {
            ReviseDistributionOutcome::InvalidRequest(unknown_subbank(phase)?)
        }
        DistributionDenied::Refused(DistributionRefusal::Conflict { existing }) => {
            ReviseDistributionOutcome::DistributionConflict(DistributionConflict::new(
                Details::stated(
                    "distribution.archive_name_taken",
                    Class::Conflict,
                    "そのフォルダ名は別の配布物が使っている",
                    phase,
                )?,
                DistributionId(existing.to_string()),
            ))
        }
        DistributionDenied::Refused(DistributionRefusal::VersionTaken) => {
            ReviseDistributionOutcome::ActionRejected(ActionRejected::new(Details::stated(
                "distribution.version_taken",
                Class::Rejected,
                "その番号は、この配布物でもう書き出している",
                phase,
            )?))
        }
        DistributionDenied::Refused(DistributionRefusal::LastOne) => {
            return Err(unexpected(phase));
        }
    })
}

#[derive(InputObject, Debug)]
struct RemoveDistributionInput {
    lease: ProjectLease,
    operation_id: OperationId,
    distribution: DistributionId,
}

#[derive(SimpleObject, Debug)]
struct RemoveDistributionPayload {
    receipt: MutationReceipt,
    outcome: RemoveDistributionOutcome,
}

#[derive(SimpleObject, Debug)]
struct DistributionRemoved {
    distribution: DistributionId,
}

#[derive(Union, Debug)]
enum RemoveDistributionOutcome {
    DistributionRemoved(DistributionRemoved),
    ActionRejected(ActionRejected),
    ReferenceNotFound(ReferenceNotFound),
    ProjectLeaseExpired(ProjectLeaseExpired),
    OperationIdReused(OperationIdReused),
}

// ## 書き出し

#[derive(InputObject, Debug)]
struct PrepareExportInput {
    lease: ProjectLease,
    distribution: Option<DistributionId>,
    version: Option<String>,
    method: Option<RecordingMethod>,
    profile: Option<ExportProfile>,
}

#[derive(SimpleObject, Debug)]
struct PrepareExportPayload {
    outcome: PrepareExportOutcome,
}

#[derive(SimpleObject, Debug)]
struct ExportPrepared {
    plan: ExportPlan,
}

#[derive(Union, Debug)]
enum PrepareExportOutcome {
    ExportPrepared(ExportPrepared),
    ExportBlocked(ExportBlocked),
    InvalidRequest(InvalidRequest),
    CapabilityUnavailable(CapabilityUnavailable),
    ProjectLeaseExpired(ProjectLeaseExpired),
}

#[derive(InputObject, Debug)]
struct CommitExportInput {
    lease: ProjectLease,
    operation_id: OperationId,
    plan: ExportPlanId,
}

#[derive(SimpleObject, Debug)]
struct CommitExportPayload {
    receipt: MutationReceipt,
    outcome: CommitExportOutcome,
}

#[derive(SimpleObject, Debug)]
struct ReleasePublished {
    release: Release,
}

#[derive(Union, Debug)]
enum CommitExportOutcome {
    ReleasePublished(ReleasePublished),
    RevisionConflict(RevisionConflict),
    ReferenceNotFound(ReferenceNotFound),
    StorageProblem(StorageProblem),
    RecoveryRequired(RecoveryRequired),
    ProjectLeaseExpired(ProjectLeaseExpired),
    OperationIdReused(OperationIdReused),
}

/// 確定できなかった失敗を分ける。
///
/// 書けたかどうか分からないものと、素材が台帳と食い違うものは、送り直しても直らない。
fn uncommitted(
    e: &HostFailure,
    phase: &'static str,
) -> std::result::Result<CommitExportOutcome, Unexpected> {
    if e.class == Class::Corrupt || e.outcome == Outcome::Unknown {
        return Ok(CommitExportOutcome::RecoveryRequired(
            RecoveryRequired::new(Details::expected(e, e.outcome, phase)?),
        ));
    }
    Ok(CommitExportOutcome::StorageProblem(storage(e, phase)?))
}

#[derive(InputObject, Debug)]
struct ExportSettingsFileInput {
    lease: ProjectLease,
    operation_id: OperationId,
    encoding: TextEncoding,
}

#[derive(SimpleObject, Debug)]
struct ExportSettingsFilePayload {
    receipt: MutationReceipt,
    outcome: ExportSettingsFileOutcome,
}

#[derive(SimpleObject, Debug)]
struct SettingsFileExported {
    file_name: String,
    entry_count: i32,
}

#[derive(Union, Debug)]
enum ExportSettingsFileOutcome {
    SettingsFileExported(SettingsFileExported),
    ActionRejected(ActionRejected),
    StorageProblem(StorageProblem),
    ProjectLeaseExpired(ProjectLeaseExpired),
    OperationIdReused(OperationIdReused),
}

#[derive(Debug, Default)]
pub(crate) struct DistributionMutation;

#[Object]
impl DistributionMutation {
    async fn save_distribution_settings(
        &self,
        ctx: &Context<'_>,
        input: SaveDistributionSettingsInput,
    ) -> Result<SaveDistributionSettingsPayload> {
        const PHASE: &str = "distribution.save_settings";
        let services = ctx.data::<Services>()?;
        let settled = settle(
            services,
            &input.lease.0,
            input.operation_id,
            PHASE,
            SettingsInput::from(input.settings),
            |lease, r| intent::save(&*opened(services)?, &lease, r),
        )?;
        let (receipt, outcome) = match settled {
            Settled::Answered(Ok(saved), receipt) => {
                let settings = DistributionSettings::of(&saved, PHASE)?;
                (
                    receipt,
                    SaveDistributionSettingsOutcome::DistributionSettingsSaved(
                        DistributionSettingsSaved { settings },
                    ),
                )
            }
            Settled::Answered(Err(r), receipt) => (
                receipt,
                SaveDistributionSettingsOutcome::InvalidRequest(unsaved(r, PHASE)?),
            ),
            Settled::Reused(p, receipt) => (
                receipt,
                SaveDistributionSettingsOutcome::OperationIdReused(p),
            ),
            Settled::Expired(p, receipt) => (
                receipt,
                SaveDistributionSettingsOutcome::ProjectLeaseExpired(p),
            ),
            Settled::Failed(e, _) => return Err(unhandled(&e, PHASE).into()),
        };
        Ok(SaveDistributionSettingsPayload { receipt, outcome })
    }

    async fn replace_distribution_image(
        &self,
        ctx: &Context<'_>,
        input: ReplaceDistributionImageInput,
    ) -> Result<ReplaceDistributionImagePayload> {
        const PHASE: &str = "distribution.replace_image";
        let services = ctx.data::<Services>()?;
        let bytes = input.file.content.0;
        let role = input.role.into();
        let settled = settle(
            services,
            &input.lease.0,
            input.operation_id,
            PHASE,
            ImageRequest::of(role, &bytes),
            |lease, _| intent::replace_image(&*opened(services)?, &lease, role, bytes),
        )?;
        let (receipt, outcome) = match settled {
            Settled::Answered(Ok(image), receipt) => (
                receipt,
                ReplaceDistributionImageOutcome::DistributionImageReplaced(
                    DistributionImageReplaced {
                        role: input.role,
                        image: DistributionImage(image),
                    },
                ),
            ),
            Settled::Answered(Err(v), receipt) => (
                receipt,
                ReplaceDistributionImageOutcome::InvalidRequest(invalid(
                    INVALID, v.field, v.code, PHASE,
                )?),
            ),
            Settled::Reused(p, receipt) => (
                receipt,
                ReplaceDistributionImageOutcome::OperationIdReused(p),
            ),
            Settled::Expired(p, receipt) => (
                receipt,
                ReplaceDistributionImageOutcome::ProjectLeaseExpired(p),
            ),
            Settled::Failed(e, _) => return Err(unhandled(&e, PHASE).into()),
        };
        Ok(ReplaceDistributionImagePayload { receipt, outcome })
    }

    async fn remove_distribution_image(
        &self,
        ctx: &Context<'_>,
        input: RemoveDistributionImageInput,
    ) -> Result<RemoveDistributionImagePayload> {
        const PHASE: &str = "distribution.remove_image";
        let services = ctx.data::<Services>()?;
        let settled = settle(
            services,
            &input.lease.0,
            input.operation_id,
            PHASE,
            distribution::ImageRole::from(input.role),
            |lease, role| intent::remove_image(&*opened(services)?, &lease, *role),
        )?;
        let (receipt, outcome) = match settled {
            Settled::Answered((), receipt) => (
                receipt,
                RemoveDistributionImageOutcome::DistributionImageRemoved(
                    DistributionImageRemoved { role: input.role },
                ),
            ),
            Settled::Reused(p, receipt) => (
                receipt,
                RemoveDistributionImageOutcome::OperationIdReused(p),
            ),
            Settled::Expired(p, receipt) => (
                receipt,
                RemoveDistributionImageOutcome::ProjectLeaseExpired(p),
            ),
            Settled::Failed(e, _) => return Err(unhandled(&e, PHASE).into()),
        };
        Ok(RemoveDistributionImagePayload { receipt, outcome })
    }

    async fn duplicate_distribution(
        &self,
        ctx: &Context<'_>,
        input: DuplicateDistributionInput,
    ) -> Result<DuplicateDistributionPayload> {
        const PHASE: &str = "distribution.duplicate";
        let services = ctx.data::<Services>()?;
        let settled = settle(
            services,
            &input.lease.0,
            input.operation_id,
            PHASE,
            distribution_id(&input.source.0),
            |lease, source| match source {
                Some(source) => intent::duplicate(&*opened(services)?, &lease, *source),
                None => Ok(unread(services, lease, Err(unknown_distribution()))),
            },
        )?;
        let (receipt, outcome) = match settled {
            Settled::Answered(Ok(d), receipt) => (
                receipt,
                DuplicateDistributionOutcome::DistributionAdded(DistributionAdded {
                    distribution: Distribution::of(&d),
                }),
            ),
            Settled::Answered(
                Err(DistributionDenied::Refused(DistributionRefusal::UnknownDistribution)),
                receipt,
            ) => (
                receipt,
                DuplicateDistributionOutcome::ReferenceNotFound(not_found(PHASE)?),
            ),
            Settled::Answered(Err(_), _) => return Err(unexpected(PHASE).into()),
            Settled::Reused(p, receipt) => {
                (receipt, DuplicateDistributionOutcome::OperationIdReused(p))
            }
            Settled::Expired(p, receipt) => (
                receipt,
                DuplicateDistributionOutcome::ProjectLeaseExpired(p),
            ),
            Settled::Failed(e, _) => return Err(unhandled(&e, PHASE).into()),
        };
        Ok(DuplicateDistributionPayload { receipt, outcome })
    }

    async fn revise_distribution(
        &self,
        ctx: &Context<'_>,
        mut input: ReviseDistributionInput,
    ) -> Result<ReviseDistributionPayload> {
        const PHASE: &str = "distribution.revise";
        let services = ctx.data::<Services>()?;
        let lease = std::mem::replace(&mut input.lease, ProjectLease(String::new()));
        let operation_id = input.operation_id.clone();
        let settled = settle(
            services,
            &lease.0,
            operation_id,
            PHASE,
            revision_of(input),
            |lease, r| match r {
                Ok(r) => intent::revise(&*opened(services)?, &lease, r),
                Err(denied) => Ok(unread(services, lease, Based::Ran(Err(denied.clone())))),
            },
        )?;
        let (receipt, outcome) = match settled {
            Settled::Answered(answer, receipt) => {
                let outcome = match answer {
                    Based::Stale { expected, actual } => {
                        ReviseDistributionOutcome::RevisionConflict(stale_revision(
                            expected,
                            actual.to_string(),
                            PHASE,
                        )?)
                    }
                    Based::Ran(Ok(d)) => {
                        ReviseDistributionOutcome::DistributionRevised(DistributionRevised {
                            distribution: Distribution::of(&d),
                        })
                    }
                    Based::Ran(Err(denied)) => unrevised(denied, PHASE)?,
                };
                (receipt, outcome)
            }
            Settled::Reused(p, receipt) => {
                (receipt, ReviseDistributionOutcome::OperationIdReused(p))
            }
            Settled::Expired(p, receipt) => {
                (receipt, ReviseDistributionOutcome::ProjectLeaseExpired(p))
            }
            Settled::Failed(e, _) => return Err(unhandled(&e, PHASE).into()),
        };
        Ok(ReviseDistributionPayload { receipt, outcome })
    }

    async fn remove_distribution(
        &self,
        ctx: &Context<'_>,
        input: RemoveDistributionInput,
    ) -> Result<RemoveDistributionPayload> {
        const PHASE: &str = "distribution.remove";
        let services = ctx.data::<Services>()?;
        let settled = settle(
            services,
            &input.lease.0,
            input.operation_id,
            PHASE,
            distribution_id(&input.distribution.0),
            |lease, id| match id {
                Some(id) => intent::remove(&*opened(services)?, &lease, *id),
                None => Ok(unread(services, lease, Err(unknown_distribution()))),
            },
        )?;
        let (receipt, outcome) = match settled {
            Settled::Answered(Ok(()), receipt) => (
                receipt,
                RemoveDistributionOutcome::DistributionRemoved(DistributionRemoved {
                    distribution: input.distribution,
                }),
            ),
            Settled::Answered(Err(DistributionDenied::Refused(r)), receipt) => {
                let outcome = match r {
                    DistributionRefusal::UnknownDistribution => {
                        RemoveDistributionOutcome::ReferenceNotFound(not_found(PHASE)?)
                    }
                    DistributionRefusal::LastOne => RemoveDistributionOutcome::ActionRejected(
                        ActionRejected::new(Details::stated(
                            "distribution.last_one",
                            Class::Rejected,
                            "最後の1つの配布物は消せない",
                            PHASE,
                        )?),
                    ),
                    _ => return Err(unexpected(PHASE).into()),
                };
                (receipt, outcome)
            }
            Settled::Answered(Err(DistributionDenied::Invalid(_)), _) => {
                return Err(unexpected(PHASE).into());
            }
            Settled::Reused(p, receipt) => {
                (receipt, RemoveDistributionOutcome::OperationIdReused(p))
            }
            Settled::Expired(p, receipt) => {
                (receipt, RemoveDistributionOutcome::ProjectLeaseExpired(p))
            }
            Settled::Failed(e, _) => return Err(unhandled(&e, PHASE).into()),
        };
        Ok(RemoveDistributionPayload { receipt, outcome })
    }

    async fn prepare_export(
        &self,
        ctx: &Context<'_>,
        input: PrepareExportInput,
    ) -> Result<PrepareExportPayload> {
        const PHASE: &str = "distribution.prepare_export";
        let services = ctx.data::<Services>()?;
        let session = match services
            .project(&input.lease.0)
            .and_then(|(runtime, lease)| runtime.read(&lease))
        {
            Ok(session) => session,
            Err(e @ RuntimeError::LeaseExpired) => {
                let details = Details::expected(&e, Outcome::NotCommitted, PHASE)?;
                return Ok(PrepareExportPayload {
                    outcome: PrepareExportOutcome::ProjectLeaseExpired(ProjectLeaseExpired::new(
                        details,
                    )),
                });
            }
            Err(e) => return Err(Unexpected::of(&e, Outcome::NotStarted, PHASE).into()),
        };
        let distribution = match input.distribution.map(|id| distribution_id(&id.0)) {
            None => None,
            Some(Some(id)) => Some(id),
            Some(None) => {
                return Ok(PrepareExportPayload {
                    outcome: PrepareExportOutcome::InvalidRequest(invalid(
                        INVALID,
                        "distribution",
                        "distribution.unknown",
                        PHASE,
                    )?),
                });
            }
        };
        let request = PrepareRequest {
            distribution,
            version: input.version,
            method: input.method.map(Into::into),
            profile: input.profile.map(Into::into),
        };
        let prepared = services
            .exports
            .prepare(&session, &request)
            .map_err(|e| unhandled(&e, PHASE))?;
        let outcome = match prepared {
            Prepared::Planned(plan) => PrepareExportOutcome::ExportPrepared(ExportPrepared {
                plan: ExportPlan::of(plan),
            }),
            Prepared::Blocked { reason, readiness } => {
                PrepareExportOutcome::ExportBlocked(ExportBlocked::new(
                    Details::expected(&reason, reason.outcome, PHASE)?,
                    ExportReadiness::of(*readiness),
                ))
            }
            Prepared::Invalid(v) => {
                PrepareExportOutcome::InvalidRequest(invalid(INVALID, v.field, v.code, PHASE)?)
            }
            Prepared::Unavailable(e) => PrepareExportOutcome::CapabilityUnavailable(
                CapabilityUnavailable::new(Details::expected(&e, e.outcome, PHASE)?),
            ),
        };
        Ok(PrepareExportPayload { outcome })
    }

    async fn commit_export(
        &self,
        ctx: &Context<'_>,
        input: CommitExportInput,
    ) -> Result<CommitExportPayload> {
        const PHASE: &str = "distribution.commit_export";
        let services = ctx.data::<Services>()?;
        let settled = settle(
            services,
            &input.lease.0,
            input.operation_id,
            PHASE,
            input.plan.0,
            |lease, plan| services.exports.commit(&*opened(services)?, &lease, plan),
        )?;
        let (receipt, outcome) = match settled {
            Settled::Answered(answer, receipt) => {
                let outcome = match answer {
                    Committed::Published(r) => {
                        CommitExportOutcome::ReleasePublished(ReleasePublished {
                            release: Release::of(&r),
                        })
                    }
                    Committed::Stale { expected, actual } => {
                        CommitExportOutcome::RevisionConflict(stale(
                            "project.revision_conflict",
                            "計画を作ったあとに中身が変わった。作り直してほしい",
                            expected.to_string(),
                            actual.to_string(),
                            PHASE,
                        )?)
                    }
                    Committed::UnknownPlan => CommitExportOutcome::ReferenceNotFound(
                        ReferenceNotFound::new(Details::stated(
                            "distribution.unknown_plan",
                            Class::Conflict,
                            "その書き出しの計画はもう無い",
                            PHASE,
                        )?),
                    ),
                };
                (receipt, outcome)
            }
            Settled::Reused(p, receipt) => (receipt, CommitExportOutcome::OperationIdReused(p)),
            Settled::Expired(p, receipt) => (receipt, CommitExportOutcome::ProjectLeaseExpired(p)),
            Settled::Failed(e, receipt) => (receipt, uncommitted(&e, PHASE)?),
        };
        Ok(CommitExportPayload { receipt, outcome })
    }

    async fn export_settings_file(
        &self,
        ctx: &Context<'_>,
        input: ExportSettingsFileInput,
    ) -> Result<ExportSettingsFilePayload> {
        const PHASE: &str = "distribution.export_settings_file";
        let services = ctx.data::<Services>()?;
        let settled = settle(
            services,
            &input.lease.0,
            input.operation_id,
            PHASE,
            export::TextEncoding::from(input.encoding),
            |lease, encoding| services.exports.export_settings_file(lease, *encoding),
        )?;
        let (receipt, outcome) = match settled {
            Settled::Answered(
                Ok(SettingsFile {
                    file_name,
                    entry_count,
                }),
                receipt,
            ) => (
                receipt,
                ExportSettingsFileOutcome::SettingsFileExported(SettingsFileExported {
                    file_name,
                    entry_count: int(entry_count),
                }),
            ),
            Settled::Answered(Err(e), receipt) => (
                receipt,
                ExportSettingsFileOutcome::ActionRejected(ActionRejected::new(Details::expected(
                    &e, e.outcome, PHASE,
                )?)),
            ),
            Settled::Reused(p, receipt) => {
                (receipt, ExportSettingsFileOutcome::OperationIdReused(p))
            }
            Settled::Expired(p, receipt) => {
                (receipt, ExportSettingsFileOutcome::ProjectLeaseExpired(p))
            }
            Settled::Failed(e, receipt) => (
                receipt,
                ExportSettingsFileOutcome::StorageProblem(storage(&e, PHASE)?),
            ),
        };
        Ok(ExportSettingsFilePayload { receipt, outcome })
    }
}
