//! 確定を伴う意図の受領証と、書き込みを1回だけにする入口（`DEC-NWRM7M`）。

use diesel::connection::{Connection, TransactionManager};
use diesel::prelude::*;
use diesel::sqlite::SqliteConnection;

use super::{Ledger, LedgerError, OperationId, Revision, db};
use crate::schema::{operation_receipts, project_revision};

type Transactions = <SqliteConnection as Connection>::TransactionManager;

/// 確定した意図の受領証。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OperationReceipt {
    /// 処理したあとの版。
    pub revision: Revision,
    /// 意図が返した値。
    pub result: String,
}

/// [`Ledger::apply_once`] の結果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Applied {
    /// この要求で書いた。
    Done(OperationReceipt),
    /// 同じ操作の送り直し。 何も書いていない。
    Replayed(OperationReceipt),
    /// 同じ識別子で別の要求が来た。 何も書いていない。 受領証は先の操作のもの。
    Reused(OperationReceipt),
}

impl Ledger {
    /// 同じ `operation` の意図を、1回だけ書く。
    ///
    /// `apply` の書き込みと受領証は同じトランザクションに入る。 `apply` が中で開く
    /// トランザクションはセーブポイントになる。 `apply` が失敗したら何も残らず、
    /// 送り直しは新しい操作として走る。
    ///
    /// `request` は意図の名前と引数。 同じ要求かどうかは、この文字列で決まる。
    ///
    /// # Errors
    ///
    /// `apply` が失敗した、台帳を書けない。
    pub fn apply_once<E: From<LedgerError>>(
        &mut self,
        operation: &OperationId,
        request: &str,
        apply: impl FnOnce(&mut Self) -> std::result::Result<String, E>,
    ) -> std::result::Result<Applied, E> {
        Transactions::begin_transaction(&mut self.conn).map_err(db("apply_once.begin"))?;
        let applied = self.apply_in_transaction(operation, request, apply);
        match &applied {
            Ok(_) => {
                Transactions::commit_transaction(&mut self.conn).map_err(db("apply_once.commit"))?
            }
            // 戻せなくても、返すのは元の失敗。 接続が壊れていれば次の問い合わせが言う。
            Err(_) => {
                let _ = Transactions::rollback_transaction(&mut self.conn);
            }
        }
        applied
    }

    fn apply_in_transaction<E: From<LedgerError>>(
        &mut self,
        operation: &OperationId,
        request: &str,
        apply: impl FnOnce(&mut Self) -> std::result::Result<String, E>,
    ) -> std::result::Result<Applied, E> {
        let stored = operation_receipts::table
            .find(operation.as_str())
            .select((
                operation_receipts::request,
                operation_receipts::result,
                operation_receipts::revision,
            ))
            .first::<(String, String, i64)>(&mut self.conn)
            .optional()
            .map_err(db("apply_once.load"))?;
        if let Some((first, result, revision)) = stored {
            let receipt = OperationReceipt {
                revision: Revision(revision),
                result,
            };
            return Ok(if first == request {
                Applied::Replayed(receipt)
            } else {
                Applied::Reused(receipt)
            });
        }
        let result = apply(self)?;
        // 受領証の挿入がトリガーで版を1つ進めるので、その後の値を書く。
        let revision = project_revision::table
            .select(project_revision::value)
            .first::<i64>(&mut self.conn)
            .map_err(db("apply_once.revision"))?
            + 1;
        diesel::insert_into(operation_receipts::table)
            .values((
                operation_receipts::operation_id.eq(operation.as_str()),
                operation_receipts::request.eq(request),
                operation_receipts::result.eq(&result),
                operation_receipts::revision.eq(revision),
            ))
            .execute(&mut self.conn)
            .map_err(db("apply_once.insert"))?;
        Ok(Applied::Done(OperationReceipt {
            revision: Revision(revision),
            result,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn choose(l: &mut Ledger, op: &OperationId, request: &str) -> Applied {
        l.apply_once(op, request, |l| {
            l.choose_image_color(Some(koeru_model::image_color::ImageColor::Teal))?;
            Ok::<_, LedgerError>(request.to_owned())
        })
        .expect("書ける")
    }

    #[test]
    fn 同じ操作は1回だけ書き_違う要求は衝突にする() {
        let mut l = Ledger::open_in_memory().expect("開ける");
        let op = OperationId::generate();
        let Applied::Done(first) = choose(&mut l, &op, "a") else {
            unreachable!("1回目は書く")
        };
        assert_eq!(first.revision, l.revision().expect("読める"));
        l.choose_image_color(None).expect("書ける");

        assert_eq!(choose(&mut l, &op, "a"), Applied::Replayed(first.clone()));
        assert_eq!(choose(&mut l, &op, "b"), Applied::Reused(first));
        assert_eq!(l.image_color().expect("読める"), None, "送り直しは書かない");
    }

    #[test]
    fn 失敗した意図は何も残さない() {
        let mut l = Ledger::open_in_memory().expect("開ける");
        let op = OperationId::generate();
        let before = l.revision().expect("読める");
        let failed = l.apply_once(&op, "a", |l| {
            l.choose_image_color(Some(koeru_model::image_color::ImageColor::Teal))?;
            Err::<String, _>(LedgerError::UnknownTake)
        });
        assert!(failed.is_err());
        assert_eq!(l.image_color().expect("読める"), None);
        assert_eq!(l.revision().expect("読める"), before);
        assert!(matches!(choose(&mut l, &op, "a"), Applied::Done(_)));
    }
}
