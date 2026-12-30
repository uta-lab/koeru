//! 除いた場面と、その理由。 ここ以外に除外を置かない。
//!
//! 生成した試験（`cargo test`）には除外が無い。 除いてあるのは `fslc drive` の計画の場面だけで、
//! 当たった場面の一覧は `excluded.txt` に記録する。

use fsl_testgen_rust::drive::{Cause, Exclusion};

/// TODO: 直す Issue の番号に置き換える。 まだ立てていない。
const ISSUE: u32 = 0;

pub const EXCLUSIONS: &[Exclusion] = &[Exclusion {
    id: "UNGUARDED_IMPORT_OVER_PINNED",
    cause: Cause::Drift { issue: ISSUE },
    reason: "ReviewQueue::import_external_edit は、固定してあるかを見ない。 \
             本人が決めた値を、外で変わった値で上書きする",
    covers: |c| {
        c.target.action == "import_external_edit"
            && c.target
                .params
                .get("s")
                .is_some_and(|s| c.state()["pinned"][s.to_string()] == true)
            && c.state()["exported"] == false
    },
}];
