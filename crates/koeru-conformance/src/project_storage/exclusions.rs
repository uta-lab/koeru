//! 除いた場面と、その理由。 ここ以外に除外を置かない。
//!
//! 生成した試験（`cargo test`）には除外が無い。 [`EXCLUSIONS`] は `fslc drive` の計画の場面で、
//! 当たった場面の一覧を `excluded.txt` に記録する。 [`PROCEDURES`] は、計画の深さより長い手順と、
//! 書きかけを残して落ちる手順。

use fsl_testgen_rust::drive::{Case, Cause, Exclusion};
use serde_json::Value;

use super::ProjectStorage;
use crate::procedure::{Procedure, Side};

/// 仕様と実装のずれを直す Issue。
const DRIFT: Cause = Cause::Drift { issue: 618 };

pub const EXCLUSIONS: &[Exclusion] = &[
    Exclusion {
        id: "FINITE_TAKES",
        cause: Cause::Finite,
        reason: "MAX_TAKES は検証用の上限。 録り直しに上限は無い（DEC-7K3K46）",
        covers: |c| {
            c.target.action == "declare_capture"
                && !in_use(c)
                && (count(c, "takes") == 2 || count(c, "invalid") == 2)
        },
    },
    Exclusion {
        id: "FINITE_CRASHES",
        cause: Cause::Finite,
        reason: "MAX_CRASHES と MAX_IDLE_CRASHES は検証用の上限。 落ちる回数は製品が決めない",
        covers: |c| match c.target.action.as_str() {
            "crash_after_declare" => {
                c.state()["idle_crashes"] == 1 && in_use(c) && wav(c) == "NoFile"
            }
            "crash_losing_part" => c.state()["crashes"] == 1 && wav(c) == "Writing",
            "crash_leaving_orphan" => c.state()["crashes"] == 1 && wav(c) == "Finalized",
            _ => false,
        },
    },
    Exclusion {
        id: "COMMIT_BEFORE_FILE",
        cause: Cause::OutsideLayer,
        reason: "台帳は、WAV が確定しているかを見ない。 確定してから載せる順は \
                 Studio::finish_capture が守る（DEC-HJJJT1）",
        covers: |c| match c.target.action.as_str() {
            "commit_take" => in_use(c) && wav(c) != "Finalized",
            "discard_invalid_take" => in_use(c) && wav(c) == "NoFile",
            _ => false,
        },
    },
    Exclusion {
        id: "START_WHILE_RECORDING",
        cause: Cause::OutsideLayer,
        reason: "PartialTake::create は、同じ場所の書きかけを開き直す。 録っている間に始めないのは \
                 Session::start_take が見る（recording-input）",
        covers: |c| c.target.action == "start_take" && wav(c) != "NoFile" && uses_target(c),
    },
    Exclusion {
        id: "INVALID_AFTER_FILE",
        cause: DRIFT,
        reason: "仕様は、無効にするのをファイルの確定より前としている。 実装は、確定してから \
                 取りこぼしを数え、無効なテイクとして残す",
        covers: |c| c.target.action == "discard_invalid_take" && wav(c) == "Finalized",
    },
    Exclusion {
        id: "RETRY_WHILE_RECORDING",
        cause: DRIFT,
        reason: "仕様は、録っている間の送り直しを断る。 実装は、次を録っていても先の受領証で答える。 \
                 テイクは増えない",
        covers: |c| {
            c.target.action == "retry_commit"
                && recording(c)
                && c.state()["receipt"]["kind"] == "some"
        },
    },
    Exclusion {
        id: "UNGUARDED_RECOVER_WHILE_RECORDING",
        cause: DRIFT,
        reason: "録っている間に孤児を採る・捨てるのを、台帳は断らない。 \
                 Studio には孤児を採る口も捨てる口もまだ無い",
        covers: |c| {
            matches!(c.target.action.as_str(), "adopt_orphan" | "dismiss_orphan")
                && recording(c)
                && count(c, "orphans") > 0
        },
    },
];

pub const PROCEDURES: &[Procedure] = &[
    // 生成した試験と計画では、落ちたときに書きかけが残らない。 残すとこの1件だけがずれる。
    Procedure {
        id: "PART_FILE_NEVER_ABANDONED",
        cause: DRIFT,
        reason: "書きかけだけを持つ予定には、放棄の印が付かない。 採る口も捨てる口も無いので、\
                 閉じないまま残る",
        connect: |work| Box::new(ProjectStorage::new(work).leaving_part_file()),
        setup: &[
            ("declare_capture", &[("i", 0)]),
            ("start_take", &[("i", 0)]),
            ("crash_losing_part", &[]),
        ],
        last: ("abandon_stale_intent", &[("i", 0)]),
        accepted_by: Side::Spec,
    },
    // 予定を書いてから書きかけを開くまでの間。 `Studio` は続けて行うので、この間に手は届かない。
    Procedure {
        id: "READOPT_AFTER_DECLARE",
        cause: Cause::OutsideLayer,
        reason: "台帳は、書きかけを開いたかを見ない。 予定を書いたところから録っていると数え、\
                 採用の切り替えと書き出しを断る",
        connect: |work| Box::new(ProjectStorage::new(work)),
        setup: &[
            ("declare_capture", &[("i", 0)]),
            ("start_take", &[("i", 0)]),
            ("finalize_file", &[]),
            ("commit_take", &[]),
            ("declare_capture", &[("i", 0)]),
            ("start_take", &[("i", 0)]),
            ("finalize_file", &[]),
            ("commit_take", &[]),
            ("declare_capture", &[("i", 1)]),
        ],
        last: ("readopt_earlier_take", &[("i", 0)]),
        accepted_by: Side::Spec,
    },
    Procedure {
        id: "FINITE_VALID_TAKES",
        cause: Cause::Finite,
        reason: "除外 FINITE_TAKES のうち、有効なテイクが2件ある行",
        connect: |work| Box::new(ProjectStorage::new(work)),
        setup: &[
            ("declare_capture", &[("i", 0)]),
            ("start_take", &[("i", 0)]),
            ("finalize_file", &[]),
            ("commit_take", &[]),
            ("declare_capture", &[("i", 0)]),
            ("start_take", &[("i", 0)]),
            ("finalize_file", &[]),
            ("commit_take", &[]),
        ],
        last: ("declare_capture", &[("i", 0)]),
        accepted_by: Side::Implementation,
    },
    Procedure {
        id: "RECORD_MORE_WITHOUT_INTENT",
        cause: DRIFT,
        reason: "仕様は、完成後の録り足しに予定を求めない。 実装は、ほかの予定を録音に使っていれば断る",
        connect: |work| Box::new(ProjectStorage::new(work)),
        setup: &[
            ("declare_capture", &[("i", 0)]),
            ("start_take", &[("i", 0)]),
            ("finalize_file", &[]),
            ("commit_take", &[]),
            ("declare_capture", &[("i", 1)]),
            ("start_take", &[("i", 1)]),
            ("finalize_file", &[]),
            ("commit_take", &[]),
            ("declare_capture", &[("i", 0)]),
        ],
        last: ("record_more_after_complete", &[("i", 0)]),
        accepted_by: Side::Spec,
    },
];

fn wav(c: &Case) -> &str {
    c.state()["wav"].as_str().unwrap_or_default()
}

/// 計画の状態は `Option` を `{"kind":…}` で書く。
fn recording(c: &Case) -> bool {
    c.state()["recording"]["kind"] == "some"
}

/// 録音に使っている予定がある。
fn in_use(c: &Case) -> bool {
    c.state()["active"]["kind"] == "some"
}

/// 手の相手の行が、録音に使っている予定の行か。
fn uses_target(c: &Case) -> bool {
    c.target
        .params
        .get("i")
        .is_some_and(|i| *i == c.state()["active"]["value"])
}

fn count(c: &Case, field: &str) -> u64 {
    let item = c
        .target
        .params
        .get("i")
        .map(Value::to_string)
        .unwrap_or_default();
    c.state()[field][item].as_u64().unwrap_or_default()
}
