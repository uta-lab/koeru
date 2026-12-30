-- 確定を伴う意図の受領証（DEC-NWRM7M の operationId）。
--
-- 同じ operation_id の送り直しには、書かずに先の結果を返す。 違う要求は衝突にする。
-- 受領証と、その意図の書き込みは同じトランザクションに入れる。 曲の取り込みは原文も
-- 持つので、別の表（song_imports）。
--
-- 消さない。 消した操作の送り直しは新しい操作に見え、あとの変更を上書きする。
CREATE TABLE operation_receipts (
  operation_id TEXT PRIMARY KEY NOT NULL,
  -- 要求そのもの（意図の名前と引数）。 送り直しと、同じ識別子の別の要求を区別する。
  request      TEXT NOT NULL,
  -- 意図が返した値。 送り直しに同じものを返す。
  result       TEXT NOT NULL,
  -- 処理したあとの版。
  revision     INTEGER NOT NULL
) STRICT;

-- 版（DEC-N1VRYK）。 全表にトリガーを置く規則に従う（crates/koeru-core/tests/read_snapshot.rs が見る）。
CREATE TRIGGER rev_operation_receipts_ins AFTER INSERT ON operation_receipts BEGIN
  UPDATE project_revision SET value = value + 1 WHERE id = 1;
END;
CREATE TRIGGER rev_operation_receipts_upd AFTER UPDATE ON operation_receipts BEGIN
  UPDATE project_revision SET value = value + 1 WHERE id = 1;
END;
CREATE TRIGGER rev_operation_receipts_del AFTER DELETE ON operation_receipts BEGIN
  UPDATE project_revision SET value = value + 1 WHERE id = 1;
END;
