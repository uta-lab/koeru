import {
  useMutation,
  useQueryClient,
  useSuspenseQueries,
  useSuspenseQuery,
} from "@tanstack/react-query";
import { useNavigate, useSearch } from "@tanstack/react-router";
import { Suspense, useEffect, useRef, useState } from "react";

import { AlignCard } from "~/components/align-card";
import { Breath } from "~/components/breath";
import { Button } from "~/components/button";
import { CalibrationCard } from "~/components/calibration-card";
import { Card } from "~/components/card";
import { CardSkeleton } from "~/components/card-skeleton";
import { DeviceCard } from "~/components/device-card";
import { ItemList } from "~/components/item-list";
import { LastTake } from "~/components/last-take";
import { LeakCard } from "~/components/leak-card";
import { NextPhrase } from "~/components/next-phrase";
import { PackageContents } from "~/components/package-contents";
import { PackageExport } from "~/components/package-export";
import { PackageForm } from "~/components/package-form";
import { PackagePanel } from "~/components/package-panel";
import { ReviewPanel } from "~/components/review-panel";
import { PendingWork } from "~/components/pending-work";
import { PresampNotice } from "~/components/presamp-notice";
import { ProjectGate, ProjectSession, useProjectLease } from "~/components/project-gate";
import { ReleaseList } from "~/components/release-list";
import { SongDetail } from "~/components/song-detail";
import { RecordingOrder } from "~/components/recording-order";
import { SongBank } from "~/components/song-bank";
import { SongKey } from "~/components/song-key";
import { SongList } from "~/components/song-list";
import { SongTarget } from "~/components/song-target";
import { ToneProgressList } from "~/components/tone-progress";
import { VoiceHeader, type VoiceTab } from "~/components/voice-header";
import { VoicePortrait } from "~/components/voice-portrait";
import { VoiceSettings } from "~/components/voice-settings";
import { graphql } from "~/gql";
import { graphqlQuery } from "~/lib/graphql/client";
import { api, errorMessage, type ProgressView } from "~/lib/ipc";
import { hasInput, PROBE_MS } from "~/lib/levels";
import {
  autoAdvanceQuery,
  chosenDeviceQuery,
  devicesQuery,
  ledgerKey,
  progressQuery,
  reviewQueueQuery,
  recordingOrderQuery,
  rowsWithTakesQuery,
} from "~/lib/queries";
import { singSong } from "~/lib/songs";
import { useRecorder } from "~/lib/use-recorder";

const VoiceScreenDocument = graphql(`
  query VoiceScreen($lease: ProjectLease!) {
    project(lease: $lease) {
      __typename
      ... on Project {
        displayName
        method
        voice {
          required
          ...VoicePortrait_VoiceSummary
        }
        recording {
          subbanks {
            progress {
              rows
            }
          }
        }
        repertoire {
          bank {
            id
            title
            singable
            coverage {
              missingUnits
            }
            ...SongList_Song
            ...SongDetail_Song
            ...SongKey_Song
          }
        }
      }
      ... on Problem {
        message
      }
    }
  }
`);

/** 回り込みの確認と音高提示に使う音（MIDI）。C4。 */
const GUIDE_MIDI = 60;

/**
 * 音源の面（`DEC-M2SG2E`）。
 *
 * 中央に「育っていく声」を常駐させ、左右のパネルだけが面で入れ替わる
 * （`DEC-ZKQGJ0`）。タブは工程の動詞にしない。
 *
 * パスを画面に出さない（`REQ-KW0AR4`）。保存先も、ファイル名も見せない。
 *
 * 開くまでと開いたあとを別の部品に分ける。 開き終わる前に台帳を読む子が
 * 走ると `app.no_project` を受けるので、`ProjectGate` の中だけが読む。
 * 順序が木の形として残る。
 */
export const VoiceScreen = () => {
  const navigate = useNavigate();
  const { id, tab, retake: retakeRow } = useSearch({ from: "/voice" });

  // 識別子が無いまま開かれることがある（殻だけを先に出したときや、
  // 履歴から直接来たとき）。落とさず、戻る道を出す。
  if (id === undefined) {
    return (
      <main className="mx-auto flex h-full max-w-2xl flex-col items-center justify-center gap-3 p-8">
        <p className="text-sm text-slate-11">どの声を開くかが分かりませんでした。</p>
        <Button variant="primary" onClick={() => navigate({ to: "/" })}>
          声へ戻る
        </Button>
      </main>
    );
  }

  const opening = (
    <main
      role="status"
      className="mx-auto flex h-full max-w-2xl flex-col items-center justify-center gap-3 p-8 text-slate-11"
    >
      <Breath />
      <p className="text-sm text-slate-11">開いています</p>
    </main>
  );
  return (
    <ProjectSession id={id}>
      <ProjectGate fallback={opening}>
        <OpenVoice id={id} tab={tab} retakeRow={retakeRow} />
      </ProjectGate>
    </ProjectSession>
  );
};

/** 開いたあとに、1フレーズの長さを取ってから面を組む。 */
const OpenVoice = ({
  id,
  tab,
  retakeRow,
}: {
  id: string;
  tab: VoiceTab;
  retakeRow: string | undefined;
}) => {
  const { data: advanceMs } = useSuspenseQuery(autoAdvanceQuery());
  return <VoiceBody id={id} tab={tab} advanceMs={advanceMs} retakeRow={retakeRow} />;
};

/** 開いたあとの音源の面。 */
const VoiceBody = ({
  id,
  tab,
  advanceMs,
  retakeRow,
}: {
  id: string;
  tab: VoiceTab;
  advanceMs: number;
  retakeRow: string | undefined;
}) => {
  const navigate = useNavigate();
  const queryClient = useQueryClient();
  const lease = useProjectLease();
  // `ProjectGate` の中なので届いている。
  if (lease === null) throw new Error("音源が開かれていません");

  /*
   * まとめて並行に取る。
   *
   * `useSuspenseQuery` を並べない。 同じ部品に並べると**直列**になる——
   * 1つ目が中断した時点で React は降りるので、2つ目のフックまで到達しない
   * （`EVID-M9YWQK` で実測）。
   */
  const [
    { data: progress },
    { data: opened },
    { data: rows },
    { data: reviewEntries },
    { data: devices },
    { data: chosen },
    { data: order },
  ] = useSuspenseQueries({
    queries: [
      progressQuery(id),
      graphqlQuery(VoiceScreenDocument, { lease }),
      rowsWithTakesQuery(id),
      reviewQueueQuery(id),
      devicesQuery(),
      chosenDeviceQuery(id),
      recordingOrderQuery(id),
    ],
  });
  if (opened.project.__typename !== "Project") throw new Error(opened.project.message);
  const { displayName, voice, recording: facet } = opened.project;
  // 方式の字は小文字の綴り（`~/lib/labels` の `methodLabel`）。
  const method = opened.project.method.toLowerCase();
  const songs = opened.project.repertoire.bank;
  const rowCount = facet.subbanks.reduce((n, s) => n + s.progress.rows, 0);

  /*
   * 提示順（`REQ-H7KYYF`）。
   *
   * 並べ替えるだけで、台帳の行集合は動かない。 順に無い行（収録済み）は
   * 後ろへ回す——一覧から消すと、録ったものが見えなくなる。
   */
  const orderedRows = [...rows].sort((a, b) => {
    const ia = order.row_ids.indexOf(a.row_id);
    const ib = order.row_ids.indexOf(b.row_id);
    return (ia < 0 ? Number.MAX_SAFE_INTEGER : ia) - (ib < 0 ? Number.MAX_SAFE_INTEGER : ib);
  });

  /** 録る順を切り替える（`REQ-H7KYYF` の (b)）。可逆。 */
  const switchOrder = useMutation({
    mutationFn: (mode: string) => api.setRecordingOrder(mode),
    onSuccess: () => queryClient.invalidateQueries({ queryKey: ledgerKey }),
  });

  /**
   * 選ばれているマイク（`REQ-4GQKKD`）。
   *
   * 初期値を Rust から取る。 ここだけの state にしていたので、
   * **テイクの面へ入って戻るだけで選択が消え、設定の面へ行き直すことになっていた。**
   * 準備を設定の面へ移した理由（`DEC-M2SG2E`）が、それでは成り立たない。**踏んだ。**
   */
  const [deviceId, setDeviceId] = useState<string | undefined>(chosen.id ?? undefined);
  /** ストリームが開いているか。開くのが要る操作は、開くまで押させない。 */
  const [armed, setArmed] = useState(chosen.armed);
  const [error, setError] = useState<string | null>(null);
  const [status, setStatus] = useState("");
  /** 回り込みの確認結果。音高提示を鳴らしてよいかを決める（`REQ-6BHMK8`）。 */
  const [leaking, setLeaking] = useState<boolean | null>(null);
  /** 曲の面で選んでいる曲。 */
  const [songId, setSongId] = useState<string | null>(null);
  /** 名前。改名で動く（`DEC-DC5MGR`）。 */
  const [name, setName] = useState(displayName);
  /** 確定した直後だけ環を伸ばす（`DEC-ZKQGJ0`）。 */
  const [grown, setGrown] = useState(0);

  const fail = (e: unknown) => setError(errorMessage(e));

  /**
   * 録る前にマイクを開き直す（`REQ-4GQKKD`）。
   *
   * 開いているかを Rust に訊く。 画面側で覚えない——覚えると、
   * 設定の面で開き直したことや、収録中の抜き差し（`REQ-6N8YEM`）で
   * 閉じたことに追従できない。テイク1本は数秒かかる操作なので、
   * その手前の1往復は見えない。
   */
  const ensureArmed = async () => {
    const now = await api.chosenDevice();
    // 挿し直しで開いた・抜けて閉じたことを、設定の面の「合わせる」にも写す。
    setArmed(now.armed);
    if (now.armed) return;
    /*
     * 画面で選んでいるほうを優先する。
     *
     * Rust が覚えているのは最後に開けたマイク。 新しいマイクを開こうとして
     * 失敗すると、画面は新しいほうを出したまま Rust は古いほうを指す——
     * **そのまま開き直すと、別のマイクで録れてしまう。**
     */
    const want = deviceId ?? now.id;
    if (want === null || want === undefined) {
      throw new Error("設定でマイクを選ぶと録れます。");
    }
    await api.armDevice(want);
    /*
     * 開いただけでは録れない。 `Session` は「届いているか未確認」のままで、
     * `probe_input` が通るまで `start_take` を受け付けない（`OBL-RVQ1MV`）。
     * **開くだけにしていたので、選択を戻した最初の1本が必ず失敗していた。**
     * 設定の面の手順（開く → 確かめる）と同じものを、ここでも通す。
     */
    const peak = await api.probeInput(PROBE_MS);
    if (!hasInput(peak)) {
      throw new Error("マイクから音が届いていません。設定で確かめてください。");
    }
    setArmed(true);
  };

  /**
   * 確定したら、進み具合と一覧を同時に進める。片方だけ動くと数が合わない。
   *
   * 進み具合は確定が返した値をそのまま書く。 無効化だけにすると、
   * 取り直しが返るまで数字が一拍遅れて動く——連続収録では数秒ごとに起きる。
   * 書いたうえで台帳全体を無効化し、環と一覧を取り直させる。
   *
   * カバレッジでは代用できない。 採用テイクを切り替えても録り直しても、
   * カバレッジは変わらない（`REQ-XZ0PTZ`）。
   */
  const onSettled = ({ progress: p }: { progress: ProgressView }) => {
    queryClient.setQueryData(progressQuery(id).queryKey, p);
    void queryClient.invalidateQueries({ queryKey: ledgerKey });
    setGrown((n) => n + 1);
  };

  const {
    take,
    recording,
    settling,
    continuous,
    start,
    stop,
    retake,
    runContinuous,
    pauseContinuous,
  } = useRecorder({
    advanceMs,
    onSettled,
    onStatus: setStatus,
    onError: fail,
    // 録り直すときに前の失敗を消す。残すと、直ったのに直っていないように見える。
    onRetry: () => setError(null),
    ensureArmed,
    initiallyRecording: chosen.recording,
  });

  /**
   * 経路で運ばれてきた録り直しを、一度だけ走らせる。
   *
   * ルート遷移との同期なので effect で受ける（`react-conventions` の例外）。
   * 札は `useRef`——描画に出ないので state にしない。
   *
   * 引数を先に落とす。 残したままだと、テイクの面へ入って戻るたびに
   * また録りはじめる。
   */
  const retakeStarted = useRef(false);
  useEffect(() => {
    if (retakeRow === undefined || retakeStarted.current) return;
    retakeStarted.current = true;
    void navigate({ to: "/voice", search: { id, tab }, replace: true });
    retake(retakeRow);
  }, [retakeRow, retake, navigate, id, tab]);

  /*
   * 鳴らす操作はどれも `useMutation`。
   *
   * `.catch(fail)` を手で書くのと同じことをしているように見えるが、
   * 前の失敗を消すのが `onMutate` に寄るので、書き忘れる場所が無くなる。
   */
  const playRaw = useMutation({
    mutationFn: (takeId: number) => api.playTake(takeId),
    onMutate: () => setError(null),
    onError: fail,
  });

  /** 音の高さを鳴らす（`REQ-6BHMK8` の音高提示）。回り込みが無いときだけ出す。 */
  const playPitch = useMutation({
    mutationFn: (midi: number) => api.playPitch(midi),
    onMutate: () => setError(null),
    onError: fail,
  });

  /** 鳴っている音を止める。失敗しても言わない——止まっているのが望みなので。 */
  const stopPreview = useMutation({ mutationFn: () => api.stopPreview() });

  /** 曲を歌わせる（`REQ-0QA00K`）。先頭フレーズができた時点で鳴りはじめる。 */
  const sing = useMutation({
    mutationFn: (songId: string) => singSong(lease, songId),
    onMutate: () => setError(null),
    onError: fail,
    /*
     * 区画が切り替わった位置を伝える（`REQ-1MVSM3`）。
     *
     * 切り替わったところは声が変わりうるので、原音設定で見てほしい箇所になる。
     * 黙って鳴らすと、そこだけ別人に聞こえた理由が分からない。
     */
    onSuccess: (sung) => {
      const n = sung.pitchRegionSwitches.length;
      if (n > 0) {
        setStatus(`音の高さの区画が ${n} 箇所で切り替わりました`);
      }
    },
  });

  /** いま何で録っているか。帯に出すのはこの1行だけ（`DEC-M2SG2E`）。 */
  const deviceName =
    deviceId === undefined ? null : (devices.find((d) => d.id === deviceId)?.name ?? null);

  const nextRow = rows.find((r) => r.row_id === progress.next_row_id) ?? null;
  const takeRow = take === null ? null : (rows.find((r) => r.row_id === take.row_id) ?? null);
  /*
   * 曲の面で見ている曲。
   *
   * 既定は「まだ歌えない曲のうち先頭」。 曲の面は次に何を録るかを決める場所なので、
   * 全部録れている曲を開いても、そこに読むものが無い。
   * `RepertoireFacet.bank` は手が届く順に返す（`REQ-WP18MC`）ので、先頭が歌える曲になる。
   */
  const selectedSong =
    songs.find((s) => s.id === songId) ??
    songs.find((s) => s.coverage.missingUnits > 0) ??
    songs[0] ??
    null;
  /**
   * 中央の「聴く」で鳴らす曲。
   *
   * 歌えるものを先に見るが、無ければ先頭を渡す。 `singable` が偽なのは
   * 「フォールバックでも解決できない音符がある」だけで、`REQ-0QA00K` は
   * **鳴らせないフレーズを除いた短縮版として鳴らす**と定めている。
   * ここで弾くと、被覆が満ちるまで中央の的が死ぬ——`DEC-ZKQGJ0` の
   * 「いつでも押せて、そのときは鳴らないことが返事になる」と食い違う。
   * 短すぎるものは Rust が `synth.too_short` で断る。
   */
  const listenable = songs.find((s) => s.singable) ?? songs[0] ?? null;

  // どの面から開いたかを運ぶ。戻るときにそこへ返す。
  const openTake = (rowId: string) =>
    void navigate({ to: "/take", search: { id, row: rowId, from: tab } });

  return (
    <main className="flex h-full flex-col overflow-hidden">
      <VoiceHeader
        name={name}
        method={method}
        deviceName={deviceName}
        tab={tab}
        onTab={(next) => void navigate({ to: "/voice", search: { id, tab: next } })}
        onBack={() => void navigate({ to: "/" })}
      />

      {/* 知らせが無ければ枠ごと消す。 空の枠が余白だけ取ると、面の頭が下がる。 */}
      <div className="px-8 pt-4 empty:hidden">
        <PresampNotice />
      </div>

      {/* 状態の変化を支援技術へ通知する（`REQ-E65GR8`）。 */}
      <p aria-live="polite" aria-atomic="true" className="sr-only">
        {status}
      </p>

      {/*
        3つの領域の幅の約束。

        **どの列も潰れない下限を持たせる。** 中央を `flex-shrink-0` の固定幅に
        していたので、縮み分を右がぜんぶ引き受けていた——右の中身は字なので
        min-content がいくらでも小さくなる。**宣言している最小の窓（960px、
        `tauri.conf.json`）で右が 52px になり、「歌える曲」が1文字ずつ
        縦に改行されていた。踏んだ。**

        1200px で段を切る。 3列に要るのは
        左 288 + 中央 460 + 右 288 + 余白 128 = 1164px なので、
        それを下回ったら中央と右を縦に積む。**隠さない**——狭いだけで
        読めるものが消えると、窓の大きさで機能が変わる。

        並び順は DOM と見た目で違える。 見た目は左→中央→右のまま、
        DOM は中央→右→左にして `order` で戻す。**Tab は DOM 順に進む**ので、
        こうしないと主操作へ届くまでに収録項目 29 行を通ることになる（実測で
        14 回押してもまだ一覧の中だった）。読む順としても、まず手を動かす場所、
        次にその結果、最後に一覧を見に行く形になる。
      */}
      <div className="flex min-h-0 flex-1 gap-8 p-8">
        {/* ── 中央と右。狭いと縦に積む ── */}
        <div className="order-2 flex min-h-0 min-w-0 flex-1 gap-8 max-[1200px]:flex-col max-[1200px]:overflow-y-auto">
          {/* ── 中央。面が変わっても、ここは動かない ── */}
          {/*
            段を詰める（0.75rem）。 常設の読み上げ領域が2つ挟まっていて、
            中身が空でも `gap` は1つぶん取る。1.25rem のままだと、
            「次に読む」の末尾の1行が下端から出た。
          */}
          <div className="flex min-h-0 min-w-0 max-w-115 flex-1 flex-col items-center gap-3 overflow-y-auto max-[1200px]:max-w-none max-[1200px]:flex-none max-[1200px]:overflow-visible">
            <VoicePortrait
              voice={voice}
              preparing={sing.isPending}
              onStop={() => stopPreview.mutate()}
              grow={grown > 0}
              onListen={() => {
                if (listenable === null) {
                  setStatus("曲がありません");
                  return;
                }
                sing.mutate(listenable.id);
              }}
            />

            <PendingWork />

            {tab === "sound" && (
              <NextPhrase
                text={progress.next_row_text}
                units={nextRow?.units ?? 0}
                risk={
                  nextRow === null ? undefined : { hard: nextRow.risk_hard, moras: nextRow.moras }
                }
                recording={recording}
                settling={settling}
                continuous={continuous}
                ready={deviceId !== undefined}
                advanceMs={advanceMs}
                onStart={start}
                onStop={stop}
                onContinuous={() => {
                  setError(null);
                  void runContinuous();
                }}
                onPause={pauseContinuous}
              />
            )}

            {/*
              被覆が満ちることと完成を、同じものとして書かない。

              `REQ-993MGY` の完成は3条件で、被覆はそのうちの1つ。
              `DEC-DC5MGR` は「被覆が満ちた瞬間には必ず完成している」形を
              目指しているが、**原音設定の検証はまだ通していない**
              （`progress` は `all_oto_validated` に `false` を渡している）ので、
              いまは全部録れても `AwaitingOto` で止まる。
              **満ちれば完成、と書くと約束が先走る。**
            */}
            {tab === "package" && (
              <p className="max-w-80 text-center text-xs text-slate-11">
                <span className="font-mono tabular-nums">{voice.required}</span>{" "}
                音すべてを録るのが、完成までの最後の一歩です。配り物は、 全部録れてから作れます。
              </p>
            )}
          </div>

          {/* ── 右 ── */}
          {/*
            縦に積むときは `flex-none` にする。 `flex-1` は
            `flex-basis: 0%` を置くので、縦の並びでは**高さの基準が 0** になる。
            縮まないようにしただけでは伸びる余地も無く、**高さ 0 の箱から
            中身が溢れて、環と「次に読む」が重なった。踏んだ。**
          */}
          <div className="flex min-h-0 min-w-72 flex-1 flex-col gap-5 overflow-y-auto max-[1200px]:min-w-0 max-[1200px]:flex-none max-[1200px]:overflow-visible">
            {tab === "sound" && (
              <>
                {take !== null && takeRow !== null && (
                  <LastTake
                    voiceId={id}
                    take={take}
                    rowText={takeRow.text}
                    units={takeRow.units}
                    busy={recording || continuous}
                    onListen={() => playRaw.mutate(take.take_id)}
                    onRetake={() => retake(take.row_id)}
                    onOpen={() => openTake(take.row_id)}
                  />
                )}
                <Card title="歌える曲">
                  <SongList
                    songs={songs}
                    preparingId={sing.isPending ? sing.variables : null}
                    onSing={(sid) => sing.mutate(sid)}
                  />
                </Card>
                {/* 音高ごとの消化率は詳細表示へ（`REQ-M5YW6F`）。単音階では出ない。 */}
                <ToneProgressList byTone={progress.by_tone} />
              </>
            )}

            {tab === "songs" && (
              <>
                {/*
                  曲を持ち込む口を、曲の面の先頭に置く（`REQ-HY9FJS`）。

                  選んだ曲が無くても出す。 バンクが空のときこそ要る口なので、
                  選択に紐づけると、1曲も無い人には永久に出てこない。
                */}
                <Suspense fallback={<CardSkeleton title="曲を持ち込む" />}>
                  <SongBank lease={lease} onImported={setSongId} />
                </Suspense>

                {selectedSong !== null && (
                  <>
                    <Suspense fallback={<CardSkeleton title={selectedSong.title} />}>
                      <SongDetail
                        lease={lease}
                        song={selectedSong}
                        onRecordFrom={(rowId) => {
                          void navigate({ to: "/voice", search: { id, tab: "sound" } });
                          retake(rowId);
                        }}
                      />
                    </Suspense>
                    {/* キーは本人が決める（`REQ-111XHB`, `DEC-0578FF`）。 */}
                    <SongKey lease={lease} song={selectedSong} />
                    {/* 歌いたいところを目標にする（`REQ-HY9FJS`, `REQ-3C7JZY`）。 */}
                    <Suspense fallback={<CardSkeleton title={selectedSong.title} />}>
                      <SongTarget
                        lease={lease}
                        songId={selectedSong.id}
                        title={selectedSong.title}
                      />
                    </Suspense>
                  </>
                )}
              </>
            )}

            {/*
              入力 → 検証 → 書き出しを、この列で一続きにする。

              面を行き来させない。 書いている途中で「何が足りないか」を
              見に行かせると、打った字を持ったまま移動することになる。

              確認が先。 原音設定の確認が残っていると書き出せない
              （`INV-4Q5G7H`）ので、直す順に上から並べる。

              境界を1つにまとめない。 いちばん重い読み（書き出せるかの
              判定は WAV を全部開く）が解けるまで、欄が1つも出なくなる。
            */}
            {tab === "package" && (
              <>
                <Suspense fallback={<CardSkeleton title="見ておく音" />}>
                  <ReviewPanel voiceId={id} />
                </Suspense>
                <Suspense fallback={<CardSkeleton title="書き出す前に見ること" />}>
                  <PackagePanel voiceId={id} rows={rows} onOpenRow={openTake} />
                </Suspense>
                <Suspense fallback={<CardSkeleton title="配るときの形" />}>
                  <PackageForm voiceId={id} />
                </Suspense>
                <Suspense fallback={<CardSkeleton title="配り物をつくる" />}>
                  <PackageExport voiceId={id} />
                </Suspense>
              </>
            )}

            {tab === "settings" && (
              <>
                <Suspense fallback={<CardSkeleton title="録るときの音" />}>
                  <DeviceCard
                    deviceId={deviceId}
                    armed={armed}
                    onDeviceChange={(next) => {
                      setDeviceId(next);
                      setError(null);
                    }}
                    onArmedChange={setArmed}
                    onStatus={setStatus}
                  />
                </Suspense>
                {/*
                  開いているかで判断する。 選ばれているだけでは足りない——
                  どちらも Rust 側でストリームを要求する（起動し直した直後は、
                  選択が戻っていても開いていない）。
                */}
                <CalibrationCard ready={armed} onStatus={setStatus} />
                <LeakCard
                  ready={armed}
                  midi={GUIDE_MIDI}
                  onStatus={setStatus}
                  onChecked={setLeaking}
                />
                <Suspense fallback={<CardSkeleton title="切り出しの出どころ" />}>
                  <AlignCard
                    voiceId={id}
                    onOpenRow={openTake}
                    textOf={(rowId) => rows.find((r) => r.row_id === rowId)?.text ?? "この行"}
                  />
                </Suspense>
                {leaking === false && (
                  <Card title="音の高さ">
                    <p className="text-sm text-slate-12">録りながら音の高さを聞けます。</p>
                    <Button
                      variant="secondary"
                      size="sm"
                      onClick={() => playPitch.mutate(GUIDE_MIDI)}
                    >
                      鳴らす
                    </Button>
                  </Card>
                )}
              </>
            )}

            {error !== null && (
              <p role="alert" className="rounded-lg bg-red-3 px-3 py-2 text-sm text-red-11">
                {error}
              </p>
            )}
          </div>
        </div>

        {/* ── 左 ── */}
        <section
          /*
            中身のぶんだけ高くする。 列の全高まで伸ばしていたので、
            中身が上端だけの面（配り物・設定）で、下 2/3 が空の枠になっていた。
          */
          className="order-1 flex w-72 min-h-0 max-h-full shrink-0 flex-col gap-3 self-start rounded-xl border border-slate-7 bg-slate-2 p-5"
          aria-labelledby="left"
        >
          <h2 id="left" className="text-sm font-semibold text-slate-11">
            {tab === "sound"
              ? "録るもの"
              : tab === "songs"
                ? "歌わせたい曲"
                : tab === "package"
                  ? "配り物"
                  : "この声の設定"}
          </h2>

          {tab === "sound" && (
            <>
              {/* どちらの順で録っているかを常に出す（`REQ-H7KYYF`）。 */}
              <RecordingOrder
                mode={order.mode}
                remainingSeconds={progress.remaining_seconds}
                remainingRows={progress.remaining_rows}
                hasSongs={songs.length > 0}
                switching={switchOrder.isPending}
                onChange={(m) => switchOrder.mutate(m)}
              />
              <ItemList
                rows={orderedRows}
                nextRowId={progress.next_row_id}
                pendingRowIds={reviewEntries
                  .filter((i) => i.state === "in_queue" || i.state === "blocked")
                  .map((i) => i.row_id)}
                onOpen={openTake}
              />
            </>
          )}
          {tab === "songs" && (
            <SongList
              songs={songs}
              preparingId={sing.isPending ? sing.variables : null}
              onSing={(sid) => sing.mutate(sid)}
              onSelect={setSongId}
              selectedId={selectedSong?.id ?? null}
            />
          )}
          {tab === "package" && (
            <>
              <p className="text-sm text-slate-12">
                配り物をつくらなくても、この声は完成にできます。
              </p>
              <PackageContents voiceId={id} />
              <hr className="h-px border-0 bg-slate-6" />
              <h3 className="text-xs text-slate-11">つくったもの</h3>
              <Suspense fallback={<p className="text-xs text-slate-11">読んでいます</p>}>
                <ReleaseList voiceId={id} />
              </Suspense>
            </>
          )}
          {tab === "settings" && (
            <VoiceSettings
              id={id}
              name={name}
              method={method}
              rows={rowCount}
              onRenamed={setName}
            />
          )}
        </section>
      </div>
    </main>
  );
};
