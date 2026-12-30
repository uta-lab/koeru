//! `meta/specs/requirements/project-lifecycle.fsl` と、録音から書き出しまでの実装。
//!
//! 項目 `i` は、収録音階で見分ける枠1つに当てる。 枠の録音リストは、必要な音をすべて
//! 1行に並べた自作のもの——1テイクで枠の被覆が満ち、仕様の「採用テイクがある」と
//! 「その枠は揃っている」が同じになる。
//!
//! つなぎ先は `ProjectRuntime`・台帳・`PartialTake`・`packaging::export`。 `Studio` は通さない。
//! 開くのに MFA のモデルが要り、いまは macOS でしか開けない（`DEC-ALN-016`）。
//! そのため `Studio` だけが持つ断りは、ここでは見えない（[`exclusions`]）。
//!
//! ## アダプタが数えるもの
//!
//! 残りの欄は台帳とファイルから読む。
//!
//! | 欄 | 理由 |
//! |---|---|
//! | `removed` | 消した枠は台帳に残らない |
//! | `crashes` | 落ちたことは台帳に書けない |
//! | `discarded` のうち、枠と一緒に消えたぶん | 枠を消すと、捨てた候補の予定も消える |
//!
//! ## アダプタが肩代わりする action
//!
//! どれも、受理するかは実装の答えで決める。
//!
//! | action | 実装に無いもの |
//! |---|---|
//! | `readopt_earlier_take` | 「前のテイクへ戻す」口。 戻す先はテイクを指して選ぶので、採用中でない有効なテイク、無ければ無効なテイクを選ぶ |
//! | `record_more_after_complete` | 完成後だけの録り足し。 完成かは `packaging::state` に聞き、録り方は普通の録音と同じ |
//! | `crash_*` | 落ちることそのもの。 実行時を閉じずに手放し、開き直したときの検証の報告で見る |
//!
//! ## 相手の無い手
//!
//! 録っていないのに確定する、候補が無いのに採る、のような手には、実在する別の相手を渡す。
//! 実在しない識別子を渡すと、実装の断りがどれだけ壊れていても「知らない」と断られて通る。
//!
//! | 手 | 渡す相手 | 実在しない識別子を使うとき |
//! |---|---|---|
//! | 録っていないときの確定と破棄 | 復旧候補でも録音中でもない予定すべて | そういう予定がどの行にも無い |
//! | 復旧候補が無い行の `recover_take` と `discard_recoverable` | その行の、復旧候補でも録音中でもない予定すべて | そういう予定がその行に無い |
//! | 戻す先が無い行の `readopt_earlier_take` | 別の行のテイク | テイクがどの行にも無い |

pub mod exclusions;
mod spec;

use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use fsl_testgen_rust::{Adapter, AdapterError, Object, Outcome, Rejection, wire};
use koeru_app_lib::packaging;
use koeru_audio::wav::{MASTER_RATE_HZ, PartialTake};
use koeru_core::analysis::TakeAnalysis;
use koeru_core::capture::{self, OnDisk};
use koeru_core::db::subbank::{NewSubbank, SubbankRefusal};
use koeru_core::db::{
    CaptureId, Commit, CommitRequest, IntentState, Ledger, LedgerError, NewIntent, OperationId,
    SessionSnapshot, koeru_oto::Oto,
};
use koeru_core::project::{Library, Manifest, Method, ProjectDir};
use koeru_model::alias::Method as AliasMethod;
use koeru_model::id::SubbankId;
use koeru_model::inventory::{UnitSet, units};
use koeru_model::presamp::Rules;
use koeru_model::reclist::Row;
use koeru_model::tone;
use koeru_runtime::{ProjectRuntime, WriterGuard};
use serde_json::{Value, json};

use exclusions::{Call, Procedure};

/// この仕様の場所。 リポジトリの根からの相対。
pub const SPEC_PATH: &str = "meta/specs/requirements/project-lifecycle.fsl";
/// 除いた場面の記録の場所。 リポジトリの根からの相対。
pub const EXCLUDED_PATH: &str = "crates/koeru-conformance/src/project_lifecycle/excluded.txt";

/// 項目ごとの収録音階（MIDI）。 並びが仕様の `ListItem` の番号。
const TONES: [i32; 2] = [60, 62];
const PRESET: &str = "single";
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

const REFUSED: Outcome = Outcome::Rejected(Some(Rejection::RequiresFailed));

type Result<T> = std::result::Result<T, AdapterError>;

/// 仕様の公開 action。
pub fn actions() -> impl Iterator<Item = &'static str> {
    spec::SPEC.actions.iter().map(|a| a.name)
}

/// `fslc drive` の相手方として応答する。 `work` の下に作業場所を作り、終わったら消す。
///
/// # Errors
///
/// 入出力に失敗したとき。
pub fn serve(work: &Path, input: impl BufRead, output: impl Write) -> io::Result<()> {
    let template = Arc::new(Template::create(work).map_err(io::Error::other)?);
    let connect = || ProjectLifecycle {
        template: Some(Arc::clone(&template)),
        ..ProjectLifecycle::new(work)
    };
    wire::serve(&spec::SPEC, connect, input, output)
}

/// [`Procedure`] を実装で走らせた結果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ran {
    /// 最後の手の直前の状態。
    pub before: Object,
    /// 最後の手を受理したか。
    pub accepted: bool,
}

/// 手順を実装で走らせる。
///
/// # Errors
///
/// 答えが出なかったとき、最後の手より前で断られたとき。
pub fn run_procedure(work: &Path, procedure: &Procedure) -> Result<Ran> {
    let mut adapter = ProjectLifecycle::new(work).leaving_part_file(procedure.leaves_part_file);
    adapter.reset()?;
    for call in procedure.setup {
        if adapter.step(call.0, &params_of(call))? != Outcome::Accepted {
            return Err(AdapterError::caused("手順の途中で断られた", call));
        }
    }
    let before = adapter.observe()?;
    let last = adapter.step(procedure.last.0, &params_of(&procedure.last))?;
    Ok(Ran {
        before,
        accepted: last == Outcome::Accepted,
    })
}

/// [`Call`] の引数を、仕様の形で書く。
#[must_use]
pub fn params_of(call: &Call) -> Object {
    call.1
        .map(|i| ("i".to_owned(), i.into()))
        .into_iter()
        .collect()
}

/// 落ちたときに、書いていたファイルがどこまで進んでいたか。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Progress {
    /// 何も残っていない。
    Nothing,
    /// 書きかけ（`.wav.part`）が残っている。
    PartFile,
    /// 確定した WAV がある。 台帳には載っていない。
    Finalized,
}

/// 仕様の action を実装に送り、実装の状態を仕様の欄で返す。
#[derive(Debug)]
pub struct ProjectLifecycle {
    work: PathBuf,
    /// 最初の `reset` で作る。
    template: Option<Arc<Template>>,
    live: Option<Live>,
    /// `crash_losing_take` が書きかけを残すか。
    leaves_part_file: bool,
}

impl ProjectLifecycle {
    /// `work` の下に、`reset` のたびに新しいライブラリを作る。
    #[must_use]
    pub fn new(work: &Path) -> Self {
        Self {
            work: work.to_path_buf(),
            template: None,
            live: None,
            leaves_part_file: false,
        }
    }

    /// 進行中のテイクを失う落ち方で、書きかけのファイルを残す
    /// （[`exclusions::Procedure::leaves_part_file`]）。
    const fn leaving_part_file(mut self, leaves: bool) -> Self {
        self.leaves_part_file = leaves;
        self
    }

    fn live(&mut self) -> Result<&mut Live> {
        self.live
            .as_mut()
            .ok_or_else(|| AdapterError::new("reset が済んでいない"))
    }
}

impl Adapter for ProjectLifecycle {
    fn reset(&mut self) -> Result<()> {
        // 前の作業場所を先に消す。
        self.live = None;
        let template = match &self.template {
            Some(t) => Arc::clone(t),
            None => Arc::clone(
                self.template
                    .insert(Arc::new(Template::create(&self.work)?)),
            ),
        };
        self.live = Some(Live::copy_of(&template, &self.work)?);
        Ok(())
    }

    fn step(&mut self, action: &str, params: &Object) -> Result<Outcome> {
        let losing = if self.leaves_part_file {
            Progress::PartFile
        } else {
            Progress::Nothing
        };
        let live = self.live()?;
        let item = || -> Result<usize> {
            params
                .get("i")
                .and_then(Value::as_u64)
                .and_then(|i| usize::try_from(i).ok())
                .filter(|i| *i < TONES.len())
                .ok_or_else(|| AdapterError::new("引数 i が項目の番号ではない"))
        };
        match action {
            "start_take" => live.start_take(item()?),
            "finalize_valid_take" => live.finish_take(true),
            "discard_invalid_take" => live.finish_take(false),
            "readopt_earlier_take" => live.readopt(item()?),
            "export_zip" => live.export(),
            "record_more_after_complete" => live.record_more(item()?),
            "crash_losing_take" => live.crash(losing),
            "crash_leaving_recoverable" => live.crash(Progress::Finalized),
            "recover_take" => live.recover(item()?),
            "discard_recoverable" => live.discard_recoverable(item()?),
            "add_subbank" => live.add_subbank(item()?),
            "remove_subbank" => live.remove_subbank(item()?),
            _ => Err(AdapterError::new("知らない action")),
        }
    }

    fn observe(&mut self) -> Result<Object> {
        self.live()?.observe()
    }
}

/// 録っている1回。
#[derive(Debug)]
struct Active {
    capture: CaptureId,
    part: PartialTake,
    path: PathBuf,
}

/// 台帳にもファイルにも残らず、アダプタが数えるもの。
#[derive(Debug, Default)]
struct Counted {
    removed: [u64; TONES.len()],
    discarded_with_subbank: [u64; TONES.len()],
    crashes: u64,
}

/// 欄の順に手放す。 開いたままのファイルは Windows では消せないので、`_library` を最後に置く。
#[derive(Debug)]
struct Live {
    template: Arc<Template>,
    dir: ProjectDir,
    /// `None` は落ちてから開き直すまでの間だけ。
    runtime: Option<Arc<ProjectRuntime>>,
    session_id: i32,
    active: Option<Active>,
    /// 項目ごとの枠と行。 消した枠も最後の値を持ち、無い枠を指したときの答えを実装に出させる。
    subbanks: [SubbankId; TONES.len()],
    rows: [String; TONES.len()],
    counted: Counted,
    _library: Workspace,
}

fn fault<E: std::fmt::Debug>(at: &'static str) -> impl FnOnce(E) -> AdapterError {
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
        | LedgerError::CaptureNotFinalized => Ok(REFUSED),
        e => Err(fault(at)(e)),
    }
}

/// 作ったばかりのプロジェクト。 場面ごとに、開く前のディレクトリをこれから写す。
///
/// 毎回作ると、書き込みを待つ時間が場面の数だけ積もる。 作るのは製品の口で、写すのは
/// 閉じたあとのファイルなので、開いてからの振る舞いは作りたてと変わらない。
#[derive(Debug)]
struct Template {
    library: Workspace,
    dir: ProjectDir,
    manifest: Manifest,
    list: Vec<Row>,
    rules: Rules,
}

/// 使い終わったら消すディレクトリ。
#[derive(Debug)]
struct Workspace(PathBuf);

impl Workspace {
    /// まだ無い場所を1つ決める。
    fn new(work: &Path) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        Self(work.join(format!(
            "project-lifecycle-{}-{}",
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
    fn create(work: &Path) -> Result<Self> {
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

impl Live {
    fn copy_of(template: &Arc<Template>, work: &Path) -> Result<Self> {
        let library = Workspace::new(work);
        copy_dir(&template.library.0, &library.0).map_err(fault("プロジェクトを写す"))?;
        let dir = Library::open(&library.0)
            .and_then(|l| l.open_project(template.dir.id()))
            .map_err(fault("写したプロジェクトを開く"))?;
        let mut live = Self {
            template: Arc::clone(template),
            dir,
            runtime: None,
            session_id: 0,
            active: None,
            subbanks: [SubbankId::new(0); TONES.len()],
            rows: Default::default(),
            counted: Counted::default(),
            _library: library,
        };
        live.open()?;
        for i in 0..TONES.len() {
            live.remember(i)?;
        }
        Ok(live)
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

    fn ledger(&self) -> Result<WriterGuard<'_>> {
        let runtime = self
            .runtime
            .as_ref()
            .ok_or_else(|| AdapterError::new("開いていない"))?;
        runtime
            .writer(runtime.lease())
            .map_err(fault("書き手を取る"))
    }

    /// 項目 `i` の枠と行の、いまの識別子を控える。
    fn remember(&mut self, i: usize) -> Result<()> {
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

    /// 録り始める。 手の順は `Studio::start_take_for` と同じで、予定を書いてから書きかけを開く。
    fn start_take(&mut self, i: usize) -> Result<Outcome> {
        let row_id = &self.rows[i];
        let root = self.dir.root();
        let folder = self.dir.audio_dir().join(tone::name(TONES[i]));
        let id = CaptureId::generate();
        let path = {
            let mut ledger = self.ledger()?;
            let generation = ledger
                .takes_of(row_id)
                .map_err(fault("テイクを読む"))?
                .len()
                + 1;
            let path = capture::free_take_path(&mut ledger, root, &folder, row_id, generation)
                .map_err(fault("置く場所を決める"))?;
            if let Err(e) = ledger.declare_capture(&NewIntent {
                capture: &id,
                row_id,
                session_id: self.session_id,
                rel_path: &capture::rel_path(root, &path),
                declared_at: AT,
            }) {
                return refused("予定を書く", e);
            }
            path
        };
        let mut part =
            PartialTake::create(&path, MASTER_RATE_HZ).map_err(fault("書きかけを開く"))?;
        part.write(&samples()).map_err(fault("音を書く"))?;
        self.active = Some(Active {
            capture: id,
            part,
            path,
        });
        Ok(Outcome::Accepted)
    }

    /// 録り終える。 ファイルを確定してから台帳へ載せる。
    fn finish_take(&mut self, valid: bool) -> Result<Outcome> {
        let Some(active) = self.active.take() else {
            // 録っていなければ、済んだ録音をもう一度確定しようとする。
            return self.try_each(&self.settled(None)?, |live, id| live.commit(id, valid));
        };
        active
            .part
            .finalize()
            .map_err(fault("ファイルを確定する"))?;
        self.commit(&active.capture, valid)
    }

    /// 復旧候補でも録音中でもない予定。 どれも仕様では手の相手にならない。 `i` は項目での絞り込み。
    fn settled(&self, i: Option<usize>) -> Result<Vec<CaptureId>> {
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
    fn try_each(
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

    fn commit(&self, id: &CaptureId, valid: bool) -> Result<Outcome> {
        let committed = self.ledger()?.commit_capture(&CommitRequest {
            operation: &OperationId::generate(),
            capture: id,
            frames: i64::try_from(TAKE_FRAMES).map_err(fault("長さ"))?,
            recorded_at: AT,
            valid,
        });
        match committed {
            Ok(Commit::Committed(_)) => Ok(Outcome::Accepted),
            Ok(Commit::Answered(_)) => Ok(REFUSED),
            Err(e) => refused("テイクを確定する", e),
        }
    }

    fn readopt(&mut self, i: usize) -> Result<Outcome> {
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

    fn export(&mut self) -> Result<Outcome> {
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
            // 断りのうち、完成していないことによるものだけ。 検査に落ちたのは素材の置き方の誤り。
            Err(e) if e.code == "package.incomplete_coverage" => Ok(REFUSED),
            Err(e) => Err(fault("書き出す")(e)),
        }
    }

    fn record_more(&mut self, i: usize) -> Result<Outcome> {
        let complete = {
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
            state.required_table_known && state.missing_aliases.is_empty()
        };
        if !complete {
            return Ok(REFUSED);
        }
        match self.start_take(i)? {
            Outcome::Accepted => self.finish_take(false),
            refused @ Outcome::Rejected(_) => Ok(refused),
        }
    }

    /// 実行時を閉じずに手放し、開き直す。 落ちたと数えるのは、開いたときの検証が、
    /// 録っていた1回をその形で見つけたとき。
    fn crash(&mut self, progress: Progress) -> Result<Outcome> {
        let before = self.leftovers()?;
        if let Some(active) = self.active.take() {
            match progress {
                Progress::PartFile => drop(active.part),
                Progress::Finalized => {
                    active
                        .part
                        .finalize()
                        .map_err(fault("ファイルを確定する"))?;
                }
                Progress::Nothing => {
                    drop(active.part);
                    let mut part = active.path.into_os_string();
                    part.push(".part");
                    std::fs::remove_file(part).map_err(fault("書きかけを失わせる"))?;
                }
            }
        }
        self.runtime = None;
        let report = self.open()?.open_report();
        let found = match progress {
            Progress::Nothing => report.abandoned > 0,
            Progress::PartFile => report.partial.len() > before.partial,
            Progress::Finalized => report.orphans.len() > before.orphaned,
        };
        if !found {
            return Ok(REFUSED);
        }
        self.counted.crashes += 1;
        Ok(Outcome::Accepted)
    }

    fn leftovers(&self) -> Result<Leftovers> {
        let intents = self.ledger()?.intents().map_err(fault("予定を読む"))?;
        let count = |s: IntentState| intents.iter().filter(|i| i.state == s).count();
        Ok(Leftovers {
            orphaned: count(IntentState::Orphaned),
            partial: count(IntentState::Partial),
        })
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

    fn recover(&self, i: usize) -> Result<Outcome> {
        match self.orphan_of(i)? {
            Some((id, _)) => self.commit(&id, true),
            None => self.try_each(&self.settled(Some(i))?, |live, id| live.commit(id, true)),
        }
    }

    fn discard_recoverable(&self, i: usize) -> Result<Outcome> {
        let Some((id, rel)) = self.orphan_of(i)? else {
            return self.try_each(&self.settled(Some(i))?, Self::discard);
        };
        let outcome = self.discard(&id)?;
        if outcome == Outcome::Accepted {
            // WAV を消すのは台帳の呼び出し側の持ち分（`Ledger::discard_capture`）。
            std::fs::remove_file(self.dir.root().join(rel))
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

    fn add_subbank(&mut self, i: usize) -> Result<Outcome> {
        let added = self
            .ledger()?
            .add_subbank(&NewSubbank {
                voice_color: None,
                method: AliasMethod::Single,
                preset_id: PRESET,
                tone: TONES[i],
                after: None,
                list: &self.template.list,
                rules: &self.template.rules,
            })
            .map_err(fault("枠を足す"))?;
        match added {
            Ok(_) => {
                self.remember(i)?;
                Ok(Outcome::Accepted)
            }
            Err(SubbankRefusal::Conflict { .. }) => Ok(REFUSED),
            Err(e) => Err(fault("枠を足す")(e)),
        }
    }

    fn remove_subbank(&mut self, i: usize) -> Result<Outcome> {
        let id = self.subbanks[i];
        let discarded = self.discarded(i)?;
        let removed = {
            let mut ledger = self.ledger()?;
            let shown = ledger
                .subbanks()
                .map_err(fault("枠を読む"))?
                .into_iter()
                .find(|s| s.id == id)
                .map_or(0, |s| s.takes);
            ledger
                .remove_subbank(id, shown)
                .map_err(fault("枠を消す"))?
        };
        let removed = match removed {
            Ok(r) => r,
            Err(
                SubbankRefusal::UnknownSubbank
                | SubbankRefusal::Recording
                | SubbankRefusal::RecoveryPending,
            ) => return Ok(REFUSED),
            Err(e) => return Err(fault("枠を消す")(e)),
        };
        // WAV を消すのは台帳の呼び出し側の持ち分（`Ledger::remove_subbank`）。
        for rel in &removed.files {
            std::fs::remove_file(self.dir.root().join(rel)).map_err(fault("テイクを消す"))?;
        }
        self.counted.removed[i] += 1;
        self.counted.discarded_with_subbank[i] += discarded;
        Ok(Outcome::Accepted)
    }

    /// 台帳に残っている、捨てた復旧候補の数。
    fn discarded(&self, i: usize) -> Result<u64> {
        let intents = self.ledger()?.intents().map_err(fault("予定を読む"))?;
        Ok(intents
            .iter()
            .filter(|n| n.state == IntentState::Discarded && n.row_id == self.rows[i])
            .map(|_| 1)
            .sum())
    }

    fn observe(&self) -> Result<Object> {
        let root = self.dir.root();
        let mut ledger = self.ledger()?;
        let subbanks = ledger.subbanks().map_err(fault("枠を読む"))?;
        let rows = ledger.rows_with_takes().map_err(fault("行を読む"))?;
        let intents = ledger.intents().map_err(fault("予定を読む"))?;
        let exported = ledger
            .has_been_exported()
            .map_err(fault("書き出しの記録を読む"))?;
        for release in ledger.releases().map_err(fault("書き出しの記録を読む"))? {
            if !self.dir.exports_dir().join(&release.archive_name).is_file() {
                return Err(AdapterError::new("書き出した記録があるのに、ZIP が無い"));
            }
        }
        drop(ledger);
        // 台帳に行があっても、録った音を読み戻せなければテイクは失われている。
        for take in rows.iter().flat_map(|r| &r.takes) {
            if !koeru_audio::wav::read(root.join(&take.rel_path))
                .is_ok_and(|w| w.samples.len() == TAKE_FRAMES)
            {
                return Err(AdapterError::new(
                    "台帳にあるテイクの WAV が読めないか、長さが録ったものと違う",
                ));
            }
        }

        let mut fields: [Object; 7] = Default::default();
        let [
            item,
            takes,
            invalid,
            recoverable,
            discarded,
            present,
            removed,
        ] = &mut fields;
        for (i, tone) in TONES.into_iter().enumerate() {
            let key = i.to_string();
            let subbank = subbanks.iter().find(|s| s.tone == tone);
            let row = subbank.and_then(|s| rows.iter().find(|r| r.subbank == s.id));
            let of_row = |s: IntentState| {
                intents
                    .iter()
                    .filter(move |n| n.state == s && n.row_id == self.rows[i])
            };

            let (state, valid_count, invalid_count) = match row {
                None => ("Unrecorded", 0, 0),
                Some(row) => {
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
                    (state, good.len(), bad.len())
                }
            };
            let mut candidates = 0;
            for orphan in of_row(IntentState::Orphaned) {
                match capture::inspect(root, &orphan.rel_path).map_err(fault("候補を見る"))? {
                    OnDisk::Finalized => candidates += 1,
                    OnDisk::Partial | OnDisk::Nothing => {
                        return Err(AdapterError::new("復旧候補の WAV が無い"));
                    }
                }
            }

            item.insert(key.clone(), json!(state));
            takes.insert(key.clone(), json!(valid_count));
            invalid.insert(key.clone(), json!(invalid_count));
            recoverable.insert(key.clone(), json!(candidates));
            discarded.insert(
                key.clone(),
                json!(
                    of_row(IntentState::Discarded).count() as u64
                        + self.counted.discarded_with_subbank[i]
                ),
            );
            present.insert(key.clone(), json!(subbank.is_some()));
            removed.insert(key, json!(self.counted.removed[i]));
        }

        let recording = match intents.iter().find(|n| n.state == IntentState::Open) {
            None => Value::Null,
            Some(open) => json!(
                self.rows
                    .iter()
                    .position(|r| *r == open.row_id)
                    .ok_or_else(|| AdapterError::new("録っている行がどの項目でもない"))?
            ),
        };
        let [
            item,
            takes,
            invalid,
            recoverable,
            discarded,
            present,
            removed,
        ] = fields;
        Ok(Object::from_iter([
            ("item".to_owned(), Value::Object(item)),
            ("takes".to_owned(), Value::Object(takes)),
            ("invalid".to_owned(), Value::Object(invalid)),
            ("recoverable".to_owned(), Value::Object(recoverable)),
            ("discarded".to_owned(), Value::Object(discarded)),
            ("present".to_owned(), Value::Object(present)),
            ("removed".to_owned(), Value::Object(removed)),
            ("recording".to_owned(), recording),
            (
                "handoff".to_owned(),
                json!(if exported { "Exported" } else { "NotExported" }),
            ),
            ("crashes".to_owned(), json!(self.counted.crashes)),
        ]))
    }
}

/// 落ちたあとに残っているものの数。
struct Leftovers {
    orphaned: usize,
    partial: usize,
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
