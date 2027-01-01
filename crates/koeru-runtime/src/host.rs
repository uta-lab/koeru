//! 収録の状態を持つ側（移行中は `koeru-app`）で走る意図の、受け渡しの形と控え。
//!
//! 録っている途中かどうかと確認キューは、収録の状態の側にある。 そこを通る意図は
//! trait の口（[`crate::subbank::SubbankHost`] など）で呼ぶ。
//!
//! 同じ `operationId` の送り直しには、先の結果を返す。 控えはメモリに置き、起動をまたがない。
//! 起動し直すと貸与が変わるので、前の要求はそのままでは届かない。 版を添える意図は、作り直して
//! 送っても古い版として断られる。 残すのは確定したものだけで、確定していない失敗と断りは、
//! 送り直せば実行し直す。

use std::any::Any;
use std::convert::Infallible;
use std::sync::{Arc, Condvar, Mutex, PoisonError};

use koeru_core::db::{Ledger, OperationId, Revision};
use koeru_failure::{Action, Class, Failure, Outcome};

use crate::{ProjectLease, RuntimeError};

/// 持つ側で走った意図の失敗。 持つ側の失敗の型はここから見えないので、値に写して渡す。
#[derive(Clone)]
pub struct HostFailure {
    pub code: &'static str,
    pub class: Class,
    pub action: Action,
    /// 持つ側が知っている確定の状態。
    pub outcome: Outcome,
    /// 失敗したあとの版。 読めなければ `None`。
    pub revision: Option<String>,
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
            revision: None,
            source: Arc::new(e),
        }
    }

    /// 失敗したあとの版を添える。
    #[must_use]
    pub fn at(mut self, revision: Option<String>) -> Self {
        self.revision = revision;
        self
    }
}

/// 元の失敗は出さない。 manifest の構文の誤りは、音源名の入った全文を抱えている。
impl std::fmt::Debug for HostFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HostFailure")
            .field("code", &self.code)
            .field("class", &self.class)
            .field("action", &self.action)
            .field("outcome", &self.outcome)
            .field("revision", &self.revision)
            .finish_non_exhaustive()
    }
}

impl std::fmt::Display for HostFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Display::fmt(&self.source, f)
    }
}

impl std::error::Error for HostFailure {
    /// 文は元の失敗のものなので、その下から始める。
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        self.source.source()
    }
}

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

    fn outcome(&self) -> Outcome {
        self.outcome
    }
}

impl From<RuntimeError> for HostFailure {
    fn from(e: RuntimeError) -> Self {
        Self::of(e, Outcome::NotStarted)
    }
}

/// 版が分からない。 貸与が切れている、台帳を読めない、まだ project が無い。
pub const UNKNOWN_REVISION: &str = "unknown";

/// 持つ側が返す答え。
#[derive(Debug, Clone)]
pub struct Applied<T> {
    pub value: T,
    /// 意図を処理したあとの版。 受領証の `revision` にそのまま載る。
    pub revision: String,
    /// 台帳かファイルへ何か書いたか。 書いたものだけを控える。
    pub committed: bool,
}

impl<T> Applied<T> {
    pub fn map<U>(self, f: impl FnOnce(T) -> U) -> Applied<U> {
        Applied {
            value: f(self.value),
            revision: self.revision,
            committed: self.committed,
        }
    }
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

impl<T> Based<T> {
    pub fn map<U>(self, f: impl FnOnce(T) -> U) -> Based<U> {
        match self {
            Self::Stale { expected, actual } => Based::Stale { expected, actual },
            Self::Ran(value) => Based::Ran(f(value)),
        }
    }
}

/// 台帳へ当てて、当てたあとの版を読む。
///
/// `ledger` は書き手の鍵を握ったまま渡す。 収録の状態の鍵の外にも台帳の書き手はいて（曲の
/// 取り込みなど）、途中で手放すと、よその書き込みを自分のものと数える。
///
/// # Errors
///
/// 台帳を読めない、`run` が落ちた。 `run` が台帳へ書いたあとで落ちたら、確定したと言う。
pub fn write<T, D, E>(
    ledger: &mut Ledger,
    run: impl FnOnce(&mut Ledger) -> Result<Result<T, D>, E>,
) -> Result<Applied<Result<T, D>>, HostFailure>
where
    E: Failure + Send + Sync + 'static,
{
    let before = ledger
        .revision()
        .map_err(|e| HostFailure::of(e, Outcome::NotStarted))?;
    let ran = run(ledger);
    let after = ledger.revision();
    match (ran, after) {
        (Ok(value), Ok(after)) => Ok(Applied {
            committed: value.is_ok() && after != before,
            value,
            revision: after.to_string(),
        }),
        // 受け入れたものは、もう台帳に入っている。
        (Ok(value), Err(e)) => Err(HostFailure::of(
            e,
            if value.is_ok() {
                Outcome::Committed
            } else {
                Outcome::NotCommitted
            },
        )),
        (Err(e), after) => {
            let outcome = match &after {
                Ok(after) if *after != before => Outcome::Committed,
                Ok(_) => Outcome::NotCommitted,
                Err(_) => e.class().outcome(),
            };
            Err(HostFailure::of(e, outcome).at(after.ok().map(|r| r.to_string())))
        }
    }
}

/// 画面が読んだ版のままなら [`write`] する。 `base` が `None` なら比べない。
///
/// 比べてから当てるまで、書き手の鍵を手放さない。 あいだによその書き込みが入ると、古い版を
/// 見て決めた意図が当たる。
///
/// # Errors
///
/// [`write`] と同じ。
pub fn write_based<T, D, E>(
    ledger: &mut Ledger,
    base: Option<&str>,
    run: impl FnOnce(&mut Ledger) -> Result<Result<T, D>, E>,
) -> Result<Applied<Based<Result<T, D>>>, HostFailure>
where
    E: Failure + Send + Sync + 'static,
{
    if let Some(base) = base {
        let now = ledger
            .revision()
            .map_err(|e| HostFailure::of(e, Outcome::NotStarted))?;
        if base != now.to_string() {
            return Ok(Applied {
                value: Based::Stale {
                    expected: base.to_owned(),
                    actual: now,
                },
                revision: now.to_string(),
                committed: false,
            });
        }
    }
    Ok(write(ledger, run)?.map(Based::Ran))
}

/// 断りを値で返さない意図を [`write`] する。 `run` の失敗がそのまま断りになる。
///
/// # Errors
///
/// [`write`] と同じ。
pub fn commit<T, E>(
    ledger: &mut Ledger,
    run: impl FnOnce(&mut Ledger) -> Result<T, E>,
) -> Result<Applied<T>, HostFailure>
where
    E: Failure + Send + Sync + 'static,
{
    Ok(write(ledger, |l| run(l).map(accepted))?.map(|Ok(value)| value))
}

/// 断りを値で返さない意図を [`write_based`] する。
///
/// # Errors
///
/// [`write`] と同じ。
pub fn commit_based<T, E>(
    ledger: &mut Ledger,
    base: Option<&str>,
    run: impl FnOnce(&mut Ledger) -> Result<T, E>,
) -> Result<Applied<Based<T>>, HostFailure>
where
    E: Failure + Send + Sync + 'static,
{
    Ok(write_based(ledger, base, |l| run(l).map(accepted))?
        .map(|based| based.map(|Ok(value)| value)))
}

const fn accepted<T>(value: T) -> Result<T, Infallible> {
    Ok(value)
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
    /// 確定したあとで失敗した。 送り直しても同じ失敗を返す。 実行し直すと2回当たる。
    Failed {
        failure: HostFailure,
        replayed: bool,
    },
    /// 同じ `operationId` で、違う要求が来た。 `revision` は先の意図のもの。
    OperationIdReused { revision: Option<String> },
}

/// 意図の宛先。 要求の一部で、同じ `operationId` でも宛先が違えば違う要求になる。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    /// 開いている project の意図。
    Lease(ProjectLease),
    /// 貸与を取らない意図（`createProject`、`renameProject` など）。
    Library,
}

enum Settled {
    Done {
        value: Box<dyn Any + Send>,
        revision: String,
    },
    Failed(HostFailure),
}

struct Kept {
    scope: Scope,
    operation: OperationId,
    request: Box<dyn Any + Send>,
    settled: Settled,
}

impl Kept {
    /// 送り直しへの答え。
    fn answer<R, T>(&self, scope: Scope, request: &R) -> Answer<T>
    where
        R: PartialEq + 'static,
        T: Clone + 'static,
    {
        let same = self.scope == scope && self.request.downcast_ref::<R>() == Some(request);
        let revision = match &self.settled {
            Settled::Failed(failure) if same => {
                return Answer::Failed {
                    failure: failure.clone(),
                    replayed: true,
                };
            }
            Settled::Failed(failure) => failure.revision.clone(),
            Settled::Done { value, revision } => {
                if let Some(value) = value.downcast_ref::<T>()
                    && same
                {
                    return Answer::Done {
                        value: value.clone(),
                        revision: revision.clone(),
                        committed: true,
                        replayed: true,
                    };
                }
                Some(revision.clone())
            }
        };
        Answer::OperationIdReused { revision }
    }
}

/// 確定した意図の控え。
///
/// 1つを領域のあいだで分け合う。 `operationId` は意図の種類をまたいで1つなので、別に持つと
/// 使い回しを見落とす。
///
/// 起動のあいだ忘れない。 同じ値・同じ要求には同じ受領証を返す約束（`OperationId`）で、忘れた
/// 意図の送り直しは黙って2回目として走る。 増えるのは本人が操作した回数だけ。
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
    running: Vec<OperationId>,
    /// 走行中の同じ意図を待っている数。 試験が順を決めるのに使う。
    #[cfg(test)]
    waiting: usize,
}

/// 走行中の印。 `apply` が失敗しても panic しても、落とすときに外して待つ側を起こす。
struct Running<'a> {
    receipts: &'a Receipts,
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
        state.running.retain(|o| o != self.operation);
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
    /// 確定していない `apply` の失敗。 控えの鍵が壊れている。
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
        if state.running.contains(operation) {
            #[cfg(test)]
            {
                state.waiting += 1;
            }
            state = self
                .finished
                .wait_while(state, |s| s.running.contains(operation))
                .map_err(|_| RuntimeError::Poisoned)?;
        }
        if let Some(found) = state.kept.iter().find(|k| &k.operation == operation) {
            return Ok(found.answer(scope, &request));
        }
        state.running.push(operation.clone());
        drop(state);
        // 印を外すのは控えたあと。 逆にすると、起きた側が控えを見つけられず、もう1度走る。
        let _running = Running {
            receipts: self,
            operation,
        };
        let applied = apply(&request);
        let settled = match &applied {
            Ok(done) if done.committed => Some(Settled::Done {
                value: Box::new(done.value.clone()),
                revision: done.revision.clone(),
            }),
            Err(e) if e.outcome == Outcome::Committed => Some(Settled::Failed(e.clone())),
            _ => None,
        };
        if let Some(settled) = settled {
            let mut state = self.state.lock().map_err(|_| RuntimeError::Poisoned)?;
            state.kept.push(Kept {
                scope,
                operation: operation.clone(),
                request: Box::new(request),
                settled,
            });
        }
        match applied {
            Ok(done) => Ok(Answer::Done {
                value: done.value,
                revision: done.revision,
                committed: done.committed,
                replayed: false,
            }),
            Err(failure) if failure.outcome == Outcome::Committed => Ok(Answer::Failed {
                failure,
                replayed: false,
            }),
            Err(e) => Err(e),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::panic::{AssertUnwindSafe, catch_unwind};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    use koeru_core::db::LedgerError;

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

    #[test]
    fn 失敗の_debug_は元の失敗の中身を出さない() {
        /// 読めなかった入力を抱える失敗。 `toml_edit` の構文の誤りがこの形。
        #[derive(Debug, thiserror::Error)]
        #[error("読めない")]
        struct Holds(#[allow(dead_code, reason = "`Debug` だけが読む")] &'static str);
        impl Failure for Holds {
            fn code(&self) -> &'static str {
                "test.holds"
            }
            fn class(&self) -> Class {
                Class::Corrupt
            }
        }

        let shown = format!(
            "{:?}",
            HostFailure::of(Holds("秘密"), Outcome::NotCommitted)
        );
        assert!(!shown.contains("秘密"), "{shown}");
        assert!(shown.contains("test.holds"), "{shown}");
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
    fn 宛先が違えば_同じ識別子でも違う要求になる() {
        let receipts = Receipts::default();
        let old = Scope::Lease(ProjectLease::generate());
        let operation = OperationId::generate();
        run(&receipts, old, &operation, 1);
        for other in [Scope::Lease(ProjectLease::generate()), Scope::Library] {
            let answer = run(&receipts, other, &operation, 1);
            assert!(
                matches!(&answer, Answer::OperationIdReused { revision } if revision.as_deref() == Some("1")),
                "{answer:?}"
            );
        }
        assert!(replayed(&run(&receipts, old, &operation, 1)));
    }

    #[test]
    fn 確定したあとの失敗は控え_送り直しても走らせない() {
        let receipts = Receipts::default();
        let operation = OperationId::generate();
        let mut applies = 0;
        let mut fail = |n: u32| {
            receipts
                .run(Scope::Library, &operation, n, |_| {
                    applies += 1;
                    let failure = HostFailure::of(LedgerError::UnknownSubbank, Outcome::Committed);
                    Err::<Applied<u32>, _>(failure.at(Some("7".to_owned())))
                })
                .expect("控えること")
        };
        let kept = |answer: &Answer<u32>, again: bool| {
            matches!(
                answer,
                Answer::Failed { failure, replayed }
                    if *replayed == again && failure.revision.as_deref() == Some("7")
            )
        };
        assert!(kept(&fail(1), false));
        assert!(kept(&fail(1), true));
        assert!(matches!(
            fail(2),
            Answer::OperationIdReused { revision: Some(r) } if r == "7"
        ));
        assert_eq!(applies, 1);
    }

    #[test]
    fn 確定していない失敗は控えず_送り直せば走る() {
        let receipts = Receipts::default();
        let operation = OperationId::generate();
        let failed = receipts.run(Scope::Library, &operation, 1_u32, |_| {
            Err::<Applied<u32>, _>(HostFailure::of(
                LedgerError::UnknownSubbank,
                Outcome::NotCommitted,
            ))
        });
        assert!(failed.is_err());
        assert!(!replayed(&run(&receipts, Scope::Library, &operation, 1)));
    }

    fn ledger() -> Ledger {
        Ledger::open_in_memory().expect("開けること")
    }

    /// 台帳の版を進める。
    fn touch(ledger: &mut Ledger) {
        let list = koeru_core::reclist::generate_single(koeru_core::inventory::UnitSet::Core, 3)
            .expect("作れること");
        ledger.install_reclist(&list, 60).expect("書けること");
    }

    #[test]
    fn 受け入れて_版も進んだものだけを_確定と数える() {
        let mut ledger = ledger();
        let mut committed = |touches: bool, answer: Result<(), ()>| {
            write(&mut ledger, |l| {
                if touches {
                    touch(l);
                }
                Ok::<_, LedgerError>(answer)
            })
            .expect("読めること")
            .committed
        };
        assert!(committed(true, Ok(())));
        assert!(!committed(false, Ok(())));
        assert!(!committed(false, Err(())));
        assert!(!committed(true, Err(())));
    }

    #[test]
    fn 書いたあとで落ちたら_確定したと言い_版を添える() {
        let mut ledger = ledger();
        let mut fail = |touches: bool| {
            write(&mut ledger, |l| {
                if touches {
                    touch(l);
                }
                Err::<Result<(), ()>, _>(LedgerError::UnknownSubbank)
            })
            .expect_err("落ちること")
        };
        assert_eq!(fail(false).outcome, Outcome::NotCommitted);
        let after = fail(true);
        assert_eq!(after.outcome, Outcome::Committed);
        let now = ledger.revision().expect("読めること").to_string();
        assert_eq!(after.revision, Some(now));
    }

    #[test]
    fn 当てたあとの版を読めなくても_受け入れたものは確定と言う() {
        use diesel::{Connection as _, RunQueryDsl as _};
        for (answer, outcome) in [
            (Ok(()), Outcome::Committed),
            (Err(()), Outcome::NotCommitted),
        ] {
            let path = std::env::temp_dir().join(format!(
                "koeru-host-write-{}.db",
                OperationId::generate().as_str()
            ));
            let mut ledger = Ledger::open(&path).expect("開けること");
            let failed = write(&mut ledger, |_| {
                let url = path.to_str().expect("UTF-8 であること");
                let mut raw = diesel::SqliteConnection::establish(url).expect("開けること");
                diesel::sql_query("DROP TABLE project_revision")
                    .execute(&mut raw)
                    .expect("消せること");
                Ok::<_, LedgerError>(answer)
            })
            .expect_err("版を読めないこと");
            assert_eq!(failed.outcome, outcome);
            let _ = std::fs::remove_file(&path);
        }
    }

    #[test]
    fn 読んでいた版が古ければ_当てずに返す() {
        let mut ledger = ledger();
        let read = ledger.revision().expect("読めること").to_string();
        touch(&mut ledger);
        let mut ran = false;
        let stale = write_based(&mut ledger, Some(&read), |_| {
            ran = true;
            Ok::<_, LedgerError>(Ok::<(), ()>(()))
        })
        .expect("読めること");
        assert!(!ran);
        assert!(!stale.committed);
        let now = ledger.revision().expect("読めること");
        assert_eq!(stale.revision, now.to_string());
        assert!(matches!(
            stale.value,
            Based::Stale { expected, actual } if expected == read && actual == now
        ));
        for base in [Some(now.to_string()), None] {
            let ran = write_based(&mut ledger, base.as_deref(), |_| {
                Ok::<_, LedgerError>(Ok::<(), ()>(()))
            })
            .expect("読めること");
            assert!(matches!(ran.value, Based::Ran(Ok(()))));
        }
    }

    #[test]
    fn 写した失敗からも_元の原因を辿れる() {
        use std::error::Error as _;
        let io = std::io::Error::other("試験が起こす失敗");
        let failed = HostFailure::of(crate::subbank::SubbankError::Io(io), Outcome::NotStarted);
        assert_eq!(failed.code, "subbank.io");
        let source = failed.source().expect("原因があること");
        assert!(source.is::<std::io::Error>(), "{source:?}");
    }
}
