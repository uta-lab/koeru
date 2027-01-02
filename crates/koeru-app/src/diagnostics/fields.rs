//! 記録に載せてよい欄の名前（`REQ-J62SV0`、`REQ-3QBQDJ`、`REQ-VJPVP3`、`REQ-DEEM8M`、`DEC-SX20K7`）。
//!
//! 数・寸法・列挙・ID だけ。 自由文を入れない。
//! 音源名・ファイルパス・歌詞・プロジェクト名が入ると、
//! 「非公開のまま完成できる」という製品の前提が崩れる。
//!
//! ソースがこの一覧に収まっていることは `tests/offline.rs` が見る。 端末内のログは、
//! 書くときにもう一度この一覧で落とす（[`super::LocalLog`]）。

/// 端末の外へ出してもよい名前。
pub const ALLOWED: &[&str] = &[
    // 失敗の記録（`DEC-F4THVT`）。 どれも `koeru-failure` の固定の語彙で、
    // `phase` も工程を指す固定の名前。画面から来た値を入れない。
    "code",
    "class",
    "outcome",
    "phase",
    // panic の場所（`super::panic`）。 KOERU か依存の crate のソースの位置で、
    // 組み立てた機械の絶対パスは落としてある。
    "panicked_at",
    // 背後の仕事の状態遷移（`koeru-runtime` の `jobs`、`DEC-BB77KC`）。
    // どれも固定の語彙か数値で、利用者の内容を載せない。 `job_id` は実行ごとに振る
    // ランダムな UUID で、素材にも本人にも結びつかない。 `lane` / `priority` /
    // `admission` / 遷移の `outcome` は固定の語、`queue_wait_ms` と `inflight_bytes`
    // は数。 入力の印（`BasedOn`）とまとめる鍵は載せない。
    "job_id",
    "priority",
    "lane",
    "queue_wait_ms",
    "inflight_bytes",
    "admission",
    // 検査が複数行の event と省略形を読めるようになって見つかったもの。
    // どれも件数・寸法・真偽・レート・OSStatus・固定の語彙で、本人のものではない。
    "attempt",
    "budget_ms",
    "bytes",
    // 試唱の待ち時間の区分（`latency::Case`）。固定の列挙。
    "case",
    "ch",
    "converting",
    "correlation",
    "device_rate_hz",
    "elapsed_ms",
    "entries",
    "got",
    "held",
    "held_ms",
    "lag_ms",
    "leaking",
    "master_rate_hz",
    "max_frames",
    "may_mix",
    "next_gain",
    "presamp",
    "rate",
    // リサンプラの識別子（`koeru_audio::resample::IDENTIFIER`）。定数。
    "resampler",
    "rms",
    "singable",
    "songs",
    "source_channel",
    "status",
    "subbanks",
    // 別の音源から移ったか（`Studio::open_project`）。 真偽だけ。
    "switching",
    "want",
    "want_ms",
    "added_at",
    // ここから下は、値そのものが本人のものではないもの。
    // 数・レート・固定の語彙で、識別にも復元にも使えない。
    "base_name",
    "ceil_hz",
    "cfg",
    "discontinuities",
    // 欠落の集計（`REQ-H70YXC`）。 件数だけで、位置や音源名は載せない。
    // 端末内のログが書けずに捨てた行の数も、この名前で書く。
    "dropped",
    "render_errors",
    "frame_period_ms",
    "from_ms",
    "gates",
    "guide_offset_frames",
    "method",
    // 録る順のモード（`REQ-H7KYYF`）。SongBankFirst か CoverageEfficiency の2語。
    "mode",
    "preroll_frames",
    // 方式プリセットの ID（`REQ-QSVF0D`）。同梱の固定語彙で、本人のものではない。
    "preset_id",
    // 書き出し方（`REQ-P17Y7Y`）。classic / openutau / both の3語しかない。
    "profile",
    "sample_rate_hz",
    "to_ms",
    // 自動移調の量（`REQ-111XHB`）。-12 のような半音の数。
    "semitones",
    // 収録音高の本数（`REQ-RBX08S`）。1 か 3 のような数で、音高そのものではない。
    "tones",
    // 録り直しで固定した左ブランクを当て直した件数と、当て直せずに絶対位置のまま
    // 写した件数（`DEC-RQXXA9`）。数だけ。
    "shifted",
    "absolute",
    "bundled",
    "columns",
    "count",
    "dim",
    // 特徴の次元数。40 のような数。モデルの形であって本人のものではない。
    "dither",
    "effects",
    // OS 側の効果の列挙結果（`REQ-BS19BB`）。固定の種別が並ぶだけ。
    "enc",
    // 書き出しの拡張子。固定の語彙。
    "ext",
    "files",
    "floor_hz",
    // 探索の下限（Hz）。話者音域から決まる数で、声そのものではない。
    "found",
    // 見つかった件数。数だけ。
    "frames",
    // ライブラリを置いたファイルシステムの種類（`storage::FsKind::as_str`、
    // `DEC-2Q60RX`）。固定の語彙で、置き場所そのものではない。
    "fs_kind",
    "id",
    "in_bank",
    "index",
    "kind",
    // スナップショットの契機。`realign` / `bulk_alias` などの固定語彙で、利用者の文字列ではない。
    "label",
    "len",
    "len_ms",
    "length_ms",
    "measured_at",
    "midi",
    "ms",
    "notes",
    // GraphQL の operation の名前（`koeru-graphql`）。 アプリに埋め込んだ一覧の固定の語で、
    // 変数も文書も載せない。
    "operation",
    "out_len",
    "per_row",
    "pixels",
    "rate_hz",
    "reason",
    // 打ち切りや失敗の理由。`as_str` / `kind()` が返す固定語に限る。
    // project の版（`DEC-N1VRYK`）。 単調に増える整数で、等しいかだけを比べる。
    // 音源名にも識別子にもならない。
    "revision",
    "ring_capacity",
    "rows",
    "seconds",
    "seq",
    "set",
    "take_id",
    "takes",
    "tone",
    "value",
];

/// 端末の中の記録にだけ載せてよい名前。
///
/// 本人や、本人が選んだ歌を見分ける手がかりになりうる。 外へ出す口は [`ALLOWED`] だけを通し、
/// ここの名前は落とす。
pub const LOCAL_ONLY: &[&str] = &[
    // OS が入力デバイスに付けた識別子。 機種や個体を指すことがある。
    "device",
    "device_id",
    // 録音リストの行の ID。 曲の選択から詰め直した行では、読み上げる文字列の指紋になる
    // （`koeru_model::reclist` の `packed_id`）。 候補の歌詞を持つ人なら照らし合わせられる。
    "row",
    "row_id",
];

/// 端末の中の記録に載せてよいか。
#[must_use]
pub fn allowed(name: &str) -> bool {
    ALLOWED.contains(&name) || LOCAL_ONLY.contains(&name)
}
