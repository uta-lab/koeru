//! 一貫した読み（[`ProjectReadSession`]）と、そこから遅延解決する facet
//! （`DEC-J1GMM7`）。
//!
//! # facet は台帳から作り直す。書き手が `Arc` で公開しない
//!
//! `DEC-N1VRYK` の rationale は、`ReviewQueue` のような投影を書き手側から
//! 版つき `Arc` スナップショットとして公開する形を予告していた。 `DEC-J1GMM7`
//! はこれを見直し、**台帳から導ける投影は、読みセッションの中でスナップショットから
//! 遅延に組み直す**（書き手が公開する不変の `Arc` は、台帳に無いもの——
//! 開いたときの検証結果（[`ProjectRuntime::open_report`](crate::ProjectRuntime::open_report)）
//! だけに限る）。
//!
//! 理由は、版と投影が構造的にずれえないこと。 書き手が公開する形だと
//! 「新しい書き込み経路を足したのに投影を更新し忘れる」という故障が机上では
//! 起こりうるが、スナップショットから毎回組み直せば、そもそも投影が版より
//! 古くなる経路が無い。
//!
//! # 遅延と使い回し
//!
//! facet は最初に呼ばれたときだけ組み立て、以後は同じ `Arc` を返す
//! （[`std::sync::OnceLock`]）。 組み立てが失敗しても書き込まない——次に
//! 呼んだときにもう一度試す。 これにより、1つの facet の構築が失敗しても
//! 他の facet は影響を受けない（T05 の adversarial「lazy facet failure」）。
//!
//! # まだ無い facet
//!
//! `editor` はここに無い。 実装してあるのは編集の区間だけで、区間は版に属さない
//! （[`crate::editing`]）。 エントリの窓や一括編集は M6 で、別の計画。
//! 配布の面は、このセッションの版を [`crate::distribution`] が読む。 WAV を読む部分があり、
//! 台帳の読みだけでは組めない。
//!
//! `materials`（素材の解決の事実）は台帳の読みだけで組めるので、ここにある（`DEC-A8ZMX9`）。

use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::Instant;

use koeru_core::analysis::TakeAnalysis;
use koeru_core::capture;
use koeru_core::db::subbank::SubbankRecord;
use koeru_core::db::{Ledger, LedgerSnapshot, MaterialFacts, Revision, RowTakes, Take};
use koeru_core::project::ProjectDir;
use koeru_core::song::Song;
use koeru_model::id::{SubbankId, TakeId};
use koeru_model::materials::{self, Candidate, Facts, Resolution, Role, UseContext};
use koeru_model::review::ReviewQueue;
use koeru_model::subbank::Cells;

use crate::error::RuntimeError;
use crate::lease::ProjectLease;
use crate::runtime::ProjectRuntime;
use crate::subbank::preset_of;
use crate::voice::{VoiceState, rules_of, voice_state};

/// 収録 facet（`meta/specs/application/schema/recording.graphql` の
/// `RecordingFacet` の下敷き）。
///
/// [`LedgerSnapshot::rows_with_takes`] が返す、この版の全部の行とテイク。
#[derive(Debug)]
pub struct RecordingFacet {
    rows: Vec<RowTakes>,
}

impl RecordingFacet {
    /// 全部の行。 `RecordingFacet.rows` の窓はここから切り出す（T09）。
    #[must_use]
    pub fn rows(&self) -> &[RowTakes] {
        &self.rows
    }

    /// 行 ID から1件引く。 この版に無ければ `None`。
    #[must_use]
    pub fn row(&self, row_id: &str) -> Option<&RowTakes> {
        self.rows.iter().find(|r| r.row_id == row_id)
    }

    /// 全部の行が持つテイクから、ID で1件引く。
    ///
    /// 既に組み立てた `rows` の中だけを見る——単発の lookup だけなら
    /// [`ProjectReadSession::take`] のほうが軽い（`rows_with_takes` を
    /// 読まずに済む）。
    #[must_use]
    pub fn take(&self, take_id: i32) -> Option<&Take> {
        self.rows
            .iter()
            .flat_map(|r| &r.takes)
            .find(|t| t.id == take_id)
    }
}

/// 確認 facet（`meta/specs/application/schema/review.graphql` の `ReviewFacet` の
/// 下敷き）。
///
/// [`crate::review::load`] が台帳（ここではスナップショット）から組み直した
/// キューと、鍵から書き戻す先のテイクへの表。
#[derive(Debug)]
pub struct ReviewFacet {
    pub queue: ReviewQueue,
    pub takes: std::collections::HashMap<String, i32>,
}

/// 曲目 facet（`meta/specs/application/schema/repertoire.graphql` の
/// `RepertoireFacet` の下敷き）。
///
/// 取り込んだ曲すべてを1回の読みで持つ。 バンクの中だけの一覧は、同じ読みから絞る。
#[derive(Debug)]
pub struct RepertoireFacet {
    songs: Vec<RepertoireSong>,
}

/// 取り込んだ曲1件。 バンクから外した曲も含む。
#[derive(Debug)]
pub struct RepertoireSong {
    pub id: String,
    pub song: Song,
    pub in_bank: bool,
}

impl RepertoireFacet {
    /// 取り込んだ曲すべて（`REQ-HY9FJS`）。 取り込んだ順。
    #[must_use]
    pub fn songs(&self) -> &[RepertoireSong] {
        &self.songs
    }

    /// 曲バンクの曲だけ。 並びは取り込んだ順で、手が届く順（`REQ-WP18MC`）ではない。
    pub fn bank(&self) -> impl Iterator<Item = &RepertoireSong> {
        self.songs.iter().filter(|s| s.in_bank)
    }
}

/// 素材 facet。 試唱と書き出しが同じ候補を解くための事実（`DEC-A8ZMX9`）。
///
/// 解くのは [`koeru_model::materials::resolve`]。 用途ごとの違いは `UseContext` が持つので、
/// この facet は用途を知らない——事実を1つの版から組んで返すだけ。
#[derive(Debug)]
pub struct MaterialsFacet {
    material: MaterialFacts,
}

impl MaterialsFacet {
    /// 用途に応じて、候補を解く。 `role_of` は鍵の役割（試唱が語尾を鳴らさないかの判断に要る）。
    #[must_use]
    pub fn resolve(
        &self,
        context: UseContext,
        role_of: impl Fn(&(SubbankId, String)) -> Role,
    ) -> Resolution<(SubbankId, String)> {
        materials::resolve(&self.material.facts, context, role_of)
    }

    /// 候補の5値。 無ければ `None`。
    #[must_use]
    pub fn oto(&self, c: &Candidate<(SubbankId, String)>) -> Option<&koeru_core::oto::Oto> {
        self.material.facts.oto(c)
    }

    /// 候補のテイクのマスターの、プロジェクト直下からの相対パス。
    #[must_use]
    pub fn rel_path(&self, take: TakeId) -> Option<&str> {
        self.material.rel_paths.get(&take).map(String::as_str)
    }

    /// 収録音高（昇順）。
    #[must_use]
    pub fn tones(&self) -> &[i32] {
        &self.material.tones
    }

    /// 枠の並び（`REQ-MH6FCN`）。 素材の鍵の枠が、どの声色・方式・収録音階かを引く。
    #[must_use]
    pub const fn cells(&self) -> &Cells {
        &self.material.cells
    }

    /// 解くのに使う事実そのもの。
    #[must_use]
    pub const fn facts(&self) -> &Facts<(SubbankId, String), koeru_core::oto::Oto> {
        &self.material.facts
    }
}

/// 1つの版に固定した読み（`ProjectLease` / 版 / facet）。
///
/// [`ProjectRuntime::read`](crate::ProjectRuntime::read) が返す。
/// GraphQL の1つの query が複数の facet を選んでも、同じ版から読む
/// （`docs/reports/architecture/08-graphql-application-contract.md` §5）。
///
/// `Send + Sync`。 GraphQL の resolver は並行に走りうるので、
/// スナップショットは内側で mutex に入れてある。
pub struct ProjectReadSession {
    snapshot: Mutex<Option<LedgerSnapshot>>,
    lease: ProjectLease,
    revision: Revision,
    open_report: Arc<capture::Report>,
    pub(crate) runtime: Weak<ProjectRuntime>,
    recording: OnceLock<Arc<RecordingFacet>>,
    review: OnceLock<Arc<ReviewFacet>>,
    repertoire: OnceLock<Arc<RepertoireFacet>>,
    materials: OnceLock<Arc<MaterialsFacet>>,
    subbanks: OnceLock<Arc<Vec<SubbankRecord>>>,
    /// 曲の状態。 読む口は [`crate::repertoire`] が足す。
    pub(crate) board: OnceLock<Arc<crate::repertoire::SongBoard>>,
    /// 録る順と枠の一覧。 読む口は [`crate::recording`] が足す。
    pub(crate) plan: crate::recording::PlanCache,
}

impl std::fmt::Debug for ProjectReadSession {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ProjectReadSession")
            .field("lease", &self.lease)
            .field("revision", &self.revision)
            .finish_non_exhaustive()
    }
}

impl ProjectReadSession {
    /// [`ProjectRuntime::read`](crate::ProjectRuntime::read) だけが呼ぶ。
    pub(crate) fn new(
        snapshot: LedgerSnapshot,
        lease: ProjectLease,
        open_report: Arc<capture::Report>,
        runtime: Weak<ProjectRuntime>,
    ) -> Self {
        let revision = snapshot.revision();
        Self {
            snapshot: Mutex::new(Some(snapshot)),
            lease,
            revision,
            open_report,
            runtime,
            recording: OnceLock::new(),
            review: OnceLock::new(),
            repertoire: OnceLock::new(),
            materials: OnceLock::new(),
            subbanks: OnceLock::new(),
            board: OnceLock::new(),
            plan: crate::recording::PlanCache::default(),
        }
    }

    /// このセッションが固定した版。
    #[must_use]
    pub const fn revision(&self) -> Revision {
        self.revision
    }

    /// このセッションを開いた貸与。
    #[must_use]
    pub const fn lease(&self) -> &ProjectLease {
        &self.lease
    }

    /// 開いたときの検証の結果（[`ProjectRuntime::open_report`](crate::ProjectRuntime::open_report) と同じ値）。
    #[must_use]
    pub fn open_report(&self) -> Arc<capture::Report> {
        Arc::clone(&self.open_report)
    }

    /// スナップショットへ1回アクセスする。
    ///
    /// セッションが生きている間、`snapshot` は常に `Some`——`close` に相当する
    /// 操作を外へ公開していないので、`None` になるのは [`Drop::drop`] の中だけ。
    pub(crate) fn with_snapshot<T, E: Into<RuntimeError>>(
        &self,
        f: impl FnOnce(&mut LedgerSnapshot) -> Result<T, E>,
    ) -> Result<T, RuntimeError> {
        let mut guard = self.snapshot.lock().map_err(|_| RuntimeError::Poisoned)?;
        #[allow(
            clippy::expect_used,
            reason = "生きているセッションは close 経路（Drop 内）以外では常に Some を持つ"
        )]
        let snap = guard
            .as_mut()
            .expect("読み取り中のセッションは常にスナップショットを持つ");
        f(snap).map_err(Into::into)
    }

    /// 固定した版で、[`Ledger`] を取る読みを走らせる（[`LedgerSnapshot::with_ledger`]）。
    ///
    /// # Errors
    ///
    /// `read` の失敗。 読み手の鍵が壊れている。
    pub fn with_ledger<T, E: From<RuntimeError>>(
        &self,
        read: impl FnOnce(&mut Ledger) -> Result<T, E>,
    ) -> Result<T, E> {
        self.with_snapshot(|s| Ok::<_, RuntimeError>(s.with_ledger(read)))?
    }

    /// 開いている project のディレクトリ。 閉じたあとの読みは失効にする。
    ///
    /// # Errors
    ///
    /// project を閉じている。
    pub fn dir(&self) -> Result<ProjectDir, RuntimeError> {
        self.runtime
            .upgrade()
            .map(|r| r.dir().clone())
            .ok_or(RuntimeError::LeaseExpired)
    }

    /// テイクを1件、スナップショットから直接引く。
    ///
    /// [`RecordingFacet`] を組まずに済む——`RecordingFacet.take(id)`
    /// （`recording.graphql`）は、既に組んである facet があればそちらを使い、
    /// 無ければこの経路を使う実装を想定している（T09）。
    ///
    /// # Errors
    ///
    /// スナップショットを読めない。
    pub fn take(&self, take_id: i32) -> Result<Option<Take>, RuntimeError> {
        self.with_snapshot(|s| s.take(take_id))
    }

    /// 音源の姿（`Project.voice`）。 方式と表示名は manifest から、綴りは台帳の写しから。
    ///
    /// # Errors
    ///
    /// manifest かスナップショットを読めない。 実行時が閉じている。
    pub fn voice(&self) -> Result<VoiceState, RuntimeError> {
        let runtime = self.runtime.upgrade().ok_or(RuntimeError::LeaseExpired)?;
        let manifest = runtime.dir().read_manifest()?;
        let preset = preset_of(&manifest);
        let mut guard = self.snapshot.lock().map_err(|_| RuntimeError::Poisoned)?;
        let snapshot = guard.as_mut().ok_or(RuntimeError::Poisoned)?;
        let rules = rules_of(snapshot, preset.set)?;
        voice_state(snapshot, &rules, preset, &manifest.display_name)
    }

    /// 収録 facet。 初めて呼んだときだけ `rows_with_takes` を読む。
    ///
    /// # Errors
    ///
    /// スナップショットを読めない。
    pub fn recording(&self) -> Result<Arc<RecordingFacet>, RuntimeError> {
        if let Some(f) = self.recording.get() {
            return Ok(Arc::clone(f));
        }
        let rows = self.timed(|| self.with_snapshot(LedgerSnapshot::rows_with_takes))?;
        let arc = Arc::new(RecordingFacet { rows });
        // 同時に2つの呼び出しが組み立てても、内容は同じ版から作った同じもの。
        // `get_or_init` が保証する「勝ったほうだけが残る」に任せる。
        Ok(Arc::clone(self.recording.get_or_init(|| arc)))
    }

    /// 確認 facet。 台帳から導ける投影なので、書き手側の `Arc` 公開を待たず
    /// ここで組み直す（`DEC-J1GMM7`）。
    ///
    /// # Errors
    ///
    /// スナップショットを読めない。
    pub fn review(&self) -> Result<Arc<ReviewFacet>, RuntimeError> {
        if let Some(f) = self.review.get() {
            return Ok(Arc::clone(f));
        }
        let (queue, takes) = self.timed(|| self.with_snapshot(crate::review::load))?;
        let arc = Arc::new(ReviewFacet { queue, takes });
        Ok(Arc::clone(self.review.get_or_init(|| arc)))
    }

    /// 曲目 facet。
    ///
    /// # Errors
    ///
    /// スナップショットを読めない。
    pub fn repertoire(&self) -> Result<Arc<RepertoireFacet>, RuntimeError> {
        if let Some(f) = self.repertoire.get() {
            return Ok(Arc::clone(f));
        }
        let songs = self
            .timed(|| self.with_snapshot(LedgerSnapshot::all_songs))?
            .into_iter()
            .map(|(id, song, in_bank)| RepertoireSong { id, song, in_bank })
            .collect();
        let arc = Arc::new(RepertoireFacet { songs });
        Ok(Arc::clone(self.repertoire.get_or_init(|| arc)))
    }

    /// 素材 facet（`DEC-A8ZMX9`）。 台帳から導ける事実なので、ここで組み直す。
    ///
    /// 試唱が使う素材も、書き出しが配る素材も、この事実から同じ [`koeru_model::materials::resolve`]
    /// で解く。 版が固定されているので、解いた結果は同じセッションの他の facet と同じ時点のもの。
    ///
    /// # Errors
    ///
    /// スナップショットを読めない。
    pub fn materials(&self) -> Result<Arc<MaterialsFacet>, RuntimeError> {
        if let Some(f) = self.materials.get() {
            return Ok(Arc::clone(f));
        }
        let material = self.timed(|| self.with_snapshot(LedgerSnapshot::material_facts))?;
        let arc = Arc::new(MaterialsFacet { material });
        Ok(Arc::clone(self.materials.get_or_init(|| arc)))
    }

    /// サブバンクの枠を並びの順で（`DEC-SN979J`）。 [`Self::materials`] と同じ版から読むので、
    /// 試唱の途中に枠が足されても消されても、解いた素材と枠の一覧はずれない。
    ///
    /// # Errors
    ///
    /// スナップショットを読めない。
    pub fn subbanks(&self) -> Result<Arc<Vec<SubbankRecord>>, RuntimeError> {
        if let Some(f) = self.subbanks.get() {
            return Ok(Arc::clone(f));
        }
        let subbanks = self.timed(|| self.with_snapshot(LedgerSnapshot::subbanks))?;
        let arc = Arc::new(subbanks);
        Ok(Arc::clone(self.subbanks.get_or_init(|| arc)))
    }

    /// 解析値をテイク1件ぶん、同じ版から引く。
    ///
    /// 周波数表は大きいので、[`MaterialsFacet`] には持たせない。 鳴らす候補のテイクだけ引く。
    ///
    /// # Errors
    ///
    /// スナップショットを読めない。
    pub fn analysis_of(&self, take: TakeId) -> Result<Option<TakeAnalysis>, RuntimeError> {
        self.with_snapshot(|s| s.analysis_of(take.get()))
    }

    /// facet 1つの構築時間を span へ記録する（T05 の観測性契約
    /// 「snapshot construction duration」）。
    ///
    /// フィールドは版と経過時間だけ。 どの facet かは載せていない
    /// ——`crates/koeru-app/src/diagnostics/fields.rs` の一覧に無い名前を
    /// 増やさないため。
    fn timed<T>(&self, build: impl FnOnce() -> Result<T, RuntimeError>) -> Result<T, RuntimeError> {
        let span = tracing::info_span!(
            "facet_build",
            revision = self.revision.as_i64(),
            elapsed_ms = tracing::field::Empty
        );
        let _enter = span.enter();
        let start = Instant::now();
        let result = build();
        let elapsed_ms = u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX);
        span.record("elapsed_ms", elapsed_ms);
        result
    }
}

impl Drop for ProjectReadSession {
    /// 読み手をプールへ返す。 mutex が毒されている、実行時がもう無い、
    /// 実行時が閉じている、のどれかなら、読み手はここで（スコープの終わりで）
    /// そのまま drop する。
    fn drop(&mut self) {
        let Ok(mut guard) = self.snapshot.lock() else {
            return;
        };
        let Some(snapshot) = guard.take() else {
            return;
        };
        let reader = snapshot.close();
        if let Some(runtime) = self.runtime.upgrade() {
            runtime.return_reader(reader);
        }
    }
}
