//! 縦切りの組み立て。録って、聴けるまでを1本に繋ぐ。
//!
//! ここに Tauri は出てこない。アプリの筋を、GUI 無しで検査できるようにする。
//!
//! ## 通す順序
//!
//! 1. デバイスを選び、ストリームを開く（`recording-input.fsl` の手順どおり）
//! 2. 行を1つ録る（`.wav.part` → fsync → rename → DB コミット）
//! 3. 録音停止時に解析を確定させ、`.frq` を書く（`REQ-BZ2WHV`）
//! 4. 境界を見つけて oto の5値を導く
//! 5. 目標音高で合成して鳴らす
//!
//! 3 と 4 を録音停止の直後に済ませるのが要点。 後回しにすると、
//! 試唱のたびに WAV を読み直すことになる（`REQ-NM3H6P`）。
//!
//! ## 時間軸
//!
//! このモジュールの秒とサンプル数は、すべてマスターの時間軸で数える
//! （[`koeru_audio::wav::MASTER_RATE_HZ`]）。 デバイスのネイティブレートは
//! pump より下流には出てこない。

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use koeru_align::review::{ReviewError, ReviewQueue};
use koeru_audio::backend::current as mac;
use koeru_audio::wav::MASTER_RATE_HZ;
use koeru_audio::{Device, DeviceId, Session};
use koeru_core::analysis::{TakeAnalysis, TakeMetrics};
use koeru_core::db::{Answer, CaptureId, Ledger, Receipt};
use koeru_core::guide::GuideTempo;
use koeru_core::leak::LeakCheck;
use koeru_core::oto::Oto;
use koeru_core::project::{CoverageState, HandoffState, Library, Manifest, Method, ProjectDir};
use koeru_core::song::{self, Song, SongStatus};
use koeru_core::voice::{self, VoiceTint};
use koeru_core::waveform;
use koeru_failure::{Class, Failure};
use koeru_model::image_color::ImageColor;
use koeru_runtime::importing;
use koeru_runtime::jobs::{JobId, JobRuntime};
use koeru_runtime::time::now_rfc3339;
use koeru_runtime::{ProjectLease, ProjectRuntime, WriterGuard};
use uuid::Uuid;

use crate::capture_lease::{CaptureLease, TakeGuard};
use crate::error::{AppError, Result};
use crate::latency::{Case, Observed};
use crate::playback_lease::PlaybackLease;
use crate::preview::{PhraseCache, Sink};
use crate::take_analysis::TakeAnalysisOutput;

mod analysis;
mod audio;
mod devices;
mod distribution;
mod export;
mod oto_review;
mod playback;
mod project;
mod recording;
mod songs;
#[cfg(any(test, feature = "test-hooks"))]
mod test_hooks;
pub use distribution::{
    DistributionAnswer, DistributionDenied, DistributionSummary, PackagedSubbankChange,
    PackagedSubbankSummary, ReviseDistribution,
};
mod subbank;
pub use subbank::{
    AddSubbank, ReviseSubbank, SubbankAnswer, SubbankDenied, SubbankRemoval, SubbankSummary,
    Violation,
};

/// 単独音の収録音高。A3 を既定にする。
pub const DEFAULT_TONE_MIDI: i32 = 57;

/// 試唱の前処理をまとめる鍵（`OverflowPolicy::Coalesce`）。 待っている前処理は1つだけ。
const PRERENDER_KEY: &str = "prerender_songs";

/// これだけ測るまで、レイテンシの目標に収まっているかを言わない（`REQ-JB00FB`）。
///
/// 3回では中央値も p95 も意味が無い。
const LATENCY_MIN_SAMPLES: usize = 10;

/// 段を持ち回すテイクの数（`REQ-BV92MN`）。
///
/// 上限を置く。 3時間ぶんの段を全部持つとメモリが尽きる。
const MIPMAP_CACHE: usize = 8;

/// リングの容量（サンプル）。8秒ぶん。
///
/// 描画やディスクが詰まっても、この長さのあいだは取りこぼさない。
const RING_SECONDS: usize = 8;

/// 見失っていたデバイスが戻ったあとの、入力生死の再確認にかける時間（ミリ秒）。
///
/// 画面が使っている既定値と揃える（`ui/src/lib/levels.ts` の `PROBE_MS`）。
/// 自動では録音を始めない（`OBL-EJS1H4`）ので、ここは「つながっているか」を
/// もう一度確かめるだけ。
const DEVICE_RETURN_PROBE_MS: u64 = 400;

/// 主因ラベルを出しはじめる成分の値（`REQ-2MGP75` (3)）。
///
/// 自動確定と確認キューの切り分けには使わない。 そちらは合計所要時間の上限が
/// 決める（`REQ-585TAP` の「確信度の閾値は絶対値で固定せず、確認キューの運用で切る」）。
/// ここが決めるのは「どの成分を主因として名指すか」だけで、
/// 何件が確認に回るかには効かない。
const CAUSE_THRESHOLD: f64 = 0.5;

/// 分岐不一致の主因（`REQ-6J5W2S`, `DEC-TBV1Q1`）。 送信してよい固定文字列。
///
/// 確信度の成分より先に名指す。 キューの先頭に並べた理由がこれなので
/// （`ReviewQueue::queued`）、成分の主因を出すと並べた理由と食い違う。
const BRANCH_MISMATCH_CAUSE: &str = "branch.mismatch";

/// 取り込めない曲の理由（`importing::Diagnostic`）を、画面へ出す失敗に写す（`REQ-HY9FJS`）。
/// 取り込みと下見が同じものを通る。 何を取り込んでよいかは `koeru_runtime::importing` が決める。
///
/// 伝えるのは何番目の音符かだけ。 歌詞そのものは載せない——この失敗は
/// トレースにも残る（`AGENTS.md` #3）。
fn diagnostic_error(d: importing::Diagnostic) -> AppError {
    match d.problem {
        importing::Problem::NoteOutOfRange { note } => AppError::new(
            "song.note_out_of_range",
            Class::InvalidInput,
            format!(
                "{} 番目のノートの音高が、MIDI の範囲（0〜127）の外にある",
                note + 1
            ),
        ),
        importing::Problem::UnreadableLyrics => AppError::new(
            "app.unreadable_lyrics",
            Class::InvalidInput,
            "歌詞を読めないノートがある。仮名で書かれた UST / USTX を取り込む",
        ),
        importing::Problem::NoteNotOneMora { note } => AppError::new(
            "song.note_not_one_mora",
            Class::InvalidInput,
            format!(
                "{} 番目のノートに、1音ぶんではない歌詞が入っている。1ノートに1音（「きゃ」「ー」「っ」は1音）で書かれた UST / USTX を取り込む",
                note + 1
            ),
        ),
    }
}

/// 取り込みを断った理由を、画面へ出す失敗に写す。 台帳は変わっていない。
fn rejection_error(r: importing::Rejection) -> AppError {
    match r {
        importing::Rejection::TitleCount => AppError::new(
            "song.title_count",
            Class::InvalidInput,
            "題の数が曲の数と合わない",
        ),
        importing::Rejection::EmptyTitle => empty_title(),
        importing::Rejection::Unimportable(d) => diagnostic_error(d),
    }
}

/// キューの遷移が通らなかったことを、境界の失敗へ畳む。
///
/// 異常ではない。 状態機械の遷移条件を満たしていないだけなので、
/// 画面は押せない的として出せばよい。
fn review_error(e: ReviewError) -> AppError {
    AppError::from_failure(e)
}

/// 指した曲がバンクに無い。 読んだ一覧が古い。
///
/// `app.no_song` と `app.unknown_song` の2つを名乗っていたのを1つにした。
fn no_song() -> AppError {
    AppError::new("app.unknown_song", Class::Conflict, "その曲はバンクに無い")
}

fn empty_title() -> AppError {
    AppError::new("app.empty_title", Class::InvalidInput, "題が空")
}

/// 開いている音源が無い。 画面が開く前に読みに来た、または閉じたあとに届いた。
fn already_recording() -> AppError {
    AppError::new(
        "app.already_recording",
        Class::Rejected,
        "収録中は別の声を開けない。止めてから移ってほしい",
    )
}

fn no_project() -> AppError {
    AppError::new(
        "app.no_project",
        Class::Rejected,
        "プロジェクトを開いていない",
    )
}

fn non_nfc_names() -> AppError {
    AppError::new(
        "package.non_nfc_names",
        Class::Rejected,
        "受け取る側で見つからなくなる名前が残っている",
    )
}

/// 先頭の配布物へ書こうとした設定が、台帳に断られた。 画面が配布物を意識しない旧い口のための失敗。
fn refused_package_settings(r: koeru_core::db::shelf::DistributionRefusal) -> AppError {
    use koeru_core::db::shelf::DistributionRefusal as R;
    match r {
        R::Conflict { .. } => AppError::new(
            "package.archive_name_taken",
            Class::Conflict,
            "その配布名は別の配布物が使っている",
        ),
        R::VersionTaken => AppError::new(
            "package.version_taken",
            Class::Rejected,
            "その版は、この配布物でもう書き出している",
        ),
        R::UnknownDistribution | R::UnknownSubbank | R::LastOne => AppError::new(
            "package.unexpected_refusal",
            Class::Internal,
            "配布の設定が想定していない理由で断られた",
        ),
    }
}

fn unknown_slot() -> AppError {
    AppError::new(
        "review.unknown_slot",
        Class::InvalidInput,
        "知らない値の名前",
    )
}

/// 指したテイクが台帳に無い。 台帳の失敗と同じ code を名乗る。
fn unknown_take() -> AppError {
    koeru_core::db::LedgerError::UnknownTake.into()
}

/// 確認の進み具合（`REQ-585TAP`, `REQ-V30392`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReviewSummary {
    /// `align-review.fsl` の `ReviewMode`。
    pub mode: String,
    /// 確認待ちの件数。
    pub pending: usize,
    /// 検証で止まっている件数（`REQ-JM8TNV`）。
    pub blocked: usize,
    /// 確認にかかる見積もりの合計（秒）。
    pub estimated_seconds: u64,
    /// 上限（秒）。`DEC-KQJG7M` の合計5分。
    pub budget_seconds: u64,
    /// 上限を超えているか。超えていなければ個別確認をやめられない（`INV-PA4P17`）。
    pub exceeds_budget: bool,
    /// 切り出しが1つも取れていない行の数。
    ///
    /// キューには現れない。 エントリが無いので、確認の対象にすらならない
    /// ——それでも書き出しは止める（`INV-4Q5G7H` の趣旨）。
    pub missing: usize,
    /// WAV をまたいで重なっているエイリアスの数。
    ///
    /// エイリアスはエントリの識別子なので、重なると確認キューが片方を落とす。
    /// 落ちたほうは確認もされず `oto.ini` にも出ないので、書き出しを止める。
    pub conflicting: usize,
    /// まだ推定していないエントリの数。録り直しに回したものがここにいる。
    ///
    /// 確認待ちには数えない（`pending` は `InQueue` と `Blocked` だけ）。
    /// **書き出しは止める**ので、数えないまま「確認は済んだ」と出すと、
    /// 押して初めて断られる的になる。
    pub unestimated: usize,
    /// いま書き出してよいか。
    ///
    /// **画面がここを見る。** 件数から組み立て直させない——関門の条件は
    /// `ReviewQueue::may_export` が持っていて（`INV-4Q5G7H`）、
    /// 同じ規則を画面にも書くと片方だけが古くなる。
    pub may_export: bool,
    /// 確認を飛ばせる経路を必ず出す方式か（`REQ-V30392`）。
    pub allows_skipping: bool,
    /// その方式の到達水準。
    pub reach: String,
    pub exported: bool,
}

/// 確認キューの1件（`REQ-2MGP75`）。
#[derive(Debug, Clone, PartialEq)]
pub struct ReviewItem {
    /// このエントリを指す鍵（`crate::review::EntryKey`）。
    ///
    /// 画面はこれをそのまま返す。 **エイリアスでは指せない**——多音階は
    /// 同じ綴りを音高の数だけ持つ（`REQ-7PAXA8`）。
    pub key: String,
    /// 対象のエイリアス（`REQ-2MGP75` (1)）。画面に出す名前。
    pub alias: String,
    /// そのエイリアスを録った行。一覧の絞り込みに要る（`DEC-M2SG2E`）。
    pub row_id: String,
    /// 自動推定した5値（`REQ-2MGP75` (2)）。
    pub oto: Oto,
    /// 低確信度の主因（`REQ-2MGP75` (3)）。内訳を持たなければ `None`。
    pub cause: Option<String>,
    pub confidence: f64,
    pub state: String,
    /// 値ごとの固定（`REQ-SPXC84`）。並びは `Slot::ALL` と同じ。
    pub pinned: [bool; 5],
}

/// 開いているプロジェクト。
///
/// 台帳の書き手は [`ProjectRuntime`] が持つ（`DEC-PN82FW`、`DEC-J1GMM7`）。
/// ここが持つのは書き手の側の状態——確認キュー・綴りの表・収録セッション——と、
/// **プロジェクトの寿命を持つ写し**（[`ProjectCaches`]）。 `Open` が捨てられれば
/// 写しも一緒に捨てられるので、別のプロジェクトへ移っても前のものが残らない。
#[derive(Debug)]
struct Open {
    /// 書き手・読み手プール・貸与を持つ実行時。 `Arc` で配り、`AppState` が
    /// 状態ロックの外から読めるようにする（[`Studio::runtime`]）。
    runtime: Arc<ProjectRuntime>,
    /// この `Open` が開いたときの貸与。
    ///
    /// 実行時から毎回読み直さず、ここに持つ。 `Studio` が書き手へ添える貸与は
    /// 「自分が開いたもの」で、実行時が別の貸与へ入れ替わっていれば
    /// `runtime.lease_expired` で拾える。
    lease: ProjectLease,
    session_id: i32,
    /// エイリアスの綴りの表（`REQ-7JKQW6`, `DEC-34S7W5`）。
    ///
    /// 台帳の写しから組む（`DEC-99N2X1`）。 作るときに選んだ表で、あとから変わらない。
    /// 録音リストの生成・カバレッジ判定・試唱・書き出しが、**全部ここを通る**
    /// ——片方だけが差し替わると、歌える判定と実際に鳴る音がずれる。
    rules: koeru_core::presamp::Rules,
    /// 確認キュー（`REQ-585TAP`、`align-review.fsl`）。
    ///
    /// 開いている間だけ持つ写し。 正本は台帳で、ここは遷移の可否を判定する係
    /// （`crate::review`）。
    review: ReviewQueue,
    /// エイリアス → そのエントリを持つ採用テイク。書き戻す先。
    review_takes: HashMap<String, i32>,
    /// 開いたときに書き換えられていた `presamp.ini` を残したファイル名（`DEC-99N2X1`）。
    ///
    /// 本人が閉じるまで持つ。 画面は経路を移るたびに開き直すが、同じ音源なら
    /// ここを通らないので、1度きりの応答で返すと移った先で消える。
    presamp_restored: Option<String>,
    caches: ProjectCaches,
}

impl Open {
    /// 台帳の書き手。 **文の終わりで手放す。**
    ///
    /// 戻り値は `std::sync::Mutex` の guard そのもので、再入できない
    /// （[`ProjectRuntime::writer`]）。 別の `Studio` のメソッドを呼ぶあいだ、
    /// アライメント・合成・DSP・ファイルのコピー・待ちのあいだは持たない。
    /// `if let` / `match` / `for` の式に直接書くと本体のあいだ生き続けるので、
    /// 先に `let` で受けて値だけ持ち出す。
    fn writer(&self) -> Result<WriterGuard<'_>> {
        Ok(self.writer_raw()?)
    }

    /// [`Self::writer`] の、失敗を `AppError` へ畳まない形。 失敗をその場で記録する
    /// だけの経路（`Result` を返せない後始末）が使う。
    fn writer_raw(&self) -> std::result::Result<WriterGuard<'_>, koeru_runtime::RuntimeError> {
        self.runtime.writer(&self.lease)
    }

    fn dir(&self) -> &ProjectDir {
        self.runtime.dir()
    }
}

/// プロジェクトの寿命を持つ写し。
///
/// **`Studio` 直下に置かない。** 以前は `Studio` が持っていて、別のプロジェクトへ
/// 移っても捨てなかった。 テイクの ID は台帳ごとに 1 から振るので、A のテイク N の
/// 波形の段が、B のテイク N の波形として返った。
#[derive(Debug)]
struct ProjectCaches {
    /// フレーズ単位の合成結果（`REQ-0QA9JC`, `REQ-S2YZD7`）。
    ///
    /// 素材が変われば鍵が変わるので、同じプロジェクトの中では明示的に捨てなくても
    /// 古い結果は使われない（`REQ-5KJJ6R`）。 プロジェクトが変われば、ここごと捨てる。
    song_cache: Arc<Mutex<PhraseCache>>,
    /// 集めた F0 系列。話者音域を見るため（`REQ-KVA8A7`）。
    observed_f0: Vec<Vec<f64>>,
    /// 話者音域から決めた探索下限。まだ分からなければ `None`。
    f0_floor: Option<f64>,
    /// テイクごとの波形の段（`REQ-BV92MN`）。上限を置いて持ち回す。
    mipmaps: HashMap<i32, (Arc<waveform::Mipmap>, u32)>,
}

impl ProjectCaches {
    fn new() -> Self {
        Self {
            song_cache: Arc::new(Mutex::new(PhraseCache::new())),
            observed_f0: Vec::new(),
            f0_floor: None,
            mipmaps: HashMap::new(),
        }
    }
}

/// 録音している1回。 台帳の予定と同じ識別子を持つ（`DEC-D5XY1C`）。
#[derive(Debug, Clone)]
struct ActiveCapture {
    row_id: String,
    capture: CaptureId,
    /// このテイクの基準（`REQ-H70YXC`）。`Studio::xrun_baseline` を置き換える（T06c）。
    guard: TakeGuard,
}

/// 録音を確定する要求の結果（`DEC-NWRM7M`、`DEC-F4THVT`）。
#[derive(Debug)]
pub enum Finish {
    /// この要求でテイクを確定した。
    Committed {
        result: Box<TakeResult>,
        receipt: Receipt,
    },
    /// 確定せずに答えた。 送り直し・識別子の使い回し・もう閉じた録音で、テイクは増えていない。
    Answered(Answer),
    /// 落ちたあとに残った録音（孤児・書きかけ）。 本人が採るか捨てるまで確定しない
    /// （`REQ-SBRJ8T`）。
    RecoveryRequired,
}

/// 1つのテイクの結果。
#[derive(Debug, Clone, PartialEq)]
pub struct TakeResult {
    /// 台帳の ID。
    pub take_id: i32,
    pub row_id: String,
    pub duration_ms: f64,
    /// 絶対値の最大。`koeru_core::analysis::CLIP_THRESHOLD` 以上ならクリップ。
    pub peak: f32,
    /// 波形サムネイル（0〜255）。
    pub thumbnail: Vec<u8>,
    /// 導けた oto。発声が見つからなければ `None`。
    pub oto: Option<Oto>,
    /// 境界の確信度。
    pub confidence: Option<f64>,
    /// タイムスタンプが飛んだ回数（`REQ-H70YXC`）。
    pub discontinuities: usize,
    /// リングが満杯で捨てたサンプル数（`REQ-H70YXC`）。
    pub dropped: usize,
    /// レンダの失敗回数（`REQ-H70YXC`）。
    pub render_errors: usize,
    /// 取りこぼし・不連続・レンダの失敗のどれかが増えたので自動的に無効にした
    /// （`REQ-H70YXC`）。 同じフレーズがもう一度出てくる。
    pub invalidated: bool,
    /// 計測値（`REQ-XBTGR5`）。測るだけで、判定も指摘もしない。
    pub metrics: TakeMetrics,
    /// 押した瞬間より前から何ミリ秒ぶん遡れたか（`REQ-GDEXJ3`）。
    pub preroll_ms: f64,
    /// 確定のあとで落ちた工程（解析・`.frq`・原音設定・確認キュー）。
    ///
    /// **テイクは確定している**（`outcome` は `committed`）。 録り直しを求めない。
    /// 作れなかった派生物は、推定し直しで作り直せる。
    pub followup: Option<AppError>,
}

/// [`Studio::admit_take_analysis`] が受理した結果。
#[derive(Debug)]
struct DerivedTake {
    peak: f32,
    thumbnail: Vec<u8>,
    metrics: TakeMetrics,
    oto: Option<Oto>,
    confidence: Option<f64>,
    /// 最初に落ちた工程の失敗。 そこから先の派生物は無い。
    failure: Option<AppError>,
}

impl DerivedTake {
    /// 何も置いていない状態。 画面へ返す値だけは計算の出力から持つ。
    fn unplaced_from(analysis: &TakeAnalysis, measured: TakeMetrics) -> Self {
        Self {
            peak: analysis.peak,
            thumbnail: analysis.thumbnail.clone(),
            // 境界が分かる前の測り方。 揃えられれば置くときに測り直した値へ替わる。
            metrics: measured,
            oto: None,
            confidence: None,
            failure: None,
        }
    }

    /// 計算の出力はあるが、受理を始める前に断った（貸与が生きていない）。
    fn unplaced(output: &TakeAnalysisOutput) -> Self {
        Self::unplaced_from(&output.analysis, output.measured)
    }

    /// 計算の出力が無い（取り消し・期限切れ・公開の拒否・上限・計算の panic）。
    ///
    /// 画面へ返す値は手元の標本から作る。 波形の要約と最大値は F0 を要らない。 計測は境界が
    /// 分からないので、境界なしの測り方（アライメントが揃わなかったときと同じ）。
    fn from_samples(samples: &[f32], rate: u32, failure: AppError) -> Self {
        Self {
            peak: koeru_core::analysis::peak(samples),
            thumbnail: koeru_core::analysis::thumbnail(
                samples,
                koeru_core::analysis::THUMBNAIL_BUCKETS,
            ),
            metrics: TakeMetrics::measure(samples, rate, None, None),
            oto: None,
            confidence: None,
            failure: Some(failure),
        }
    }
}

/// 受理が途中で落ちたときの失敗（`JobRuntime::publish` の `admit` の `Err`）。
///
/// **置けたところまでの結果を一緒に持ち出す。** 公開の `Err` は失敗しか返せないが、画面へ
/// 返す値（波形の要約・計測）と置けた oto は、失敗しても返す（以前と同じ）。 仕事の状態は
/// `Failed`——失敗の code と分類は落ちた工程のもの。
struct Unfinished {
    /// `failure` は空。 取り出して [`Self::failure`] に入れてある。
    derived: Box<DerivedTake>,
    failure: AppError,
}

// 画面へ返す値（波形・計測）は利用者のデータなので、`Debug` には code だけを出す。
impl std::fmt::Debug for Unfinished {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Unfinished")
            .field("code", &self.failure.code)
            .finish_non_exhaustive()
    }
}

impl std::fmt::Display for Unfinished {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Display::fmt(&self.failure, f)
    }
}

impl std::error::Error for Unfinished {}

impl Failure for Unfinished {
    fn code(&self) -> &'static str {
        self.failure.code
    }

    fn class(&self) -> Class {
        self.failure.class.into()
    }
}

/// 残量の見積もり（`REQ-GF2NTS`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SpaceEstimate {
    /// まだ録っていない行の数。
    pub remaining_rows: u64,
    /// 残り全部に要るバイト数。
    pub required_bytes: u64,
    /// 保存先の空き。引けなければ `None`。
    pub available_bytes: Option<u64>,
    /// その残量で録りきれる件数（`REQ-GF2NTS`）。
    pub rows_that_fit: u64,
}

impl SpaceEstimate {
    /// 残り全部を録りきれるか。
    #[must_use]
    pub const fn is_sufficient(&self) -> bool {
        self.rows_that_fit >= self.remaining_rows
    }
}

/// 書き出す前の関門（`REQ-XBTGR5`, `REQ-BF3CAC`）。
///
/// 収録中は何も言わない。 ここでだけ、壊れた成果物が完成へ到達する経路を塞ぐ。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Preflight {
    /// NFC へ直した名前の数（`REQ-BF3CAC`）。
    pub renamed_to_nfc: usize,
    /// それでも NFC でない名前。残っていたら書き出さない。
    pub non_nfc_names: Vec<String>,
    /// フルスケールに達している採用テイク（行 ID と回数、`REQ-XBTGR5`）。
    pub clipped_takes: Vec<(String, u32)>,
}

impl Preflight {
    /// 書き出してよいか。
    ///
    /// 割れているテイクは止めない。 本人が承知のうえで配ることはありうる。
    /// 止めるのは、受け手の環境で見つからなくなる名前だけ。
    #[must_use]
    pub fn may_export(&self) -> bool {
        self.non_nfc_names.is_empty()
    }
}

/// プロジェクトの現在地。
#[derive(Debug, Clone, PartialEq)]
pub struct Progress {
    /// 次に録る行（`(id, 読み上げる文字列)`）。全部録れていれば `None`。
    pub next_row: Option<(String, String)>,
    /// 収録済み単位の数。
    pub covered: usize,
    /// 必要な単位の数。
    pub required: usize,
    /// 完成状態。
    pub coverage: CoverageState,
    /// 手渡し状態。完成判定はこれを見ない（`REQ-7Z970N`）。
    pub handoff: HandoffState,
    /// いま歌える曲の数（`REQ-TX88WX`）。カバレッジと常に両方出す。
    pub singable_songs: usize,
    /// バンクに入っている曲の数。0 でも成立する。
    pub songs_in_bank: usize,
    /// 残り所要時間（秒、`REQ-859NB4`）。固定の見積もり（`DEC-7GMPAZ`）。
    pub remaining_seconds: f64,
    /// 残りの行数（`REQ-859NB4`）。
    ///
    /// 時間だけで示さない。 時間は固定値の見積もりで桁しか合っていないが、
    /// 行数は数え上げなので正確。**両方出す。**
    pub remaining_rows: usize,
    /// 音高ごとの消化率（`REQ-M5YW6F`）。`(音高, 録り終えた行, 総行数)`。
    ///
    /// 詳細表示に置く欄。 [`singable_songs`](Self::singable_songs) は音高を
    /// 跨いだ実際の判定結果で、こちらを足し合わせたものではない。
    pub by_tone: Vec<(i32, usize, usize)>,
}

/// ライブラリに並ぶ音源1つ分（`DEC-M2SG2E` の声の並び）。
///
/// 名前と数だけでは足りない。 一覧に環と色を出すので、音源ごとに台帳を読む
/// （`Q-N5K70M`）。読めない音源も落とさず、読めたところまでを返す。
#[derive(Debug, Clone, PartialEq)]
pub struct LibraryEntry {
    pub id: Uuid,
    /// manifest が読めなければ `None`。
    pub manifest: Option<Manifest>,
    /// 台帳から読めた到達度。読めなければ `None`。 `migration` が `Current`
    /// でないときは読まない——一覧は読み取り専用で開き、台帳を移行しない。
    pub state: Option<VoiceState>,
    /// 台帳の migration の状態（`DEC-32RA06`）。
    pub migration: LibraryMigrationState,
}

/// 一覧に出す、台帳の migration の状態。 読み取り専用で開いて分かる範囲だけ。
///
/// 一覧はここで移行しない（`open_project` が移行する）。 `Current` のときだけ
/// [`LibraryEntry::state`] を読む。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LibraryMigrationState {
    /// 今の版（または台帳がまだ無い新規）。
    Current,
    /// バイナリの知っている版のうち、まだ当たっていないものがある。 開けば移行する。
    Pending,
    /// バイナリの知らない版で作られている。 このビルドでは開けない。
    Newer,
    /// 前回の移行が失敗した記録が残っている。 `project.db` は移行前のまま。
    Failed { code: String },
    /// 台帳の状態を読めなかった（開けない、壊れている）。
    Unknown,
}

/// 音源のいまの姿。環と色に要るもの一式。
#[derive(Debug, Clone, PartialEq)]
pub struct VoiceState {
    /// 表示名。ライブラリの一覧では manifest から別に読むので、そこでは空。
    pub display_name: String,
    /// 作り方。同上。
    pub method: String,
    /// 録音リストの行の数。同上。
    pub rows: u32,
    /// 収録済み単位の数。
    pub covered: usize,
    /// 必要な単位の数。
    pub required: usize,
    /// いま歌える曲の数（`REQ-TX88WX`）。
    pub singable_songs: usize,
    /// バンクに入っている曲の数。
    pub songs_in_bank: usize,
    /// 五十音の行ごとの `(収録済み, 全体)`。環1本につき1組（`DEC-ZKQGJ0`）。
    pub rings: Vec<(u32, u32)>,
    /// 声から作った色。1つも録れていなければ `None`（`DEC-V1HS9G`）。
    pub color: Option<VoiceTint>,
    /// 本人が選んだイメージカラー。 選んでいなければ `None`（`DEC-DE1SN0`）。
    /// 選んでいれば、声から作った色に勝つ。
    pub image_color: Option<ImageColor>,
}

/// 縦切りの本体。
#[derive(Debug)]
pub struct Studio {
    library: Library,
    /// 起動時にライブラリの置き場所について分かったこと（`DEC-2Q60RX`）。
    ///
    /// `open` は `library_root` だけを受け取り、この欄の既定は「まだ調べていない」。
    /// 呼び出し側（`crate::run`）が `library_root` を決める過程で既に調べているので、
    /// `open` が返した直後に `pub(crate)` の可視性で直接書き込む。 `open` の引数も
    /// メソッドも増やさない——studio.rs は他の変更と並行して触られるので、
    /// ここに触れる面を1つに絞る。
    pub(crate) boot: crate::LibraryBoot,
    /// 使うアライナ（`REQ-20TXB2`, `DEC-5G2CEN`）。
    ///
    /// MFA のモデルが読めれば MFA、読めなければ退避経路。
    /// 起動時に1度だけ選ぶ——テイクごとに 96MiB を読み直さない（`TGT-ALN-004`）。
    aligner: crate::align::Chosen,
    open: Option<Open>,
    /// キャプチャストリームと排出スレッド（`REQ-GDEXJ3`）。収録画面にいる間ずっと開いている。
    ///
    /// 落とす順序（Pump → Capture）は `CaptureLease` の `Drop` が型で守る
    /// （`crate::capture_lease`。T06c）。
    lease: Option<CaptureLease>,
    session: Session,
    /// 録音中の1回。
    recording: Option<ActiveCapture>,
    /// ガイドのフレーズ開始が、録音の何サンプル目に相当するか（`REQ-EDR6KC`）。
    ///
    /// 参考値。 切り出しの根拠にしない。ガイドが鳴っていなければ `None`。
    guide_offset_at_start: Option<i64>,
    /// 選んでいるデバイス。
    device: Option<DeviceId>,
    /// 選んでいるデバイスの見張り（`REQ-6N8YEM`）。
    ///
    /// 寿命は選択と同じで、ストリーム（`lease`）より長い。 見失うとストリームは落ちるが、
    /// 戻ったことを知らせるのはこの見張りだけ。
    watch: Option<mac::DeviceWatch>,
    /// アプリが触る前のゲイン。終了時にここへ戻す（`REQ-8MDQTW`）。
    gain_before: Option<(DeviceId, f32)>,
    /// 回り込みの検査結果（`REQ-6BHMK8`）。済むまで音高提示を鳴らさない。
    leak: Option<LeakCheck>,
    /// 全チャンネルに有意な信号があるか（`REQ-9FWDSQ`）。
    /// 真のときだけ、本人が「合成する」を選べる。
    may_mix: bool,
    /// 単一の出力枠（`DEC-7E2BE7`）。 音高提示・基準音・試唱・テイクの再生・
    /// 曲の試唱が、これを取り合う。 新しい出力を始める前に必ず前を止める。
    output: PlaybackLease,
    /// 背後で回す仕事（`REQ-A6W13F`, `REQ-2BNB31`、`DEC-BB77KC`）。
    ///
    /// 録音入力とは別のスレッド。 録音のコールバックを妨げない。
    /// **アプリの寿命で1つ。 `ProjectRuntime` の中には置かない**——project を移っても
    /// 作り直さず、貸与ごとに仕事を取り消す（`Self::release_project`）。
    /// `AppState` が写しを持ち、状態ロックの外から待ち数を読む（[`Self::jobs`]）。
    jobs: Arc<JobRuntime>,
    /// いちばん新しく積んだ試唱の前処理（[`Self::prerender_songs`]）。
    /// [`Self::stop_preview`] が取り消す（`REQ-E923SW`）。 解析は取り消さない。
    prerender: Option<JobId>,
    /// テスト用。 解析の期限を短くして、期限切れを実機の時間なしで作る。
    #[cfg(any(test, feature = "test-hooks"))]
    test_analysis_deadline: Option<std::time::Duration>,
    /// 試唱レイテンシの実測（`REQ-JB00FB`）。
    ///
    /// 押してから鳴るまでを場面ごとに溜める。 目標と比べられるようにする。
    observed: HashMap<Case, Observed>,
    /// この回に試唱を押したことがあるか。初回かどうかの判定（`REQ-JB00FB`）。
    ever_previewed: bool,
    /// テスト用。 実機無しで `check_device` の生死判定を差し込む
    /// （`crate::studio::tests`、`tests/device_loss.rs`）。
    ///
    /// 本番の経路は `mac::is_alive` を呼ぶ1つだけ——ここは答えを差し替える
    /// だけで、分岐そのものは増やさない。
    #[cfg(any(test, feature = "test-hooks"))]
    test_device_alive: Option<bool>,
}

/// 採用テイクから集めた素材。
#[derive(Default)]
struct Materials {
    /// エイリアスごとの WAV の場所。
    paths: HashMap<String, PathBuf>,
    /// エイリアスごとの周波数表（`REQ-S2YZD7`）。永続化するのはこれだけ。
    tables: HashMap<String, Vec<f64>>,
    /// エイリアスごとの oto。
    otos: HashMap<String, koeru_core::oto::Oto>,
}

/// 試唱の待ち時間の実測（`REQ-JB00FB`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LatencyRow {
    /// どの場面か。
    pub case: Case,
    /// 測った回数。
    pub count: usize,
    /// 中央値（ミリ秒）。
    /// 中央値（ミリ秒）。
    ///
    /// `u32` に落としてある。`Duration::as_millis` は `u128` を返すが、
    /// 試唱の待ち時間に 49 日の幅は要らない。 そのまま画面へ渡すと、
    /// JS の数値が正確に持てる範囲を超える型を境界に置くことになる。
    pub median_ms: Option<u32>,
    /// その場面の目標（ミリ秒）。
    /// その場面の目標（ミリ秒）。
    pub budget_ms: u32,
    /// 収まっているか。回数が少ないうちは `None`。
    pub meets: Option<bool>,
}

/// 歌わせた結果（`REQ-0QA00K`）。
#[derive(Debug, Clone, PartialEq)]
pub struct SungSong {
    pub title: String,
    pub phrases: usize,
    /// 鳴らせないので落としたフレーズの数（`REQ-0QA00K` (2)）。
    ///
    /// 落とした位置には何も挿さない。
    pub dropped_phrases: usize,
    /// 鳴らす長さ（ミリ秒）。
    pub duration_ms: f64,
    /// 音の高さの区画が切り替わった位置（`REQ-1MVSM3`）。
    ///
    /// > フレーズ内で切り替わった位置は記録し、原音設定側の確認対象として
    /// > 参照できるようにする
    ///
    /// 単音階では常に空。 切り替えは音符境界でのみ起きる——
    /// 1音符の途中で素材が変わると、1つの音の中で声が別人になる。
    pub subbank_switches: Vec<SubbankSwitch>,
}

/// 区画が切り替わった1箇所（`REQ-1MVSM3`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SubbankSwitch {
    /// 切り替わった音符の添字。ここから新しい区画になる。
    pub note_index: usize,
    /// 直前まで使っていた収録音高（MIDI）。
    pub from: Option<i32>,
    /// ここから使う収録音高。
    pub to: Option<i32>,
}

/// 確定したテイクの音高の記録（[`Studio::take_pitch`]）。
#[derive(Debug, Clone, PartialEq)]
pub struct TakePitch {
    /// 格子の間隔（マスターの標本数）。
    pub hop: u32,
    /// 格子ごとの F0（Hz）。 テイクの全長を覆う。 無声・無音は [`koeru_core::frq::UNVOICED`]。
    pub f0: Vec<f64>,
}

/// ガイドのテンポを変えた結果（`DEC-0XVAY6`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GuideTempoChange {
    /// 変えた。 値が前と同じなら何も書いていない。
    Set(GuideTempo),
    /// 録っている途中なので変えていない。 そのテイクは録り始めたセッションに属する。
    Recording,
}

/// 継ぎ足し先。
///
/// 合成スレッドが持つのは `Feed` だけ。 `AudioUnit` には触らない。
struct StreamSink {
    feed: mac::Feed,
}

impl Sink for StreamSink {
    fn push(&self, samples: &[f32]) {
        self.feed.push(samples);
    }
    fn seal(&self) {
        self.feed.seal();
    }
}

impl Studio {
    /// 開いているプロジェクトのディレクトリ。
    #[tracing::instrument(skip(self))]
    pub fn project_dir(&self) -> Result<&ProjectDir> {
        Ok(self.opened()?.dir())
    }

    fn display_name(&self) -> Result<String> {
        Ok(self.opened()?.dir().read_manifest()?.display_name)
    }

    /// 台帳の書き手。 **文の終わりで手放す**（`Open::writer`）。
    fn writer(&self) -> Result<WriterGuard<'_>> {
        self.opened()?.writer()
    }

    fn opened(&self) -> Result<&Open> {
        self.open.as_ref().ok_or_else(no_project)
    }

    fn opened_mut(&mut self) -> Result<&mut Open> {
        self.open.as_mut().ok_or_else(no_project)
    }
}

/// `Studio::open_armed_stream` に、どの FSL の遷移でストリームへ辿り着いたかを渡す。
///
/// `mac::open` の成否を確かめたあとにしか使わない——先に踏むと、
/// 開けなかったときに「選択したのに開けていない」半端な状態が残る。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SelectionOrigin {
    /// 本人が明示的に選んだ（`arm_device`）。 `Session::select_device` を使う。
    Fresh,
    /// 見失っていた同じデバイスが戻った（`Studio::on_device_returned`）。
    /// `Session::same_device_returned` を使う。
    Returned,
}

/// 一覧の変化のあと、選択済みデバイスの生死からどちらへ動くかを決める
/// （`REQ-6N8YEM`、`OBL-EJS1H4`）。
///
/// 純粋関数で、判断だけを持つ。 I/O も台帳も知らないので、実機・実プロジェクト
/// 無しで全網羅を試験できる（`crate::studio::tests::device_transition`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DeviceTransition {
    /// 何もしない（一覧は動いたが、選択中デバイスの生死は変わっていない）。
    None,
    /// 選択済みデバイスを見失った。
    Lost,
    /// 見失っていた同じデバイスが戻った。
    Returned,
}

fn device_transition(state: Device, selected_is_alive: bool) -> DeviceTransition {
    match (state, selected_is_alive) {
        (Device::Selected, false) => DeviceTransition::Lost,
        (Device::Lost, true) => DeviceTransition::Returned,
        // NotSelected のときは何も選んでいないので、生死は関係ない。
        // Selected で生きている／Lost で死んだままも、動かない。
        _ => DeviceTransition::None,
    }
}

/// 選択済みデバイスを見失っている間の操作の失敗（`REQ-6N8YEM`, `OBL-EJS1H4`）。
///
/// `koeru_audio::SessionError::DeviceState` は変種ごとに同じ code
/// （`recording.device_state`）を返すので、見失った、という専用の事情を
/// 画面へ伝えられない。ここでは `check_device` が状態を見て確定させたあとの
/// 話として、専用の code を1つ割り当てる（`koeru-audio` 側は変えない）。
fn device_lost() -> AppError {
    AppError::new(
        "recording.device_lost",
        Class::DeviceUnavailable,
        "マイクを見失った。つながっているか確かめてほしい",
    )
}

/// 破棄した進行中テイクの実ファイルを消す（`.wav` と、残っていれば `.wav.part`）。
///
/// **孤児の自動削除ではない**（`Studio::on_device_lost` の doc）。 消せなくても
/// 続ける——台帳の予定はもう閉じているので、ファイルが残っても孤児として
/// 次回の起動時検証（`REQ-BH5TQ4`）に出るだけで、収録は止まらない。
fn delete_capture_file(root: &std::path::Path, rel: &str) {
    let path = root.join(rel);
    let part = {
        let mut p = path.clone().into_os_string();
        p.push(".part");
        PathBuf::from(p)
    };
    for candidate in [path, part] {
        match std::fs::remove_file(&candidate) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => {
                // パスは載せない（トレースのホワイトリスト方針、`AGENTS.md` の禁止事項3）。
                koeru_failure::record(
                    "device_lost.delete_file_failed",
                    koeru_failure::io_class(&e),
                    koeru_failure::Outcome::NotCommitted,
                    "device_lost.delete_file",
                );
            }
        }
    }
}

/// 枠が作られたときの方式プリセット（`DEC-SN979J`）。 プリセットを持たない枠（移行前の
/// 古い project から作った枠）は `None` で、呼び出し側が project のプリセットへ倒す。
fn subbank_preset(
    ledger: &mut Ledger,
    subbank: koeru_model::id::SubbankId,
) -> Result<Option<koeru_core::preset::MethodPreset>> {
    Ok(ledger
        .subbanks()?
        .into_iter()
        .find(|s| s.id == subbank)
        .and_then(|s| s.preset_id)
        .and_then(|p| koeru_core::preset::by_id(&p)))
}

/// プロジェクトのエイリアス規則（`REQ-7JKQW6`, `DEC-34S7W5`, `DEC-99N2X1`）。
///
/// 台帳の写しから組む。 写しを持たない古いプロジェクトは同梱の既定。
///
/// **音源フォルダの `presamp.ini` を読まない。** あれは本人が中身を見るための控えで、
/// あとから書き換えられうる。台帳の綴りは作ったときの表で書かれている。
fn rules_of(
    ledger: &mut Ledger,
    set: koeru_core::inventory::UnitSet,
) -> Result<koeru_core::presamp::Rules> {
    Ok(ledger.presamp_snapshot()?.map_or_else(
        || koeru_core::presamp::Rules::builtin(set),
        |t| koeru_core::presamp::parse(&t).or_builtin(set),
    ))
}

/// ライブラリの一覧に出す migration の状態（`DEC-32RA06`）。
///
/// **`Studio` の外に置く。** 開いていない音源にも呼ぶので `self` に紐づかない
/// （`preset_of` と同じ理由）。 前回の移行が失敗した記録があれば、それを優先して出す
/// ——台帳は移行前のままなので、状態を読んでも `Pending` にしかならない。
fn library_migration_state(dir: &koeru_core::project::ProjectDir) -> LibraryMigrationState {
    if let Some(failure) = dir.migration_failure() {
        return LibraryMigrationState::Failed { code: failure.code };
    }
    match koeru_core::db::migration_state(&dir.db_path()) {
        Ok(koeru_core::db::MigrationState::Fresh | koeru_core::db::MigrationState::Current) => {
            LibraryMigrationState::Current
        }
        Ok(koeru_core::db::MigrationState::Pending) => LibraryMigrationState::Pending,
        Ok(koeru_core::db::MigrationState::Newer) => LibraryMigrationState::Newer,
        Err(_) => LibraryMigrationState::Unknown,
    }
}

/// manifest から方式プリセットを引く（`REQ-QSVF0D`）。
///
/// **`Studio` の外に置く。** ライブラリの一覧は、開いていない音源の manifest と
/// 台帳をその場で読むので、`self` に紐づいていると呼べない。
///
/// manifest が持つのは識別子だけ。 古いプロジェクトは識別子を持たないので、
/// 方式から引く（`Manifest::preset_id` は後から足した）。
fn preset_of(manifest: &Manifest) -> koeru_core::preset::MethodPreset {
    let multi = matches!(manifest.method, Method::MultiPitchSequential);
    manifest
        .preset_id
        .as_deref()
        .and_then(koeru_core::preset::by_id)
        .unwrap_or_else(|| {
            koeru_core::preset::builtin()
                .into_iter()
                .find(|p| manifest_method(p, multi) == manifest.method)
                .unwrap_or_else(|| {
                    koeru_core::preset::by_id("single")
                        .unwrap_or_else(|| unreachable!("同梱プリセットに single がある"))
                })
        })
}

/// manifest に書く方式（`REQ-QSVF0D`）。
///
/// 多音階かどうかで別の名前になる。 `project::Method` は方式と音階数を
/// 1つの列挙で持っているので、ここで畳む。
fn manifest_method(p: &koeru_core::preset::MethodPreset, multi_pitch: bool) -> Method {
    match (p.method, multi_pitch) {
        (koeru_core::alias::Method::Single, _) => Method::Single,
        (koeru_core::alias::Method::Cvvc, _) => Method::Cvvc,
        (koeru_core::alias::Method::Sequential, false) => Method::Sequential,
        (koeru_core::alias::Method::Sequential, true) => Method::MultiPitchSequential,
    }
}

/// 曲ごとの状態を、開いた台帳から求める（`REQ-WP18MC`, `REQ-TX88WX`, `REQ-0G4YNG`）。
///
/// [`Studio`] の外に置く。 ライブラリの一覧は、開いていない音源の台帳を
/// その場で開いて読むので、`self` に紐づいていると呼べない。
fn song_status_of(
    ledger: &mut Ledger,
    rules: &koeru_core::presamp::Rules,
    preset: koeru_core::preset::MethodPreset,
) -> Result<Vec<SongStatus>> {
    // 綴りで突き合わせる（`REQ-63528B`）。 **仮名で引いていた**ので、
    // 連続音や CVVC では必要集合と交わらず、曲が永久に「歌えない」ままだった。
    //
    // 枠ごとに渡す（`REQ-M5YW6F`, `DEC-SN979J`, `DEC-9VVVG0`）。 試唱と同じく、ノートごとに
    // そのノートが使える枠だけで、その枠の方式で解く。
    let cells = ledger.cells()?;
    let covered = ledger.covered_aliases_by_cell()?;
    let songs: Vec<(String, Song)> = ledger.songs_in_bank()?;
    // あと何行かは、フルリストの部分集合として数える（`REQ-3C7JZY`）。
    // 詰め直さないので、ここで渡すのは枠がいま使っている録音リストそのもの。
    let full_lists = full_lists_by_cell(ledger, rules, &cells, preset)?;
    Ok(song::status_of(
        &songs,
        rules,
        &cells,
        cells.default_color(),
        &covered,
        preset.set,
        &full_lists,
    ))
}

/// 枠ごとの方式プリセット（`REQ-QSVF0D`, `DEC-SN979J`）。
///
/// 枠が作られたときのプリセットを引く。 持たない枠（移行前の古い project から作った枠）は
/// project のプリセットへ倒す。 ただし枠の方式と合わないときは、その方式の同梱プリセットを
/// 使う——**方式の違う録音リストで、あと何行かを数えない。**
fn cell_presets(
    ledger: &mut Ledger,
    project: koeru_core::preset::MethodPreset,
) -> Result<std::collections::BTreeMap<koeru_model::id::SubbankId, koeru_core::preset::MethodPreset>>
{
    Ok(ledger
        .subbanks()?
        .into_iter()
        .map(|s| {
            let preset = s
                .preset_id
                .as_deref()
                .and_then(koeru_core::preset::by_id)
                .filter(|p| p.method == s.method)
                .or_else(|| Some(project).filter(|p| p.method == s.method))
                .or_else(|| {
                    koeru_core::preset::builtin()
                        .into_iter()
                        .find(|p| p.method == s.method)
                })
                .unwrap_or(project);
            (s.id, preset)
        })
        .collect())
}

/// 枠ごとの録音リスト（その枠の方式プリセットが作るもの、`REQ-3C7JZY`）。
fn full_lists_by_cell(
    ledger: &mut Ledger,
    rules: &koeru_core::presamp::Rules,
    cells: &koeru_model::subbank::Cells,
    project: koeru_core::preset::MethodPreset,
) -> Result<std::collections::BTreeMap<koeru_model::id::SubbankId, Vec<koeru_core::reclist::Row>>> {
    let presets = cell_presets(ledger, project)?;
    // 同じプリセットの枠が並ぶ（声色違いなど）。 リストの生成は枠の数だけ繰り返さない。
    let mut made: std::collections::BTreeMap<&'static str, Vec<koeru_core::reclist::Row>> =
        std::collections::BTreeMap::new();
    let mut out = std::collections::BTreeMap::new();
    for cell in cells.as_slice() {
        let preset = presets.get(&cell.id).copied().unwrap_or(project);
        if !made.contains_key(preset.id) {
            made.insert(
                preset.id,
                preset.reclist(rules).map_err(AppError::from_failure)?,
            );
        }
        if let Some(list) = made.get(preset.id) {
            out.insert(cell.id, list.clone());
        }
    }
    Ok(out)
}

/// 環と色を、開いた台帳から求める（`DEC-ZKQGJ0`, `DEC-V1HS9G`）。
///
/// 分母は環の総和で取る。 [`Progress`] はインベントリの件数を分母にしているが、
/// 環は台帳の録音リストから作るので、別々に数えると一覧の「30 / 144 音」と
/// 環の閉じ具合が食い違いうる。同じ出どころから両方を出す。
fn voice_state(
    ledger: &mut Ledger,
    rules: &koeru_core::presamp::Rules,
    preset: koeru_core::preset::MethodPreset,
) -> Result<VoiceState> {
    let rings = ledger.coverage_by_kana_row()?;
    let songs = song_status_of(ledger, rules, preset)?;
    let traits = voice::traits_of(&ledger.adopted_voice(MASTER_RATE_HZ)?);
    Ok(VoiceState {
        // 名前と作り方は manifest 側。ここは台帳しか見ない。
        display_name: String::new(),
        method: String::new(),
        rows: 0,
        covered: rings.iter().map(|(c, _)| *c as usize).sum(),
        required: rings.iter().map(|(_, t)| *t as usize).sum(),
        singable_songs: song::singable_count(&songs),
        songs_in_bank: songs.len(),
        rings,
        color: traits.as_ref().map(VoiceTint::from_traits),
        image_color: ledger.image_color()?,
    })
}

/// 録音リストの行の数。
fn count_rows(ledger: &mut Ledger) -> Result<u32> {
    Ok(u32::try_from(ledger.rows_with_takes()?.len()).unwrap_or(u32::MAX))
}

fn no_stream() -> AppError {
    AppError::new(
        "app.no_stream",
        Class::Rejected,
        "入力ストリームを開いていない",
    )
}

/// `ok_or_else` に渡すための同じもの。
fn no_stream_err() -> AppError {
    no_stream()
}

impl Drop for Studio {
    /// アプリが変更した OS 側のゲインを、終了時に元へ戻す（`REQ-8MDQTW`）。
    ///
    /// 戻さないと、利用者のマイクの設定を勝手に変えたままになる。
    /// KOERU を閉じたあとに別のアプリで小さすぎる／大きすぎる音になる。
    fn drop(&mut self) {
        // 試唱は止める順が決まっている（`stop_preview`）。 フィールドの宣言順に
        // 任せると、合成の待ち合わせが再生より先に来る。
        self.stop_preview();
        // キャプチャストリームと排出スレッドを先に落とす（順序は `CaptureLease` の
        // `Drop` が守る）。 ゲインを触るのはそのあと。
        self.lease = None;
        // 開いている音源の貸与も閉じる。 `AppState` の枠や T09 の resolver が
        // `Arc` を握り続けていても、`runtime.lease_expired` で断られる。
        if let Some(open) = self.open.take() {
            // 背後の仕事も、貸与ごと取り消す（`release_project`）。
            self.jobs.cancel_lease(&open.lease);
            if let Err(e) = open.runtime.close(&open.lease) {
                koeru_failure::record_failure(
                    &e,
                    koeru_failure::Outcome::NotCommitted,
                    "shutdown.close_project",
                );
            }
        }
        if let Some((device, before)) = self.gain_before.take()
            && let Err(e) = mac::write_gain(&device, before)
        {
            // 終了の途中なので、記録して諦める。 利用者のマイクの設定は変わったまま残る。
            koeru_failure::record_failure(
                &e,
                koeru_failure::Outcome::NotCommitted,
                "shutdown.restore_gain",
            );
        }
    }
}

/// `device_transition` の純粋な分岐を試験する。
///
/// `Studio::open` を要らない——`Session::device()` の3値と生死の2値の
/// 組み合わせだけで決まる（`REQ-6N8YEM`、`OBL-EJS1H4`）。 実機はもちろん
/// プロジェクトも無しで、書いていない OS 向けの組み立てでも同じ数だけ通る。
#[cfg(test)]
mod device_transition_tests {
    use super::{Device, DeviceTransition, device_transition};

    #[test]
    fn 選択中に見えなくなったら見失う() {
        assert_eq!(
            device_transition(Device::Selected, false),
            DeviceTransition::Lost
        );
    }

    #[test]
    fn 見失っていて同じ識別子が見えたら戻る() {
        assert_eq!(
            device_transition(Device::Lost, true),
            DeviceTransition::Returned
        );
    }

    #[test]
    fn 選択中で生きていれば何もしない() {
        assert_eq!(
            device_transition(Device::Selected, true),
            DeviceTransition::None
        );
    }

    #[test]
    fn 見失ったままなら何もしない() {
        // 一覧の変化が別のデバイスの着脱で、選択中のものはまだ見えない。
        assert_eq!(
            device_transition(Device::Lost, false),
            DeviceTransition::None
        );
    }

    #[test]
    fn 何も選んでいなければ何もしない() {
        // まだ選択していない・別のデバイスが挿さっただけ。生死の値は関係ない。
        assert_eq!(
            device_transition(Device::NotSelected, false),
            DeviceTransition::None
        );
        assert_eq!(
            device_transition(Device::NotSelected, true),
            DeviceTransition::None
        );
    }
}

// `Studio` を組む試験。 MFA を組んでいない OS では `Studio::open` が
// 設計どおり失敗する（`DEC-281C1R`）ので、モジュールごと外す——
// 中の1本だけ外すと `use super::*` が未使用になり、`-D warnings` で落ちる。
#[cfg(all(test, target_os = "macos", not(koeru_force_unsupported_backend)))]
mod tests {
    use super::*;
    use crate::take_analysis::{self, TakeFacts};
    use koeru_core::db::FinalizedTake;
    use koeru_runtime::jobs::{JobKind, JobSpec, Priority};

    /// 同じ音源を開き直しても、収録セッションを作り直さない。
    ///
    /// 作り直すと `session_id` が 0 に戻り、**開いたままのストリームで録った
    /// 次のテイクが `takes.session_id` の外部キーに当たって落ちる。**
    /// しかも落ちるのは WAV を確定させたあとで、ファイルだけが残る。
    ///
    /// 画面は面を移るたびにここを通る（`queries.ts` の `openProjectQuery` は
    /// `gcTime: 0`）ので、音・曲・テイクを行き来するだけで起きる。**踏んだ。**
    // MFA を組んでいない OS では `Studio::open` が設計どおり失敗する（`DEC-281C1R`）。
    #[cfg(all(target_os = "macos", not(koeru_force_unsupported_backend)))]
    #[test]
    fn 同じ音源を開き直してもセッションを作り直さない() {
        let root = std::env::temp_dir().join(format!("koeru-reopen-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);

        let mut studio = Studio::open(root.clone()).expect("ライブラリを開ける");
        let id = studio.create_project("試験用の音源").expect("作れる");
        studio.open_project(id).expect("開ける");

        // セッションを1つ始めさせる。
        let (row, _) = studio
            .progress()
            .expect("進み具合を引ける")
            .next_row
            .expect("次に録る行がある");
        studio.mark_recorded_for_test(&row).expect("印を付けられる");
        let started = studio.opened().expect("開いている").session_id;
        assert_ne!(started, 0, "セッションが始まっていること");

        studio.open_project(id).expect("開き直せる");
        assert_eq!(
            studio.opened().expect("開いている").session_id,
            started,
            "同じ音源を開き直したら、セッションは同じであること"
        );

        let _ = std::fs::remove_dir_all(&root);
    }

    /// テイクの名前は付け、変え、消せる。 空白だけの名前は消すのと同じで、既定の表示へ戻る。
    #[cfg(all(target_os = "macos", not(koeru_force_unsupported_backend)))]
    #[test]
    fn テイクに名前を付け_変え_消せる() {
        let root = std::env::temp_dir().join(format!("koeru-take-label-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let mut studio = Studio::open(root.clone()).expect("ライブラリを開ける");
        let id = studio.create_project("名前").expect("作れる");
        studio.open_project(id).expect("開ける");
        let (row, _) = studio
            .progress()
            .expect("進み具合を引ける")
            .next_row
            .expect("次に録る行がある");
        studio.mark_recorded_for_test(&row).expect("印を付けられる");
        let label_of = |s: &mut Studio| {
            let rows = s.rows_with_takes().expect("行を引ける");
            let r = rows
                .into_iter()
                .find(|r| r.row_id == row)
                .expect("行がある");
            r.takes
                .into_iter()
                .map(|t| (t.id, t.label))
                .next()
                .expect("テイクがある")
        };
        let (take, before) = label_of(&mut studio);
        assert_eq!(before, None, "付けるまでは名前を持たない");

        let named = studio
            .rename_take(take, Some("  ちょい明め "))
            .expect("付けられる")
            .expect("テイクがある");
        assert_eq!(
            named.label.as_deref(),
            Some("ちょい明め"),
            "前後の空白は落とす"
        );
        assert_eq!(label_of(&mut studio).1.as_deref(), Some("ちょい明め"));

        studio.rename_take(take, Some("本命")).expect("変えられる");
        assert_eq!(label_of(&mut studio).1.as_deref(), Some("本命"));

        let cleared = studio
            .rename_take(take, Some("   "))
            .expect("消せる")
            .expect("テイクがある");
        assert_eq!(cleared.label, None, "空白だけは消すのと同じ");
        studio.rename_take(take, Some("本命")).expect("付け直せる");
        studio.rename_take(take, None).expect("消せる");
        assert_eq!(label_of(&mut studio).1, None);

        assert!(
            studio
                .rename_take(take + 1000, Some("無い"))
                .expect("失敗にしない")
                .is_none(),
            "無いテイクは値で返す"
        );

        let _ = std::fs::remove_dir_all(&root);
    }

    /// 確定のあとの解析が置いた F0 を、`.frq` の格子のまま読める。 解析がまだ置いていない
    /// テイクは値で「無い」と返し、無いテイクは失敗にする。
    #[cfg(all(target_os = "macos", not(koeru_force_unsupported_backend)))]
    #[test]
    fn 確定したテイクの音高の記録を読める() {
        let root = std::env::temp_dir().join(format!("koeru-take-pitch-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let mut studio = Studio::open(root.clone()).expect("ライブラリを開ける");
        let id = studio.create_project("音高").expect("作れる");
        studio.open_project(id).expect("開ける");
        let rows = studio.rows_with_takes().expect("行を引ける");

        let analysed = studio
            .seed_material_for_test(&rows[0].row_id)
            .expect("置ける");
        let pitch = studio
            .take_pitch(analysed)
            .expect("読める")
            .expect("解析が置いてある");
        assert_eq!(pitch.hop, koeru_core::frq::HOP_SIZE);
        let frames = usize::try_from(MASTER_RATE_HZ).unwrap_or(0) * 3 / 2;
        assert_eq!(
            pitch.f0.len(),
            frames.div_ceil(256),
            "テイク全体を格子で覆う"
        );
        assert!(
            pitch.f0.iter().any(|&f| (f - 220.0).abs() < 1e-9),
            "{:?}",
            &pitch.f0[..4]
        );

        studio
            .mark_recorded_for_test(&rows[1].row_id)
            .expect("印を付けられる");
        let pending = studio
            .rows_with_takes()
            .expect("行を引ける")
            .into_iter()
            .find(|r| r.row_id == rows[1].row_id)
            .and_then(|r| r.takes.into_iter().next())
            .expect("テイクがある");
        assert!(
            studio
                .take_pitch(pending.id)
                .expect("失敗にしない")
                .is_none(),
            "解析がまだ置いていなければ無い"
        );

        let missing = studio.take_pitch(analysed + 1000).expect_err("無いテイク");
        assert_eq!(missing.code, "ledger.unknown_take");

        let _ = std::fs::remove_dir_all(&root);
    }

    /// 録り直しても、人が直した値を引き継ぐ（`OBL-Y26XVS`, `INV-7GK2P2`）。
    ///
    /// **素の綴りで引いていた。** キューは（音高, 綴り）で持つので鍵が合わず、
    /// 録り直すたびに直した値が自動の値で上書きされていた。
    ///
    /// 新しいテイクは境界を持たないので、当て直さずに絶対位置のまま写る（`DEC-RQXXA9`）。
    #[cfg(all(target_os = "macos", not(koeru_force_unsupported_backend)))]
    #[test]
    fn 録り直しても固定した値を引き継ぐ() {
        let root = std::env::temp_dir().join(format!("koeru-pin-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let mut studio = Studio::open(root.clone()).expect("ライブラリを開ける");
        let id = studio.create_project("固定").expect("作れる");
        studio.open_project(id).expect("開ける");
        let (row, _) = studio
            .progress()
            .expect("進み具合を引ける")
            .next_row
            .expect("次に録る行がある");
        studio.seed_material_for_test(&row).expect("素材を置ける");

        // 1本目の値を人が直す。
        let item = studio
            .review_queue()
            .expect("キューを引ける")
            .into_iter()
            .find(|i| i.row_id == row)
            .expect("その行のエントリがある");
        studio
            .edit_oto_value(&item.key, "offset", 123.0)
            .expect("直せる");

        // 録り直す。 `finish_take` と同じく、キューが前の世代のまま新しいテイクを入れる。
        // 素材の置き場所は一意（`takes.rel_path`）なので、2本目は別の名前にする。
        let session_id = studio.test_session().expect("セッションを始められる");
        let open = studio.opened_mut().expect("開いている");
        let take = open
            .writer()
            .expect("書き手")
            .commit_take(&FinalizedTake {
                row_id: row.clone(),
                session_id,
                rel_path: format!("audio/{row}_2.wav"),
                frames: 44_100,
                recorded_at: now_rfc3339(),
            })
            .expect("テイクを確定できる");
        open.writer()
            .expect("書き手")
            .adopt_take(&row, take)
            .expect("採れる");
        open.writer()
            .expect("書き手")
            .put_oto(
                take,
                &item.alias,
                &koeru_core::db::koeru_oto::Oto {
                    offset_ms: 50.0,
                    consonant_ms: 60.0,
                    cutoff_ms: -300.0,
                    preutterance_ms: 40.0,
                    overlap_ms: 20.0,
                },
                1.0,
                None,
                false,
            )
            .expect("自動の値を置ける");
        studio.enqueue_take(take).expect("キューへ入れられる");

        let got = studio
            .writer()
            .expect("開いている")
            .oto_of(take, &item.alias)
            .expect("引ける")
            .expect("エントリがある");
        assert!(
            (got.offset_ms - 123.0).abs() < f64::EPSILON,
            "直した値を引き継ぐ: {}",
            got.offset_ms
        );

        let _ = std::fs::remove_dir_all(&root);
    }

    /// 録り直したテイクでは、固定した左ブランクを発声の始まりに合わせて写す（`DEC-RQXXA9`）。
    ///
    /// **絶対位置のまま写していた。** 発声が 100ms 遅れただけで、固定した左ブランクが
    /// 新しい録音の無音の中を指した。
    #[cfg(all(target_os = "macos", not(koeru_force_unsupported_backend)))]
    #[test]
    fn 録り直したら固定した左ブランクを発声に合わせる() {
        let root = std::env::temp_dir().join(format!("koeru-reanchor-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let mut studio = Studio::open(root.clone()).expect("ライブラリを開ける");
        let id = studio.create_project("当て直し").expect("作れる");
        studio.open_project(id).expect("開ける");
        let (row, _) = studio
            .progress()
            .expect("進み具合を引ける")
            .next_row
            .expect("次に録る行がある");
        let first = studio.seed_material_for_test(&row).expect("素材を置ける");
        let item = studio
            .review_queue()
            .expect("キューを引ける")
            .into_iter()
            .find(|i| i.row_id == row)
            .expect("その行のエントリがある");
        studio
            .edit_oto_value(&item.key, "offset", 123.0)
            .expect("直せる");
        let was = studio
            .onsets_of_take(first)
            .expect("引ける")
            .get(&item.alias)
            .copied()
            .expect("1本目はその綴りの発声の始まりを持つ");

        // 2本目は同じ並びで、どのモーラも 100ms 遅れて始まる。
        let session_id = studio.test_session().expect("セッションを始められる");
        let open = studio.opened_mut().expect("開いている");
        let take = open
            .writer()
            .expect("書き手")
            .commit_take(&FinalizedTake {
                row_id: row.clone(),
                session_id,
                rel_path: format!("audio/{row}_2.wav"),
                frames: 44_100,
                recorded_at: now_rfc3339(),
            })
            .expect("テイクを確定できる");
        open.writer()
            .expect("書き手")
            .adopt_take(&row, take)
            .expect("採れる");
        let later: Vec<(String, koeru_core::oto::Boundary)> = open
            .writer()
            .expect("書き手")
            .boundaries_for_take(first)
            .expect("引ける")
            .into_iter()
            .map(|(a, b)| {
                (
                    a,
                    koeru_core::oto::Boundary {
                        voice_start_ms: b.voice_start_ms + 100.0,
                        vowel_start_ms: b.vowel_start_ms + 100.0,
                        vowel_end_ms: b.vowel_end_ms + 100.0,
                    },
                )
            })
            .collect();
        open.writer()
            .expect("書き手")
            .put_boundaries(take, &later)
            .expect("置ける");
        open.writer()
            .expect("書き手")
            .put_oto(
                take,
                &item.alias,
                &koeru_core::db::koeru_oto::Oto {
                    offset_ms: 150.0,
                    consonant_ms: 60.0,
                    cutoff_ms: -300.0,
                    preutterance_ms: 40.0,
                    overlap_ms: 20.0,
                },
                1.0,
                None,
                false,
            )
            .expect("自動の値を置ける");
        studio.enqueue_take(take).expect("キューへ入れられる");

        let now = studio
            .onsets_of_take(take)
            .expect("引ける")
            .get(&item.alias)
            .copied()
            .expect("2本目もその綴りの発声の始まりを持つ");
        assert!((now - was - 100.0).abs() < f64::EPSILON);
        let got = studio
            .writer()
            .expect("開いている")
            .oto_of(take, &item.alias)
            .expect("引ける")
            .expect("エントリがある");
        assert!(
            (got.offset_ms - 223.0).abs() < f64::EPSILON,
            "発声の始まりの差だけ動く: {}",
            got.offset_ms
        );
        let state = studio
            .review_queue()
            .expect("キューを引ける")
            .into_iter()
            .find(|i| i.key == item.key)
            .map(|i| i.state)
            .expect("エントリが残っている");
        assert_eq!(state, "in_queue", "当て直しても確認に入る");

        let _ = std::fs::remove_dir_all(&root);
    }

    /// 直せない違反は、そのエントリを書き出し阻止へ回す（`OBL-5YMBRK`, `REQ-JM8TNV`）。
    ///
    /// **素の綴りで引いていた。** キューの鍵は（音高, 綴り）なので当たらず、
    /// `review.no_such_entry` を失敗として返していた——直せない違反が1件でも
    /// あると検証そのものが落ち、止めるべきエントリはキューに現れなかった。
    #[cfg(all(target_os = "macos", not(koeru_force_unsupported_backend)))]
    #[test]
    fn 直せない違反はエントリを止める() {
        let root = std::env::temp_dir().join(format!("koeru-block-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let mut studio = Studio::open(root.clone()).expect("ライブラリを開ける");
        let id = studio.create_project("阻止").expect("作れる");
        studio.open_project(id).expect("開ける");
        let (row, _) = studio
            .progress()
            .expect("進み具合を引ける")
            .next_row
            .expect("次に録る行がある");
        studio.seed_material_for_test(&row).expect("素材を置ける");
        let item = studio
            .review_queue()
            .expect("キューを引ける")
            .into_iter()
            .find(|i| i.row_id == row)
            .expect("その行のエントリがある");

        // ファイルの外を指すオフセットを人が固定する。 修復はオフセットを
        // 動かしたいが、固定があるので動かせない——直せない違反になる。
        studio
            .edit_oto_value(&item.key, "offset", 999_999.0)
            .expect("固定できる");

        let (_, blocked) = studio.validate_otos().expect("検証は落ちない");
        assert!(
            blocked.contains(&item.alias),
            "止めた綴りを返す: {blocked:?}"
        );
        let state = studio
            .review_queue()
            .expect("キューを引ける")
            .into_iter()
            .find(|i| i.key == item.key)
            .map(|i| i.state)
            .expect("エントリが残っている");
        assert_eq!(state, "blocked", "書き出し阻止へ回る");

        let _ = std::fs::remove_dir_all(&root);
    }

    /// 解析は、計算では何も置かず、受理で初めて台帳・`.frq`・音域へ置く（`DEC-PN82FW`）。
    ///
    /// 計算した oto が、そのまま台帳に載り、画面へ返る値と一致する。
    /// 合成音なので構造しか見ていない（`EVID-Q7BSV7`）。
    #[cfg(all(target_os = "macos", not(koeru_force_unsupported_backend)))]
    #[test]
    fn 解析は受理で初めて置かれる() {
        use crate::take_analysis::{Step, analyze_take, tests::synthetic_voice};

        let root = std::env::temp_dir().join(format!("koeru-admit-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let mut studio = Studio::open(root.clone()).expect("ライブラリを開ける");
        let id = studio.create_project("受理").expect("作れる");
        studio.open_project(id).expect("開ける");
        let session_id = studio.test_session().expect("セッションを始められる");
        let rows = studio.rows_with_takes().expect("行を引ける");
        let row = rows[0].row_id.clone();
        let moras = studio
            .writer()
            .expect("書き手")
            .units_of(&row)
            .expect("読み")
            .len();

        let samples = synthetic_voice(moras, 180.0);
        let rel = format!("audio/{row}_1.wav");
        let path = studio.opened().expect("開いている").dir().root().join(&rel);
        std::fs::create_dir_all(studio.opened().expect("開いている").dir().audio_dir())
            .expect("音声の置き場を作れる");
        let mut part =
            koeru_audio::wav::PartialTake::create(&path, MASTER_RATE_HZ).expect("作れる");
        part.write(&samples).expect("書ける");
        part.finalize().expect("確定できる");
        let take = studio
            .writer()
            .expect("書き手")
            .commit_take(&FinalizedTake {
                row_id: row.clone(),
                session_id,
                rel_path: rel,
                frames: i64::try_from(samples.len()).unwrap_or(0),
                recorded_at: now_rfc3339(),
            })
            .expect("確定できる");
        studio
            .writer()
            .expect("書き手")
            .adopt_take(&row, take)
            .expect("採用できる");

        let facts = TakeFacts {
            counts: koeru_core::db::TakeGapCounts::default(),
            gaps: Vec::new(),
            guide_offset: None,
            preroll_frames: 0,
            duration_ms: samples.len() as f64 * 1000.0 / f64::from(MASTER_RATE_HZ),
        };
        let finished = crate::pump::Finished {
            path: path.clone(),
            samples,
            preroll_frames: 0,
        };
        let observed = |s: &Studio| s.opened().expect("開いている").caches.observed_f0.len();
        let before = observed(&studio);

        let input = studio.collect_take_analysis(take, &row, finished, facts);
        let output = analyze_take(&input, &|| Ok(())).expect("取り消されない");

        // 計算では何も置かない。 音域も動かさない。
        assert!(
            studio
                .writer()
                .expect("書き手")
                .analysis_of(take)
                .expect("引ける")
                .is_none(),
            "計算は台帳へ書かない"
        );
        assert!(!koeru_core::frq::frq_path(&path).expect("名前").exists());
        assert_eq!(observed(&studio), before, "音域の更新は受理でする");

        let computed = output.steps.iter().find_map(|s| match s {
            Step::Entries(e) => e.first,
            _ => None,
        });
        let derived = studio.admit_take_analysis(output);

        assert!(derived.failure.is_none(), "{:?}", derived.failure);
        assert!(
            studio
                .writer()
                .expect("書き手")
                .analysis_of(take)
                .expect("引ける")
                .is_some(),
            "受理で解析値を置く"
        );
        assert!(koeru_core::frq::frq_path(&path).expect("名前").exists());
        assert_eq!(observed(&studio), before + 1, "受理で音域へ足す");
        // 計算した oto が、画面へ返る値と台帳の値の両方になる。
        assert_eq!(derived.oto, computed.map(|(oto, _)| oto));
        assert_eq!(derived.confidence, computed.map(|(_, score)| score));
        if let Some(oto) = derived.oto {
            let stored: Vec<_> = studio
                .writer()
                .expect("書き手")
                .otos_of(take)
                .expect("引ける")
                .into_iter()
                .map(|(_, o)| o)
                .collect();
            assert!(stored.contains(&oto), "先頭の oto は台帳にある");
        }

        let _ = std::fs::remove_dir_all(&root);
    }

    /// 試唱を止めると、前処理の仕事だけが取り消される。 テイクの解析は止めない
    /// （`REQ-E923SW`。`cancel_lease` ではなく `cancel` を使う理由）。
    #[cfg(all(target_os = "macos", not(koeru_force_unsupported_backend)))]
    #[test]
    fn 試唱を止めると前処理だけが取り消され解析は止まらない() {
        use koeru_runtime::jobs::JobStatus;
        use std::sync::mpsc;
        use std::time::Duration;

        let root = std::env::temp_dir().join(format!("koeru-stop-preview-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let mut studio = Studio::open(root.clone()).expect("ライブラリを開ける");
        let id = studio.create_project("止める").expect("作れる");
        studio.open_project(id).expect("開ける");
        let jobs = studio.jobs();
        let lease = studio.opened().expect("開いている").lease;

        // 前景の作業スレッドを塞ぎ、前処理と解析を並べる。
        let (started_tx, started) = mpsc::channel();
        let (release, hold) = mpsc::channel::<()>();
        let blocker = jobs
            .submit(JobSpec::new(
                lease,
                JobKind::Analysis,
                Priority::PostRecording,
                move |_| {
                    let _ = started_tx.send(());
                    let _ = hold.recv_timeout(Duration::from_secs(60));
                    Ok(())
                },
            ))
            .expect("受け付けること");
        started
            .recv_timeout(Duration::from_secs(60))
            .expect("走り出す");
        let prerender = jobs
            .submit_notify(
                JobSpec::new(
                    lease,
                    JobKind::PreviewRender,
                    Priority::PostRecording,
                    |_| Ok(()),
                ),
                |_| {},
            )
            .expect("受け付けること");
        let analysis = jobs
            .submit(JobSpec::new(
                lease,
                JobKind::Analysis,
                Priority::PostRecording,
                |_| Ok(()),
            ))
            .expect("受け付けること");
        studio.prerender = Some(prerender.job());

        studio.stop_preview();

        assert!(matches!(
            jobs.job(prerender.job()).expect("表にある").status,
            JobStatus::Cancelled { .. }
        ));
        assert!(
            matches!(
                jobs.job(analysis.job()).expect("表にある").status,
                JobStatus::Queued { .. }
            ),
            "解析は止めない"
        );
        assert!(studio.prerender.is_none(), "覚えを捨てる");
        let _ = release.send(());
        blocker.wait().expect("終わる");
        analysis.wait().expect("解析は進む");

        let _ = std::fs::remove_dir_all(&root);
    }

    /// 受理の直前に作り直した印は、何も変わっていなければ確定のときの印と一致する。
    /// 計算が読んだものが変われば（F0 の条件・行の読み）一致しなくなる。
    #[cfg(all(target_os = "macos", not(koeru_force_unsupported_backend)))]
    #[test]
    fn 読んだ入力の印は変わらなければ一致し変われば外れる() {
        let root = std::env::temp_dir().join(format!("koeru-stamp-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let mut studio = Studio::open(root.clone()).expect("ライブラリを開ける");
        let id = studio.create_project("印").expect("作れる");
        studio.open_project(id).expect("開ける");
        let rows = studio.rows_with_takes().expect("行を引ける");
        let row = rows[0].row_id.clone();
        let other = rows[1].row_id.clone();
        let take = 1;

        let (purpose, floor) = studio.f0_conditions();
        let stamped =
            take_analysis::analysis_based_on(take, purpose, floor, &studio.read_row(&row));
        assert!(
            stamped.is_current_in(&studio.current_analysis_based_on(take, &row)),
            "何も変わっていない"
        );
        assert!(!stamped.is_empty());

        // 別の行を読む印とは一致しない（読みが違う）。
        assert!(!stamped.is_current_in(&studio.current_analysis_based_on(take, &other)));
        // 別のテイクの印とも一致しない。
        assert!(!stamped.is_current_in(&studio.current_analysis_based_on(take + 1, &row)));
        // F0 の下限が決まると外れる。
        studio
            .test_observe_f0(vec![220.0; 4], 80.0)
            .expect("埋められる");
        assert!(!stamped.is_current_in(&studio.current_analysis_based_on(take, &row)));

        // 指紋は中身を出さない。
        assert!(!format!("{stamped:?}").contains(&row));

        let _ = std::fs::remove_dir_all(&root);
    }
}

#[cfg(test)]
mod consistency_tests {
    use crate::take_analysis::{consistency_reading, first_phoneme, last_phoneme};
    use koeru_core::alias::Method;
    use koeru_core::inventory::UnitSet;
    use koeru_core::reclist::{Slot, row_entries};

    /// 集団は綴りではなくモーラの仮名で引く（`REQ-V4H976`）。
    ///
    /// **綴りを渡していた。** 連続音と CVVC では集団が1つも作れず、
    /// 事前分布がいつも 1.0 だった。単独音だけは綴りが仮名そのものなので、
    /// 単独音の試験しか無いうちは誰も気づかなかった。
    #[test]
    fn どの方式でも_cv_の枠は音素へ写せる() {
        let rules = koeru_core::presamp::Rules::builtin(UnitSet::Core);
        let line: Vec<_> = koeru_core::inventory::units(UnitSet::Core)
            .into_iter()
            .filter(|u| ["あ", "か", "さ"].contains(&u.kana))
            .collect();
        for method in [Method::Single, Method::Sequential, Method::Cvvc] {
            for (alias, slot) in row_entries(&rules, method, &line) {
                let reading = consistency_reading(slot, &line);
                match slot {
                    Slot::Cv { .. } => {
                        let k = reading.expect("CV の枠は仮名を返す");
                        assert!(
                            first_phoneme(k).is_some() && last_phoneme(k).is_some(),
                            "{method:?} の {alias} から引いた {k} は音素へ写せる"
                        );
                    }
                    // 渡りと語尾は CV の集団へ混ぜない。
                    Slot::Vc { .. } | Slot::Ending { .. } => {
                        assert_eq!(reading, None, "{method:?} の {alias} は測らない");
                    }
                }
            }
        }
    }

    /// 仮名でなく綴りを渡すと、集団が引けない——これが直す前の形。
    #[test]
    fn 綴りは音素へ写せない() {
        for spelling in ["- か", "a か", "a k", "a -"] {
            assert!(first_phoneme(spelling).is_none(), "{spelling}");
        }
    }
}

/// 解析の値が無いときに画面へ返す値と、受理が途中で落ちたときの失敗の持ち方。
/// 実機も MFA も要らないので、書いていない OS 向けの組み立てでも同じ数だけ通る。
#[cfg(test)]
mod derived_take_tests {
    use super::*;
    use koeru_runtime::jobs::JobError;

    /// 計算の出力が無くても、手元の標本から波形の要約・最大値・計測を作れる。
    /// oto は付かず、失敗が載る。
    #[test]
    fn 計算の出力が無いときは手元の標本から作る() {
        let samples = vec![0.0_f32, 0.5, -0.25, 0.1];
        let failure = AppError::from(JobError::DeadlineExceeded);
        let derived = DerivedTake::from_samples(&samples, MASTER_RATE_HZ, failure);
        assert!((derived.peak - 0.5).abs() < f32::EPSILON);
        assert_eq!(
            derived.thumbnail.len(),
            koeru_core::analysis::THUMBNAIL_BUCKETS
        );
        assert!(derived.oto.is_none() && derived.confidence.is_none());
        assert_eq!(
            derived.failure.as_ref().map(|e| e.code),
            Some("jobs.deadline_exceeded")
        );
    }

    /// 受理が途中で落ちた失敗は、code と分類を落ちた工程のまま運び、`Debug` に
    /// 波形や計測を出さない。
    #[test]
    fn 受理の途中の失敗は_code_と分類を運び_debug_で値を出さない() {
        let failure = AppError::from(koeru_core::db::LedgerError::UnknownTake);
        let unfinished = Unfinished {
            derived: Box::new(DerivedTake::from_samples(
                &[0.9_f32],
                MASTER_RATE_HZ,
                failure.clone(),
            )),
            failure,
        };
        assert_eq!(Failure::code(&unfinished), "ledger.unknown_take");
        assert_eq!(Failure::class(&unfinished), Class::Conflict);
        let shown = format!("{unfinished:?}");
        assert!(shown.contains("ledger.unknown_take"), "{shown}");
        assert!(!shown.contains("0.9"), "{shown}");
    }
}

/// 試唱が鳴らす素材と、書き出しが配る素材（`DEC-A8ZMX9`）。 本物の SQLite の台帳を通す。
// MFA を組んでいない OS では `Studio::open` が設計どおり失敗する（`DEC-281C1R`）。
#[cfg(all(test, target_os = "macos", not(koeru_force_unsupported_backend)))]
mod material_tests {
    use super::*;
    use koeru_model::materials::{Role, UseContext};
    use std::collections::BTreeSet;

    fn opened(tag: &str, preset: &str, tones: &[i32]) -> Studio {
        let root = std::env::temp_dir().join(format!(
            "koeru-materials-{tag}-{}-{}",
            std::process::id(),
            tones.len()
        ));
        let _ = std::fs::remove_dir_all(&root);
        let mut s = Studio::open(root).expect("ライブラリを開ける");
        let id = s
            .create_project_with("素材", preset, tones)
            .expect("作れる");
        s.open_project(id).expect("開ける");
        s
    }

    /// `- い` を生む行の ID を、並びの順に。
    fn producers_of_head_i(s: &mut Studio) -> Vec<String> {
        let rows: Vec<String> = s
            .rows_with_takes()
            .expect("引ける")
            .into_iter()
            .map(|r| r.row_id)
            .collect();
        let mut out = Vec::new();
        for r in rows {
            if s.writer()
                .expect("書き手")
                .aliases_of_row(&r)
                .expect("引ける")
                .contains("- い")
            {
                out.push(r);
            }
        }
        out
    }

    fn by_cell(
        s: &mut Studio,
    ) -> (
        std::collections::BTreeMap<koeru_model::id::SubbankId, Materials>,
        koeru_model::subbank::Cells,
    ) {
        let root = s.opened().expect("開いている").dir().root().to_path_buf();
        let rules = s.current_rules().expect("引ける");
        let preset = s.current_preset().expect("引ける");
        s.materials_by_cell(&root, &rules, preset)
            .expect("素材を集められる")
    }

    /// 収録音高から枠を引く。 声色なし・方式1つの音源の試験用。
    fn cell_at(cells: &koeru_model::subbank::Cells, tone: i32) -> koeru_model::id::SubbankId {
        cells
            .as_slice()
            .iter()
            .find(|c| c.tone == tone)
            .expect("その音高の枠")
            .id
    }

    /// 試唱は、綴りの持ち主の行のテイクで鳴らす（`DEC-V4M7BS`）。
    ///
    /// **並びが前の行のテイクを引いていた。** 先に録ったのが並びの後ろの行（詰め直した行を
    /// 先に録ったときなど）だと、5値は持ち主の行にしか無いので、引いた先に何も無くて
    /// 綴りが黙って鳴らなかった。 どちらの順で録っても、同じ綴りが揃って鳴る。
    #[test]
    fn 試唱は先に録った行の素材で鳴らし_録る順に依らず綴りが揃う() {
        let mut sounded = Vec::new();
        for hi_first in [true, false] {
            let mut s = opened(
                if hi_first { "hi-first" } else { "lo-first" },
                "sequential",
                &[57],
            );
            let producers = producers_of_head_i(&mut s);
            assert!(producers.len() > 1, "第2段が語頭 CV を重ねて生む前提");
            let (lo, hi) = (producers[0].clone(), producers[producers.len() - 1].clone());
            let order = if hi_first { [&hi, &lo] } else { [&lo, &hi] };
            for row in order {
                s.seed_material_for_test(row).expect("置ける");
            }
            let owner = if hi_first { &hi } else { &lo };

            let root = s.opened().expect("開いている").dir().root().to_path_buf();
            let (got, cells) = by_cell(&mut s);
            let m = got.get(&cells.as_slice()[0].id).expect("単音階は枠が1つ");
            assert_eq!(
                m.paths.get("- い"),
                Some(&root.join(format!("audio/{owner}_1.wav"))),
                "先に録った行のテイクを引く"
            );
            assert!(m.otos.contains_key("- い"));
            assert!(
                m.tables.contains_key("- い"),
                "周波数表も持ち主のテイクのもの"
            );
            let owned = s
                .writer()
                .expect("書き手")
                .owned_aliases_of_row(owner)
                .expect("引ける");
            assert!(
                owned.iter().all(|a| m.paths.contains_key(a)),
                "持ち主の綴りが全部鳴る"
            );
            sounded.push(m.paths.keys().cloned().collect::<BTreeSet<_>>());
        }
        assert_eq!(sounded[0], sounded[1], "録る順を替えても鳴る綴りは同じ");
    }

    /// 同じ綴りでも、収録音高が違えば別の素材（`REQ-1MVSM3`）。 区画の鍵は音高。
    #[test]
    fn 試唱は音高ごとに別の素材を引く() {
        let mut s = opened("tones", "sequential", &[55, 62]);
        let rows: Vec<String> = s
            .rows_with_takes()
            .expect("引ける")
            .into_iter()
            .map(|r| r.row_id)
            .collect();
        let low = rows
            .iter()
            .find(|r| r.ends_with("@G3"))
            .expect("G3 の行")
            .clone();
        let high = rows
            .iter()
            .find(|r| r.ends_with("@D4"))
            .expect("D4 の行")
            .clone();
        s.seed_material_for_test(&high).expect("置ける");
        s.seed_material_for_test(&low).expect("置ける");

        let root = s.opened().expect("開いている").dir().root().to_path_buf();
        let (got, cells) = by_cell(&mut s);
        let (g3, d4) = (cell_at(&cells, 55), cell_at(&cells, 62));
        assert_eq!(got.len(), 2, "枠の数だけ区画を持つ");
        let a = s
            .writer()
            .expect("書き手")
            .owned_aliases_of_row(&low)
            .expect("引ける")
            .into_iter()
            .find(|a| got[&d4].paths.contains_key(a))
            .expect("両方の音高に同じ綴りがある");
        assert_eq!(
            got[&g3].paths.get(&a),
            Some(&root.join(format!("audio/{low}_1.wav")))
        );
        assert_eq!(
            got[&d4].paths.get(&a),
            Some(&root.join(format!("audio/{high}_1.wav")))
        );
    }

    /// 試唱が鳴らす綴りは、書き出しが配る綴りから、鳴らさない語尾を除いたもの。
    /// 違いは用途（`UseContext`）だけが持つ。
    #[test]
    fn 試唱の綴りは書き出しの綴りから語尾を除いたもの() {
        use koeru_model::materials::{self, Delivery};

        let mut s = opened("cvvc", "cvvc", &[57]);
        let rows: Vec<String> = s
            .rows_with_takes()
            .expect("引ける")
            .into_iter()
            .map(|r| r.row_id)
            .take(12)
            .collect();
        for r in &rows {
            s.seed_material_for_test(r).expect("置ける");
        }

        let rules = s.current_rules().expect("引ける");
        let preset = s.current_preset().expect("引ける");
        let catalog = koeru_model::target::Catalog::new(&rules, preset.method, preset.set);
        let exported: BTreeSet<String> = {
            let material = s
                .writer()
                .expect("書き手")
                .material_facts()
                .expect("引ける");
            materials::resolve(
                &material.facts,
                UseContext::Export {
                    delivery: Delivery::AsRecorded,
                },
                |_| Role::Cv,
            )
            .used()
            .map(|c| c.key.1.clone())
            .collect()
        };
        let previewed: BTreeSet<String> = {
            let (mut got, cells) = by_cell(&mut s);
            got.remove(&cells.as_slice()[0].id)
                .expect("単音階は枠が1つ")
                .paths
                .into_keys()
                .collect()
        };

        let endings: BTreeSet<String> = exported
            .iter()
            .filter(|a| Role::of(&catalog, a) == Role::Ending)
            .cloned()
            .collect();
        assert!(!endings.is_empty(), "語尾を録ってある前提");
        assert!(
            exported.iter().any(|a| Role::of(&catalog, a) == Role::Vc),
            "渡りも録ってある前提"
        );
        assert!(previewed.is_disjoint(&endings), "試唱は語尾を鳴らさない");
        let expected: BTreeSet<String> = exported.difference(&endings).cloned().collect();
        assert_eq!(previewed, expected, "語尾以外は書き出しと同じ");

        // 画面が出す書き出しの数と、解決が配ると決めた数が一致する。
        let state = s.package_state().expect("引ける");
        assert_eq!(state.alias_count, exported.len(), "配る綴りは解決のとおり");
    }
}

/// マスターの内容の指紋（`DEC-TTHX27`）が、試唱の素材の鍵とジョブの入力の印になる。
///
/// `Studio::open` はアライナを読むので、Kaldi を組んである OS だけで走る。
#[cfg(all(test, target_os = "macos", not(koeru_force_unsupported_backend)))]
mod master_digest_tests {
    use super::*;

    fn opened(tag: &str) -> (Studio, PathBuf) {
        let root = std::env::temp_dir().join(format!("koeru-digest-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let mut studio = Studio::open(root.clone()).expect("ライブラリを開ける");
        let id = studio.create_project("指紋").expect("作れる");
        studio.open_project(id).expect("開ける");
        (studio, root)
    }

    /// 次に録る行へ素材を置き、そのテイクの ID と WAV の場所を返す。
    fn seed(studio: &mut Studio) -> (i32, PathBuf) {
        let (row, _) = studio
            .progress()
            .expect("進み具合を引ける")
            .next_row
            .expect("次に録る行がある");
        let take = studio.seed_material_for_test(&row).expect("素材を置ける");
        let path = studio
            .opened()
            .expect("開いている")
            .dir()
            .audio_dir()
            .join(format!("{row}_1.wav"));
        (take, path)
    }

    /// テイクの WAV の、プロジェクトの中での場所。
    fn rel_of(studio: &mut Studio, take: i32) -> String {
        studio
            .writer()
            .expect("書き手")
            .take(take)
            .expect("読める")
            .expect("テイクがある")
            .rel_path
    }

    fn overwrite(path: &std::path::Path, amplitude: f32) {
        std::fs::remove_file(path).expect("消せる");
        let mut part = koeru_audio::wav::PartialTake::create(path, MASTER_RATE_HZ).expect("作れる");
        part.write(&vec![amplitude; MASTER_RATE_HZ as usize])
            .expect("書ける");
        part.finalize().expect("確定できる");
    }

    /// 同じ中身は場所が違っても同じ鍵、中身が違えば別の鍵（`REQ-0QA9JC`）。
    #[test]
    fn 同じ中身は別の場所でも同じ鍵になり_中身が違えば別の鍵になる() {
        let (mut studio, root) = opened("material");
        let (_, a) = seed(&mut studio);
        let (_, b) = seed(&mut studio);
        let (_, c) = seed(&mut studio);
        assert_ne!(a, b, "前提: 場所が違う");
        // 試験の素材は同じ中身（一定振幅）で作られる。 c だけ、まだ誰も指紋を見ていない
        // うちに中身を変える。
        overwrite(&c, 0.9);

        let key = |studio: &mut Studio, p: &PathBuf| {
            studio
                .material_digest(Some(p))
                .expect("計算できる")
                .expect("素材がある")
        };
        let (ka, kb, kc) = (
            key(&mut studio, &a),
            key(&mut studio, &b),
            key(&mut studio, &c),
        );
        assert_eq!(ka, kb, "同じ中身は別のパスでも同じ鍵");
        assert_ne!(ka, kc, "中身が違えば別の鍵");
        assert_eq!(
            ka,
            koeru_core::master::digest_file(&a).expect("読める"),
            "鍵はファイルの中身の SHA-256"
        );
        assert_eq!(studio.material_digest(None).expect("素材なしは値"), None);

        let _ = std::fs::remove_dir_all(&root);
    }

    /// 台帳の外のファイルは、同じ場所で中身が変われば別の鍵になる。 更新時刻と大きさが
    /// 同じでも見落とさない（以前の鍵は場所・大きさ・更新時刻だった）。
    #[test]
    fn 台帳の外のファイルは中身だけで決まる() {
        let (mut studio, root) = opened("outside");
        let dir = root.join("outside");
        std::fs::create_dir_all(&dir).expect("作れる");
        let (x, y) = (dir.join("x.bin"), dir.join("y.bin"));
        std::fs::write(&x, b"AAAA").expect("書ける");
        std::fs::write(&y, b"AAAA").expect("書ける");
        let before = studio.material_digest(Some(&x)).expect("計算できる");
        assert_eq!(
            before,
            studio.material_digest(Some(&y)).expect("計算できる"),
            "別の場所の同じ中身"
        );

        // 大きさも更新時刻も変えずに、中身だけ変える。
        let mtime = std::fs::metadata(&x)
            .and_then(|m| m.modified())
            .expect("時刻");
        std::fs::write(&x, b"BBBB").expect("書ける");
        std::fs::File::options()
            .write(true)
            .open(&x)
            .and_then(|f| f.set_modified(mtime))
            .expect("時刻を戻せる");
        assert_eq!(
            std::fs::metadata(&x).map(|m| m.len()).expect("大きさ"),
            4,
            "前提: 大きさは同じ"
        );
        assert_ne!(
            before,
            studio.material_digest(Some(&x)).expect("計算できる"),
            "同じ場所・同じ大きさ・同じ時刻でも、中身が変われば別の鍵"
        );

        let _ = std::fs::remove_dir_all(&root);
    }

    /// 台帳に記録した指紋は、確定の直後に1度だけ置かれ、そのあとはファイルを読み直さない。
    /// 列を足す前に録ったテイク（空のまま）は、要るときにファイルから計算して置く。
    #[test]
    fn 記録した指紋を使い_空なら要るときに埋める() {
        let (mut studio, root) = opened("seal");
        let (take, path) = seed(&mut studio);
        let rel = rel_of(&mut studio, take);
        let stored = |studio: &mut Studio| {
            studio
                .writer()
                .expect("書き手")
                .master_digest_of(take)
                .expect("読める")
        };
        // 空のまま（試験の素材は確定の経路を通らない）。
        assert_eq!(stored(&mut studio), None);

        // 確定の直後の記録。
        studio.seal_master_digest(take);
        let want = koeru_core::master::digest_file(&path).expect("読める");
        assert_eq!(stored(&mut studio), Some(want));
        assert_eq!(
            studio.master_stamp(take, &rel),
            want.to_hex(),
            "ジョブの入力の印は指紋の16進"
        );

        // 記録したあとは、ファイルが変わっても読み直さない（確定したマスターは変えない）。
        overwrite(&path, 0.9);
        assert_eq!(studio.master_digest(take, &rel).expect("引ける"), want);

        let _ = std::fs::remove_dir_all(&root);
    }

    /// 読めなかったことも入力の一部で、読めた印とは別になる。
    #[test]
    fn 指紋を作れなければ読めなかった印になる() {
        let (mut studio, root) = opened("unreadable");
        let (take, path) = seed(&mut studio);
        let rel = rel_of(&mut studio, take);
        std::fs::remove_file(&path).expect("消せる");
        let stamp = studio.master_stamp(take, &rel);
        assert!(stamp.starts_with("unreadable:"), "{stamp}");

        let _ = std::fs::remove_dir_all(&root);
    }
}

/// ガイドのテンポ（`REQ-XED0WY`、`DEC-0XVAY6`）が、フレーズのガイドとテイクの録音条件に届く。
///
/// `Studio::open` はアライナを読むので、Kaldi を組んである OS だけで走る。
#[cfg(all(test, target_os = "macos", not(koeru_force_unsupported_backend)))]
mod guide_tempo_tests {
    use super::*;
    use koeru_core::guide::{self, GuideSpec};

    fn opened(tag: &str) -> (Studio, PathBuf, Uuid) {
        let root = std::env::temp_dir().join(format!("koeru-tempo-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let mut studio = Studio::open(root.clone()).expect("ライブラリを開ける");
        let id = studio.create_project("テンポ").expect("作れる");
        studio.open_project(id).expect("開ける");
        (studio, root, id)
    }

    fn tempo(bpm: i32) -> GuideTempo {
        GuideTempo::new(bpm).expect("選べるテンポ")
    }

    /// 次に録る行へテイクを1つ置き、その ID を返す。
    fn record_next(studio: &mut Studio) -> i32 {
        let (row, _) = studio
            .progress()
            .expect("進み具合を引ける")
            .next_row
            .expect("次に録る行がある");
        studio.seed_material_for_test(&row).expect("素材を置ける")
    }

    fn take_tempo(studio: &Studio, take: i32) -> Option<i32> {
        studio
            .writer()
            .expect("書き手")
            .take_guide_tempo(take)
            .expect("読める")
    }

    #[test]
    fn 変えていなければ_120_bpm_で鳴らして記録する() {
        let (mut studio, root, _) = opened("default");
        assert_eq!(studio.guide_tempo().expect("読める").bpm(), 120);
        let spec = studio.phrase_guide(8).expect("組める");
        assert!((spec.beat_ms() - 500.0).abs() < 1e-9);

        let take = record_next(&mut studio);
        assert_eq!(take_tempo(&studio, take), Some(120));

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn 変えたテンポでフレーズのガイドの拍が刻まれる() {
        let (mut studio, root, _) = opened("phrase");
        let before = guide::render(&studio.phrase_guide(4).expect("組める"), 60, MASTER_RATE_HZ);

        assert_eq!(
            studio.set_guide_tempo(tempo(90)).expect("変えられる"),
            GuideTempoChange::Set(tempo(90))
        );
        let spec = studio.phrase_guide(4).expect("組める");
        assert!((spec.beat_ms() - 60_000.0 / 90.0).abs() < 1e-9);
        assert_eq!(spec.moras, 4, "モーラ数は行の構造のまま");
        assert_eq!(
            spec.lead_in_ms,
            koeru_core::guide::DEFAULT_LEAD_IN_MS,
            "助走の長さは変えない"
        );
        let after = guide::render(&spec, 60, MASTER_RATE_HZ);
        assert_eq!(
            after,
            guide::render(&GuideSpec::phrase(tempo(90), 4), 60, MASTER_RATE_HZ)
        );
        assert!(after.len() > before.len(), "遅くした拍のぶん長くなる");

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn 録ったテイクは録ったときのテンポを持ち続ける() {
        let (mut studio, root, _) = opened("take");
        let first = record_next(&mut studio);
        let session = studio.test_session_id().expect("始めてある");

        studio.set_guide_tempo(tempo(90)).expect("変えられる");
        assert_ne!(
            studio.test_session_id().expect("始めてある"),
            session,
            "テンポを変えたらセッションを切る"
        );
        let second = record_next(&mut studio);

        assert_eq!(
            take_tempo(&studio, first),
            Some(120),
            "前のテイクは変えない"
        );
        assert_eq!(take_tempo(&studio, second), Some(90));

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn テンポは音源に残り_開き直しても変わらない() {
        let (mut studio, root, id) = opened("reopen");
        studio.set_guide_tempo(tempo(150)).expect("変えられる");
        studio.open_project(id).expect("開き直せる");
        assert_eq!(studio.guide_tempo().expect("読める"), tempo(150));

        let _ = std::fs::remove_dir_all(&root);
    }
}

/// イメージカラー（`DEC-DE1SN0`）が、開いている音源にも、開いていない音源の一覧にも届く。
///
/// `Studio::open` はアライナを読むので、Kaldi を組んである OS だけで走る。
#[cfg(all(test, target_os = "macos", not(koeru_force_unsupported_backend)))]
mod image_color_tests {
    use super::*;

    fn opened(tag: &str) -> (Studio, PathBuf, Uuid) {
        let root = std::env::temp_dir().join(format!("koeru-color-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let mut studio = Studio::open(root.clone()).expect("ライブラリを開ける");
        let id = studio.create_project("イメージ").expect("作れる");
        studio.open_project(id).expect("開ける");
        (studio, root, id)
    }

    fn listed(studio: &Studio, id: Uuid) -> Option<ImageColor> {
        studio
            .library()
            .expect("一覧を引ける")
            .into_iter()
            .find(|e| e.id == id)
            .and_then(|e| e.state)
            .expect("状態が載る")
            .image_color
    }

    #[test]
    fn 選んでいなければ空で_選んだ色と戻した空が音源の姿に載る() {
        let (mut studio, root, _) = opened("state");
        assert_eq!(studio.voice_state().expect("読める").image_color, None);

        let chosen = studio
            .choose_image_color(Some(ImageColor::Violet))
            .expect("選べる");
        assert_eq!(chosen, Some(ImageColor::Violet));
        assert_eq!(
            studio.voice_state().expect("読める").image_color,
            Some(ImageColor::Violet)
        );

        assert_eq!(studio.choose_image_color(None).expect("戻せる"), None);
        assert_eq!(studio.voice_state().expect("読める").image_color, None);

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn 開いていない音源の色が一覧に載り_開き直しても残る() {
        let (mut studio, root, first) = opened("library");
        studio
            .choose_image_color(Some(ImageColor::Pink))
            .expect("選べる");

        let second = studio.create_project("別の音源").expect("作れる");
        studio.open_project(second).expect("移れる");
        assert_eq!(
            listed(&studio, first),
            Some(ImageColor::Pink),
            "開いていない音源の色"
        );
        assert_eq!(listed(&studio, second), None, "選んでいない音源は空");
        assert_eq!(studio.voice_state().expect("読める").image_color, None);

        studio.open_project(first).expect("戻れる");
        assert_eq!(
            studio.voice_state().expect("読める").image_color,
            Some(ImageColor::Pink)
        );

        let _ = std::fs::remove_dir_all(&root);
    }

    /// 収録セッションを切らない。 録っている途中でも、選び直しで録音の条件は動かない。
    #[test]
    fn 選んでもセッションは切らない() {
        let (mut studio, root, _) = opened("session");
        let before = studio.test_session_id().expect("始めてある");
        studio
            .choose_image_color(Some(ImageColor::Cyan))
            .expect("選べる");
        assert_eq!(studio.test_session_id().expect("始めてある"), before);

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn 開いていなければ失敗で返す() {
        let root = std::env::temp_dir().join(format!("koeru-color-none-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let mut studio = Studio::open(root.clone()).expect("ライブラリを開ける");
        let e = studio
            .choose_image_color(Some(ImageColor::Lime))
            .expect_err("開いていない");
        assert_eq!(e.code, "app.no_project");

        let _ = std::fs::remove_dir_all(&root);
    }
}
