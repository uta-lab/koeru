//! 音声の操作の受領証・予期できる失敗・戻り値の形を、host を差し替えて確かめる
//! （`DEC-NWRM7M`）。 `execute.rs` の試験の一部。
//!
//! デバイスに触る側は `koeru-app` が持つ。 ここが見るのは、host の答えが契約の形に写ること。

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use koeru_core::project::{Library, Manifest, Method};
use koeru_failure::{Class, Outcome};
use koeru_graphql::{ExecuteRequest, Executor, OpenProjects, Operations, Services};
use koeru_model::leak::LeakCheck;
use koeru_runtime::audio::{
    AudioEnvironment, AudioError, AudioHost, AudioService, Calibrated, ChannelSource, GainControl,
    HostFailure, InputDevice, InputLease, InputLeaseId, MicProcessing, OutputRoute, PlaybackId,
    Probe, Started,
};
use koeru_runtime::privacy::PrivacyStore;
use koeru_runtime::{ProjectLease, ProjectRuntime};
use serde_json::{Value, json};

use super::{Opener, Slot};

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
mutation Probe($input: InputLeaseId!) {
  probeInput(input: { input: $input, durationMs: 1 }) {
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
mutation Stop($playback: PlaybackId!) {
  stopPlayback(input: { playback: $playback }) {
    outcome {
      __typename
      ... on PlaybackStopped { playback }
      ... on PlaybackAlreadyEnded { playback }
    }
  }
}";

/// 決めた答えを返す host。
#[derive(Default)]
pub(crate) struct Fake {
    armed: Mutex<u32>,
    calibrated: Mutex<u32>,
    /// 次に呼ぶ操作が返す失敗。
    refusal: Mutex<Option<AudioError>>,
    /// 鳴っているもの。
    playing: Mutex<Option<PlaybackId>>,
}

impl Fake {
    fn answer<T>(&self, value: T) -> Result<T, AudioError> {
        match self.refusal.lock().expect("毒されていない").take() {
            Some(e) => Err(e),
            None => Ok(value),
        }
    }

    fn refuse_next(&self, e: AudioError) {
        *self.refusal.lock().expect("毒されていない") = Some(e);
    }

    fn start(&self) -> Result<Started, AudioError> {
        let id = PlaybackId::generate();
        let started = self.answer(Started {
            id,
            duration_ms: 1200.0,
        })?;
        *self.playing.lock().expect("毒されていない") = Some(id);
        Ok(started)
    }
}

fn host_failure(code: &'static str, class: Class) -> AudioError {
    AudioError::Host(HostFailure {
        code,
        class,
        action: class.action(),
        outcome: Outcome::NotCommitted,
    })
}

const CHANNELS: ChannelSource = ChannelSource {
    mixed: true,
    channel: None,
    may_mix: false,
};

impl AudioHost for Fake {
    fn environment(&self) -> Result<AudioEnvironment, AudioError> {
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

    fn revision(&self, _: &ProjectLease) -> Option<String> {
        Some("7".to_owned())
    }

    fn arm(&self, _: &ProjectLease, device: &str) -> Result<InputLease, AudioError> {
        let lease = self.answer(InputLease {
            id: InputLeaseId::generate(),
            device: device.to_owned(),
            processing: MicProcessing::Standard,
            gain_control: GainControl::Hardware,
            gain_drift: None,
            channels: ChannelSource {
                mixed: false,
                channel: Some(1),
                may_mix: true,
            },
            last_leak: None,
        })?;
        *self.armed.lock().expect("毒されていない") += 1;
        Ok(lease)
    }

    fn probe(&self, _: InputLeaseId, _: u64) -> Result<Probe, AudioError> {
        self.answer(Probe {
            peak: 0.5,
            alive: true,
        })
    }

    fn calibrate(
        &self,
        _: &ProjectLease,
        _: InputLeaseId,
        _: u64,
    ) -> Result<Calibrated, AudioError> {
        let done = self.answer(Calibrated {
            gain: Some(0.25),
            control: GainControl::Software,
            peak_dbfs: Some(-12.5),
            settled: true,
        })?;
        *self.calibrated.lock().expect("毒されていない") += 1;
        Ok(done)
    }

    fn restore_saved_gain(&self, _: InputLeaseId) -> Result<f32, AudioError> {
        self.answer(0.75)
    }

    fn mix_channels(&self, _: &ProjectLease, _: InputLeaseId) -> Result<ChannelSource, AudioError> {
        self.answer(CHANNELS)
    }

    fn check_guide_leak(&self, _: InputLeaseId, _: i32) -> Result<LeakCheck, AudioError> {
        self.answer(LeakCheck {
            correlation: 0.5,
            lag_ms: 12.0,
            leaking: true,
        })
    }

    fn play_guide_pitch(&self, _: InputLeaseId, _: i32) -> Result<Started, AudioError> {
        self.start()
    }

    fn play_take(&self, _: &ProjectLease, take: i32) -> Result<Started, AudioError> {
        match take {
            1 => self.start(),
            2 => Err(host_failure("ledger.broken", Class::Storage)),
            _ => Err(host_failure("ledger.unknown_take", Class::Conflict)),
        }
    }

    fn audition_take(
        &self,
        _: &ProjectLease,
        _: i32,
        _: i32,
        _: f64,
    ) -> Result<Started, AudioError> {
        self.start()
    }

    fn stop_playback(&self, playback: PlaybackId) -> Result<bool, AudioError> {
        let mut playing = self.playing.lock().expect("毒されていない");
        let stopped = *playing == Some(playback);
        if stopped {
            *playing = None;
        }
        self.answer(stopped)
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
        let slot = Arc::new(Slot(Mutex::new(Some(runtime))));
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
        });
        let executor = Executor::new(
            Services {
                privacy: Arc::new(PrivacyStore::at(root.join("privacy.json"))),
                projects: Arc::clone(&slot) as Arc<dyn OpenProjects>,
                lifecycle: Arc::new(Opener {
                    library: root.join("library"),
                    slot,
                    refuse: Arc::default(),
                }),
                audio: Arc::new(AudioService::new(Arc::clone(&host) as Arc<dyn AudioHost>)),
                subbanks: Arc::new(super::NoSubbanks),
                receipts: koeru_runtime::host::Receipts::default(),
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
    f.host.refuse_next(AudioError::InputLeaseEnded);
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
