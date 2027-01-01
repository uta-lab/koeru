//! 契約の書き出しの口（[`ExportHost`]）を、[`AppState`](crate::commands::AppState) の上に実装する。

use koeru_failure::Class;
use koeru_runtime::distribution::export::{
    Committed, ExportHost, ExportReadiness, PackageFile, PrepareRequest, Prepared, SettingsFile,
    TextEncoding,
};
use koeru_runtime::host::{Applied, HostFailure};
use koeru_runtime::{ProjectLease, ProjectReadSession, ProjectRuntime};
use tauri::{AppHandle, Runtime};

use crate::exports::{self, Plans};
use crate::graphql_host::in_project;

pub(crate) struct Exports<R: Runtime> {
    app: AppHandle<R>,
    plans: Plans,
}

impl<R: Runtime> Exports<R> {
    pub(crate) fn new(app: AppHandle<R>) -> Self {
        Self {
            app,
            plans: Plans::default(),
        }
    }
}

impl<R: Runtime> ExportHost for Exports<R> {
    fn readiness(&self, session: &ProjectReadSession) -> Result<ExportReadiness, HostFailure> {
        exports::readiness_of(session)
    }

    fn contents(&self, session: &ProjectReadSession) -> Result<Vec<PackageFile>, HostFailure> {
        exports::contents_of(session)
    }

    fn prepare(
        &self,
        session: &ProjectReadSession,
        request: &PrepareRequest,
    ) -> Result<Prepared, HostFailure> {
        self.plans.prepare(session, request)
    }

    fn commit(
        &self,
        runtime: &ProjectRuntime,
        lease: &ProjectLease,
        plan: &str,
    ) -> Result<Applied<Committed>, HostFailure> {
        // 台帳の書き手の鍵だけでは、書き出しのあいだに閉じて開き直せる。 開き直した側の書き出しと
        // 仮のファイルを取り合うので、旧いコマンドと同じく `Studio` の鍵も握る。
        in_project(&self.app, *lease, |_| {
            self.plans.commit(runtime, lease, plan)
        })
    }

    fn export_settings_file(
        &self,
        lease: ProjectLease,
        encoding: TextEncoding,
    ) -> Result<Applied<Result<SettingsFile, HostFailure>>, HostFailure> {
        in_project(&self.app, lease, |studio| {
            studio.host_export_settings_file(encoding)
        })
    }
}

/// 今は受けられないだけの失敗か。 台帳やファイルを扱えなかったものと分ける。
pub(crate) const fn refused(class: Class) -> bool {
    matches!(
        class,
        Class::Rejected | Class::InvalidInput | Class::Conflict | Class::AlreadyCommitted
    )
}
