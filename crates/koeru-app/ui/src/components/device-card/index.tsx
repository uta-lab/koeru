import { useMutation, useQueryClient, useSuspenseQuery } from "@tanstack/react-query";

import { Breath } from "~/components/breath";
import { Card } from "~/components/card";
import { LiveWaveform } from "~/components/live-waveform";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "~/components/select";
import type { MicProcessing } from "~/gql/graphql";
import type { DeviceId, ProjectLease } from "~/lib/graphql/scalars";
import { inputDevicesQuery, openInput } from "~/lib/input-lease";
import { errorMessage } from "~/lib/ipc";
import { readSpace } from "~/lib/recording";

/** OS 側の音声処理の言い方。 SDL の値をそのまま見せない。 */
const PROCESSING_LABEL: Record<MicProcessing, string> = {
  STANDARD: "加工なし",
  VOICE_ISOLATION: "声を強調する処理",
  WIDE_SPECTRUM: "周囲音を広く拾う処理",
  UNKNOWN: "判定できません",
};

type DeviceCardProps = {
  /** 開いている音源の貸与。 */
  project: ProjectLease;
  /** 選ばれているマイク。未選択なら `undefined`。 */
  deviceId: DeviceId | undefined;
  onDeviceChange: (id: DeviceId) => void;
  /** ストリームが開いているか。選ばれているだけでは、まだ音は流れていない。 */
  armed: boolean;
  onStatus: (message: string) => void;
};

/**
 * 録るときの音（`REQ-4GQKKD`、`REQ-6TJV2S`、`REQ-GF2NTS`）。
 *
 * 設定の面に置く（`DEC-M2SG2E`）。 マイクは音源に固定され、ゲインも
 * 音源の期間中は固定される。設定である以上、置き場所は設定面。
 * 収録の面に残すのは「いま何で録っているか」の1行だけ。
 *
 * OS 側の加工は事実として出す（`REQ-6TJV2S`）。 判定ではなく、
 * 何が起きていて、どこを触ればよいかを書く。
 *
 * 残量が足りないときは「その残量で何件録れるか」を出す（`REQ-GF2NTS`）。
 * 「足りません」だけでは、何を削れば足りるのか分からない。
 */
export const DeviceCard = ({
  project,
  deviceId,
  armed,
  onDeviceChange,
  onStatus,
}: DeviceCardProps) => {
  const queryClient = useQueryClient();
  const { data: devices } = useSuspenseQuery(inputDevicesQuery());

  /**
   * マイクを開く。
   *
   * 開く → 確かめる（400ms 待つ）→ 残量を読む、の3手で
   * 1つの操作。 押してから半秒以上かかるので、その間は選び直させない——
   * 途中で別のマイクを開くと、どちらの結果が後に着くか決まらない。
   *
   * 結果は `arm.data` が持つ。 別に state を置くと、次のマイクを開いている
   * 最中に前のマイクの結果が出たままになる。
   */
  const arm = useMutation({
    mutationFn: async (id: DeviceId) => {
      const { input, processing } = await openInput(queryClient, project, id);
      const space = await readSpace(project);
      return { processing, alive: input !== null, space };
    },
    onMutate: () => onStatus("入力を確かめています"),
    // 届いているかを一度だけ言う。以後の値は波形とメーターが持つ（`REQ-H6C037`）。
    onSuccess: ({ alive }) => onStatus(alive ? "音が届いています" : "音が届いていません"),
  });

  const processing = arm.data?.processing ?? null;
  const space = arm.data?.space ?? null;

  return (
    <Card title="録るときの音">
      <div className="flex flex-col gap-2">
        {/*
          名前は見えている字が持つ。 `aria-label` を置くと可視テキストを
          上書きして、選んでいるマイクの名前が消える（`REQ-E65GR8`）。
        */}
        <span id="device-label" className="text-xs text-slate-11">
          マイク
        </span>
        {/* `exactOptionalPropertyTypes` なので、未選択は `value` を渡さない。 */}
        <Select
          {...(deviceId === undefined ? {} : { value: deviceId })}
          onValueChange={(id) => {
            onDeviceChange(id as DeviceId);
            arm.mutate(id as DeviceId);
          }}
          disabled={arm.isPending}
        >
          <SelectTrigger aria-labelledby="device-label">
            <SelectValue placeholder="マイクを選ぶ" />
          </SelectTrigger>
          <SelectContent>
            {devices.map((d) => (
              <SelectItem key={d.id} value={d.id}>
                {d.name}
              </SelectItem>
            ))}
          </SelectContent>
        </Select>
      </div>

      {arm.isPending && (
        <p className="flex items-center gap-2 text-xs text-slate-11">
          <Breath size="sm" />
          入力を確かめています
        </p>
      )}

      {/*
        開いていなければ波形を出さない。 選ばれているだけの状態がある——
        起動し直した直後は、選択は戻っていてもストリームは閉じている。
        出すと、届いていない音を「静か」として描くことになる。
      */}
      {armed && !arm.isPending && <LiveWaveform project={project} />}

      <p className="text-xs text-slate-11">録っているあいだ、この設定は変わりません。</p>

      {processing !== null && processing !== "STANDARD" && (
        <p className="rounded-lg bg-slate-3 px-3 py-2 text-sm text-slate-12">
          OS 側の音声処理が入っています（{PROCESSING_LABEL[processing]}）。
          システム設定のマイクモードを「標準」にすると、録った音がそのまま残ります。
        </p>
      )}

      {space !== null && !space.sufficient && (
        <p role="alert" className="rounded-lg bg-red-3 px-3 py-2 text-sm text-red-11">
          保存先の残りでは、あと {space.remainingRows} 行のうち {space.rowsThatFit}{" "}
          行までしか録れません。
        </p>
      )}

      {arm.error !== null && (
        <p role="alert" className="text-sm text-red-11">
          {errorMessage(arm.error)}
        </p>
      )}
    </Card>
  );
};
