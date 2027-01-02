//! `cargo xtask check-design-links`
//!
//! 落とすのは、形の崩れ、消えたファイル、story の無い行き先、試作への対応、辿れない ID、
//! 注釈だけで足りる対応。 対応の無い story は落とさず、置き場所を並べる。

use std::collections::BTreeSet;

use super::CheckContext;
use crate::diagnostic::{Location, Report};
use crate::knowledge::{
    DESIGN_LINKS_PATH, DesignLink, DesignLinks, Id, IdForms, KnowledgeSnapshot, UI_DIR, id_tokens,
};
use crate::repo::RepoView;

/// 対応の行き先にできる種類。 判断に読む記録。
const ROOT_PREFIXES: &[&str] = &["REQ", "DEC", "HYP", "Q"];

/// 試作の置き場所（[`UI_DIR`] からの相対）。 main に残らないので、対応を持てない。
const EXPERIMENTS: &str = "src/experiments";

/// 画面の原本の置き場所。 1つ下の名前が、部品か画面1つ。
const ORIGINALS: &[&str] = &["src/screens", "src/components"];

const STORY: &str = ".story.tsx";

pub(crate) fn check_design_links(ctx: &CheckContext<'_>, rep: &mut Report) {
    check_view(&RepoView::working_tree(ctx.root), ctx.snapshot, rep);
}

fn check_view(view: &RepoView, snapshot: &KnowledgeSnapshot, rep: &mut Report) {
    let at = || Some(Location::new(DESIGN_LINKS_PATH, None));
    // 無いことを0件の緑にしない。
    let Some(design) = DesignLinks::load(view) else {
        rep.error_at(
            "design-links.missing",
            at(),
            format!("{DESIGN_LINKS_PATH} が無い"),
        );
        return;
    };
    for problem in &design.problems {
        rep.error_at(
            "design-links.form",
            at(),
            format!("{DESIGN_LINKS_PATH}: {problem}"),
        );
    }
    for link in &design.links {
        check_link(view, snapshot, link, rep);
    }
    note_unmapped(view, &design, rep);
    rep.note_code(
        "design-links.summary",
        format!("対応 {} 件", design.links.len()),
    );
}

fn check_link(view: &RepoView, snapshot: &KnowledgeSnapshot, link: &DesignLink, rep: &mut Report) {
    let path = link.path.as_str();
    let mut fail = |code: &'static str, message: String| {
        rep.error_at(
            code,
            Some(Location::new(DESIGN_LINKS_PATH, None)),
            format!("`{path}`: {message}"),
        );
    };
    if under(path, EXPERIMENTS) {
        fail(
            "design-links.experiment",
            "試作への対応は持たない。 試作は main へ入れない".to_owned(),
        );
        return;
    }
    let files = files_at(view, path);
    if files.is_empty() {
        fail("design-links.missing-file", "ファイルが無い".to_owned());
        return;
    }
    if !is_stable_target(view, path) {
        fail(
            "design-links.no-story",
            "画面の原本（story を持つ `src/screens` か `src/components`）でも、story でもない"
                .to_owned(),
        );
    }
    let cited = cited_in(view, &files);
    for root in &link.roots {
        let id = root
            .parse::<Id>()
            .ok()
            .filter(|id| ROOT_PREFIXES.contains(&id.prefix()));
        let Some(id) = id else {
            fail(
                "design-links.kind",
                format!("`{root}` は {} の ID ではない", ROOT_PREFIXES.join("・")),
            );
            continue;
        };
        if !snapshot.contains_id(&id) {
            fail("design-links.unknown-id", format!("`{root}` の記録が無い"));
        } else if cited.contains(root) {
            fail(
                "design-links.redundant",
                format!("`{root}` はファイルの注釈が引いている。 対応からは消す"),
            );
        }
    }
}

/// `path` が `dir` そのものか、その下か。
fn under(path: &str, dir: &str) -> bool {
    path.strip_prefix(dir)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

/// `path`（[`UI_DIR`] からの相対）のファイル。 ディレクトリなら下の全部。 無ければ空。
fn files_at(view: &RepoView, path: &str) -> Vec<String> {
    let full = format!("{UI_DIR}/{path}");
    if matches!(view.read(&full), Ok(Some(_))) {
        vec![full]
    } else {
        view.walk(&full)
    }
}

/// 行き先が、安定した story か、story を持つ原本か。
fn is_stable_target(view: &RepoView, path: &str) -> bool {
    if under(path, "src") && path.ends_with(STORY) {
        return true;
    }
    ORIGINALS.iter().any(|dir| {
        path.strip_prefix(dir)
            .and_then(|rest| rest.strip_prefix('/'))
            .and_then(|rest| rest.split('/').next())
            .is_some_and(|name| {
                files_at(view, &format!("{dir}/{name}"))
                    .iter()
                    .any(|f| f.ends_with(STORY))
            })
    })
}

/// `files` の本文が引いている ID。
fn cited_in(view: &RepoView, files: &[String]) -> BTreeSet<String> {
    view.read_many(files)
        .into_iter()
        .filter_map(|text| text.ok().flatten())
        .flat_map(|text| {
            text.lines()
                .flat_map(|line| id_tokens(line, IdForms::Both))
                .collect::<Vec<_>>()
        })
        .collect()
}

/// 注釈にも対応にも ID が無い story の置き場所を並べる。
fn note_unmapped(view: &RepoView, design: &DesignLinks, rep: &mut Report) {
    let src = format!("{UI_DIR}/src");
    let experiments = format!("{UI_DIR}/{EXPERIMENTS}/");
    let files: Vec<String> = view
        .walk(&src)
        .into_iter()
        .filter(|f| !f.starts_with(&experiments))
        .collect();
    let dirs: BTreeSet<&str> = files
        .iter()
        .filter(|f| f.ends_with(STORY))
        .filter_map(|f| f.rsplit_once('/').map(|(dir, _)| dir))
        .collect();
    let unmapped: Vec<&str> = dirs
        .into_iter()
        .filter(|dir| {
            let inside: Vec<String> = files.iter().filter(|f| under(f, dir)).cloned().collect();
            let linked = inside.iter().any(|f| design.roots_for(f).next().is_some());
            !linked
                && !cited_in(view, &inside)
                    .iter()
                    .filter_map(|id| id.parse::<Id>().ok())
                    .any(|id| ROOT_PREFIXES.contains(&id.prefix()))
        })
        .filter_map(|dir| dir.strip_prefix(UI_DIR).map(|d| d.trim_start_matches('/')))
        .collect();
    if !unmapped.is_empty() {
        rep.note_code(
            "design-links.unmapped",
            format!(
                "注釈にも対応にも ID が無い story の置き場所 {} 件: {}",
                unmapped.len(),
                unmapped.join(", ")
            ),
        );
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::path::Path;

    use super::*;
    use crate::diagnostic::Severity;
    use crate::knowledge::load_view;

    /// 引用のある部品と、引用の無い部品と、問いの記録1件。
    const BASE: &[(&str, &str)] = &[
        (
            "meta/knowledge/questions/Q-000000.toml",
            "schema = 'question'\nid = 'Q-000000'\ntitle = '問い'\nstatus = 'open'\n\
             owner = 'fixture'\nwhy_it_matters = '…'\nhow_to_close = '…'\n",
        ),
        (
            "meta/knowledge/questions/Q-123456.toml",
            "schema = 'question'\nid = 'Q-123456'\ntitle = '問い'\nstatus = 'open'\n\
             owner = 'fixture'\nwhy_it_matters = '…'\nhow_to_close = '…'\n",
        ),
        (
            "crates/koeru-app/ui/src/components/plain/index.tsx",
            "export const Plain = () => null;\n",
        ),
        (
            "crates/koeru-app/ui/src/components/plain/plain.story.tsx",
            "export default {};\n",
        ),
        (
            "crates/koeru-app/ui/src/components/cited/index.tsx",
            "// Q-123456\nexport const Cited = () => null;\n",
        ),
        (
            "crates/koeru-app/ui/src/components/cited/cited.story.tsx",
            "export default {};\n",
        ),
        ("crates/koeru-app/ui/src/lib/tool.ts", "export {};\n"),
        (
            "crates/koeru-app/ui/src/experiments/Q-000000/idea.story.tsx",
            "export default {};\n",
        ),
    ];

    fn run(links: Option<&str>) -> Report {
        let mut files: BTreeMap<String, String> = BASE
            .iter()
            .map(|(p, t)| ((*p).to_owned(), (*t).to_owned()))
            .collect();
        if let Some(links) = links {
            files.insert(DESIGN_LINKS_PATH.to_owned(), links.to_owned());
        }
        let view = RepoView::in_memory(Path::new("."), files);
        let mut loading = Report::default();
        let entries = load_view(&view, &mut loading);
        let (snapshot, _) = KnowledgeSnapshot::from_entries(&entries);
        let mut rep = Report::default();
        check_view(&view, &snapshot, &mut rep);
        rep
    }

    fn errors(links: &str) -> Vec<&'static str> {
        run(Some(links))
            .diagnostics()
            .iter()
            .filter(|d| d.severity == Severity::Error)
            .map(|d| d.code)
            .collect()
    }

    fn link(path: &str, root: &str) -> String {
        format!("schema = 'design-links'\n[[link]]\npath = '{path}'\nroots = ['{root}']\n")
    }

    #[test]
    fn 注釈の無い原本と_story_への対応は通る() {
        for path in [
            "src/components/plain",
            "src/components/plain/index.tsx",
            "src/components/plain/plain.story.tsx",
        ] {
            assert_eq!(
                errors(&link(path, "Q-000000")),
                Vec::<&str>::new(),
                "{path}"
            );
        }
    }

    #[test]
    fn 無い_id_と消えたファイルと試作は落とす() {
        assert_eq!(
            errors(&link("src/components/plain", "Q-ZZZZZZ")),
            ["design-links.unknown-id"]
        );
        assert_eq!(
            errors(&link("src/components/gone", "Q-000000")),
            ["design-links.missing-file"]
        );
        for path in ["src/experiments", "src/experiments/Q-000000/idea.story.tsx"] {
            assert_eq!(
                errors(&link(path, "Q-000000")),
                ["design-links.experiment"],
                "{path}"
            );
        }
    }

    #[test]
    fn story_の無い行き先と別の種類の_id_と写しは落とす() {
        assert_eq!(
            errors(&link("src/lib/tool.ts", "Q-000000")),
            ["design-links.no-story"]
        );
        assert_eq!(
            errors(&link("src/components/plain", "EVID-000000")),
            ["design-links.kind"]
        );
        assert_eq!(
            errors(&link("src/components/cited", "Q-123456")),
            ["design-links.redundant"]
        );
    }

    #[test]
    fn 形の崩れは黙って0件にしない() {
        assert_eq!(run(None).diagnostics()[0].code, "design-links.missing");
        for text in [
            "",
            "[[link]]\npath = 'src/components/plain'\nroots = ['Q-000000']\n",
            "schema = 'design-links'\n",
            "schema = 'design-links'\n[[links]]\npath = 'src/components/plain'\nroots = ['Q-000000']\n",
            "schema = 'design-links'\n[[link]]\npath = 'src/components/plain'\nroot = ['Q-000000']\n",
            "schema = 'design-links'\n[[link]]\npath = 'src/components/plain'\nroots = []\n",
            "schema = 'design-links'\n[[link]]\npath = '../ui/src/components/plain'\nroots = ['Q-000000']\n",
        ] {
            assert!(errors(text).contains(&"design-links.form"), "{text:?}");
        }
    }

    #[test]
    fn 対応も注釈も無い_story_は並べるだけで落とさない() {
        let rep = run(Some(&link("src/components/cited", "Q-000000")));
        assert!(rep.diagnostics().iter().any(|d| {
            d.severity == Severity::Note
                && d.code == "design-links.unmapped"
                && d.message.contains("src/components/plain")
                && !d.message.contains("src/components/cited")
        }));
    }
}
