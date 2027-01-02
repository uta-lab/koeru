//! 契約の録音の口（[`RecordingHost`]）を、[`AppState`](crate::commands::AppState) の上に実装する。

use std::path::Path;

use koeru_core::db::{CaptureIntent, OperationId};
use koeru_core::guide::GuideTempo;
use koeru_runtime::ProjectLease;
use koeru_runtime::host::{Applied, Based, HostFailure};
use koeru_runtime::recording::{
    AdoptRequest, FinishAnswer, FinishRequest, RecordingHost, StartRequest,
};
use tauri::{AppHandle, Runtime};

use crate::graphql_host::in_project;
use crate::storage;

pub(crate) struct Recording<R: Runtime>(pub(crate) AppHandle<R>);

impl<R: Runtime> RecordingHost for Recording<R> {
    fn start(
        &self,
        lease: ProjectLease,
        request: &StartRequest,
    ) -> Result<CaptureIntent, HostFailure> {
        in_project(&self.0, lease, |studio| studio.host_start_take(request))
    }

    fn finish(
        &self,
        lease: ProjectLease,
        operation: &OperationId,
        request: &FinishRequest,
    ) -> Result<Applied<FinishAnswer>, HostFailure> {
        in_project(&self.0, lease, |studio| {
            studio.host_finish_take(operation, request)
        })
    }

    fn adopt(
        &self,
        lease: ProjectLease,
        request: &AdoptRequest,
    ) -> Result<Applied<Based<()>>, HostFailure> {
        in_project(&self.0, lease, |studio| {
            studio.host_adopt_take(Some(&request.base_revision), &request.row, request.take)
        })
    }

    fn set_guide_tempo(
        &self,
        lease: ProjectLease,
        tempo: GuideTempo,
    ) -> Result<Applied<()>, HostFailure> {
        in_project(&self.0, lease, |studio| studio.host_set_guide_tempo(tempo))
    }

    fn available_bytes(&self, root: &Path) -> Option<u64> {
        storage::available_bytes(root)
    }
}
