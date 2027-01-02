//! panic を、場所だけにして記録する（`DEC-BNKG6C`）。

use super::LocalLog;

/// panic の標準の処理を置き換える。 起動のときに1回だけ呼ぶ。
///
/// 標準の処理は文をそのまま標準エラーへ出す。 `expect` の文には失敗の `Debug` が入り、
/// 音源名や置き場所を抱えていることがある。 文も backtrace も、どこにも出さない。
///
/// `cargo test` はここを通らないので、試験の失敗の文は消えない。
pub(super) fn install(log: LocalLog) {
    std::panic::set_hook(Box::new(move |info| {
        let at = info.location().map_or_else(
            || "unknown".to_owned(),
            |l| format!("{}:{}", source_name(l.file()), l.line()),
        );
        tracing::error!(panicked_at = %at, "panic した");
        // このまま process が落ちることがある。
        log.flush();
    }));
}

/// ソースのパスから、組み立てた機械の絶対パスを落とす。
///
/// KOERU の crate は workspace の根からの相対で入る。 依存の crate は cargo の置き場所からの
/// 絶対パスで、利用者名を含む。 知っている置き場所なら crate から下を残し、知らない
/// 絶対パスはファイル名だけにする。
#[must_use]
pub fn source_name(file: &str) -> String {
    let file = file.replace('\\', "/");
    // 置き場所の印と、そのあとに続く、捨てる段の数（索引の名前、版の hash など）。
    for (root, skip) in [
        ("/registry/src/", 1),
        ("/git/checkouts/", 2),
        ("/rustc/", 1),
        ("/rustlib/src/rust/", 0),
    ] {
        if let Some((_, rest)) = file.split_once(root)
            && let Some(kept) = rest.splitn(skip + 1, '/').nth(skip)
        {
            return kept.to_owned();
        }
    }
    let absolute = file.starts_with('/') || file.as_bytes().get(1) == Some(&b':');
    if absolute || file.split('/').any(|part| part == "..") {
        return file.rsplit('/').next().unwrap_or_default().to_owned();
    }
    file
}
