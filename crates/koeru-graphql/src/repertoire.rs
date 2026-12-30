//! 曲（`repertoire.graphql`）。

use std::sync::Arc;

use async_graphql::{Object, Result, SimpleObject};
use koeru_failure::Outcome;
use koeru_runtime::{ProjectReadSession, RepertoireSong};

use crate::problem::Unexpected;
use crate::scalars::SongId;

/// 曲の面。 曲は最初に引かれたときに1回だけ、まとめて読む
/// （[`ProjectReadSession::repertoire`]）。 曲ごとに台帳へ行かない。
#[derive(Debug)]
pub(crate) struct RepertoireFacet(pub(crate) Arc<ProjectReadSession>);

#[Object]
impl RepertoireFacet {
    async fn songs(&self) -> Result<Vec<Song>> {
        let facet = self
            .0
            .repertoire()
            .map_err(|e| Unexpected::of(&e, Outcome::NotCommitted, "repertoire.read"))?;
        Ok(facet.songs().iter().map(Song::of).collect())
    }
}

#[derive(SimpleObject, Debug)]
struct Song {
    id: SongId,
    title: String,
    in_bank: bool,
    license: String,
    note_count: i32,
}

impl Song {
    fn of(s: &RepertoireSong) -> Self {
        Self {
            id: SongId(s.id.clone()),
            title: s.song.title.clone(),
            in_bank: s.in_bank,
            license: s.song.provenance.license.clone(),
            note_count: i32::try_from(s.song.notes.len()).unwrap_or(i32::MAX),
        }
    }
}
