//! 診断の控え（`diagnostics.graphql`、`DEC-BNKG6C`）。 組むのも書くのも持つ側で、ここは写すだけ。

use async_graphql::{Context, InputObject, Object, Result, SimpleObject, Union};
use koeru_failure::Class;
use koeru_runtime::host::{Applied, Scope, UNKNOWN_REVISION};

use crate::Services;
use crate::intent::{Settled, conclude, storage, unhandled};
use crate::library::leaseless;
use crate::problem::{
    Details, MutationReceipt, OperationIdReused, ReferenceNotFound, StorageProblem,
};
use crate::scalars::{DiagnosticsId, OperationId};

#[derive(SimpleObject, Debug)]
struct DiagnosticsDraft {
    id: DiagnosticsId,
    text: String,
}

#[derive(Debug, Default)]
pub(crate) struct DiagnosticsQuery;

#[Object]
impl DiagnosticsQuery {
    async fn diagnostics_draft(&self, ctx: &Context<'_>) -> Result<DiagnosticsDraft> {
        let draft = ctx.data::<Services>()?.application.draft_diagnostics();
        let draft = draft.map_err(|e| unhandled(&e, "diagnostics.draft"))?;
        Ok(DiagnosticsDraft {
            id: DiagnosticsId(draft.id),
            text: draft.text,
        })
    }
}

#[derive(InputObject, Debug)]
struct SaveDiagnosticsInput {
    operation_id: OperationId,
    draft: DiagnosticsId,
}

#[derive(SimpleObject, Debug)]
struct SaveDiagnosticsPayload {
    receipt: MutationReceipt,
    outcome: SaveDiagnosticsOutcome,
}

#[derive(Union, Debug)]
enum SaveDiagnosticsOutcome {
    DiagnosticsSaved(DiagnosticsSaved),
    ReferenceNotFound(ReferenceNotFound),
    StorageProblem(StorageProblem),
    OperationIdReused(OperationIdReused),
}

#[derive(SimpleObject, Debug)]
struct DiagnosticsSaved {
    file_name: String,
}

/// 控えと突き合わせる要求。
#[derive(PartialEq)]
struct SaveRequest(String);

#[derive(Debug, Default)]
pub(crate) struct DiagnosticsMutation;

#[Object]
impl DiagnosticsMutation {
    async fn save_diagnostics(
        &self,
        ctx: &Context<'_>,
        input: SaveDiagnosticsInput,
    ) -> Result<SaveDiagnosticsPayload> {
        const PHASE: &str = "diagnostics.save";
        let services = ctx.data::<Services>()?;
        let answered = services.receipts.run(
            Scope::Library,
            &input.operation_id.0,
            SaveRequest(input.draft.0),
            |request| {
                let saved = services.application.save_diagnostics(&request.0)?;
                Ok(Applied {
                    committed: saved.is_some(),
                    value: saved,
                    revision: UNKNOWN_REVISION.to_owned(),
                })
            },
        );
        let (receipt, outcome) = match conclude(input.operation_id, PHASE, answered)? {
            Settled::Answered(Some(file_name), receipt) => (
                receipt,
                SaveDiagnosticsOutcome::DiagnosticsSaved(DiagnosticsSaved { file_name }),
            ),
            Settled::Answered(None, receipt) => (
                receipt,
                SaveDiagnosticsOutcome::ReferenceNotFound(ReferenceNotFound::new(Details::stated(
                    "diagnostics.unknown_draft",
                    Class::Conflict,
                    "見ていた中身はもう使えません。もう一度中身を見てから保存してください。",
                    PHASE,
                )?)),
            ),
            Settled::Reused(p, receipt) => (receipt, SaveDiagnosticsOutcome::OperationIdReused(p)),
            Settled::Expired(..) => return Err(leaseless(PHASE).into()),
            Settled::Failed(e, receipt) => (
                receipt,
                SaveDiagnosticsOutcome::StorageProblem(storage(&e, PHASE)?),
            ),
        };
        Ok(SaveDiagnosticsPayload { receipt, outcome })
    }
}
