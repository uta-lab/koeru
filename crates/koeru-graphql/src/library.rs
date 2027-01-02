//! ライブラリと、project を作るときの選択肢（`project.graphql` の開かずに使う欄）。

use async_graphql::{Context, InputObject, Object, Result, SimpleObject, Union};
use koeru_failure::{Failure, Outcome};
use koeru_runtime::catalog;
use koeru_runtime::host::{Applied, Scope, UNKNOWN_REVISION};
use koeru_runtime::library::{LibraryDenied, LibraryEntry, NewProject, Unreadable};
use uuid::Uuid;

use crate::Services;
use crate::intent::{Settled, conclude, storage};
use crate::problem::{
    Details, InputViolation, InvalidRequest, MutationReceipt, OperationIdReused, ReferenceNotFound,
    StorageProblem, Unexpected, UnreadableProject,
};
use crate::scalars::{MethodPresetId, OperationId, ProjectId};
use crate::shared::{FileInput, RecordingMethod, Tone, int};
use crate::voice::VoiceSummary;

#[derive(SimpleObject, Debug)]
struct ProjectSummary {
    id: ProjectId,
    display_name: String,
    #[graphql(
        deprecation = "方式は枠ごとに持つ（`DEC-SN979J`）。 `subbankCount` を読み、方式は開いてから `RecordingFacet.subbanks` で読む"
    )]
    method: RecordingMethod,
    subbank_count: i32,
    row_count: i32,
    voice: VoiceSummary,
}

#[derive(Union, Debug)]
enum ProjectListing {
    ProjectSummary(ProjectSummary),
    UnreadableProject(UnreadableProject),
}

const LIST_PHASE: &str = "library.list";
const CREATE_PHASE: &str = "library.create";
const RENAME_PHASE: &str = "library.rename";

fn summarize(entry: &LibraryEntry) -> std::result::Result<ProjectSummary, Unreadable> {
    let (manifest, state) = entry.readable()?;
    Ok(ProjectSummary {
        id: ProjectId(entry.id.to_string()),
        display_name: manifest.display_name.clone(),
        method: manifest.method.into(),
        subbank_count: int(state.subbanks),
        row_count: int(state.rows),
        voice: VoiceSummary::of(state),
    })
}

fn listing(entry: &LibraryEntry) -> std::result::Result<ProjectListing, Unexpected> {
    Ok(match summarize(entry) {
        Ok(summary) => ProjectListing::ProjectSummary(summary),
        Err(why) => ProjectListing::UnreadableProject(UnreadableProject::new(
            // 記録しない。 一覧はテイクのたびに取り直すので、読めない声が1つあるだけで
            // 同じ失敗が積もる。
            Details::unrecorded(&why, Outcome::NotCommitted, LIST_PHASE)?,
            ProjectId(entry.id.to_string()),
            entry.manifest.as_ref().map(|m| m.display_name.clone()),
        )),
    })
}

#[derive(Debug)]
struct Library(Vec<LibraryEntry>);

#[Object]
impl Library {
    async fn projects(&self) -> Result<Vec<ProjectListing>> {
        Ok(self
            .0
            .iter()
            .map(listing)
            .collect::<std::result::Result<_, _>>()?)
    }
}

#[derive(SimpleObject, Debug)]
struct MethodPreset {
    id: MethodPresetId,
    method: RecordingMethod,
    label: &'static str,
    summary: &'static str,
    row_count: i32,
    unit_count: i32,
    estimated_seconds: i32,
    passes: i32,
    reach: &'static str,
    reading: &'static str,
}

#[derive(SimpleObject, Debug)]
struct ToneSuggestion {
    label: &'static str,
    why: &'static str,
    tones: Vec<Tone>,
}

#[derive(Debug, Default)]
struct Catalog;

#[Object]
impl Catalog {
    async fn method_presets(&self, tone_count: i32) -> Result<Vec<MethodPreset>> {
        let offers = catalog::method_offers(usize::try_from(tone_count).unwrap_or(1))
            .map_err(|e| Unexpected::of(&e, Outcome::NotCommitted, "catalog.methods"))?;
        Ok(offers
            .into_iter()
            .map(|o| MethodPreset {
                id: MethodPresetId(o.id.to_owned()),
                method: o.method.into(),
                label: o.label,
                summary: o.summary,
                row_count: int(o.rows),
                unit_count: int(o.units),
                estimated_seconds: int(o.seconds),
                passes: int(o.passes),
                reach: o.reach,
                reading: o.reading,
            })
            .collect())
    }

    async fn tone_suggestions(&self) -> Vec<ToneSuggestion> {
        catalog::tone_offers()
            .into_iter()
            .map(|o| ToneSuggestion {
                label: o.label,
                why: o.why,
                tones: o.midi.into_iter().map(Tone::of).collect(),
            })
            .collect()
    }

    async fn tone_options(&self) -> Vec<Tone> {
        (koeru_model::tone::PREFIX_MAP_LOW..=koeru_model::tone::PREFIX_MAP_HIGH)
            .map(Tone::of)
            .collect()
    }
}

#[derive(Debug, Default)]
pub(crate) struct LibraryQuery;

#[Object]
impl LibraryQuery {
    async fn library(&self, ctx: &Context<'_>) -> Result<Library> {
        let entries = ctx
            .data::<Services>()?
            .library
            .entries()
            .map_err(|e| Unexpected::of(&e, Outcome::NotCommitted, LIST_PHASE))?;
        Ok(Library(entries))
    }

    async fn catalog(&self) -> Catalog {
        Catalog
    }
}

#[derive(InputObject, Debug)]
struct CreateProjectInput {
    operation_id: OperationId,
    display_name: String,
    preset: MethodPresetId,
    tones: Vec<i32>,
    rules: Option<FileInput>,
}

#[derive(SimpleObject, Debug)]
struct CreateProjectPayload {
    receipt: MutationReceipt,
    outcome: CreateProjectOutcome,
}

#[derive(Union, Debug)]
enum CreateProjectOutcome {
    ProjectCreated(ProjectCreated),
    InvalidRequest(InvalidRequest),
    StorageProblem(StorageProblem),
    OperationIdReused(OperationIdReused),
}

#[derive(Debug)]
struct ProjectCreated(Uuid);

#[Object]
impl ProjectCreated {
    /// 引かれたときだけ読む。 書き終えたあとの読みの失敗で、受領証まで失わない。
    async fn project(&self, ctx: &Context<'_>) -> Result<ProjectSummary> {
        Ok(summary(ctx.data::<Services>()?, self.0, CREATE_PHASE)?)
    }
}

#[derive(InputObject, Debug)]
struct RenameProjectInput {
    operation_id: OperationId,
    project: ProjectId,
    display_name: String,
}

#[derive(SimpleObject, Debug)]
struct RenameProjectPayload {
    receipt: MutationReceipt,
    outcome: RenameProjectOutcome,
}

#[derive(Union, Debug)]
enum RenameProjectOutcome {
    ProjectRenamed(ProjectRenamed),
    ReferenceNotFound(ReferenceNotFound),
    InvalidRequest(InvalidRequest),
    StorageProblem(StorageProblem),
    OperationIdReused(OperationIdReused),
}

#[derive(Debug)]
struct ProjectRenamed(Uuid);

#[Object]
impl ProjectRenamed {
    /// 引かれたときだけ読む（[`ProjectCreated`] と同じ）。
    async fn project(&self, ctx: &Context<'_>) -> Result<ProjectSummary> {
        Ok(summary(ctx.data::<Services>()?, self.0, RENAME_PHASE)?)
    }
}

/// 書いた project の要約。 書けたのに読めないのは、想定外。
fn summary(
    services: &Services,
    project: Uuid,
    phase: &'static str,
) -> std::result::Result<ProjectSummary, Unexpected> {
    let entry = services
        .library
        .entry(project)
        .map_err(|e| Unexpected::of(&e, Outcome::Committed, phase))?;
    summarize(&entry).map_err(|why| Unexpected::of(&why, Outcome::Committed, phase))
}

/// 断った理由が指す、入力の欄。 project が無いことは、入力の誤りではない（`None`）。
const fn violated(why: &LibraryDenied) -> Option<&'static str> {
    match why {
        LibraryDenied::UnknownPreset => Some("preset"),
        LibraryDenied::Tones(_) => Some("tones"),
        LibraryDenied::UnreadableRules => Some("rules"),
        LibraryDenied::EmptyName => Some("displayName"),
        LibraryDenied::UnknownProject => None,
    }
}

/// 断りの形。 文は旧いコマンドと同じで、画面がそのまま出す。
enum Refused {
    Invalid(InvalidRequest),
    NotFound(ReferenceNotFound),
}

fn refused(why: &LibraryDenied, phase: &'static str) -> std::result::Result<Refused, Unexpected> {
    let details = Details::expected(why, Outcome::NotCommitted, phase)?;
    Ok(match violated(why) {
        Some(field) => Refused::Invalid(InvalidRequest::new(
            details,
            vec![InputViolation {
                field: field.to_owned(),
                code: why.code().to_owned(),
            }],
        )),
        None => Refused::NotFound(ReferenceNotFound::new(details)),
    })
}

/// 控えと突き合わせる改名の要求。
#[derive(PartialEq)]
struct RenameRequest {
    /// 読めない識別子は `None`。 どの project も指さない。
    project: Option<Uuid>,
    display_name: String,
}

#[derive(Debug, Default)]
pub(crate) struct LibraryMutation;

#[Object]
impl LibraryMutation {
    async fn create_project(
        &self,
        ctx: &Context<'_>,
        input: CreateProjectInput,
    ) -> Result<CreateProjectPayload> {
        const PHASE: &str = CREATE_PHASE;
        let services = ctx.data::<Services>()?;
        let request = NewProject {
            display_name: input.display_name,
            preset_id: input.preset.0,
            tones: input.tones,
            presamp: input.rules.map(|f| f.content.0),
        };
        let operation = input.operation_id.0.clone();
        let answered = services
            .receipts
            .run(Scope::Library, &operation, request, |new| {
                services.library.create(&operation, new)
            });
        let (receipt, outcome) = match conclude(input.operation_id, PHASE, answered)? {
            Settled::Answered(Ok(project), receipt) => (
                receipt,
                CreateProjectOutcome::ProjectCreated(ProjectCreated(project)),
            ),
            Settled::Answered(Err(why), receipt) => match refused(&why, PHASE)? {
                Refused::Invalid(p) => (receipt, CreateProjectOutcome::InvalidRequest(p)),
                Refused::NotFound(_) => {
                    return Err(Unexpected::of(&why, Outcome::NotCommitted, PHASE).into());
                }
            },
            Settled::Reused(p, receipt) => (receipt, CreateProjectOutcome::OperationIdReused(p)),
            Settled::Expired(..) => return Err(leaseless(PHASE).into()),
            Settled::Failed(e, receipt) => (
                receipt,
                CreateProjectOutcome::StorageProblem(storage(&e, PHASE)?),
            ),
        };
        Ok(CreateProjectPayload { receipt, outcome })
    }

    async fn rename_project(
        &self,
        ctx: &Context<'_>,
        input: RenameProjectInput,
    ) -> Result<RenameProjectPayload> {
        const PHASE: &str = RENAME_PHASE;
        let services = ctx.data::<Services>()?;
        let request = RenameRequest {
            project: Uuid::parse_str(&input.project.0).ok(),
            display_name: input.display_name,
        };
        let answered = services
            .receipts
            .run(
                Scope::Library,
                &input.operation_id.0,
                request,
                |r| match r.project {
                    Some(project) => services.library.rename(project, &r.display_name),
                    None => Ok(Applied {
                        value: Err(LibraryDenied::UnknownProject),
                        revision: UNKNOWN_REVISION.to_owned(),
                        committed: false,
                    }),
                },
            );
        let (receipt, outcome) = match conclude(input.operation_id, PHASE, answered)? {
            Settled::Answered(Ok(project), receipt) => (
                receipt,
                RenameProjectOutcome::ProjectRenamed(ProjectRenamed(project)),
            ),
            Settled::Answered(Err(why), receipt) => (
                receipt,
                match refused(&why, PHASE)? {
                    Refused::Invalid(p) => RenameProjectOutcome::InvalidRequest(p),
                    Refused::NotFound(p) => RenameProjectOutcome::ReferenceNotFound(p),
                },
            ),
            Settled::Reused(p, receipt) => (receipt, RenameProjectOutcome::OperationIdReused(p)),
            Settled::Expired(..) => return Err(leaseless(PHASE).into()),
            Settled::Failed(e, receipt) => (
                receipt,
                RenameProjectOutcome::StorageProblem(storage(&e, PHASE)?),
            ),
        };
        Ok(RenameProjectPayload { receipt, outcome })
    }
}

/// 貸与を取らない意図が、貸与の失効で終わった。 実装の欠陥。
pub(crate) fn leaseless(phase: &'static str) -> Unexpected {
    Unexpected::of(
        &crate::problem::Stated {
            code: "library.unexpected_lease",
            class: koeru_failure::Class::Internal,
            message: "貸与を取らない操作が、貸与の失効で終わった",
        },
        Outcome::NotStarted,
        phase,
    )
}
