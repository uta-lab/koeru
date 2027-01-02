//! 画面へ渡す型と呼び出し口が、Rust 側と一致していることを固定する。
//!
//! `ui/src/lib/bindings.gen.ts` は生成物で、正本は Rust 側の
//! コマンド定義（`DEC-91E294`）。手で直さない。
//!
//! 生成し直すのはここ。`cargo test -p koeru-app --test bindings` を走らせると
//! 書き出し、`--check`（CI）では差分があれば落ちる。

// Windows では走らせない。
//
// この試験は `koeru_app_lib::builder()` を呼ぶので、実行ファイルが Tauri の
// Windows ランタイムへリンクする。 それが読み込みの時点で解決できず、
// 試験の中身に入る前に STATUS_ENTRYPOINT_NOT_FOUND で落ちる。
//
// 生成物は OS で変わらない。 境界の enum はバックエンドから写さず
// `commands.rs` に定義してあり、書いていない OS 向けの構成でも同じものが出る
// （`RUSTFLAGS="--cfg koeru_force_unsupported_backend"` で確認できる）。
// macOS と Linux で走れば、drift は捕まる。
#![cfg(not(windows))]

use std::path::{Path, PathBuf};

use specta::datatype::{DataType, Fields};
use specta_typescript::Typescript;
use tauri_specta::{BuilderConfiguration, LanguageExt};

/// `Option` の欄を `x: T | null` で書き出す。
///
/// `specta_serde` は宣言が `Option` の欄を `x?: T | null` にする。 serde は欄が欠けていても
/// 受け付けるからで、builder に切る設定は無い。 境界の型は欄を省いて書かないので、
/// 書き出しの直前に `Option` の印を外し、画面には必須の欄として見せる。
struct RequiredOptions(Typescript);

impl LanguageExt for RequiredOptions {
    type Error = <Typescript as LanguageExt>::Error;

    fn export(self, cfg: &BuilderConfiguration, path: &Path) -> Result<(), Self::Error> {
        let mut cfg = cfg.clone();
        cfg.types.for_each_named_mut(|ndt| match ndt.ty.as_mut() {
            Some(DataType::Struct(s)) => require_options(&mut s.fields),
            Some(DataType::Enum(e)) => {
                for (_, variant) in &mut e.variants {
                    require_options(&mut variant.fields);
                }
            }
            _ => {}
        });
        self.0.export(&cfg, path)
    }
}

fn require_options(fields: &mut Fields) {
    if let Fields::Named(named) = fields {
        for (_, field) in &mut named.fields {
            field.attributes.remove("specta:nullable");
        }
    }
}

fn bindings_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("ui/src/lib/bindings.gen.ts")
}

/// 生成した TS を返す。書き出しはせず、文字列として取る。
fn generate() -> String {
    let dest = std::env::temp_dir().join(format!("koeru-bindings-{}.ts", std::process::id()));
    koeru_app_lib::builder()
        .export(RequiredOptions(Typescript::default()), &dest)
        .expect("bindings を生成できること");
    let out = std::fs::read_to_string(&dest).expect("生成した bindings を読めること");
    let _ = std::fs::remove_file(&dest);
    out
}

/// 生成物が最新であること。
///
/// 生成する道具の版を上げて `bindings.gen.ts` を作り直し忘れると、古いまま残る。
///
/// 落ちたら `KOERU_WRITE_BINDINGS=1 cargo test -p koeru-app --test bindings`。
#[test]
fn 画面のbindingsがrustと一致する() {
    let generated = generate();
    let path = bindings_path();
    // 移行の表（`meta/specs/application/README.md`）は、残るコマンドは無いと言う。
    assert!(
        !generated.contains("__TAURI_INVOKE"),
        "tauri-specta にコマンドがある。 新しい操作は GraphQL に置く（`DEC-NWRM7M`）"
    );

    if std::env::var_os("KOERU_WRITE_BINDINGS").is_some() {
        std::fs::write(&path, &generated).expect("bindings を書けること");
        return;
    }

    let current = std::fs::read_to_string(&path).unwrap_or_default();
    assert!(
        current == generated,
        "{} が古い。`KOERU_WRITE_BINDINGS=1 cargo test -p koeru-app --test bindings` で作り直す",
        path.display(),
    );
}
