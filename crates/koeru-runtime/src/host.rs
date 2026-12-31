//! 収録の状態を持つ側（移行中は `koeru-app`）で走る意図の、受け渡しの形と控え。
//!
//! 録っている途中かどうかと確認キューは、収録の状態の側にある。 そこを通る意図は
//! trait の口（[`crate::subbank::SubbankHost`] など）で呼ぶ。
//!
//! 同じ `operationId` の送り直しには、先の結果を返す。 控えは起動をまたがない範囲のもので、
//! メモリに置く（[`Scope`]）。 残すのは確定したものだけで、失敗と断りは送り直せば実行し直す。

use std::any::Any;
use std::sync::{Arc, Condvar, Mutex, PoisonError};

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
    state: Mutex<State>,
    /// 走行中の意図が1つ終わった。
    finished: Condvar,
}

#[derive(Default)]
struct State {
    kept: Vec<Kept>,
    /// いま `apply` が走っている意図。
    running: Vec<(Scope, OperationId)>,
    /// 初めて見た順の貸与。 後ろほど新しい。
    leases: Vec<ProjectLease>,
    /// 走行中の同じ意図を待っている数。 試験が順を決めるのに使う。
    #[cfg(test)]
    waiting: usize,
}

impl State {
    fn is_running(&self, scope: Scope, operation: &OperationId) -> bool {
        self.running
            .iter()
            .any(|(s, o)| *s == scope && o == operation)
    }

    /// `current` より前の貸与の控えを捨てる。 後の貸与のものは残す。 長い意図は、開き直した
    /// あとに終わることがある。
    fn forget_before(&mut self, current: ProjectLease) {
        let leases = &self.leases;
        let order = |lease: ProjectLease| leases.iter().position(|l| *l == lease);
        let from = order(current);
        self.kept.retain(|k| match k.scope {
            Scope::Lease(lease) => order(lease) >= from,
            Scope::Library => true,
        });
    }
}

/// 走行中の印。 `apply` が失敗しても panic しても、落とすときに外して待つ側を起こす。
struct Running<'a> {
    receipts: &'a Receipts,
    scope: Scope,
    operation: &'a OperationId,
}

impl Drop for Running<'_> {
    fn drop(&mut self) {
        // ここで panic すると巻き戻し中に落ちるので、毒されていても外す。
        let mut state = self
            .receipts
            .state
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        state
            .running
            .retain(|(s, o)| !(*s == self.scope && o == self.operation));
        drop(state);
        self.receipts.finished.notify_all();
    }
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
    /// 同じ意図が重なって届いたら、後のものは先のものが終わるまで待つ。 先のものが確定して
    /// いれば控えを返し、していなければ自分が走る。 違う意図は待たせない。 `apply` のあいだ
    /// 控えの鍵は持たないので、数秒かかる意図がほかを止めない。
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
        let mut state = self.state.lock().map_err(|_| RuntimeError::Poisoned)?;
        if let Scope::Lease(lease) = scope
            && !state.leases.contains(&lease)
        {
            state.leases.push(lease);
        }
        if state.is_running(scope, operation) {
            #[cfg(test)]
            {
                state.waiting += 1;
            }
            state = self
                .finished
                .wait_while(state, |s| s.is_running(scope, operation))
                .map_err(|_| RuntimeError::Poisoned)?;
        }
        if let Some(found) = state
            .kept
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
        state.running.push((scope, operation.clone()));
        drop(state);
        // 印を外すのは控えたあと。 逆にすると、起きた側が控えを見つけられず、もう1度走る。
        let _running = Running {
            receipts: self,
            scope,
            operation,
        };
        let applied = apply(&request)?;
        if applied.committed {
            let mut state = self.state.lock().map_err(|_| RuntimeError::Poisoned)?;
            if let Scope::Lease(current) = scope {
                state.forget_before(current);
            }
            state.kept.push(Kept {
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
    use std::panic::{AssertUnwindSafe, catch_unwind};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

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

    /// 順は channel で決める。 この上限は、直しが外れたときに止まらず落ちるためのもの。
    const HANG: Duration = Duration::from_secs(10);

    fn committed(n: u32) -> Result<Applied<u32>, HostFailure> {
        Ok(Applied {
            value: n,
            revision: n.to_string(),
            committed: true,
        })
    }

    #[test]
    fn 走っている意図は_違う意図を待たせない() {
        let receipts = Receipts::default();
        let (entered, first_entered) = mpsc::channel();
        let (finished, second_finished) = mpsc::channel();
        std::thread::scope(|s| {
            s.spawn(|| {
                // 受け口は共有できないので、この側へ移す。
                let second_finished = second_finished;
                receipts.run(Scope::Library, &OperationId::generate(), 1_u32, |&n| {
                    entered.send(()).expect("送れること");
                    second_finished
                        .recv_timeout(HANG)
                        .expect("2つ目が、1つ目の途中で終わること");
                    committed(n)
                })
            });
            first_entered.recv().expect("受けられること");
            run(&receipts, Scope::Library, &OperationId::generate(), 2);
            finished.send(()).expect("送れること");
        });
    }

    #[test]
    fn 同じ意図が重なっても_走るのは1回で_後のものは控えを受ける() {
        let receipts = Receipts::default();
        let operation = OperationId::generate();
        let applies = AtomicUsize::new(0);
        let (entered, first_entered) = mpsc::channel();
        let (release, released) = mpsc::channel();
        let second = std::thread::scope(|s| {
            s.spawn(|| {
                let released = released;
                receipts.run(Scope::Library, &operation, 1_u32, |&n| {
                    applies.fetch_add(1, Ordering::SeqCst);
                    entered.send(()).expect("送れること");
                    released.recv_timeout(HANG).expect("放されること");
                    committed(n)
                })
            });
            first_entered.recv().expect("受けられること");
            let second = s.spawn(|| {
                receipts.run(Scope::Library, &operation, 1_u32, |&n| {
                    applies.fetch_add(1, Ordering::SeqCst);
                    committed(n)
                })
            });
            // 2つ目が待ちに入るか、走ってしまうまで。
            let until = Instant::now() + HANG;
            while receipts.state.lock().expect("毒されていないこと").waiting == 0
                && applies.load(Ordering::SeqCst) < 2
                && Instant::now() < until
            {
                std::thread::yield_now();
            }
            release.send(()).expect("送れること");
            second.join().expect("終わること")
        });
        assert_eq!(applies.load(Ordering::SeqCst), 1);
        assert!(replayed(&second.expect("走ること")));
    }

    #[test]
    fn 走りが_panic_しても_ほかの意図と送り直しは走る() {
        let receipts = Receipts::default();
        let operation = OperationId::generate();
        let panicked = catch_unwind(AssertUnwindSafe(|| {
            receipts.run(
                Scope::Library,
                &operation,
                1_u32,
                |_| -> Result<Applied<u32>, HostFailure> { panic!("試験が起こす panic") },
            )
        }));
        assert!(panicked.is_err());
        // 印が残っていると、次の送り直しは返ってこない。
        assert!(
            receipts
                .state
                .lock()
                .expect("毒されていないこと")
                .running
                .is_empty()
        );
        assert!(!replayed(&run(
            &receipts,
            Scope::Library,
            &OperationId::generate(),
            2
        )));
        assert!(!replayed(&run(&receipts, Scope::Library, &operation, 1)));
    }

    #[test]
    fn 開き直したあとに終わった古い貸与の意図は_新しい貸与の控えを捨てない() {
        let receipts = Receipts::default();
        let old = Scope::Lease(ProjectLease::generate());
        let new = Scope::Lease(ProjectLease::generate());
        let in_new = OperationId::generate();
        receipts
            .run(old, &OperationId::generate(), 1_u32, |&n| {
                run(&receipts, new, &in_new, 2);
                committed(n)
            })
            .expect("走ること");
        assert!(replayed(&run(&receipts, new, &in_new, 2)));
    }
}
