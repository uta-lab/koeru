//! 収録の状態を持つ側（移行中は `koeru-app`）で走る意図の、受け渡しの形と控え。
//!
//! 録っている途中かどうかと確認キューは、収録の状態の側にある。 そこを通る意図は
//! trait の口（[`crate::subbank::SubbankHost`] など）で呼ぶ。
//!
//! 同じ `operationId` の送り直しには、先の結果を返す。 控えは貸与ごとで、貸与は起動を
//! またがないので、メモリに置けば足りる。 残すのは確定したものだけで、失敗と断りは
//! 送り直せば実行し直す。

use std::any::Any;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use koeru_core::db::{OperationId, Revision};
use koeru_failure::{Action, Class, Failure, Outcome};

use crate::{ProjectLease, RuntimeError};

/// 控えの数。 超えたら古いものから忘れる。
const KEPT: usize = 64;

/// 持つ側で走った意図の失敗。 持つ側の失敗の型はここから見えないので、値に写して渡す。
#[derive(Debug, Clone)]
pub struct HostFailure {
    pub code: &'static str,
    pub class: Class,
    pub action: Action,
    /// 持つ側が知っている確定の状態。
    pub outcome: Outcome,
    /// 元の失敗。 文はこれのものをそのまま出し、ここでは作らない（`DEC-F4THVT`）。
    source: Arc<dyn std::error::Error + Send + Sync>,
}

impl HostFailure {
    /// 層の失敗を写す。
    #[must_use]
    pub fn of<E>(e: E, outcome: Outcome) -> Self
    where
        E: Failure + std::error::Error + Send + Sync + 'static,
    {
        Self {
            code: e.code(),
            class: e.class(),
            action: e.action(),
            outcome,
            source: Arc::new(e),
        }
    }
}

impl std::fmt::Display for HostFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Display::fmt(&self.source, f)
    }
}

impl std::error::Error for HostFailure {}

impl Failure for HostFailure {
    fn code(&self) -> &'static str {
        self.code
    }

    fn class(&self) -> Class {
        self.class
    }

    fn action(&self) -> Action {
        self.action
    }
}

impl From<RuntimeError> for HostFailure {
    fn from(e: RuntimeError) -> Self {
        Self::of(e, Outcome::NotStarted)
    }
}

/// 持つ側が返す答え。
#[derive(Debug, Clone)]
pub struct Applied<T> {
    pub value: T,
    /// 意図を処理したあとの版。
    pub revision: Revision,
    /// 台帳かファイルへ何か書いたか。 書いたものだけを控える。
    pub committed: bool,
}

/// 画面が読んでいた版を添える意図の答え。
#[derive(Debug, Clone)]
pub enum Based<T> {
    /// 版が進んでいたので、当てなかった。
    Stale {
        expected: String,
        actual: Revision,
    },
    Ran(T),
}

/// 控えを通した答え。
#[derive(Debug, Clone)]
pub enum Answer<T> {
    Done {
        value: T,
        revision: Revision,
        committed: bool,
        replayed: bool,
    },
    /// 同じ `operationId` で、違う要求が来た。 `revision` は先の意図のもの。
    OperationIdReused { revision: Revision },
}

struct Kept {
    lease: ProjectLease,
    operation: OperationId,
    request: Box<dyn Any + Send>,
    value: Box<dyn Any + Send>,
    revision: Revision,
}

/// 確定した意図の控え。
///
/// 1つを枠と配布で分け合う。 `operationId` は意図の種類をまたいで1つなので、別に持つと
/// 使い回しを見落とす。
#[derive(Default)]
pub struct Receipts {
    kept: Mutex<VecDeque<Kept>>,
}

impl std::fmt::Debug for Receipts {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // 要求には本人の書いた文字列が入る。
        f.debug_struct("Receipts").finish_non_exhaustive()
    }
}

impl Receipts {
    /// 控えがあれば返し、無ければ `apply` を走らせて控える。
    ///
    /// 走らせるあいだ控えの鍵を持つ。 同じ意図が重なって届いても、2度は走らない。
    ///
    /// # Errors
    ///
    /// `apply` の失敗。 控えの鍵が壊れている。
    pub fn run<R, T>(
        &self,
        lease: ProjectLease,
        operation: &OperationId,
        request: R,
        apply: impl FnOnce(&R) -> Result<Applied<T>, HostFailure>,
    ) -> Result<Answer<T>, HostFailure>
    where
        R: PartialEq + Send + 'static,
        T: Clone + Send + 'static,
    {
        let mut kept = self.kept.lock().map_err(|_| RuntimeError::Poisoned)?;
        if let Some(found) = kept
            .iter()
            .find(|k| k.lease == lease && &k.operation == operation)
        {
            let same = found.request.downcast_ref::<R>() == Some(&request);
            return Ok(match found.value.downcast_ref::<T>() {
                Some(value) if same => Answer::Done {
                    value: value.clone(),
                    revision: found.revision,
                    committed: true,
                    replayed: true,
                },
                _ => Answer::OperationIdReused {
                    revision: found.revision,
                },
            });
        }
        let applied = apply(&request)?;
        if applied.committed {
            if kept.len() == KEPT {
                kept.pop_front();
            }
            kept.push_back(Kept {
                lease,
                operation: operation.clone(),
                request: Box::new(request),
                value: Box::new(applied.value.clone()),
                revision: applied.revision,
            });
        }
        Ok(Answer::Done {
            value: applied.value,
            revision: applied.revision,
            committed: applied.committed,
            replayed: false,
        })
    }
}
