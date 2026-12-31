//! 検証の意味づけが読む記録（仮説・観測・Probe・判断）を、snapshot から読む。
//!
//! 読むのは欄の値だけで、仮説の真偽（`assessment`）を決める口は無い。 `assessment` は人が
//! 書いたものを読み取り専用で持つ。 legacy の接頭辞や TOML の並びは、ここより外へ出さない。
//!
//! 欄が無いものは `None` / 空のまま持つ。 欄が無い調査（今の `EVID-*`）は、判定の対象にならない
//! ことと、書き忘れたこととを、ここでは区別しない。 区別は検査（[`super::check_verification`]）が、
//! 判定に要る欄がそろった組にだけ規則を掛けることで付ける。

use crate::diagnostic::Location;
use crate::knowledge::design::{self, Decision};
use crate::knowledge::{KnowledgeSnapshot, Record};

/// 仮説。 schema `design-hypothesis`。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Hypothesis {
    pub(crate) id: String,
    pub(crate) place: Option<Location>,
    pub(crate) kind: Option<String>,
    pub(crate) supporting: Vec<String>,
    pub(crate) contradicting: Vec<String>,
    /// 人が書いた現在の状態（`untested` / `supported` など）。 読むだけで、ここからは書き換えない。
    pub(crate) assessment: Option<String>,
    /// 仮説自身が、置き換えられたと名乗っている（D00 の [`design::Hypothesis::declares_superseded`]）。
    pub(crate) declares_superseded: bool,
}

/// 観測としての調査。 schema `evidence`。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Observation {
    pub(crate) id: String,
    pub(crate) place: Option<Location>,
    /// 観測方法。 無い調査は、観測として書かれていない（今の `EVID-*`）。
    pub(crate) method: Option<String>,
    pub(crate) assesses: Vec<String>,
    pub(crate) origin_group: Option<String>,
    pub(crate) derived_from: Vec<String>,
}

/// 繰り返し使う検証方法の定義。 schema `probe`。
///
/// 実行の契約は持たない。 それを読むのは `probe::registrations` だけ。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ProbeSpec {
    pub(crate) id: String,
    pub(crate) place: Option<Location>,
    pub(crate) targets: Vec<String>,
    pub(crate) method: Option<String>,
    pub(crate) requires_human: bool,
}

/// 判断が仮説に依存していることを引くための、判断の欄。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DecisionDeps {
    pub(crate) id: String,
    /// 判断自身が、置き換えられたと名乗っている（D00 の [`Decision::declares_superseded`]）。
    /// 後継の edge は graph の側で、この層は graph を持たないので見ない。
    pub(crate) declares_superseded: bool,
    pub(crate) relies_on: Vec<String>,
    /// この判断が作る・直す要件。
    pub(crate) requirements: Vec<String>,
}

impl DecisionDeps {
    /// 置き換えられた判断は、もう仮説に依存していない。
    pub(crate) fn is_live(&self) -> bool {
        !self.declares_superseded
    }
}

/// 検証の意味づけが読む記録の全部。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Facts {
    pub(crate) hypotheses: Vec<Hypothesis>,
    pub(crate) evidence: Vec<Observation>,
    pub(crate) probes: Vec<ProbeSpec>,
    pub(crate) decisions: Vec<DecisionDeps>,
}

fn place(r: &Record) -> Option<Location> {
    Some(Location::new(r.provenance().path(), r.provenance().line()))
}

impl Facts {
    pub(crate) fn from_snapshot(snapshot: &KnowledgeSnapshot) -> Self {
        let hypotheses = snapshot
            .by_schema("design-hypothesis")
            .filter_map(|r| {
                let typed = design::Hypothesis::of_record(r)?;
                Some(Hypothesis {
                    id: r.str("id")?.to_owned(),
                    place: place(r),
                    kind: typed.hypothesis_kind().map(str::to_owned),
                    supporting: typed.supporting_evidence(),
                    contradicting: typed.contradicting_evidence(),
                    assessment: typed.assessment().map(str::to_owned),
                    declares_superseded: typed.declares_superseded(),
                })
            })
            .collect();
        let evidence = snapshot
            .by_schema("evidence")
            .filter_map(|r| {
                Some(Observation {
                    id: r.str("id")?.to_owned(),
                    place: place(r),
                    method: r.str("method").map(str::to_owned),
                    assesses: r.strs("assesses"),
                    origin_group: r.str("origin_group").map(str::to_owned),
                    derived_from: r.strs("derived_from"),
                })
            })
            .collect();
        let probes = snapshot
            .by_schema("probe")
            .filter_map(|r| {
                Some(ProbeSpec {
                    id: r.str("id")?.to_owned(),
                    place: place(r),
                    targets: r.strs("targets"),
                    method: r.str("method").map(str::to_owned),
                    requires_human: r.bool("requires_human").unwrap_or(false),
                })
            })
            .collect();
        let decisions = snapshot
            .by_schema("decision")
            .filter_map(|r| {
                let mut requirements = r.strs("establishes_requirements");
                requirements.extend(r.strs("revises_requirements"));
                Some(DecisionDeps {
                    id: r.str("id")?.to_owned(),
                    declares_superseded: Decision::of_record(r)
                        .is_some_and(|d| d.declares_superseded()),
                    relies_on: r.strs("relies_on_hypotheses"),
                    requirements,
                })
            })
            .collect();
        Self {
            hypotheses,
            evidence,
            probes,
            decisions,
        }
    }

    pub(crate) fn hypothesis(&self, id: &str) -> Option<&Hypothesis> {
        self.hypotheses.iter().find(|h| h.id == id)
    }

    pub(crate) fn observation(&self, id: &str) -> Option<&Observation> {
        self.evidence.iter().find(|e| e.id == id)
    }
}
