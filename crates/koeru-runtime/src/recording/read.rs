//! 収録の面の読み（SDL の `RecordingFacet`）。 1つの版に固定したまま、引かれたときに組む。

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::Arc;

use koeru_core::db::{CaptureIntent, IntentState, RecordingRead, RowTakes, Take};
use koeru_core::guide::GuideTempo;
use koeru_core::inventory::{Unit, UnitSet, units};
use koeru_formats::frq::voiced;
use koeru_formats::wav::MASTER_RATE_HZ;
use koeru_model::id::{SubbankId, TakeId};
use koeru_model::target::{self, TargetKey};

use super::{Order, Remaining, Result, Setup, SubbankSummary, once, order, remaining, subbanks};
use crate::error::RuntimeError;
use crate::session::ProjectReadSession;
use crate::subbank::preset_of;
use crate::voice::rules_of;

/// 行を読むと録れる対象と、その綴り。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RowTarget {
    pub key: TargetKey,
    /// 作成時に固定した規則で描いた綴り。 鍵にしない（`DEC-TCD2G5`）。
    pub alias: String,
}

/// テイクの音高の記録（SDL の `PitchTrack`）。
#[derive(Debug, Clone, PartialEq)]
pub struct Pitch {
    /// 格子の間隔（マスターの標本数）。
    pub hop: u32,
    /// 格子ごとの F0（Hz）。 無声・無音は `None`。
    pub hz: Vec<Option<f64>>,
}

/// テイクの長さ（ミリ秒）。
#[must_use]
pub fn duration_ms(take: &Take) -> f64 {
    take.frames as f64 * 1000.0 / f64::from(MASTER_RATE_HZ)
}

impl ProjectReadSession {
    /// プロジェクトの作り方。 プリセットは manifest から、綴りの表は台帳の写しから。
    pub(super) fn setup(&self) -> Result<Arc<Setup>> {
        once(&self.plan.setup, || {
            let runtime = self.runtime.upgrade().ok_or(RuntimeError::LeaseExpired)?;
            let preset = preset_of(&runtime.dir().read_manifest()?);
            let rules = self.with_snapshot(|s| rules_of(s, preset.set))?;
            Ok(Setup { preset, rules })
        })
    }

    /// いまの録る順（`REQ-H7KYYF`）。 自動の移行を済ませた順を返すが、台帳には書かない。
    ///
    /// # Errors
    ///
    /// manifest か台帳を読めない、録音リストを作れない。
    pub fn recording_order(&self) -> Result<Arc<Order>> {
        once(&self.plan.order, || {
            let setup = self.setup()?;
            self.with_snapshot(|s| order(s, &setup))
        })
    }

    /// 枠の一覧を、進み具合と担当音域まで組んで。
    ///
    /// # Errors
    ///
    /// manifest か台帳を読めない。
    pub fn subbank_summaries(&self) -> Result<Arc<Vec<SubbankSummary>>> {
        once(&self.plan.subbanks, || {
            let setup = self.setup()?;
            self.with_snapshot(|s| subbanks(s, setup.preset))
        })
    }

    /// 残りの見積もり（`REQ-859NB4`, `DEC-7GMPAZ`）。
    ///
    /// # Errors
    ///
    /// manifest か台帳を読めない。
    pub fn remaining(&self) -> Result<Remaining> {
        let setup = self.setup()?;
        self.with_snapshot(|s| remaining(s, setup.preset))
    }

    /// 音高ごとの `(録り終えた行, その音高の行の総数)`（`REQ-M5YW6F`）。
    ///
    /// # Errors
    ///
    /// 台帳を読めない。
    pub fn progress_by_tone(&self) -> Result<BTreeMap<i32, (usize, usize)>> {
        self.with_snapshot(RecordingRead::progress_by_tone)
    }

    /// まだ採用テイクが無い行の数。 残量の見積もりが使う（`OBL-ZD1SGQ`）。
    ///
    /// # Errors
    ///
    /// 台帳を読めない。
    pub fn rows_without_take(&self) -> Result<u64> {
        self.with_snapshot(RecordingRead::remaining_rows)
    }

    /// この音源で最後に使ったマイク（`REQ-4GQKKD`）。
    ///
    /// # Errors
    ///
    /// 台帳を読めない。
    pub fn chosen_device(&self) -> Result<Option<String>> {
        self.with_snapshot(RecordingRead::last_device)
    }

    /// ガイドのテンポ（`REQ-XED0WY`、`DEC-0XVAY6`）。
    ///
    /// # Errors
    ///
    /// 台帳を読めない。
    pub fn guide_tempo(&self) -> Result<GuideTempo> {
        self.with_snapshot(RecordingRead::guide_tempo)
    }

    /// いま録っている1回の予定。 孤児と書きかけは入らない。
    ///
    /// # Errors
    ///
    /// 台帳を読めない。
    pub fn active_capture(&self) -> Result<Option<CaptureIntent>> {
        Ok(self
            .with_snapshot(RecordingRead::open_intents)?
            .into_iter()
            .find(|i| i.state == IntentState::Open))
    }

    /// プロジェクトの置き場所。 保存先の空きを引くのに使う。
    ///
    /// # Errors
    ///
    /// プロジェクトを閉じた。
    pub fn root(&self) -> Result<PathBuf> {
        let runtime = self.runtime.upgrade().ok_or(RuntimeError::LeaseExpired)?;
        Ok(runtime.dir().root().to_path_buf())
    }

    /// 行を、枠の並びの順に。 枠の中は正準順。 返すのは
    /// [`RecordingFacet::rows`](crate::RecordingFacet::rows) の中の位置。
    ///
    /// # Errors
    ///
    /// manifest か台帳を読めない。
    pub fn rows_in_order(&self, subbank: Option<SubbankId>) -> Result<Vec<usize>> {
        let cells = self.subbank_summaries()?;
        let facet = self.recording()?;
        Ok(cells
            .iter()
            .map(|cell| cell.id)
            .filter(|id| subbank.is_none_or(|wanted| wanted == *id))
            .flat_map(|id| {
                facet
                    .rows()
                    .iter()
                    .enumerate()
                    .filter(move |(_, row)| row.subbank == id)
                    .map(|(at, _)| at)
            })
            .collect())
    }

    /// この行を読むと録れる対象。 行の中の並びの順で、同じ綴りは最初の1つだけ。
    ///
    /// 台帳がこの行の綴りとして持つものだけを返す。 詰め直した行からは、ほかの行で録った
    /// 綴りが抜けている（`DEC-V4M7BS`）。
    ///
    /// # Errors
    ///
    /// manifest か台帳を読めない。
    pub fn row_targets(&self, row: &RowTakes) -> Result<Vec<RowTarget>> {
        let setup = self.setup()?;
        let cells = self.subbank_summaries()?;
        let Some(cell) = cells.iter().find(|c| c.id == row.subbank) else {
            return Ok(Vec::new());
        };
        let table = units(UnitSet::Extended);
        let line: Vec<Unit> = row
            .text
            .split_whitespace()
            .filter_map(|kana| table.iter().find(|u| u.kana == kana).cloned())
            .collect();
        let mut owned: BTreeSet<&str> = row.aliases.iter().map(String::as_str).collect();
        Ok(target::of_row(cell.method, &line)
            .into_iter()
            .filter_map(|(target, _)| {
                let alias = target::render(&setup.rules, cell.method, &target);
                owned.remove(alias.as_str()).then_some(RowTarget {
                    key: TargetKey {
                        tone: cell.tone,
                        target,
                    },
                    alias,
                })
            })
            .collect())
    }

    /// 確定のあとの解析が出した音高の記録。 解析がまだ置いていなければ `None`。
    ///
    /// # Errors
    ///
    /// 台帳を読めない。
    pub fn pitch_of(&self, take: i32) -> Result<Option<Pitch>> {
        Ok(self.analysis_of(TakeId::new(take))?.map(|a| Pitch {
            hop: a.hop_size(),
            hz: a.frq.f0.into_iter().map(voiced).collect(),
        }))
    }
}
