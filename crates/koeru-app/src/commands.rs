//! Tauri のコマンド。判断はここに置かない。
//!
//! [`crate::studio::Studio`] を呼んで、結果を画面へ渡す形へ直すだけ。
//! 筋を足すときは `studio` 側に足す（GUI 無しで検査できる場所に置く）。
//!
//! # 待つものは `#[tauri::command(async)]` にする
//!
//! 素の `#[tauri::command]` はメインスレッドで走る。 Tauri のマクロは
//! 同期関数を `kind.block(...)` で呼び出しスレッドのまま実行するので、
//! そこで数秒かかると WebView ごと止まる——テイクの確定は
//! アライメントを含めて数秒かかる。
//!
//! `async` を付けると `spawn_blocking` に載る。 関数自体は同期のままで、
//! 本体を書き換えなくてよい。`std::sync::Mutex` の番人が await を跨がないので、
//! `tokio::sync::Mutex` へ替える必要も無い。
//!
//! 移すのは、録音・合成・ファイル・FFT・台帳（SQLite）に触るもの。
//! 即返るものを足すときは移さない。 スレッドプールへの往復が増えるだけになる。

use std::sync::{Arc, Mutex};

use futures_util::StreamExt as _;
use futures_util::stream;
use tauri::State;
use tokio::sync::watch;

use koeru_audio::backend::current as mac;
use koeru_failure::Class;
use koeru_runtime::ProjectRuntime;
use koeru_runtime::audio::{InputLeaseId, InputSeen, PlaybackId, PlaybackSeen, Watch};
use koeru_runtime::jobs::JobRuntime;
use koeru_runtime::repertoire::PreviewLatency;

use crate::error::{AppError, Result};
use crate::latency::Latencies;
use crate::playback_lease::PlaybackLog;
use crate::pump::Published;
use crate::studio::Studio;

/// アプリが持つ状態。1本の `Mutex` で囲む。
///
/// 音声のコールバックはこの `Mutex` を取らない（`Capture` の中はアトミック）。
/// ここが守るのは画面から来る操作の直列化だけ。
#[derive(Debug)]
pub struct AppState {
    studio: Mutex<Studio>,
    /// 背後の仕事の実行域（`REQ-JB00FB`、`DEC-BB77KC`）。あえて `studio` の外に置く。
    ///
    /// 待ち数がいちばん動くのはテイクの確定中で、そこが `studio` を握っている。
    /// 同じロックを通すと、出したい時間だけ止まる。 `JobRuntime` はアプリの寿命で1つ
    /// （`Studio` が作ったものの写し）なので、project を開く・移るたびに入れ替えない。
    /// 読む口は表のロックだけを短く握る（計算も受理も握らない）。
    jobs: Arc<JobRuntime>,
    /// アライナの札（`REQ-75FAYQ`）。 これも `studio` の外。 起動で読んだモデルは入れ替わらない。
    aligner: Arc<str>,
    /// デバイス一覧が変わった回数を読むための持ち手（`REQ-6N8YEM`）。これも `studio` の外。
    ///
    /// 見張りスレッド（`lib.rs`）が定期的に読む。 `finish_take` は `studio` を
    /// 数秒握ることがあるので、変化が無い間はロックを取らずに読みたい。
    /// [`AppState::follow_stream`] が揃える。
    device_watch: Arc<Mutex<Option<mac::DeviceListChangedHandle>>>,
    /// 開いている入力と、その包絡の知らせ（`REQ-H6C037`、`DEC-RM0QCP`）。これも `studio` の外。
    ///
    /// テイクの確定はアライメントを含めて数秒かかる。同じロックを通すと、
    /// その間ずっと波形が止まる。
    /// [`AppState::follow_stream`] が揃える。
    input: Mutex<Option<(InputLeaseId, watch::Receiver<Published>)>>,
    /// 最近の再生（`DEC-RM0QCP`）。これも `studio` の外。 出力枠の寿命で1つなので入れ替えない。
    playback: PlaybackLog,
    /// 開いているプロジェクトの実行時（`DEC-PN82FW`）。これも `studio` の外。
    ///
    /// T09 の GraphQL resolver は、ここから `ProjectRuntime` を取って `read` /
    /// `writer` へ貸与を添える。 `studio` のロックを取らない——`finish_take` が
    /// 数秒握るあいだ、読みを待たせないため。 [`AppState::open_project`] が開く・移る
    /// たびに入れ替え、[`AppState::close_project`] が空にする。
    ///
    /// **この枠は consumer への契約ではない**（`DEC-NWRM7M`）。 「いま開いている
    /// project」を大域の状態として公開するのではなく、resolver が要求に添えて
    /// 受け取った貸与と突き合わせるための入口。 貸与が合わなければ、実行時が
    /// `runtime.lease_expired` で断る。
    runtime: Arc<Mutex<Option<Arc<ProjectRuntime>>>>,
    /// 試唱の待ち時間の実測（`REQ-JB00FB`）。これも `studio` の外。
    latencies: Latencies,
}

impl AppState {
    /// 状態を作る。
    #[must_use]
    pub fn new(studio: Studio) -> Self {
        // 組み立てのときに1回だけ写しを取る。 `Studio` が持つものと同じ実体。
        let jobs = studio.jobs();
        let aligner = studio.aligner_identity();
        let latencies = studio.latencies();
        let playback = studio.playback_log();
        Self {
            studio: Mutex::new(studio),
            jobs,
            aligner,
            device_watch: Arc::new(Mutex::new(None)),
            input: Mutex::new(None),
            playback,
            runtime: Arc::new(Mutex::new(None)),
            latencies,
        }
    }

    /// 試唱の待ち時間の実測。 `studio` のロックを取らない。
    #[must_use]
    pub fn preview_latency(&self) -> Vec<PreviewLatency> {
        self.latencies.report()
    }

    /// いま開いているプロジェクトの実行時。 `studio` のロックを取らない。
    ///
    /// 開いていなければ `None`。 握り続けた持ち手は、閉じたあとに
    /// `runtime.lease_expired` で断られる。
    #[must_use]
    pub fn project_runtime(&self) -> Option<Arc<ProjectRuntime>> {
        self.runtime.lock().ok()?.clone()
    }

    /// 今のアライナの札。 `studio` のロックを取らない。
    pub(crate) fn aligner_identity(&self) -> Arc<str> {
        Arc::clone(&self.aligner)
    }

    /// 背後の仕事の実行域。 `studio` のロックを取らない。
    pub(crate) fn jobs(&self) -> Arc<JobRuntime> {
        Arc::clone(&self.jobs)
    }

    fn set_project_runtime(&self, runtime: Option<Arc<ProjectRuntime>>) {
        if let Ok(mut g) = self.runtime.lock() {
            *g = runtime;
        }
    }

    /// プロジェクトを開き、その実行時を返す（GraphQL の `openProject` の本体）。
    ///
    /// # Errors
    ///
    /// [`Studio::open_project`] の失敗。
    pub fn open_project(&self, id: uuid::Uuid) -> Result<Arc<ProjectRuntime>> {
        let mut s = lock(self)?;
        let opened = s.open_project(id);
        self.follow_stream(&s);
        // 失敗しても枠は `Studio` の実際の状態から取る。 別の音源へ移るのに失敗したら
        // 前の音源が開いたままなので、枠も前のまま（`Studio::open_project`）。
        let runtime = s.runtime();
        // 枠は `studio` のロックを放す前に入れ替える。 放してからだと、続けて開いた
        // 2つの要求のあいだで、枠が先の project に戻りうる。
        self.set_project_runtime(runtime.clone());
        opened?;
        // 開けたなら実行時はある。
        runtime.ok_or_else(poisoned)
    }

    /// プロジェクトを閉じる。 枠も空にする。
    ///
    /// 画面からは呼ばない（tauri-specta の操作にしない。`DEC-NWRM7M`）。
    /// T09 の GraphQL `closeProject` が呼ぶ。
    ///
    /// # Errors
    ///
    /// [`Studio::close_project`] の失敗。 閉じられなかったときは枠も触らない。
    pub fn close_project(&self) -> Result<()> {
        let mut s = lock(self)?;
        let closed = s.close_project();
        self.follow_stream(&s);
        closed?;
        self.set_project_runtime(None);
        Ok(())
    }

    /// 包絡とデバイスの見張りの持ち手を、`studio` が今持っているものに揃える。
    ///
    /// どちらも状態ロックの外から読むので、ここに写しがある。 ストリームを開く・落とす操作の
    /// あとに呼ぶ。 呼ばないと前のストリームの持ち手を読み続け、波形が止まったままになる。
    pub fn follow_stream(&self, studio: &Studio) {
        if let Ok(mut g) = self.device_watch.lock() {
            *g = studio.device_watch_handle();
        }
        if let Ok(mut g) = self.input.lock() {
            *g = studio.input_feed();
        }
    }

    /// 入力の包絡を観測する。 `studio` のロックを取らない。
    ///
    /// いま開いている入力と違えば、もう終わった流れを返す。
    pub(crate) fn watch_input(&self, input: InputLeaseId) -> Watch<InputSeen> {
        let held = self.input.lock().ok().and_then(|g| g.clone());
        match held {
            Some((id, published)) if id == input => crate::pump::frames(published),
            _ => stream::empty().boxed(),
        }
    }

    /// 再生の経過を観測する。 `studio` のロックを取らない。
    pub(crate) fn watch_playback(&self, playback: PlaybackId) -> Watch<PlaybackSeen> {
        self.playback.events(playback)
    }

    /// 見張りの1周。 前に確かめてからデバイス一覧が動いていれば、選択中のデバイスを
    /// 確かめ直す（`REQ-6N8YEM`）。 動いていなければ `studio` のロックを取らない。
    ///
    /// `seen` は最後に確かめた見張りと、そのときの回数。 見張りは開き直すたびに 0 から
    /// 数え直すので、回数だけを覚えると、入れ替わったあとの変化を見落とす。
    ///
    /// # Errors
    ///
    /// [`Studio::check_device`] の失敗。 `Mutex` が毒されている。
    pub fn check_device_list(&self, seen: &mut Option<SeenDeviceList>) -> Result<()> {
        let Some(watch) = self.device_watch.lock().ok().and_then(|g| g.clone()) else {
            return Ok(()); // デバイスを選んでいない。
        };
        let now = SeenDeviceList {
            count: watch.get(),
            watch,
        };
        if seen.as_ref() == Some(&now) {
            return Ok(());
        }
        *seen = Some(now);
        let mut studio = lock(self)?;
        let checked = studio.check_device();
        // 戻ったデバイスを開き直していれば、持ち手も新しくなっている。
        self.follow_stream(&studio);
        checked
    }

    /// テスト用。 背後で待っている仕事の数（`REQ-JB00FB`）。
    ///
    /// **`studio` のロックを取らない。** 待ち数がいちばん動くのはテイクの確定中で、そこが
    /// `studio` を握っている。 読むのは `JobRuntime` の表のロックだけ（短い）。
    /// 数えるのは待っている仕事で、走っているものは含めない（以前の `Workers::pending` と同じ）。
    #[cfg(feature = "test-hooks")]
    #[must_use]
    pub fn pending_count(&self) -> usize {
        self.jobs.counts().pending
    }

    /// テスト用。 状態ロックを握って `studio` を貸す。 ロックの外から待ち数が読めることを
    /// 見る試験が、ロックを握ったまま `pending_count` を呼ぶのに使う。
    ///
    /// # Panics
    ///
    /// `Mutex` が毒されているとき。
    #[cfg(feature = "test-hooks")]
    pub fn test_lock_studio(&self) -> std::sync::MutexGuard<'_, Studio> {
        lock(self).expect("毒されていない")
    }
}

/// 最後に確かめたデバイス一覧（[`AppState::check_device_list`]）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeenDeviceList {
    watch: mac::DeviceListChangedHandle,
    count: usize,
}

/// `Mutex` が毒されたときの失敗。
///
/// 毒されたら握り潰さない。 どこかのコマンドが panic した証拠で、
/// そのまま続けると壊れた状態の上で操作を重ねる。
pub(crate) fn lock(state: &AppState) -> Result<std::sync::MutexGuard<'_, Studio>> {
    state.studio.lock().map_err(|_| poisoned())
}

fn poisoned() -> AppError {
    AppError::new(
        "app.poisoned",
        Class::Internal,
        "内部状態が壊れている。開き直してほしい",
    )
}

/// 鳴らしている音を止める。
#[tauri::command(async)]
pub fn stop_preview(state: State<'_, AppState>) -> Result<()> {
    lock(&state)?.stop_preview();
    Ok(())
}

/// 書き出したものを、OS のファイルマネージャで見せる（`REQ-KW0AR4`）。
///
/// 受け取るのは `ReleaseId` だけ。 在り処は Rust が台帳から引く。
#[tauri::command(async)]
pub fn reveal_release(state: State<'_, AppState>, release: String) -> Result<()> {
    // 読めない識別子は、記録が無いのと同じ。
    let seq = release.parse().unwrap_or(-1);
    lock(&state)?.reveal_release(seq)
}

/// 開いている音源のフォルダを、OS のファイルマネージャで見せる（`REQ-KW0AR4`）。
///
/// 渡すものは無い。 在り処は Rust が開いている音源から引く。
#[tauri::command(async)]
pub fn reveal_project(state: State<'_, AppState>) -> Result<()> {
    lock(&state)?.reveal_project()
}
