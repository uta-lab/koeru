//! `meta/specs/requirements/project-lifecycle.fsl` と、録音から書き出しまでの実装。
//!
//! 項目 `i` の当て方とつなぎ先は [`crate::project`]。 `Studio` は通さないので、`Studio` だけが
//! 持つ断りは、ここでは見えない（[`exclusions`]）。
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

use fsl_testgen_rust::{Adapter, AdapterError, Object, Outcome, wire};
use koeru_audio::wav::PartialTake;
use koeru_core::db::subbank::{NewSubbank, SubbankRefusal};
use koeru_core::db::{CaptureId, IntentState};
use koeru_model::alias::Method as AliasMethod;
use serde_json::{Value, json};

use crate::Conformance;
use crate::project::{
    Item, PRESET, Project, REFUSED, Result, TONES, Template, fault, item_of, lose_part, record,
};

pub const CONFORMANCE: Conformance = Conformance {
    name: "project-lifecycle",
    spec: &spec::SPEC,
    spec_path: "meta/specs/requirements/project-lifecycle.fsl",
    excluded_path: "crates/koeru-conformance/src/project_lifecycle/excluded.txt",
    depth: 4,
    exclusions: exclusions::EXCLUSIONS,
    procedures: exclusions::PROCEDURES,
    serve,
};

/// `work` の下に作業場所を作り、終わったら消す。
fn serve(work: &Path, input: &mut dyn BufRead, output: &mut dyn Write) -> io::Result<()> {
    let template = Arc::new(Template::create(work).map_err(io::Error::other)?);
    let connect = || ProjectLifecycle {
        template: Some(Arc::clone(&template)),
        ..ProjectLifecycle::new(work)
    };
    wire::serve(&spec::SPEC, connect, input, output)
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

    /// 進行中のテイクを失う落ち方で、書きかけのファイルを残す。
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
        self.live = Some(Live {
            active: None,
            counted: Counted::default(),
            project: Project::copy_of(&template, &self.work)?,
        });
        Ok(())
    }

    fn step(&mut self, action: &str, params: &Object) -> Result<Outcome> {
        let losing = if self.leaves_part_file {
            Progress::PartFile
        } else {
            Progress::Nothing
        };
        let live = self.live()?;
        let item = || item_of(params);
        match action {
            "start_take" => live.start_take(item()?),
            "finalize_valid_take" => live.finish_take(true),
            "discard_invalid_take" => live.finish_take(false),
            "readopt_earlier_take" => live.project.readopt(item()?),
            "export_zip" => live.project.export(),
            "record_more_after_complete" => live.record_more(item()?),
            "crash_losing_take" => live.crash(losing),
            "crash_leaving_recoverable" => live.crash(Progress::Finalized),
            "recover_take" => live.project.recover(item()?),
            "discard_recoverable" => live.project.discard_recoverable(item()?),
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

/// 欄の順に手放す。 開いたままのファイルは Windows では消せないので、`project` を最後に置く。
#[derive(Debug)]
struct Live {
    active: Option<Active>,
    counted: Counted,
    project: Project,
}

impl Live {
    /// 録り始める。 手の順は `Studio::start_take_for` と同じで、予定を書いてから書きかけを開く。
    fn start_take(&mut self, i: usize) -> Result<Outcome> {
        let Some((capture, path)) = self.project.declare(i)? else {
            return Ok(REFUSED);
        };
        let part = record(&path)?;
        self.active = Some(Active {
            capture,
            part,
            path,
        });
        Ok(Outcome::Accepted)
    }

    /// 録り終える。 ファイルを確定してから台帳へ載せる。
    fn finish_take(&mut self, valid: bool) -> Result<Outcome> {
        let Some(active) = self.active.take() else {
            // 録っていなければ、済んだ録音をもう一度確定しようとする。
            return self
                .project
                .try_each(&self.project.settled(None)?, |p, id| p.commit(id, valid));
        };
        active
            .part
            .finalize()
            .map_err(fault("ファイルを確定する"))?;
        self.project.commit(&active.capture, valid)
    }

    fn record_more(&mut self, i: usize) -> Result<Outcome> {
        if !self.project.is_complete()? {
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
                    lose_part(&active.path)?;
                }
            }
        }
        let report = self.project.reopen()?;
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
        let intents = self
            .project
            .ledger()?
            .intents()
            .map_err(fault("予定を読む"))?;
        let count = |s: IntentState| intents.iter().filter(|i| i.state == s).count();
        Ok(Leftovers {
            orphaned: count(IntentState::Orphaned),
            partial: count(IntentState::Partial),
        })
    }

    fn add_subbank(&mut self, i: usize) -> Result<Outcome> {
        let added = self
            .project
            .ledger()?
            .add_subbank(&NewSubbank {
                voice_color: None,
                method: AliasMethod::Single,
                preset_id: PRESET,
                tone: TONES[i],
                after: None,
                list: &self.project.template.list,
                rules: &self.project.template.rules,
            })
            .map_err(fault("枠を足す"))?;
        match added {
            Ok(_) => {
                self.project.remember(i)?;
                Ok(Outcome::Accepted)
            }
            Err(SubbankRefusal::Conflict { .. }) => Ok(REFUSED),
            Err(e) => Err(fault("枠を足す")(e)),
        }
    }

    fn remove_subbank(&mut self, i: usize) -> Result<Outcome> {
        let id = self.project.subbanks[i];
        let discarded = self.discarded(i)?;
        let removed = {
            let mut ledger = self.project.ledger()?;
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
            std::fs::remove_file(self.project.root().join(rel)).map_err(fault("テイクを消す"))?;
        }
        self.counted.removed[i] += 1;
        self.counted.discarded_with_subbank[i] += discarded;
        Ok(Outcome::Accepted)
    }

    /// 台帳に残っている、捨てた復旧候補の数。
    fn discarded(&self, i: usize) -> Result<u64> {
        let intents = self
            .project
            .ledger()?
            .intents()
            .map_err(fault("予定を読む"))?;
        Ok(intents
            .iter()
            .filter(|n| n.state == IntentState::Discarded && n.row_id == self.project.rows[i])
            .map(|_| 1)
            .sum())
    }

    fn observe(&self) -> Result<Object> {
        let mut ledger = self.project.ledger()?;
        let subbanks = ledger.subbanks().map_err(fault("枠を読む"))?;
        let rows = ledger.rows_with_takes().map_err(fault("行を読む"))?;
        let intents = ledger.intents().map_err(fault("予定を読む"))?;
        drop(ledger);
        let exported = self.project.exported()?;
        self.project.check_wavs(&rows)?;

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
            let found = Item::of(row)?;

            item.insert(key.clone(), json!(found.state));
            takes.insert(key.clone(), json!(found.valid));
            invalid.insert(key.clone(), json!(found.invalid));
            recoverable.insert(key.clone(), json!(self.project.orphans(&intents, i)?));
            discarded.insert(
                key.clone(),
                json!(
                    self.project
                        .of_row(&intents, i, IntentState::Discarded)
                        .count() as u64
                        + self.counted.discarded_with_subbank[i]
                ),
            );
            present.insert(key.clone(), json!(subbank.is_some()));
            removed.insert(key, json!(self.counted.removed[i]));
        }

        let recording = match intents.iter().find(|n| n.state == IntentState::Open) {
            None => Value::Null,
            Some(open) => json!(
                self.project
                    .rows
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
