//! 実装を仕様の action と状態に見せる口。

use std::fmt;

use serde_json::{Map, Value};

/// 引数と状態。 値の表し方は `testgen-input.v1` に従う（`Map` の鍵は文字列、`none` は `null`）。
pub type Object = Map<String, Value>;

/// 実装を仕様の言葉で動かす口。
///
/// 受理と拒否は実装に決めさせる。 仕様の guard をここへ書き写すと、実装がずれても試験が通る。
pub trait Adapter {
    /// 仕様の初期状態にする。 何度でも呼ばれる。
    ///
    /// # Errors
    ///
    /// 実装を初期状態にできないとき。
    fn reset(&mut self) -> Result<(), AdapterError>;

    /// action を1つ実行する。
    ///
    /// # Errors
    ///
    /// 受理とも拒否とも言えないとき。 実装が断ったのは [`Outcome::Rejected`] で返す。
    fn step(&mut self, action: &str, params: &Object) -> Result<Outcome, AdapterError>;

    /// 仕様の状態の欄を、過不足なく返す。
    ///
    /// # Errors
    ///
    /// 実装の状態を読めないとき。
    fn observe(&mut self) -> Result<Object, AdapterError>;
}

/// 1手の結果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Accepted,
    /// 実装が断った。 理由の種類が分からなければ `None`。
    Rejected(Option<Rejection>),
}

/// 断った理由の種類。 `adapter-wire.v1` の6つで閉じている。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rejection {
    RequiresFailed,
    PartialOp,
    TypeBound,
    Invariant,
    Trans,
    Ensures,
}

impl Rejection {
    /// 契約に出てくる綴り。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::RequiresFailed => "requires_failed",
            Self::PartialOp => "partial_op",
            Self::TypeBound => "type_bound",
            Self::Invariant => "invariant",
            Self::Trans => "trans",
            Self::Ensures => "ensures",
        }
    }
}

impl fmt::Display for Rejection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// アダプタが答えを出せなかった。 実装の拒否ではない。
///
/// 値は文言に差し込まず欄で持つ（`DEC-PLT-038`）。 試験の出力には [`Self::report`] を使う。
#[derive(Debug, Clone, thiserror::Error)]
#[error("アダプタが答えを出せない")]
pub struct AdapterError {
    at: &'static str,
    detail: Option<String>,
}

impl AdapterError {
    #[must_use]
    pub const fn new(at: &'static str) -> Self {
        Self { at, detail: None }
    }

    /// 元の失敗を添える。
    pub fn caused(at: &'static str, cause: &impl fmt::Debug) -> Self {
        Self {
            at,
            detail: Some(format!("{cause:?}")),
        }
    }

    /// 何をしていて何が起きたか。 試験の失敗と wire の `error` に載せる文。
    #[must_use]
    pub fn report(&self) -> String {
        match &self.detail {
            None => self.at.to_owned(),
            Some(detail) => format!("{}: {detail}", self.at),
        }
    }
}

/// まだ何にもつないでいないアダプタ。 すべての口が失敗する。
///
/// 生成した直後の試験はこれにつながっている。 通ってしまうと、実装を一度も呼ばない試験が
/// 緑になる。
#[derive(Debug, Clone, Copy, Default)]
pub struct Unwired;

impl Unwired {
    fn error() -> AdapterError {
        AdapterError::new("アダプタがつながっていない（adapter not wired）")
    }
}

impl Adapter for Unwired {
    fn reset(&mut self) -> Result<(), AdapterError> {
        Err(Self::error())
    }

    fn step(&mut self, _action: &str, _params: &Object) -> Result<Outcome, AdapterError> {
        Err(Self::error())
    }

    fn observe(&mut self) -> Result<Object, AdapterError> {
        Err(Self::error())
    }
}
