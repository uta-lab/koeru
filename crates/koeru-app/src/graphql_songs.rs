//! 契約の曲の口（[`SongHost`]）とアプリの口（[`ApplicationHost`]）の実装。

use std::sync::Arc;

use koeru_runtime::ProjectLease;
use koeru_runtime::application::{ApplicationHost, DiagnosticsDraft};
use koeru_runtime::host::HostFailure;
use koeru_runtime::repertoire::{PitchSwitch, PreviewLatency, Singing, SongHost};
use tauri::{AppHandle, Manager, Runtime};

use crate::commands::AppState;
use crate::diagnostics::Bundles;
use crate::graphql_host::{failure, in_project};
use crate::studio::Studio;

pub(crate) struct Songs<R: Runtime>(pub(crate) AppHandle<R>);

impl<R: Runtime> SongHost for Songs<R> {
    fn sing(&self, project: ProjectLease, song: &str) -> Result<Singing, HostFailure> {
        in_project(&self.0, project, |studio| {
            let sung = studio.sing_song(song).map_err(failure)?;
            Ok(Singing {
                playback: sung.playback,
                phrases: sung.phrases,
                dropped_phrases: sung.dropped_phrases,
                duration_ms: sung.duration_ms,
                switches: sung
                    .subbank_switches
                    .into_iter()
                    .map(|s| PitchSwitch {
                        note_index: s.note_index,
                        from: s.from,
                        to: s.to,
                    })
                    .collect(),
            })
        })
    }

    // `Studio` のロックを取らない。 読みの途中でテイクの確定を待たせない。
    fn preview_latency(&self) -> Vec<PreviewLatency> {
        self.0
            .try_state::<AppState>()
            .map(|state| state.preview_latency())
            .unwrap_or_default()
    }
}

pub(crate) struct Application(pub(crate) Arc<Bundles>);

impl ApplicationHost for Application {
    fn version(&self) -> String {
        env!("CARGO_PKG_VERSION").to_owned()
    }

    fn bundled_model_notice(&self) -> Result<String, HostFailure> {
        Studio::model_notice().map_err(failure)
    }

    fn draft_diagnostics(&self) -> Result<DiagnosticsDraft, HostFailure> {
        self.0.draft()
    }

    fn save_diagnostics(&self, id: &str) -> Result<Option<String>, HostFailure> {
        self.0.save(id)
    }
}
