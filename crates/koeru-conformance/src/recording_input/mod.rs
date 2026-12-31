//! `meta/specs/requirements/recording-input.fsl` と、収録セッションの状態機械。
//!
//! つなぎ先は `koeru_audio::Session`。 容量の見積もりだけ、必要量を `koeru_app_lib::storage` に
//! 数えさせて渡す。 `Studio` は通さない（`DEC-3Q4MW2`）。
//!
//! `Session` は仕様を写した型なので、ここで見えるのは写し間違いまで。 `Studio` が遷移を正しい
//! 順で呼んでいるかと、OS の出来事を正しい遷移へ渡しているかは見えない。
//!
//! ## action と、製品でそれを呼ぶところ
//!
//! 「無い」は、遷移は `Session` にあるが、製品のどこからも呼んでいないもの。 「同じ2つ」のうち
//! 効果と校正の4つは、`Session` を作り直してから1度だけ呼ぶ。 見失った機器が戻ったときは、
//! 済んでいれば呼ばない。
//!
//! | action | `Session` | 製品で呼ぶところ |
//! |---|---|---|
//! | `select_device` | `select_device` | `Studio::arm_device`。 `Session` を作り直してから呼ぶ |
//! | `open_stream` | `open_stream` | `Studio::arm_device` と `Studio::on_device_returned` |
//! | `disable_all_effects` | `effects_all_disabled` | 同じ2つ。 マイクモードを読むだけで、効果を切ってはいない |
//! | `some_effects_remain` | `effects_some_remain` | 同じ2つ |
//! | `show_prompt_once` | `show_prompt_once` | 同じ2つ。 `effects_some_remain` のすぐ後 |
//! | `calibrate_gain` | `calibrate_gain` | 同じ2つ。 ゲインを動かす `Studio::calibrate` は呼ばない |
//! | `input_is_alive`、`input_is_dead` | 同じ名前 | `Studio::probe_input` |
//! | `check_guide_leak` | `check_guide_leak` | `Studio::check_guide_leak` |
//! | `enable_guide` | `enable_guide` | 無い。 鳴らしてよいかは `Studio::play_pitch` が自分の測定結果で決める |
//! | `estimate_space_enough`、`estimate_space_short` | `estimate_space` | `Studio::estimate_space` |
//! | `start_take` | `start_take` | `Studio::begin_capture` |
//! | `finish_take` | `finish_take` | `Studio::finish_capture` |
//! | `device_lost` | `device_lost` | `Studio::on_device_lost` |
//! | `same_device_returned` | `same_device_returned` | `Studio::on_device_returned` |
//! | `exit_app` | `exit` | 無い。 ゲインは `Studio` が閉じるときに自分で戻す |
//!
//! アダプタが数える欄は無い。 `Session` に読む口が無い欄は、`Debug` の表示から読む。

pub mod exclusions;
mod spec;

use std::io::{self, BufRead, Write};
use std::path::Path;

use fsl_testgen_rust::{Adapter, AdapterError, Object, Outcome, Rejection, wire};
use koeru_app_lib::storage;
use koeru_audio::wav::MASTER_RATE_HZ;
use koeru_audio::{Device, DeviceId, Effects, Gain, Liveness, Session};
use serde_json::json;

use crate::Conformance;

pub const CONFORMANCE: Conformance = Conformance {
    name: "recording-input",
    spec: &spec::SPEC,
    spec_path: "meta/specs/requirements/recording-input.fsl",
    excluded_path: "crates/koeru-conformance/src/recording_input/excluded.txt",
    // 録音を始めるまでに6手かかる。 録っているあいだに断る手まで、計画に入れる。
    depth: 8,
    exclusions: exclusions::EXCLUSIONS,
    procedures: exclusions::PROCEDURES,
    serve,
};

/// これから録る行の数。 見積もりが 0 バイトにならなければよい。
const ROWS: u64 = 21;

type Result<T> = std::result::Result<T, AdapterError>;

/// 状態は台帳にもファイルにも無いので、作業場所は使わない。
fn serve(_: &Path, input: &mut dyn BufRead, output: &mut dyn Write) -> io::Result<()> {
    wire::serve(&spec::SPEC, RecordingInput::default, input, output)
}

/// 仕様の action を収録セッションに送り、その状態を仕様の欄で返す。
#[derive(Debug, Default)]
pub struct RecordingInput {
    session: Session,
}

impl Adapter for RecordingInput {
    fn reset(&mut self) -> Result<()> {
        self.session = Session::new();
        Ok(())
    }

    fn step(&mut self, action: &str, _params: &Object) -> Result<Outcome> {
        let s = &mut self.session;
        let device = DeviceId::new("conformance");
        // 足りる・足りないの境目の、両側。
        let required = storage::required_bytes(ROWS, MASTER_RATE_HZ);
        let answer = match action {
            "select_device" => s.select_device(device),
            "open_stream" => s.open_stream(),
            "disable_all_effects" => s.effects_all_disabled(),
            "some_effects_remain" => s.effects_some_remain(),
            "show_prompt_once" => s.show_prompt_once(),
            "calibrate_gain" => s.calibrate_gain(),
            "input_is_alive" => s.input_is_alive(),
            "input_is_dead" => s.input_is_dead(),
            "check_guide_leak" => s.check_guide_leak(),
            "enable_guide" => s.enable_guide(),
            "estimate_space_enough" => s.estimate_space(required, required),
            "estimate_space_short" => s.estimate_space(required, required - 1),
            "start_take" => s.start_take(),
            "finish_take" => s.finish_take(),
            "device_lost" => s.device_lost(),
            "same_device_returned" => s.same_device_returned(&device),
            "exit_app" => s.exit(),
            _ => return Err(AdapterError::new("知らない action")),
        };
        // `SessionError` は、前提に合わないと断った理由だけを持つ。
        Ok(match answer {
            Ok(()) => Outcome::Accepted,
            Err(_) => Outcome::Rejected(Some(Rejection::RequiresFailed)),
        })
    }

    fn observe(&mut self) -> Result<Object> {
        let s = &self.session;
        let shown = format!("{s:?}");
        let flag = |name| flag(&shown, name);
        let device = match s.device() {
            Device::NotSelected => "NotSelected",
            Device::Selected => "Selected",
            Device::Lost => "Lost",
        };
        let effects = match s.effects() {
            Effects::Unknown => "Unknown",
            Effects::Clean => "Clean",
            Effects::SomeRemain => "SomeRemain",
        };
        let gain = match s.gain() {
            Gain::NotCalibrated => "NotCalibrated",
            Gain::Calibrated => "Calibrated",
        };
        let liveness = match s.liveness() {
            Liveness::Unchecked => "Unchecked",
            Liveness::Alive => "Alive",
            Liveness::Dead => "Dead",
        };
        Ok(Object::from_iter([
            ("device".to_owned(), json!(device)),
            ("stream_open".to_owned(), json!(s.is_stream_open())),
            ("effects".to_owned(), json!(effects)),
            ("prompts_shown".to_owned(), json!(s.prompts_shown())),
            ("gain".to_owned(), json!(gain)),
            (
                "os_gain_changed".to_owned(),
                json!(flag("os_gain_changed")?),
            ),
            ("os_gain_restored".to_owned(), json!(s.os_gain_restored())),
            ("guide_enabled".to_owned(), json!(s.guide_enabled())),
            ("leak_checked".to_owned(), json!(flag("leak_checked")?)),
            ("liveness".to_owned(), json!(liveness)),
            (
                "space_estimated".to_owned(),
                json!(flag("space_estimated")?),
            ),
            (
                "space_sufficient".to_owned(),
                json!(flag("space_sufficient")?),
            ),
            ("recording".to_owned(), json!(s.is_recording())),
            ("takes".to_owned(), json!(s.takes())),
            ("app_exited".to_owned(), json!(flag("exited")?)),
        ]))
    }
}

/// `Session` の `Debug` の表示から、真偽の欄を1つ読む。
fn flag(shown: &str, name: &'static str) -> Result<bool> {
    shown
        .split(['{', '}', ','])
        .filter_map(|field| field.split_once(':'))
        .find(|(key, _)| key.trim() == name)
        .and_then(|(_, value)| value.trim().parse().ok())
        .ok_or_else(|| AdapterError::caused("Session の表示に、読みたい欄が無い", &name))
}
