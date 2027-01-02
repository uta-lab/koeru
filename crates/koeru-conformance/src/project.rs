//! プロジェクト1つと、録音から書き出しまでの手。 `project-lifecycle` と `project-storage` の
//! アダプタが使う。
//!
//! 仕様の項目 `i` は、収録音階で見分ける枠1つに当てる。 枠の録音リストは、必要な音をすべて
//! 1行に並べた自作のもの——1テイクで枠の被覆が満ち、仕様の「採用テイクがある」と
//! 「その枠は揃っている」が同じになる。
//!
//! つなぎ先は `ProjectRuntime`・台帳・`PartialTake`・`packaging::export`。 `Studio` は通さない。
//! 開くのに MFA のモデルが要り、いまは macOS でしか開けない（`DEC-281C1R`）。

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use fsl_testgen_rust::{AdapterError, Object, Outcome, Rejection};
use koeru_app_lib::packaging;
use koeru_audio::wav::{MASTER_RATE_HZ, PartialTake};
use koeru_core::analysis::TakeAnalysis;
use koeru_core::capture::{self, OnDisk, Report};
use koeru_core::db::{
    CaptureId, CaptureIntent, Commit, CommitRequest, IntentState, InvalidReason, Ledger,
    LedgerError, NewIntent, OperationId, RowTakes, SessionSnapshot, koeru_oto::Oto,
};
use koeru_core::project::{Library, Manifest, Method, ProjectDir};
use koeru_model::alias::Method as AliasMethod;
use koeru_model::id::SubbankId;
use koeru_model::inventory::{UnitSet, units};
use koeru_model::presamp::Rules;
use koeru_model::reclist::Row;
use koeru_model::tone;
use koeru_runtime::{ProjectRuntime, WriterGuard};
use serde_json::Value;

/// 項目ごとの収録音階（MIDI）。 並びが仕様の `ListItem` の番号。
pub(crate) const TONES: [i32; 2] = [60, 62];
pub(crate) const PRESET: &str = "single";
/// 時刻は判定に使わない。
const AT: &str = "2000-01-01T00:00:00Z";
/// 1テイクの長さ。 [`OTO`] の区間が収まればよい。
const TAKE_FRAMES: usize = MASTER_RATE_HZ as usize / 2;
const OTO: Oto = Oto {
    offset_ms: 50.0,
    consonant_ms: 60.0,
    cutoff_ms: -300.0,
    preutterance_ms: 40.0,
    overlap_ms: 20.0,
};

pub(crate) const REFUSED: Outcome = Outcome::Rejected(Some(Rejection::RequiresFailed));

pub(crate) type Result<T> = std::result::Result<T, AdapterError>;

/// 引数 `i` を、項目の番号として読む。
pub(crate) fn item_of(params: &Object) -> Result<usize> {
    params
        .get("i")
        .and_then(Value::as_u64)
        .and_then(|i| usize::try_from(i).ok())
        .filter(|i| *i < TONES.len())
        .ok_or_else(|| AdapterError::new("引数 i が項目の番号ではない"))
}

pub(crate) fn fault<E: std::fmt::Debug>(at: &'static str) -> impl FnOnce(E) -> AdapterError {
    move |e| AdapterError::caused(at, &e)
}

/// 台帳の失敗のうち、手を断ったもの。 残りは答えではなく故障。
fn refused(at: &'static str, e: LedgerError) -> Result<Outcome> {
    match e {
        LedgerError::UnknownRow
        | LedgerError::UnknownTake
        | LedgerError::UnknownCapture
        | LedgerError::CaptureAlreadyOpen
        | LedgerError::CaptureNotOpen
        | LedgerError::CaptureNotFinalized
        | LedgerError::Recording
        | LedgerError::InvalidTake => Ok(REFUSED),
        e => Err(fault(at)(e)),
    }
}

/// 作ったばかりのプロジェクト。 場面ごとに、開く前のディレクトリをこれから写す。
///
/// 毎回作ると、書き込みを待つ時間が場面の数だけ積もる。 作るのは製品の口で、写すのは
/// 閉じたあとのファイルなので、開いてからの振る舞いは作りたてと変わらない。
#[derive(Debug)]
pub(crate) struct Template {
    library: Workspace,
    dir: ProjectDir,
    manifest: Manifest,
    pub(crate) list: Vec<Row>,
    pub(crate) rules: Rules,
}

/// 使い終わったら消すディレクトリ。
#[derive(Debug)]
struct Workspace(PathBuf);

impl Workspace {
    /// まだ無い場所を1つ決める。
    fn new(work: &Path) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        Self(work.join(format!(
            "project-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        )))
    }
}

impl Drop for Workspace {
    fn drop(&mut self) {
        // 片付けに失敗しても、判定は変わらない。
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn copy_dir(from: &Path, to: &Path) -> io::Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let to = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_dir(&entry.path(), &to)?;
        } else {
            std::fs::copy(entry.path(), &to)?;
        }
    }
    Ok(())
}

impl Template {
    pub(crate) fn create(work: &Path) -> Result<Self> {
        let library = Workspace::new(work);
        let list = vec![Row {
            id: "all".to_owned(),
            text: "all".to_owned(),
            units: units(UnitSet::Core),
            file_stem: "all".to_owned(),
        }];
        let rules = Rules::builtin(UnitSet::Core);
        let manifest = Manifest {
            display_name: "conformance".to_owned(),
            method: Method::Single,
            item_count: 2,
            derived_from: None,
            preset_id: Some(PRESET.to_owned()),
            inventory_version: None,
        };
        let dir = Library::open(&library.0)
            .and_then(|l| l.create(&manifest))
            .map_err(fault("プロジェクトを作る"))?;
        {
            let mut ledger = Ledger::open(dir.db_path()).map_err(fault("台帳を作る"))?;
            ledger
                .install_reclist_for_tones(&list, &rules, AliasMethod::Single, Some(PRESET), &TONES)
                .map_err(fault("録音リストを入れる"))?;
        }
        for midi in TONES {
            std::fs::create_dir_all(dir.audio_dir().join(tone::name(midi)))
                .map_err(fault("音階のディレクトリを作る"))?;
        }

        Ok(Self {
            library,
            dir,
            manifest,
            list,
            rules,
        })
    }
}

/// 開いているプロジェクト。 [`Template`] を写して作る。
///
/// 欄の順に手放す。 開いたままのファイルは Windows では消せないので、`_library` を最後に置く。
#[derive(Debug)]
pub(crate) struct Project {
    pub(crate) template: Arc<Template>,
    dir: ProjectDir,
    /// `None` は落ちてから開き直すまでの間だけ。
    runtime: Option<Arc<ProjectRuntime>>,
    session_id: i32,
    /// 項目ごとの枠と行。 消した枠も最後の値を持ち、無い枠を指したときの答えを実装に出させる。
    pub(crate) subbanks: [SubbankId; TONES.len()],
    pub(crate) rows: [String; TONES.len()],
    _library: Workspace,
}

impl Project {
    pub(crate) fn copy_of(template: &Arc<Template>, work: &Path) -> Result<Self> {
        let library = Workspace::new(work);
        copy_dir(&template.library.0, &library.0).map_err(fault("プロジェクトを写す"))?;
        let dir = Library::open(&library.0)
            .and_then(|l| l.open_project(template.dir.id()))
            .map_err(fault("写したプロジェクトを開く"))?;
        let mut project = Self {
            template: Arc::clone(template),
            dir,
            runtime: None,
            session_id: 0,
            subbanks: [SubbankId::new(0); TONES.len()],
            rows: Default::default(),
            _library: library,
        };
        project.open()?;
        for i in 0..TONES.len() {
            project.remember(i)?;
        }
        Ok(project)
    }

    /// プロジェクトを開き、収録セッションを始める。
    fn open(&mut self) -> Result<Arc<ProjectRuntime>> {
        let runtime = ProjectRuntime::open(self.dir.clone()).map_err(fault("開く"))?;
        self.runtime = Some(Arc::clone(&runtime));
        let session_id = self
            .ledger()?
            .start_session(&SessionSnapshot {
                started_at: AT.to_owned(),
                device_id: "conformance".to_owned(),
                sample_rate_hz: 44_100,
                channels: 1,
                effects_state: "clean".to_owned(),
                route: "conformance".to_owned(),
                source_channel: 0,
                master_rate_hz: 44_100,
                resampler: koeru_audio::resample::IDENTIFIER.to_owned(),
                upstream_conversion: "unknown".to_owned(),
            })
            .map_err(fault("収録セッションを始める"))?;
        self.session_id = session_id;
        Ok(runtime)
    }

    /// 実行時を閉じずに手放し、開き直す。 開いたときの検証の結果を返す。
    pub(crate) fn reopen(&mut self) -> Result<Arc<Report>> {
        self.runtime = None;
        Ok(self.open()?.open_report())
    }

    pub(crate) fn root(&self) -> &Path {
        self.dir.root()
    }

    /// 項目 `i` の WAV を置くところ。
    pub(crate) fn folder(&self, i: usize) -> PathBuf {
        self.dir.audio_dir().join(tone::name(TONES[i]))
    }

    pub(crate) fn ledger(&self) -> Result<WriterGuard<'_>> {
        let runtime = self
            .runtime
            .as_ref()
            .ok_or_else(|| AdapterError::new("開いていない"))?;
        runtime
            .writer(runtime.lease())
            .map_err(fault("書き手を取る"))
    }

    /// 項目 `i` の枠と行の、いまの識別子を控える。
    pub(crate) fn remember(&mut self, i: usize) -> Result<()> {
        let (subbank, row) = {
            let mut ledger = self.ledger()?;
            let subbank = ledger
                .subbanks()
                .map_err(fault("枠を読む"))?
                .into_iter()
                .find(|s| s.tone == TONES[i])
                .ok_or_else(|| AdapterError::new("作った枠が無い"))?
                .id;
            let mut rows = ledger.rows_with_takes().map_err(fault("行を読む"))?;
            rows.retain(|r| r.subbank == subbank);
            let [row] = <[_; 1]>::try_from(rows)
                .map_err(|_| AdapterError::new("枠の行がちょうど1つではない"))?;
            (subbank, row.row_id)
        };
        self.subbanks[i] = subbank;
        self.rows[i] = row;
        Ok(())
    }

    /// 録る前の予定を書く。 場所の決め方は `Studio::start_take_for` と同じ。
    /// 書けたら、予定の識別子と WAV の場所。 台帳が断ったら `None`。
    pub(crate) fn declare(&self, i: usize) -> Result<Option<(CaptureId, PathBuf)>> {
        let row_id = &self.rows[i];
        let root = self.root();
        let id = CaptureId::generate();
        let mut ledger = self.ledger()?;
        let generation = ledger
            .takes_of(row_id)
            .map_err(fault("テイクを読む"))?
            .len()
            + 1;
        let path = capture::free_take_path(&mut ledger, root, &self.folder(i), row_id, generation)
            .map_err(fault("置く場所を決める"))?;
        match ledger.declare_capture(&NewIntent {
            capture: &id,
            row_id,
            session_id: self.session_id,
            rel_path: &capture::rel_path(root, &path),
            declared_at: AT,
        }) {
            Ok(()) => Ok(Some((id, path))),
            Err(e) => refused("予定を書く", e).map(|_| None),
        }
    }

    /// 復旧候補でも録音中でもない予定。 どれも仕様では手の相手にならない。 `i` は項目での絞り込み。
    pub(crate) fn settled(&self, i: Option<usize>) -> Result<Vec<CaptureId>> {
        Ok(self
            .ledger()?
            .intents()
            .map_err(fault("予定を読む"))?
            .into_iter()
            .filter(|n| !matches!(n.state, IntentState::Open | IntentState::Orphaned))
            .filter(|n| i.is_none_or(|i| n.row_id == self.rows[i]))
            .map(|n| n.capture)
            .collect())
    }

    /// 相手の無い手を、実在する予定すべてに試す。 1つでも受理されたら受理。
    pub(crate) fn try_each(
        &self,
        ids: &[CaptureId],
        mut attempt: impl FnMut(&Self, &CaptureId) -> Result<Outcome>,
    ) -> Result<Outcome> {
        if ids.is_empty() {
            return attempt(self, &CaptureId::generate());
        }
        for id in ids {
            if attempt(self, id)? == Outcome::Accepted {
                return Ok(Outcome::Accepted);
            }
        }
        Ok(REFUSED)
    }

    /// テイクを確定する。 受け取る `operation` は、送り直しのときに受領証を引く鍵。
    pub(crate) fn commit_as(
        &self,
        operation: &OperationId,
        capture: &CaptureId,
        valid: bool,
    ) -> Result<Outcome> {
        match self
            .ledger()?
            .commit_capture(&request(operation, capture, valid)?)
        {
            Ok(Commit::Committed(_)) => Ok(Outcome::Accepted),
            Ok(Commit::Answered(_)) => Ok(REFUSED),
            Err(e) => refused("テイクを確定する", e),
        }
    }

    pub(crate) fn commit(&self, capture: &CaptureId, valid: bool) -> Result<Outcome> {
        self.commit_as(&OperationId::generate(), capture, valid)
    }

    pub(crate) fn readopt(&self, i: usize) -> Result<Outcome> {
        let row_id = &self.rows[i];
        let mut ledger = self.ledger()?;
        let rows = ledger.rows_with_takes().map_err(fault("行を読む"))?;
        let earlier = rows.iter().find(|r| &r.row_id == row_id).and_then(|r| {
            r.takes
                .iter()
                .filter(|t| Some(t.id) != r.adopted)
                .min_by_key(|t| t.invalid)
        });
        // 戻す先が無ければ別の行のテイクを指す。 0 はどの行も持たない。
        let take = earlier
            .or_else(|| {
                rows.iter()
                    .filter(|r| &r.row_id != row_id)
                    .flat_map(|r| &r.takes)
                    .next()
            })
            .map_or(0, |t| t.id);
        if let Err(e) = ledger.adopt_take(row_id, take) {
            return refused("採用を戻す", e);
        }
        // 採用が別のテイクのままでも、仕様の欄には出ない。
        let adopted = ledger
            .rows_with_takes()
            .map_err(fault("行を読む"))?
            .into_iter()
            .find(|r| &r.row_id == row_id)
            .and_then(|r| r.adopted);
        if adopted != Some(take) {
            return Err(AdapterError::new(
                "採用を戻したのに、採用テイクが変わらない",
            ));
        }
        Ok(Outcome::Accepted)
    }

    /// 書き出す。 断りと数えるのは、完成していないことと、録っていることによるものだけ。
    pub(crate) fn export(&self) -> Result<Outcome> {
        let mut ledger = self.ledger()?;
        derive_missing(&mut ledger)?;
        let Some(target) = packaging::target_of(&mut ledger, &self.template.manifest, None, None)
            .map_err(fault("配布物を決める"))?
        else {
            return Err(AdapterError::new("配布物が1つも無い"));
        };
        match packaging::export(
            &self.dir,
            &mut ledger,
            &self.template.rules,
            &self.template.manifest,
            AT,
            &target,
        ) {
            Ok(_) => Ok(Outcome::Accepted),
            // 検査に落ちたのは、断りではなく素材の置き方の誤り。
            Err(e) if matches!(e.code, "package.incomplete_coverage" | "ledger.recording") => {
                Ok(REFUSED)
            }
            Err(e) => Err(fault("書き出す")(e)),
        }
    }

    /// 書き出せる状態か。 `packaging::state` に聞く。
    pub(crate) fn is_complete(&self) -> Result<bool> {
        let mut ledger = self.ledger()?;
        derive_missing(&mut ledger)?;
        let state = packaging::state(
            &self.dir,
            &mut ledger,
            &self.template.rules,
            &self.template.manifest,
            packaging::Gates { otos_ready: true },
        )
        .map_err(fault("書き出せるかを調べる"))?;
        Ok(state.required_table_known && state.missing_aliases.is_empty())
    }

    /// 項目 `i` の復旧候補を1つ。
    fn orphan_of(&self, i: usize) -> Result<Option<(CaptureId, String)>> {
        Ok(self
            .ledger()?
            .intents()
            .map_err(fault("予定を読む"))?
            .into_iter()
            .find(|n| n.state == IntentState::Orphaned && n.row_id == self.rows[i])
            .map(|n| (n.capture, n.rel_path)))
    }

    /// 復旧候補を採る。
    pub(crate) fn recover(&self, i: usize) -> Result<Outcome> {
        match self.orphan_of(i)? {
            Some((id, _)) => self.commit(&id, true),
            None => self.try_each(&self.settled(Some(i))?, |live, id| live.commit(id, true)),
        }
    }

    /// 復旧候補を捨てる。
    pub(crate) fn discard_recoverable(&self, i: usize) -> Result<Outcome> {
        let Some((id, rel)) = self.orphan_of(i)? else {
            return self.try_each(&self.settled(Some(i))?, Self::discard);
        };
        let outcome = self.discard(&id)?;
        if outcome == Outcome::Accepted {
            // WAV を消すのは台帳の呼び出し側の持ち分（`Ledger::discard_capture`）。
            std::fs::remove_file(self.root().join(rel))
                .map_err(fault("復旧候補のファイルを消す"))?;
        }
        Ok(outcome)
    }

    fn discard(&self, id: &CaptureId) -> Result<Outcome> {
        match self.ledger()?.discard_capture(id, AT) {
            Ok(()) => Ok(Outcome::Accepted),
            Err(e) => refused("復旧候補を捨てる", e),
        }
    }

    /// 書き出しの記録があるか。 あるのに ZIP が無ければ、答えが出ない。
    pub(crate) fn exported(&self) -> Result<bool> {
        let mut ledger = self.ledger()?;
        for release in ledger.releases().map_err(fault("書き出しの記録を読む"))? {
            if !self.dir.exports_dir().join(&release.archive_name).is_file() {
                return Err(AdapterError::new("書き出した記録があるのに、ZIP が無い"));
            }
        }
        ledger
            .has_been_exported()
            .map_err(fault("書き出しの記録を読む"))
    }

    /// 台帳に行があっても、録った音を読み戻せなければテイクは失われている。
    pub(crate) fn check_wavs(&self, rows: &[RowTakes]) -> Result<()> {
        for take in rows.iter().flat_map(|r| &r.takes) {
            if !koeru_audio::wav::read(self.root().join(&take.rel_path))
                .is_ok_and(|w| w.samples.len() == TAKE_FRAMES)
            {
                return Err(AdapterError::new(
                    "台帳にあるテイクの WAV が読めないか、長さが録ったものと違う",
                ));
            }
        }
        Ok(())
    }

    /// 行 `i` の復旧候補の数。 WAV の無い候補があれば、答えが出ない。
    pub(crate) fn orphans(&self, intents: &[CaptureIntent], i: usize) -> Result<usize> {
        let mut count = 0;
        for orphan in self.of_row(intents, i, IntentState::Orphaned) {
            match self.on_disk(orphan)? {
                OnDisk::Finalized => count += 1,
                OnDisk::Partial | OnDisk::Nothing => {
                    return Err(AdapterError::new("復旧候補の WAV が無い"));
                }
            }
        }
        Ok(count)
    }

    /// 行 `i` の、その状態の予定。
    pub(crate) fn of_row<'a>(
        &'a self,
        intents: &'a [CaptureIntent],
        i: usize,
        state: IntentState,
    ) -> impl Iterator<Item = &'a CaptureIntent> {
        intents
            .iter()
            .filter(move |n| n.state == state && n.row_id == self.rows[i])
    }

    pub(crate) fn on_disk(&self, intent: &CaptureIntent) -> Result<OnDisk> {
        capture::inspect(self.root(), &intent.rel_path).map_err(fault("予定の場所を見る"))
    }
}

/// 行のテイクを、仕様の項目の欄に写したもの。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Item {
    /// `item` の値。
    pub(crate) state: &'static str,
    pub(crate) valid: usize,
    pub(crate) invalid: usize,
}

impl Item {
    /// 枠が無ければ `row` も無い。
    pub(crate) fn of(row: Option<&RowTakes>) -> Result<Self> {
        let Some(row) = row else {
            return Ok(Self {
                state: "Unrecorded",
                valid: 0,
                invalid: 0,
            });
        };
        let (bad, good): (Vec<_>, Vec<_>) = row.takes.iter().partition(|t| t.invalid);
        let state = match row.adopted {
            Some(id) if good.iter().any(|t| t.id == id) => "Adopted",
            Some(_) => {
                return Err(AdapterError::new("採用しているのが有効なテイクではない"));
            }
            None if !good.is_empty() => {
                return Err(AdapterError::new("有効なテイクがあるのに採用が無い"));
            }
            None if !bad.is_empty() => "AllInvalid",
            None => "Unrecorded",
        };
        Ok(Self {
            state,
            valid: good.len(),
            invalid: bad.len(),
        })
    }
}

/// 1テイクぶんを書き終えた書きかけ。
pub(crate) fn record(path: &Path) -> Result<PartialTake> {
    let mut part = PartialTake::create(path, MASTER_RATE_HZ).map_err(fault("書きかけを開く"))?;
    part.write(&samples()).map_err(fault("音を書く"))?;
    Ok(part)
}

/// 書きかけのファイルを消す。 電源が落ちて、書いていたものが残らなかったのと同じ。
pub(crate) fn lose_part(path: &Path) -> Result<()> {
    let mut part = path.as_os_str().to_owned();
    part.push(".part");
    std::fs::remove_file(part).map_err(fault("書きかけを失わせる"))
}

pub(crate) fn request<'a>(
    operation: &'a OperationId,
    capture: &'a CaptureId,
    valid: bool,
) -> Result<CommitRequest<'a>> {
    Ok(CommitRequest {
        operation,
        capture,
        frames: i64::try_from(TAKE_FRAMES).map_err(fault("長さ"))?,
        recorded_at: AT,
        invalid: InvalidReason::of(false, !valid),
    })
}

/// 一定振幅の音。 中身は判定に使わない。
fn samples() -> Vec<f32> {
    vec![0.2; TAKE_FRAMES]
}

/// 採用テイクの解析を済ませ、確認の要らない5値を置く。
///
/// 製品ではテイクを確定したあとに解析が走る。 書き出しは5値を要るが、録ってあるかの判定は
/// 要らない（`packaging::coverage_of`）ので、書き出しの直前にまとめて済ませる。
fn derive_missing(ledger: &mut Ledger) -> Result<()> {
    let missing = ledger
        .adopted_rows_without_oto()
        .map_err(fault("5値の無い行を読む"))?;
    if missing.is_empty() {
        return Ok(());
    }
    let adopted: Vec<(String, i32)> = ledger
        .rows_with_takes()
        .map_err(fault("行を読む"))?
        .into_iter()
        .filter(|r| missing.contains(&r.row_id))
        .filter_map(|r| r.adopted.map(|t| (r.row_id, t)))
        .collect();
    let analysis = TakeAnalysis::compute(&samples(), MASTER_RATE_HZ, &[220.0; 100], 0.005);
    for (row_id, take) in adopted {
        for alias in ledger
            .owned_aliases_of_row(&row_id)
            .map_err(fault("綴りを読む"))?
        {
            ledger
                .put_oto(take, &alias, &OTO, 1.0, None, false)
                .map_err(fault("5値を置く"))?;
            ledger
                .set_oto_state(take, &alias, "auto_confirmed")
                .map_err(fault("5値を確認済みにする"))?;
        }
        ledger
            .put_analysis(take, &analysis)
            .map_err(fault("解析を置く"))?;
    }
    Ok(())
}
