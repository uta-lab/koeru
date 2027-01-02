//! 録音1回の始めと終わり（`project-storage.fsl` の `declare_capture` と `commit_take`）。
//!
//! ここが持つのは順番だけ。 マイク・排出スレッド・状態機械・残量は [`TakePort`] の向こうに
//! ある（`DEC-PN82FW`）。
//!
//! 1. 予定を台帳に書いてから、書きかけを開く
//! 2. ファイルを確定してから、台帳に載せる（`DEC-HJJJT1`）
//! 3. 途中で落ちたら、場所に残ったものを見て予定に印を付ける。 付けないと予定が録音中の
//!    まま残り、次の録音の予定を書けない

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, PoisonError};

use koeru_core::capture::{self, CaptureError};
use koeru_core::db::{
    Answer, CaptureId, Commit, CommitRequest, LedgerError, NewIntent, OperationId, Receipt,
};
use koeru_failure::{Class, Failure, Outcome};

use crate::error::RuntimeError;
use crate::lease::ProjectLease;
use crate::runtime::ProjectRuntime;
use crate::time::now_rfc3339;

/// 台帳と保存先の側で、録音を始められない・確定できない。
#[derive(Debug, thiserror::Error)]
pub enum TakeError {
    #[error(transparent)]
    Runtime(#[from] RuntimeError),

    /// 録音の置き場所を決められない。
    #[error(transparent)]
    Place(#[from] CaptureError),
}

impl From<LedgerError> for TakeError {
    fn from(e: LedgerError) -> Self {
        Self::Runtime(e.into())
    }
}

impl Failure for TakeError {
    fn code(&self) -> &'static str {
        match self {
            Self::Runtime(e) => e.code(),
            Self::Place(e) => e.code(),
        }
    }

    fn class(&self) -> Class {
        match self {
            Self::Runtime(e) => e.class(),
            Self::Place(e) => e.class(),
        }
    }
}

/// 録り始めた1回。 `guard` は入力の側が、始めた時点の値を持っておくもの。
#[derive(Debug)]
pub struct ActiveCapture<G> {
    pub row_id: String,
    pub capture: CaptureId,
    pub guard: G,
}

/// ファイルを確定した録音。
#[derive(Debug)]
pub struct Written<F> {
    pub frames: usize,
    /// 取りこぼしが無かったか（`REQ-H70YXC`）。
    pub valid: bool,
    /// 入力の側が、確定のあとの解析へ渡すもの。
    pub facts: F,
}

/// この実行時が持つ予定。 録り始めたものと、開いたときの検証が印を付けられなかったもの。
///
/// **持たない予定には印を付けない。** 同じ音源を開いた別のアプリが録っている途中かもしれず、
/// 印を付けると、その録音はテイクにならない（[`LedgerError::CaptureNotFinalized`]）。
#[derive(Debug, Default)]
pub(super) struct OwnCaptures(Mutex<BTreeSet<CaptureId>>);

impl OwnCaptures {
    pub(super) fn new(captures: impl IntoIterator<Item = CaptureId>) -> Self {
        Self(Mutex::new(captures.into_iter().collect()))
    }

    fn lock(&self) -> MutexGuard<'_, BTreeSet<CaptureId>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// 録音の入力の側。 台帳に触らない。
pub trait TakePort {
    type Guard;
    type Facts;
    type Error: From<TakeError>;

    /// いま録っている1回。
    fn active(&self) -> Option<&ActiveCapture<Self::Guard>>;

    /// 遡る起点（`REQ-GDEXJ3`）。 指示の時点で最初に取る——台帳を読んで予定を書いたあとに
    /// 取ると、そのぶん語頭が欠ける。
    ///
    /// # Errors
    ///
    /// もう録っている、入力が開いていない。
    fn mark(&mut self) -> Result<u64, Self::Error>;

    /// 対象音高の基準音を鳴らす（`REQ-RBX08S`）。
    ///
    /// # Errors
    ///
    /// 出力を開けない。
    fn play_tone_reference(&mut self, tone: i32) -> Result<(), Self::Error>;

    /// 1テイクぶんの残量があるか（`REQ-GF2NTS`）。 予定を書く前の最後の確かめ。
    ///
    /// # Errors
    ///
    /// 残量が足りない。
    fn ensure_room(&mut self) -> Result<(), Self::Error>;

    /// 状態機械を進めて、書きかけを開く。
    ///
    /// # Errors
    ///
    /// 状態機械が断った、書きかけを開けない。
    fn begin(&mut self, path: PathBuf, from: u64) -> Result<Self::Guard, Self::Error>;

    /// 始めた1回を、録音中として持つ。
    fn hold(&mut self, active: ActiveCapture<Self::Guard>);

    /// 確定に要る入力がまだあるか。
    ///
    /// # Errors
    ///
    /// 入力が開いていない。
    fn ensure_open(&self) -> Result<(), Self::Error>;

    /// 録音中の1回を手放し、ファイルを確定する。
    ///
    /// # Errors
    ///
    /// ファイルを確定できない。
    fn finalize(&mut self) -> Result<Written<Self::Facts>, Self::Error>;

    /// 状態機械を、録り終えた状態へ進める。 ファイルを確定したあとに呼ぶ。
    ///
    /// # Errors
    ///
    /// 状態機械が断った。
    fn settle(&mut self) -> Result<(), Self::Error>;

    /// 何も確定していないことを、失敗に添える（`DEC-F4THVT`）。
    fn not_committed(e: Self::Error) -> Self::Error;
}

/// 録音を確定しようとした結果。
#[derive(Debug)]
pub enum Finished<F> {
    /// 確定した。
    Committed {
        receipt: Receipt,
        row_id: String,
        written: Written<F>,
    },
    /// 確定せずに答えた。 テイクは増えていない。
    Answered(Answer),
    /// 録音中の予定ではない。 落ちたあとに残った録音。
    RecoveryRequired,
}

impl ProjectRuntime {
    /// 行を録り始める。 始めた1回の識別子を返す。
    ///
    /// どの行をどの収録セッションで録るかを台帳へ予定として書いてから、書きかけを開く
    /// （`DEC-D5XY1C`）。 途中で落ちても、残った WAV がどの録音かを予定から示せる。
    ///
    /// # Errors
    ///
    /// 貸与が閉じている、行が無い、置き場所を決められない、`port` が断った、台帳を書けない。
    #[tracing::instrument(skip_all)]
    pub fn start_take<P: TakePort>(
        &self,
        lease: &ProjectLease,
        port: &mut P,
        session_id: i32,
        row_id: &str,
    ) -> Result<CaptureId, P::Error> {
        let ledger = |e: LedgerError| P::Error::from(TakeError::from(e));
        let writer = || {
            self.writer(lease)
                .map_err(|e| P::Error::from(TakeError::from(e)))
        };

        let from = port.mark()?;
        // **知らない行では始めない。** 名前を打ち間違えたまま録ると、
        // 台帳に載らないファイルができる。
        writer()?.row_state(row_id).map_err(ledger)?;

        // 多音階では、収録開始前に対象音高の基準音を必ず鳴らす（`REQ-RBX08S`）。
        //
        // **省略できない。** 3本を行き来すると、いま何を録っているのかを
        // 音で確かめる手が要る。
        let several = writer()?.recording_tones().map_err(ledger)?.len() > 1;
        // 音高ごとのサブディレクトリへ置く（`REQ-8KSMYN`）。
        // 収録後に別ディレクトリへ移す処理は持たない。
        let audio = self.dir().audio_dir();
        let dir = if several {
            let tone = writer()?.row_tone(row_id).map_err(ledger)?;
            port.play_tone_reference(tone)?;
            audio.join(koeru_core::tone::name(tone))
        } else {
            audio
        };

        // 世代を名前に入れる。 録り直しても既存の WAV を上書きしない（`REQ-G2ZAEP`）。
        let generation = writer()?.takes_of(row_id).map_err(ledger)?.len() + 1;
        // 孤児・書きかけ・予定が持つ名前を避ける。 同じ名前へ rename すると孤児を上書きする。
        let root = self.dir().root();
        let path = capture::free_take_path(&mut *writer()?, root, &dir, row_id, generation)
            .map_err(TakeError::from)?;

        // 残りが1テイクぶんを割ったら、次を始めさせない（`REQ-GF2NTS`）。
        // 進行中のテイクは最後まで録りきるので、止めるのはここだけ。
        port.ensure_room()?;

        // 空きが無いと台帳も書けず、止めた録音の予定が録音中のまま残る（[`Self::settle_capture`]）。
        // **そのままだと、空けても、開き直すまで次の予定を書けない。** 録っている間は触らない。
        // `port` を排他で借りているので、確かめてから予定を書くまでに録音は始まらない。
        if port.active().is_none() {
            self.settle_own_captures(lease)?;
        }

        let capture = CaptureId::generate();
        self.recording.captures.lock().insert(capture.clone());
        writer()?
            .declare_capture(&NewIntent {
                capture: &capture,
                row_id,
                session_id,
                rel_path: &capture::rel_path(root, &path),
                declared_at: &now_rfc3339(),
            })
            .map_err(ledger)?;
        let guard = match port.begin(path, from) {
            Ok(guard) => guard,
            Err(e) => {
                self.settle_capture(lease, &capture);
                return Err(e);
            }
        };
        port.hold(ActiveCapture {
            row_id: row_id.to_owned(),
            capture: capture.clone(),
            guard,
        });
        Ok(capture)
    }

    /// 録り終えて、テイクを確定する。
    ///
    /// 同じ識別子の送り直しには、録音がもう止まっていても受領証で答え、テイクを増やさない
    /// （`project-storage.fsl` の `retry_commit`）。
    ///
    /// 取りこぼしがあったテイクは、確定と同じ一手で無効として載せる（`REQ-H70YXC`）。
    /// 採用は動かさないので、同じフレーズがもう一度出てくる。
    ///
    /// # Errors
    ///
    /// 予定が無い、確定の前に落ちた。 ファイルの確定より後・台帳より前に落ちたら、
    /// 確定した WAV は孤児として残る（`OBL-1Z8DAG`）。 消さない。
    #[tracing::instrument(skip_all)]
    pub fn finish_take<P: TakePort>(
        &self,
        lease: &ProjectLease,
        port: &mut P,
        operation: &OperationId,
        capture: &CaptureId,
    ) -> Result<Finished<P::Facts>, P::Error> {
        // 送り直しは録音が止まったあとに来る。 「録音していない」と断る前に受領証で答える。
        let answered = self
            .writer(lease)
            .map_err(TakeError::from)?
            .answer_retry(operation, capture)
            .map_err(TakeError::from)?;
        if let Some(answer) = answered {
            return Ok(Finished::Answered(answer));
        }
        let Some(row_id) = port
            .active()
            .filter(|a| a.capture == *capture)
            .map(|a| a.row_id.clone())
        else {
            // 止めたときに印を付けられなかった録音なら、ここで付け直す。 残すと、録って
            // いないのに録音中として、採用の切り替えや書き出しまで断られる。
            let own = self.recording.captures.lock().contains(capture);
            if own {
                self.settle_capture(lease, capture);
            }
            return Ok(Finished::RecoveryRequired);
        };
        port.ensure_open()?;

        // ここから先で返るときは、予定を録音中のまま残さない。
        let failed = |e: P::Error| {
            self.settle_capture(lease, capture);
            P::not_committed(e)
        };
        let written = port.finalize().map_err(failed)?;
        // ここまででファイルは確定している。 台帳に載らなければ、確定した WAV は孤児になる。
        port.settle().map_err(failed)?;
        // 行・収録セッション・WAV の場所は予定が持っている。 予定を閉じ、受領証を残すのも
        // テイクの行と同じ一手（`project-storage.fsl` の ASSUME-9）。
        let committed = self
            .writer(lease)
            .map_err(TakeError::from)
            .and_then(|mut w| {
                let committed = w.commit_capture(&CommitRequest {
                    operation,
                    capture,
                    frames: i64::try_from(written.frames).unwrap_or(i64::MAX),
                    recorded_at: &now_rfc3339(),
                    valid: written.valid,
                })?;
                if matches!(committed, Commit::Committed(_)) {
                    super::follow_order(&mut w, self.dir());
                }
                Ok(committed)
            })
            .map_err(|e| failed(e.into()))?;
        Ok(match committed {
            Commit::Committed(receipt) => Finished::Committed {
                receipt,
                row_id,
                written,
            },
            Commit::Answered(answer) => Finished::Answered(answer),
        })
    }

    /// 印を付けられずに残った自分の予定へ、印を付ける（[`OwnCaptures`]）。
    fn settle_own_captures(&self, lease: &ProjectLease) -> Result<(), TakeError> {
        let mut own = self.recording.captures.lock();
        if own.is_empty() {
            return Ok(());
        }
        let mut writer = self.writer(lease)?;
        // 台帳に載らなかった予定と、もう閉じた予定も一覧にある。 台帳の側から引く。
        for intent in writer.open_intents()? {
            if own.contains(&intent.capture) {
                capture::settle(
                    &mut writer,
                    self.dir().root(),
                    &intent.capture,
                    &now_rfc3339(),
                )?;
            }
        }
        own.clear();
        Ok(())
    }

    /// 確定できなかった録音の予定へ、場所に残ったものを見て印を付ける（[`capture::settle`]）。
    ///
    /// 呼び出し側の失敗をそのまま返させるため、ここの失敗は記録だけする。 付けられなかった印は、
    /// 次を録り始める前に付ける（[`Self::start_take`]）。
    fn settle_capture(&self, lease: &ProjectLease, capture: &CaptureId) {
        const PHASE: &str = "capture.settle";
        let mut writer = match self.writer(lease) {
            Ok(w) => w,
            Err(e) => {
                koeru_failure::record_failure(&e, Outcome::NotCommitted, PHASE);
                return;
            }
        };
        if let Err(e) = capture::settle(&mut writer, self.dir().root(), capture, &now_rfc3339()) {
            koeru_failure::record_failure(&e, Outcome::NotCommitted, PHASE);
        }
    }
}
