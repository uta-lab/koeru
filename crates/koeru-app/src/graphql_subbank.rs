//! 契約の枠の口（[`SubbankHost`]）を、[`AppState`](crate::commands::AppState) の上に実装する。

use koeru_runtime::ProjectLease;
use koeru_runtime::host::{Applied, Based, HostFailure};
use koeru_runtime::recording::SubbankSummary;
use koeru_runtime::subbank::{
    AddRequest, AddSubbank, RemoveRequest, ReorderRequest, ReviseRequest, ReviseSubbank,
    SubbankAnswer, SubbankHost, SubbankRemoval, ToneRangeRequest,
};
use tauri::{AppHandle, Runtime};

use crate::graphql_host::in_project;

pub(crate) struct Subbanks<R: Runtime>(pub(crate) AppHandle<R>);

impl<R: Runtime> SubbankHost for Subbanks<R> {
    fn add(
        &self,
        lease: ProjectLease,
        request: &AddRequest,
    ) -> Result<Applied<SubbankAnswer<SubbankSummary>>, HostFailure> {
        in_project(&self.0, lease, |studio| {
            studio.host_add_subbank(&AddSubbank {
                voice_color: request.voice_color.as_deref(),
                preset: &request.preset,
                tone: request.tone,
                after: request.after,
            })
        })
    }

    fn revise(
        &self,
        lease: ProjectLease,
        request: &ReviseRequest,
    ) -> Result<Applied<Based<SubbankAnswer<SubbankSummary>>>, HostFailure> {
        in_project(&self.0, lease, |studio| {
            studio.host_revise_subbank(
                Some(&request.base_revision),
                request.subbank,
                &ReviseSubbank {
                    voice_color: request.voice_color.as_deref(),
                    clear_voice_color: request.clear_voice_color,
                    tone: request.tone,
                    preset: request.preset.as_deref(),
                },
            )
        })
    }

    fn reorder(
        &self,
        lease: ProjectLease,
        request: &ReorderRequest,
    ) -> Result<Applied<Based<SubbankAnswer<Vec<SubbankSummary>>>>, HostFailure> {
        in_project(&self.0, lease, |studio| {
            studio.host_reorder_subbanks(Some(&request.base_revision), &request.order)
        })
    }

    fn set_tone_range(
        &self,
        lease: ProjectLease,
        request: &ToneRangeRequest,
    ) -> Result<Applied<Based<SubbankAnswer<Vec<SubbankSummary>>>>, HostFailure> {
        in_project(&self.0, lease, |studio| {
            studio.host_set_subbank_tone_range(
                Some(&request.base_revision),
                request.subbank,
                request.range,
            )
        })
    }

    fn remove(
        &self,
        lease: ProjectLease,
        request: &RemoveRequest,
    ) -> Result<Applied<Based<SubbankAnswer<SubbankRemoval>>>, HostFailure> {
        in_project(&self.0, lease, |studio| {
            studio.host_remove_subbank(
                Some(&request.base_revision),
                request.subbank,
                request.acknowledged_takes,
            )
        })
    }
}
