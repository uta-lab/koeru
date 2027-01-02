//! KOERU の Application 層（`DEC-PN82FW`）。
//!
//! project の単一の書き手（[`ProjectRuntime::writer`]）と、一貫した読み
//! （[`ProjectRuntime::read`] が返す [`ProjectReadSession`]）を持つ。 永続化・
//! 回復・単一の書き手・一貫した読みがここの持ち分で、Tauri・GraphQL・callback の
//! 処理は持たない——それらは `koeru-app`（移行中）と、将来の `koeru-graphql` /
//! `koeru-desktop` が持つ（`DEC-PN82FW` の crate 表）。
//!
//! # T05 のどこにあたるか
//!
//! `docs/reports/architecture/03-task-dag.md` の T05
//! （`ProjectRuntime` / coherent read session）のうち、この crate（T05b-1）が
//! 持つのは:
//!
//! - [`ProjectLease`] — 開いた project への貸与。閉じて開き直すと別の値になり、
//!   同じ値を二度と振らない
//! - [`ProjectRuntime`] — 貸与・単一の書き手・読み手接続のプールを持つ。
//!   第二の `Studio` にはしない
//! - [`ProjectReadSession`] — 1つの版に固定した読みで、facet ごとに遅延解決する
//!   （`DEC-J1GMM7`）
//!
//! `koeru-app` の `Studio` は T05b-2 でこれ経由に繋ぎ直した。 開く・移る・閉じるが
//! 貸与を切り替え、台帳の書き込みはすべて [`ProjectRuntime::writer`] を通る。
//!
//! # T07 のどこにあたるか
//!
//! T07（`JobRuntime` / result admission / cancellation）のうち、この crate（T07a）が
//! 持つのは:
//!
//! - [`jobs::JobRuntime`] — lane ごとの有界の待ち・試行・取消・期限・バイト数の上限。
//!   エンジンを知らず、計算は closure で受け取る
//! - [`jobs::JobRuntime::publish`] — 結果の受理の線形化点。 台帳へ書くのは
//!   呼び出し側の `admit` が [`ProjectRuntime::writer`] を取るところだけ
//!
//! `workers.rs` の置き換えと `Studio` への接続は T07b-2。 判断は `DEC-BB77KC`。
//!
//! # T08 のどこにあたるか
//!
//! 曲の取り込み（T08d）は [`importing`]。 [`importing::prepare`] が何も書かずに読み、
//! [`importing::commit`] が原文と一緒に1回の短い書き手のトランザクションで確定する。
//! 判断は `DEC-BGMMZ0`。
//!
//! 書き出しのファイル入出力（T08e-3）は [`exporting`]。 仮の名前に書いて読み戻し、最終名へ移す。
//! 台帳に記録するまでは確定せず、途中で落ちたら書き出す前に戻る。
//!
//! 音声の入出力は [`audio`] が口と値を持ち、デバイスに触る処理は実装の側にある。
//!
//! 配布に出す値と配布物は [`distribution`]。 書き出せるかと書き出しの計画は WAV を読み、アライナの
//! 規約も要るので、口（[`distribution::export::ExportHost`]）だけをここに置く。
//!
//! 音源一式の複製と戻しは [`backup`]。 版を切り替える前に人が走らせる道具で、画面からは呼ばない。
//!
//! `editor`（T13 で既存契約の移行を検証。M6新機能は別計画）の facet はまだここに無い。

pub mod application;
pub mod audio;
pub mod backup;
pub mod catalog;
pub mod distribution;
pub mod editing;
pub mod error;
pub mod exporting;
pub mod feed;
pub mod host;
pub mod importing;
pub mod jobs;
pub mod lease;
pub mod library;
pub mod opening;
pub mod privacy;
pub mod recording;
pub mod repertoire;
pub mod review;
pub mod runtime;
pub mod session;
pub mod settings;
pub mod subbank;
pub mod time;
pub mod voice;

pub use error::RuntimeError;
/// 確定を伴う意図の識別子。 台帳に書くものも書かないもの（[`privacy`]）も同じ型で受ける。
pub use koeru_core::db::OperationId;
pub use lease::ProjectLease;
pub use runtime::{ProjectRuntime, WriterGuard};
pub use session::{
    MaterialsFacet, ProjectReadSession, RecordingFacet, RepertoireFacet, RepertoireSong,
    ReviewFacet,
};
