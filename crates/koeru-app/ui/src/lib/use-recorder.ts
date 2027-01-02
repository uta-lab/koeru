import { useQueryClient } from "@tanstack/react-query";
import { useCallback, useEffect, useRef, useState } from "react";

import { graphql } from "~/gql";
import type {
  CaptureId,
  InputLeaseId,
  ProjectLease,
  RowId,
  SubbankId,
} from "~/lib/graphql/scalars";
import { useSubscription } from "~/lib/graphql/use-subscription";
import { ProjectClosed, readCapture } from "~/lib/input-lease";
import { isAppError } from "~/lib/ipc";
import { ledgerKey } from "~/lib/queries";
import {
  type FinishedTake,
  FinishRefused,
  finishTake,
  isInvalidated,
  type RecordingProgress,
  readProgress,
  SavedButUnread,
  startTake,
  type TakeTarget,
} from "~/lib/recording";

/** 録っている入力の知らせのうち、書けなくなったことだけを見る。 波形は部品が別に購読する。 */
const RecordingInput = graphql(`
  subscription RecordingInput($input: InputLeaseId!) {
    inputEnvelope(input: $input) {
      __typename
    }
  }
`);

/** 保存先に書けなくなった録音の、原因と戻り方。 書きかけは台帳に載らないので、録り直しを促す。 */
const UNWRITABLE =
  "保存先に書き込めなくなったので、録音を止めました。録っていた行は保存できていません。前に録ったテイクはそのままです。空き容量と、保存先のドライブがつながっているかを確かめて、もう一度録ってください。";

/** 途中でやめた回の行き先。 録った音が消えたようにも、録れたようにも読ませない。 */
const INTERRUPTED = "途中でやめたので、この回は使わずに残しました。同じ行から続けられます。";

/** 確定を断られた枝のうち、この画面が止められる録音がもう無いもの。 */
const ENDED = new Set(["RecoveryRequired", "ProjectLeaseExpired"]);

/** 止めるのが先でも失敗が先でも、書けなかったことは同じ文で出す。 */
const isUnwritable = (cause: unknown) =>
  cause instanceof FinishRefused && cause.code === "wav.io_failed";

/** テイクが1つ確定したときに呼び側へ渡すもの。 */
type Settled = {
  take: FinishedTake;
  /** 確定を反映したあとの進み具合。呼び側が読み直さずに済むよう、ここで取る。 */
  progress: RecordingProgress;
};

/**
 * 進み具合と、次に録る行。
 *
 * 想定外の失敗は、その文を出さない。 テイクを保存できたあとに「もう一度試してください」と
 * 出ると、録り直しを勧めているように読める。 音源が閉じられた、のような断りはそのまま出す。
 */
const readNext = async (lease: ProjectLease, subbank: SubbankId | null) => {
  try {
    return await readProgress(lease, subbank);
  } catch (failure) {
    throw isAppError(failure) ? new Error("次に録る行を読み込めませんでした。") : failure;
  }
};

type RecorderOptions = {
  /** 開いている音源。 進み具合を読むのに要る。 */
  lease: ProjectLease;
  /**
   * 連続収録の1フレーズの長さ（`REQ-9CQ937`）。
   *
   * ここでは読まない。 読むと、呼び側が既に中断している問い合わせの
   * うしろに並んでしまう——同じ描画の中で `useSuspenseQuery` を2つ通すと、
   * 1つ目で中断した時点で2つ目のフックまで降りないので、順に取りに行く
   * （`EVID-M9YWQK` で実測）。呼び側が `useSuspenseQueries` で束ねて渡す。
   */
  advanceMs: number;
  /** テイクが確定した。 台帳の読みは、このあとフックが無効にする。 */
  onSettled: (s: Settled) => void;
  /** 本人へ出す1行。画面の読み上げ領域へそのまま渡る。 */
  onStatus: (message: string) => void;
  onError: (cause: unknown) => void;
  /**
   * 前の失敗を消す。
   *
   * 録り直すときに呼ぶ。 呼ばないと、成功しても前の赤い文言が残り、
   * 直ったのに直っていないように見える。画面が持っているので、呼んで知らせる。
   */
  onRetry: () => void;
  /**
   * 録る前にマイクを開き直し、その貸与を返す（`REQ-4GQKKD`）。
   *
   * 選択の持ち主は Rust 側（`chosen_device`）だが、**起動し直したあとは
   * 選ばれているだけでストリームが開いていない。** 開くのを設定の面まで
   * 引っ張らないために、最初のテイクの手前で開く。
   *
   * 録るたびに呼ぶ。 貸与を持ち続けると、挿し直しで切れたものを送って断られる。
   */
  ensureInput: () => Promise<InputLeaseId>;
  /** いま開いている入力。 録っているあいだ、書けなくなった知らせをここから受ける。 */
  input: InputLeaseId | null;
  /**
   * マウントした時点で Rust が収録中か（`chosen_device`）。
   *
   * **画面の state だけで始めない。** 収録中に別の面へ移ると、このフックは
   * 作り直されて「録っていない」から始まる。Rust は録り続けているので、
   * 「止める」が出ないまま次の収録が `app.already_recording` で断られる
   * ——**止めることも録ることもできなくなる。踏んだ。**
   */
  initiallyRecording: boolean;
  /**
   * 録る枠（`DEC-SN979J`）。 `null` なら枠を問わず、版全体の録る順から録る。
   *
   * 次に録る行は Rust が決める。 ここは枠を渡すだけで、行を選ばない。
   */
  subbank?: SubbankId | null;
  /**
   * 録りはじめる前に数える助走（ミリ秒、`REQ-XED0WY`）と、1拍の長さ。
   *
   * どちらかを省くと数えずに録りはじめる。 数えるのは `startTake` の**前**。
   * Rust にテイクを捨てる口が無いので、録りはじめてから数えると、カウント中に
   * 取りやめたものも確定させるしかなくなる。 押した瞬間より前はプリロールが
   * 遡って拾う（`REQ-GDEXJ3`）ので、数えているあいだの音は落ちない。
   */
  leadInMs?: number | undefined;
  beatMs?: number | undefined;
};

/**
 * 収録の状態機械。
 *
 * 画面から切り出してあるのは、ここが「押した順」ではなく
 * 「どのテイクの話か」で動くため。 二重確定を避ける札（`REQ-F5HF3B`）と
 * 連続収録のループ（`REQ-9CQ937`）は、描画とは別の寿命で回っている。
 *
 * 状態を1つに畳まないのは、`recording` が描画に要るのに対して
 * `takeSeq` と `arming` は描画に出ないから。 出ないものを state にすると、
 * 押すたびに描き直すことになる。
 *
 * # ここの `useCallback` は消せない
 *
 * **このファイルだけ React Compiler が素通りする。** 原因は `try` / `finally`
 * で、これがあるとコンパイラはその関数を含むフック全体を丸ごと諦める。
 * `try` / `catch` なら通るので、避けているのは `finally` のほう。
 *
 * **何も言わずに諦める。** 診断も警告も出ないので、`useCallback` を外すと
 * 「コンパイラが見てくれる」つもりのまま、実際には毎回作り直される関数が
 * `useEffect` の依存に載る。他の 37 ファイルは通っているので、
 * ここだけ手で置いてあるのが正しい。
 *
 * 確かめ方。 `oxc-transform-react` の `transformSync` に
 * `{ reactCompiler: {} }` で通し、出力に `_c(` が現れるかを見る。
 * このファイルは0個、他は1関数につき1個出る。
 */
export const useRecorder = ({
  lease,
  advanceMs,
  onSettled,
  onStatus,
  onError,
  onRetry,
  ensureInput,
  input,
  initiallyRecording,
  subbank = null,
  leadInMs,
  beatMs,
}: RecorderOptions) => {
  const queryClient = useQueryClient();
  const [take, setTake] = useState<FinishedTake | null>(null);
  /** 助走の残りの拍。 数えていなければ `null`。 */
  const [count, setCount] = useState<number | null>(null);
  const [recording, setRecording] = useState(initiallyRecording);
  const [continuous, setContinuous] = useState(false);
  /**
   * テイクを確定させている最中か。
   *
   * `finishTake` は解析とアライメントを含むので数秒かかる。 押してから
   * 何も変わらないと、壊れたと思われる（`REQ-JB00FB` と同じ理由）。
   * `recording` を下ろしてから結果が返るまでの間を、これで埋める。
   */
  const [settling, setSettling] = useState(false);
  /**
   * 確定させている最中か。React の外から読むので ref でも持つ。
   *
   * state と二重に持つ。 描画には state が要るが、連続収録のループは
   * 描画とは別の寿命で回るので、閉じ込めた古い state を読んでしまう。
   * 札の側を ref にすると、ループが「いまの」値を読める。
   */
  const settlingRef = useRef(false);

  /**
   * いま録っているテイクの番号。
   *
   * 自動終了と手動終了が同時に走らないための札（`REQ-F5HF3B`）。
   * 止めるたびに進めるので、待っている自動終了は自分の番号でなくなる。
   */
  const takeSeq = useRef(0);
  /** 収録を開こうとしている最中か。二重に開かせない。 */
  const arming = useRef(false);
  /** 連続収録が回っているか。React の外から読むので ref で持つ。 */
  const continuing = useRef(false);
  /**
   * 数えている回の番号。
   *
   * 取りやめるたびに進めるので、待っている数えは自分の番号でなくなり、
   * 録りはじめない。 `takeSeq` と同じ形の札。
   */
  const countSeq = useRef(0);
  /** 数えている最中か。 二重に数えさせない。 */
  const counting = useRef(false);
  /** いまの録音を、書けなくなって止めたか。 同じ知らせで止め直さない。 */
  const interrupted = useRef(false);
  /**
   * いまの録音を、フレーズの途中でやめたか（`REQ-9CQ937`）。
   *
   * 確定に失敗して「止める」が戻っても、途中でやめた録音のまま。 次を録り始めるまで下ろさない。
   */
  const cut = useRef(false);
  /** 止めきれずに残った録音の、出している理由。 残っていなければ `null`。 */
  const leftover = useRef<{ cause: unknown } | null>(null);

  /*
   * 画面を離れたら連続収録と数えを止める。
   *
   * ループは React の外で回るので、これが無いと一覧へ戻ったあとも録り続け、
   * 本人が喋っていないテイクが台帳に積まれる。
   */
  useEffect(
    () => () => {
      continuing.current = false;
      countSeq.current += 1;
    },
    [],
  );

  /**
   * 助走を数える（`REQ-XED0WY`）。 数え切ったら `true`、取りやめたら `false`。
   *
   * 残りは経過時間から出す。 1拍ずつ眠ると、助走が拍の整数倍でないとき
   * （120 BPM で 1250 ms は 2.5 拍）に、数え終わりが助走の長さからずれる。
   */
  const countIn = useCallback(async () => {
    if (leadInMs === undefined || beatMs === undefined) return true;
    counting.current = true;
    countSeq.current += 1;
    const mine = countSeq.current;
    const from = performance.now();
    try {
      for (;;) {
        if (countSeq.current !== mine) return false;
        const left = leadInMs - (performance.now() - from);
        if (left <= 0) return true;
        setCount(Math.ceil(left / beatMs));
        await new Promise((r) => setTimeout(r, Math.min(50, left)));
      }
    } finally {
      // 取りやめた側が下ろしている。 次の数えが始まっていたら触らない。
      if (countSeq.current === mine) {
        counting.current = false;
        setCount(null);
      }
    }
  }, [leadInMs, beatMs]);

  /** 数えるのを取りやめる。 まだ録りはじめていないので、確定させるものは無い。 */
  const cancel = useCallback(() => {
    countSeq.current += 1;
    counting.current = false;
    setCount(null);
    onStatus("取りやめました");
  }, [onStatus]);

  /** いま新しく録りはじめてよいか。 数え・開き・確定のどれかの途中なら弾く。 */
  const busy = useCallback(() => counting.current || arming.current || settlingRef.current, []);

  /**
   * テイクを1つ始める。
   *
   * 番号を1つ進めて返す。 待っている自動終了が、
   * 自分の番号でなくなったら確定させない——二重に確定させない（`REQ-F5HF3B`）。
   */
  const beginTake = useCallback(
    async (target: TakeTarget) => {
      // `await startTake(…)` の間は `recording` がまだ false なので、ボタンが押せる
      // ままになる。ここで弾く。開けなかったときは `null` を返す——
      // 番号を返すと、呼び出し側が「自分が開いたテイク」と取り違えて確定させにいく。
      //
      // 確定の途中も弾く（`REQ-F5HF3B`）。 `finishTake` は解析とアライメントを
      // 含むので数秒かかり、そのあいだ `arming` は下りている。**押せる的を
      // 出さないだけでは足りない**——`続けて録る` は `settling` を見ていなかった。
      if (arming.current || settlingRef.current) return null;
      arming.current = true;
      try {
        // 選ばれているマイクを開き直す（`REQ-4GQKKD`）。開いていれば何もしない。
        const input = await ensureInput();
        // 直前のテイクを消さない。 録音の途中でも自分の声を聴けることが中核なので、
        // 次を録り始めた瞬間に前のものが画面から消える形にしない。
        // 確定したら `settle` が差し替える。
        await startTake(queryClient, { lease, input, ...target });
        // 始まってから消す。 断られたときは、止めきれずに残った前の録音の話が続いている。
        interrupted.current = false;
        cut.current = false;
        leftover.current = null;
        takeSeq.current += 1;
        setRecording(true);
        onStatus("収録中。終わったら「止める」");
        return takeSeq.current;
      } finally {
        // 失敗しても必ず下ろす。下ろさないと二度と録れなくなる。
        arming.current = false;
      }
    },
    [lease, onStatus, ensureInput, queryClient],
  );

  /**
   * 確定を頼む。 落ちたときに録音が残っていれば、「止める」を戻す。
   *
   * 止める録音は、止めるときに読む（`activeCapture`）。 録り始めた画面とは別の画面からも
   * 止める。 録っている途中でマイクが外れて捨てられていれば、確定を送る前に分かる。
   *
   * 確定の前に落ちると、Rust は録り続けている。 戻さないと、止めることも次を録ることも
   * できない。
   */
  const finish = useCallback(async () => {
    /** 録音が残っていれば「止める」を戻し、出す理由を返す。 */
    const failed = (cause: unknown, left: boolean) => {
      // ドライブごと消えると、書き込みより先に台帳の失敗が返ることがある。 原因は同じ。
      const shown =
        interrupted.current || isUnwritable(cause) ? new Error(UNWRITABLE, { cause }) : cause;
      leftover.current = left ? { cause: shown } : null;
      if (left) setRecording(true);
      return shown;
    };
    /** 録音はもう無い。 戻した「止める」が空振りしただけなら、先に出した理由を残す。 */
    const gone = (cause: unknown) => {
      const before = leftover.current;
      const shown = failed(cause, false);
      return before === null ? shown : before.cause;
    };

    let capture: CaptureId | null;
    try {
      capture = await readCapture(lease);
    } catch (cause) {
      if (cause instanceof ProjectClosed) throw gone(cause);
      // 録音は続いていることがある。 残っていないのに戻しても、押せば消える。 逆は戻れない。
      throw failed(cause, true);
    }
    if (capture === null) throw gone(new Error("収録していない"));

    try {
      return await finishTake(lease, capture, cut.current);
    } catch (cause) {
      // 保存はできている。 書けなかった文に替えず、「止める」も戻さない。
      if (cause instanceof SavedButUnread) {
        leftover.current = null;
        throw cause;
      }
      // 録音は終わっていて予定だけが残っているか、音源が閉じている。 戻すと、押しても消えない
      // 「止める」になる。
      if (cause instanceof FinishRefused && ENDED.has(cause.kind)) throw gone(cause);
      let left = true;
      try {
        left = (await readCapture(lease)) !== null;
      } catch (unread) {
        // 上と同じ。 読めないだけなら、録音は続いていることがある。
        left = !(unread instanceof ProjectClosed);
      }
      throw failed(cause, left);
    }
  }, [lease]);

  /** テイクを確定させて、呼び側へ渡す。 */
  const settle = useCallback(async () => {
    setRecording(false);
    setSettling(true);
    settlingRef.current = true;
    onStatus("録った音を確かめています");
    try {
      const t = await finish();
      setTake(t);
      // 止めきれずに出した理由を残さない。 残すと、保存できたのに失敗したままに見える。
      if (leftover.current !== null) onRetry();
      leftover.current = null;
      // 確定のあとで落ちた工程があっても、テイクは保存されている（`DEC-F4THVT`）。
      // 録り直しを促さない。
      onStatus(
        t.validity === "INTERRUPTED"
          ? INTERRUPTED
          : isInvalidated(t)
            ? "取りこぼしがあったので、もう一度録ります"
            : t.followup !== null
              ? `録れました。保存はできています。${t.followup}`
              : t.voiced !== false
                ? "録れました。音高を選ぶと歌います"
                : "録れましたが、発声を見つけられませんでした",
      );
      onSettled({ take: t, progress: await readNext(lease, subbank) });
      return t;
    } finally {
      // 失敗しても必ず下ろす。下ろさないと、止めるボタンが戻らない。
      setSettling(false);
      settlingRef.current = false;
      // 確定や、そのあとの読みが失敗しても、台帳はもう変わっていることがある。
      void queryClient.invalidateQueries({ queryKey: ledgerKey });
    }
  }, [finish, lease, onRetry, onSettled, onStatus, queryClient, subbank]);

  /**
   * 単発の収録（`REQ-F5HF3B`）。本人が止めるまで録る。
   *
   * `REQ-9CQ937` の固定長は連続収録の自動送りの条件であって、
   * 単発の終了条件ではない。発話の長さは項目で倍以上違う——
   * 「あ い う え お」と「ん」を同じ長さで切る理由が無い。
   */
  const start = useCallback(() => {
    if (busy()) return;
    onRetry();
    (async () => {
      if (await countIn()) await beginTake({ subbank });
    })().catch(onError);
  }, [beginTake, busy, countIn, onError, onRetry, subbank]);

  /**
   * 行を指定して録り直す（`REQ-TZ67WK`、`REQ-XZ0PTZ`、`REQ-1ZH3EF`）。
   *
   * 単発の収録として扱う（`REQ-F5HF3B`）。自動で次へ送らない。
   */
  const retake = useCallback(
    (rowId: string) => {
      if (busy()) return;
      onRetry();
      (async () => {
        if (!(await countIn())) return;
        // URL から来る行は、ただの文字列で届く。
        if ((await beginTake({ row: rowId as RowId })) !== null) {
          onStatus("録り直しています。終わったら「止める」");
        }
      })().catch(onError);
    },
    [beginTake, busy, countIn, onError, onStatus, onRetry],
  );

  /**
   * 止める。
   *
   * 番号を進めてから確定させる。 進めておかないと、
   * 連続収録で待っている自動終了が、確定済みのテイクをもう一度確定させにいく
   * ——収録していない状態への確定要求になってエラーが出る（`REQ-F5HF3B`）。
   */
  const stop = useCallback(() => {
    // 書けなくなって止めた直後は、描き直すまで「止める」が押せる。
    if (settlingRef.current) return;
    takeSeq.current += 1;
    settle().catch(onError);
  }, [settle, onError]);

  /*
   * 録っている途中で書けなくなったら、本人が止めるのを待たずに止める。
   *
   * 手順は本人が止めたときと同じ。 書き込みはもう終わっていて、確定を頼むと書けなかった
   * 失敗が返る。 頼まないと、Rust は録っているつもりのままで、次を断る。
   *
   * 購読は録音ごとに付け直す。 付けたままにすると、前の録音の知らせで次を止めうる。
   */
  useSubscription(RecordingInput, recording && input !== null ? { input } : null, {
    onData: ({ inputEnvelope }) => {
      if (inputEnvelope.__typename !== "StorageProblem") return;
      // 止めるのと行き違いで届いたか、止めきれずに残った録音の同じ知らせ。
      if (settlingRef.current || interrupted.current) return;
      interrupted.current = true;
      continuing.current = false;
      stop();
    },
  });

  /**
   * 止められる待ち。
   *
   * 一息に眠らない。 `continuing` が false になったら、そこで返す。
   * 一息に眠ると、やめても最大 `advanceMs` ぶん録り続けることになる。
   */
  const sleepWhileRunning = useCallback(async (ms: number) => {
    const step = 50;
    for (let left = ms; left > 0 && continuing.current; left -= step) {
      await new Promise((r) => setTimeout(r, Math.min(step, left)));
    }
  }, []);

  const recordOnce = useCallback(
    async (holdMs: number) => {
      const mine = await beginTake({ subbank });
      // 開けなかった（既に開こうとしていた）なら、確定させにいかない。
      if (mine === null) return null;
      await sleepWhileRunning(holdMs);
      // 本人が先に止めたなら、ここでは確定させない。
      if (takeSeq.current !== mine) return null;
      // 開いている途中でやめたか、画面を離れた。 始まった録音を開いたまま残さない。
      if (!continuing.current) cut.current = true;
      return settle();
    },
    [beginTake, settle, sleepWhileRunning, subbank],
  );

  /**
   * まだ録る行が残っているか。
   *
   * 枠を指しているときは、その枠の録る順で見る。 版全体の次の行で
   * 見ると、枠を録り終えても別の枠の行が残っている限り回り続け、
   * そのたびに `startTake` が `app.nothing_to_record` で断る。
   */
  const hasNextRow = useCallback(
    async () => (await readNext(lease, subbank)).next !== null,
    [lease, subbank],
  );

  /**
   * 連続収録（`REQ-9CQ937`）。
   *
   * 途中でやめたフレーズは、使わない回として残り、行は未収録のまま。 続きから再開できる。
   * フレーズの間もストリームは止めないので、プリロールは保たれる（`REQ-GDEXJ3`）。
   */
  const runContinuous = useCallback(async () => {
    continuing.current = true;
    setContinuous(true);
    let last: FinishedTake | null = null;
    try {
      while (continuing.current) {
        const more = await hasNextRow();
        if (!continuing.current || !more) break;
        /*
         * 始められなかったら、そこで抜ける。
         *
         * 回し続けない。 `recordOnce` が `null` を返すのは
         * 「開こうとしている最中」か「確定の途中」で、どちらも次の周でも
         * 同じままのことがある——**空回りのループになる。**
         */
        last = await recordOnce(advanceMs);
        if (last === null) break;
        // フレーズ間の間。声を出し終える時間を残す。
        await sleepWhileRunning(400);
      }
    } catch (e) {
      onError(e);
    } finally {
      continuing.current = false;
      setContinuous(false);
      // 途中だった回がどうなったかを、上書きして消さない。
      if (last?.validity !== "INTERRUPTED") onStatus("連続収録を止めました");
    }
  }, [advanceMs, hasNextRow, recordOnce, sleepWhileRunning, onError, onStatus]);

  /**
   * 連続収録をやめる。
   *
   * 録っている途中なら、その回は途中でやめた録音として確定する（`DEC-FEC43H`）。 確定させずに
   * 残すと、録音が開いたままになる。 普通に確定させると、途中で切れた発声が採用される。
   *
   * ここでは確定を頼まない。 待っている側（`recordOnce`）がすぐ起きて頼むので、両方で頼むと
   * 二重になる（`REQ-F5HF3B`）。 起きる前に「止める」が押されても、途中でやめた録音になる。
   *
   * 確定させている最中なら、その回はもう録り終えている。
   */
  const pauseContinuous = useCallback(() => {
    continuing.current = false;
    if (!settlingRef.current) cut.current = true;
  }, []);

  return {
    take,
    count,
    cancel,
    recording,
    settling,
    continuous,
    start,
    stop,
    retake,
    runContinuous,
    pauseContinuous,
  };
};
