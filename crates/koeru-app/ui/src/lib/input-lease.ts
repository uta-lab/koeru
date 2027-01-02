/*
 * いまの入力の貸与（`InputLease`）を画面で持つ場所。 ここ以外に作らない。
 *
 * 持ち主は Rust。 画面は読んだ写しを `inputQuery` の鍵に置くだけで、読みはマイクを
 * 開きも閉じもしない。 開くのは `openInput` と `ensureInput` だけ。
 *
 * - 録る直前（`startTake`）: `await ensureInput(queryClient, project, 選んでいるマイク, 未選択の文)`。
 *   読み直し、選んでいるマイクが開いていれば今の貸与を返す。 閉じているか別のマイクなら
 *   開いて確かめてから返し、届かなければ投げる。 返った貸与はその操作にだけ使い、持ち続けない。
 * - 開いているマイクに鳴らす・測る: `await openedInput(queryClient, project)`。 開き直さない。
 * - 流し続ける（`inputEnvelope`）: `useQuery(inputQuery(project)).data?.input?.id`。
 * - `InputLeaseEnded` が返ったら `dropInput(queryClient, project, 切れた貸与)`。
 *   古い貸与を消して読み直す。 開き直されていれば、新しいものが入る。
 *
 * 抜き差しの知らせは来ない。 貸与が切れたあとに Rust が開き直したものは、次に読むまで分からない
 * ので、選んだマイクが閉じているあいだは `inputQuery` が見に行く。
 */
import { type QueryClient, queryOptions } from "@tanstack/react-query";

import { graphql } from "~/gql";
import { execute, newOperationId } from "~/lib/graphql/client";
import type { CaptureId, DeviceId, InputLeaseId, ProjectLease } from "~/lib/graphql/scalars";
import { hasInput, PROBE_MS } from "~/lib/levels";
import { ledgerKey } from "~/lib/queries";

const InputDevices = graphql(`
  query InputDevices {
    audio {
      __typename
      ... on AudioEnvironment {
        inputDevices {
          id
          name
        }
      }
      ... on Problem {
        message
      }
    }
  }
`);

const CurrentInput = graphql(`
  query CurrentInput($lease: ProjectLease!) {
    project(lease: $lease) {
      __typename
      ... on Project {
        recording {
          chosenDevice
          input {
            id
            device
          }
        }
      }
      ... on Problem {
        message
      }
    }
  }
`);

const CurrentCapture = graphql(`
  query CurrentCapture($lease: ProjectLease!) {
    project(lease: $lease) {
      __typename
      ... on Project {
        recording {
          activeCapture {
            id
          }
        }
      }
      ... on Problem {
        message
      }
    }
  }
`);

const ArmInput = graphql(`
  mutation ArmInput($lease: ProjectLease!, $operationId: OperationId!, $device: DeviceId!) {
    armInput(input: { lease: $lease, operationId: $operationId, device: $device }) {
      outcome {
        __typename
        ... on InputArmed {
          input {
            id
            processing
          }
        }
        ... on Problem {
          message
        }
      }
    }
  }
`);

const ProbeInput = graphql(`
  mutation ProbeInput($input: InputLeaseId!, $durationMs: Int!) {
    probeInput(input: { input: $input, durationMs: $durationMs }) {
      outcome {
        __typename
        ... on InputProbed {
          peak
        }
        ... on Problem {
          message
        }
      }
    }
  }
`);

/** 選べるマイク。 台帳ではない。抜き差しで変わるが、画面の操作では変わらない。 */
export const inputDevicesQuery = () =>
  queryOptions({
    queryKey: ["devices"],
    queryFn: async () => {
      const { audio } = await execute(InputDevices, {});
      if (audio.__typename !== "AudioEnvironment") throw new Error(audio.message);
      return audio.inputDevices;
    },
  });

/** 読もうとした音源が、もう閉じている。 読み直しても同じ。 */
export class ProjectClosed extends Error {}

/** いま録っている1回。 録っていなければ `null`。 */
export const readCapture = async (lease: ProjectLease): Promise<CaptureId | null> => {
  const { project } = await execute(CurrentCapture, { lease });
  if (project.__typename !== "Project") throw new ProjectClosed(project.message);
  return project.recording.activeCapture?.id ?? null;
};

const readInput = async (lease: ProjectLease) => {
  // 入力を先に引き、収録中かは別の operation で引く。 テイクの確定中は入力の欄がそこで
  // 待つので、収録中かは確定したあとの版から読める。 1つにまとめると、待つ前の版で
  // 「録っている」と答える。
  const { project: opened } = await execute(CurrentInput, { lease });
  if (opened.__typename !== "Project") throw new Error(opened.message);
  const capture = await readCapture(lease);
  return {
    /** この音源で使うと選んだマイク（`REQ-4GQKKD`）。 一度も選んでいなければ `null`。 */
    chosenDevice: opened.recording.chosenDevice ?? null,
    /** 開いている入力。 開いていなければ `null`。 */
    input: opened.recording.input ?? null,
    /** 収録中か。 面を移った先でも「止める」を出すのに要る。 */
    recording: capture !== null,
  };
};

/** 選んだマイクが閉じているあいだ、開き直されたかを見に行く間隔。 */
const REOPENED_MS = 1000;

/**
 * いまの入力。 `ProjectGate` の中で読む。
 *
 * 台帳の鍵の下に置かない。 テイクが確定しても変わらない。
 */
export const inputQuery = (project: ProjectLease) =>
  queryOptions({
    queryKey: ["input", project],
    queryFn: () => readInput(project),
    /*
     * 画面が出るたびに取り直す。
     *
     * 溜めた値を渡さない。 画面は選んでいるマイクと収録中かを初期値として読むので、
     * 古い値を返すとそのまま固定される。
     */
    staleTime: 0,
    gcTime: 0,
    /*
     * 抜けたマイクが戻ると Rust が自分で開き直す（`REQ-6N8YEM`）。
     *
     * 波形の部品には持たせない。 設定の面は閉じているあいだ波形を外すので、一緒に止まって、
     * 戻っても「合わせる」が押せないままになる。 一度も選んでいなければ、ひとりでには開かない。
     */
    refetchInterval: ({ state: { data } }) =>
      data !== undefined && data.input === null && data.chosenDevice !== null ? REOPENED_MS : false,
  });

/**
 * マイクを開いて、届いているかを確かめる（`OBL-RVQ1MV`。 確かめるまで録れない）。
 *
 * `input` が `null` なら音が届いていない。 Rust はストリームを閉じている。
 * 戻る時点で `inputQuery` は取り直してある。
 */
export const openInput = async (
  queryClient: QueryClient,
  project: ProjectLease,
  device: DeviceId,
) => {
  try {
    const { armInput } = await execute(ArmInput, {
      lease: project,
      operationId: newOperationId(),
      device,
    });
    const armed = armInput.outcome;
    if (armed.__typename !== "InputArmed") throw new Error(armed.message);

    const { probeInput } = await execute(ProbeInput, {
      input: armed.input.id,
      durationMs: PROBE_MS,
    });
    const probed = probeInput.outcome;
    if (probed.__typename !== "InputProbed") throw new Error(probed.message);

    return {
      input: hasInput(probed.peak) ? armed.input.id : null,
      processing: armed.input.processing,
    };
  } finally {
    // 開くと収録の区間が台帳に増える（`REQ-RJ3JMN`）。 失敗でも増えていることがある。
    void queryClient.invalidateQueries({ queryKey: ledgerKey });
    await queryClient.invalidateQueries({ queryKey: inputQuery(project).queryKey });
  }
};

/**
 * 録る前の貸与。 開いていないか、開いているのが `preferred` と違えば開き直す（`REQ-4GQKKD`）。
 *
 * `preferred` は画面で選んでいるマイク。 画面の選択と Rust の入力は食い違う。 収録中の
 * 選び直しは断られて前のマイクが開いたままになり、開けなかったあとに Rust が覚えているのは
 * 前に開けたマイク。 どちらも、そのまま録ると画面と別のマイクになる。
 *
 * 返すのは開いている貸与で、音が届いていると確かめたものとは限らない。
 */
export const ensureInput = async (
  queryClient: QueryClient,
  project: ProjectLease,
  preferred: DeviceId | undefined,
  noDevice: string,
): Promise<InputLeaseId> => {
  const now = await queryClient.fetchQuery(inputQuery(project));
  if (now.input !== null && (preferred === undefined || now.input.device === preferred)) {
    return now.input.id;
  }
  const want = preferred ?? now.chosenDevice;
  if (want === null) throw new Error(noDevice);
  const { input } = await openInput(queryClient, project, want);
  if (input === null) {
    throw new Error("マイクから音が届いていません。設定で確かめてください。");
  }
  return input;
};

/**
 * 開いている貸与。 開き直さず、開いていなければ投げる。 鳴らす操作と校正が使う。
 *
 * 開いていなかったことは `inputQuery` に写さない。 閉じたことは波形の購読が知らせ、
 * 戻ったことは `inputQuery` が見に行って見つける。
 */
export const openedInput = async (queryClient: QueryClient, project: ProjectLease) => {
  const now = await readInput(project);
  // 呼ぶ操作は入力を開いたあとにしか出てこないので、開いていたマイクが無くなっている。
  if (now.input === null) throw new Error("マイクを見失った。つながっているか確かめてほしい");
  queryClient.setQueryData(inputQuery(project).queryKey, now);
  return now.input.id;
};

/** 切れた貸与を捨てて読み直す。 ほかの貸与に替わっていれば、残す。 */
export const dropInput = (queryClient: QueryClient, project: ProjectLease, ended: InputLeaseId) => {
  const { queryKey } = inputQuery(project);
  queryClient.setQueryData(queryKey, (now) =>
    now?.input?.id === ended ? { ...now, input: null } : now,
  );
  return queryClient.invalidateQueries({ queryKey });
};
