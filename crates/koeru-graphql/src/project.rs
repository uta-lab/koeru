//! project の開閉と、開いた project の読み（`project.graphql`）。
//!
//! 面（`repertoire` など）は領域ごとのファイルが持つ。 ここは入口だけ。

use std::sync::Arc;

use async_graphql::{Context, InputObject, Object, Result, SimpleObject, Union};
use koeru_failure::{Action, Class, Failure, Outcome};
use koeru_runtime::{ProjectReadSession, ProjectRuntime, RuntimeError};
use uuid::Uuid;

use crate::context::Reads;
use crate::distribution::DistributionFacet;
use crate::problem::{
    CapabilityUnavailable, Details, ProjectLeaseExpired, RecoveryRequired, ReferenceNotFound,
    ResourceBusy, StorageProblem, Unexpected,
};
use crate::repertoire::RepertoireFacet;
use crate::scalars::{ProjectId, ProjectLease, Revision};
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
                Ok(Project {
                    id: ProjectId(runtime.project_id().to_string()),
                    session: reads.open(&runtime, lease)?,
                })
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
    id: ProjectId,
    session: Arc<ProjectReadSession>,
}

#[Object]
impl Project {
    async fn id(&self) -> &ProjectId {
        &self.id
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

    async fn distribution(&self) -> DistributionFacet {
        DistributionFacet::of(Arc::clone(&self.session))
    }
}

const OPEN_PHASE: &str = "project.open";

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
            id: ProjectId(self.runtime.project_id().to_string()),
            session: Arc::new(session),
        })
    }
}

/// 指した project がライブラリに無い。
#[derive(Debug, thiserror::Error)]
#[error("その声が見つからない")]
struct UnknownProject;

impl Failure for UnknownProject {
    fn code(&self) -> &'static str {
        "project.unknown"
    }

    fn class(&self) -> Class {
        Class::Conflict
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
}
