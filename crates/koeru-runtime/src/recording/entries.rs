//! テイクの原音設定の読み（SDL の `Take.entries`、`Take.analysis` の結果の側）。

use std::collections::BTreeMap;

use koeru_core::db::{TakeOto, koeru_oto};
use koeru_formats::wav::MASTER_RATE_HZ;
use koeru_model::alias::Method;
use koeru_model::oto::Oto;
use koeru_model::target::{self, TargetKey};

use super::Result;
use crate::error::RuntimeError;
use crate::session::ProjectReadSession;

/// テイクの原音設定の1件（SDL の `SettingEntry`）。
#[derive(Debug, Clone, PartialEq)]
pub struct TakeEntry {
    pub key: TargetKey,
    /// 作成時に固定した規則で描いた綴り。 鍵にしない（`DEC-TCD2G5`）。
    pub alias: String,
    /// 5値の位置（テイク先頭からの標本）。 並びは `Slot::ALL` と同じ。
    pub positions: [i64; 5],
    /// 値ごとの固定（`REQ-SPXC84`）。並びは `positions` と同じ。
    pub pinned: [bool; 5],
}

/// テイクに残っている推定の結果。
#[derive(Debug, Clone, PartialEq)]
pub struct TakeEstimate {
    /// 何で推定したかの札（`REQ-75FAYQ`）。 札を残す前に推定したテイクは持たない。
    pub aligner: Option<String>,
    /// テイクの確信度。 行の先頭に当たる原音設定のもの。
    pub confidence: f64,
}

impl ProjectReadSession {
    /// そのテイクの原音設定。 行を読む順。
    ///
    /// # Errors
    ///
    /// manifest か台帳を読めない。 行が生まない綴りが台帳にある。
    pub fn take_entries(&self, take_id: i32) -> Result<Vec<TakeEntry>> {
        let Some(take) = self.take(take_id)? else {
            return Ok(Vec::new());
        };
        let frames = u64::try_from(take.frames).unwrap_or_default();
        let otos = self.ordered_otos(take_id, &take.row_id)?;
        // 黙って落とすと、直した値が画面から消えたように見える。
        if !otos.unmapped.is_empty() {
            return Err(RuntimeError::UnmappedEntry);
        }
        Ok(otos
            .mapped
            .into_iter()
            .map(|(key, row)| TakeEntry {
                key,
                positions: model_oto(row.oto).positions(frames, MASTER_RATE_HZ),
                pinned: row.pinned,
                alias: row.alias,
            })
            .collect())
    }

    /// そのテイクに残っている推定の結果。 原音設定が1つも無ければ `None`。
    ///
    /// 有無は原音設定で決め、札では決めない。 推定し直しは札を置かず、別の行が持つ綴りだけの
    /// 行は札だけを置く。
    ///
    /// # Errors
    ///
    /// manifest か台帳を読めない。 行が生まない綴りがあっても落ちない。
    pub fn take_estimate(&self, take_id: i32) -> Result<Option<TakeEstimate>> {
        let Some(take) = self.take(take_id)? else {
            return Ok(None);
        };
        let otos = self.ordered_otos(take_id, &take.row_id)?;
        let first = otos.mapped.iter().map(|(_, row)| row).chain(&otos.unmapped);
        let Some(confidence) = first.map(|row| row.confidence).next() else {
            return Ok(None);
        };
        let fingerprint =
            self.with_ledger(|l| l.fingerprint_of(take_id).map_err(RuntimeError::from))?;
        Ok(Some(TakeEstimate {
            aligner: fingerprint.map(|f| f.aligner),
            confidence,
        }))
    }

    /// 台帳の原音設定に構造の鍵を付けて、行を読む順に並べる。
    ///
    /// 台帳は綴りで持つので、行から対象を描き直して突き合わせる。 解析はプリセットの方式で
    /// 綴りを作るので、そちらを先に見る。 枠の方式が違う行は、枠の方式でも描く。
    fn ordered_otos(&self, take_id: i32, row_id: &str) -> Result<Otos> {
        let mut rows: BTreeMap<String, TakeOto> = self
            .with_ledger(|l| l.take_otos(take_id).map_err(RuntimeError::from))?
            .into_iter()
            .map(|row| (row.alias.clone(), row))
            .collect();
        let mut out = Otos::default();
        if rows.is_empty() {
            return Ok(out);
        }
        let setup = self.setup()?;
        let line = self.with_ledger(|l| {
            l.row_units_of(row_id, setup.preset.set)
                .map_err(RuntimeError::from)
        })?;
        let mut take_matching = |method: Method, tone: i32| {
            for (target, _) in target::of_row(method, &line) {
                let alias = target::render(&setup.rules, method, &target);
                if let Some(row) = rows.remove(&alias) {
                    out.mapped.push((TargetKey { tone, target }, row));
                }
            }
        };
        let cells = self.subbank_summaries()?;
        let subbank = self
            .recording()?
            .rows()
            .iter()
            .find(|r| r.row_id == row_id)
            .map(|r| r.subbank);
        if let Some(cell) = cells.iter().find(|c| Some(c.id) == subbank) {
            take_matching(setup.preset.method, cell.tone);
            take_matching(cell.method, cell.tone);
        }
        out.unmapped = rows.into_values().collect();
        Ok(out)
    }
}

/// 台帳の1テイクぶんの原音設定。
#[derive(Debug, Default)]
struct Otos {
    /// 行を読む順。
    mapped: Vec<(TargetKey, TakeOto)>,
    /// 行が生むどの対象にも当たらない綴り。 綴りの順。
    unmapped: Vec<TakeOto>,
}

const fn model_oto(o: koeru_oto::Oto) -> Oto {
    Oto {
        offset_ms: o.offset_ms,
        consonant_ms: o.consonant_ms,
        cutoff_ms: o.cutoff_ms,
        preutterance_ms: o.preutterance_ms,
        overlap_ms: o.overlap_ms,
    }
}
