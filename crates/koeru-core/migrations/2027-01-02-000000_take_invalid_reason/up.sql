-- テイクを無効にした理由（REQ-H70YXC、REQ-9CQ937）。
--
-- NULL は理由の記録が無い。 有効なテイクと、この列より前に録った無効なテイクがこれになる。
-- 理由の名前は koeru_core::db::InvalidReason が持つ。 名前を増やしても表を作り直さずに
-- 済むように、ここで一覧にしない。
ALTER TABLE takes ADD COLUMN invalid_reason TEXT
  CHECK (invalid_reason IS NULL OR length(invalid_reason) > 0);
