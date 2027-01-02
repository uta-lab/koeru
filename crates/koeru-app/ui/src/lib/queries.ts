import { queryOptions } from "@tanstack/react-query";

import { api } from "~/lib/ipc";

/*
 * Rust から読むもののクエリ定義。
 *
 * 鍵と取得口を1箇所に置く。 部品の側に散らすと、同じものを別の鍵で引いて
 * 二重に取りに行ったり、無効化したつもりの鍵が実は別物だったりする。
 *
 * ここに置くのは「読み」だけ。 `start_take` や `finish_take` のように
 * 押して初めて走るものは入れない——あれは問い合わせではなく指示で、
 * 取り直しも重複排除も意味を持たない。
 *
 * `revision` を鍵に混ぜない。 台帳が変わったら [`ledgerKey`] で
 * まとめて無効化する。鍵に混ぜると、変わるたびに別の鍵になって
 * キャッシュが積み上がる。
 *
 * # 台帳を読むものは、必ず音源の識別子を鍵に持つ
 *
 * Rust 側は「いま開いている音源」を1つだけ持っていて、`voice_state()` も
 * `song_status()` も引数を取らない。だから鍵に識別子を混ぜないと、
 * **どの音源の台帳を読んだのかがキャッシュから消える。**
 *
 * 取り直しは無効化でだけ起こる設定なので（`~/lib/query-client`）、
 * 別の音源を開いても鍵が同じなら前の音源の答えがそのまま出る。
 * **10 音しか録っていない音源を開いて「全部読み終えました」と出た。踏んだ。**
 */

/** 台帳から読むもの。テイクが確定したらまとめて無効になる。 */
const LEDGER = "ledger" as const;

/**
 * 開いている音源の環と色（`DEC-ZKQGJ0`、`DEC-V1HS9G`）。
 *
 * 台帳の鍵の下に置く。 テイクが確定すると環が伸び、色も動く——
 * 採用テイクの観測から作っているので、切り替えても変わる（`REQ-XZ0PTZ`）。
 */
export const voiceStateQuery = (id: string) =>
  queryOptions({ queryKey: [LEDGER, id, "voice"], queryFn: () => api.voiceState() });

export const songStatusQuery = (id: string) =>
  queryOptions({ queryKey: [LEDGER, id, "songs"], queryFn: () => api.songStatus() });

/**
 * 取り込んだ曲すべて（`REQ-HY9FJS`）。曲バンクを組み替える画面が読む。
 *
 * `songStatusQuery` とは別の鍵にする。 あちらはバンクの中だけで、
 * 外した曲が出てこない——同じ鍵に載せると、外した瞬間に戻す的も消える。
 */
export const allSongsQuery = (id: string) =>
  queryOptions({ queryKey: [LEDGER, id, "all-songs"], queryFn: () => api.allSongs() });

/**
 * その曲を歌うために、あと録る行（`REQ-WP18MC`）。
 *
 * 曲ごとに引く。 収録済み単位が増えるたびに変わるので、台帳の鍵の下に置く。
 */
export const songPlanQuery = (id: string, songId: string) =>
  queryOptions({
    queryKey: [LEDGER, id, "song-plan", songId],
    queryFn: () => api.songPlan(songId),
  });

/** 曲のノート列（`REQ-HY9FJS`）。範囲を選ぶ画面が読む。 */
export const songNotesQuery = (id: string, songId: string) =>
  queryOptions({
    queryKey: [LEDGER, id, "song-notes", songId],
    queryFn: () => api.songNotes(songId),
  });

/**
 * そのテイクの原音設定（`REQ-N1HMCP`）。
 *
 * テイクの識別子は台帳の中で一意なので、音源の識別子を混ぜない。
 * 混ぜても間違いではないが、同じものが音源の数だけ積み上がる。
 */
export const otosQuery = (id: string, takeId: number) =>
  queryOptions({
    queryKey: [LEDGER, id, "otos", takeId],
    queryFn: () => api.otosOfTake(takeId),
  });

/**
 * 確認の進み具合（`REQ-585TAP`）。
 *
 * 台帳の鍵の下に置く。 録るたびにキューが伸び、確認するたびに縮む。
 */
export const reviewSummaryQuery = (id: string) =>
  queryOptions({ queryKey: [LEDGER, id, "review"], queryFn: () => api.reviewSummary() });

/**
 * 採用テイクのエントリ全部（`REQ-2MGP75`）。確認待ちが先。
 *
 * 一覧の絞り込みもここを読む。 どの行が確認待ちかは、
 * エントリの状態からしか分からない（`DEC-M2SG2E`）。
 *
 * 確定したものも入っている。 固定は確認が済んだあとも残るので、
 * 確認待ちだけにすると「自動に戻す」が消える。
 */
export const reviewQueueQuery = (id: string) =>
  queryOptions({ queryKey: [LEDGER, id, "review-queue"], queryFn: () => api.reviewQueue() });

/**
 * モデルが変わって古くなった推定（`REQ-75FAYQ`）。
 *
 * 台帳の鍵の下に置く。 録り直すと指紋が今のモデルで書き直されるので、
 * テイクが確定するたびに変わる。
 */
export const staleTakesQuery = (id: string) =>
  queryOptions({ queryKey: [LEDGER, id, "stale"], queryFn: () => api.staleTakes() });

/**
 * 同梱しているモデルのライセンス表記（`REQ-PK0Y62`）。
 *
 * 台帳ではない。 実行ファイルに焼き込んだ台帳から作るので、起動中は変わらない。
 */
export const modelNoticeQuery = () =>
  queryOptions({
    queryKey: ["model-notice"],
    queryFn: () => api.modelNotice(),
    staleTime: Number.POSITIVE_INFINITY,
  });

/** 台帳から読むものを全部取り直させる。テイクを確定させたら呼ぶ。 */
export const ledgerKey = [LEDGER] as const;
