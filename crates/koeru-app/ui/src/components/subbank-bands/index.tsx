import { type ReactNode, type Ref, useCallback, useId, useRef, useState } from "react";

import { methodName } from "~/components/app-shell/subbank";
import { Button } from "~/components/button";
import { ConfirmDialog } from "~/components/confirm-dialog";
import { ArrowIcon, LaneKeyboard } from "~/components/lane-keyboard";
import { type ToneSpan, canShift, shiftView, snapSpan } from "~/components/lane-keyboard/geometry";
import { Segment } from "~/components/segment";
import type { RecordingMethod } from "~/gql/graphql";
import { isBlackKey, toneName } from "~/lib/tones";

/** 帯に並べる枠1つ。 */
export type BandSubbank = {
  id: string;
  /** 収録音階（MIDI）。 */
  tone: number;
  method: RecordingMethod;
  /** 確定したテイクがあるか。 あれば方式を変えられない（`REQ-8HS7D5`）。 */
  hasTakes: boolean;
  /** 消すと一緒に消えるテイクの数（`REQ-H6WX9Q`）。 確かめるときに見せ、そのまま Rust へ渡す。 */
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
 * 識別子は `koeru_model::preset::builtin` の `id`。 `Catalog.methodPresets` からは引かない
 * ——あちらは所要時間の差が小さいものを畳む（`REQ-2X53XQ`）ので、3つ揃って返るとは限らない。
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

/** 窓を、置き場に並ぶ白鍵の数まで右端から詰める。 左端は変えない。 */
const fitView = (view: ToneSpan, whites: number): ToneSpan => {
  const [from, to] = snapSpan(view);
  let last = from;
  for (let count = 1; count < whites && last < to;) {
    last += 1;
    if (!isBlackKey(last)) count += 1;
  }
  return [from, last];
};

/**
 * 鍵盤の置き場に、鍵を縮めずに並ぶ白鍵の数。 測るまでは `null`。
 *
 * 白鍵の幅は 1.5rem（`LaneKeyboard` の `min-w-6`、`REQ-JCWB6W`）、鍵の間は 1px。
 */
const useFittingWhites = () => {
  const [whites, setWhites] = useState<number | null>(null);
  const slotRef = useCallback((slot: HTMLDivElement | null) => {
    if (slot === null) return;
    const observer = new ResizeObserver(([entry]) => {
      if (entry === undefined) return;
      const rem = Number.parseFloat(getComputedStyle(document.documentElement).fontSize);
      setWhites(Math.max(1, Math.floor((entry.contentRect.width + 1) / (1.5 * rem + 1))));
    });
    observer.observe(slot);
    return () => observer.disconnect();
  }, []);
  return { whites, slotRef };
};

type SubbankBandsProps = {
  bands: readonly Band[];
  /** 選べる音階の範囲。 */
  range: ToneSpan;
  /**
   * 見えている窓。 全部の鍵盤で同じ窓にする（縦に同じ音階が並ぶ）。
   * 置き場が狭くて入り切らないときは、右端から詰めて描く。
   */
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
 * ずれて縦の対応が崩れる。 ボタンは帯をまたいで鍵盤の両脇に立てる（S06 のボード）。
 *
 * 要確認の数は載せない（P4e）。 原音設定の場（S08）が持つ。
 *
 * # 横の並び
 *
 * 折り返しは窓の幅ではなく、この置き場の幅で決める。 サイドバーを開いた分だけ
 * 置き場は窓より狭く、畳むと広がる。 鍵は縮められないので、狭くなる順に
 * 次を畳む。
 *
 * - `68.25rem` 未満: 名前の列と表の列を詰める
 * - `58rem` 未満: 表を鍵盤の下へ回し、列の見出しは表ごとに出す
 * - `46.25rem` 未満: 名前と方式を鍵盤の上へ回す
 * - それでも鍵が入らなければ、窓を右端から詰める
 *
 * 段の中身（`LaneRow`）と送りのボタンの層は別の要素で、同じ幅を足して位置を
 * そろえる。 片方の幅を変えるときは、もう片方も変える。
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

  const { whites, slotRef } = useFittingWhites();
  const shown = whites === null ? view : fitView(view, whites);
  /** 送る量は描いている窓で決め、返す窓は元の幅のままにする。 広げたら元へ戻る。 */
  const shift = (direction: -1 | 1) => {
    const [from] = shiftView(shown, range, direction);
    onViewChange([from, from + view[1] - view[0]]);
  };

  return (
    <section aria-labelledby={headingId} className="@container flex flex-col gap-3">
      <div className="flex items-end gap-4">
        <h2 id={headingId} className="text-xl font-black text-1">
          サブバンク{" "}
          <span className="font-mono text-md font-normal text-3 tabular-nums">{count}</span>
        </h2>
        {/*
         * 全部の表の列の見出し。 支援技術には表ごとの見出し（`thead`）が届くので、
         * こちらは読ませない。
         */}
        {count > 0 && (
          <div
            aria-hidden="true"
            data-columns
            className="ml-auto hidden w-54 pr-2 pl-1 text-xs font-semibold text-3 @min-[58rem]:flex @min-[68.25rem]:w-85 @min-[68.25rem]:pr-4 @min-[68.25rem]:pl-2"
          >
            <span className={`shrink-0 ${COLUMN.tone}`}>音階</span>
            <span className={`shrink-0 ${COLUMN.method}`}>方式</span>
            <span className="min-w-0 flex-1">カバレッジ</span>
            <span className={`shrink-0 text-right ${COLUMN.rows}`}>収録した行</span>
          </div>
        )}
      </div>

      {notice}

      {(bands.length > 0 || draft !== null) && (
        <div className="relative">
          {/* 送りは全部の鍵盤に1組。 段より先に置いて、Tab で1回ずつ通る。 */}
          <div className="pointer-events-none absolute inset-0 z-10 flex py-1.5">
            <div className="w-3 shrink-0 @min-[46.25rem]:w-48.5 @min-[68.25rem]:w-54" />
            <ShiftButton
              direction="left"
              disabled={!canShift(shown, range, -1)}
              onClick={() => shift(-1)}
            />
            <div className="flex-1" />
            <ShiftButton
              direction="right"
              disabled={!canShift(shown, range, 1)}
              onClick={() => shift(1)}
            />
            <div className="w-9 shrink-0 @min-[58rem]:w-61 @min-[68.25rem]:w-92" />
          </div>

          <ul className="flex flex-col gap-3">
            {bands.map((band) => (
              <li key={band.voiceColor ?? ""}>
                <BandCard
                  band={band}
                  range={range}
                  view={shown}
                  slotRef={slotRef}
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
                  view={shown}
                  slotRef={slotRef}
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
        </div>
      )}

      {draft === null && (
        <button
          type="button"
          onClick={() => setDraft({ name: "", method: DRAFT_METHOD })}
          className="flex h-11 items-center justify-center gap-2 rounded-xl border border-dashed border-line-strong text-md text-soft hover:bg-surface-1 hover:text-1"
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

/**
 * 鍵盤の脇に立てる、帯をまたぐ送りのボタン。 幅は 24px（`REQ-JCWB6W`）。
 * `Button` は高さを `size` が持つので、帯の高さに伸びるこれは使えない。
 */
const ShiftButton = ({
  direction,
  disabled,
  onClick,
}: {
  direction: "left" | "right";
  disabled: boolean;
  onClick: () => void;
}) => (
  <button
    type="button"
    aria-label={direction === "left" ? "鍵盤を左へ送る" : "鍵盤を右へ送る"}
    disabled={disabled}
    onClick={onClick}
    className="pointer-events-auto mx-0.5 flex w-6 shrink-0 items-center justify-center rounded-md bg-surface-3 text-soft hover:bg-surface-4 hover:text-1 disabled:pointer-events-none disabled:opacity-45"
  >
    <ArrowIcon direction={direction} />
  </button>
);

/**
 * 段1つの横の並び。 名前の列、左の送りの席、鍵盤、右の送りの席、「⋮」の席。
 * 足しかけのレーンも同じものを通す。 鍵盤の左右の位置が帯とそろう。
 */
const LaneRow = ({
  name,
  keyboard,
  menu,
  slotRef,
}: {
  name: ReactNode;
  keyboard: ReactNode;
  menu?: ReactNode;
  slotRef: Ref<HTMLDivElement>;
}) => (
  <div className="flex flex-wrap items-center gap-y-3 @min-[46.25rem]:flex-nowrap">
    <div className="shrink-0 basis-full pl-7 @min-[46.25rem]:basis-auto @min-[46.25rem]:pl-0">
      {/* 送りのボタンとの間は 2px。 前に出さないと、フォーカスの枠の端がボタンに隠れる。 */}
      <div className="flex w-45.5 flex-col gap-2 focus-within:relative focus-within:z-20 @min-[68.25rem]:w-50">
        {name}
      </div>
    </div>
    <div className="w-7 shrink-0" />
    <div ref={slotRef} className="min-w-0 flex-1">
      {keyboard}
    </div>
    <div className="w-7 shrink-0" />
    <div className="w-7 shrink-0 focus-within:relative focus-within:z-20">{menu}</div>
  </div>
);

/** 帯の面。 表は右に置き、狭ければ鍵盤の下へ回す。 */
const CARD =
  "flex flex-col gap-3 rounded-xl py-4 pr-2 pl-3 @min-[58rem]:flex-row @min-[58rem]:gap-0 @min-[58rem]:pr-0 @min-[68.25rem]:pl-4";

/** 表の列の幅。 カバレッジの列は残りを取る。 表の `col` と、見出しの行が同じ値を使う。 */
const COLUMN = {
  tone: "w-8 @min-[68.25rem]:w-10",
  method: "w-11 @min-[68.25rem]:w-18",
  rows: "w-17 @min-[68.25rem]:w-20",
};

/** 右の列。 下へ回したときは、鍵盤の左端にそろえる。 */
const SIDE =
  "ml-7 w-85 shrink-0 self-start @min-[46.25rem]:ml-52.5 @min-[58rem]:ml-0 @min-[58rem]:w-54 @min-[58rem]:pr-2 @min-[58rem]:pl-1 @min-[68.25rem]:w-85 @min-[68.25rem]:pr-4 @min-[68.25rem]:pl-2";

type BandCardProps = {
  band: Band;
  range: ToneSpan;
  view: ToneSpan;
  slotRef: Ref<HTMLDivElement>;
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
  slotRef,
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
    <div className={`bg-surface-1 ${CARD}`}>
      <div className="flex min-w-0 flex-1 flex-col gap-3">
        {lanes.map((lane, index) => (
          <LaneRow
            key={lane.method}
            slotRef={slotRef}
            name={
              <>
                {index === 0 && (
                  <VoiceColorName
                    value={band.voiceColor}
                    disabled={pending}
                    onCommit={(next) => onRenameVoiceColor(band.subbanks, next)}
                  />
                )}
                <Segment
                  aria-label={`${label} の方式`}
                  size="xs"
                  value={lane.method}
                  onValueChange={(method) => onChangeMethod(lane.subbanks, presetOf(method))}
                  options={LANE_METHODS.map((m) => ({
                    value: m.method,
                    label: methodName(m.method),
                    // 録ったあとは変えられない（`REQ-8HS7D5`）。 同じ帯のほかの段の方式にも寄せない。
                    disabled:
                      pending ||
                      lane.subbanks.some((s) => s.hasTakes) ||
                      (m.method !== lane.method && lanes.some((l) => l.method === m.method)),
                  }))}
                />
              </>
            }
            keyboard={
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
            }
            menu={
              <LaneMenu
                label={`${label} ${methodName(lane.method)}`}
                items={lane.subbanks.map((s) => ({
                  subbank: s,
                  name: subbankName(band.voiceColor, s),
                }))}
                disabled={pending}
                onRemove={onAskRemove}
              />
            }
          />
        ))}
      </div>

      <div className={SIDE}>
        <table className="w-full table-fixed">
          <caption className="sr-only">{label} の枠</caption>
          <colgroup>
            <col className={COLUMN.tone} />
            <col className={COLUMN.method} />
            <col />
            <col className={COLUMN.rows} />
          </colgroup>
          {/* 右に並ぶときは、見出しは「サブバンク」の行に1つだけ出す。 */}
          <thead className="text-xs text-3 @min-[58rem]:sr-only">
            <tr>
              <th scope="col" className="text-left font-semibold">
                音階
              </th>
              <th scope="col" className="text-left font-semibold">
                方式
              </th>
              <th scope="col" className="text-left font-semibold">
                カバレッジ
              </th>
              <th scope="col" className="text-right font-semibold">
                収録した行
              </th>
            </tr>
          </thead>
          <tbody className="text-xs @min-[68.25rem]:text-sm">
            {band.subbanks.map((s) => (
              <tr key={s.id} className="h-8">
                <th scope="row" className="text-left font-mono text-sm font-semibold text-1">
                  {toneName(s.tone)}
                </th>
                <td className="text-xs text-2">{methodName(s.method)}</td>
                <td className="pr-2">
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
                <td className="text-right font-mono text-soft tabular-nums">
                  {s.recordedRows}
                  <span className="text-3"> / {s.rows}</span>
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      </div>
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
        className="h-8 w-full rounded-md border border-line bg-bg px-2.5 text-md font-semibold text-1 select-text placeholder:font-normal placeholder:text-3 disabled:opacity-45"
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
        variant="quiet"
        size="icon-sm"
        aria-label={`${label} の操作`}
        aria-expanded={open}
        aria-controls={listId}
        disabled={disabled}
        onClick={() => setOpen((o) => !o)}
      >
        {/* `quiet` の字は `text-3`。 S06 の「⋮」は1段明るいので、印だけ上げる。 */}
        <span aria-hidden="true" className="text-2 in-[button:hover]:text-1">
          ⋮
        </span>
      </Button>
      {open && (
        <ul
          id={listId}
          className="absolute top-full right-0 z-40 mt-1 flex w-max flex-col rounded-lg border border-line bg-surface-2 p-1 shadow-lg"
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
                className="h-8 w-full rounded-md px-3 text-left text-sm text-rec hover:bg-surface-1"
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
  slotRef,
  pending,
  onAdd,
  onDiscard,
}: {
  draft: { name: string; method: RecordingMethod };
  onDraftChange: (draft: { name: string; method: RecordingMethod }) => void;
  range: ToneSpan;
  view: ToneSpan;
  slotRef: Ref<HTMLDivElement>;
  pending: boolean;
  onAdd: (tone: number) => void;
  onDiscard: () => void;
}) => {
  const id = useId();
  return (
    // 点線は `outline` で内側に引く。 `border` は中身を 1px ずらし、鍵盤が帯とそろわない。
    <div className={`outline -outline-offset-1 outline-slate-7 outline-dashed ${CARD}`}>
      <div className="w-full min-w-0 flex-1">
        <LaneRow
          slotRef={slotRef}
          name={
            <>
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
                className="h-8 w-full rounded-md border border-line bg-bg px-2.5 text-md font-semibold text-1 select-text placeholder:font-normal placeholder:text-3"
              />
              <Segment
                aria-label="新しいレーンの方式"
                size="xs"
                value={draft.method}
                onValueChange={(method) => onDraftChange({ ...draft, method })}
                options={LANE_METHODS.map((m) => ({
                  value: m.method,
                  label: methodName(m.method),
                }))}
              />
            </>
          }
          keyboard={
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
          }
        />
      </div>
      <div className={SIDE}>
        <p className="text-xs text-balance text-3">鍵を押すと、その音階の枠ができます。</p>
        <Button variant="quiet" size="sm" onClick={onDiscard}>
          やめる
        </Button>
      </div>
    </div>
  );
};
