//! 除いた場面と、その理由。 ここ以外に除外を置かない。
//!
//! 生成した試験（`cargo test`）には除外が無い。 除いてあるのは次の2つ。
//!
//! - [`EXCLUSIONS`]: `fslc drive` の計画の場面。 当たった場面の一覧は `excluded.txt` に記録する
//! - [`PROCEDURES`]: 計画に出てこない手順。 計画の深さより長いものと、書きかけを残して落ちるもの
//!
//! どちらも、いまもずれていることを毎回確かめる。 通るようになった除外、当たる場面の無い除外、
//! 記録から増減した除外は落ちる（`fsl_testgen_rust::drive`、`tests/project_lifecycle/main.rs`）。

use fsl_testgen_rust::drive::{Case, Cause, Exclusion};
use serde_json::Value;

/// 仕様と実装のずれを直す Issue。
const DRIFT: Cause = Cause::Drift { issue: 618 };

/// `fslc drive` の計画のうち、仕様は拒むが、つないだ層は受理する場面。
pub const EXCLUSIONS: &[Exclusion] = &[
    Exclusion {
        id: "FINITE_TAKES",
        cause: Cause::Finite,
        reason: "MAX_TAKES は検証用の上限（ASSUME-3）。 録り直しに上限は無い（DEC-REC-005）",
        covers: |c| {
            idle(c)
                && present(c)
                && match c.target.action.as_str() {
                    "start_take" => full(c),
                    "recover_take" => count(c, "recoverable") > 0 && count(c, "takes") == 2,
                    "record_more_after_complete" => complete(c) && count(c, "invalid") == 2,
                    _ => false,
                }
        },
    },
    Exclusion {
        id: "FINITE_CRASHES",
        cause: Cause::Finite,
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
        cause: Cause::Finite,
        reason: "MAX_REMOVALS は検証用の上限（ASSUME-7）。 枠は何度でも足して消せる",
        covers: |c| removable(c) && count(c, "removed") == 1 && !records_target(c),
    },
    Exclusion {
        id: "STUDIO_REMOVE_WHILE_RECORDING",
        cause: Cause::OutsideLayer,
        reason: "別の枠を録っている間に枠を消さないのは Studio::remove_subbank が見る。 \
                 台帳が断るのは、消す枠そのものを録っているときだけ",
        covers: |c| removable(c) && !idle(c) && !records_target(c),
    },
    Exclusion {
        id: "UNGUARDED_ADOPT_INVALID",
        cause: DRIFT,
        reason: "Ledger::adopt_take は、その行のテイクかどうかしか見ない。 無効なテイクも採用する",
        covers: |c| {
            c.target.action == "readopt_earlier_take"
                && present(c)
                && count(c, "takes") < 2
                && count(c, "invalid") > 0
        },
    },
    Exclusion {
        id: "UNGUARDED_RECOVER_WHILE_RECORDING",
        cause: DRIFT,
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
        cause: DRIFT,
        reason: "録っている間の書き出しを、packaging::export も Studio の関門も断らない",
        covers: |c| c.target.action == "export_zip" && !idle(c) && complete(c),
    },
];

/// 最後の1手で、仕様と実装の答えが分かれる手順。
#[derive(Debug, Clone, Copy)]
pub struct Procedure {
    pub id: &'static str,
    pub cause: Cause,
    pub reason: &'static str,
    /// `crash_losing_take` が書きかけのファイルを残すか。
    pub leaves_part_file: bool,
    /// どちらも受理する手。
    pub setup: &'static [Call],
    pub last: Call,
    /// `last` を受理する側。 もう片方は断る。
    pub accepted_by: Side,
}

/// action と、項目の番号。
pub type Call = (&'static str, Option<u64>);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Spec,
    Implementation,
}

pub const PROCEDURES: &[Procedure] = &[
    // 生成した試験と計画では、落ちたときに書きかけが残らない。 残すとこの1件だけがずれる。
    Procedure {
        id: "PART_FILE_BLOCKS_REMOVAL",
        cause: DRIFT,
        reason: "書きかけだけを持つ予定も RecoveryPending に数えるので、枠を消せない。 \
                 本人が採れる復旧候補ではなく、捨てる口も無いので、消せないまま残る",
        leaves_part_file: true,
        setup: &[("start_take", Some(0)), ("crash_losing_take", None)],
        last: ("remove_subbank", Some(0)),
        accepted_by: Side::Spec,
    },
    // 有効なテイクが2件ある行と、録っている行が要る。 計画の深さ（4手）では届かない。
    Procedure {
        id: "UNGUARDED_ADOPT_WHILE_RECORDING",
        cause: DRIFT,
        reason: "録っている間の採用の切り替えを、Ledger::adopt_take も Studio::adopt_take も断らない",
        leaves_part_file: false,
        setup: &[
            ("start_take", Some(0)),
            ("finalize_valid_take", None),
            ("start_take", Some(0)),
            ("finalize_valid_take", None),
            ("start_take", Some(1)),
        ],
        last: ("readopt_earlier_take", Some(0)),
        accepted_by: Side::Implementation,
    },
];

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
