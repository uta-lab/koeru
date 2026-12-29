//! 除いた場面と、その理由。 ここ以外に除外を置かない。
//!
//! 生成した試験（`cargo test`）には除外が無い。 除いてあるのは `fslc drive` の計画の場面と、
//! 書きかけを残して落ちる場面だけ。
//!
//! 除いた場面は、いまもずれていることを毎回確かめる。 通るようになった除外、当たる場面の無い
//! 除外は落ちる（`fsl_testgen_rust::drive`、`tests/project_lifecycle/main.rs`）。

use fsl_testgen_rust::drive::{Case, Exclusion};
use serde_json::Value;

/// `fslc drive` の計画のうち、仕様は拒むが、つないだ層は受理する場面。
///
/// `FINITE_*` は仕様を有限に閉じるための上限で、製品の規則ではない。
/// `STUDIO_*` は断る場所が、つないだ層の外にある。
/// `UNGUARDED_*` は、どの層にも断る場所が見当たらない。
pub const EXCLUSIONS: &[Exclusion] = &[
    Exclusion {
        id: "FINITE_TAKES",
        reason: "MAX_TAKES は検証用の上限（ASSUME-3）。 録り直しに上限は無い（DEC-REC-005）",
        covers: |c| c.target.action == "start_take" && idle(c) && present(c) && full(c),
    },
    Exclusion {
        id: "FINITE_CRASHES",
        reason: "MAX_CRASHES は検証用の上限（ASSUME-4）。 落ちる回数は製品が決めない",
        covers: |c| {
            matches!(
                c.target.action.as_str(),
                "crash_losing_take" | "crash_leaving_recoverable"
            ) && !idle(c)
                && c.state()["crashes"] == 1
        },
    },
    Exclusion {
        id: "FINITE_REMOVALS",
        reason: "MAX_REMOVALS は検証用の上限（ASSUME-7）。 枠は何度でも足して消せる",
        covers: |c| removable(c) && count(c, "removed") == 1 && !records_target(c),
    },
    Exclusion {
        id: "STUDIO_REMOVE_WHILE_RECORDING",
        reason: "別の枠を録っている間に枠を消さないのは Studio::remove_subbank が見る。 \
                 台帳が断るのは、消す枠そのものを録っているときだけ",
        covers: |c| removable(c) && !idle(c) && !records_target(c),
    },
    Exclusion {
        id: "UNGUARDED_RECOVER_WHILE_RECORDING",
        reason: "録っている間に復旧候補を採る・捨てるのを、台帳は断らない。 \
                 Studio には復旧候補を採る口も捨てる口もまだ無い",
        covers: |c| {
            matches!(
                c.target.action.as_str(),
                "recover_take" | "discard_recoverable"
            ) && !idle(c)
                && count(c, "recoverable") > 0
        },
    },
    Exclusion {
        id: "UNGUARDED_EXPORT_WHILE_RECORDING",
        reason: "録っている間の書き出しを、packaging::export も Studio の関門も断らない",
        covers: |c| c.target.action == "export_zip" && !idle(c) && complete(c),
    },
];

/// 仕様は受理するが、実装が断る手順。
#[derive(Debug, Clone, Copy)]
pub struct Refused {
    pub id: &'static str,
    pub reason: &'static str,
    /// 受理される手。 引数は項目の番号。
    pub setup: &'static [(&'static str, Option<u64>)],
    /// 断られる手。
    pub refused: (&'static str, Option<u64>),
}

/// 書きかけを残して落ちる（`ProjectLifecycle::leaving_part_file`）ときの手順。
///
/// 生成した試験と `fslc drive` では、落ちたときに書きかけが残らない。 残すとこの1件だけが
/// ずれるので、分けて持つ。
pub const REFUSED_AFTER_PART_FILE: Refused = Refused {
    id: "PART_FILE_BLOCKS_REMOVAL",
    reason: "書きかけだけを持つ予定も RecoveryPending に数えるので、枠を消せない。 \
             本人が採れる復旧候補ではなく、捨てる口も無いので、消せないまま残る",
    setup: &[("start_take", Some(0)), ("crash_losing_take", None)],
    refused: ("remove_subbank", Some(0)),
};

/// 計画の状態は `Option` を `{"kind":…}` で書く。
fn idle(c: &Case) -> bool {
    c.state()["recording"]["kind"] == "none"
}

fn target_item(c: &Case) -> String {
    c.target
        .params
        .get("i")
        .map(Value::to_string)
        .unwrap_or_default()
}

fn records_target(c: &Case) -> bool {
    c.target
        .params
        .get("i")
        .is_some_and(|i| *i == c.state()["recording"]["value"])
}

fn count(c: &Case, field: &str) -> u64 {
    c.state()[field][target_item(c)]
        .as_u64()
        .unwrap_or_default()
}

fn present(c: &Case) -> bool {
    c.state()["present"][target_item(c)] == true
}

fn full(c: &Case) -> bool {
    count(c, "takes") == 2 || count(c, "invalid") == 2
}

/// 枠があり、復旧候補も残っていない枠を消そうとしている。
fn removable(c: &Case) -> bool {
    c.target.action == "remove_subbank" && present(c) && count(c, "recoverable") == 0
}

fn complete(c: &Case) -> bool {
    let here: Vec<&String> = c.state()["present"]
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(_, v)| **v == true)
        .map(|(k, _)| k)
        .collect();
    !here.is_empty()
        && here
            .iter()
            .all(|k| c.state()["item"][k.as_str()] == "Adopted")
}
