/*
 * story 用の、入力を持つ Rust の代わり。 開いているかを覚えて、`~/lib/input-lease` の
 * operation に答える。 断り方と、失敗したときに何が残るかは `Studio::arm_device` と
 * `probe_input` に合わせる。
 */
import {
  ArmInputDocument,
  CurrentCaptureDocument,
  CurrentInputDocument,
  InputDevicesDocument,
  ProbeInputDocument,
} from "~/gql/graphql";
import { on } from "~/lib/graphql/bridge.mock";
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
      recording: { activeCapture: recording ? { id: "capture" as CaptureId } : null },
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

  return {
    /** Rust の側で開き直す（挿し直し）。 */
    開き直す: (device: string) => void arm(device),
    /** Rust の側で閉じる（抜けた）。 */
    閉じる: () => {
      opened = null;
    },
    録り終える: () => {
      recording = false;
    },
  };
};
