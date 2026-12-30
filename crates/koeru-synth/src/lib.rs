//! KOERU の合成。
//!
//! WORLD を基礎とする（`DEC-YQHP7C`, `REQ-BDYV6W`, `REQ-MC94YV`, `REQ-YVQJ9D`）。
//! ニューラルボコーダへの置き換えは採らない——
//! 「あなたの声そのもの」が「生成された声」に変わる。
//!
//! 同梱する。 `vendor/world` に BSD-3-Clause のまま置き、LICENSE も残す（`REQ-YVQJ9D`）。
//! F0 推定だけ SwiftF0 に差し替える（`DEC-H0JJVA`）。
//!
//! UTAU 互換 resampler は自前で書く（`DEC-4T4ESC`）。`worldline` は
//! OpenUtau のコードで取れないため。仕様は `REQ-BP2GAA` が引数一式を定義済み。

pub mod f0;
pub mod phrase;
pub mod resampler;
pub mod world;
