//! 音声の操作の受領証・予期できる失敗・戻り値の形を、host を差し替えて確かめる
//! （`DEC-NWRM7M`）。 `execute.rs` の試験の一部。
//!
//! デバイスに触る側は `koeru-app` が持つ。 ここが見るのは、host の答えが契約の形に写ること。

use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};

use async_graphql::futures_util::StreamExt as _;
use async_graphql::futures_util::stream;
use koeru_core::project::{Library, Manifest, Method};
use koeru_failure::{Class, Failure, Outcome};
use koeru_graphql::{ExecuteRequest, Executor, OpenProjects, Operations, Services};
use koeru_model::leak::LeakCheck;
use koeru_runtime::audio::{
    ArmRequest, AudioEnvironment, AudioHost, CalibrateRequest, Calibrated, ChannelSource,
    CurrentStopped, GainControl, InputAnswer, InputDevice, InputFrame, InputLease, InputLeaseEnded,
    InputLeaseId, InputSeen, MicProcessing, MixRequest, OutputRoute, PlaybackEnd, PlaybackId,
    PlaybackSeen, Probe, Started, Watch,
};
use koeru_runtime::host::{Applied, HostFailure, Receipts};
use koeru_runtime::library::LibraryStore;
use koeru_runtime::privacy::PrivacyStore;
use koeru_runtime::{ProjectLease, ProjectRuntime};
use serde_json::{Value, json};

use super::{NoApplication, NoSongs, NoSubbanks, Opener, Slot, distribution, recording, review};

const ENVIRONMENT: &str = "
query Environment {
  audio {
    __typename
    ... on AudioEnvironment { inputDevices { id name isDefault nativeSampleRate channelCount } outputRoute }
    ... on Problem { code class }
  }
}";

const ARM: &str = "
mutation Arm($lease: ProjectLease!, $id: OperationId!, $device: DeviceId!) {
  armInput(input: { lease: $lease, operationId: $id, device: $device }) {
    receipt { commit replayed }
    outcome {
      __typename
      ... on InputArmed { input { id device processing gainControl channels { mixed channel mayMix } } }
      ... on Problem { code class commit }
      ... on DeviceUnavailable { device }
    }
  }
}";

const PLAY_TAKE: &str = "
mutation PlayTake($lease: ProjectLease!, $take: TakeId!) {
  playTake(input: { lease: $lease, take: $take }) {
    outcome {
      __typename
      ... on PlaybackStarted { durationMs }
      ... on Problem { code class }
    }
  }
}";

const PROBE: &str = "
mutation Probe($input: InputLeaseId!, $ms: Int = 1) {
  probeInput(input: { input: $input, durationMs: $ms }) {
    outcome { __typename ... on InputProbed { peak alive } ... on Problem { code } }
  }
}";

const CALIBRATE: &str = "
mutation Calibrate($lease: ProjectLease!, $id: OperationId!, $input: InputLeaseId!) {
  calibrateInput(input: { lease: $lease, operationId: $id, input: $input, durationMs: 100 }) {
    receipt { commit replayed }
    outcome {
      __typename
      ... on InputCalibrated { gain control peakDbfs settled }
      ... on Problem { code }
    }
  }
}";

const RESTORE: &str = "
mutation Restore($input: InputLeaseId!) {
  restoreSavedGain(input: { input: $input }) {
    outcome { __typename ... on SavedGainRestored { gain } ... on Problem { code } }
  }
}";

const MIX: &str = "
mutation Mix($lease: ProjectLease!, $id: OperationId!, $input: InputLeaseId!) {
  mixInputChannels(input: { lease: $lease, operationId: $id, input: $input }) {
    receipt { commit replayed }
    outcome {
      __typename
      ... on InputChannelsMixed { channels { mixed channel mayMix } }
      ... on Problem { code }
    }
  }
}";

const LEAK: &str = "
mutation Leak($input: InputLeaseId!) {
  checkGuideLeak(input: { input: $input, tone: 60 }) {
    outcome {
      __typename
      ... on GuideLeakChecked { check { correlation lagMs leaking } }
      ... on Problem { code }
    }
  }
}";

const PITCH: &str = "
mutation Pitch($input: InputLeaseId!) {
  playGuidePitch(input: { input: $input, tone: 60 }) {
    outcome { __typename ... on PlaybackStarted { playback durationMs } ... on Problem { code } }
  }
}";

const AUDITION: &str = "
mutation Audition($lease: ProjectLease!) {
  auditionTake(input: { lease: $lease, take: \"1\", tone: 60, lengthMs: 500 }) {
    outcome { __typename ... on PlaybackStarted { playback durationMs } ... on Problem { code } }
  }
}";

const STOP: &str = "
mutation Stop($playback: PlaybackId) {
  stopPlayback(input: { playback: $playback }) {
    outcome {
      __typename
      ... on PlaybackStopped { playback }
      ... on PlaybackAlreadyEnded { playback }
      ... on NothingPlaying { lastPlayback }
    }
  }
}";

const INPUT: &str = "
query Input($lease: ProjectLease!) {
  project(lease: $lease) {
    ... on Project { recording { input { id device processing } } }
  }
}";

const ENVELOPE: &str = "
subscription Envelope($input: InputLeaseId!) {
  inputEnvelope(input: $input) {
    __typename
    ... on InputEnvelopeFrame { position steps { low high } clippedRuns prerollMs dropped }
    ... on StorageProblem { class commit }
    ... on Problem { code }
  }
}";

const PLAYBACK: &str = "
subscription Playback($playback: PlaybackId!) {
  playbackEvents(playback: $playback) {
    __typename
    ... on PlaybackProgress { positionMs }
    ... on PlaybackEnded { reason }
  }
}";

/// 決めた答えを返す host。
#[derive(Default)]
pub(crate) struct Fake {
    armed: Mutex<u32>,
    calibrated: Mutex<u32>,
    /// 次に呼ぶ操作が返す失敗。
    refusal: Mutex<Option<HostFailure>>,
    /// 入力への貸与が切れている。
    ended: Mutex<bool>,
    /// 鳴っているもの。
    playing: Mutex<Option<PlaybackId>>,
    /// 最後に鳴らして、鳴り終わったもの。
    finished: Mutex<Option<PlaybackId>>,
    /// 最後に開いた入力。
    open: Mutex<Option<InputLease>>,
}

impl Fake {
    fn answer<T>(&self, value: T) -> Result<T, HostFailure> {
        match self.refusal.lock().expect("毒されていない").take() {
            Some(e) => Err(e),
            None => Ok(value),
        }
    }

    fn on_input<T>(&self, value: T) -> Result<InputAnswer<T>, HostFailure> {
        if *self.ended.lock().expect("毒されていない") {
            return Ok(Err(InputLeaseEnded));
        }
        self.answer(value).map(Ok)
    }

    fn refuse_next(&self, e: HostFailure) {
        *self.refusal.lock().expect("毒されていない") = Some(e);
    }

    fn start(&self) -> Result<Started, HostFailure> {
        let id = PlaybackId::generate();
        let started = self.answer(Started {
            id,
            duration_ms: 1200.0,
        })?;
        *self.playing.lock().expect("毒されていない") = Some(id);
        Ok(started)
    }
}

/// 音声の側の失敗。 code と分類だけを決める。
#[derive(Debug, thiserror::Error)]
#[error("試験の失敗")]
struct Refused(&'static str, Class);

impl Failure for Refused {
    fn code(&self) -> &'static str {
        self.0
    }

    fn class(&self) -> Class {
        self.1
    }
}

fn host_failure(code: &'static str, class: Class) -> HostFailure {
    HostFailure::of(Refused(code, class), Outcome::NotCommitted).at(Some("7".to_owned()))
}

fn applied<T>(value: T) -> Applied<T> {
    Applied {
        value,
        revision: "7".to_owned(),
        committed: true,
    }
}

const CHANNELS: ChannelSource = ChannelSource {
    mixed: true,
    channel: None,
    may_mix: false,
};

impl AudioHost for Fake {
    fn environment(&self) -> Result<AudioEnvironment, HostFailure> {
        self.answer(AudioEnvironment {
            input_devices: vec![InputDevice {
                id: "mic".to_owned(),
                name: "試験のマイク".to_owned(),
                is_default: true,
                native_sample_rate_hz: 48_000,
                channel_count: 2,
            }],
            output_route: OutputRoute::Headphones,
        })
    }

    fn current_input(&self, _: ProjectLease) -> Result<Option<InputLease>, HostFailure> {
        self.answer(self.open.lock().expect("毒されていない").clone())
    }

    fn arm(&self, _: ProjectLease, r: &ArmRequest) -> Result<Applied<InputLease>, HostFailure> {
        // 開いたあとの失敗も数える。
        *self.armed.lock().expect("毒されていない") += 1;
        let opened = InputLease {
            id: InputLeaseId::generate(),
            device: r.device.clone(),
            processing: MicProcessing::Standard,
            gain_control: GainControl::Hardware,
            gain_drift: None,
            channels: ChannelSource {
                mixed: false,
                channel: Some(1),
                may_mix: true,
            },
            last_leak: None,
        };
        let answer = self.answer(applied(opened))?;
        *self.open.lock().expect("毒されていない") = Some(answer.value.clone());
        Ok(answer)
    }

    fn probe(&self, _: InputLeaseId, _: u64) -> Result<InputAnswer<Probe>, HostFailure> {
        self.on_input(Probe {
            peak: 0.5,
            alive: true,
        })
    }

    fn calibrate(
        &self,
        _: ProjectLease,
        _: &CalibrateRequest,
    ) -> Result<Applied<InputAnswer<Calibrated>>, HostFailure> {
        *self.calibrated.lock().expect("毒されていない") += 1;
        self.on_input(Calibrated {
            gain: Some(0.25),
            control: GainControl::Software,
            peak_dbfs: Some(-12.5),
            settled: true,
        })
        .map(applied)
    }

    fn restore_saved_gain(&self, _: InputLeaseId) -> Result<InputAnswer<f32>, HostFailure> {
        self.on_input(0.75)
    }

    fn mix_channels(
        &self,
        _: ProjectLease,
        _: &MixRequest,
    ) -> Result<Applied<InputAnswer<ChannelSource>>, HostFailure> {
        self.on_input(CHANNELS).map(applied)
    }

    fn check_guide_leak(
        &self,
        _: InputLeaseId,
        _: i32,
    ) -> Result<InputAnswer<LeakCheck>, HostFailure> {
        self.on_input(LeakCheck {
            correlation: 0.5,
            lag_ms: 12.0,
            leaking: true,
        })
    }

    fn play_guide_pitch(
        &self,
        _: InputLeaseId,
        _: i32,
    ) -> Result<InputAnswer<Started>, HostFailure> {
        match self.on_input(())? {
            Ok(()) => self.start().map(Ok),
            Err(ended) => Ok(Err(ended)),
        }
    }

    fn play_take(&self, _: ProjectLease, take: i32) -> Result<Started, HostFailure> {
        match take {
            1 => self.start(),
            2 => Err(host_failure("ledger.broken", Class::Storage)),
            _ => Err(host_failure("ledger.unknown_take", Class::Conflict)),
        }
    }

    fn audition_take(
        &self,
        _: ProjectLease,
        _: i32,
        _: i32,
        _: f64,
    ) -> Result<Started, HostFailure> {
        self.start()
    }

    fn stop_playback(&self, playback: PlaybackId) -> Result<bool, HostFailure> {
        let mut playing = self.playing.lock().expect("毒されていない");
        let stopped = *playing == Some(playback);
        if stopped {
            *playing = None;
        }
        self.answer(stopped)
    }

    fn stop_current_playback(&self) -> Result<CurrentStopped, HostFailure> {
        let stopped = self.playing.lock().expect("毒されていない").take();
        self.answer(stopped.map_or(
            CurrentStopped::Nothing {
                last: *self.finished.lock().expect("毒されていない"),
            },
            CurrentStopped::Stopped,
        ))
    }

    fn input_envelope(&self, _: InputLeaseId) -> Result<Watch<InputSeen>, HostFailure> {
        let seen = self.on_input(vec![
            InputSeen::Frame(InputFrame {
                // 32 bit に収まらない位置。
                position: 5_000_000_000,
                steps: vec![(-0.5, 0.25)],
                clipped_runs: 2,
                preroll_ms: 1500,
                dropped: 0,
            }),
            InputSeen::WriteFailed(host_failure("wav.io_failed", Class::Storage)),
            InputSeen::Frame(InputFrame {
                position: 5_000_002_205,
                dropped: 3,
                ..InputFrame::default()
            }),
        ])?;
        Ok(stream::iter(seen.unwrap_or_default()).boxed())
    }

    fn playback_events(&self, playback: PlaybackId) -> Result<Watch<PlaybackSeen>, HostFailure> {
        let end = if *self.playing.lock().expect("毒されていない") == Some(playback) {
            PlaybackEnd::Completed
        } else {
            PlaybackEnd::Stopped
        };
        let progress = PlaybackSeen::Progress { position_ms: 12.5 };
        self.answer(stream::iter([progress, PlaybackSeen::Ended(end)]).boxed())
    }
}

struct Fixture {
    root: PathBuf,
    host: Arc<Fake>,
    lease: String,
    executor: Executor,
}

impl Fixture {
    fn new(tag: &str) -> Self {
        let root = std::env::temp_dir().join(format!(
            "koeru-graphql-audio-{tag}-{}-{}",
            std::process::id(),
            operation_id()
        ));
        let dir = Library::open(root.join("library"))
            .expect("開けること")
            .create(&Manifest {
                display_name: "試験".to_owned(),
                method: Method::Single,
                item_count: 5,
                derived_from: None,
                preset_id: None,
                inventory_version: None,
            })
            .expect("作れること");
        koeru_core::db::Ledger::open(dir.db_path()).expect("台帳を作れること");
        let runtime = ProjectRuntime::open(dir).expect("開けること");
        let lease = runtime.lease().to_string();
        let slot = Arc::new(Slot(
            Mutex::new(Some(runtime)),
            OnceLock::new(),
            Mutex::new(None),
        ));
        let host = Arc::new(Fake::default());
        let operations = json!({
            "environment": ENVIRONMENT,
            "arm": ARM,
            "play_take": PLAY_TAKE,
            "probe": PROBE,
            "calibrate": CALIBRATE,
            "restore": RESTORE,
            "mix": MIX,
            "leak": LEAK,
            "pitch": PITCH,
            "audition": AUDITION,
            "stop": STOP,
            "input": INPUT,
            "envelope": ENVELOPE,
            "playback": PLAYBACK,
        });
        let executor = Executor::new(
            Services {
                privacy: Arc::new(PrivacyStore::at(root.join("privacy.json"))),
                library: Arc::new(LibraryStore::at(root.join("library"))),
                projects: Arc::clone(&slot) as Arc<dyn OpenProjects>,
                lifecycle: Arc::new(Opener {
                    library: root.join("library"),
                    slot: Arc::clone(&slot),
                    refuse: Arc::default(),
                }),
                audio: Arc::clone(&host) as Arc<dyn AudioHost>,
                subbanks: Arc::new(NoSubbanks),
                reviews: Arc::new(review::Fake(Arc::clone(&slot))),
                recording: Arc::new(recording::Fake::new(slot)),
                exports: Arc::new(distribution::Scripted::default()),
                songs: Arc::new(NoSongs),
                application: Arc::new(NoApplication),
                receipts: Receipts::default(),
            },
            Operations::from_persisted(&operations.to_string()).expect("読めること"),
        );
        Self {
            root,
            host,
            lease,
            executor,
        }
    }

    fn run(&self, operation: &str, variables: Value) -> Value {
        let response = futures_executor::block_on(self.executor.execute(ExecuteRequest {
            operation: operation.to_owned(),
            variables,
        }));
        serde_json::to_value(response).expect("直列化できること")
    }

    /// `errors` が無いことを見て、root の欄の中身を返す。
    fn data(&self, operation: &str, field: &str, variables: Value) -> Value {
        let response = self.run(operation, variables);
        assert_eq!(response.get("errors"), None, "{response}");
        response["data"][field].clone()
    }

    /// 購読し、閉じるまでに届いた応答を全部読む。
    fn watch(&self, operation: &str, variables: Value) -> Vec<Value> {
        let responses = self.executor.subscribe(ExecuteRequest {
            operation: operation.to_owned(),
            variables,
        });
        futures_executor::block_on_stream(responses)
            .map(|r| serde_json::to_value(r).expect("直列化できること"))
            .collect()
    }

    fn arm(&self, id: &str, device: &str) -> Value {
        self.data(
            "arm",
            "armInput",
            json!({ "lease": self.lease, "id": id, "device": device }),
        )
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn operation_id() -> String {
    koeru_runtime::OperationId::generate().as_str().to_owned()
}

fn input() -> String {
    InputLeaseId::generate().to_string()
}

#[test]
fn 入力の一覧と出力の種別を返す() {
    let f = Fixture::new("environment");
    assert_eq!(
        f.data("environment", "audio", Value::Null),
        json!({
            "__typename": "AudioEnvironment",
            "inputDevices": [{
                "id": "mic", "name": "試験のマイク", "isDefault": true,
                "nativeSampleRate": 48000, "channelCount": 2,
            }],
            "outputRoute": "HEADPHONES",
        })
    );
}

#[test]
fn 送り直しは開き直さず_同じ受領証を返す() {
    let f = Fixture::new("replay");
    let id = operation_id();
    let first = f.arm(&id, "mic");
    assert_eq!(
        first["receipt"],
        json!({ "commit": "COMMITTED", "replayed": false })
    );
    let again = f.arm(&id, "mic");
    assert_eq!(again["receipt"]["replayed"], true);
    assert_eq!(again["outcome"], first["outcome"]);
    let reused = f.arm(&id, "other");
    assert_eq!(reused["outcome"]["__typename"], "OperationIdReused");
    assert_eq!(*f.host.armed.lock().expect("毒されていない"), 1);
}

#[test]
fn 断った選択は確定せず_送り直すともう一度試す() {
    let f = Fixture::new("refused");
    f.host
        .refuse_next(host_failure("app.already_recording", Class::Rejected));
    let id = operation_id();
    let refused = f.arm(&id, "mic");
    assert_eq!(refused["receipt"]["commit"], "NOT_COMMITTED");
    assert_eq!(
        refused["outcome"],
        json!({
            "__typename": "ResourceBusy", "code": "app.already_recording",
            "class": "REJECTED", "commit": "NOT_COMMITTED",
        })
    );
    assert_eq!(f.arm(&id, "mic")["outcome"]["__typename"], "InputArmed");
}

/// ストリームは開いているので、送り直しで開き直すと2回当たる。
#[test]
fn 開いたあとの失敗は確定したと言い_送り直しでは開き直さない() {
    let f = Fixture::new("late");
    let mut late = host_failure("app.late", Class::DeviceUnavailable);
    late.outcome = Outcome::Committed;
    f.host.refuse_next(late);
    let id = operation_id();
    let first = f.arm(&id, "mic");
    assert_eq!(
        first["receipt"],
        json!({ "commit": "COMMITTED", "replayed": false })
    );
    assert_eq!(
        first["outcome"],
        json!({
            "__typename": "DeviceUnavailable", "code": "app.late",
            "class": "DEVICE_UNAVAILABLE", "commit": "COMMITTED", "device": "mic",
        })
    );
    let again = f.arm(&id, "mic");
    assert_eq!(again["receipt"]["replayed"], true);
    assert_eq!(again["outcome"], first["outcome"]);
    assert_eq!(*f.host.armed.lock().expect("毒されていない"), 1);
}

#[test]
fn 閉じた貸与では_デバイスに触らない() {
    let f = Fixture::new("lease");
    let armed = f.data(
        "arm",
        "armInput",
        json!({
            "lease": "00000000-0000-4000-8000-000000000000",
            "id": operation_id(), "device": "mic",
        }),
    );
    assert_eq!(armed["outcome"]["__typename"], "ProjectLeaseExpired");
    assert_eq!(*f.host.armed.lock().expect("毒されていない"), 0);
}

#[test]
fn テイクの再生の答えを_分類から写す() {
    let f = Fixture::new("take");
    let play = |take: &str| f.run("play_take", json!({ "lease": f.lease, "take": take }));
    assert_eq!(
        play("1")["data"]["playTake"]["outcome"],
        json!({ "__typename": "PlaybackStarted", "durationMs": 1200.0 })
    );
    for missing in ["9", "読めない"] {
        assert_eq!(
            play(missing)["data"]["playTake"]["outcome"]["__typename"],
            "ReferenceNotFound"
        );
    }
    // union に無い分類は `errors[]` に出る。
    let broken = play("2");
    assert_eq!(broken["errors"][0]["extensions"]["code"], "ledger.broken");
}

#[test]
fn 読めない入力の貸与は_終わったものとして返す() {
    let f = Fixture::new("probe");
    let probe = |input: String| f.data("probe", "probeInput", json!({ "input": input }));
    assert_eq!(
        probe(input())["outcome"],
        json!({ "__typename": "InputProbed", "peak": 0.5, "alive": true })
    );
    assert_eq!(
        probe("読めない".to_owned())["outcome"],
        json!({ "__typename": "InputLeaseEnded", "code": "audio.input_lease_ended" })
    );
}

/// 0 ミリ秒で測ると必ず無音と読み、届いているストリームを落とす。
#[test]
fn 正でない長さの入力の確認は_測らずに断る() {
    let f = Fixture::new("duration");
    for ms in [0, -1] {
        let response = f.run("probe", json!({ "input": input(), "ms": ms }));
        let error = &response["errors"][0]["extensions"];
        assert_eq!(error["code"], "audio.invalid_duration", "{response}");
    }
}

#[test]
fn 音高を鳴らせない理由は_入力の終わりと断りに分かれる() {
    let f = Fixture::new("pitch");
    let play = || {
        f.data("pitch", "playGuidePitch", json!({ "input": input() }))["outcome"]["__typename"]
            .clone()
    };
    f.host
        .refuse_next(host_failure("recording.guide_leaks", Class::Rejected));
    assert_eq!(play(), "ActionRejected");
    *f.host.ended.lock().expect("毒されていない") = true;
    assert_eq!(play(), "InputLeaseEnded");
}

/// 切り出しが素材に収まらないのは oto を直せば済む。 想定外の失敗として出すと直し方が消える。
#[test]
fn 合成器の失敗は_分類によらず_合成の失敗として返す() {
    let f = Fixture::new("synth");
    f.host.refuse_next(host_failure(
        "synth.region_out_of_range",
        Class::InvalidInput,
    ));
    assert_eq!(
        f.data("audition", "auditionTake", json!({ "lease": f.lease }))["outcome"],
        json!({ "__typename": "EngineFailed", "code": "synth.region_out_of_range" })
    );
}

#[test]
fn 校正は結果と受領証を返し_送り直しで繰り返さない() {
    let f = Fixture::new("calibrate");
    let variables = json!({ "lease": f.lease, "id": operation_id(), "input": input() });
    let first = f.data("calibrate", "calibrateInput", variables.clone());
    assert_eq!(
        first["receipt"],
        json!({ "commit": "COMMITTED", "replayed": false })
    );
    assert_eq!(
        first["outcome"],
        json!({
            "__typename": "InputCalibrated", "gain": 0.25, "control": "SOFTWARE",
            "peakDbfs": -12.5, "settled": true,
        })
    );
    let again = f.data("calibrate", "calibrateInput", variables);
    assert_eq!(again["receipt"]["replayed"], true);
    assert_eq!(*f.host.calibrated.lock().expect("毒されていない"), 1);
}

/// 控えは領域と意図の種類をまたいで1つ。 読めない入力への断りより、使い回しの断りが先。
#[test]
fn 使い回した識別子は_入力が読めなくても使い回しとして断る() {
    let f = Fixture::new("reuse");
    let calibrate = |id: &str, input: &str| {
        f.data(
            "calibrate",
            "calibrateInput",
            json!({ "lease": f.lease, "id": id, "input": input }),
        )
    };
    let id = operation_id();
    f.arm(&id, "mic");
    for input in [input(), "読めない".to_owned()] {
        assert_eq!(
            calibrate(&id, &input)["outcome"]["__typename"],
            "OperationIdReused"
        );
    }
    let ended = calibrate(&operation_id(), "読めない");
    assert_eq!(
        ended["receipt"],
        json!({ "commit": "NOT_COMMITTED", "replayed": false })
    );
    assert_eq!(ended["outcome"]["__typename"], "InputLeaseEnded");
    assert_eq!(*f.host.calibrated.lock().expect("毒されていない"), 0);
}

#[test]
fn 保存ゲインの復元は戻した値か断りを返す() {
    let f = Fixture::new("restore");
    let restore = || f.data("restore", "restoreSavedGain", json!({ "input": input() }));
    assert_eq!(
        restore()["outcome"],
        json!({ "__typename": "SavedGainRestored", "gain": 0.75 })
    );
    f.host
        .refuse_next(host_failure("app.no_saved_gain", Class::Rejected));
    assert_eq!(
        restore()["outcome"],
        json!({ "__typename": "ActionRejected", "code": "app.no_saved_gain" })
    );
}

#[test]
fn チャンネルの混合は混ぜたあとの取り方を返す() {
    let f = Fixture::new("mix");
    let mixed = f.data(
        "mix",
        "mixInputChannels",
        json!({ "lease": f.lease, "id": operation_id(), "input": input() }),
    );
    assert_eq!(
        mixed["receipt"],
        json!({ "commit": "COMMITTED", "replayed": false })
    );
    assert_eq!(
        mixed["outcome"],
        json!({
            "__typename": "InputChannelsMixed",
            "channels": { "mixed": true, "channel": null, "mayMix": false },
        })
    );
}

#[test]
fn 回り込みの検査は測った値を返す() {
    let f = Fixture::new("leak");
    let check = || f.data("leak", "checkGuideLeak", json!({ "input": input() }));
    assert_eq!(
        check()["outcome"],
        json!({
            "__typename": "GuideLeakChecked",
            "check": { "correlation": 0.5, "lagMs": 12.0, "leaking": true },
        })
    );
    *f.host.ended.lock().expect("毒されていない") = true;
    assert_eq!(check()["outcome"]["__typename"], "InputLeaseEnded");
}

#[test]
fn 鳴らした再生は識別子と長さを返し_1回だけ止められる() {
    let f = Fixture::new("stop");
    for (operation, field, variables) in [
        ("pitch", "playGuidePitch", json!({ "input": input() })),
        ("audition", "auditionTake", json!({ "lease": f.lease })),
    ] {
        let started = f.data(operation, field, variables)["outcome"].clone();
        assert_eq!(started["__typename"], "PlaybackStarted", "{field}");
        assert_eq!(started["durationMs"], 1200.0, "{field}");
        let playback = started["playback"].clone();
        let stop =
            || f.data("stop", "stopPlayback", json!({ "playback": playback }))["outcome"].clone();
        assert_eq!(
            stop(),
            json!({ "__typename": "PlaybackStopped", "playback": playback })
        );
        assert_eq!(
            stop(),
            json!({ "__typename": "PlaybackAlreadyEnded", "playback": playback })
        );
    }
    assert_eq!(
        f.data("stop", "stopPlayback", json!({ "playback": "読めない" }))["outcome"]["__typename"],
        "PlaybackAlreadyEnded"
    );
}

/// 基準音のように名前を受け取っていない音と、読み手が起き上がる前からの音のための道。
#[test]
fn 名前を省くと鳴っているものを止め_無ければそう言う() {
    let f = Fixture::new("stop-current");
    let stop = |variables| f.data("stop", "stopPlayback", variables)["outcome"].clone();
    let nothing = json!({ "__typename": "NothingPlaying", "lastPlayback": null });
    for omitted in [json!({}), json!({ "playback": null })] {
        let started = f.data("pitch", "playGuidePitch", json!({ "input": input() }));
        let playback = &started["outcome"]["playback"];
        assert_eq!(
            stop(omitted.clone()),
            json!({ "__typename": "PlaybackStopped", "playback": playback })
        );
        assert_eq!(stop(omitted), nothing);
    }

    let last = PlaybackId::generate();
    *f.host.finished.lock().expect("毒されていない") = Some(last);
    assert_eq!(
        stop(json!({})),
        json!({ "__typename": "NothingPlaying", "lastPlayback": last.to_string() })
    );

    // 読めない名前を、省いたことにしない。 鳴っている別の音を止めてしまう。
    f.data("pitch", "playGuidePitch", json!({ "input": input() }));
    assert_eq!(
        stop(json!({ "playback": "読めない" }))["__typename"],
        "PlaybackAlreadyEnded"
    );
    assert_eq!(stop(json!({}))["__typename"], "PlaybackStopped");
}

#[test]
fn 包絡は契約の形で流れ_貸与の終わりを1件流して閉じる() {
    let f = Fixture::new("envelope");
    let ended = json!({ "data": { "inputEnvelope": {
        "__typename": "InputLeaseEnded", "code": "audio.input_lease_ended",
    } } });
    assert_eq!(
        f.watch("envelope", json!({ "input": input() })),
        [
            json!({ "data": { "inputEnvelope": {
                "__typename": "InputEnvelopeFrame", "position": 5_000_000_000_u64,
                "steps": [{ "low": -0.5, "high": 0.25 }],
                "clippedRuns": 2, "prerollMs": 1500.0, "dropped": 0,
            } } }),
            // 録っている途中の書き込みの失敗。 入力は開いたままなので、流れは続く。
            json!({ "data": { "inputEnvelope": {
                "__typename": "StorageProblem", "code": "wav.io_failed",
                "class": "STORAGE", "commit": "NOT_COMMITTED",
            } } }),
            json!({ "data": { "inputEnvelope": {
                "__typename": "InputEnvelopeFrame", "position": 5_000_002_205_u64,
                "steps": [], "clippedRuns": 0, "prerollMs": 0.0, "dropped": 3,
            } } }),
            ended.clone(),
        ]
    );
    let only_ended = [ended];
    let unreadable = f.watch("envelope", json!({ "input": "読めない" }));
    assert_eq!(unreadable, only_ended);
    *f.host.ended.lock().expect("毒されていない") = true;
    // 必ず届く正常な終わりなので、失敗として残さない。
    let count = super::observe::recorded(|| {
        let closed = f.watch("envelope", json!({ "input": input() }));
        assert_eq!(closed, only_ended);
    });
    assert_eq!(count, 0);
}

#[test]
fn 再生の経過は_終わり方を1件流して閉じる() {
    let f = Fixture::new("playback");
    let events = |playback: &Value| f.watch("playback", json!({ "playback": playback }));
    let end = |reason: &str| {
        json!({ "data": { "playbackEvents": {
            "__typename": "PlaybackEnded", "reason": reason,
        } } })
    };
    let started = f.data("pitch", "playGuidePitch", json!({ "input": input() }));
    assert_eq!(
        events(&started["outcome"]["playback"]),
        [
            json!({ "data": { "playbackEvents": {
                "__typename": "PlaybackProgress", "positionMs": 12.5,
            } } }),
            end("COMPLETED"),
        ]
    );
    assert_eq!(events(&json!("読めない")), [end("STOPPED")]);
}

#[test]
fn 購読できない要求は_理由を1件流して閉じる() {
    let f = Fixture::new("refused-watch");
    for (operation, variables, code) in [
        (ENVELOPE, Value::Null, "graphql.unknown_operation"),
        ("environment", Value::Null, "graphql.not_a_subscription"),
        ("envelope", Value::Null, "graphql.invalid_request"),
    ] {
        let all = f.watch(operation, variables);
        assert_eq!(all.len(), 1, "{all:?}");
        assert_eq!(all[0]["errors"][0]["extensions"]["code"], code, "{all:?}");
    }
    f.host
        .refuse_next(host_failure("app.broken", Class::Internal));
    let all = f.watch("envelope", json!({ "input": input() }));
    assert_eq!(all.len(), 1, "{all:?}");
    assert_eq!(all[0]["errors"][0]["extensions"]["code"], "app.broken");
}

/// どれも操作の途中で起こりうる。 枝が無いと、画面は想定外の失敗としか言えない。
#[test]
fn 収録中と保存の失敗は_想定外の失敗にしない() {
    let f = Fixture::new("expected");
    let recording = || host_failure("app.already_recording", Class::Rejected);
    let storage = || host_failure("ledger.sqlite", Class::Storage);
    let on_input = || json!({ "lease": f.lease, "id": operation_id(), "input": input() });
    for (operation, field, variables, failure, want) in [
        (
            "calibrate",
            "calibrateInput",
            on_input(),
            recording(),
            "ActionRejected",
        ),
        (
            "calibrate",
            "calibrateInput",
            on_input(),
            storage(),
            "StorageProblem",
        ),
        (
            "mix",
            "mixInputChannels",
            on_input(),
            storage(),
            "StorageProblem",
        ),
        (
            "leak",
            "checkGuideLeak",
            json!({ "input": input() }),
            recording(),
            "ActionRejected",
        ),
        (
            "arm",
            "armInput",
            json!({ "lease": f.lease, "id": operation_id(), "device": "mic" }),
            storage(),
            "StorageProblem",
        ),
    ] {
        let code = failure.code;
        f.host.refuse_next(failure);
        let answer = f.data(operation, field, variables);
        assert_eq!(answer["outcome"]["__typename"], want, "{field}: {answer}");
        assert_eq!(answer["outcome"]["code"], code, "{field}: {answer}");
    }
}

/// 画面を離れて戻ったあとも、開いたままの入力の貸与を引き直せる。
#[test]
fn 開いている入力を引き直せて_開いていなければnull() {
    let f = Fixture::new("current");
    let current =
        || f.data("input", "project", json!({ "lease": f.lease }))["recording"]["input"].clone();
    assert_eq!(current(), Value::Null);
    let armed = f.arm(&operation_id(), "mic")["outcome"]["input"].clone();
    assert_eq!(
        current(),
        json!({ "id": armed["id"], "device": "mic", "processing": "STANDARD" })
    );
}
