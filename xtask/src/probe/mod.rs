//! 試験を走らせて件数を数えるもの（`DEC-60V7MK`）。
//!
//! [`model`] が Probe の定義・実行環境・実行結果の型（`ProbeDefinition` /
//! `ExecutionContext` / `Receipt`）を持ち、[`receipt`] が cargo と bun の
//! 試験 binary をそれらの型で走らせて、記録の登録と突き合わせる（X04）。
//! [`document`] が受領証の JSON の書き方と読み方を持つ（読むのは `portfolio`、D07c）。
//! [`reduction`] が登録そのものを前の版と比べる。
//! [`early_return`] が、前提を欠いて途中で抜ける試験を見つける。

mod document;
mod early_return;
mod model;
mod receipt;
mod reduction;

// D02（`verification`）が Receipt を EVID の候補にしてよいかを見るのに、型の名前を引く。
pub(crate) use document::parse as parse_receipt_document;
pub(crate) use model::{
    Environment, ExecutionContext, NotRunReason, ProbeDefinition, Receipt, Status,
};
// ほかの module で `Receipt` と `ProbeDefinition` を組み立てるのは試験だけ。
#[cfg(test)]
pub(crate) use model::{Counts, Prerequisites};
pub(crate) use receipt::{check_portfolio, registrations, test_receipt};
pub(crate) use reduction::check_reductions;
