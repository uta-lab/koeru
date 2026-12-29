//! `fsl-testgen` の Rust 用の生成先と、それが頼る実行時の契約（`DEC-PLT-066`）。
//!
//! 仕様にも製品にも依らない。 つなぐ側は [`Adapter`] を1つ書き、同じものを2つの経路で使う。
//!
//! - 生成した試験（[`suite`]）。 `cargo test` が走らせる
//! - `adapter-wire.v1` の相手方（[`wire`]）。 `fslc drive` が1手ずつ判定する
//!
//! [`drive`] は `fslc drive` の結果と、除いた場面の一覧を突き合わせる。
//! [`render`] は試験の生成で、`fsl-testgen-target-rust` が呼ぶ。
//! [`witness`] は生成の前に到達例を固定する。 `fsl-testgen-witness` が呼ぶ。

mod adapter;
pub mod drive;
mod json;
pub mod render;
pub mod suite;
pub mod wire;
pub mod witness;

pub use adapter::{Adapter, AdapterError, Object, Outcome, Rejection, Unwired};

/// 生成した時点の仕様の公開面。 [`wire`] が `hello` と照らす。
#[derive(Debug, Clone, Copy)]
pub struct Spec {
    pub name: &'static str,
    pub state: &'static [&'static str],
    pub actions: &'static [Action],
}

/// 仕様の公開 action と、その引数の名前。
#[derive(Debug, Clone, Copy)]
pub struct Action {
    pub name: &'static str,
    pub params: &'static [&'static str],
}
