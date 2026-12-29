import { type ReactNode, useId, useRef, useState } from "react";

import { methodName } from "~/components/app-shell/subbank";
import { Button } from "~/components/button";
import { ConfirmDialog } from "~/components/confirm-dialog";
import { ArrowIcon, LaneKeyboard } from "~/components/lane-keyboard";
import { type ToneSpan, canShift, shiftView } from "~/components/lane-keyboard/geometry";
import { Segment } from "~/components/segment";
import type { RecordingMethod } from "~/lib/ipc";
import { toneName } from "~/lib/tones";

/** 帯に並べる枠1つ。 */
export type BandSubbank = {
  id: string;
  /** 収録音階（MIDI）。 */
  tone: number;
  method: RecordingMethod;
  /** 確定したテイクがあるか。 あれば方式を変えられない（`TR-RCL-30`）。 */
  hasTakes: boolean;
  /** 消すと一緒に消えるテイクの数（`TR-RCL-29`）。 確かめるときに見せ、そのまま Rust へ渡す。 */
  takes: number;
  recordedRows: number;
  rows: number;
};

/** 声色1つぶん。 同じ綴りの声色を持つ枠の束。 並びは枠の並びの順。 */
export type Band = {
  /** `null` は声色なし。 */
  voiceColor: string | null;
  subbanks: BandSubbank[];
};

/**
 * 方式と、それを作るプリセットの識別子。 並びはボードの段（単独音・連続音・CVVC）。
 *
 * 識別子は `koeru_model::preset::builtin` の `id`。 `method_presets` からは引かない
 * ——あちらは所要時間の差が小さいものを畳む（`TR-RCL-11`）ので、3つ揃って返るとは限らない。
 */
const LANE_METHODS: readonly { method: RecordingMethod; preset: string }[] = [
  { method: "SINGLE", preset: "single" },
  { method: "SEQUENTIAL", preset: "sequential" },
  { method: "CVVC", preset: "cvvc" },
];

/** 新しく足すレーンの方式の既定。 ボードの「（声色）· CVVC · A3」。 */
const DRAFT_METHOD: RecordingMethod = "CVVC";

const presetOf = (method: RecordingMethod): string =>
  LANE_METHODS.find((m) => m.method === method)?.preset ?? "cvvc";

/** 枠の名乗り（「Normal A3 CVVC」）。 */
const subbankName = (voiceColor: string | null, s: Pick<BandSubbank, "tone" | "method">) =>
  [voiceColor, toneName(s.tone), methodName(s.method)]
    .filter((p) => p !== null && p !== "")
    .join(" ");

type SubbankBandsProps = {
  bands: readonly Band[];
  /** 選べる音階の範囲。 */
  range: ToneSpan;
  /** 見えている窓。 全部の鍵盤で同じ窓にする（縦に同じ音階が並ぶ）。 */
  view: ToneSpan;
  onViewChange: (view: ToneSpan) => void;
  /** 空いた鍵を押した。 その音階の枠を作る。 */
  onAdd: (input: { voiceColor: string | null; preset: string; tone: number }) => void;
  /** 確かめたうえで消す。 */
  onRemove: (subbank: BandSubbank) => void;
  /** 段の方式を変える。 段の枠をすべて付け替える。 */
  onChangeMethod: (subbanks: readonly BandSubbank[], preset: string) => void;
  /** 声色の名前を変える。 束の枠をすべて付け替える。 `null` は声色なし。 */
  onRenameVoiceColor: (subbanks: readonly BandSubbank[], voiceColor: string | null) => void;
  /** 保存を待っているあいだ。 押し直しを受けない。 */
  pending?: boolean;
  /** 失敗の知らせ。 帯の上に置く。 */
  notice?: ReactNode;
  /** story で、レーンを足している状態から描くため。 */
  defaultDraft?: boolean;
};

/**
 * 音源のページの「サブバンク」（S06）。 声色ごとに1つの帯、帯の中は方式ごとの段。
 *
 * 読むと書くを分けない（P4e）。 空いた鍵を押すとその音階の枠を足し、作った鍵を押すと
 * 消すかを確かめる。 「編集」も「完了」も置かない。
 *
 * 鍵盤は全部で1つの窓を使い、送りのボタンも1組にする。 段ごとに送れると、1本だけ
 * ずれて縦の対応が崩れる。
 *
 * 要確認の数は載せない（P4e）。 原音設定の場（S08）が持つ。
 */
export const SubbankBands = ({
  bands,
  range,
  view,
  onViewChange,
  onAdd,
  onRemove,
  onChangeMethod,
  onRenameVoiceColor,
  pending = false,
  notice,
  defaultDraft = false,
}: SubbankBandsProps) => {
  const headingId = useId();
  /** 確かめている枠。 */
  const [removing, setRemoving] = useState<{ subbank: BandSubbank; name: string } | null>(null);
  /** 足しかけのレーン。 鍵を押すまでは保存しない。 */
  const [draft, setDraft] = useState<{ name: string; method: RecordingMethod } | null>(
    defaultDraft ? { name: "", method: DRAFT_METHOD } : null,
  );

  const count = bands.reduce((n, b) => n + b.subbanks.length, 0);

  return (
    /*
     * 折り返しは窓の幅ではなく、この置き場の幅で決める。 サイドバーを開いた分だけ
     * 置き場は窓より狭く、畳むと広がる。
     */
    <section aria-labelledby={headingId} className="@container flex flex-col gap-3">
      <div className="flex items-center gap-4">
        <h2 id={headingId} className="text-xl font-semibold text-1">
          サブバンク{" "}
          <span className="font-mono text-sm font-normal text-2 tabular-nums">{count}</span>
        </h2>
        <div className="flex items-center gap-1">
          <Button
            size="icon-sm"
            variant="ghost"
            aria-label="鍵盤を左へ送る"
            disabled={!canShift(view, range, -1)}
            onClick={() => onViewChange(shiftView(view, range, -1))}
          >
            <ArrowIcon direction="left" />
          </Button>
          <span className="font-mono text-xs text-2 tabular-nums">
            {toneName(view[0])}–{toneName(view[1])}
          </span>
          <Button
            size="icon-sm"
            variant="ghost"
            aria-label="鍵盤を右へ送る"
            disabled={!canShift(view, range, 1)}
            onClick={() => onViewChange(shiftView(view, range, 1))}
          >
            <ArrowIcon direction="right" />
          </Button>
        </div>
      </div>

      {notice}

      <ul className="flex flex-col gap-3">
        {bands.map((band) => (
          <li key={band.voiceColor ?? ""}>
            <BandCard
              band={band}
              range={range}
              view={view}
              pending={pending}
              onAdd={onAdd}
              onAskRemove={(subbank) =>
                setRemoving({ subbank, name: subbankName(band.voiceColor, subbank) })
              }
              onChangeMethod={onChangeMethod}
              onRenameVoiceColor={onRenameVoiceColor}
            />
          </li>
        ))}
        {draft !== null && (
          <li>
            <DraftCard
              draft={draft}
              onDraftChange={setDraft}
              range={range}
              view={view}
              pending={pending}
              onAdd={(tone) => {
                const name = draft.name.trim();
                onAdd({
                  voiceColor: name === "" ? null : name,
                  preset: presetOf(draft.method),
                  tone,
                });
                setDraft(null);
              }}
              onDiscard={() => setDraft(null)}
            />
          </li>
        )}
      </ul>

      {draft === null && (
        <button
          type="button"
          onClick={() => setDraft({ name: "", method: DRAFT_METHOD })}
          className="flex h-11 items-center justify-center gap-2 rounded-xl border border-dashed border-line-strong text-sm text-2 hover:bg-surface-2 hover:text-1"
        >
          <span aria-hidden="true">＋</span>
          レーンを追加する
        </button>
      )}

      <ConfirmDialog
        open={removing !== null}
        title={removing === null ? "" : `${removing.name} を消しますか？`}
        confirmLabel="消す"
        onCancel={() => setRemoving(null)}
        onConfirm={() => {
          if (removing !== null) onRemove(removing.subbank);
          setRemoving(null);
        }}
      >
        {removing !== null &&
          (removing.subbank.takes > 0
            ? `録ったテイク ${removing.subbank.takes} 個も一緒に消えます。`
            : "まだ録っていない枠です。")}
      </ConfirmDialog>
    </section>
  );
};

type BandCardProps = {
  band: Band;
  range: ToneSpan;
  view: ToneSpan;
  pending: boolean;
  onAdd: SubbankBandsProps["onAdd"];
  onAskRemove: (subbank: BandSubbank) => void;
  onChangeMethod: SubbankBandsProps["onChangeMethod"];
  onRenameVoiceColor: SubbankBandsProps["onRenameVoiceColor"];
};

/** 声色1つの帯。 左に名前と段、右に枠ごとの進み。 */
const BandCard = ({
  band,
  range,
  view,
  pending,
  onAdd,
  onAskRemove,
  onChangeMethod,
  onRenameVoiceColor,
}: BandCardProps) => {
  // 方式ごとの段。 並びは枠が最初に現れた順。
  const lanes: { method: RecordingMethod; subbanks: BandSubbank[] }[] = [];
  for (const s of band.subbanks) {
    const lane = lanes.find((l) => l.method === s.method);
    if (lane) lane.subbanks.push(s);
    else lanes.push({ method: s.method, subbanks: [s] });
  }
  const label = band.voiceColor ?? "声色なし";

  return (
    /*
     * 狭いときは表を鍵盤の下へ回し、もっと狭ければ名前と方式を鍵盤の上へ回す。
     * 鍵は縮められない（`TR-PLT-31`）ので、横に並べたままだと鍵盤が表と「⋮」に重なる。
     * 境目は、名前の列・18 の白鍵・「⋮」（と表）が横に並ぶ幅。
     */
    <div className="flex gap-4 rounded-xl bg-surface-2 p-4 @max-[1101px]:flex-col">
      <div className="flex min-w-0 flex-1 flex-col gap-3">
        {lanes.map((lane, index) => (
          <div key={lane.method} className="flex items-center gap-4 @max-[800px]:flex-wrap">
            <div className="shrink-0 @max-[800px]:basis-full">
              <div className="flex w-50 flex-col gap-2">
                {index === 0 && (
                  <VoiceColorName
                    value={band.voiceColor}
                    disabled={pending}
                    onCommit={(next) => onRenameVoiceColor(band.subbanks, next)}
                  />
                )}
                <Segment
                  aria-label={`${label} の方式`}
                  size="sm"
                  value={lane.method}
                  onValueChange={(method) => onChangeMethod(lane.subbanks, presetOf(method))}
                  options={LANE_METHODS.map((m) => ({
                    value: m.method,
                    label: methodName(m.method),
                    // 録ったあとは変えられない（`TR-RCL-30`）。 同じ帯のほかの段の方式にも寄せない。
                    disabled:
                      pending ||
                      lane.subbanks.some((s) => s.hasTakes) ||
                      (m.method !== lane.method && lanes.some((l) => l.method === m.method)),
                  }))}
                />
              </div>
            </div>
            <div className="min-w-0 flex-1">
              <LaneKeyboard
                label={`${label} ${methodName(lane.method)}`}
                range={range}
                view={view}
                onViewChange={() => {}}
                navigation={false}
                selected={lane.subbanks.map((s) => s.tone)}
                created={lane.subbanks.map((s) => s.tone)}
                onToggle={(tone) => {
                  if (pending) return;
                  const made = lane.subbanks.find((s) => s.tone === tone);
                  if (made) onAskRemove(made);
                  else onAdd({ voiceColor: band.voiceColor, preset: presetOf(lane.method), tone });
                }}
              />
            </div>
            <LaneMenu
              label={`${label} ${methodName(lane.method)}`}
              items={lane.subbanks.map((s) => ({
                subbank: s,
                name: subbankName(band.voiceColor, s),
              }))}
              disabled={pending}
              onRemove={onAskRemove}
            />
          </div>
        ))}
      </div>

      <table className="w-85 shrink-0 self-start text-sm">
        <caption className="sr-only">{label} の枠</caption>
        <thead className="sr-only">
          <tr>
            <th scope="col">音階</th>
            <th scope="col">方式</th>
            <th scope="col">カバレッジ</th>
            <th scope="col">収録した行</th>
          </tr>
        </thead>
        <tbody>
          {band.subbanks.map((s) => (
            <tr key={s.id} className="h-8">
              <th scope="row" className="w-10 text-left font-mono font-semibold text-1">
                {toneName(s.tone)}
              </th>
              <td className="w-18 text-2">{methodName(s.method)}</td>
              <td className="pr-4">
                <meter
                  className="koeru-coverage block h-1 w-full"
                  min={0}
                  max={Math.max(s.rows, 1)}
                  value={s.recordedRows}
                  aria-label={`${subbankName(band.voiceColor, s)} のカバレッジ`}
                >
                  {s.recordedRows} / {s.rows}
                </meter>
              </td>
              <td className="w-20 text-right font-mono text-1 tabular-nums">
                {s.recordedRows}
                <span className="text-2"> / {s.rows}</span>
              </td>
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
};

/**
 * 声色の名前。 その場で直し、Return か欄から外れたら確定する。 空は声色なし。
 *
 * 送ったあとの欄は、保存されている名前を出す。 断られたときに、保存していない名前を残さない。
 * 通れば帯ごと描き直される（帯の鍵が声色の名前）。
 *
 * 変換確定の Enter で送らない。 IME の変換中も `keydown` は `Enter` で飛ぶ。
 */
const VoiceColorName = ({
  value,
  disabled,
  onCommit,
}: {
  value: string | null;
  disabled: boolean;
  onCommit: (next: string | null) => void;
}) => {
  const id = useId();
  /** 打っている名前。 打っていなければ `null`。 */
  const [draft, setDraft] = useState<string | null>(null);
  const commit = () => {
    if (draft === null) return;
    const next = draft.trim() === "" ? null : draft.trim();
    setDraft(null);
    if (next !== value) onCommit(next);
  };
  return (
    <>
      <label htmlFor={id} className="sr-only">
        声色の名前
      </label>
      <input
        id={id}
        value={draft ?? value ?? ""}
        disabled={disabled}
        placeholder="声色なし"
        autoComplete="off"
        onChange={(event) => setDraft(event.target.value)}
        onBlur={commit}
        onKeyDown={(event) => {
          if (event.key === "Enter" && !event.nativeEvent.isComposing) commit();
          if (event.key === "Escape") setDraft(null);
        }}
        className="h-8 w-full rounded-md border border-line bg-surface-1 px-2.5 text-sm font-semibold text-1 select-text placeholder:font-normal placeholder:text-2 disabled:opacity-45"
      />
    </>
  );
};

/**
 * 段の「⋮」。 開くと、その段の枠を消す口が並ぶ。
 *
 * メニュー（`role="menu"`）にしない。 中身は押せるボタンの並びで、矢印で動く約束は
 * 要らない。 開閉を `aria-expanded` で持つ開示の形にする。
 */
const LaneMenu = ({
  label,
  items,
  disabled,
  onRemove,
}: {
  label: string;
  items: { subbank: BandSubbank; name: string }[];
  disabled: boolean;
  onRemove: (subbank: BandSubbank) => void;
}) => {
  const listId = useId();
  const toggle = useRef<HTMLButtonElement>(null);
  const [open, setOpen] = useState(false);
  return (
    <div className="relative shrink-0">
      <Button
        ref={toggle}
        variant="ghost"
        size="icon-sm"
        aria-label={`${label} の操作`}
        aria-expanded={open}
        aria-controls={listId}
        disabled={disabled}
        onClick={() => setOpen((o) => !o)}
      >
        <span aria-hidden="true">⋮</span>
      </Button>
      {open && (
        <ul
          id={listId}
          className="absolute top-full right-0 z-40 mt-1 flex w-max flex-col rounded-lg border border-line bg-surface-3 p-1 shadow-lg"
        >
          {items.map(({ subbank, name }) => (
            <li key={subbank.id}>
              <button
                type="button"
                onKeyDown={(event) => {
                  // Esc で畳み、開いたボタンへ焦点を戻す。 戻さないと、消えた中身に焦点が残る。
                  if (event.key !== "Escape") return;
                  setOpen(false);
                  toggle.current?.focus();
                }}
                onClick={() => {
                  setOpen(false);
                  onRemove(subbank);
                }}
                className="h-8 w-full rounded-md px-3 text-left text-sm text-rec hover:bg-surface-2"
              >
                {name} を消す
              </button>
            </li>
          ))}
        </ul>
      )}
    </div>
  );
};

/** 足しかけのレーン。 名前（空でよい）と方式を選び、鍵を押すと最初の枠ができる。 */
const DraftCard = ({
  draft,
  onDraftChange,
  range,
  view,
  pending,
  onAdd,
  onDiscard,
}: {
  draft: { name: string; method: RecordingMethod };
  onDraftChange: (draft: { name: string; method: RecordingMethod }) => void;
  range: ToneSpan;
  view: ToneSpan;
  pending: boolean;
  onAdd: (tone: number) => void;
  onDiscard: () => void;
}) => {
  const id = useId();
  return (
    <div className="flex items-center gap-4 rounded-xl border border-dashed border-line-strong p-4 @max-[800px]:flex-wrap">
      <div className="shrink-0 @max-[800px]:basis-full">
        <div className="flex w-50 flex-col gap-2">
          <label htmlFor={id} className="sr-only">
            新しい声色の名前
          </label>
          <input
            id={id}
            value={draft.name}
            placeholder="声色の名前（空でもよい）"
            autoComplete="off"
            // 押して足したレーンなので、名前の欄へ焦点を置く。
            // oxlint-disable-next-line jsx-a11y/no-autofocus
            autoFocus
            onChange={(event) => onDraftChange({ ...draft, name: event.target.value })}
            className="h-8 w-full rounded-md border border-line bg-surface-1 px-2.5 text-sm font-semibold text-1 select-text placeholder:font-normal placeholder:text-2"
          />
          <Segment
            aria-label="新しいレーンの方式"
            size="sm"
            value={draft.method}
            onValueChange={(method) => onDraftChange({ ...draft, method })}
            options={LANE_METHODS.map((m) => ({ value: m.method, label: methodName(m.method) }))}
          />
        </div>
      </div>
      <div className="flex min-w-0 flex-1 flex-col gap-1">
        <LaneKeyboard
          label="新しいレーン"
          range={range}
          view={view}
          onViewChange={() => {}}
          navigation={false}
          selected={[]}
          onToggle={(tone) => {
            if (!pending) onAdd(tone);
          }}
        />
        <p className="text-xs text-2">鍵を押すと、その音階の枠ができます。</p>
      </div>
      <Button variant="quiet" size="sm" onClick={onDiscard}>
        やめる
      </Button>
    </div>
  );
};
