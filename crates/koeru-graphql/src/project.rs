//! project の開閉と、開いた project の読み（`project.graphql`）。
//!
//! 面（`repertoire` など）は領域ごとのファイルが持つ。 ここは入口だけ。

use std::sync::Arc;

use async_graphql::{Context, Enum, InputObject, Interface, Object, Result, SimpleObject, Union};
use koeru_failure::{Class, Failure, Outcome};
use koeru_runtime::{ProjectReadSession, ProjectRuntime, RuntimeError, settings};
use uuid::Uuid;

use crate::context::Reads;
use crate::problem::{
    CapabilityUnavailable, Details, MutationReceipt, OperationIdReused, ProjectLeaseExpired,
    RecoveryRequired, ReferenceNotFound, ResourceBusy, StorageProblem, Unexpected,
};
use crate::receipts::{applied_receipt, not_committed, reused_problem};
use crate::repertoire::RepertoireFacet;
use crate::scalars::{OperationId, ProjectId, ProjectLease, Revision};
use crate::voice::{ImageColor, VoiceSummary};
use crate::{Refusal, Services};

#[derive(Debug, Default)]
pub(crate) struct ProjectQuery;

#[Object]
impl ProjectQuery {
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

    async fn repertoire(&self) -> RepertoireFacet {
        RepertoireFacet(Arc::clone(&self.session))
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

/// 指した project がライブラリに無い。
#[derive(Debug, thiserror::Error)]
#[error("その声が見つからない")]
pub(crate) struct UnknownProject;

impl Failure for UnknownProject {
    fn code(&self) -> &'static str {
        "project.unknown"
    }

    fn class(&self) -> Class {
        Class::Conflict
    }
}

/// 開けなかった理由を、契約の枝に分ける。 契約に枝の無いもの（容量や権限など）は
/// `errors[]` に出す。
fn refused(e: &Refusal) -> std::result::Result<OpenProjectOutcome, Unexpected> {
    let details = || Details::expected(&**e, Outcome::NotCommitted, OPEN_PHASE);
    Ok(match (e.code(), e.class()) {
        // ディレクトリが無い。 持ち主の分類は壊れた project だが、ここでは指した先が無い。
        ("project.not_a_project_dir", _) => unknown_project()?,
        ("app.already_recording", _) | (_, Class::Busy) => {
            OpenProjectOutcome::ResourceBusy(ResourceBusy::new(details()?))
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
            &UnknownProject,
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
        let op = input.operation_id;
        let applied = ctx
            .data::<Services>()?
            .project(&input.lease.0)
            .and_then(|(runtime, lease)| settings::dismiss_rules_notice(&runtime, &lease, &op.0));
        Ok(match applied {
            Ok(applied) => {
                let (receipt, reused) = applied_receipt(&op, &applied);
                DismissProjectNoticePayload {
                    receipt,
                    outcome: if reused {
                        DismissProjectNoticeOutcome::OperationIdReused(reused_problem(&op, PHASE)?)
                    } else {
                        DismissProjectNoticeOutcome::ProjectNoticeDismissed(
                            ProjectNoticeDismissed { kind: input.kind },
                        )
                    },
                }
            }
            Err(e @ RuntimeError::LeaseExpired) => DismissProjectNoticePayload {
                receipt: not_committed(&op),
                outcome: DismissProjectNoticeOutcome::ProjectLeaseExpired(
                    ProjectLeaseExpired::new(Details::expected(&e, Outcome::NotCommitted, PHASE)?),
                ),
            },
            // この結果の union には、保存の失敗の枝が無い。
            Err(e) => return Err(Unexpected::of(&e, Outcome::NotCommitted, PHASE).into()),
        })
    }

    async fn choose_image_color(
        &self,
        ctx: &Context<'_>,
        input: ChooseImageColorInput,
    ) -> Result<ChooseImageColorPayload> {
        const PHASE: &str = "project.choose_image_color";
        let op = input.operation_id;
        let applied =
            ctx.data::<Services>()?
                .project(&input.lease.0)
                .and_then(|(runtime, lease)| {
                    let applied = settings::choose_image_color(
                        &runtime,
                        &lease,
                        &op.0,
                        input.color.map(Into::into),
                    )?;
                    // 送り直しには、今の色を返す。 あとから選び直していれば、そちらが載る。
                    let color = runtime.writer(&lease)?.image_color()?;
                    Ok((applied, color))
                });
        Ok(match applied {
            Ok((applied, color)) => {
                let (receipt, reused) = applied_receipt(&op, &applied);
                ChooseImageColorPayload {
                    receipt,
                    outcome: if reused {
                        ChooseImageColorOutcome::OperationIdReused(reused_problem(&op, PHASE)?)
                    } else {
                        ChooseImageColorOutcome::ImageColorChosen(ImageColorChosen {
                            color: color.map(Into::into),
                        })
                    },
                }
            }
            Err(e) => {
                let details = Details::expected(&e, Outcome::NotCommitted, PHASE)?;
                ChooseImageColorPayload {
                    receipt: not_committed(&op),
                    outcome: if matches!(e, RuntimeError::LeaseExpired) {
                        ChooseImageColorOutcome::ProjectLeaseExpired(ProjectLeaseExpired::new(
                            details,
                        ))
                    } else {
                        ChooseImageColorOutcome::StorageProblem(StorageProblem::new(details))
                    },
                }
            }
        })
    }
}
