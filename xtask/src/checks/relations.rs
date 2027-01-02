//! `check-meta` の一部: 目標の語彙（`knowledge::design`）で書いた関係。
//!
//! - 両側に書く関係（`DEC-GR0QPN` の写し方の4）が、両側で一致しているか。 `superseded_by` は
//!   `meta` の置き換えの検査が見る
//! - 欄の行き先が実在し、その関係が許す種類か。 旧い欄の一部は `legacy_registry` の一覧で
//!   見ているので、そこに無い欄だけを引く
//! - 欄を閉じた schema が、知らない欄を持っていないか。 表の配列の行（`[[allocations]]` など）も見る

use std::collections::{BTreeMap, BTreeSet};

use super::legacy_registry::{FSL_FIELDS, META_FIELDS, REQUIREMENT_FIELDS};
use crate::diagnostic::{Location, Report};
use crate::knowledge::design::{Design, Ends, Field, Kind, Role, RowSpec, SCHEMAS, relation};
use crate::knowledge::{
    Fields, Id, IdForms, KnowledgeSnapshot, Record, id_tokens, is_one_per_file,
};

/// `check-meta` のほかの検査が行き先を見ている欄。
const CHECKED_ELSEWHERE: &[&str] = &[
    "depends_on",
    "formalized_as",
    // `verification` が見る。
    "supporting_evidence",
    "contradicting_evidence",
    "assesses",
];

/// 読み口の無い関係の欄。 欄を閉じていない schema と収集ファイルの直下では、知らない欄として
/// 落ちないので、名指しで落とす。
const RETIRED_FIELDS: &[&str] = &[
    "affects_budgets",
    "affects_components",
    "affects_targets",
    "budgets",
    "derives_from",
    "derives_from_requirements",
    "source_requirements",
    "source_targets",
];

/// 行き先の記録が、もう無くてよい欄。 取り除いた技術要件だけを書く（[`names_requirement`]）。
const TO_REMOVED: &str = "removes_requirements";

/// 技術要件の ID の形か。 今の形の `REQ` は FSL の要求で、技術要件ではない。
fn names_requirement(raw: &str) -> bool {
    raw.parse::<Id>()
        .is_ok_and(|id| id.prefix() == "TR" || (id.prefix() == "REQ" && id.is_target()))
}

/// locator を書く欄か。 PR やパスのほかに記録の ID も書けるので、ID のときだけ行き先を見る。
fn is_locator(r: &Record, field: &Field) -> bool {
    matches!(field.role, Role::Locator(_))
        || (r.schema() == "evidence" && field.name == "derived_from")
}

/// 値の全体が、1つの記録の ID か。
fn is_id(raw: &str) -> bool {
    id_tokens(raw, IdForms::Both) == [raw]
}

/// 欄の値。 1つだけの文字列も一覧として読む。
fn values(r: &Record, field: &str) -> Vec<String> {
    let many = r.strs(field);
    if many.is_empty() {
        r.str(field).map(str::to_owned).into_iter().collect()
    } else {
        many
    }
}

fn at(r: &Record) -> Option<Location> {
    Some(Location::new(r.provenance().path(), r.provenance().line()))
}

pub(super) fn check_relations(
    snapshot: &KnowledgeSnapshot,
    design: &Design,
    renumbered: bool,
    rep: &mut Report,
) {
    check_targets(snapshot, design, rep);
    check_unknown_fields(snapshot, rep);
    check_mirrors(snapshot, renumbered, rep);
}

/// 欄の行き先が実在し、種類が関係に合うか。
fn check_targets(snapshot: &KnowledgeSnapshot, design: &Design, rep: &mut Report) {
    let kinds: BTreeMap<&str, Kind> = design
        .objects()
        .map(|o| (o.id().as_str(), o.kind()))
        .collect();
    // 旧い欄の一覧は、ファイル直下の欄にだけ当てられている。 収集ファイルの項目は、ここで見る。
    let seen_elsewhere = |r: &Record, field: &Field| {
        CHECKED_ELSEWHERE.contains(&field.name)
            || (is_one_per_file(r.schema())
                && [REQUIREMENT_FIELDS, FSL_FIELDS, META_FIELDS]
                    .iter()
                    .any(|fields| fields.contains(&field.name)))
    };
    for r in snapshot.records() {
        let Some(spec) = SCHEMAS.iter().find(|s| s.schema == r.schema()) else {
            continue;
        };
        for field in spec.fields.iter().filter(|f| !seen_elsewhere(r, f)) {
            // 欄が関係の行き先の側に書かれていれば、値の側が起点になる。
            let admits = match field.role {
                Role::Edge(name) => relation(name).map(|rule| rule.to),
                Role::Mirror(name) | Role::Inverse(name) => relation(name).map(|rule| rule.from),
                // 仮説が属する問い。 関係の名前は持たないが、ID を書く欄。
                Role::Data if r.schema() == "design-hypothesis" && field.name == "question" => {
                    Some(Ends::Of(&[Kind::Question]))
                }
                Role::Data | Role::Locator(_) if is_locator(r, field) => Some(Ends::Any),
                Role::Data | Role::Locator(_) => None,
            };
            let Some(admits) = admits else { continue };
            for target in values(r, field.name) {
                if is_locator(r, field) && !is_id(&target) {
                    continue;
                }
                let owner = r.str("id").unwrap_or("?");
                match kinds.get(target.as_str()) {
                    None if field.name == TO_REMOVED && names_requirement(&target) => {}
                    None => rep.error_at(
                        "meta.unknown-target",
                        at(r),
                        format!("{owner}: {} の `{target}` は存在しない", field.name),
                    ),
                    Some(kind) if !admits.admits(*kind) => rep.error_at(
                        "meta.wrong-target-kind",
                        at(r),
                        format!(
                            "{owner}: {} に `{target}`（{}）は書けない",
                            field.name,
                            kind.name()
                        ),
                    ),
                    Some(_) => {}
                }
            }
        }
    }
}

/// 欄を閉じた schema の、知らない欄。 打ち間違えた欄と、読み口の無くなった欄は、読まれないまま
/// 関係を1つ失う。
fn check_unknown_fields(snapshot: &KnowledgeSnapshot, rep: &mut Report) {
    let unknown = |owner: &str, schema: &str, name: &str| {
        format!("{owner}: schema `{schema}` に `{name}` という欄は無い")
    };
    for s in snapshot.sources().filter(|s| !is_one_per_file(s.schema())) {
        for name in RETIRED_FIELDS
            .iter()
            .filter(|name| !s.strs(name).is_empty())
        {
            rep.error_at(
                "meta.unknown-field",
                Some(Location::new(s.path(), None)),
                unknown(&s.path().display().to_string(), s.schema(), name),
            );
        }
    }
    for r in snapshot.records() {
        let Some(spec) = SCHEMAS.iter().find(|s| s.schema == r.schema()) else {
            continue;
        };
        // 資格の表の行は ID を持たない。
        let owner = r.str("id").map_or_else(
            || r.provenance().path().display().to_string(),
            str::to_owned,
        );
        for name in r
            .field_names()
            .filter(|name| !spec.knows(name) || RETIRED_FIELDS.contains(name))
        {
            rep.error_at(
                "meta.unknown-field",
                at(r),
                unknown(&owner, r.schema(), name),
            );
        }
        let mut found = Vec::new();
        for row in spec.rows() {
            check_rows(row, row.field, &r.tables(row.field), &mut found);
        }
        for (code, message) in found {
            rep.error_at(
                code,
                at(r),
                format!("{}: {message}", r.str("id").unwrap_or("?")),
            );
        }
    }
}

/// 表の配列の、知らない欄と欠けた欄。 `place` は人が探せる場所の書き方（`derived[2].inputs`）。
fn check_rows(
    spec: &RowSpec,
    place: &str,
    rows: &[Fields<'_>],
    found: &mut Vec<(&'static str, String)>,
) {
    for (i, row) in rows.iter().enumerate() {
        let place = format!("{place}[{i}]");
        let known = |name: &str| spec.required.contains(&name) || spec.optional.contains(&name);
        for name in row.names().filter(|name| !known(name)) {
            found.push((
                "meta.unknown-field",
                format!("{place} に `{name}` という欄は無い"),
            ));
        }
        for name in spec.required.iter().filter(|name| !row.has(name)) {
            found.push(("meta.missing-field", format!("{place} に `{name}` が無い")));
        }
        for inner in spec.rows {
            check_rows(
                inner,
                &format!("{place}.{}", inner.field),
                &row.tables(inner.field),
                found,
            );
        }
    }
}

/// 両側に書く関係が一致するか。
fn check_mirrors(snapshot: &KnowledgeSnapshot, renumbered: bool, rep: &mut Report) {
    let mut by_id: BTreeMap<&str, &Record> = BTreeMap::new();
    for r in snapshot.records() {
        if let Some(id) = r.str("id") {
            by_id.insert(id, r);
        }
    }
    let lists = |id: &str, fields: &[&str], value: &str| {
        by_id.get(id).is_none_or(|r| {
            fields
                .iter()
                .any(|f| values(r, f).iter().any(|v| v == value))
        })
    };
    // 無い行き先は、行き先の検査が言う。 ここでは相手が在るときだけ見る。
    let mut found: Vec<(Option<Location>, String)> = Vec::new();
    let mut mismatch = |r: &Record, field: &str, other: &str, want: &str| {
        let id = r.str("id").unwrap_or("?");
        found.push((
            at(r),
            format!("{id} の {field} に `{other}` があるのに、{other} の {want} に `{id}` が無い"),
        ));
    };

    const CLOSED_BY: &[&str] = &["resolved_by", "closed_by"];
    const ESTABLISHES: &[&str] = &["establishes_requirements"];
    for r in snapshot.by_schema("decision") {
        let Some(id) = r.str("id") else { continue };
        // `superseded` を名乗るものは、`meta` の置き換えの検査が両向きに見る。
        if r.str("status") != Some("superseded") {
            for newer in values(r, "superseded_by") {
                rep.error_at(
                    "meta.mirror-mismatch",
                    at(r),
                    format!(
                        "{id} に superseded_by = '{newer}' があるのに、status が superseded でない"
                    ),
                );
            }
        }
        for q in values(r, "question") {
            if !lists(&q, CLOSED_BY, id) {
                mismatch(r, "question", &q, "resolved_by");
            }
        }
        for req in values(r, "establishes_requirements") {
            if !lists(&req, &["established_by"], id) {
                mismatch(r, "establishes_requirements", &req, "established_by");
            }
        }
    }
    for r in snapshot.by_schema("requirement") {
        let Some(id) = r.str("id") else { continue };
        for dec in values(r, "established_by") {
            if !lists(&dec, ESTABLISHES, id) {
                mismatch(r, "established_by", &dec, "establishes_requirements");
            }
        }
    }
    for r in snapshot.by_schema("design-hypothesis") {
        let Some(id) = r.str("id") else { continue };
        for field in ["supporting_evidence", "contradicting_evidence"] {
            for e in values(r, field) {
                if !lists(&e, &["assesses"], id) {
                    mismatch(r, field, &e, "assesses");
                }
            }
        }
    }
    // `question` を持たない判断は、付け直す前からある。 書いた判断からは、閉じた問いが全部見える。
    let mut one_sided: BTreeSet<&str> = BTreeSet::new();
    for r in snapshot.by_schema("question") {
        let Some(id) = r.str("id") else { continue };
        for field in CLOSED_BY {
            for dec in values(r, field) {
                match by_id.get(dec.as_str()) {
                    Some(d) if values(d, "question").is_empty() => {
                        one_sided.insert(id);
                    }
                    Some(_) if !lists(&dec, &["question"], id) => {
                        mismatch(r, field, &dec, "question");
                    }
                    _ => {}
                }
            }
        }
    }
    for (place, message) in found {
        rep.error_at("meta.mirror-mismatch", place, message);
    }
    // 支持とも反証とも言わない調査は、書いてよい（`verification::EvidenceStance::Assessing`）。
    let mut undecided = 0usize;
    for r in snapshot.by_schema("evidence") {
        let Some(id) = r.str("id") else { continue };
        undecided += r
            .strs("assesses")
            .iter()
            .filter(|h| !lists(h, &["supporting_evidence", "contradicting_evidence"], id))
            .count();
    }
    if renumbered && !one_sided.is_empty() {
        rep.note_code(
            "meta.mirror-one-sided",
            format!(
                "閉じた判断の側に question が無い問い {} 件: {}",
                one_sided.len(),
                one_sided.into_iter().collect::<Vec<_>>().join(", ")
            ),
        );
    }
    if undecided > 0 {
        rep.note_code(
            "meta.mirror-one-sided",
            format!("仮説を評価したが、支持とも反証とも書かれていない組 {undecided} 件"),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 取り除いた欄に書けるのは技術要件の_id_だけ() {
        assert!(names_requirement(&"TR-fix-01".to_uppercase()));
        assert!(names_requirement("REQ-X00001"));
        // 今の形の `REQ` は FSL の要求。
        for other in ["REQ-fix-001", "DEC-X00001", "Q-X00001", "hyp-x00001"] {
            assert!(!names_requirement(&other.to_uppercase()), "{other}");
        }
    }

    /// locator の欄には PR やパスも書く。 それを、無い記録の ID とは読まない。
    #[test]
    fn locator_のうち行き先を見るのは_id_だけ() {
        assert!(is_id("EVID-X00001"));
        for other in [
            "github:pr/123@abc",
            "workload:x",
            "crates/a/src/lib.rs",
            "docs/EVID-X00001.md",
        ] {
            assert!(!is_id(other), "{other}");
        }
    }
}
