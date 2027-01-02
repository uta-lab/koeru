//! project の開閉と、開いた project の読み（`project.graphql`）。
//!
//! 面（`repertoire` など）は領域ごとのファイルが持つ。 ここは入口だけ。

use std::sync::Arc;

use async_graphql::futures_util::stream::{self, Stream, StreamExt as _};
use async_graphql::{
    Context, Enum, InputObject, Interface, Object, Result, SimpleObject, Subscription, Union,
};
use koeru_failure::{Action, Class, Failure, Outcome};
use koeru_runtime::application::MASTER_RATE_HZ;
use koeru_runtime::feed::Seen;
use koeru_runtime::library::LibraryDenied;
use koeru_runtime::recording::{MAX_SPECTROGRAM_CELLS, MAX_WAVEFORM_PIXELS};
use koeru_runtime::{ProjectReadSession, ProjectRuntime, RuntimeError, settings};
use uuid::Uuid;

use crate::context::Reads;
use crate::distribution::DistributionFacet;
use crate::editor::EditorFacet;
use crate::intent::{Settled, lease_expired, settle, storage, unhandled};
use crate::jobs::JobQueue;
use crate::problem::{
    CapabilityUnavailable, Details, MutationReceipt, OperationIdReused, ProjectLeaseExpired,
    RecoveryRequired, ReferenceNotFound, ResourceBusy, StorageProblem, Unexpected,
};
use crate::recording::RecordingFacet;
use crate::repertoire::RepertoireFacet;
use crate::review::ReviewFacet;
use crate::scalars::{EventCursor, OperationId, ProjectId, ProjectLease, Revision};
use crate::shared::{EventGap, MAX_WINDOW, RecordingMethod, int};
use crate::voice::{ImageColor, VoiceSummary};
use crate::{Refusal, Services};

#[derive(Debug, Default)]
pub(crate) struct ProjectQuery;

#[Object]
impl ProjectQuery {
    async fn application(&self, ctx: &Context<'_>) -> Result<ApplicationInfo> {
        Ok(ApplicationInfo {
            version: ctx.data::<Services>()?.application.version(),
        })
    }

    async fn project(&self, ctx: &Context<'_>, lease: ProjectLease) -> Result<ProjectResult> {
        const PHASE: &str = "project.read";
        let reads = ctx.data::<Reads>()?;
        let opened = ctx
            .data::<Services>()?
            .project(&lease.0)
            .and_then(|(runtime, lease)| {
                let session = reads.open(&runtime, lease)?;
                Ok(Project { runtime, session })
            });
        match opened {
            Ok(project) => Ok(ProjectResult::Project(project)),
            Err(e @ RuntimeError::LeaseExpired) => Ok(ProjectResult::ProjectLeaseExpired(
                ProjectLeaseExpired::new(Details::expected(&e, Outcome::NotCommitted, PHASE)?),
            )),
            Err(e) => Err(Unexpected::of(&e, Outcome::NotCommitted, PHASE).into()),
        }
    }
}

struct ApplicationInfo {
    version: String,
}

#[Object]
impl ApplicationInfo {
    async fn version(&self) -> &str {
        &self.version
    }

    async fn master_sample_rate(&self) -> i32 {
        int(MASTER_RATE_HZ)
    }

    async fn limits(&self) -> ContractLimits {
        ContractLimits {
            max_window: int(MAX_WINDOW),
            max_waveform_pixels: int(MAX_WAVEFORM_PIXELS),
            max_spectrogram_cells: int(MAX_SPECTROGRAM_CELLS),
        }
    }

    async fn bundled_model_notice(&self, ctx: &Context<'_>) -> Result<String> {
        let notice = ctx.data::<Services>()?.application.bundled_model_notice();
        Ok(notice.map_err(|e| unhandled(&e, "application.notice"))?)
    }
}

#[derive(SimpleObject, Debug)]
struct ContractLimits {
    max_window: i32,
    max_waveform_pixels: i32,
    max_spectrogram_cells: i32,
}

#[derive(Debug, Default)]
pub(crate) struct ProjectSubscription;

#[Subscription]
impl ProjectSubscription {
    /// 貸与が終わったら、それを1件流して閉じる。
    async fn project_events(
        &self,
        ctx: &Context<'_>,
        lease: ProjectLease,
        after: Option<EventCursor>,
    ) -> Result<impl Stream<Item = Result<ProjectEvent, Unexpected>> + use<>> {
        let seen = match ctx.data::<Services>()?.project(&lease.0) {
            Ok((runtime, lease)) => runtime.watch(&lease, after.as_ref().map(|c| c.0.as_str())),
            Err(_) => stream::iter([Seen::LeaseClosed]).boxed(),
        };
        Ok(seen.map(|seen| {
            Ok(match seen {
                Seen::Event { cursor, value } => ProjectEvent::ProjectChanged(ProjectChanged {
                    cursor: cursor.into(),
                    revision: Revision(value.to_string()),
                }),
                Seen::Gap { resume_after } => ProjectEvent::EventGap(resume_after.into()),
                // 実行時ごと落ちたときも、貸与は終わっている。
                Seen::LeaseClosed | Seen::Gone => {
                    ProjectEvent::ProjectLeaseExpired(lease_expired("project.events")?)
                }
            })
        }))
    }
}

#[derive(Union, Debug)]
enum ProjectEvent {
    ProjectChanged(ProjectChanged),
    EventGap(EventGap),
    ProjectLeaseExpired(ProjectLeaseExpired),
}

#[derive(SimpleObject, Debug)]
struct ProjectChanged {
    cursor: EventCursor,
    revision: Revision,
}

#[derive(Union, Debug)]
enum ProjectResult {
    Project(Project),
    ProjectLeaseExpired(ProjectLeaseExpired),
}

/// 1つの版に固定した読み。 面は同じ [`ProjectReadSession`] から、引かれたときに読む。
#[derive(Debug)]
struct Project {
    runtime: Arc<ProjectRuntime>,
    session: Arc<ProjectReadSession>,
}

#[Object]
impl Project {
    async fn id(&self) -> ProjectId {
        ProjectId(self.runtime.project_id().to_string())
    }

    async fn display_name(&self) -> Result<String> {
        let manifest = self
            .runtime
            .dir()
            .read_manifest()
            .map_err(|e| Unexpected::of(&e, Outcome::NotCommitted, "project.read"))?;
        Ok(manifest.display_name)
    }

    #[graphql(
        deprecation = "方式は枠ごとに持つ（`DEC-SN979J`）。 `recording.subbanks` の `method` を読む"
    )]
    async fn method(&self) -> Result<RecordingMethod> {
        let manifest = self
            .runtime
            .dir()
            .read_manifest()
            .map_err(|e| Unexpected::of(&e, Outcome::NotCommitted, "project.read"))?;
        Ok(manifest.method.into())
    }

    async fn notices(&self) -> Vec<ProjectNotice> {
        self.runtime
            .rules_notice()
            .map(|kept_as| {
                ProjectNotice::RulesFileRestored(RulesFileRestored {
                    kind: ProjectNoticeKind::RulesFileRestored,
                    kept_as,
                })
            })
            .into_iter()
            .collect()
    }

    async fn voice(&self) -> Result<VoiceSummary> {
        let voice = self
            .session
            .voice()
            .map_err(|e| Unexpected::of(&e, Outcome::NotCommitted, "project.voice"))?;
        Ok(VoiceSummary::of(&voice))
    }

    async fn lease(&self) -> ProjectLease {
        ProjectLease(self.session.lease().to_string())
    }

    async fn revision(&self) -> Revision {
        Revision(self.session.revision().as_i64().to_string())
    }

    async fn recording(&self) -> RecordingFacet {
        RecordingFacet(Arc::clone(&self.session))
    }

    async fn repertoire(&self) -> RepertoireFacet {
        RepertoireFacet(Arc::clone(&self.session))
    }

    async fn review(&self) -> ReviewFacet {
        ReviewFacet(Arc::clone(&self.session))
    }

    async fn editor(&self) -> EditorFacet {
        EditorFacet(Arc::clone(&self.runtime))
    }

    async fn distribution(&self) -> DistributionFacet {
        DistributionFacet::of(Arc::clone(&self.session))
    }

    async fn jobs(&self, ctx: &Context<'_>) -> Result<JobQueue> {
        Ok(JobQueue::of(
            ctx.data::<Services>()?.projects.jobs(),
            *self.session.lease(),
        ))
    }
}

const OPEN_PHASE: &str = "project.open";

#[derive(Enum, Clone, Copy, Debug, PartialEq, Eq)]
enum ProjectNoticeKind {
    RulesFileRestored,
}

/// 本人が下ろすまで残る知らせ。
#[derive(Interface, Debug)]
#[graphql(field(name = "kind", ty = "&ProjectNoticeKind"))]
enum ProjectNotice {
    RulesFileRestored(RulesFileRestored),
}

#[derive(SimpleObject, Debug)]
struct RulesFileRestored {
    kind: ProjectNoticeKind,
    kept_as: String,
}

#[derive(InputObject, Debug)]
struct DismissProjectNoticeInput {
    lease: ProjectLease,
    operation_id: OperationId,
    kind: ProjectNoticeKind,
}

#[derive(SimpleObject, Debug)]
struct DismissProjectNoticePayload {
    receipt: MutationReceipt,
    outcome: DismissProjectNoticeOutcome,
}

#[derive(Union, Debug)]
enum DismissProjectNoticeOutcome {
    ProjectNoticeDismissed(ProjectNoticeDismissed),
    ProjectLeaseExpired(ProjectLeaseExpired),
    OperationIdReused(OperationIdReused),
}

#[derive(SimpleObject, Debug)]
struct ProjectNoticeDismissed {
    kind: ProjectNoticeKind,
}

#[derive(InputObject, Debug)]
struct ChooseImageColorInput {
    lease: ProjectLease,
    operation_id: OperationId,
    color: Option<ImageColor>,
}

#[derive(SimpleObject, Debug)]
struct ChooseImageColorPayload {
    receipt: MutationReceipt,
    outcome: ChooseImageColorOutcome,
}

#[derive(Union, Debug)]
enum ChooseImageColorOutcome {
    ImageColorChosen(ImageColorChosen),
    StorageProblem(StorageProblem),
    ProjectLeaseExpired(ProjectLeaseExpired),
    OperationIdReused(OperationIdReused),
}

#[derive(SimpleObject, Debug)]
struct ImageColorChosen {
    color: Option<ImageColor>,
}

#[derive(InputObject, Debug)]
struct OpenProjectInput {
    project: ProjectId,
}

#[derive(SimpleObject, Debug)]
struct OpenProjectPayload {
    outcome: OpenProjectOutcome,
}

#[derive(Union, Debug)]
enum OpenProjectOutcome {
    ProjectOpened(ProjectOpened),
    ReferenceNotFound(ReferenceNotFound),
    ResourceBusy(ResourceBusy),
    StorageProblem(StorageProblem),
    RecoveryRequired(RecoveryRequired),
    CapabilityUnavailable(CapabilityUnavailable),
}

#[derive(Debug)]
struct ProjectOpened {
    runtime: Arc<ProjectRuntime>,
}

#[Object]
impl ProjectOpened {
    async fn lease(&self) -> ProjectLease {
        ProjectLease(self.runtime.lease().to_string())
    }

    /// 引かれたときだけ読む。 貸与だけを受け取る画面に、読みの失敗を混ぜない。
    async fn project(&self) -> Result<Project> {
        let session = self
            .runtime
            .read(self.runtime.lease())
            .map_err(|e| Unexpected::of(&e, Outcome::NotCommitted, OPEN_PHASE))?;
        Ok(Project {
            runtime: Arc::clone(&self.runtime),
            session: Arc::new(session),
        })
    }
}

/// 空きか権限が足りずに開けない。
///
/// 持ち主の文は「入出力に失敗した」までで、本人が直せることが伝わらない。 文だけを
/// ここで付け、code と分類は持ち主のものを出す。
#[derive(Debug, thiserror::Error)]
#[error("保存先の空きが足りないか、読み書きする権限が無い")]
struct NoSpaceOrAccess<'a>(&'a Refusal);

impl Failure for NoSpaceOrAccess<'_> {
    fn code(&self) -> &'static str {
        self.0.code()
    }

    fn class(&self) -> Class {
        self.0.class()
    }

    fn action(&self) -> Action {
        self.0.action()
    }
}

/// 開けなかった理由を、契約の枝に分ける。 契約に枝の無いものは `errors[]` に出す。
fn refused(e: &Refusal) -> std::result::Result<OpenProjectOutcome, Unexpected> {
    let details = || Details::expected(&**e, Outcome::NotCommitted, OPEN_PHASE);
    Ok(match (e.code(), e.class()) {
        // ディレクトリが無い。 持ち主の分類は壊れた project だが、ここでは指した先が無い。
        ("project.not_a_project_dir", _) => unknown_project()?,
        ("app.already_recording", _) | (_, Class::Busy) => {
            OpenProjectOutcome::ResourceBusy(ResourceBusy::new(details()?))
        }
        (_, Class::Storage) => OpenProjectOutcome::StorageProblem(StorageProblem::new(
            Details::expected(&NoSpaceOrAccess(e), Outcome::NotCommitted, OPEN_PHASE)?,
        )),
        (_, Class::TransientIo) => {
            OpenProjectOutcome::StorageProblem(StorageProblem::new(details()?))
        }
        (_, Class::Corrupt) => {
            OpenProjectOutcome::RecoveryRequired(RecoveryRequired::new(details()?))
        }
        (_, Class::Unsupported) => {
            OpenProjectOutcome::CapabilityUnavailable(CapabilityUnavailable::new(details()?))
        }
        _ => return Err(Unexpected::of(&**e, Outcome::NotCommitted, OPEN_PHASE)),
    })
}

fn unknown_project() -> std::result::Result<OpenProjectOutcome, Unexpected> {
    Ok(OpenProjectOutcome::ReferenceNotFound(
        ReferenceNotFound::new(Details::expected(
            &LibraryDenied::UnknownProject,
            Outcome::NotCommitted,
            OPEN_PHASE,
        )?),
    ))
}

#[derive(Debug, Default)]
pub(crate) struct ProjectMutation;

#[Object]
impl ProjectMutation {
    async fn open_project(
        &self,
        ctx: &Context<'_>,
        input: OpenProjectInput,
    ) -> Result<OpenProjectPayload> {
        let services = ctx.data::<Services>()?;
        // 読めない識別子は、どの project も指さない。
        let outcome = match Uuid::parse_str(&input.project.0) {
            Err(_) => unknown_project()?,
            Ok(id) => match services.lifecycle.open(id) {
                Ok(runtime) => OpenProjectOutcome::ProjectOpened(ProjectOpened { runtime }),
                Err(e) => refused(&e)?,
            },
        };
        Ok(OpenProjectPayload { outcome })
    }

    async fn dismiss_project_notice(
        &self,
        ctx: &Context<'_>,
        input: DismissProjectNoticeInput,
    ) -> Result<DismissProjectNoticePayload> {
        const PHASE: &str = "project.dismiss_notice";
        let services = ctx.data::<Services>()?;
        let kind = input.kind;
        let settled = settle(
            services,
            &input.lease.0,
            input.operation_id,
            PHASE,
            DismissRequest(kind),
            |lease, r| {
                let runtime = services.opened(&lease)?;
                match r.0 {
                    ProjectNoticeKind::RulesFileRestored => {
                        settings::dismiss_rules_notice(&runtime, &lease)
                    }
                }
            },
        )?;
        let (receipt, outcome) = match settled {
            Settled::Answered((), receipt) => (
                receipt,
                DismissProjectNoticeOutcome::ProjectNoticeDismissed(ProjectNoticeDismissed {
                    kind,
                }),
            ),
            Settled::Reused(p, receipt) => {
                (receipt, DismissProjectNoticeOutcome::OperationIdReused(p))
            }
            Settled::Expired(p, receipt) => {
                (receipt, DismissProjectNoticeOutcome::ProjectLeaseExpired(p))
            }
            // この結果の union には、保存の失敗の枝が無い。
            Settled::Failed(e, _) => return Err(unhandled(&e, PHASE).into()),
        };
        Ok(DismissProjectNoticePayload { receipt, outcome })
    }

    async fn choose_image_color(
        &self,
        ctx: &Context<'_>,
        input: ChooseImageColorInput,
    ) -> Result<ChooseImageColorPayload> {
        const PHASE: &str = "project.choose_image_color";
        let services = ctx.data::<Services>()?;
        let settled = settle(
            services,
            &input.lease.0,
            input.operation_id,
            PHASE,
            ColorRequest(input.color),
            |lease, r| {
                let runtime = services.opened(&lease)?;
                settings::choose_image_color(&runtime, &lease, r.0.map(Into::into))
            },
        )?;
        let (receipt, outcome) = match settled {
            Settled::Answered(color, receipt) => (
                receipt,
                ChooseImageColorOutcome::ImageColorChosen(ImageColorChosen {
                    color: color.map(Into::into),
                }),
            ),
            Settled::Reused(p, receipt) => (receipt, ChooseImageColorOutcome::OperationIdReused(p)),
            Settled::Expired(p, receipt) => {
                (receipt, ChooseImageColorOutcome::ProjectLeaseExpired(p))
            }
            Settled::Failed(e, receipt) => (
                receipt,
                ChooseImageColorOutcome::StorageProblem(storage(&e, PHASE)?),
            ),
        };
        Ok(ChooseImageColorPayload { receipt, outcome })
    }
}

/// 控えと突き合わせる要求。 種類ごとに別の型にする。
#[derive(PartialEq)]
struct DismissRequest(ProjectNoticeKind);

#[derive(PartialEq)]
struct ColorRequest(Option<ImageColor>);
