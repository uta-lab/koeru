//! 実時間のスレッドで走るコードが、ロックも記録もファイルも待ちも書いていないことを
//! 確かめる（`REQ-9PAPR3`、`DEC-PN82FW`）。
//!
//! 確保と解放は `alloc_guard` が動かして数える。 あちらには、確保しないものが見えない。
//! 購読者の居ない `tracing` の event も、空いているロックも、0 と出る。 こちらはソースを読む。
//!
//! 見るのは、コールバックの関数の中身と、そこから呼ぶ3つのファイルの全部。 それより先の
//! 呼び先はたどらない。

#[path = "../../koeru-model/tests/purity/source.rs"]
mod source;

use std::path::Path;

use source::{product_lines, walk};

/// コールバックから呼ぶもの。 実時間の外でしか呼ばない関数も入っているが、分けて読まない。
const CALLED: [&str; 3] = ["ring.rs", "rt.rs", "stats.rs"];

/// 書いてはいけない語。 語の単位で見る。
const FORBIDDEN: [&str; 14] = [
    "tracing", "Mutex", "RwLock", "Condvar", "lock", "fs", "File", "io", "net", "process", "sleep",
    "await", "Command", "env",
];

/// `text` の `from` 行目からの、禁じた語。
fn forbidden(lines: &[String], from: usize) -> Vec<(usize, &'static str)> {
    let mut out = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        let code = line.split("//").next().unwrap_or_default();
        for word in code.split(|c: char| !c.is_alphanumeric() && c != '_') {
            if let Some(name) = FORBIDDEN.iter().find(|f| **f == word) {
                out.push((from + i, *name));
            }
        }
    }
    out
}

/// コールバックの関数の、始まりの行と中身。
///
/// OS へ渡す `extern "C" fn` と、その本体の `fn render(`。 束縛の宣言には中身が無い。
/// 閉じるのは、始まりと同じ字下げの `}`。 rustfmt が揃えている。
fn callbacks(text: &str) -> Vec<(usize, Vec<String>)> {
    let lines: Vec<String> = product_lines(text).collect();
    let mut out = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        let head = line.trim_start();
        let named = head.starts_with("fn render(") || head.starts_with("pub(super) fn render(");
        if !(head.starts_with("unsafe extern \"C\" fn ") || named) {
            continue;
        }
        let close = format!("{}}}", &line[..line.len() - head.len()]);
        let end = lines[i..]
            .iter()
            .position(|l| *l == close)
            .unwrap_or_else(|| panic!("{} 行目の関数が閉じていない", i + 1));
        out.push((i + 1, lines[i..=i + end].to_vec()));
    }
    out
}

#[test]
fn 実時間の経路がロックも記録もしない() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut found = Vec::new();
    let mut called = 0_usize;
    let mut bodies = 0_usize;
    walk(&src, &mut |path, text| {
        let name = path
            .strip_prefix(&src)
            .unwrap_or(path)
            .display()
            .to_string();
        let mut note = |hits: Vec<(usize, &str)>| {
            found.extend(
                hits.iter()
                    .map(|(line, word)| format!("{name}:{line}: {word}")),
            );
        };
        if CALLED.contains(&name.as_str()) {
            called += 1;
            note(forbidden(&product_lines(text).collect::<Vec<_>>(), 1));
        }
        for (line, body) in callbacks(text) {
            bodies += 1;
            note(forbidden(&body, line));
        }
    });
    assert_eq!(
        called,
        CALLED.len(),
        "コールバックから呼ぶファイルが見つからない"
    );
    // 録音・再生・デバイスの一覧・過負荷の4つと、再生の本体。
    assert!(bodies >= 5, "コールバックが {bodies} 個しか見つからない");
    assert!(
        found.is_empty(),
        "実時間の経路に書けないもの（`REQ-9PAPR3`）: {found:?}"
    );
}

/// 検査そのものを検査する（`DEC-60V7MK`）。 読み方が壊れると、上の検査は黙って通る。
#[test]
fn コールバックの中身だけを読む() {
    let src = "unsafe extern \"C\" {\n    fn outside();\n}\nunsafe extern \"C\" fn cb(\n    frames: u32,\n) -> i32 {\n    if frames == 0 {\n        tracing::warn!(\"x\"); // Mutex\n    }\n    0\n}\nfn open() { state.lock(); }\n";
    let found = callbacks(src);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].0, 4);
    assert_eq!(forbidden(&found[0].1, found[0].0), [(8, "tracing")]);
    for passes in ["let block = 1;", "self.blocked()", "ordering: Ordering"] {
        assert_eq!(forbidden(&[passes.to_owned()], 1), [], "{passes}");
    }
}
