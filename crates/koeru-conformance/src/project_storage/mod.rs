//! `meta/specs/design/project-storage.fsl` と、録音を保存する実装。
//!
//! `project-lifecycle` が1手で書く「テイクの確定」を、この仕様は、予定を書く・書きかけを開く・
//! ファイルを確定する・台帳へ載せる、に割る。 つなぎ先と項目 `i` の当て方は
//! [`crate::project`]。 `Studio` は通さない。
//!
//! ## 欄をどこから読むか
//!
//! 台帳とファイルを、1手ごとに読み直す。
//!
//! | 欄 | 読むところ |
//! |---|---|
//! | `active` | 録音に使っている予定（`IntentState::Open`） |
//! | `recording`、`wav` | その予定の場所に、書きかけか確定した WAV があるか。 予定だけなら録っていない |
//! | `finalized` | 音階のディレクトリにある WAV の数。 無効なテイクのものは除く |
//! | `orphans`、`dismissed`、`abandoned` | その印の付いた予定 |
//! | `stale` | 書きかけだけが残った予定と、下に書くまだ見せていない放棄の印 |
//! | `receipt` | 最後に確定した操作の識別子で引いた受領証 |
//!
//! ## 仕様と実装で、書き方が違うところ
//!
//! 手の並びも使う人に見える結果も同じなので、ずれとせずに写す。
//!
//! | 仕様 | 実装 | 写し方 |
//! |---|---|---|
//! | 無効なテイクはファイルも行も持たず、予定だけ閉じる | WAV と行を残し、受領証も出す（`OBL-FFEJF4` の「無効として保存し」） | `finalized` と `closed_take` に数えず、`closed_other` に数える |
//! | 落ちたあと、放棄の印を付ける手が別にある | 開いたときの検証が、その場で付ける | `abandon_stale_intent` が来るまで `stale` として見せる |
//! | 完成後の録り足しは予定を経ない | 普通の録音と同じく予定を書く | その予定を `closed_other` から引く |
//! | 孤児を採っても受領証は変わらない | 孤児にも受領証を出す | 録り終えたときの操作の受領証だけを見る |
//!
//! ## アダプタが数えるもの
//!
//! `crashes`・`idle_crashes`・`ever_recovered`。 どれも台帳に書けない。
//!
//! ## アダプタが断る手
//!
//! 実装に聞く相手が無いもの。 ここが壊れても、この試験では見えない。
//!
//! | 手 | 断る理由 |
//! |---|---|
//! | その行の予定を録音に使っていないときの `start_take` | 書きかけの場所は予定からしか引けない |
//! | 書きかけを開いていないときの `finalize_file` | `PartialTake::finalize` は書きかけを使い切る |
//! | 録っていたところと合わない `crash_*` | 落ち方は、どこまで書いていたかで決まる |
//! | 録っている間の `abandon_stale_intent` | 検証は開くときにしか走らない |
//!
//! ## 受理するところまで届かない手
//!
//! `readopt_earlier_take`・`export_zip`・`record_more_after_complete` は、受理されるまでに9手
//! かかる。 `fslc` は場面を作らず、計画にも断られる側しか入らない。 受理したあとの状態は
//! `project_lifecycle` の試験が見る。
//!
//! ## 相手の無い手
//!
//! 何を渡すかは `project_lifecycle` と同じ。 送り直す操作がまだ無いときの
//! `retry_commit` には、済んだ予定を指す知らない操作を渡す。

pub mod exclusions;
mod spec;

use std::collections::BTreeMap;
use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use fsl_testgen_rust::{Adapter, AdapterError, Object, Outcome, wire};
use koeru_audio::wav::PartialTake;
use koeru_core::capture::OnDisk;
use koeru_core::db::{
    Answer, CaptureId, CaptureIntent, Commit, IntentState, LedgerError, OperationId,
};
use serde_json::{Value, json};

use crate::Conformance;
use crate::project::{
    Item, Project, REFUSED, Result, TONES, Template, fault, item_of, lose_part, record, request,
};

pub const CONFORMANCE: Conformance = Conformance {
    name: "project-storage",
    spec: &spec::SPEC,
    spec_path: "meta/specs/design/project-storage.fsl",
    excluded_path: "crates/koeru-conformance/src/project_storage/excluded.txt",
    // 1テイクの確定に4手かかる。 確定か孤児が1つあって、次を録っているところまで計画に入れる。
    depth: 6,
    exclusions: exclusions::EXCLUSIONS,
    procedures: exclusions::PROCEDURES,
    serve,
};

/// `work` の下に作業場所を作り、終わったら消す。
fn serve(work: &Path, input: &mut dyn BufRead, output: &mut dyn Write) -> io::Result<()> {
    let template = Arc::new(Template::create(work).map_err(io::Error::other)?);
    let connect = || ProjectStorage {
        template: Some(Arc::clone(&template)),
        ..ProjectStorage::new(work)
    };
    wire::serve(&spec::SPEC, connect, input, output)
}

/// 仕様の action を実装に送り、実装の状態を仕様の欄で返す。
#[derive(Debug)]
pub struct ProjectStorage {
    work: PathBuf,
    /// 最初の `reset` で作る。
    template: Option<Arc<Template>>,
    live: Option<Live>,
    /// `crash_losing_part` が書きかけを残すか。
    leaves_part_file: bool,
}

impl ProjectStorage {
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

    /// 書きかけを失う落ち方で、書きかけのファイルを残す。
    const fn leaving_part_file(mut self) -> Self {
        self.leaves_part_file = true;
        self
    }

    fn live(&mut self) -> Result<&mut Live> {
        self.live
            .as_mut()
            .ok_or_else(|| AdapterError::new("reset が済んでいない"))
    }
}

impl Adapter for ProjectStorage {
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
        self.live = Some(Live {
            part: None,
            last: None,
            counted: Counted::default(),
            project: Project::copy_of(&template, &self.work)?,
        });
        Ok(())
    }

    fn step(&mut self, action: &str, params: &Object) -> Result<Outcome> {
        let losing = Crash::LosingPart {
            leaves_file: self.leaves_part_file,
        };
        let live = self.live()?;
        let item = || item_of(params);
        match action {
            "declare_capture" => live.declare(item()?),
            "start_take" => live.start_take(item()?),
            "finalize_file" => live.finalize_file(),
            "commit_take" => live.commit_take(),
            "discard_invalid_take" => live.discard_invalid_take(),
            "retry_commit" => live.retry_commit(),
            "readopt_earlier_take" => live.project.readopt(item()?),
            "export_zip" => live.project.export(),
            "record_more_after_complete" => live.record_more(item()?),
            "crash_losing_part" => live.crash(losing),
            "crash_after_declare" => live.crash(Crash::AfterDeclare),
            "crash_leaving_orphan" => live.crash(Crash::LeavingOrphan),
            "adopt_orphan" => live.adopt_orphan(item()?),
            "dismiss_orphan" => live.project.discard_recoverable(item()?),
            "abandon_stale_intent" => live.abandon(item()?),
            _ => Err(AdapterError::new("知らない action")),
        }
    }

    fn observe(&mut self) -> Result<Object> {
        self.live()?.observe()
    }
}

/// どこまで書いたところで落ちたか。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Crash {
    /// 予定を書いたあと、書きかけを開く前。
    AfterDeclare,
    /// 書きかけに書いている途中。
    LosingPart {
        /// 開き直したときに、書きかけのファイルが残っているか。
        leaves_file: bool,
    },
    /// ファイルを確定したあと、台帳へ載せる前。
    LeavingOrphan,
}

impl Crash {
    /// 落ちる直前に、予定の場所にあるもの。
    const fn written(self) -> OnDisk {
        match self {
            Self::AfterDeclare => OnDisk::Nothing,
            Self::LosingPart { .. } => OnDisk::Partial,
            Self::LeavingOrphan => OnDisk::Finalized,
        }
    }
}

/// 台帳にもファイルにも残らず、アダプタが数えるもの。
#[derive(Debug, Default)]
struct Counted {
    crashes: u64,
    idle_crashes: u64,
    ever_recovered: bool,
    /// `abandon_stale_intent` が来て、`abandoned` として見せた放棄の印。
    abandoned: [usize; TONES.len()],
    /// 完成後の録り足し。
    recorded_more: [usize; TONES.len()],
}

/// 欄の順に手放す。 開いたままのファイルは Windows では消せないので、`project` を最後に置く。
#[derive(Debug)]
struct Live {
    /// 開いている書きかけ。
    part: Option<PartialTake>,
    /// 最後に録り終えた操作。 応答を失った consumer が、送り直すために持っているもの。
    last: Option<(OperationId, CaptureId)>,
    counted: Counted,
    project: Project,
}

impl Live {
    fn intents(&self) -> Result<Vec<CaptureIntent>> {
        self.project
            .ledger()?
            .intents()
            .map_err(fault("予定を読む"))
    }

    /// 録音に使っている予定と、その場所にあるもの。
    fn using(&self) -> Result<Option<(CaptureIntent, OnDisk)>> {
        let open = self
            .intents()?
            .into_iter()
            .find(|n| n.state == IntentState::Open);
        open.map(|n| {
            let disk = self.project.on_disk(&n)?;
            Ok((n, disk))
        })
        .transpose()
    }

    fn declare(&self, i: usize) -> Result<Outcome> {
        Ok(match self.project.declare(i)? {
            Some(_) => Outcome::Accepted,
            None => REFUSED,
        })
    }

    fn start_take(&mut self, i: usize) -> Result<Outcome> {
        match self.using()? {
            Some((intent, _)) if intent.row_id == self.project.rows[i] => {
                self.part = Some(record(&self.project.root().join(intent.rel_path))?);
                Ok(Outcome::Accepted)
            }
            _ => Ok(REFUSED),
        }
    }

    fn finalize_file(&mut self) -> Result<Outcome> {
        let Some(part) = self.part.take() else {
            return Ok(REFUSED);
        };
        part.finalize().map_err(fault("ファイルを確定する"))?;
        Ok(Outcome::Accepted)
    }

    fn commit_take(&mut self) -> Result<Outcome> {
        let Some((intent, _)) = self.using()? else {
            // 録っていなければ、済んだ録音をもう一度確定しようとする。
            return self
                .project
                .try_each(&self.project.settled(None)?, |p, id| p.commit(id, true));
        };
        let operation = OperationId::generate();
        let outcome = self.project.commit_as(&operation, &intent.capture, true)?;
        if outcome == Outcome::Accepted {
            self.last = Some((operation, intent.capture));
        }
        Ok(outcome)
    }

    /// 取りこぼしは録り終えてから分かるので、ファイルを確定してから無効として載せる。
    /// 順は `Studio::finish_capture` と同じ。
    fn discard_invalid_take(&mut self) -> Result<Outcome> {
        self.finalize_file()?;
        match self.using()? {
            Some((intent, _)) => self.project.commit(&intent.capture, false),
            None => self
                .project
                .try_each(&self.project.settled(None)?, |p, id| p.commit(id, false)),
        }
    }

    /// 送り直しには、先に確定したときの受領証がそのまま返る。
    fn retry_commit(&self) -> Result<Outcome> {
        let Some((operation, capture)) = &self.last else {
            return self
                .project
                .try_each(&self.project.settled(None)?, Self::retry_unknown);
        };
        let mut ledger = self.project.ledger()?;
        let receipt = ledger
            .receipt(operation)
            .map_err(fault("受領証を読む"))?
            .ok_or_else(|| AdapterError::new("確定した操作の受領証が無い"))?;
        let replayed = Answer::Replayed(receipt);
        // 製品は先に `answer_retry` に聞く。 聞かずに確定へ進んでも、同じ答えになる。
        let answered = ledger
            .answer_retry(operation, capture)
            .map_err(fault("送り直す"))?;
        let committed = ledger
            .commit_capture(&request(operation, capture, true)?)
            .map_err(fault("送り直す"))?;
        if answered.as_ref() == Some(&replayed) && committed == Commit::Answered(replayed) {
            Ok(Outcome::Accepted)
        } else {
            Err(AdapterError::new("送り直しの答えが、先の受領証と違う"))
        }
    }

    /// まだ確定していない操作の送り直し。 `capture` は済んだ録音か、知らない録音。
    fn retry_unknown(project: &Project, capture: &CaptureId) -> Result<Outcome> {
        let answer = project
            .ledger()?
            .answer_retry(&OperationId::generate(), capture);
        match answer {
            Ok(Some(Answer::Replayed(_))) => Ok(Outcome::Accepted),
            Ok(_) | Err(LedgerError::UnknownCapture) => Ok(REFUSED),
            Err(e) => Err(fault("送り直す")(e)),
        }
    }

    fn record_more(&mut self, i: usize) -> Result<Outcome> {
        if !self.project.is_complete()? {
            return Ok(REFUSED);
        }
        let Some((capture, path)) = self.project.declare(i)? else {
            return Ok(REFUSED);
        };
        record(&path)?
            .finalize()
            .map_err(fault("ファイルを確定する"))?;
        let outcome = self.project.commit(&capture, false)?;
        if outcome == Outcome::Accepted {
            self.counted.recorded_more[i] += 1;
        }
        Ok(outcome)
    }

    /// 実行時を閉じずに手放し、開き直す。 落ちたと数えるのは、開いたときの検証が、
    /// 録っていた1回をその形で見つけたとき。
    fn crash(&mut self, crash: Crash) -> Result<Outcome> {
        let Some((intent, disk)) = self.using()? else {
            // 録っていなければ、開き直しても何も変わらない。
            self.project.reopen()?;
            return Ok(REFUSED);
        };
        if disk != crash.written() {
            return Ok(REFUSED);
        }
        self.part = None;
        if crash == (Crash::LosingPart { leaves_file: false }) {
            lose_part(&self.project.root().join(&intent.rel_path))?;
        }
        let report = self.project.reopen()?;
        let is_this = |n: &CaptureIntent| n.capture == intent.capture;
        let found = match crash {
            Crash::AfterDeclare | Crash::LosingPart { leaves_file: false } => report.abandoned == 1,
            Crash::LosingPart { leaves_file: true } => report.partial.iter().any(is_this),
            Crash::LeavingOrphan => report
                .orphans
                .iter()
                .filter_map(|o| o.intent.as_ref())
                .any(is_this),
        };
        if !found {
            return Ok(REFUSED);
        }
        match crash {
            Crash::AfterDeclare => self.counted.idle_crashes += 1,
            Crash::LosingPart { .. } | Crash::LeavingOrphan => self.counted.crashes += 1,
        }
        Ok(Outcome::Accepted)
    }

    fn adopt_orphan(&mut self, i: usize) -> Result<Outcome> {
        let outcome = self.project.recover(i)?;
        self.counted.ever_recovered |= outcome == Outcome::Accepted;
        Ok(outcome)
    }

    /// 開いたときの検証が付けた印のうち、まだ見せていない1つを見せる。
    fn abandon(&mut self, i: usize) -> Result<Outcome> {
        let recording = matches!(
            self.using()?,
            Some((_, OnDisk::Partial | OnDisk::Finalized))
        );
        let marked = self
            .project
            .of_row(&self.intents()?, i, IntentState::Abandoned)
            .count();
        if recording || marked == self.counted.abandoned[i] {
            return Ok(REFUSED);
        }
        self.counted.abandoned[i] += 1;
        Ok(Outcome::Accepted)
    }

    fn item_with_row(&self, row_id: &str) -> Result<usize> {
        self.project
            .rows
            .iter()
            .position(|r| r == row_id)
            .ok_or_else(|| AdapterError::new("予定の行がどの項目でもない"))
    }

    /// 最後に録り終えた操作の受領証が指す項目。
    fn receipt(&self, intents: &[CaptureIntent]) -> Result<Option<usize>> {
        let Some((operation, _)) = &self.last else {
            return Ok(None);
        };
        let receipt = self
            .project
            .ledger()?
            .receipt(operation)
            .map_err(fault("受領証を読む"))?;
        receipt
            .map(|r| {
                intents
                    .iter()
                    .find(|n| n.capture == r.capture && n.take_id == Some(r.take_id))
                    .ok_or_else(|| AdapterError::new("受領証の指す予定が無いか、テイクが違う"))
                    .and_then(|n| self.item_with_row(&n.row_id))
            })
            .transpose()
    }

    fn observe(&self) -> Result<Object> {
        let project = &self.project;
        let intents = self.intents()?;
        let rows = project
            .ledger()?
            .rows_with_takes()
            .map_err(fault("行を読む"))?;
        project.check_wavs(&rows)?;

        let mut maps = BTreeMap::<&str, Object>::new();
        for i in 0..TONES.len() {
            let row = rows
                .iter()
                .find(|r| r.row_id == project.rows[i])
                .ok_or_else(|| AdapterError::new("項目の行が無い"))?;
            let found = Item::of(Some(row))?;
            let count = |s| project.of_row(&intents, i, s).count();
            let closed_with = |invalid| {
                let takes: Vec<i32> = row
                    .takes
                    .iter()
                    .filter(|t| t.invalid == invalid)
                    .map(|t| t.id)
                    .collect();
                project
                    .of_row(&intents, i, IntentState::Committed)
                    .filter(|n| n.take_id.is_some_and(|t| takes.contains(&t)))
                    .count()
            };
            let less = |all: usize, part: usize| {
                all.checked_sub(part)
                    .ok_or_else(|| AdapterError::new("アダプタの数えたものが、台帳より多い"))
            };

            let orphans = project.orphans(&intents, i)?;
            let unseen = less(count(IntentState::Abandoned), self.counted.abandoned[i])?;
            let open = intents
                .iter()
                .filter(|n| n.state.is_open() && n.row_id == project.rows[i])
                .count()
                + unseen;
            for (field, value) in [
                ("item", json!(found.state)),
                ("takes", json!(found.valid)),
                ("invalid", json!(found.invalid)),
                (
                    "finalized",
                    json!(less(wavs_in(&project.folder(i))?, found.invalid)?),
                ),
                ("orphans", json!(orphans)),
                ("dismissed", json!(count(IntentState::Discarded))),
                ("open", json!(open)),
                ("stale", json!(count(IntentState::Partial) + unseen)),
                ("abandoned", json!(self.counted.abandoned[i])),
                ("closed_take", json!(closed_with(false))),
                (
                    "closed_other",
                    json!(less(
                        count(IntentState::Discarded) + closed_with(true),
                        self.counted.recorded_more[i]
                    )?),
                ),
            ] {
                maps.entry(field).or_default().insert(i.to_string(), value);
            }
        }

        let using = self.using()?;
        let active = using
            .as_ref()
            .map(|(n, _)| self.item_with_row(&n.row_id))
            .transpose()?;
        let (wav, recording) = match using.map(|(_, disk)| disk) {
            None | Some(OnDisk::Nothing) => ("NoFile", None),
            Some(OnDisk::Partial) => ("Writing", active),
            Some(OnDisk::Finalized) => ("Finalized", active),
        };
        let mut state: Object = maps
            .into_iter()
            .map(|(field, values)| (field.to_owned(), Value::Object(values)))
            .collect();
        state.extend([
            ("recording".to_owned(), json!(recording)),
            ("wav".to_owned(), json!(wav)),
            (
                "ever_recovered".to_owned(),
                json!(self.counted.ever_recovered),
            ),
            (
                "handoff".to_owned(),
                json!(if project.exported()? {
                    "Exported"
                } else {
                    "NotExported"
                }),
            ),
            ("crashes".to_owned(), json!(self.counted.crashes)),
            ("active".to_owned(), json!(active)),
            ("receipt".to_owned(), json!(self.receipt(&intents)?)),
            ("idle_crashes".to_owned(), json!(self.counted.idle_crashes)),
        ]);
        Ok(state)
    }
}

/// `dir` にある、確定した WAV の数。 台帳に聞かずに数える。
fn wavs_in(dir: &Path) -> Result<usize> {
    let mut count = 0;
    for entry in std::fs::read_dir(dir).map_err(fault("音階のディレクトリを読む"))? {
        let path = entry.map_err(fault("音階のディレクトリを読む"))?.path();
        count += usize::from(path.extension().is_some_and(|x| x == "wav"));
    }
    Ok(count)
}
