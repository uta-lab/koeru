import { type DragEvent, useRef, useState } from "react";

import { Button } from "~/components/button";
import { cx } from "~/lib/tv";

type PortraitSlotProps = {
  /** 置いてある立ち絵の URL。 無ければ `null`。 */
  image: string | null;
  /** 選ぶかドロップしたファイル。 大きさや形式を確かめるのは受け取った側。 */
  onFile: (file: File) => void;
  /** 外したとき。 */
  onClear: () => void;
  /** 保存を待っているあいだ。 */
  busy?: boolean;
};

const ImageIcon = () => (
  <svg
    viewBox="0 0 16 16"
    className="size-5"
    fill="none"
    stroke="currentColor"
    strokeWidth="1.3"
    strokeLinejoin="round"
    aria-hidden="true"
  >
    <rect x="2" y="2.5" width="12" height="11" rx="1.5" />
    <circle cx="6" cy="6.5" r="1.2" />
    <path d="M2.5 12 6.5 8.5l3 2.5 2-1.5 2 1.5" />
  </svg>
);

/**
 * 音源のページの立ち絵の枠（S06）。 押すとファイルを選び、ドロップでも置ける。
 *
 * 絵には手を入れない（`DEC-PLT-069`）。 枠に収まるように縮めるだけで、切り抜かない
 * （`object-contain`）。 縦長のまま置く。
 *
 * ファイルの入力は見せない。 枠そのものを押す的にして、入力は押したときに開く。
 * 入力を見せると、ファイル名の欄がボードに無い字として出る。
 */
export const PortraitSlot = ({ image, onFile, onClear, busy = false }: PortraitSlotProps) => {
  const input = useRef<HTMLInputElement>(null);
  /** ファイルを枠の上に持ってきているか。 枠の線で言う。 */
  const [over, setOver] = useState(false);

  const onDrop = (event: DragEvent) => {
    event.preventDefault();
    setOver(false);
    const file = event.dataTransfer.files[0];
    if (file !== undefined && !busy) onFile(file);
  };

  return (
    <div className="flex shrink-0 flex-col items-center gap-1">
      <button
        type="button"
        disabled={busy}
        onClick={() => input.current?.click()}
        onDragOver={(event) => {
          event.preventDefault();
          setOver(true);
        }}
        onDragLeave={() => setOver(false)}
        onDrop={onDrop}
        className={cx(
          "flex h-45 w-33 flex-col items-center justify-center gap-2 rounded-xl text-xs text-2 disabled:opacity-45",
          image === null
            ? "border border-dashed bg-surface-0 hover:bg-surface-2 hover:text-1"
            : "border border-transparent",
          over ? "border-slate-12" : image === null && "border-line-strong",
        )}
      >
        {image === null ? (
          <>
            <span className="text-3">
              <ImageIcon />
            </span>
            立ち絵を置く
          </>
        ) : (
          <>
            <img src={image} alt="" className="h-full w-full object-contain" />
            <span className="sr-only">立ち絵を置き換える</span>
          </>
        )}
      </button>
      {image !== null && (
        <Button variant="quiet" size="sm" disabled={busy} onClick={onClear}>
          立ち絵を外す
        </Button>
      )}
      <input
        ref={input}
        type="file"
        accept="image/png,image/jpeg"
        tabIndex={-1}
        aria-hidden="true"
        className="hidden"
        onChange={(event) => {
          const file = event.target.files?.[0];
          // 同じ絵を選び直せるようにする。 値を残すと、2回目の change が飛ばない。
          event.target.value = "";
          if (file !== undefined) onFile(file);
        }}
      />
    </div>
  );
};
