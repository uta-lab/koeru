//! 画面が、廃止にした欄を新しく選ばないことを見る（`DEC-NWRM7M`）。
//!
//! 契約から欄を消せるのは、選ぶ operation が無くなってから。 いま選んでいる欄を並べ、
//! 増えたら落とす。 減ったら一覧からも消す。

use std::collections::BTreeSet;

use apollo_compiler::executable::{Selection, SelectionSet};
use apollo_compiler::validation::Valid;
use apollo_compiler::{ExecutableDocument, Schema};

use crate::coordinates::{parse, parse_dir};
use crate::documents::documents;
use crate::{SMALL, crate_dir};

/// 画面がまだ選んでいる、廃止にした欄。
const STILL_SELECTED: [&str; 4] = [
    "DistributionSettings.distributionName",
    "DistributionSettings.version",
    "Project.method",
    "ProjectSummary.method",
];

fn collect(set: &SelectionSet, out: &mut BTreeSet<String>) {
    for selection in &set.selections {
        match selection {
            Selection::Field(field) => {
                if field.definition.directives.has("deprecated") {
                    out.insert(format!("{}.{}", set.ty, field.name));
                }
                collect(&field.selection_set, out);
            }
            Selection::InlineFragment(inline) => collect(&inline.selection_set, out),
            // fragment の中身は、定義の側で読む。
            Selection::FragmentSpread(_) => {}
        }
    }
}

fn deprecated(schema: &Valid<Schema>, text: &str) -> BTreeSet<String> {
    let document = ExecutableDocument::parse_and_validate(schema, text, "operation.graphql")
        .unwrap_or_else(|e| panic!("operation が契約で通らない: {e}"));
    let mut out = BTreeSet::new();
    for operation in document.operations.iter() {
        collect(&operation.selection_set, &mut out);
    }
    for fragment in document.fragments.values() {
        collect(&fragment.selection_set, &mut out);
    }
    out
}

#[test]
fn 画面が廃止した欄を新しく選ばない() {
    let schema = parse_dir(&crate_dir().join("../../meta/specs/application/schema"));
    let found: BTreeSet<String> = documents()
        .values()
        .flat_map(|text| deprecated(&schema, text))
        .collect();
    let known: BTreeSet<String> = STILL_SELECTED.map(str::to_owned).into();
    let added: Vec<&String> = found.difference(&known).collect();
    assert!(
        added.is_empty(),
        "廃止にした欄を新しく選んでいる: {added:?}"
    );
    let gone: Vec<&String> = known.difference(&found).collect();
    assert!(
        gone.is_empty(),
        "もう選んでいない欄が一覧に残っている: {gone:?}"
    );
}

/// 検査そのものの検査（`DEC-60V7MK`）。
#[test]
fn 廃止した欄を_fragment_の中からも拾う() {
    let schema = parse(&SMALL.replace(
        "lastSentAt: String",
        "lastSentAt: String @deprecated(reason: \"x\")",
    ));
    for text in [
        "query Q { privacy { at: lastSentAt } }",
        "query Q { privacy { ...F } } fragment F on Settings { lastSentAt }",
        "query Q { privacy { ... on Settings { lastSentAt } } }",
    ] {
        assert_eq!(
            deprecated(&schema, text).into_iter().collect::<Vec<_>>(),
            ["Settings.lastSentAt"],
            "{text}"
        );
    }
    assert!(deprecated(&schema, "query Q { privacy { usage } }").is_empty());
}
