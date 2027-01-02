//! 契約の確認と編集の口（[`ReviewHost`]）を、[`AppState`](crate::commands::AppState) の上に
//! 実装する。

use koeru_model::oto::Violation;
use koeru_model::review::{ReviewError, ReviewMode};
use koeru_runtime::ProjectLease;
use koeru_runtime::review::{EntryChange, EntryTarget, Hosted, Judged, ReviewHost, Validated};
use tauri::{AppHandle, Runtime};

use crate::graphql_host::in_project;

pub(crate) struct Reviews<R: Runtime>(pub(crate) AppHandle<R>);

impl<R: Runtime> ReviewHost for Reviews<R> {
    fn change_entry(
        &self,
        lease: ProjectLease,
        base: &str,
        entry: &EntryTarget,
        change: EntryChange,
    ) -> Judged<Vec<Violation>> {
        in_project(&self.0, lease, |studio| {
            studio.host_change_entry(base, entry, change)
        })
    }

    fn confirm_pending(&self, lease: ProjectLease, base: &str) -> Judged<usize> {
        in_project(&self.0, lease, |studio| studio.host_confirm_pending(base))
    }

    fn switch_mode(&self, lease: ProjectLease, to: ReviewMode) -> Hosted<Result<(), ReviewError>> {
        in_project(&self.0, lease, |studio| studio.host_switch_review_mode(to))
    }

    fn validate(&self, lease: ProjectLease) -> Hosted<Validated> {
        in_project(&self.0, lease, |studio| studio.host_validate_entries())
    }
}
