//! ライブラリと、project を作るときの選択肢（`project.graphql` の開かずに使う欄）。

use async_graphql::{Context, Enum, InputObject, Object, Result, SimpleObject, Union};
use koeru_failure::{Class, Failure, Outcome};
use koeru_runtime::catalog::{self, Method};
use koeru_runtime::library::{LibraryChange, LibraryEntry, LibraryError, NewProject};
use uuid::Uuid;

use crate::Services;
use crate::problem::{
    CommitState, Details, InputViolation, InvalidRequest, MutationReceipt, OperationIdReused,
    ReferenceNotFound, StorageProblem, Unexpected, UnreadableProject,
};
use crate::receipts::reused_problem;
use crate::scalars::{MethodPresetId, OperationId, ProjectId, Revision, UNKNOWN_REVISION};
use crate::shared::{FileInput, Tone, int};
use crate::voice::VoiceSummary;

#[derive(Enum, Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RecordingMethod {
    Single,
    Sequential,
    Cvvc,
    MultiPitchSequential,
}

impl From<Method> for RecordingMethod {
    fn from(m: Method) -> Self {
        match m {
            Method::Single => Self::Single,
            Method::Sequential => Self::Sequential,
            Method::Cvvc => Self::Cvvc,
            Method::MultiPitchSequential => Self::MultiPitchSequential,
        }
    }
}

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

fn listing(entry: &LibraryEntry) -> std::result::Result<ProjectListing, Unexpected> {
    let id = ProjectId(entry.id.to_string());
    Ok(match entry.readable() {
        Ok((manifest, state)) => ProjectListing::ProjectSummary(ProjectSummary {
            id,
            display_name: manifest.display_name.clone(),
            method: manifest.method.into(),
            subbank_count: int(state.subbanks),
            row_count: int(state.rows),
            voice: VoiceSummary::of(state),
        }),
        Err(why) => ProjectListing::UnreadableProject(UnreadableProject::new(
            Details::expected(&why, Outcome::NotCommitted, LIST_PHASE)?,
            id,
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

#[derive(SimpleObject, Debug)]
struct ProjectCreated {
    project: ProjectSummary,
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

#[derive(SimpleObject, Debug)]
struct ProjectRenamed {
    project: ProjectSummary,
}

/// ライブラリの意図の受領証。 版は project の版ではなく、操作ごとの不透明な値。
fn receipt(operation: &OperationId, commit: CommitState, replayed: bool) -> MutationReceipt {
    MutationReceipt {
        operation_id: operation.clone(),
        commit,
        revision: Revision(if matches!(commit, CommitState::Committed) {
            operation.0.as_str().to_owned()
        } else {
            UNKNOWN_REVISION.to_owned()
        }),
        replayed,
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
    match listing(&entry)? {
        ProjectListing::ProjectSummary(s) => Ok(s),
        ProjectListing::UnreadableProject(_) => {
            let why = entry
                .readable()
                .err()
                .unwrap_or(koeru_runtime::library::Unreadable::Ledger);
            Err(Unexpected::of(&why, Outcome::Committed, phase))
        }
    }
}

/// どの欄が悪いか。
fn violated(code: &str) -> &'static str {
    match code {
        "preset.unknown" => "preset",
        "presamp.unreadable" => "rules",
        "app.empty_name" => "displayName",
        _ => "tones",
    }
}

fn invalid(
    e: &LibraryError,
    phase: &'static str,
) -> std::result::Result<InvalidRequest, Unexpected> {
    Ok(InvalidRequest::new(
        Details::expected(e, Outcome::NotCommitted, phase)?,
        vec![InputViolation {
            field: violated(e.code()).to_owned(),
            code: e.code().to_owned(),
        }],
    ))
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
        const PHASE: &str = "library.create";
        let services = ctx.data::<Services>()?;
        let op = input.operation_id;
        let change = services.library.create_once(
            &op.0,
            NewProject {
                display_name: &input.display_name,
                preset_id: &input.preset.0,
                tones: &input.tones,
                presamp: input.rules.as_ref().map(|f| f.content.0.as_slice()),
            },
        );
        let created = |project, replayed| -> std::result::Result<_, Unexpected> {
            Ok(CreateProjectPayload {
                receipt: receipt(&op, CommitState::Committed, replayed),
                outcome: CreateProjectOutcome::ProjectCreated(ProjectCreated {
                    project: summary(services, project, PHASE)?,
                }),
            })
        };
        Ok(match change {
            Ok(LibraryChange::Done(r)) => created(r.project, false)?,
            Ok(LibraryChange::Replayed(r)) => created(r.project, true)?,
            Ok(LibraryChange::Reused(_)) => CreateProjectPayload {
                receipt: receipt(&op, CommitState::Committed, true),
                outcome: CreateProjectOutcome::OperationIdReused(reused_problem(&op, PHASE)?),
            },
            Err(e) if e.class() == Class::InvalidInput => CreateProjectPayload {
                receipt: receipt(&op, CommitState::NotCommitted, false),
                outcome: CreateProjectOutcome::InvalidRequest(invalid(&e, PHASE)?),
            },
            // 作りかけが残ったかもしれない。
            Err(e) => CreateProjectPayload {
                receipt: receipt(&op, CommitState::Unknown, false),
                outcome: CreateProjectOutcome::StorageProblem(StorageProblem::new(
                    Details::expected(&e, Outcome::Unknown, PHASE)?,
                )),
            },
        })
    }

    async fn rename_project(
        &self,
        ctx: &Context<'_>,
        input: RenameProjectInput,
    ) -> Result<RenameProjectPayload> {
        const PHASE: &str = "library.rename";
        let services = ctx.data::<Services>()?;
        let op = input.operation_id;
        let failed = |outcome| RenameProjectPayload {
            receipt: receipt(&op, CommitState::NotCommitted, false),
            outcome,
        };
        let not_found = || -> std::result::Result<_, Unexpected> {
            Ok(RenameProjectOutcome::ReferenceNotFound(
                ReferenceNotFound::new(Details::expected(
                    &crate::project::UnknownProject,
                    Outcome::NotCommitted,
                    PHASE,
                )?),
            ))
        };
        // 読めない識別子は、どの project も指さない。
        let Ok(id) = Uuid::parse_str(&input.project.0) else {
            return Ok(failed(not_found()?));
        };
        let renamed = |project, replayed| -> std::result::Result<_, Unexpected> {
            Ok(RenameProjectPayload {
                receipt: receipt(&op, CommitState::Committed, replayed),
                outcome: RenameProjectOutcome::ProjectRenamed(ProjectRenamed {
                    project: summary(services, project, PHASE)?,
                }),
            })
        };
        let change = services.library.rename_once(&op.0, id, &input.display_name);
        Ok(match change {
            Ok(LibraryChange::Done(r)) => renamed(r.project, false)?,
            Ok(LibraryChange::Replayed(r)) => renamed(r.project, true)?,
            Ok(LibraryChange::Reused(_)) => RenameProjectPayload {
                receipt: receipt(&op, CommitState::Committed, true),
                outcome: RenameProjectOutcome::OperationIdReused(reused_problem(&op, PHASE)?),
            },
            Err(e) if e.code() == "project.not_a_project_dir" => failed(not_found()?),
            Err(e) if e.class() == Class::InvalidInput => {
                failed(RenameProjectOutcome::InvalidRequest(invalid(&e, PHASE)?))
            }
            Err(e) => failed(RenameProjectOutcome::StorageProblem(StorageProblem::new(
                Details::expected(&e, Outcome::NotCommitted, PHASE)?,
            ))),
        })
    }
}
