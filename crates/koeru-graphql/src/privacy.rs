//! 同意の読みと、本人の選択（`privacy.graphql`）。
//!
//! 確定を伴う Mutation の書き方の手本。 runtime が返した値を、受領証と outcome に写す。

use async_graphql::{Context, Enum, InputObject, Object, Result, SimpleObject, Union};
use koeru_failure::Outcome;
use koeru_model::consent;
use koeru_runtime::host::{Answer, Applied, Scope};
use koeru_runtime::privacy::{self as store, Choice, ConsentReceipt, PrivacyError};

use crate::Services;
use crate::intent::reused;
use crate::problem::{
    CommitState, Details, MutationReceipt, OperationIdReused, ReusedOperation, StorageProblem,
    Unexpected,
};
use crate::scalars::{DateTime, OperationId, Revision};

/// 失敗したときに、同意の版が分からない（ファイルを読めなかった）。
const UNKNOWN_REVISION: &str = "unknown";

#[derive(Enum, Clone, Copy, Debug, PartialEq, Eq)]
enum ConsentState {
    NotAsked,
    Granted,
    Revoked,
}

impl From<consent::Consent> for ConsentState {
    fn from(c: consent::Consent) -> Self {
        match c {
            consent::Consent::NotAsked => Self::NotAsked,
            consent::Consent::Granted => Self::Granted,
            consent::Consent::Revoked => Self::Revoked,
        }
    }
}

#[derive(Enum, Clone, Copy, Debug, PartialEq, Eq)]
enum ConsentSubject {
    Usage,
    CrashReports,
}

impl From<ConsentSubject> for consent::ConsentSubject {
    fn from(s: ConsentSubject) -> Self {
        match s {
            ConsentSubject::Usage => Self::Usage,
            ConsentSubject::CrashReports => Self::CrashReports,
        }
    }
}

#[derive(SimpleObject, Debug)]
struct PrivacySettings {
    usage: ConsentState,
    crash_reports: ConsentState,
    last_sent_at: Option<DateTime>,
}

impl From<store::PrivacySettings> for PrivacySettings {
    fn from(p: store::PrivacySettings) -> Self {
        Self {
            usage: p.consents.usage.into(),
            crash_reports: p.consents.crash_reports.into(),
            last_sent_at: p.last_sent_at.map(DateTime),
        }
    }
}

#[derive(Debug, Default)]
pub(crate) struct PrivacyQuery;

#[Object]
impl PrivacyQuery {
    async fn privacy(&self, ctx: &Context<'_>) -> Result<PrivacySettings> {
        let settings = ctx
            .data::<Services>()?
            .privacy
            .load()
            .map_err(|e| Unexpected::of(&e, Outcome::NotCommitted, "privacy.load"))?;
        Ok(settings.into())
    }
}

#[derive(InputObject, Debug)]
struct ChoosePrivacyConsentInput {
    operation_id: OperationId,
    subject: ConsentSubject,
    granted: bool,
}

#[derive(SimpleObject, Debug)]
struct ChoosePrivacyConsentPayload {
    receipt: MutationReceipt,
    outcome: ChoosePrivacyConsentOutcome,
}

#[derive(Union, Debug)]
enum ChoosePrivacyConsentOutcome {
    PrivacyConsentChosen(PrivacyConsentChosen),
    StorageProblem(StorageProblem),
    OperationIdReused(OperationIdReused),
}

#[derive(SimpleObject, Debug)]
struct PrivacyConsentChosen {
    privacy: PrivacySettings,
}

#[derive(Debug, Default)]
pub(crate) struct PrivacyMutation;

#[Object]
impl PrivacyMutation {
    async fn choose_privacy_consent(
        &self,
        ctx: &Context<'_>,
        input: ChoosePrivacyConsentInput,
    ) -> Result<ChoosePrivacyConsentPayload> {
        let services = ctx.data::<Services>()?;
        let operation = &input.operation_id.0;
        let choose = || {
            services
                .privacy
                .choose(operation, input.subject.into(), input.granted)
        };
        // 控えには選んだことだけを残す。 送り直しには今の同意を返すので、答えはファイルから引く。
        let mut chosen = None;
        let answered = services.receipts.run(
            Scope::Library,
            operation,
            ConsentRequest(input.subject, input.granted),
            |_| {
                let choice = choose();
                let revision = match &choice {
                    Ok(Choice::Chosen { receipt, .. } | Choice::Replayed { receipt, .. }) => {
                        Some(receipt.revision.to_string())
                    }
                    Ok(Choice::OperationIdReused { .. }) | Err(_) => None,
                };
                chosen = Some(choice);
                Ok(Applied {
                    value: (),
                    committed: revision.is_some(),
                    revision: revision.unwrap_or_else(|| UNKNOWN_REVISION.to_owned()),
                })
            },
        );
        match answered {
            Ok(Answer::OperationIdReused { revision }) => {
                let (problem, receipt) = reused(input.operation_id, revision, "privacy.choose")?;
                Ok(ChoosePrivacyConsentPayload {
                    receipt,
                    outcome: ChoosePrivacyConsentOutcome::OperationIdReused(problem),
                })
            }
            Ok(_) => {
                let chosen = chosen.unwrap_or_else(choose);
                Ok(payload(input.operation_id, chosen)?)
            }
            Err(e) => Err(Unexpected::of(&e, e.outcome, "privacy.choose").into()),
        }
    }
}

/// 控えと突き合わせる要求。
#[derive(PartialEq)]
struct ConsentRequest(ConsentSubject, bool);

fn payload(
    operation_id: OperationId,
    chosen: std::result::Result<Choice, PrivacyError>,
) -> std::result::Result<ChoosePrivacyConsentPayload, Unexpected> {
    let committed = |receipt: ConsentReceipt, replayed| MutationReceipt {
        operation_id: OperationId(receipt.operation),
        commit: CommitState::Committed,
        revision: Revision(receipt.revision.to_string()),
        replayed,
    };
    let done = |settings: store::PrivacySettings| {
        ChoosePrivacyConsentOutcome::PrivacyConsentChosen(PrivacyConsentChosen {
            privacy: settings.into(),
        })
    };
    Ok(match chosen {
        Ok(Choice::Chosen { settings, receipt }) => ChoosePrivacyConsentPayload {
            receipt: committed(receipt, false),
            outcome: done(settings),
        },
        Ok(Choice::Replayed { settings, receipt }) => ChoosePrivacyConsentPayload {
            receipt: committed(receipt, true),
            outcome: done(settings),
        },
        // 受領証は先に処理した操作のもの。 この要求は何も書いていないので、失敗の側の
        // 確定の状態は受領証と食い違う。
        Ok(Choice::OperationIdReused { receipt }) => ChoosePrivacyConsentPayload {
            receipt: committed(receipt, true),
            outcome: ChoosePrivacyConsentOutcome::OperationIdReused(OperationIdReused::new(
                Details::expected(&ReusedOperation, Outcome::NotCommitted, "privacy.choose")?,
                operation_id,
            )),
        },
        // どの失敗でも、ファイルは前の同意のまま残る（`PrivacyStore::choose`）。
        Err(e) => ChoosePrivacyConsentPayload {
            receipt: MutationReceipt {
                operation_id,
                commit: CommitState::NotCommitted,
                revision: Revision(
                    e.revision()
                        .map_or_else(|| UNKNOWN_REVISION.to_owned(), ToString::to_string),
                ),
                replayed: false,
            },
            outcome: ChoosePrivacyConsentOutcome::StorageProblem(StorageProblem::new(
                Details::expected(&e, Outcome::NotCommitted, "privacy.choose")?,
            )),
        },
    })
}
