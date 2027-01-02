import { useMutation, useQueryClient } from "@tanstack/react-query";

import { Button } from "~/components/button";
import { Card } from "~/components/card";
import { graphql } from "~/gql";
import { execute, newOperationId } from "~/lib/graphql/client";
import type { InputLeaseId, ProjectLease } from "~/lib/graphql/scalars";
import { dropInput, openedInput } from "~/lib/input-lease";
import { errorMessage } from "~/lib/ipc";
import { ledgerKey } from "~/lib/queries";

/** 校正に使う発声の長さ（秒）。3〜5秒（`REQ-XT9T78`）。 */
const SECONDS = 4;

const CalibrateInput = graphql(`
  mutation CalibrateInput(
    $lease: ProjectLease!
    $operationId: OperationId!
    $input: InputLeaseId!
    $durationMs: Int!
  ) {
    calibrateInput(
      input: { lease: $lease, operationId: $operationId, input: $input, durationMs: $durationMs }
    ) {
      outcome {
        __typename
        ... on InputCalibrated {
          gain
          control
          peakDbfs
          settled
        }
        ... on Problem {
          message
        }
      }
    }
  }
`);

const GainDrift = graphql(`
  query GainDrift($lease: ProjectLease!) {
    project(lease: $lease) {
      __typename
      ... on Project {
        recording {
          input {
            id
            gainDrift {
              savedGain
              currentGain
            }
          }
        }
      }
      ... on Problem {
        message
      }
    }
  }
`);

const RestoreSavedGain = graphql(`
  mutation RestoreSavedGain($input: InputLeaseId!) {
    restoreSavedGain(input: { input: $input }) {
      outcome {
        __typename
        ... on Problem {
          message
        }
      }
    }
  }
`);

type CalibrationCardProps = {
  project: ProjectLease;
  /** マイクを選べているか。 */
  ready: boolean;
  onStatus: (message: string) => void;
};

/**
 * 録るときの大きさを合わせる（`REQ-XT9T78`、`REQ-8MDQTW`）。
 *
 * 関門にしない。 合わなくても録りはじめられる。
 * 3時間の収録の前に、レベル合わせで止められる方がよほど困る。
 *
 * ここだけは目標の範囲を持つ。 `Q-7A2QBZ` で入力レベルの区分は外したが、
 * `REQ-XT9T78` の校正は「目標範囲へ寄せる」工程として定義されているので、
 * 範囲を示すのは判定ではなく手順。合ったかどうかも工程の結果として出す。
 *
 * 良し悪しは言わない（`REQ-XBTGR5`）。 出すのは測った値と、次に何をすればよいか。
 */
export const CalibrationCard = ({ project, ready, onStatus }: CalibrationCardProps) => {
  const queryClient = useQueryClient();
  const drop = (ended: InputLeaseId) => void dropInput(queryClient, project, ended);

  /*
   * 押して初めて走るものは `useMutation`。
   *
   * 「走っている最中か」「結果」「失敗」を state で3つ持つと、
   * どれか1つを消し忘れる——成功したのに前の赤字が残る形が実際に出た。
   */
  const run = useMutation({
    scope: { id: "calibrate" },
    mutationFn: async () => {
      const input = await openedInput(queryClient, project);
      const { calibrateInput } = await execute(CalibrateInput, {
        lease: project,
        operationId: newOperationId(),
        input,
        durationMs: SECONDS * 1000,
      });
      const { outcome } = calibrateInput;
      if (outcome.__typename === "InputLeaseEnded") drop(input);
      if (outcome.__typename !== "InputCalibrated") throw new Error(outcome.message);
      return outcome;
    },
    onMutate: () => onStatus(`${SECONDS} 秒間、いちばん高い音で声を出してください`),
    onSuccess: (c) => onStatus(c.settled ? "大きさが合いました" : "このまま進みます"),
    // 校正の結果は台帳に残る。 失敗でも残っていることがある。
    // 読み直しは待たない。 待つと、測った値が出るのがそのぶん遅れる。
    onSettled: () => void queryClient.invalidateQueries({ queryKey: ledgerKey }),
  });

  // 前回と違うゲインで開いたか（`REQ-8MDQTW`）。勝手に戻さない。
  //
  // 失敗は出さない。 これは補助で、読めなければ「差は無い」として進める。
  const drift = useMutation({
    mutationFn: async () => {
      const { project: read } = await execute(GainDrift, { lease: project });
      if (read.__typename !== "Project") throw new Error(read.message);
      return read.recording.input?.gainDrift ?? null;
    },
  });

  const restore = useMutation({
    mutationFn: async () => {
      const input = await openedInput(queryClient, project);
      const { restoreSavedGain } = await execute(RestoreSavedGain, { input });
      const { outcome } = restoreSavedGain;
      if (outcome.__typename === "InputLeaseEnded") drop(input);
      if (outcome.__typename !== "SavedGainRestored") throw new Error(outcome.message);
    },
    onSuccess: () => {
      drift.reset();
      onStatus("前回の大きさへ戻しました");
    },
  });

  const result = run.data ?? null;
  const error = run.error ?? restore.error;

  return (
    <Card title="録るときの大きさ">
      <p className="text-sm text-slate-12">
        いちばん高い音の全力発声を {SECONDS} 秒録って、初期値を合わせます。
        合わせなくても録りはじめられます。
      </p>

      <div className="flex flex-wrap gap-2">
        <Button
          variant="secondary"
          size="sm"
          onClick={() => run.mutate()}
          disabled={!ready || run.isPending}
        >
          {run.isPending ? `録っています（${SECONDS} 秒）` : "合わせる"}
        </Button>
        <Button variant="ghost" size="sm" onClick={() => drift.mutate()} disabled={!ready}>
          前回との差を見る
        </Button>
      </div>

      {result !== null && (
        <>
          <dl className="grid grid-cols-[auto_1fr] gap-x-3 gap-y-2 font-mono text-xs text-slate-11 tabular-nums">
            <dt>いちばん大きいところ</dt>
            <dd className="m-0 text-slate-12">
              {result.peakDbfs == null ? "—" : `${result.peakDbfs.toFixed(1)} dBFS`}
            </dd>
            <dt>マイクの入力量</dt>
            <dd className="m-0 text-slate-12">
              {result.gain == null ? "—" : `${Math.round(result.gain * 100)}%`}
            </dd>
          </dl>

          {/*
            ハードウェア以外では自動調整しない（`REQ-XT9T78`）。
            ソフトウェアのボリュームを上げても A/D の手前は変わらない。
          */}
          {result.control !== "HARDWARE" && (
            <p className="rounded-lg bg-slate-3 px-3 py-2 text-sm text-slate-12">
              このマイクの入力量は KOERU からは動かせません。
              {result.control === "SOFTWARE" &&
                "音量つまみがソフトウェア側にあるので、上げても録れる音は変わりません。"}
              システム設定 → サウンド → 入力 で調整してください。
            </p>
          )}
        </>
      )}

      {drift.data != null && (
        <div className="flex flex-wrap items-center gap-2 rounded-lg bg-slate-3 px-3 py-2">
          <span className="text-sm text-slate-12">
            前回は{" "}
            <span className="font-mono tabular-nums">{Math.round(drift.data.savedGain * 100)}</span>
            %、いまは{" "}
            <span className="font-mono tabular-nums">
              {Math.round(drift.data.currentGain * 100)}
            </span>
            % です。
          </span>
          <Button size="sm" onClick={() => restore.mutate()} disabled={restore.isPending}>
            前回へ戻す
          </Button>
          <Button variant="ghost" size="sm" onClick={() => drift.reset()}>
            このまま
          </Button>
        </div>
      )}

      {error !== null && (
        <p role="alert" className="text-sm text-red-11">
          {errorMessage(error)}
        </p>
      )}
    </Card>
  );
};
