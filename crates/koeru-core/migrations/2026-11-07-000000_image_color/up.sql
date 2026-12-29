-- 本人が選んだイメージカラー（DEC-PLT-062、DEC-PLT-065）。
--
-- 音源に1つ。 行が無ければ選んでいない（声から作る色で塗る）。 戻したときは行を消す。
-- 「選んでいない」と「戻した」は区別しない。
-- 色の名前は Radix の色相の小文字（lime、green …）。 11色の一覧は SQL に写さない。
-- 規則は koeru_model::image_color の1箇所に置く。
CREATE TABLE image_color_settings (
    id     INTEGER PRIMARY KEY CHECK (id = 1),
    color  TEXT NOT NULL
) STRICT;

-- 版（DEC-PLT-043）。 全表にトリガーを置く規則に従う（crates/koeru-core/tests/read_snapshot.rs が見る）。
CREATE TRIGGER rev_image_color_settings_ins AFTER INSERT ON image_color_settings BEGIN
  UPDATE project_revision SET value = value + 1 WHERE id = 1;
END;
CREATE TRIGGER rev_image_color_settings_upd AFTER UPDATE ON image_color_settings BEGIN
  UPDATE project_revision SET value = value + 1 WHERE id = 1;
END;
CREATE TRIGGER rev_image_color_settings_del AFTER DELETE ON image_color_settings BEGIN
  UPDATE project_revision SET value = value + 1 WHERE id = 1;
END;
