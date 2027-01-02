import type { RowStatus } from "~/components/status-mark";
import { type FragmentType, getFragmentData, graphql } from "~/gql";
import type { RowState, Singability } from "~/gql/graphql";

import type { SidebarRow, SidebarSong, SidebarSongState } from ".";

/** 左の列の曲が読む欄。 使う側はこれを operation に並べる（`DEC-582HQC`）。 */
const SidebarSongFragment = graphql(`
  fragment RecordSidebar_Song on Song {
    id
    title
    singability
    range {
      low {
        name
      }
      high {
        name
      }
    }
    coverage {
      covered
      required
      missingRows
    }
    key {
      rescuingTone {
        name
      }
    }
  }
`);

/** 曲の状態を決めるのに要る欄。 */
type SongStateFields = {
  singability: Singability;
  coverage: { missingRows: number };
  key: { rescuingTone: { name: string } | null };
};

/**
 * `Song` の欄から曲の状態を決める（`REQ-TX88WX`）。
 *
 * 「あと N 行」と「音域外」はどちらも `UNAVAILABLE` で届く。 見分けは `rescuingTone`:
 * 足すと今のキーのまま届く音高があれば、欠けているのは行数ではなく音域。
 * 知らない語は `UNAVAILABLE` として扱う——歌えると言い切らない側へ倒す。
 */
export const songState = (song: SongStateFields): SidebarSongState => {
  if (song.singability === "COMPLETE") return { status: "ready" };
  if (song.singability === "WITH_FALLBACK") return { status: "fallback" };
  if (song.key.rescuingTone !== null) return { status: "out_of_range" };
  return { status: "remaining", rows: song.coverage.missingRows };
};

/** 音域は今のキーを当てた両端（`Song.range`）。 音高を持たない曲は出さない。 */
export const songItem = (ref: FragmentType<typeof SidebarSongFragment>): SidebarSong => {
  const song = getFragmentData(SidebarSongFragment, ref);
  const { covered, required } = song.coverage;
  return {
    id: song.id,
    title: song.title,
    range: song.range === null ? null : `${song.range.low.name}–${song.range.high.name}`,
    state: songState(song),
    progress: required === 0 ? 1 : covered / required,
  };
};

const ROW_STATUS: Record<RowState, RowStatus> = {
  UNRECORDED: "unrecorded",
  RECORDED: "recorded",
  NEEDS_RETAKE: "needs_retake",
  EXCLUDED: "excluded",
};

export const rowItem = (row: { id: string; prompt: string; state: RowState }): SidebarRow => ({
  id: row.id,
  text: row.prompt,
  status: ROW_STATUS[row.state],
});
