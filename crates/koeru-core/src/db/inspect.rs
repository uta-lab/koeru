//! 台帳の写しを、移行も回復もせずに調べる。
//!
//! 音源の複製（`koeru_runtime::backup`）が、写したものを確かめるために使う。 古い版の台帳も
//! そのまま読むので、あとの migration が足した表と列は、あるときだけ見る。

use std::path::Path;

use diesel::prelude::*;
use diesel::sql_types::{BigInt, Nullable, Text};
use diesel::sqlite::SqliteConnection;

use super::{
    LedgerError, MigrationState, Result, db, intact, intent, migration_state_of, unopened,
};

/// 台帳が指すテイク。
#[derive(Debug, Clone, PartialEq, Eq, QueryableByName)]
pub struct LedgerTake {
    /// プロジェクトの根からの場所。
    #[diesel(sql_type = Text)]
    pub rel_path: String,
    /// 置いてあるマスターの指紋（`DEC-TTHX27`）。 まだ計算していなければ `None`。
    #[diesel(sql_type = Nullable<Text>)]
    pub master_sha256: Option<String>,
}

/// 台帳の中身について、写しが欠けていないかを判じるのに要ること。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Inspection {
    pub migration: MigrationState,
    /// `integrity_check` と `foreign_key_check` が違反を1つも報告しない。
    pub intact: bool,
    pub takes: Vec<LedgerTake>,
    /// 閉じていない録音の予定。 落ちたあとの録りかけか、いま録っている途中。
    pub unfinished_captures: usize,
}

#[derive(QueryableByName)]
struct Count {
    #[diesel(sql_type = BigInt)]
    n: i64,
}

/// 台帳を調べる。
///
/// **捨ててよい写しにだけ使う。** 読み書きで開くので、`-wal` の中身が本体へ移り、`-shm` ができる。
///
/// # Errors
///
/// SQLite として開けない、問い合わせが失敗する。
pub fn inspect(path: &Path) -> Result<Inspection> {
    // 無いファイルを空の台帳として作らない。
    if !path.is_file() {
        return Err(LedgerError::Open {
            missing: true,
            source: diesel::ConnectionError::BadConnection("no such file".to_owned()),
        });
    }
    let mut conn = SqliteConnection::establish(&path.to_string_lossy()).map_err(unopened)?;
    let migration = migration_state_of(&mut conn)?;
    let intact = intact(&mut conn)?;

    let takes = if has_column(&mut conn, "takes", "rel_path")? {
        let master = if has_column(&mut conn, "takes", "master_sha256")? {
            "master_sha256"
        } else {
            "NULL"
        };
        diesel::sql_query(format!(
            "SELECT rel_path, {master} AS master_sha256 FROM takes ORDER BY id"
        ))
        .load::<LedgerTake>(&mut conn)
        .map_err(db("inspect.takes"))?
    } else {
        Vec::new()
    };

    let unfinished_captures = if has_column(&mut conn, "capture_intents", "state")? {
        use crate::schema::capture_intents::dsl::{capture_intents, state};
        let n: i64 = capture_intents
            .filter(state.eq_any(intent::OPEN_STATES))
            .count()
            .get_result(&mut conn)
            .map_err(db("inspect.capture_intents"))?;
        usize::try_from(n).unwrap_or(usize::MAX)
    } else {
        0
    };

    Ok(Inspection {
        migration,
        intact,
        takes,
        unfinished_captures,
    })
}

fn has_column(conn: &mut SqliteConnection, table: &str, column: &str) -> Result<bool> {
    let found = diesel::sql_query("SELECT COUNT(*) AS n FROM pragma_table_info(?) WHERE name = ?")
        .bind::<Text, _>(table)
        .bind::<Text, _>(column)
        .get_result::<Count>(conn)
        .map_err(db("inspect.has_column"))?;
    Ok(found.n > 0)
}
