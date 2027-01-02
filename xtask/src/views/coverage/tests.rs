//! D07b の Requirement Coverage の試験。 fixture の ID は、このファイルの中では領域を小文字の
//! `fix` で書く（`check-references` が拾わない綴り）。 読ませるときに [`up`] で大文字に直す。
//! 実在する meta を読ませる試験が最後に1本ある。

use std::collections::BTreeMap;
use std::path::Path;

use super::*;
use crate::knowledge::design::Design;
use crate::repo::RepoView;

const REQUIREMENTS: &str = "schema = 'requirement-set'
domain = 'fix'
prefix = 'TR-fix'

[[requirement]]
id = 'TR-fix-01'
title = '全部覆われている'
confidence = 'Fact'
statement = '本文'
formalized_as = ['REQ-fix-001']

[[requirement]]
id = 'TR-fix-02'
title = '採用していない部品にしか結びつかない'
confidence = 'Fact'
statement = '本文'

[[requirement]]
id = 'TR-fix-03'
title = 'Probe だけ'
confidence = 'Fact'
statement = '本文'

[[requirement]]
id = 'TR-fix-04'
title = '形式だけ'
confidence = 'Fact'
statement = '本文'
formalized_as = ['FB-fix-001']

[[requirement]]
id = 'TR-fix-05'
title = '外部部品は要らないと宣言している。 何も覆っていない'
confidence = 'Fact'
statement = '本文'
needs_component = false

[[requirement]]
id = 'TR-fix-06'
title = '何も覆っていない'
confidence = 'Fact'
statement = '本文'
";

const COMPONENTS: &str = "schema = 'component-ledger'

[[component]]
id = 'CMP-fix-001'
name = '採用'
purpose = '用途'
license = 'MIT'
status = '採用'
decided_by = 'DEC-fix-001'
domains = ['fix']
supports_requirements = ['TR-fix-01']

[[component]]
id = 'CMP-fix-002'
name = '不適'
purpose = '用途'
license = 'GPL'
status = '不適'
decided_by = 'DEC-fix-001'
domains = ['fix']
supports_requirements = ['TR-fix-02']

[[component]]
id = 'CMP-fix-003'
name = '採用候補'
purpose = '用途'
license = 'MIT'
status = '採用候補'
domains = ['fix']
supports_requirements = ['TR-fix-02']
";

const DECISION: &str = "schema = 'decision'
id = 'DEC-fix-001'
title = '採否'
status = 'accepted'
owner = 'x'
options = ['a']
selected = 'a'
rationale = '理由'
review_triggers = ['t']
";

const EVIDENCE: &str = "schema = 'evidence'
id = 'EVID-fix-001'
title = '調査'
kind = 'measurement'
source = '出典'
provenance = '出どころ'
confidence = 'Fact'
supports_requirements = ['TR-fix-02']
";

const SUITES: &str = "schema = 'test-portfolio'

[[suite]]
id = 'SUITE-fix-001'
title = '試験1'
runner = 'cargo'
package = 'xtask'
target = 'lib'
platforms = ['macos']
min_cases = 1
contracts = ['TR-fix-01', 'TR-fix-03', 'DEC-fix-001']
";

const FSL: &str = "model Fix {
  @requirement(\"REQ-fix-001\", \"本文\")
  forbidden FB-fix-001 \"禁止\"
}
";

const COMPONENTS_PATH: &str = "meta/evidence/components.toml";
const CODE_PATH: &str = "crates/x/src/a.rs";

/// 領域を大文字に直す。
fn up(text: &str) -> String {
    text.replace("-fix", "-FIX")
}

fn files() -> BTreeMap<String, String> {
    [
        ("meta/requirements/fix.toml", REQUIREMENTS),
        (COMPONENTS_PATH, COMPONENTS),
        ("meta/evidence/EVID-fix-001.toml", EVIDENCE),
        ("meta/decisions/DEC-fix-001.toml", DECISION),
        ("meta/suites/cargo.toml", SUITES),
        ("specs/fix.fsl", FSL),
        (CODE_PATH, "// `TR-fix-01` を守る。\n"),
    ]
    .into_iter()
    .map(|(p, b)| (up(p), up(b)))
    .collect()
}

fn coverage_of(files: &BTreeMap<String, String>) -> Coverage {
    let view = RepoView::in_memory(Path::new("/fixture"), files.clone());
    let design = Design::load(&view);
    Coverage::build(&view, &design, &design.graph())
}

fn id(raw: &str) -> Id {
    up(raw).parse().expect("ID の形")
}

fn ids(raws: &[&str]) -> Vec<NodeKey> {
    raws.iter().map(|r| NodeKey::Object(id(r))).collect()
}

fn sources(rels: &[&str]) -> Vec<NodeKey> {
    rels.iter()
        .map(|rel| NodeKey::Locator {
            kind: "source",
            value: (*rel).to_owned(),
        })
        .collect()
}

fn row<'a>(coverage: &'a Coverage, raw: &str) -> &'a RequirementCoverage {
    let wanted = id(raw);
    coverage
        .requirements
        .iter()
        .find(|r| r.requirement == wanted)
        .expect("要件")
}

#[test]
fn 製品のコードの引用だけが_implements_に数えられる() {
    let mut f = files();
    for (rel, text) in [
        ("crates/x/src/b.rs", "/// `TR-fix-06` の上限。\nfn b() {}\n"),
        // 試験の後ろに続く本体も読む。
        (
            "crates/x/src/c.rs",
            "#[cfg(test)]\nmod tests {\n    // TR-fix-05\n}\n\n// TR-fix-06\n",
        ),
        (
            "crates/x/ui/src/card.tsx",
            "{/* 描き方\n   `TR-fix-06` */}\n",
        ),
        // ここから下は数えない。
        ("crates/x/build.rs", "// TR-fix-05\n"),
        ("crates/x/tests/it.rs", "// TR-fix-05\n"),
        // 試験だけの module は、宣言の側からしか分からない。
        ("crates/x/src/lib.rs", "#[cfg(test)]\nmod guard;\nmod a;\n"),
        ("crates/x/src/guard.rs", "// TR-fix-05\n"),
        ("crates/x/src/guard/inner.rs", "// TR-fix-05\n"),
        ("crates/x/ui/src/card.story.tsx", "// TR-fix-05\n"),
        ("crates/x/README.md", "`TR-fix-05`\n"),
        ("xtask/src/a.rs", "// TR-fix-05\n"),
        ("docs/a.md", "`TR-fix-05`\n"),
    ] {
        f.insert(rel.to_owned(), up(text));
    }
    let coverage = coverage_of(&f);
    assert_eq!(
        row(&coverage, "TR-fix-06").implements.by,
        sources(&[
            "crates/x/src/b.rs",
            "crates/x/src/c.rs",
            "crates/x/ui/src/card.tsx"
        ])
    );
    assert!(!row(&coverage, "TR-fix-05").implements.is_covered());
}

#[test]
fn 引用を1つ消すと_その要件だけが_implements_から外れる() {
    let two = "// TR-fix-01\n// TR-fix-06\n";
    let with = |text: &str| {
        let mut f = files();
        f.insert(CODE_PATH.to_owned(), up(text));
        coverage_of(&f)
    };
    assert_eq!(with(two).summary().implemented, 2);
    let after = with(&two.replace("TR-fix-06", ""));
    assert_eq!(after.summary().implemented, 1);
    assert!(row(&after, "TR-fix-01").implements.is_covered());
    assert!(!row(&after, "TR-fix-06").implements.is_covered());
}

/// 台帳の採用行は、あっても無くても数を変えない。
#[test]
fn 部品の台帳は_implements_を変えない() {
    let adopted = COMPONENTS.replace("status = '採用候補'", "status = '採用'");
    let mut f = files();
    f.insert(COMPONENTS_PATH.to_owned(), up(&adopted));
    let with = coverage_of(&f);
    f.remove(COMPONENTS_PATH);
    assert_eq!(with, coverage_of(&f));
    assert_eq!(with.summary().implemented, 1);
}

#[test]
fn formalizes_implements_targets_は別々に出る() {
    let coverage = coverage_of(&files());
    let all = row(&coverage, "TR-fix-01");
    assert_eq!(all.formalizes.by, ids(&["REQ-fix-001"]));
    assert_eq!(all.implements.by, sources(&[CODE_PATH]));
    assert_eq!(all.targets.by, ids(&["SUITE-fix-001"]));

    // どれか1つだけ覆っている要件は、ほかの関係を覆っているようには見えない。
    let probe_only = row(&coverage, "TR-fix-03");
    assert!(!probe_only.formalizes.is_covered());
    assert!(!probe_only.implements.is_covered());
    assert_eq!(probe_only.targets.by, ids(&["SUITE-fix-001"]));

    let formal_only = row(&coverage, "TR-fix-04");
    assert_eq!(formal_only.formalizes.by, ids(&["FB-fix-001"]));
    assert!(!formal_only.implements.is_covered());
    assert!(!formal_only.targets.is_covered());
    assert!(!formal_only.is_uncovered());
}

#[test]
fn formalizes_は一部の被覆として出る() {
    let coverage = coverage_of(&files());
    let all = row(&coverage, "TR-fix-01");
    assert_eq!(all.formalizes.relation, "formalizes");
    assert!(all.formalizes.partial);
    assert_eq!(all.implements.relation, "implements");
    assert!(!all.implements.partial);
    assert_eq!(all.targets.relation, "targets");
    assert!(!all.targets.partial);
}

#[test]
fn 外部部品が要らないという宣言は被覆を変えない() {
    let coverage = coverage_of(&files());
    // `needs_component = false` でも、書いていなくても、何も覆っていなければ同じ。
    for raw in ["TR-fix-05", "TR-fix-06"] {
        let r = row(&coverage, raw);
        assert!(r.is_uncovered(), "{raw}");
    }
}

#[test]
fn 件数は関係ごとに数える() {
    let summary = coverage_of(&files()).summary();
    assert_eq!(
        summary,
        CoverageSummary {
            requirements: 6,
            formalized: 2,
            implemented: 1,
            targeted: 2,
            uncovered: 3,
            unimplemented: 0,
        }
    );
}

#[test]
fn 何も覆われていない要件だけの_repository() {
    let mut f = files();
    for path in [
        COMPONENTS_PATH,
        "meta/evidence/EVID-fix-001.toml",
        "meta/decisions/DEC-fix-001.toml",
        "meta/suites/cargo.toml",
        "specs/fix.fsl",
        CODE_PATH,
    ] {
        f.remove(&up(path)).expect("fixture にある");
    }
    // `formalized_as` も外す。 指す先の FSL が無い。
    f.insert(
        "meta/requirements/fix.toml".to_owned(),
        up(&REQUIREMENTS
            .replace("formalized_as = ['REQ-fix-001']\n", "")
            .replace("formalized_as = ['FB-fix-001']\n", "")),
    );
    let coverage = coverage_of(&f);
    assert_eq!(coverage.requirements.len(), 6);
    assert!(coverage.requirements.iter().all(|r| r.is_uncovered()));
    let summary = coverage.summary();
    assert_eq!(
        (
            summary.formalized,
            summary.implemented,
            summary.targeted,
            summary.uncovered
        ),
        (0, 0, 0, 6)
    );
}

#[test]
fn 要件が無ければ空() {
    let coverage = coverage_of(&BTreeMap::new());
    assert!(coverage.requirements.is_empty());
    assert_eq!(coverage.summary().uncovered, 0);
}

#[test]
fn 上限の要件も要件として並び_確かめる_probe_を持てる() {
    let budget = "schema = 'budget'
id = 'BUDGET-fix-001'
title = '予算'
limit = 1500
unit = 'MB'
scope = '条件'
";
    let suites = SUITES.replace(
        "contracts = ['TR-fix-01', 'TR-fix-03', 'DEC-fix-001']",
        "contracts = ['BUDGET-fix-001']",
    );
    let mut f = files();
    f.insert(up("meta/budgets/BUDGET-fix-001.toml"), up(budget));
    f.insert("meta/suites/cargo.toml".to_owned(), up(&suites));
    let coverage = coverage_of(&f);
    let r = row(&coverage, "BUDGET-fix-001");
    assert_eq!(r.title.as_deref(), Some("予算"));
    assert_eq!(r.targets.by, ids(&["SUITE-fix-001"]));
}

/// 試験が FSL の contract を `targets` で指しても、要件の `targets` の数は変わらない。
/// この軸が数えるのは、要件へ張られた edge だけ（`DEC-FDA2XB` の5を D02 で決めたとき）。
#[test]
fn contract_への_targets_は要件の_targets_の数を変えない() {
    let with_contracts = |contracts: &str| {
        let mut f = files();
        f.insert(
            "meta/suites/cargo.toml".to_owned(),
            up(&SUITES.replace(
                "contracts = ['TR-fix-01', 'TR-fix-03', 'DEC-fix-001']",
                &format!("contracts = {contracts}"),
            )),
        );
        coverage_of(&f)
    };
    let without = with_contracts("['TR-fix-01']");
    let with = with_contracts("['TR-fix-01', 'REQ-fix-001', 'FB-fix-001']");
    assert_eq!(with.summary(), without.summary());
    assert_eq!(with.requirements, without.requirements);
    assert_eq!(row(&with, "TR-fix-01").targets.by, ids(&["SUITE-fix-001"]));
}

/// 実在する meta を読ませる。 全要件が1行ずつ載り、graph から読む関係の件数は edge と一致する。
#[test]
fn 実在する_meta_の全要件が_view_を通る() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("リポジトリの根");
    let view = RepoView::working_tree(root);
    let design = Design::load(&view);
    assert_eq!(design.audit(), Vec::new());
    let graph = design.graph();
    let coverage = Coverage::build(&view, &design, &graph);

    // 種類が要件の node が1件も落ちず、重複もしない。
    let mut expected: Vec<Id> = graph
        .nodes()
        .filter(|n| Kind::of(n) == Some(Kind::Requirement))
        .filter_map(|n| match &n.key {
            NodeKey::Object(id) => Some(id.clone()),
            NodeKey::Locator { .. } => None,
        })
        .collect();
    expected.sort();
    let listed: Vec<Id> = coverage
        .requirements
        .iter()
        .map(|r| r.requirement.clone())
        .collect();
    assert!(!listed.is_empty());
    assert_eq!(listed, expected);

    // 関係ごとの被覆の総数が、graph の edge の数と一致する。 要件が受ける edge は、
    // 要件でない相手へ張る関係を除いて取りこぼさない。
    let edges = |name: &str| {
        graph
            .all_relations()
            .filter(|r| {
                r.name == name && graph.node(&r.to).and_then(Kind::of) == Some(Kind::Requirement)
            })
            .count()
    };
    let counted = |axis: fn(&RequirementCoverage) -> &Axis| {
        coverage
            .requirements
            .iter()
            .map(|r| axis(r).by.len())
            .sum::<usize>()
    };
    assert_eq!(counted(|r| &r.formalizes), edges("formalizes"));
    assert_eq!(counted(|r| &r.targets), edges("targets"));
    // 実在する要件には、形式にされているものも、コードが引くものも、確かめる Probe を持つものもある。
    let summary = coverage.summary();
    assert!(summary.formalized > 0 && summary.implemented > 0 && summary.targeted > 0);
    assert_eq!(summary.requirements, expected.len());
}
