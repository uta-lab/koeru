import { Button } from "~/components/button";
import type { ReviewItemView } from "~/lib/ipc";
import { causeLabel } from "~/lib/labels";

type ReviewEntryProps = {
  /** 選んでいる音のエントリ。台帳に無ければ `null`。 */
  item: ReviewItemView | null;
  /**
   * いま見ている回が採用中か。
   *
   * 確認も録り直しも**採用している回に効く**（Rust 側の鍵はエイリアスだけ）。
   * 古い回を開いたまま押せると、見ている波形と動く対象が食い違う。
   */
  adopted: boolean;
  /** まとめて確認へ切り替えたあとは、1件ずつ確定できない（`OBL-ACQ1GX`）。 */
  individual: boolean;
  /** この音を確認して確定させる。 */
  onConfirm: () => void;
  /** oto を直すのではなく録り直す（`OBL-8XMT2S`, `REQ-1ZH3EF`）。 */
  onRerecord: () => void;
  busy: boolean;
};

/** 確認を待っている状態か。済んだものと未推定は、押す相手がいない。 */
const matches = (state: string) => state === "in_queue" || state === "blocked";

/**
 * 選んでいる音の確認（`REQ-2MGP75`, `REQ-1ZH3EF`）。
 *
 * 面を持たない（`DEC-M2SG2E`）。 原音設定に独立した画面を与えず、
 * テイクを開いたらそこにある形にしてある。
 *
 * **主因は用語なしで言う**（`REQ-2MGP75` (3)）。成分の名前（経路確信度・
 * 境界鋭さ）を出さない。数値と波形で見せるのは上級モードで、
 * それは `PROFILE-M6`（`Q-S4JC9D` 待ち）。
 *
 * 確信度を点数として出さない。 良し悪しを教えない（`REQ-0G4YNG`、
 * `DEC-9RGPBB`）ので、出すのは「なぜ見てほしいか」だけにする。
 *
 * 直せない違反は確定させない。 `blocked` は検証で直しきれなかった状態で
 * （`REQ-JM8TNV`）、確認しても書き出せるようにならない。録り直しへ寄せる。
 */
export const ReviewEntry = ({
  item,
  adopted,
  individual,
  onConfirm,
  onRerecord,
  busy,
}: ReviewEntryProps) => {
  if (item === null) {
    return <p className="text-sm text-slate-11">この音の切り出しはまだありません。</p>;
  }
  if (!matches(item.state)) {
    return <p className="text-sm text-slate-11">この音は確認が済んでいます。</p>;
  }
  if (!adopted) {
    return (
      <p className="text-sm text-slate-11">
        いま見ているのは使っていない回です。確認は、使っている回に切り替えてから。
      </p>
    );
  }

  const blocked = item.state === "blocked";
  const cause = causeLabel(item.cause);

  return (
    <>
      <p className="text-sm text-slate-12">
        {blocked
          ? "切り出しが直せませんでした。録り直すと直ります。"
          : (cause ?? "念のため見ておいてください。")}
      </p>

      <div className="flex flex-wrap gap-2">
        {/*
          1件ずつ確定できるのは個別確認のときだけ（`OBL-ACQ1GX`）。
          切り替えたあとに出すと、Rust 側が断る的が残る。
        */}
        {individual && !blocked && (
          <Button type="button" variant="primary" onClick={onConfirm} disabled={busy}>
            これでよい
          </Button>
        )}
        <Button type="button" onClick={onRerecord} disabled={busy}>
          録り直す
        </Button>
      </div>
    </>
  );
};
