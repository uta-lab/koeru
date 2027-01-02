//! 開いたばかりの project に、書き手の側の支度をする。
//!
//! 台帳を開いて移行するのは [`ProjectRuntime::open`]、前の project の音声の資源を
//! 手放して入れ替えるのは `koeru-app` の `Studio` が持つ。 ここはそのあいだで、台帳と
//! project のディレクトリだけに触る支度を持つ。

use std::collections::HashMap;

use koeru_core::inventory::UnitSet;
use koeru_model::review::ReviewQueue;

use crate::error::RuntimeError;
use crate::runtime::ProjectRuntime;

/// 支度で台帳から組んだ、開いているあいだ持つもの。
#[derive(Debug)]
pub struct Prepared {
    /// 綴りの表。 台帳の写しから組む（`DEC-99N2X1`）。
    pub rules: koeru_core::presamp::Rules,
    /// 確認キュー（[`crate::review::load`]）。
    pub review: ReviewQueue,
    /// エイリアスの鍵から、そのエントリを持つ採用テイクへ。
    pub review_takes: HashMap<String, i32>,
}

/// 支度をする。 `set` は project の方式が使う単位の集合。 書き換えられた
/// `presamp.ini` を戻したら、知らせを実行時に置く（[`ProjectRuntime::rules_notice`]）。
///
/// 書き手は文ごとに取って手放す。 ファイルを触る `restore_presamp` は書き手を
/// 握らずに行う。
///
/// # Errors
///
/// 貸与が閉じている、台帳か project のディレクトリを読み書きできない。
pub fn prepare(runtime: &ProjectRuntime, set: UnitSet) -> Result<Prepared, RuntimeError> {
    let lease = *runtime.lease();
    let dir = runtime.dir();
    // 確認キューは開くときに組み直す。 遷移をやり直すのではなく、書いてあった状態を
    // そのまま載せる。
    let (review, review_takes) = crate::review::load(&mut *runtime.writer(&lease)?)?;
    // 写しを持たない古い project は、作ったときの台帳が既定の表で書かれているので、
    // 既定を写しにする。
    let stored = runtime.writer(&lease)?.presamp_snapshot()?;
    let snapshot = if let Some(t) = stored {
        t
    } else {
        let t = koeru_core::presamp::write(
            &koeru_core::presamp::Rules::builtin(set),
            koeru_package::profile::NEWLINE,
        );
        runtime.writer(&lease)?.put_presamp_snapshot(&t)?;
        t
    };
    // 配布物のフォルダ名の既定は表示名から作る（`DEC-S4WCKF`）。 SQL の移行では作れないので、
    // まだ決まっていない配布物へここで入れる。 決まっているものには触れない。
    let display_name = dir.read_manifest()?.display_name;
    runtime
        .writer(&lease)?
        .fill_default_archive_name(&koeru_core::names::default_distribution_name(&display_name))?;
    // フォルダの控えが書き換えられていれば戻し、中身を別名で残す。
    let presamp_restored = dir.restore_presamp(&snapshot)?;
    if presamp_restored.is_some() {
        tracing::info!("書き換えられた綴りの表を戻した");
    }
    runtime.set_rules_notice(presamp_restored);
    // 曲バンクが空なら初めから被覆効率（`REQ-H7KYYF`）。 1曲目を足す前に書いておかないと、
    // 足したときに曲バンク優先で始まったことになる。
    crate::recording::follow_order(&mut *runtime.writer(&lease)?, dir);
    Ok(Prepared {
        rules: koeru_core::presamp::parse(&snapshot).or_builtin(set),
        review,
        review_takes,
    })
}
