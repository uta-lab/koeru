import { type ReactNode, type Ref, useId, useState } from "react";

import { Avatar } from "~/components/avatar";
import { Button } from "~/components/button";
import { ImageColorPicker } from "~/components/image-color-picker";
import { PortraitSlot } from "~/components/portrait-slot";
import type { VoiceView } from "~/lib/ipc";
import type { ImageColor } from "~/lib/voice-color";

/** 身元の段に並べる3つの数。 */
export type VoiceCounts = {
  subbanks: number;
  /** 採用テイクのある行。 */
  recordedRows: number;
  rows: number;
  singableSongs: number;
  songs: number;
};

type VoiceIdentityProps = {
  name: string;
  /** 見出し。 画面が変わったときに焦点を移す先（`useScreenFocus`）。 */
  headingRef?: Ref<HTMLHeadingElement>;
  /** 立ち絵の URL。 */
  portrait: string | null;
  /** 声から作った色。 1つも録れていなければ `null`。 */
  color: VoiceView | null;
  imageColor: ImageColor | null;
  counts: VoiceCounts;
  /**
   * 次に録る枠の名乗り（「Whisper A3 CVVC」）。 `started` が偽なら1行も録っていない。
   * 録る枠が無ければ `null`。
   */
  next: { label: string; started: boolean } | null;
  onRename: (name: string) => void;
  onImageColor: (color: ImageColor | null) => void;
  onPortraitFile: (file: File) => void;
  onPortraitClear: () => void;
  onReveal: () => void;
  onContinue: () => void;
  /** 保存を待っているもの。 押し直しを受けない。 */
  pending?: { rename?: boolean; imageColor?: boolean; portrait?: boolean };
  /** 失敗の知らせ。 置く場所は名前の下。 */
  notice?: ReactNode;
  /** story で、名前を直している状態から描くため。 */
  defaultEditing?: boolean;
};

const FolderIcon = () => (
  <svg
    viewBox="0 0 16 16"
    className="size-4"
    fill="none"
    stroke="currentColor"
    strokeWidth="1.3"
    strokeLinejoin="round"
    aria-hidden="true"
  >
    <path d="M2 4.5A1.5 1.5 0 0 1 3.5 3h3l1.5 1.5h4.5A1.5 1.5 0 0 1 14 6v5.5a1.5 1.5 0 0 1-1.5 1.5h-9A1.5 1.5 0 0 1 2 11.5Z" />
  </svg>
);

/**
 * 音源のページの上半分（S06）。 立ち絵、顔と名前、11色、3つの数、右の2つのボタン。
 *
 * 名前はその場で直す。 押すと欄に変わり、Return で確定、Esc でやめる。 欄から外れても
 * 確定する——打った名前を、焦点が動いただけで黙って捨てない。 空にはできない
 * （`DEC-PKG-007`）ので、空のまま外れたら元に戻す。
 *
 * 見出しは名前そのもの。 欄に変わっているあいだも見出しは残し、読み上げにだけ出す。
 * 消すと、焦点を移す先（`useScreenFocus`）が無くなる。
 */
export const VoiceIdentity = ({
  name,
  headingRef,
  portrait,
  color,
  imageColor,
  counts,
  next,
  onRename,
  onImageColor,
  onPortraitFile,
  onPortraitClear,
  onReveal,
  onContinue,
  pending = {},
  notice,
  defaultEditing = false,
}: VoiceIdentityProps) => {
  const fieldId = useId();
  /** 打っている名前。 欄を出していなければ `null`。 */
  const [draft, setDraft] = useState<string | null>(defaultEditing ? name : null);

  const commit = () => {
    if (draft === null) return;
    const trimmed = draft.trim();
    setDraft(null);
    if (trimmed !== "" && trimmed !== name) onRename(trimmed);
  };

  return (
    <div className="flex gap-7">
      <PortraitSlot
        image={portrait}
        onFile={onPortraitFile}
        onClear={onPortraitClear}
        busy={pending.portrait ?? false}
      />

      <div className="flex min-w-0 flex-1 flex-col gap-4">
        <div className="flex items-center gap-4">
          <Avatar name={name} size={72} color={color} imageColor={imageColor} />
          <h1
            ref={headingRef}
            tabIndex={-1}
            className={draft === null ? "min-w-0 outline-none" : "sr-only outline-none"}
          >
            {draft === null ? (
              <button
                type="button"
                disabled={pending.rename}
                onClick={() => setDraft(name)}
                className="max-w-full truncate rounded-lg text-5xl font-black text-1 hover:bg-surface-2 disabled:opacity-45"
              >
                {name}
                <span className="sr-only">（名前を直す）</span>
              </button>
            ) : (
              name
            )}
          </h1>
          {draft !== null && (
            <div className="flex min-w-0 flex-1 flex-col gap-1">
              <label htmlFor={fieldId} className="sr-only">
                名前
              </label>
              <input
                id={fieldId}
                // 押して欄に変えたので、焦点をそこへ置く。 置かないと、打ち始める前にもう一度押すことになる。
                // oxlint-disable-next-line jsx-a11y/no-autofocus
                autoFocus
                value={draft}
                onChange={(event) => setDraft(event.target.value)}
                onBlur={commit}
                onKeyDown={(event) => {
                  // 変換確定の Enter で送らない。 IME の変換中も `keydown` は `Enter` で飛ぶ。
                  if (event.key === "Enter" && !event.nativeEvent.isComposing) commit();
                  if (event.key === "Escape") setDraft(null);
                }}
                autoComplete="off"
                className="w-full min-w-0 rounded-lg border border-line-strong bg-surface-1 px-2 text-5xl font-black text-1 select-text"
              />
              <p className="text-xs text-2">Return で確定、Esc でやめる。 空にはできません。</p>
            </div>
          )}
        </div>

        <ImageColorPicker
          value={imageColor}
          onValueChange={onImageColor}
          disabled={pending.imageColor ?? false}
        />

        {notice}

        <div className="mt-auto flex flex-wrap items-end justify-between gap-4">
          <dl className="flex gap-10">
            <Count label="サブバンク" value={counts.subbanks} />
            <Count label="収録した行" value={counts.recordedRows} total={counts.rows} />
            <Count label="歌える曲" value={counts.singableSongs} total={counts.songs} />
          </dl>

          <div className="flex flex-wrap items-center gap-3">
            <Button variant="secondary" size="sm" onClick={onReveal}>
              <span className="text-2">
                <FolderIcon />
              </span>
              Finder で表示
            </Button>
            {next !== null && (
              <Button variant="primary" size="sm" onClick={onContinue}>
                {next.started ? "収録を続ける" : "収録をはじめる"} · {next.label}
              </Button>
            )}
          </div>
        </div>
      </div>
    </div>
  );
};

/**
 * 数を1つ。 数が上、名前が下。 読む順は名前が先なので、DOM は `dt` を先に置き、
 * 見た目だけ入れ替える。
 *
 * 分母は薄い字にする。 目に入れたいのは分子で、分母は桁の目安。
 */
const Count = ({ label, value, total }: { label: string; value: number; total?: number }) => (
  <div className="flex flex-col-reverse gap-1">
    <dt className="text-xs text-3">{label}</dt>
    <dd className="m-0 font-mono text-2xl font-semibold text-1 tabular-nums">
      {value}
      {total !== undefined && <span className="text-base text-3"> / {total}</span>}
    </dd>
  </div>
);
