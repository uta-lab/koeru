import { Link } from "@tanstack/react-router";
import { useId } from "react";

import type { SongStatus } from "~/components/status-mark";
import { cx } from "~/lib/tv";

/** 音源のページに並べる曲1つ。 */
export type VoiceSong = {
  id: string;
  title: string;
  /** 今のキーで鳴る両端（「A3–D4」）。 音符が無ければ `null`。 */
  range: string | null;
  status: SongStatus;
  /**
   * 歌えるようになるまでに録る行の数と、その行がいちばん多い枠の名乗り（「Normal A3」）。
   * `status` が `remaining` のときだけ。 枠が分からなければ名乗りは `null`。
   */
  remaining?: { rows: number; subbank: string | null };
};

type VoiceSongsProps = {
  songs: readonly VoiceSong[];
  /** 鳴らしている曲。 */
  playing: string | null;
  /** 押してから鳴りはじめるまでの曲。 */
  preparing: string | null;
  onPlay: (songId: string) => void;
  onStop: () => void;
};

const PlayIcon = ({ stop }: { stop: boolean }) => (
  <svg viewBox="0 0 12 12" className="size-3" fill="currentColor" aria-hidden="true">
    {stop ? <rect x="2.5" y="2.5" width="7" height="7" rx="1" /> : <path d="M3.5 2v8l6.5-4z" />}
  </svg>
);

/** 状態の一言。 欠けを不足として書かない（`docs/reports/ux/direction.md`）。 */
const statusText = (song: VoiceSong): string => {
  switch (song.status) {
    case "ready":
      return "歌える";
    case "fallback":
      return "代替ありで歌える";
    case "out_of_range":
      return "音域外";
    case "remaining": {
      const rows = `あと ${song.remaining?.rows ?? 0} 行`;
      const where = song.remaining?.subbank;
      return where === null || where === undefined ? rows : `${where} · ${rows}`;
    }
  }
};

/**
 * 音源のページの「歌える曲」（S06）。 曲ごとのカードに、聴くボタン・題・音域・状態。
 *
 * 聴けるのは歌える曲だけ。 歌えない曲は、どの枠のあと何行かを1行で言う（P4e）。
 * カードの題を押すと曲バンクのその曲へ行く。 聴くボタンは題の外に置く——リンクの中に
 * ボタンを入れると、押せるものが入れ子になる。
 *
 * 狭いときは折り返す。 横に流して隠さない。
 */
export const VoiceSongs = ({ songs, playing, preparing, onPlay, onStop }: VoiceSongsProps) => {
  const headingId = useId();
  const singable = songs.filter((s) => s.status === "ready" || s.status === "fallback").length;

  return (
    <section aria-labelledby={headingId} className="flex flex-col gap-3">
      <h2 id={headingId} className="text-xl font-black text-1">
        歌える曲{" "}
        <span className="font-mono text-md font-normal text-3 tabular-nums">
          {singable} / {songs.length}
        </span>
      </h2>
      {songs.length === 0 ? (
        <p className="text-sm text-2">曲バンクに曲がありません。</p>
      ) : (
        <ul className="grid grid-cols-4 gap-3 max-[1200px]:grid-cols-2 max-[640px]:grid-cols-1">
          {songs.map((song) => {
            const canPlay = song.status === "ready" || song.status === "fallback";
            const isPlaying = playing === song.id;
            return (
              <li
                key={song.id}
                className="flex min-w-0 items-center gap-3 rounded-xl bg-surface-1 px-4 py-3"
              >
                {canPlay ? (
                  <button
                    type="button"
                    disabled={preparing !== null && preparing !== song.id}
                    aria-busy={preparing === song.id || undefined}
                    onClick={() => (isPlaying ? onStop() : onPlay(song.id))}
                    className="flex size-9 shrink-0 items-center justify-center rounded-full bg-voice-fill text-voice-ink hover:bg-voice-fill-hover disabled:opacity-45"
                  >
                    <PlayIcon stop={isPlaying} />
                    <span className="sr-only">
                      {song.title} を{isPlaying ? "止める" : "聴く"}
                    </span>
                  </button>
                ) : (
                  // 聴けない曲は輪だけ。 押せるものに見せない。
                  <span
                    aria-hidden="true"
                    className={cx(
                      "size-9 shrink-0 rounded-full border-2 border-line-strong",
                      song.status === "out_of_range" && "border-dashed",
                    )}
                  />
                )}
                <Link
                  to="/songs"
                  search={(prev) => ({ ...prev, song: song.id })}
                  className="flex min-w-0 flex-col rounded-md hover:underline"
                >
                  <span
                    className={cx(
                      "truncate text-sm font-semibold",
                      song.status === "out_of_range" ? "text-3" : "text-1",
                    )}
                  >
                    {song.title}
                  </span>
                  <span className="flex min-w-0 flex-wrap gap-x-2 text-xs">
                    {song.range !== null && (
                      <span className="shrink-0 font-mono text-3 tabular-nums">{song.range}</span>
                    )}
                    {/*
                      切らずに折り返す。 末尾が「あと何行」で、切ると言うことが消える。
                      声が無い音源では `text-voice` が解決せず、字の色に落ちる。
                    */}
                    <span
                      className={
                        canPlay
                          ? "font-semibold text-voice"
                          : song.status === "out_of_range"
                            ? "text-3"
                            : "text-soft"
                      }
                    >
                      {statusText(song)}
                    </span>
                  </span>
                </Link>
              </li>
            );
          })}
        </ul>
      )}
    </section>
  );
};
