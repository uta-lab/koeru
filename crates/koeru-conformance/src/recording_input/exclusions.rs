//! 除いた場面と、その理由。 ここ以外に除外を置かない。
//!
//! 生成した試験（`cargo test`）には除外が無い。 [`EXCLUSIONS`] は `fslc drive` の計画の場面で、
//! 当たった場面の一覧を `excluded.txt` に記録する。 [`PROCEDURES`] は計画の深さより長い手順。

use fsl_testgen_rust::drive::{Cause, Exclusion};

use super::RecordingInput;
use crate::procedure::{Procedure, Side};

/// TODO: 直す Issue の番号に置き換える。 まだ立てていない。
const ISSUE: u32 = 0;

pub const EXCLUSIONS: &[Exclusion] = &[Exclusion {
    id: "REPEATED_GUIDE_LEAK_CHECK",
    cause: Cause::Drift { issue: ISSUE },
    reason: "Session::check_guide_leak は、確認済みでも断らない。 状態は変えずに受理する",
    covers: |c| {
        let s = c.state();
        c.target.action == "check_guide_leak"
            && s["leak_checked"] == true
            && s["stream_open"] == true
            && s["recording"] == false
            && s["app_exited"] == false
    },
}];

pub const PROCEDURES: &[Procedure] = &[Procedure {
    id: "FINITE_TAKES",
    cause: Cause::Finite,
    reason: "MAX_TAKES は検証用の上限（ASSUME-3）。 テイク数では止めない（DEC-7K3K46）",
    connect: |_| Box::new(RecordingInput::default()),
    setup: &[
        ("select_device", &[]),
        ("open_stream", &[]),
        ("calibrate_gain", &[]),
        ("input_is_alive", &[]),
        ("estimate_space_enough", &[]),
        ("start_take", &[]),
        ("finish_take", &[]),
        ("start_take", &[]),
        ("finish_take", &[]),
        ("start_take", &[]),
        ("finish_take", &[]),
    ],
    last: ("start_take", &[]),
    accepted_by: Side::Implementation,
}];
