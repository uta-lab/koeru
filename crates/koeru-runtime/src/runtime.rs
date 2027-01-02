//! project の実行時（[`ProjectRuntime`]）。 単一の書き手と、読み手接続の
//! プールを持つ。
//!
//! **第二の `Studio` にしない**（`docs/reports/architecture/03-task-dag.md` の
//! T05 Architecture contract）。 ここが持つのは貸与・書き手・読み手プールと、
//! 貸与と同じ寿命の写し（[`crate::recording`] の `Held`）だけで、重い DSP・native の
//! 待ち・GraphQL / Tauri の処理は持たない（`DEC-PN82FW` の実行域の表）。

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, Weak};

use koeru_core::capture;
use koeru_core::db::{CaptureId, IntentState, Ledger, LedgerReader, Revision};
use koeru_core::project::ProjectDir;
use koeru_failure::Outcome;

use crate::error::RuntimeError;
use crate::feed::{Feed, Seen, Watch};
use crate::lease::ProjectLease;
use crate::session::ProjectReadSession;
use crate::time::now_rfc3339;

/// 読み手接続のプールの上限。
///
/// **仮の数。** GraphQL の並行 query が実際に何本重なるかを実測していない
/// （T05 の「メモリ予算に触るものは実装着手前に数値を積み直す」対象。
/// `meta/knowledge/questions/` へ論点を積む前段として、ここでは小さく倒してある）。
const READER_POOL_CAP: usize = 2;

/// 版の変化を何件まで持つか。 1件は数十バイト。
///
/// **仮の数。** テイクの確定1回で十数件進むので、数回ぶんを見込んだ。 足りなくても
/// 欠けとして届き、読み直せば済む。
const WATCHED_REVISIONS: usize = 256;

/// project の実行時。
///
/// **`Arc` で配る。** [`ProjectReadSession`] が弱参照（[`Weak`]）で握り、
/// 読み終えた読み手をプールへ返すときに、この実行時がまだ生きているかを
/// 安全に判定する（生きていなければ、返さずにその読み手を drop する）。
pub struct ProjectRuntime {
    dir: ProjectDir,
    lease: ProjectLease,
    /// 開いたときの検証の結果（`koeru_core::capture::verify`）。 台帳には無い
    /// 値なので、書き手が版として持たず、開いた瞬間の不変な値として持ち回す
    /// （`DEC-J1GMM7`。免れない不変の `Arc` は台帳に無いものだけに限ると決めた）。
    open_report: Arc<capture::Report>,
    writer: Mutex<Writer>,
    /// 版の変化（`projectEvents`）。 貸与と同じ寿命。
    changes: Feed<Revision>,
    readers: Mutex<Vec<LedgerReader>>,
    closed: AtomicBool,
    self_weak: Weak<ProjectRuntime>,
    pub(crate) recording: crate::recording::Held,
    pub(crate) editing: crate::editing::Editing,
    /// 開いたときに戻した `presamp.ini` の中身を残したファイル名（`DEC-99N2X1`）。
    /// 本人が下ろすまで持つ。
    rules_notice: Mutex<Option<String>>,
}

impl std::fmt::Debug for ProjectRuntime {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ProjectRuntime")
            .field("lease", &self.lease)
            .field("closed", &self.closed.load(Ordering::Relaxed))
            .finish_non_exhaustive()
    }
}

impl ProjectRuntime {
    /// 開く。 台帳を移行し、書き手の接続を開き、起動時の検証をしてから、
    /// 新しい貸与を1つ振る。
    ///
    /// 検証（[`capture::verify`]）が失敗しても開く——`Studio::open_project`
    /// （`crates/koeru-app/src/studio/project.rs`）と同じ縮退で、読めるものまで
    /// 読めなくしない。 失敗はその場で記録し、空の `Report` を持つ。
    ///
    /// **綴りの表の確認（presamp snapshot の ensure）はここではしない。**
    /// app 側のプリセットが要るので、書き手の側（`Studio::open_project` が
    /// `ProjectRuntime::writer` 経由で行う）に残す。
    ///
    /// # Errors
    ///
    /// 台帳を移行できない（[`RuntimeError::Project`]）、開けない
    /// （[`RuntimeError::Ledger`]）。
    #[tracing::instrument(skip(dir))]
    pub fn open(dir: ProjectDir) -> Result<Arc<Self>, RuntimeError> {
        dir.migrate_ledger()?;
        let mut writer = Ledger::open(dir.db_path())?;
        let (report, unmarked) =
            match capture::verify(&mut writer, dir.root(), &dir.audio_dir(), &now_rfc3339()) {
                // 残った予定には、もう印が付いている。 **ここで読み直して引き取らない。**
                // 検証のあとに別のアプリが録り始めた予定まで、落ちたものとして扱う。
                Ok(report) => (report, Vec::new()),
                Err(e) => {
                    koeru_failure::record_failure(&e, Outcome::NotCommitted, "capture.verify");
                    (capture::Report::default(), unmarked_captures(&mut writer))
                }
            };
        let mut writer = Writer {
            ledger: writer,
            announced: None,
        };
        let changes = Feed::new(WATCHED_REVISIONS);
        writer.announce(&changes);
        let lease = ProjectLease::generate();
        tracing::info!(id = %lease, "project lease opened");
        Ok(Arc::new_cyclic(|weak| Self {
            dir,
            lease,
            open_report: Arc::new(report),
            writer: Mutex::new(writer),
            changes,
            readers: Mutex::new(Vec::new()),
            closed: AtomicBool::new(false),
            self_weak: weak.clone(),
            recording: crate::recording::Held::inheriting(unmarked),
            editing: crate::editing::Editing::default(),
            rules_notice: Mutex::new(None),
        }))
    }

    /// この実行時の貸与。 呼び出し側は以後、書き手と読みへの要求にこれを添える。
    #[must_use]
    pub const fn lease(&self) -> &ProjectLease {
        &self.lease
    }

    /// 開いている project の不変の識別子（`ProjectDir::id`）。
    #[must_use]
    pub fn project_id(&self) -> uuid::Uuid {
        self.dir.id()
    }

    /// プロジェクトのディレクトリ。 `Studio` が読み専用で使う経路向け。
    #[must_use]
    pub const fn dir(&self) -> &ProjectDir {
        &self.dir
    }

    /// 開いたときの検証の結果。
    #[must_use]
    pub fn open_report(&self) -> Arc<capture::Report> {
        Arc::clone(&self.open_report)
    }

    /// 書き換えられた `presamp.ini` を残したファイル名。 戻していないか、本人が下ろして
    /// いれば `None`。
    #[must_use]
    pub fn rules_notice(&self) -> Option<String> {
        self.rules_notice
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    /// 本人が読んだので、知らせを下ろす（`DEC-99N2X1`）。 下ろすものがあったかを返す。
    pub fn dismiss_rules_notice(&self) -> bool {
        self.rules_notice
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take()
            .is_some()
    }

    /// 知らせを置く（開いたときの支度）。
    pub(crate) fn set_rules_notice(&self, kept: Option<String>) {
        *self
            .rules_notice
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = kept;
    }

    /// 渡された貸与がこの実行時のもので、かつ閉じていないことを見る。
    fn check_lease(&self, lease: &ProjectLease) -> Result<(), RuntimeError> {
        if *lease != self.lease || self.closed.load(Ordering::Acquire) {
            // 貸与の値そのものはランダムな UUID で、本人を指す情報を持たない
            // （`AGENTS.md` の禁止事項3のホワイトリストに沿う）。
            tracing::debug!(id = %lease, "expired lease used");
            return Err(RuntimeError::LeaseExpired);
        }
        Ok(())
    }

    /// 単一の書き手を取る。
    ///
    /// # 締め切りの罠
    ///
    /// 返す [`WriterGuard`] は `std::sync::Mutex` のロックそのもの。 同じ
    /// スレッドでもう一度 `writer()` を呼ぶ前に、前の guard を必ず drop する
    /// ——標準 mutex は再入可能ではないので、2つ目の呼び出しはそのスレッドの
    /// 中で永遠に待つ（自分自身との deadlock）。 短く持つ
    /// （`docs/reports/architecture/03-task-dag.md` の「short writer mutations」）。
    ///
    /// # Errors
    ///
    /// 貸与が違う・閉じている（[`RuntimeError::LeaseExpired`]）、mutex が
    /// 毒されている（[`RuntimeError::Poisoned`]）。
    pub fn writer(&self, lease: &ProjectLease) -> Result<WriterGuard<'_>, RuntimeError> {
        self.check_lease(lease)?;
        let guard = self.writer.lock().map_err(|_| RuntimeError::Poisoned)?;
        // 鍵を待つあいだに閉じられていたら、閉じた貸与で書かない。
        self.check_lease(lease)?;
        Ok(WriterGuard {
            writer: guard,
            changes: &self.changes,
        })
    }

    /// 版の変化。 `after` が無ければ、最初の1件は今の版。 落とさず、貸与が閉じると閉じる。
    ///
    /// 書き手の鍵を取らない。 やめても、何も止まらない（`DEC-RM0QCP`）。
    pub fn watch(&self, lease: &ProjectLease, after: Option<&str>) -> Watch<Seen<Revision>> {
        if self.check_lease(lease).is_err() {
            return Seen::LeaseClosed.only();
        }
        self.changes.follow(after, |_| false)
    }

    /// 一貫した読み。 1つの版に固定した [`ProjectReadSession`] を返す。
    ///
    /// 読み手接続はプールから取る（無ければ新しく開く）。 セッションが読み終えたら
    /// プールへ返る（[`Self::return_reader`]）。
    ///
    /// # Errors
    ///
    /// 貸与が違う・閉じている（[`RuntimeError::LeaseExpired`]）、読み手を
    /// 開けない・スナップショットを取れない（[`RuntimeError::Ledger`]）、
    /// プールの mutex が毒されている（[`RuntimeError::Poisoned`]）。
    pub fn read(&self, lease: &ProjectLease) -> Result<ProjectReadSession, RuntimeError> {
        self.check_lease(lease)?;
        let reader = self.take_or_open_reader()?;
        let snapshot = reader.snapshot()?;
        Ok(ProjectReadSession::new(
            snapshot,
            *lease,
            Arc::clone(&self.open_report),
            self.self_weak.clone(),
        ))
    }

    fn take_or_open_reader(&self) -> Result<LedgerReader, RuntimeError> {
        let popped = {
            let mut pool = self.readers.lock().map_err(|_| RuntimeError::Poisoned)?;
            pool.pop()
        };
        match popped {
            Some(r) => Ok(r),
            None => Ok(Ledger::open_reader(self.dir.db_path())?),
        }
    }

    /// 読み終えた読み手を1つプールへ返す。 上限を超えるぶんは持たずに落とす。
    ///
    /// [`ProjectReadSession`] の drop から呼ぶ。 閉じた実行時には返さない——
    /// [`Self::close`] が既にプールを空にしているので、ここで足すとまた
    /// 読み手接続を持ったままになり、「読み手が全部いなくなってから移行する」
    /// という次の移行の前提を崩す。
    pub(crate) fn return_reader(&self, reader: LedgerReader) {
        if self.closed.load(Ordering::Acquire) {
            return;
        }
        if let Ok(mut pool) = self.readers.lock()
            && pool.len() < READER_POOL_CAP
        {
            pool.push(reader);
        }
    }

    /// 閉じる。 読み手のプールを空にする。
    ///
    /// **読み手接続が1つも残っていないことは、次の移行の前提。** Windows は
    /// 開いたファイルの上へ rename できない（`AGENTS.md` の「書いていない OS
    /// 向けの組み立ても手元で通す」と同じ「実測するまで気づけない」種類の話で、
    /// T04d-1 が "Access is denied" で実際に踏んだ）。 `close` はこの実行時が
    /// 持つ読み手を確実に手放す。
    ///
    /// 同じ貸与でも二度目は [`RuntimeError::LeaseExpired`]（「閉じている」を
    /// 状態ではなく型で返す。 冪等に成功を返すと、呼び出し側は自分が本当に
    /// 閉じたのか、既に閉じていたのかを見分けられない）。
    ///
    /// 開いたままの [`ProjectReadSession`] はここでは終わらせない——読み取り
    /// トランザクションは接続ごとに独立しているので、握っているスナップショットを
    /// 読み終えるところまでは進める（`docs/reports/architecture/03-task-dag.md`
    /// の「lease close/open」）。
    ///
    /// # Errors
    ///
    /// 貸与が違う、もう閉じている（どちらも [`RuntimeError::LeaseExpired`]）。
    pub fn close(&self, lease: &ProjectLease) -> Result<(), RuntimeError> {
        if *lease != self.lease {
            return Err(RuntimeError::LeaseExpired);
        }
        // 「閉じていた」から「閉じた」への遷移を1回だけ許す。 同時に2つ来ても
        // どちらか一方だけが `false` を見る。
        if self.closed.swap(true, Ordering::AcqRel) {
            return Err(RuntimeError::LeaseExpired);
        }
        if let Ok(mut pool) = self.readers.lock() {
            pool.clear();
        }
        self.changes.close();
        tracing::info!(id = %lease, "project lease closed");
        Ok(())
    }
}

/// 検証が落ちたときに、録音中のまま残っている予定。 読めなければ引き取らない。
fn unmarked_captures(ledger: &mut Ledger) -> Vec<CaptureId> {
    match ledger.open_intents() {
        Ok(intents) => intents
            .into_iter()
            .filter(|i| i.state == IntentState::Open)
            .map(|i| i.capture)
            .collect(),
        Err(e) => {
            koeru_failure::record_failure(&e, Outcome::NotCommitted, "capture.verify");
            Vec::new()
        }
    }
}

/// 書き手の接続と、最後に知らせた版。
struct Writer {
    ledger: Ledger,
    announced: Option<Revision>,
}

impl Writer {
    /// 版が動いていれば知らせる。 どの行が変わったかは言わない。
    fn announce(&mut self, changes: &Feed<Revision>) {
        match self.ledger.revision() {
            Ok(now) if self.announced == Some(now) => {}
            Ok(now) => {
                self.announced = Some(now);
                changes.push(now);
            }
            Err(e) => {
                koeru_failure::record_failure(&e, Outcome::NotCommitted, "project.changed");
                self.lose(changes);
            }
        }
    }

    /// 変わったかもしれないが、版が分からない。
    fn lose(&mut self, changes: &Feed<Revision>) {
        self.announced = None;
        changes.lose();
    }
}

/// 単一の書き手の guard。 [`Ledger`] へ deref する。
///
/// スコープを抜けるまで mutex を握る。 長生きさせない
/// （[`ProjectRuntime::writer`] のドキュメントにある締め切りの罠を参照）。
///
/// 手放すときに、版が動いていれば知らせる（[`ProjectRuntime::watch`]）。 書いた側に
/// 知らせさせると、忘れた所だけ画面が古いまま残る。
pub struct WriterGuard<'a> {
    writer: MutexGuard<'a, Writer>,
    changes: &'a Feed<Revision>,
}

// 鍵を放す前に走るので、知らせる順は書いた順になる。
impl Drop for WriterGuard<'_> {
    fn drop(&mut self) {
        // 巻き戻しの途中で台帳に触って、もう一度落ちない。
        if std::thread::panicking() {
            self.writer.lose(self.changes);
        } else {
            self.writer.announce(self.changes);
        }
    }
}

impl std::fmt::Debug for WriterGuard<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("WriterGuard { .. }")
    }
}

impl std::ops::Deref for WriterGuard<'_> {
    type Target = Ledger;

    fn deref(&self) -> &Ledger {
        &self.writer.ledger
    }
}

impl std::ops::DerefMut for WriterGuard<'_> {
    fn deref_mut(&mut self) -> &mut Ledger {
        &mut self.writer.ledger
    }
}
