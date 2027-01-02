/*
 * story 用の、入力を持つ Rust の代わり。 開いているかと録っているかを覚えて、
 * `~/lib/input-lease` の operation と録り始め（`startTake`）に答える。 断り方と、失敗した
 * ときに何が残るかは `Studio::arm_device`・`probe_input`・`host_start_take` に合わせる。
 */
import {
  ArmInputDocument,
  CurrentCaptureDocument,
  CurrentInputDocument,
  FinishTakeDocument,
  InputDevicesDocument,
  ProbeInputDocument,
  type FinishTakeMutation,
  StartTakeDocument,
  type StartTakeMutation,
} from "~/gql/graphql";
import { on } from "~/lib/graphql/bridge.mock";
import { 途中でやめて残った, 派生物を答える, 録れた } from "~/lib/recording.mock";
import type { CaptureId, DeviceId, InputLeaseId } from "~/lib/graphql/scalars";
import { hasInput } from "~/lib/levels";

type Options = {
  devices?: { id: string; name: string }[];
  /** この音源で使うと選んだマイク。 */
  chosen?: string | null;
  /** 選んだマイクを開いた状態で始める。 */
  open?: boolean;
  recording?: boolean;
  /** 開こうとすると失敗するマイク。 */
  unopenable?: string[];
  /** 開いて確かめたときのピーク。 0 なら届いていない。 */
  peak?: number;
  processing?: "STANDARD" | "VOICE_ISOLATION";
};

const CAPTURE = "capture" as CaptureId;

export const 始まった: StartTakeMutation = {
  startTake: { outcome: { __typename: "TakeStarted", capture: { id: CAPTURE } } },
};

export const 確定できない: FinishTakeMutation = {
  finishTake: {
    outcome: {
      __typename: "RecoveryRequired",
      commit: "NOT_COMMITTED",
      code: "recording.recovery_required",
      message: "途中で止まった録音が残っている",
    },
  },
};

export const 貸与が切れていた: StartTakeMutation = {
  startTake: {
    outcome: {
      __typename: "InputLeaseEnded",
      commit: "NOT_COMMITTED",
      message:
        "マイクが切り替わったか、外れています。つながっているか確かめて、もう一度押してください。",
    },
  },
};

export const 入力 = ({
  devices = [{ id: "builtin", name: "MacBook Pro のマイク" }],
  chosen = null,
  open = false,
  recording: startsRecording = false,
  unopenable = [],
  peak = 0.1,
  processing = "STANDARD",
}: Options = {}) => {
  let selected = chosen;
  let opened: { id: InputLeaseId; device: DeviceId } | null = null;
  let recording = startsRecording;
  let leases = 0;
  const arm = (device: string) => {
    leases += 1;
    selected = device;
    opened = { id: `input-${leases}` as InputLeaseId, device: device as DeviceId };
    return opened.id;
  };
  if (open && chosen !== null) arm(chosen);

  on(InputDevicesDocument).respond(() => ({
    audio: {
      __typename: "AudioEnvironment",
      inputDevices: devices.map((d) => ({ id: d.id as DeviceId, name: d.name })),
    },
  }));
  on(CurrentInputDocument).respond(() => ({
    project: {
      __typename: "Project",
      recording: { chosenDevice: selected as DeviceId | null, input: opened },
    },
  }));
  on(CurrentCaptureDocument).respond(() => ({
    project: {
      __typename: "Project",
      recording: { activeCapture: recording ? { id: CAPTURE } : null },
    },
  }));
  on(ArmInputDocument).respond(({ device }) => {
    // 収録中は何も変えずに断る。 前の入力は開いたまま。
    if (recording) {
      return {
        armInput: {
          outcome: { __typename: "ResourceBusy", message: "収録中はマイクを変えられない" },
        },
      };
    }
    // 開く前に前のストリームを落とすので、開けなければ何も残らない。
    if (unopenable.includes(device)) {
      opened = null;
      return {
        armInput: { outcome: { __typename: "DeviceUnavailable", message: "マイクを開けない" } },
      };
    }
    return {
      armInput: {
        outcome: { __typename: "InputArmed", input: { id: arm(device), processing } },
      },
    };
  });
  on(ProbeInputDocument).respond(({ input }) => {
    if (opened?.id !== input) {
      return {
        probeInput: {
          outcome: {
            __typename: "InputLeaseEnded",
            message:
              "マイクが切り替わったか、外れています。つながっているか確かめて、もう一度押してください。",
          },
        },
      };
    }
    if (!hasInput(peak)) opened = null;
    return { probeInput: { outcome: { __typename: "InputProbed", peak } } };
  });
  on(StartTakeDocument).respond(({ input }) => {
    if (opened?.id !== input) return 貸与が切れていた;
    if (recording) {
      return {
        startTake: {
          outcome: { __typename: "ResourceBusy", commit: "NOT_COMMITTED", message: "すでに収録中" },
        },
      };
    }
    recording = true;
    return 始まった;
  });
  派生物を答える();
  on(FinishTakeDocument).respond(({ capture, interrupted }) => {
    if (!recording || capture !== CAPTURE) return 確定できない;
    recording = false;
    return interrupted === true ? 途中でやめて残った : 録れた;
  });

  return {
    /** Rust の側で開き直す（挿し直し）。 */
    開き直す: (device: string) => void arm(device),
    /** Rust の側で閉じる（抜けた）。 */
    閉じる: () => {
      opened = null;
    },
    /** 画面へ答えが届かなくても、Rust の側では録り始めている。 */
    録り始める: () => {
      recording = true;
    },
    録り終える: () => {
      recording = false;
    },
  };
};
