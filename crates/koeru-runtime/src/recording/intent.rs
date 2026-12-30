//! 台帳に受領証を残さない意図（録る順、採用、名前、テンポ）の、送り直しの照合。
//!
//! 同じ識別子・同じ要求には同じ受領証を、同じ識別子・違う要求には衝突を返す
//! （`DEC-NWRM7M`）。 テイクの確定は台帳の受領証（`commit_receipts`）が持つので、ここを
//! 通らない。
//!
//! 記録は貸与と同じ寿命。 どの意図も貸与を添えて来るので、開き直したあとの送り直しは
//! 照合の前に失効として断られる。

use std::collections::HashMap;
use std::sync::Mutex;

use koeru_core::db::{OperationId, Revision};
use koeru_core::order::Mode;

use crate::error::RuntimeError;
use crate::runtime::ProjectRuntime;

/// 要求の中身。 同じ識別子で来たものが、同じ要求かを比べる。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Request {
    ChooseOrder(Mode),
    Adopt {
        base: String,
        row: String,
        take: String,
    },
    Rename {
        take: String,
        label: Option<String>,
    },
    SetGuideTempo(i32),
}

/// 意図の結果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Done<T> {
    /// この要求で確定した。
    Committed { value: T, revision: Revision },
    /// 同じ操作の送り直し。 何も書いていない。 `revision` は先に確定したときの版。
    Replayed { revision: Revision },
    /// 同じ識別子で、違う要求が来た。 `revision` は先に処理した操作の版。
    OperationIdReused { revision: Revision },
}

/// 何も書かずに断るか、確定した値。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Attempt<T, R> {
    /// 確定した。
    Done(T),
    /// 断った。 受領証を残さないので、直して同じ識別子で送り直せる。
    Refused(R),
}

/// 確定した意図の記録。
#[derive(Debug, Default)]
pub(super) struct Receipts(Mutex<HashMap<String, (Request, Revision)>>);

impl ProjectRuntime {
    /// 意図を1回だけ実行する。
    ///
    /// 実行のあいだ、ほかの意図を待たせる。 同じ識別子が重なって届いても、2回は走らない。
    /// `run` は書き手を握らずに返すこと——確定した版を、このあと読む。
    ///
    /// # Errors
    ///
    /// `run` が失敗した。 記録を残さないので、同じ識別子で送り直せる。
    pub fn once<T, R, E: From<RuntimeError>>(
        &self,
        operation: &OperationId,
        request: Request,
        run: impl FnOnce() -> Result<Attempt<T, R>, E>,
    ) -> Result<Attempt<Done<T>, R>, E> {
        let mut done = self
            .recording
            .receipts
            .0
            .lock()
            .map_err(|_| RuntimeError::Poisoned)?;
        if let Some((before, revision)) = done.get(operation.as_str()) {
            let revision = *revision;
            return Ok(Attempt::Done(if *before == request {
                Done::Replayed { revision }
            } else {
                Done::OperationIdReused { revision }
            }));
        }
        let value = match run()? {
            Attempt::Done(value) => value,
            Attempt::Refused(r) => return Ok(Attempt::Refused(r)),
        };
        let revision = self.revision()?;
        done.insert(operation.as_str().to_owned(), (request, revision));
        Ok(Attempt::Done(Done::Committed { value, revision }))
    }

    /// 台帳のいまの版。
    ///
    /// # Errors
    ///
    /// 閉じている、台帳を読めない。
    pub fn revision(&self) -> Result<Revision, RuntimeError> {
        Ok(self.writer(self.lease())?.revision()?)
    }
}
