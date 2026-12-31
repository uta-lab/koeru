//! `align-review.fsl` から生成した試験を、確認キューの実装で走らせる。
//!
//! 同じアダプタを `fslc drive` にも載せる（`koeru-conformance drive align-review`）。

mod suite;

use koeru_conformance::align_review::AlignReview;

fn connect() -> AlignReview {
    AlignReview::default()
}
