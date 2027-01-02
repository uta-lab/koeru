import { useMutation, useQueryClient, useSuspenseQuery } from "@tanstack/react-query";
import { useEffect, useId, useRef, useState } from "react";

import { Button } from "~/components/button";
import { Card } from "~/components/card";
import { Field } from "~/components/field";
import { graphql } from "~/gql";
import { execute, graphqlQuery, newOperationId } from "~/lib/graphql/client";
import type { OperationId, ProjectLease, SongId } from "~/lib/graphql/scalars";
import { errorMessage } from "~/lib/ipc";
import { ledgerKey } from "~/lib/queries";

/** 取り込んだ曲すべて。 バンクから外した曲も並ぶ。 */
const SongBankSongsDocument = graphql(`
  query SongBankSongs($lease: ProjectLease!) {
    project(lease: $lease) {
      __typename
      ... on Project {
        repertoire {
          songs {
            id
            title
            inBank
            license
            noteCount
          }
        }
      }
      ... on Problem {
        message
      }
    }
  }
`);

const SongFileDraftsDocument = graphql(`
  query SongFileDrafts($input: SongFileDraftsInput!) {
    songFileDrafts(input: $input) {
      __typename
      ... on SongFileDrafts {
        drafts {
          titleHint
          noteCount
          lowest {
            name
          }
          highest {
            name
          }
        }
      }
      ... on Problem {
        message
      }
    }
  }
`);

const ImportSongsDocument = graphql(`
  mutation ImportSongs(
    $lease: ProjectLease!
    $operationId: OperationId!
    $file: FileInput!
    $titles: [String!]!
  ) {
    importSongs(input: { lease: $lease, operationId: $operationId, file: $file, titles: $titles }) {
      outcome {
        __typename
        ... on SongsImported {
          songs {
            id
          }
        }
        ... on Problem {
          message
        }
      }
    }
  }
`);

const RenameSongDocument = graphql(`
  mutation RenameSong(
    $lease: ProjectLease!
    $operationId: OperationId!
    $song: SongId!
    $title: String!
  ) {
    renameSong(input: { lease: $lease, operationId: $operationId, song: $song, title: $title }) {
      outcome {
        __typename
        ... on Problem {
          message
        }
      }
    }
  }
`);

const AddSongToBankDocument = graphql(`
  mutation AddSongToBank($lease: ProjectLease!, $operationId: OperationId!, $song: SongId!) {
    addSongToBank(input: { lease: $lease, operationId: $operationId, song: $song }) {
      outcome {
        __typename
        ... on Problem {
          message
        }
      }
    }
  }
`);

const RemoveSongFromBankDocument = graphql(`
  mutation RemoveSongFromBank($lease: ProjectLease!, $operationId: OperationId!, $song: SongId!) {
    removeSongFromBank(input: { lease: $lease, operationId: $operationId, song: $song }) {
      outcome {
        __typename
        ... on Problem {
          message
        }
      }
    }
  }
`);

/**
 * 受け付ける大きさの上限（バイト）。
 *
 * UST も USTX も歌詞と音高の平文で、長い曲でも数百 KB に収まる。
 * これを超えるものは、まず曲ではない。
 */
const MAX_BYTES = 4 * 1024 * 1024;

/** 選んだ曲ファイル。 中身は base64（契約の `FileInput`）。 */
type SongFile = { name: string; content: string };

const toBase64 = (bytes: Uint8Array) =>
  btoa(Array.from(bytes, (byte) => String.fromCharCode(byte)).join(""));

type SongBankProps = {
  /** いま開いている音源の貸与。 曲を読み、書く。 */
  lease: ProjectLease;
  /**
   * 取り込んだ曲を選ぶ。 渡さなければ何もしない。
   *
   * 取り込んだ直後に、その曲の「どこを歌うか」へ入れるため。
   * 一覧の下まで探しに行かせない。
   */
  onImported?: (songId: string) => void;
};

/**
 * 自分の曲バンク（`REQ-HY9FJS`）。
 *
 * > 主経路は本人が持ち込む UST / USTX
 *
 * 曲バンクを同梱しない。 何を目標にするかは本人が決めるので、
 * 取り込む口をここに置く。取り込んだ曲データは配布パッケージに含めない。
 *
 * **USTX は1トラックが1曲として入る。** ハモリを主旋律と同じノート列へ
 * 混ぜると、同じ拍に複数の歌詞が並び、範囲を選ぶ画面で「サビだけ」を指せない。
 *
 * **題を決めてから入れる**（`REQ-HY9FJS`）。 ファイルを選ぶと中身だけ読み、
 * トラックごとに題の欄を出す。ファイル名から採った候補は入れてあるが、
 * 空のこともある——`New Project.ustx` のまま一覧に並ぶのを避ける。
 * あとからも変えられる。
 *
 * 外した曲も並べる。 一覧から消すと、戻す的がどこにも無くなる。
 */
export const SongBank = ({ lease, onImported }: SongBankProps) => {
  const inputId = useId();
  // 欄ごとに名札を結ぶ。 `Field` は `id` が無いと `htmlFor` が宙に浮く。
  const draftId = useId();
  const queryClient = useQueryClient();
  const { data } = useSuspenseQuery(graphqlQuery(SongBankSongsDocument, { lease }));
  if (data.project.__typename !== "Project") throw new Error(data.project.message);
  const { songs } = data.project.repertoire;
  const [editing, setEditing] = useState<string | null>(null);

  const invalidate = () => void queryClient.invalidateQueries({ queryKey: ledgerKey });

  /** 読み終えたが、まだ台帳に入れていないファイル。 */
  const [draft, setDraft] = useState<{
    file: SongFile;
    songs: {
      titleHint: string;
      noteCount: number;
      lowest: { name: string } | null;
      highest: { name: string } | null;
    }[];
    titles: string[];
  } | null>(null);

  const read = useMutation({
    mutationFn: async (picked: File) => {
      if (picked.size > MAX_BYTES) {
        throw new Error("ファイルが大きすぎます。4 MB までにしてください。");
      }
      const file = {
        name: picked.name,
        content: toBase64(new Uint8Array(await picked.arrayBuffer())),
      };
      const { songFileDrafts } = await execute(SongFileDraftsDocument, { input: { file } });
      if (songFileDrafts.__typename !== "SongFileDrafts") throw new Error(songFileDrafts.message);
      return { file, songs: songFileDrafts.drafts };
    },
    onSuccess: (got) => setDraft({ ...got, titles: got.songs.map((x) => x.titleHint) }),
  });

  const bring = useMutation({
    mutationFn: async (variables: {
      operationId: OperationId;
      file: SongFile;
      titles: string[];
    }) => {
      const { importSongs } = await execute(ImportSongsDocument, { lease, ...variables });
      const { outcome } = importSongs;
      if (outcome.__typename !== "SongsImported") throw new Error(outcome.message);
      return outcome.songs;
    },
    onSuccess: (imported) => {
      setDraft(null);
      // USTX は1トラックが1曲。 先頭（＝先に書かれていたトラック）を選ぶ。
      const first = imported[0];
      if (first !== undefined) onImported?.(first.id);
    },
    onSettled: invalidate,
  });

  const rename = useMutation({
    mutationFn: async (variables: { operationId: OperationId; song: SongId; title: string }) => {
      const { renameSong } = await execute(RenameSongDocument, { lease, ...variables });
      const { outcome } = renameSong;
      if (outcome.__typename !== "SongRenamed") throw new Error(outcome.message);
    },
    onSuccess: () => setEditing(null),
    onSettled: invalidate,
  });

  const shelve = useMutation({
    mutationFn: async ({
      inBank,
      ...variables
    }: {
      operationId: OperationId;
      song: SongId;
      inBank: boolean;
    }) => {
      const { outcome } = inBank
        ? (await execute(AddSongToBankDocument, { lease, ...variables })).addSongToBank
        : (await execute(RemoveSongFromBankDocument, { lease, ...variables })).removeSongFromBank;
      if (outcome.__typename !== "SongBankChanged") throw new Error(outcome.message);
    },
    onSettled: invalidate,
  });

  const failure = read.error ?? bring.error ?? rename.error ?? shelve.error;

  return (
    <Card title="曲を持ち込む">
      <label className="text-xs text-slate-11" htmlFor={inputId}>
        UST / USTX のファイル
      </label>
      <input
        id={inputId}
        type="file"
        accept=".ust,.ustx"
        disabled={read.isPending || bring.isPending}
        onChange={(e) => {
          const file = e.target.files?.[0];
          // 同じファイルを選び直せるようにする。値を残すと、2回目の change が飛ばない。
          e.target.value = "";
          if (file !== undefined) read.mutate(file);
        }}
        className="min-w-0 select-text text-sm text-slate-12 file:mr-3 file:h-9 file:rounded-lg file:border file:border-slate-7 file:bg-slate-3 file:px-3 file:text-sm file:text-slate-12"
      />
      <p className="text-xs text-slate-11">
        歌詞が仮名で書かれたものを読めます。取り込んだ曲は配り物に入りません。
      </p>

      {/*
        題を決めてから入れる（`REQ-HY9FJS`）。

        **選んだ瞬間に台帳へ入れない。** ファイル名がそのまま題になると、
        `New Project` のような行が並ぶ。読むところまでで止めて、題を聞く。
      */}
      {draft !== null && (
        <div className="flex flex-col gap-3 rounded-lg border border-slate-7 bg-slate-2 p-3">
          <p className="text-sm text-slate-12">
            <span className="font-mono tabular-nums">{draft.songs.length}</span>{" "}
            曲ぶんありました。題を決めると入ります。
          </p>
          <ul className="flex flex-col gap-3">
            {draft.songs.map((d, i) => (
              // 同じ題の候補が2つ並ぶことがある。位置でしか区別できない。
              <li key={`${d.titleHint}-${i}`} className="flex flex-col gap-1">
                <Field
                  id={`${draftId}-${i}`}
                  label="題"
                  value={draft.titles[i] ?? ""}
                  placeholder="曲の名前"
                  onChange={(e) =>
                    setDraft({
                      ...draft,
                      titles: draft.titles.map((t, j) => (i === j ? e.target.value : t)),
                    })
                  }
                />
                <span className="text-xs text-slate-11">
                  {d.noteCount} 拍
                  {d.lowest !== null &&
                    d.highest !== null &&
                    ` · ${d.lowest.name} 〜 ${d.highest.name}`}
                </span>
              </li>
            ))}
          </ul>
          <span className="flex items-center gap-2">
            <Button
              variant="primary"
              disabled={bring.isPending || draft.titles.some((t) => t.trim() === "")}
              onClick={() =>
                bring.mutate({
                  operationId: newOperationId(),
                  file: draft.file,
                  titles: draft.titles.map((t) => t.trim()),
                })
              }
            >
              {bring.isPending ? "入れています" : "取り込む"}
            </Button>
            <Button variant="ghost" onClick={() => setDraft(null)}>
              やめる
            </Button>
          </span>
        </div>
      )}

      {failure !== null && (
        <p role="alert" className="text-sm text-red-11">
          {errorMessage(failure)}
        </p>
      )}

      <hr className="h-px border-0 bg-slate-6" />

      {/*
        「外す」が何をするかを1行で言う。 録る順の名前（曲バンク優先）を借りずに、
        起きることで書く。
      */}
      <p className="text-xs text-slate-11">
        外した曲は「あと何音で歌えるか」の数えから抜けます。曲そのものは消えません。
      </p>

      {songs.length === 0 ? (
        <p className="text-sm text-slate-11">まだ1曲もありません。</p>
      ) : (
        <ul className="flex flex-col gap-3">
          {songs.map((song) =>
            song.id === editing ? (
              <li key={song.id}>
                <Rename
                  title={song.title}
                  busy={rename.isPending}
                  onSubmit={(title) =>
                    rename.mutate({ operationId: newOperationId(), song: song.id, title })
                  }
                  onCancel={() => setEditing(null)}
                />
              </li>
            ) : (
              <li key={song.id} className="flex items-center justify-between gap-3">
                <span className="flex min-w-0 flex-col">
                  <span className="text-sm text-slate-12">{song.title}</span>
                  {/*
                    出典と許諾（`REQ-HY9FJS` (f)）。配り物に入るかどうかがここで読める。

                    外してあることを字で出す。 的の名前（「戻す」）だけで言うと、
                    どちらの状態にいるのかを押す前に読めない。
                  */}
                  <span className="flex flex-wrap gap-x-2 text-xs text-slate-11">
                    <span className="tabular-nums">{song.noteCount} 拍</span>
                    <span>{song.license}</span>
                    {!song.inBank && <span>外してあります</span>}
                  </span>
                </span>
                <span className="flex shrink-0 items-center gap-1">
                  <Button
                    size="sm"
                    variant="ghost"
                    aria-label={`${song.title} の題を変える`}
                    onClick={() => setEditing(song.id)}
                  >
                    題を変える
                  </Button>
                  {/*
                    外したものも一覧に残す（`REQ-HY9FJS` の「本人が外せる」）。
                    消してしまうと、間違えて外した曲を戻せない。
                  */}
                  <Button
                    size="sm"
                    variant="ghost"
                    aria-label={
                      song.inBank ? `${song.title} を目標から外す` : `${song.title} を目標に戻す`
                    }
                    disabled={shelve.isPending}
                    onClick={() =>
                      shelve.mutate({
                        operationId: newOperationId(),
                        song: song.id,
                        inBank: !song.inBank,
                      })
                    }
                  >
                    {song.inBank ? "外す" : "戻す"}
                  </Button>
                </span>
              </li>
            ),
          )}
        </ul>
      )}
    </Card>
  );
};

type RenameProps = {
  /** いまの題。 */
  title: string;
  busy: boolean;
  onSubmit: (title: string) => void;
  onCancel: () => void;
};

/** 題を打ち直す行。 開いているのは常に1行だけ。 */
const Rename = ({ title, busy, onSubmit, onCancel }: RenameProps) => {
  const fieldId = useId();
  const field = useRef<HTMLInputElement>(null);
  const [draft, setDraft] = useState(title);
  const trimmed = draft.trim();
  const changed = trimmed !== "" && trimmed !== title;

  /*
    開いたら欄へ焦点を移す。 押した的（「題を変える」）はこの行と
    入れ替わって消えるので、移さないと焦点が body へ落ちる。

    `autoFocus` にしない。 属性で書くと、読み込み時にも焦点を奪う形と
    区別が付かない（`jsx-a11y/no-autofocus`）。ここは押した結果として動く。
  */
  useEffect(() => {
    field.current?.focus();
  }, []);

  return (
    <div className="flex flex-col gap-2">
      <Field
        id={fieldId}
        ref={field}
        label="題"
        hint="一覧と試唱に、この題で並びます。"
        value={draft}
        onChange={(e) => setDraft(e.target.value)}
        onKeyDown={(e) => {
          // 変換確定の Enter で送信しない。 IME の変換中も `keydown` は
          // `Enter` で飛ぶので、見ないと変換途中の題で保存してしまう。
          if (e.key === "Enter" && !e.nativeEvent.isComposing && changed) onSubmit(trimmed);
          if (e.key === "Escape") onCancel();
        }}
      />
      <span className="flex items-center gap-2">
        <Button
          size="sm"
          variant="secondary"
          disabled={!changed || busy}
          onClick={() => onSubmit(trimmed)}
        >
          {busy ? "変えています" : "変える"}
        </Button>
        <Button size="sm" variant="ghost" onClick={onCancel}>
          やめる
        </Button>
      </span>
    </div>
  );
};
