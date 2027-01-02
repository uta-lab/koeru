import type { RowStatus } from "~/components/status-mark";
import type { RowState } from "~/gql/graphql";
import type { SongView } from "~/lib/ipc";

import type { SidebarRow, SidebarSong, SidebarSongState } from ".";

/**
 * `SongView` から曲の状態を決める（`REQ-TX88WX`）。
 *
 * 「あと N 行」と「音域外」はどちらも `Unavailable` で届く。 見分けは `rescuing_tone`:
 * 足すと今のキーのまま届く音高があれば、欠けているのは行数ではなく音域。
 * 知らない語は `Unavailable` として扱う——歌えると言い切らない側へ倒す。
 */
export const songState = (
  view: Pick<SongView, "singability" | "rescuing_tone" | "missing_rows">,
): SidebarSongState => {
  if (view.singability === "Complete") return { status: "ready" };
  if (view.singability === "WithFallback") return { status: "fallback" };
  if (view.rescuing_tone !== null) return { status: "out_of_range" };
  return { status: "remaining", rows: view.missing_rows };
};

/** 音域は今のキーを当てた両端（`SongView.range`）。 音高を持たない曲は出さない。 */
export const songItem = (view: SongView): SidebarSong => ({
  id: view.id,
  title: view.title,
  range: view.range === null ? null : `${view.range.low.name}–${view.range.high.name}`,
  state: songState(view),
  progress: view.required === 0 ? 1 : view.covered / view.required,
});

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
