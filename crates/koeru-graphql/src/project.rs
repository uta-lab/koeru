//! 開いた project の読み（`project.graphql`）。
//!
//! 面（`repertoire` など）は領域ごとのファイルが持つ。 ここは入口だけ。

use std::sync::Arc;

use async_graphql::{Context, Object, Result, Union};
use koeru_failure::Outcome;
use koeru_runtime::{ProjectReadSession, RuntimeError};

use crate::Services;
use crate::context::Reads;
use crate::problem::{Details, ProjectLeaseExpired, Unexpected};
use crate::repertoire::RepertoireFacet;
use crate::scalars::{ProjectId, ProjectLease, Revision};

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
}
