import { useMutation, useQueryClient, useSuspenseQueries } from "@tanstack/react-query";
import { useId, useState } from "react";

import { Button } from "~/components/button";
import { Card } from "~/components/card";
import { Field } from "~/components/field";
import { NoteField } from "~/components/note-field";
import { PackageImage } from "~/components/package-image";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "~/components/select";
import { graphql } from "~/gql";
import type { ExportProfile } from "~/gql/graphql";
import {
  type PackageSettings,
  packageReadinessQuery,
  packageSettingsQuery,
  useOpenedLease,
} from "~/lib/distribution";
import { execute, newOperationId } from "~/lib/graphql/client";
import type { OperationId, ProjectLease } from "~/lib/graphql/scalars";
import { errorMessage } from "~/lib/ipc";
import { profileHint, profileLabel } from "~/lib/labels";
import { ledgerKey } from "~/lib/queries";

const SaveSettings = graphql(`
  mutation SavePackageSettings(
    $lease: ProjectLease!
    $operationId: OperationId!
    $settings: DistributionSettingsInput!
  ) {
    saveDistributionSettings(
      input: { lease: $lease, operationId: $operationId, settings: $settings }
    ) {
      outcome {
        __typename
        ... on Problem {
          message
        }
        ... on InvalidRequest {
          violations {
            code
          }
        }
      }
    }
  }
`);

/** 断られた理由の言い方。 名前の使えない理由はいくつもあり、言い方は1つ。 */
const REJECTIONS: Record<string, string> = {
  "package.archive_name_taken": "その配布名は別の配布物が使っている",
  "package.version_taken": "その版は、この配布物でもう書き出している",
};

const saveSettings = async (
  lease: ProjectLease,
  operationId: OperationId,
  settings: PackageSettings,
) => {
  const { outcome } = (await execute(SaveSettings, { lease, operationId, settings }))
    .saveDistributionSettings;
  if (outcome.__typename === "DistributionSettingsSaved") return;
  if (outcome.__typename !== "InvalidRequest") throw new Error(outcome.message);
  throw new Error(REJECTIONS[outcome.violations[0]?.code ?? ""] ?? "その配布名は使えない");
};

/**
 * 配り物にのせること（`PROFILE-M4`）。
 *
 * 必須なのは配布名だけ。 ほかは書かなくても配れる（`DEC-SQGG0K`）。
 * 書いた節だけが説明書に出るので、空欄のまま進んでよい。
 *
 * 配布名は音源の名前と別（`DEC-S4WCKF`）。 音源の名前は日本語も絵文字も
 * 通るが、フォルダの名前にはできない。既定値は名前から作ってあるので、
 * 読める名前にしたい人だけが直す。
 *
 * 打つたびには保存しない。 押したときにまとめて送る——1文字ごとに
 * 台帳を書くと、そのたびに検証が走り直す（WAV を全部開く）。
 */
export const PackageForm = () => {
  const ids = useIds();
  const lease = useOpenedLease();
  const queryClient = useQueryClient();
  /*
   * まとめて並行に取る。
   *
   * `useSuspenseQuery` を並べない。 同じ部品に並べると**直列**になる
   * （`EVID-M9YWQK` で実測）。書き出せるかの判定は WAV を全部開くので、
   * 直列にすると設定の欄が出るまで待たされる。
   */
  const [{ data: saved }, { data: readiness }] = useSuspenseQueries({
    queries: [packageSettingsQuery(lease), packageReadinessQuery(lease)],
  });
  const [draft, setDraft] = useState<PackageSettings>(saved);

  const save = useMutation({
    // 立ち絵の透け方はこの面に欄が無い。 入れ替え前の値で上書きしないよう、保存済みから取る。
    mutationFn: ({ operationId, next }: { operationId: OperationId; next: PackageSettings }) =>
      saveSettings(lease, operationId, {
        ...trimmed(next),
        portraitOpacity: saved.portraitOpacity,
      }),
    onSettled: () => void queryClient.invalidateQueries({ queryKey: ledgerKey }),
  });

  const set = <K extends keyof PackageSettings>(key: K, value: PackageSettings[K]) =>
    setDraft((d) => ({ ...d, [key]: value }));
  /** 打った空文字は「未記入」に戻す（`DEC-SQGG0K`）。 */
  const text = (key: TextKey) => ({
    value: draft[key] ?? "",
    onChange: (e: { target: { value: string } }) =>
      set(key, e.target.value === "" ? null : e.target.value),
  });

  /*
   * 絵の有無は比べない。
   *
   * 絵は別の口で入れ替える（[`PackageImage`]）ので、入れ替えた時点で
   * `saved` だけが動く。比べると、**何も打っていないのに保存が押せるようになる。**
   */
  const changed = JSON.stringify(editable(draft)) !== JSON.stringify(editable(saved));

  return (
    <>
      <Card title="配るときの形">
        <Field
          id={ids.name}
          label="フォルダの名前"
          hint="英数字とハイフンだけ。受け取った人のパソコンに、この名前で入ります。"
          value={draft.distributionName}
          onChange={(e) => set("distributionName", e.target.value)}
        />

        <div className="flex flex-col gap-2">
          <span className="text-xs text-slate-11" id={ids.profileLabel}>
            開ける相手
          </span>
          <Select
            value={draft.profile}
            onValueChange={(next) => set("profile", next as ExportProfile)}
          >
            <SelectTrigger aria-labelledby={ids.profileLabel}>
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              {readiness.availableProfiles.map((p) => (
                <SelectItem key={p} value={p}>
                  {profileLabel(p)}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
          <p className="text-xs text-slate-11">{profileHint(draft.profile)}</p>
        </div>

        <PackageImage
          slot="ICON"
          label="一覧に出る絵"
          hint="正方形に切って、100×100 にして入れます。PNG か JPEG。"
        />
        <PackageImage slot="PORTRAIT" label="立ち絵" hint="OpenUtau でだけ出ます。PNG か JPEG。" />
      </Card>

      <Card title="説明書に載せること">
        <p className="text-sm text-slate-12">
          書かなくても配れます。書いた分だけ、説明書に載ります。
        </p>

        <Field id={ids.author} label="作った人の名前" {...text("author")} />
        <Field id={ids.voice} label="声の人の名前" {...text("voice")} />
        <Field
          id={ids.version}
          label="この回の呼び名"
          hint="配り物の名前と、作ったものの一覧に出ます。空でも作れます。"
          {...text("version")}
        />
        <Field id={ids.web} label="置いてある場所" {...text("web")} />
        <Field id={ids.contact} label="連絡先" {...text("contact")} />
        <Field
          id={ids.toneRange}
          label="すすめたい高さ"
          hint="C3 から C5 くらい、のように。"
          {...text("toneRangeNote")}
        />

        <NoteField
          id={ids.terms}
          label="使ってよい範囲"
          hint="決まった形はありません。書いたものがそのまま載ります。"
          lines={10}
          {...text("terms")}
        />
        <NoteField id={ids.credit} label="名前の書き方の例" {...text("creditExample")} />
        <NoteField id={ids.character} label="この子のこと" lines={6} {...text("characterNote")} />
        <NoteField id={ids.disclaimer} label="ことわり書き" {...text("disclaimer")} />
      </Card>

      <div className="flex flex-col gap-2">
        <Button
          variant="primary"
          onClick={() => save.mutate({ operationId: newOperationId(), next: draft })}
          disabled={!changed || save.isPending}
        >
          {save.isPending ? "書いています" : "書いたことを覚えさせる"}
        </Button>
        {save.error !== null && (
          <p role="alert" className="text-sm text-red-11">
            {errorMessage(save.error)}
          </p>
        )}
      </div>
    </>
  );
};

/** 空白だけの欄は「未記入」に揃える（`DEC-SQGG0K`）。 */
const trimmed = (v: PackageSettings): PackageSettings => {
  const clean = (s: string | null | undefined) => {
    const t = (s ?? "").trim();
    return t === "" ? null : t;
  };
  return {
    ...v,
    distributionName: v.distributionName.trim(),
    author: clean(v.author),
    voice: clean(v.voice),
    sample: clean(v.sample),
    web: clean(v.web),
    version: clean(v.version),
    toneRangeNote: clean(v.toneRangeNote),
    terms: clean(v.terms),
    creditExample: clean(v.creditExample),
    contact: clean(v.contact),
    disclaimer: clean(v.disclaimer),
    characterNote: clean(v.characterNote),
  };
};

/**
 * この面が書き換える値だけを取り出す。
 *
 * 絵から決まる値は入らない。 入れ替えるのは別の口（[`PackageImage`]）で、
 * **この面は入れ替え前の値を持ったままになる。** 比べると、何も打っていないのに
 * 保存が押せるようになる。
 */
const editable = (v: PackageSettings) => {
  const { portraitOpacity: _opacity, ...rest } = trimmed(v);
  return rest;
};

/** 文字を打つ欄の鍵。画像と真偽値はここに含めない。 */
type TextKey =
  | "author"
  | "voice"
  | "sample"
  | "web"
  | "version"
  | "toneRangeNote"
  | "terms"
  | "creditExample"
  | "contact"
  | "disclaimer"
  | "characterNote";

/** 名札と欄を結ぶ識別子。`useId` を欄の数だけ呼ぶ。 */
const useIds = () => ({
  name: useId(),
  profileLabel: useId(),
  author: useId(),
  voice: useId(),
  version: useId(),
  web: useId(),
  contact: useId(),
  toneRange: useId(),
  terms: useId(),
  credit: useId(),
  character: useId(),
  disclaimer: useId(),
});
