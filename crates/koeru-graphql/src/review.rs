//! 原音設定の1件と、その5値（`review.graphql`）。

use async_graphql::SimpleObject;
use koeru_runtime::recording::TakeEntry;

use crate::scalars::{EntryId, RowId, SamplePosition, TakeId};
use crate::target::{RecordingTarget, shape_of};

/// エントリ（原音設定の1件）。 エイリアスは表現で、鍵ではない（`DEC-TCD2G5`）。
#[derive(SimpleObject, Debug, Clone)]
pub(crate) struct SettingEntry {
    id: EntryId,
    alias: String,
    target: RecordingTarget,
    take: TakeId,
    row: RowId,
    boundaries: EntryBoundaries,
}

impl SettingEntry {
    /// 識別子はテイクと構造の鍵から作る。 綴りも、並びの番号も混ぜない。
    pub(crate) fn of(take_id: i32, row_id: &str, entry: &TakeEntry) -> Self {
        let [offset, consonant, cutoff, preutterance, overlap] =
            std::array::from_fn(|at| Boundary {
                position: SamplePosition(entry.positions[at]),
                pinned: entry.pinned[at],
            });
        Self {
            id: EntryId(format!("{take_id}/{}", shape_of(&entry.key.target))),
            alias: entry.alias.clone(),
            target: RecordingTarget::of(entry.key, &entry.alias),
            take: TakeId(take_id.to_string()),
            row: RowId(row_id.to_owned()),
            boundaries: EntryBoundaries {
                offset,
                consonant,
                cutoff,
                preutterance,
                overlap,
            },
        }
    }
}

/// 5値。 どれもテイクの先頭からの標本位置（`REQ-A90CFX`）。
#[derive(SimpleObject, Debug, Clone)]
struct EntryBoundaries {
    offset: Boundary,
    consonant: Boundary,
    cutoff: Boundary,
    preutterance: Boundary,
    overlap: Boundary,
}

#[derive(SimpleObject, Debug, Clone)]
struct Boundary {
    /// 負もありうる。 オーバーラップは左ブランクより前に置ける。
    position: SamplePosition,
    /// 人が固定した（`INV-A5TE05`）。
    pinned: bool,
}
