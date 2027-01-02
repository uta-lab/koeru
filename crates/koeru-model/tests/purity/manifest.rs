//! `Cargo.toml` の読み方。 各 crate の `tests/purity.rs` が `#[path]` で読む。

/// `[dependencies]` と `[target.*.dependencies]` と `[build-dependencies]` に並んだ名前。
/// `[dev-dependencies]` は試験の中だけで使うので見ない。
///
/// `[dependencies.tauri]` と1つずつ表にした形も、`x = { package = "tauri" }` と別名にした
/// 形も、もとの名前で返す。 **どちらも素通りしていた。**
pub(crate) fn dependencies(manifest: &str) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    let mut inside = false;
    let mut table = false;
    for line in manifest.lines().map(str::trim) {
        if line.starts_with('[') {
            let header = line.trim_matches(['[', ']']);
            let (section, own) = split_header(header);
            inside = section.is_some();
            table = own.is_some();
            names.extend(own.map(str::to_owned));
            continue;
        }
        if !inside || line.is_empty() || line.starts_with('#') {
            continue;
        }
        let renamed = renamed_from(line);
        if table {
            if let (Some(name), Some(last)) = (renamed, names.last_mut()) {
                *last = name;
            }
            continue;
        }
        let key = line
            .split(['=', '.'])
            .next()
            .unwrap_or_default()
            .trim()
            .trim_matches('"');
        if !key.is_empty() {
            names.push(renamed.unwrap_or_else(|| key.to_owned()));
        }
    }
    names
}

/// 表の見出しが本体の依存なら、その節の名前と、1つだけの表ならその依存の名前。
fn split_header(header: &str) -> (Option<&str>, Option<&str>) {
    for section in ["dependencies", "build-dependencies"] {
        let rest = if let Some(rest) = header.strip_prefix(section) {
            rest
        } else if header.starts_with("target.")
            && let Some((_, rest)) = header.rsplit_once(&format!(".{section}"))
        {
            rest
        } else {
            continue;
        };
        match rest.strip_prefix('.') {
            Some(name) => return (Some(section), Some(name.trim_matches('"'))),
            None if rest.is_empty() => return (Some(section), None),
            None => {}
        }
    }
    (None, None)
}

/// `package = "…"` の中身。
fn renamed_from(line: &str) -> Option<String> {
    let at = line.find("package")?;
    let value = line[at + "package".len()..]
        .trim_start()
        .strip_prefix('=')?
        .trim_start()
        .strip_prefix('"')?;
    value.split('"').next().map(str::to_owned)
}
