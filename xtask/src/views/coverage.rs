//! Requirement Coverage（D07b）。 要件ごとに、何が覆っているかを関係ごとに分けて出す。
//!
//! 要件の網羅を `needs_component` のような真偽1つで表さない（実装計画 8）。 同じ要件を
//! 3つの別の問いが見る。 混ぜると、形式にしただけで実現したことになり、コードが引いただけで
//! 確かめたことになる。
//!
//! - `formalizes` — どの FSL の contract が、要件の一部を形式にしているか。 一部であって
//!   完全な表現ではない（`partial`）
//! - `implements` — 製品のどのファイルが要件を引いているか（[`CodeCitations`]、`DEC-GR0QPN`）。
//!   部品の台帳の採用行は、台帳があるあいだも数えない。 両方を数えると、台帳を消したときに
//!   軸が痩せたのか、走査がずれたのかを見分けられない
//! - `targets` — どの Probe が要件を確かめるためのものか。 実行したことは意味しない
//!   （Receipt が持つ）
//!
//! 関係の規則は D00 の語彙（`knowledge::design`）が持つ。 `formalizes` と `targets` は graph の
//! edge を読む。 覆っていない要件の合否は持たない。

use crate::graph::{NodeKey, SemanticGraph};
use crate::knowledge::design::{Design, Kind, relation};
use crate::knowledge::{CodeCitations, Id, IdForms};
use crate::repo::RepoView;

/// 1本の関係から見た被覆。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Axis {
    /// 数えた関係の名前。
    pub(crate) relation: &'static str,
    /// 要件の一部だけを表す関係か。 そうなら、空でないことは完全な被覆ではない。
    pub(crate) partial: bool,
    /// 要件を覆う側。 コードはファイルの locator で、ほかは ID。 重複なし、昇順。
    pub(crate) by: Vec<NodeKey>,
}

impl Axis {
    pub(crate) fn is_covered(&self) -> bool {
        !self.by.is_empty()
    }
}

/// 1つの要件の被覆。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RequirementCoverage {
    pub(crate) requirement: Id,
    pub(crate) title: Option<String>,
    /// 形式にしている contract。
    pub(crate) formalizes: Axis,
    /// 引いている製品のコード。
    pub(crate) implements: Axis,
    /// 確かめるための Probe。
    pub(crate) targets: Axis,
    /// 要件が自分で「まだ実装していない」と書いた理由（`DEC-AMNQ23`）。
    pub(crate) unimplemented: Option<String>,
}

impl RequirementCoverage {
    /// 3つの関係のどれも覆っておらず、未実装とも書いていない。
    pub(crate) fn is_uncovered(&self) -> bool {
        self.unimplemented.is_none()
            && !(self.formalizes.is_covered()
                || self.implements.is_covered()
                || self.targets.is_covered())
    }

    /// コードが引いている。 未実装と書いた要件は、コメントが引いていても数えない。
    pub(crate) fn is_implemented(&self) -> bool {
        self.unimplemented.is_none() && self.implements.is_covered()
    }
}

/// 関係ごとの件数。 合否ではない。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct CoverageSummary {
    pub(crate) requirements: usize,
    pub(crate) formalized: usize,
    pub(crate) implemented: usize,
    pub(crate) targeted: usize,
    /// 3つとも覆っていない。 未実装と書いたものは入れない。
    pub(crate) uncovered: usize,
    /// 未実装と書いたもの。
    pub(crate) unimplemented: usize,
}

/// 全要件の被覆。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Coverage {
    /// 要件の ID 順。
    pub(crate) requirements: Vec<RequirementCoverage>,
    /// 読めなかったコード。 空でなければ `implements` は欠けている。
    pub(crate) unreadable: Vec<String>,
}

impl Coverage {
    /// `design` は `view` から読んだもので、`graph` は `design.graph()`。 要件は、種類が要件の
    /// node すべて（技術要件と、定量の要件である上限）。
    pub(crate) fn build(view: &RepoView, design: &Design, graph: &SemanticGraph) -> Self {
        let forms = IdForms::of(design.objects().map(|o| o.id().as_str()));
        let code = CodeCitations::scan(view, forms);
        let mut requirements: Vec<RequirementCoverage> = graph
            .nodes()
            .filter(|n| Kind::of(n) == Some(Kind::Requirement))
            .filter_map(|n| match &n.key {
                NodeKey::Object(id) => Some(id),
                NodeKey::Locator { .. } => None,
            })
            .map(|id| {
                let object = design.object(id);
                let title = object.and_then(|o| o.title().map(str::to_owned));
                let unimplemented = object
                    .and_then(|o| o.as_requirement())
                    .and_then(|r| r.unimplemented().map(str::to_owned));
                RequirementCoverage {
                    requirement: id.clone(),
                    title,
                    unimplemented,
                    formalizes: axis(graph, id, "formalizes"),
                    implements: Axis {
                        relation: "implements",
                        partial: false,
                        by: code
                            .files(id.as_str())
                            .map(|rel| NodeKey::Locator {
                                kind: Kind::Source.name(),
                                value: rel.clone(),
                            })
                            .collect(),
                    },
                    targets: axis(graph, id, "targets"),
                }
            })
            .collect();
        requirements.sort_by(|a, b| a.requirement.cmp(&b.requirement));
        Self {
            requirements,
            unreadable: code.unreadable,
        }
    }

    /// 拡張子が `extensions` のどれかのファイルが、要件を1件でも引いているか。
    pub(crate) fn is_cited_from(&self, extensions: &[&str]) -> bool {
        self.requirements
            .iter()
            .flat_map(|r| &r.implements.by)
            .any(|key| match key {
                NodeKey::Locator { value, .. } => value
                    .rsplit_once('.')
                    .is_some_and(|(_, ext)| extensions.contains(&ext)),
                NodeKey::Object(_) => false,
            })
    }

    pub(crate) fn summary(&self) -> CoverageSummary {
        let count = |pred: fn(&RequirementCoverage) -> bool| {
            self.requirements.iter().filter(|r| pred(r)).count()
        };
        CoverageSummary {
            requirements: self.requirements.len(),
            formalized: count(|r| r.formalizes.is_covered()),
            implemented: count(RequirementCoverage::is_implemented),
            targeted: count(|r| r.targets.is_covered()),
            uncovered: count(RequirementCoverage::is_uncovered),
            unimplemented: count(|r| r.unimplemented.is_some()),
        }
    }
}

/// `requirement` へ `name` の edge を張っている node。 `name` は D00 の語彙にある関係で、
/// 張ってよい側の種類は、その規則が決める。
fn axis(graph: &SemanticGraph, requirement: &Id, name: &'static str) -> Axis {
    let rule = relation(name);
    let admits = |kind| rule.is_some_and(|r| r.from.admits(kind));
    let mut by: Vec<NodeKey> = graph
        .incoming(&NodeKey::Object(requirement.clone()))
        .iter()
        .filter(|rel| rel.name == name)
        .filter(|rel| graph.node(&rel.from).and_then(Kind::of).is_some_and(admits))
        .map(|rel| rel.from.clone())
        .collect();
    by.sort();
    by.dedup();
    Axis {
        relation: name,
        partial: rule.is_some_and(|r| r.partial),
        by,
    }
}

#[cfg(test)]
mod tests;
