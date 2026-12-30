//! 本人が選んだイメージカラー（`DEC-W0WJQA`、`DEC-DE1SN0`）。
//!
//! 音源に1つ持つ。 行が無ければ選んでいない。 戻したときは行を消す——戻した後の見た目は
//! 選ぶ前と同じで、区別して残す理由が無い。 配布物には入れない。

use diesel::prelude::*;
use diesel::sqlite::SqliteConnection;
use koeru_model::image_color::ImageColor;

use super::{Ledger, LedgerSnapshot, Result, db};
use crate::schema::image_color_settings;

/// 台帳にある色。 行が無いか、読めない名前なら選んでいない。
///
/// 読めない名前は、色を増やした版のアプリが書いたもの。 この版では選んでいないものとして
/// 扱い、書き換えない——その版へ戻ったときに本人の色が残る。
fn current(c: &mut SqliteConnection) -> QueryResult<Option<ImageColor>> {
    let stored = image_color_settings::table
        .find(1)
        .select(image_color_settings::color)
        .first::<String>(c)
        .optional()?;
    Ok(stored.as_deref().and_then(ImageColor::parse))
}

impl Ledger {
    /// 本人が選んだイメージカラー。 選んでいなければ `None`。
    pub fn image_color(&mut self) -> Result<Option<ImageColor>> {
        current(&mut self.conn).map_err(db("image_color"))
    }

    /// イメージカラーを選ぶ。 `None` は選んでいない状態へ戻す。
    ///
    /// 値が今と同じなら何も書かない。 版も進めない。
    pub fn choose_image_color(&mut self, color: Option<ImageColor>) -> Result<()> {
        self.conn
            .transaction(|c| {
                if current(c)? == color {
                    return Ok(());
                }
                match color {
                    Some(color) => {
                        let name = color.as_str();
                        diesel::insert_into(image_color_settings::table)
                            .values((
                                image_color_settings::id.eq(1),
                                image_color_settings::color.eq(name),
                            ))
                            .on_conflict(image_color_settings::id)
                            .do_update()
                            .set(image_color_settings::color.eq(name))
                            .execute(c)?;
                    }
                    None => {
                        diesel::delete(image_color_settings::table.find(1)).execute(c)?;
                    }
                }
                Ok(())
            })
            .map_err(db("choose_image_color"))
    }
}

impl LedgerSnapshot {
    /// 本人が選んだイメージカラー。 [`Ledger::image_color`] と同じ版。
    pub fn image_color(&mut self) -> Result<Option<ImageColor>> {
        current(self.conn()).map_err(db("image_color"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ledger() -> Ledger {
        Ledger::open_in_memory().expect("開ける")
    }

    #[test]
    fn 選んでいなければ空() {
        assert_eq!(ledger().image_color().expect("読める"), None);
    }

    #[test]
    fn 空から色へ_色から空へ() {
        let mut l = ledger();
        l.choose_image_color(Some(ImageColor::Plum))
            .expect("書ける");
        assert_eq!(l.image_color().expect("読める"), Some(ImageColor::Plum));

        l.choose_image_color(Some(ImageColor::Lime))
            .expect("書ける");
        assert_eq!(l.image_color().expect("読める"), Some(ImageColor::Lime));

        l.choose_image_color(None).expect("書ける");
        assert_eq!(l.image_color().expect("読める"), None);
    }

    #[test]
    fn 台帳には小文字の_radix_名で残る() {
        let mut l = ledger();
        l.choose_image_color(Some(ImageColor::Indigo))
            .expect("書ける");
        let stored = image_color_settings::table
            .select(image_color_settings::color)
            .load::<String>(&mut l.conn)
            .expect("読める");
        assert_eq!(stored, ["indigo"], "戻したら行を消すので、残るのは1行");

        l.choose_image_color(None).expect("書ける");
        let n = image_color_settings::table
            .count()
            .get_result::<i64>(&mut l.conn)
            .expect("数えられる");
        assert_eq!(n, 0, "空は行が無いこと");
    }

    #[test]
    fn 同じ値なら版を進めない() {
        let mut l = ledger();
        let r0 = l.revision().expect("読める");
        l.choose_image_color(None).expect("書ける");
        assert_eq!(l.revision().expect("読める"), r0, "空のまま空");

        l.choose_image_color(Some(ImageColor::Teal))
            .expect("書ける");
        let r1 = l.revision().expect("読める");
        assert_ne!(r1, r0, "選んだら進む");

        l.choose_image_color(Some(ImageColor::Teal))
            .expect("書ける");
        assert_eq!(l.revision().expect("読める"), r1, "同じ色のまま");

        l.choose_image_color(None).expect("書ける");
        assert_ne!(l.revision().expect("読める"), r1, "戻しても進む");
    }

    #[test]
    fn 読めない名前は空として読み_書き換えない() {
        let mut l = ledger();
        diesel::insert_into(image_color_settings::table)
            .values((
                image_color_settings::id.eq(1),
                image_color_settings::color.eq("orange"),
            ))
            .execute(&mut l.conn)
            .expect("書ける");
        assert_eq!(l.image_color().expect("読める"), None);

        // 何も選んでいない状態への「戻す」は、読めない名前を消さない。
        l.choose_image_color(None).expect("書ける");
        let stored = image_color_settings::table
            .select(image_color_settings::color)
            .load::<String>(&mut l.conn)
            .expect("読める");
        assert_eq!(stored, ["orange"]);
    }
}
