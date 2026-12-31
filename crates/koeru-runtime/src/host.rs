//! 収録の状態を持つ側（移行中は `koeru-app`）で走る意図の、受け渡しの形と控え。
//!
//! 録っている途中かどうかと確認キューは、収録の状態の側にある。 そこを通る意図は
//! trait の口（[`crate::subbank::SubbankHost`] など）で呼ぶ。
//!
//! 同じ `operationId` の送り直しには、先の結果を返す。 控えは起動をまたがない範囲のもので、
//! メモリに置く（[`Scope`]）。 残すのは確定したものだけで、失敗と断りは送り直せば実行し直す。

use std::any::Any;
use std::sync::{Arc, Mutex};

use koeru_core::db::{OperationId, Revision};
use koeru_failure::{Action, Class, Failure, Outcome};

use crate::{ProjectLease, RuntimeError};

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
    /// 意図を処理したあとの版。 受領証の `revision` にそのまま載る。
    pub revision: String,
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
        revision: String,
        committed: bool,
        replayed: bool,
    },
    /// 同じ `operationId` で、違う要求が来た。 `revision` は先の意図のもの。
    OperationIdReused { revision: String },
}

/// 控えの鍵の範囲。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    /// 開いている project の意図。 貸与が生きている間の控えは全部残す。 前の貸与の控えは、
    /// もう引かれないので、次に控えるときに捨てる。
    Lease(ProjectLease),
    /// 貸与を取らない意図（`createProject`、`renameProject` など）。 起動のあいだ残す。
    Library,
}

struct Kept {
    scope: Scope,
    operation: OperationId,
    request: Box<dyn Any + Send>,
    value: Box<dyn Any + Send>,
    revision: String,
}

/// 確定した意図の控え。
///
/// 1つを領域のあいだで分け合う。 `operationId` は意図の種類をまたいで1つなので、別に持つと
/// 使い回しを見落とす。
///
/// 数で忘れない。 同じ値・同じ要求には同じ受領証を返す約束（`OperationId`）で、忘れた意図の
/// 送り直しは黙って2回目として走る。
#[derive(Default)]
pub struct Receipts {
    kept: Mutex<Vec<Kept>>,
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
        scope: Scope,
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
            .find(|k| k.scope == scope && &k.operation == operation)
        {
            let same = found.request.downcast_ref::<R>() == Some(&request);
            return Ok(match found.value.downcast_ref::<T>() {
                Some(value) if same => Answer::Done {
                    value: value.clone(),
                    revision: found.revision.clone(),
                    committed: true,
                    replayed: true,
                },
                _ => Answer::OperationIdReused {
                    revision: found.revision.clone(),
                },
            });
        }
        let applied = apply(&request)?;
        if applied.committed {
            if let Scope::Lease(current) = scope {
                kept.retain(|k| match k.scope {
                    Scope::Lease(lease) => lease == current,
                    Scope::Library => true,
                });
            }
            kept.push(Kept {
                scope,
                operation: operation.clone(),
                request: Box::new(request),
                value: Box::new(applied.value.clone()),
                revision: applied.revision.clone(),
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

#[cfg(test)]
mod tests {
    use super::*;

    /// 走れば数を返して控える。
    fn run(receipts: &Receipts, scope: Scope, operation: &OperationId, n: u32) -> Answer<u32> {
        receipts
            .run(scope, operation, n, |n| {
                Ok(Applied {
                    value: *n,
                    revision: n.to_string(),
                    committed: true,
                })
            })
            .expect("走ること")
    }

    fn replayed(answer: &Answer<u32>) -> bool {
        matches!(answer, Answer::Done { replayed: true, .. })
    }

    #[test]
    fn 貸与が生きている間の控えは数で忘れない() {
        let receipts = Receipts::default();
        let lease = Scope::Lease(ProjectLease::generate());
        let operations: Vec<_> = (0..100).map(|_| OperationId::generate()).collect();
        for (n, operation) in (0_u32..).zip(&operations) {
            assert!(!replayed(&run(&receipts, lease, operation, n)));
        }
        for (n, operation) in (0_u32..).zip(&operations) {
            let again = run(&receipts, lease, operation, n);
            assert!(
                matches!(
                    &again,
                    Answer::Done { value, revision, replayed: true, .. }
                        if *value == n && *revision == n.to_string()
                ),
                "{n} 番目: {again:?}"
            );
        }
    }

    #[test]
    fn 前の貸与の控えは次に控えるときに捨て_ライブラリの控えは残す() {
        let receipts = Receipts::default();
        let old = Scope::Lease(ProjectLease::generate());
        let new = Scope::Lease(ProjectLease::generate());
        let (in_old, in_library) = (OperationId::generate(), OperationId::generate());
        run(&receipts, old, &in_old, 1);
        run(&receipts, Scope::Library, &in_library, 2);
        run(&receipts, new, &OperationId::generate(), 3);

        assert!(!replayed(&run(&receipts, old, &in_old, 1)));
        assert!(replayed(&run(&receipts, Scope::Library, &in_library, 2)));
    }

    #[test]
    fn 確定していない答えは控えず_違う要求は当てない() {
        let receipts = Receipts::default();
        let operation = OperationId::generate();
        let refused = |n: u32| {
            receipts
                .run(Scope::Library, &operation, n, |n| {
                    Ok(Applied {
                        value: *n,
                        revision: "0".to_owned(),
                        committed: false,
                    })
                })
                .expect("走ること")
        };
        assert!(!replayed(&refused(1)));
        assert!(!replayed(&refused(1)));
        run(&receipts, Scope::Library, &operation, 1);
        assert!(matches!(
            run(&receipts, Scope::Library, &operation, 2),
            Answer::OperationIdReused { .. }
        ));
    }
}
