//! 同梱の Kaldi から組んだ C++ が、モデルを読んで特徴を出せるかを見る。
//!
//! # なぜ要るのか
//!
//! 他の試験は FFI を越えない。 `ledger` と `phoneme` と `model_dir` しか触らず、
//! 実音声ハーネスは環境変数が無いと静かに戻る。だから C++ の組み方が変わっても
//! 全部緑のまま通る。 開発ツールを Nix へ移したとき（`DEC-EPMMM5`）、cc ラッパが
//! triple の食い違いを警告したが、実害かどうかを他の試験では判定できなかった。
//!
//! # 何を見ていないか
//!
//! 精度は見ていない。 境界が全部ずれていても、ここは通る（`EVID-Q7BSV7`）。
//! 位置が合っているかは実音声で見る（`alignment_on_real_audio`）。

// Kaldi を組んでいる OS だけで走らせる。 書いていない OS では
// `mfa::MfaAligner::open` が常に `Unsupported` を返すので、閉じないと
// ubuntu と windows の試験が落ちる。 `mfa/mod.rs` と同じ cfg を使う。
#![cfg(all(target_os = "macos", not(koeru_force_unsupported_backend)))]

use koeru_align::mfa::{FRAME_SHIFT_MS, MODEL_SAMPLE_RATE_HZ, MfaAligner};

mod common;

#[test]
fn 組んだ_kaldi_がモデルを読んで特徴を出す() {
    // モデルは submodule ＋ LFS で入る（`DEC-M49HDJ`）。 無ければ落とす
    // ——戻ると「組んだ Kaldi が動く」を確かめないまま通る（`DEC-60V7MK`）。
    let dir = common::model_dir()
        .expect("MFA のモデルが無い。submodule と LFS を取り込む（setup-koeru）");
    let aligner = MfaAligner::open(&dir, "kaldi_build").expect("モデルを開ける");

    // 変換行列を読み違えると、ここが 13 や 39 になる
    // （`EVID-Q7BSV7` の「LDA+MLLT の 40 次」）。
    assert_eq!(
        aligner.feature_dim(),
        40,
        "特徴の次数が LDA+MLLT のものでない"
    );
    assert!(aligner.num_phones() > 0, "音素数が 0");

    // 1秒の正弦波。 中身は問わない——出る形と、有限であることだけを見る。
    let rate = MODEL_SAMPLE_RATE_HZ;
    let signal: Vec<f32> = (0..rate as usize)
        .map(|i| {
            let t = i as f32 / rate as f32;
            0.3 * (2.0 * std::f32::consts::PI * 440.0 * t).sin()
        })
        .collect();
    let (rows, features) = aligner.features(&signal, rate).expect("特徴が出る");

    let want_rows = (1000.0 / FRAME_SHIFT_MS) as usize;
    assert_eq!(rows, want_rows, "1秒から出るフレーム数が進み幅と合わない");
    assert_eq!(
        features.len(),
        rows * aligner.feature_dim(),
        "特徴の要素数が行数×次数でない"
    );
    // NaN が混ざると尤度が全部 NaN になり、境界が先頭へ寄る。
    assert!(
        features.iter().all(|x| x.is_finite()),
        "特徴に NaN か Inf がある"
    );
}

/// 子のプロセスで走っている印。 値は開こうとする置き場所。
const CHILD_MODEL_DIR: &str = "KOERU_TEST_KALDI_LOG_DIR";

/// Kaldi の文は標準エラーへ出ず、固定の文だけが `tracing` に残る（`REQ-J62SV0`）。
///
/// 標準エラーはプロセスに1つなので、自分をもう1つ起こして、その出力を丸ごと見る。
#[test]
fn 開けないモデルの置き場所は_標準エラーにも記録にも出ない() {
    match std::env::var_os(CHILD_MODEL_DIR) {
        Some(dir) => open_missing_model(std::path::Path::new(&dir)),
        None => assert_child_hides_model_dir(),
    }
}

/// 子のプロセスの側。
fn open_missing_model(dir: &std::path::Path) {
    tracing_subscriber::fmt()
        .with_max_level(tracing_subscriber::filter::LevelFilter::TRACE)
        .with_ansi(false)
        .with_writer(std::io::stdout)
        .init();
    let e = MfaAligner::open(dir, "kaldi_log").expect_err("無い場所は開けない");
    assert_eq!(koeru_failure::Failure::code(&e), "mfa.model");
}

/// 親のプロセスの側。
fn assert_child_hides_model_dir() {
    const PLANTED: &str = "koeru-planted-user-name";

    let dir = std::env::temp_dir().join(PLANTED).join("acoustic");
    assert!(!dir.exists(), "無いはずの場所がある");
    let child = std::process::Command::new(std::env::current_exe().expect("自分の場所が分かる"))
        .args([
            "--exact",
            "開けないモデルの置き場所は_標準エラーにも記録にも出ない",
            "--nocapture",
        ])
        .env(CHILD_MODEL_DIR, &dir)
        .output()
        .expect("自分をもう1つ起こせる");
    let out = String::from_utf8_lossy(&child.stdout);
    let err = String::from_utf8_lossy(&child.stderr);
    assert!(child.status.success(), "子が落ちた:\n{out}\n{err}");

    // 受け口を通ったこと。 これが無いと、何も走らなくても下が通る。
    assert!(
        out.contains("Kaldi が失敗を知らせた"),
        "失敗が `tracing` に残っていない:\n{out}"
    );
    for (name, text) in [("標準出力", &out), ("標準エラー", &err)] {
        assert!(!text.contains(PLANTED), "{name}に置き場所が出た:\n{text}");
        assert!(
            !text.contains("final.mdl"),
            "{name}に Kaldi の文が出た:\n{text}"
        );
    }
}
