import { type ReactNode, useEffect, useId, useRef } from "react";

import { Button } from "~/components/button";

type ConfirmDialogProps = {
  open: boolean;
  /** 問い。 見出しになり、ダイアログの名前にもなる。 */
  title: string;
  /** 何が起きるか。 消えるものと、その数を書く。 */
  children: ReactNode;
  /** 確かめたあとに走る操作の名前（「消す」）。 */
  confirmLabel: string;
  onConfirm: () => void;
  /** やめたとき。 Esc と「やめる」の両方がここへ来る。 */
  onCancel: () => void;
};

/**
 * 取り消せない操作の前に1回だけ確かめる。 枠を消すとテイクも消える（`REQ-H6WX9Q`）ような所で使う。
 *
 * ブラウザの `<dialog>` をモーダルで開く。 焦点はダイアログの中に閉じ込められ、Esc で
 * 閉じる——キーボードだけで確かめてやめられる。 自前で焦点を回すと、閉じ込めの抜けを
 * 自分で塞ぐことになる。
 *
 * 焦点は「やめる」に置く。 Enter を押し続けた手が、そのまま消すほうへ進まないように。
 *
 * 開くかどうかは置く側が持つ。 `showModal` を呼ぶのは外の仕組み（DOM のダイアログ）との
 * 同期なので effect で行う。
 */
export const ConfirmDialog = ({
  open,
  title,
  children,
  confirmLabel,
  onConfirm,
  onCancel,
}: ConfirmDialogProps) => {
  const ref = useRef<HTMLDialogElement>(null);
  const titleId = useId();

  useEffect(() => {
    const dialog = ref.current;
    if (dialog === null) return;
    if (open && !dialog.open) dialog.showModal();
    if (!open && dialog.open) dialog.close();
  }, [open]);

  return (
    <dialog
      ref={ref}
      aria-labelledby={titleId}
      onCancel={(event) => {
        // 閉じるのは置く側の値で。 ブラウザに閉じさせると、`open` と食い違う。
        event.preventDefault();
        onCancel();
      }}
      className="m-auto w-100 max-w-full rounded-2xl border border-line bg-surface-1 p-6 text-1 backdrop:bg-slate-12/40"
    >
      <h2 id={titleId} className="text-xl font-semibold">
        {title}
      </h2>
      <div className="mt-3 text-sm text-2">{children}</div>
      <div className="mt-6 flex justify-end gap-3">
        {/* oxlint-disable-next-line jsx-a11y/no-autofocus -- 開いたときに焦点を置く先。 理由は上。 */}
        <Button variant="secondary" size="sm" autoFocus onClick={onCancel}>
          やめる
        </Button>
        <Button variant="danger" size="sm" onClick={onConfirm}>
          {confirmLabel}
        </Button>
      </div>
    </dialog>
  );
};
