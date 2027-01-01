//! 除いた場面と、その理由。 ここ以外に除外を置かない。
//!
//! 生成した試験（`cargo test`）には除外が無い。 除いてあるのは `fslc drive` の計画の場面だけで、
//! 当たった場面の一覧は `excluded.txt` に記録する。
//!
//! いまもずれていることを毎回確かめる。 通るようになった除外、当たる場面の無い除外、記録から
//! 増減した除外は落ちる（`fsl_testgen_rust::drive`）。

use fsl_testgen_rust::drive::{Case, Cause, Exclusion};
use serde_json::Value;

/// 仕様と実装のずれを直す Issue。
const DRIFT: Cause = Cause::Drift { issue: 618 };

/// `fslc drive` の計画のうち、仕様は拒むが、つないだ層は受理する場面。
pub const EXCLUSIONS: &[Exclusion] = &[
    Exclusion {
        id: "FINITE_TAKES",
        cause: Cause::Finite,
        reason: "MAX_TAKES は検証用の上限（ASSUME-3）。 録り直しに上限は無い（DEC-7K3K46）",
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
        id: "UNGUARDED_RECOVER_WHILE_RECORDING",
        cause: DRIFT,
        reason: "録っている間に復旧候補を採る・捨てるのを、台帳は断らない。 project-storage は、\
                 予定を書いてから書きかけを開くまでの間は受け入れるので、台帳だけでは両方に合わない。 \
                 Studio には復旧候補を採る口も捨てる口もまだ無い",
        covers: |c| {
            matches!(
                c.target.action.as_str(),
                "recover_take" | "discard_recoverable"
            ) && !idle(c)
                && count(c, "recoverable") > 0
        },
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
