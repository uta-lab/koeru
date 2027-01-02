//! 確定したテイクの、見えている範囲だけの波形とスペクトログラム（`REQ-BV92MN`）。
//!
//! 位置はテイクの先頭からのミリ秒で受ける。 読むのは確定した WAV だけで、書き手も
//! 収録の状態も要らない。

use std::collections::HashMap;
use std::fs::File;
use std::sync::{Arc, Mutex, MutexGuard};

use koeru_core::db::Take;
use koeru_core::waveform::{self, MinMax, Mipmap, Spectrogram};
use koeru_failure::{Class, Failure};
use koeru_formats::wav::{self, Wav, WavError};

use crate::error::RuntimeError;
use crate::runtime::ProjectRuntime;

/// 段を持ち回すテイクの数。 3時間ぶんの段を全部持つとメモリが尽きる。
const CACHED_TAKES: usize = 8;

/// 波形の窓の画素数の上限（SDL の `ContractLimits.maxWaveformPixels`）。
///
/// 返す量は画素数に比例する。 8K の画面の幅が入る。
pub const MAX_WAVEFORM_PIXELS: usize = 8192;

/// スペクトログラムの窓のマスの数の上限（SDL の `ContractLimits.maxSpectrogramCells`）。
///
/// 1マスが1バイト。 4096 列 × 1024 段が入る。
pub const MAX_SPECTROGRAM_CELLS: usize = 1 << 22;

/// 窓を読めない。
#[derive(Debug, thiserror::Error)]
pub enum WindowError {
    #[error(transparent)]
    Runtime(#[from] RuntimeError),

    #[error(transparent)]
    Wav(#[from] WavError),
}

impl Failure for WindowError {
    fn code(&self) -> &'static str {
        match self {
            Self::Runtime(e) => e.code(),
            Self::Wav(e) => e.code(),
        }
    }

    fn class(&self) -> Class {
        match self {
            Self::Runtime(e) => e.class(),
            Self::Wav(e) => e.class(),
        }
    }
}

/// テイクごとに一度だけ積んだ波形の段。 テイクの ID で引く——確定したマスターは
/// 変わらない（`REQ-TZ67WK`）ので、中身が古くなることは無い。
#[derive(Debug, Default)]
pub(super) struct Waveforms(Mutex<Levels>);

/// テイクの ID から、段と標本化周波数へ。
type Levels = HashMap<i32, (Arc<Mipmap>, u32)>;

impl Waveforms {
    fn lock(&self) -> Result<MutexGuard<'_, Levels>, RuntimeError> {
        self.0.lock().map_err(|_| RuntimeError::Poisoned)
    }
}

/// ミリ秒の位置を標本の位置へ。 負は先頭。
fn sample_at(ms: f64, rate_hz: u32) -> usize {
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "位置はミリ秒から作る非負の値"
    )]
    let at = ((ms.max(0.0) / 1000.0) * f64::from(rate_hz)) as usize;
    at
}

impl ProjectRuntime {
    /// 見えている範囲の波形（`REQ-BV92MN`）。 上下の組を `pixels` 個まで。
    ///
    /// 読む量は画素数に比例する。 範囲の広さには比例しない。
    ///
    /// # Errors
    ///
    /// テイクの WAV を読めない。
    #[tracing::instrument(skip(self, take, from_ms, to_ms), fields(take_id = take.id))]
    pub fn waveform_window(
        &self,
        take: &Take,
        from_ms: f64,
        to_ms: f64,
        pixels: usize,
    ) -> Result<Vec<MinMax>, WindowError> {
        let (map, rate) = self.mipmap_of(take)?;
        Ok(map.window(sample_at(from_ms, rate), sample_at(to_ms, rate), pixels))
    }

    /// 見えている範囲のスペクトログラム（`REQ-BV92MN`）。
    ///
    /// 素材ファイル全体の STFT を一括で先行計算しない。
    ///
    /// # Errors
    ///
    /// テイクの WAV を読めない。
    #[tracing::instrument(skip(self, take, from_ms, to_ms), fields(take_id = take.id))]
    pub fn spectrogram_window(
        &self,
        take: &Take,
        from_ms: f64,
        to_ms: f64,
        columns: usize,
        rows: usize,
    ) -> Result<Spectrogram, WindowError> {
        let w = self.master_of(take)?;
        Ok(waveform::spectrogram(
            &w.samples,
            sample_at(from_ms, w.rate_hz),
            sample_at(to_ms, w.rate_hz),
            columns,
            rows,
        ))
    }

    /// 段を持ち回しているテイクの数。
    ///
    /// # Errors
    ///
    /// 内部の状態が壊れている。
    pub fn cached_waveforms(&self) -> Result<usize, RuntimeError> {
        Ok(self.recording.waveforms.lock()?.len())
    }

    fn mipmap_of(&self, take: &Take) -> Result<(Arc<Mipmap>, u32), WindowError> {
        let waveforms = &self.recording.waveforms;
        if let Some((map, rate)) = waveforms.lock()?.get(&take.id) {
            return Ok((Arc::clone(map), *rate));
        }
        // 読んで積むあいだはロックを握らない。 同時に2回積んでも、同じものができる。
        let w = self.master_of(take)?;
        let map = Arc::new(Mipmap::build(&w.samples));
        let mut held = waveforms.lock()?;
        if held.len() >= CACHED_TAKES {
            held.clear();
        }
        held.insert(take.id, (Arc::clone(&map), w.rate_hz));
        drop(held);
        Ok((map, w.rate_hz))
    }

    pub(super) fn master_of(&self, take: &Take) -> Result<Wav, WavError> {
        let mut file = File::open(self.dir().root().join(&take.rel_path))
            .map_err(|source| WavError::Io { op: "open", source })?;
        wav::read(&mut file)
    }
}
