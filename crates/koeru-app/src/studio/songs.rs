//! 曲。取り込み、中身と状態、キーとバンクへの出し入れ、曲に合わせた録音リストの詰め直し。

use koeru_core::db::OperationId;
use koeru_core::song::{Song, SongStatus};
use koeru_failure::Class;
use koeru_runtime::{importing, recording};

use super::{
    Studio, cell_presets, diagnostic_error, empty_title, full_lists_by_cell, no_song,
    rejection_error, song_status_of, subbank_preset,
};
use crate::error::{AppError, Result};

impl Studio {
    /// 曲ごとの状態（`REQ-WP18MC`, `REQ-TX88WX`, `REQ-0G4YNG`）。
    ///
    /// 収録済み単位が増えるたびに再計算する（`REQ-WP18MC`）。
    /// 手が届く順に並ぶ（追加項目が少ない順、同数なら短い順）。
    #[tracing::instrument(skip(self))]
    pub fn song_status(&mut self) -> Result<Vec<SongStatus>> {
        let preset = self.current_preset()?;
        let open = self.opened_mut()?;
        let rules = open.rules.clone();
        Ok(song_status_of(&mut *open.writer()?, &rules, preset)?)
    }

    /// その曲を歌うために、あと録る行（`REQ-3C7JZY`, `REQ-WP18MC`）。
    ///
    /// フルリストの部分集合として選ぶ。 詰め直さない——必要単位専用の行を
    /// 作り直すと、「曲のために録った分」がフルリストのどこにも当たらなくなり、
    /// 同じ声をもう一度録ることになる。
    ///
    /// **曲から、その行の収録へ直接入るための口**（`DEC-M2SG2E` の横移動）。
    ///
    /// # Errors
    ///
    /// 音源を開いていないとき、その曲がバンクに無いとき、台帳を読めないとき。
    #[tracing::instrument(skip(self))]
    pub fn song_plan(&mut self, id: &str) -> Result<koeru_core::plan::Plan> {
        let preset = self.current_preset()?;
        let open = self.opened_mut()?;
        let rules = open.rules.clone();
        let ledger = &mut *open.writer()?;
        // 必要集合は枠ごと・方式ごとの綴り（`REQ-VQ3NW7`）。 仮名で引くと交わらない。
        let cells = ledger.cells()?;
        let covered = ledger.covered_aliases_by_cell()?;
        let song = ledger
            .songs_in_bank()?
            .into_iter()
            .find(|(sid, _)| sid == id)
            .map(|(_, song)| song)
            .ok_or_else(no_song)?;

        // 足りない綴りを、受け持つ枠ごとにまとめる。 状態（`song_status_of`）と同じ必要集合。
        let mut missing: std::collections::BTreeMap<
            koeru_model::id::SubbankId,
            std::collections::BTreeSet<String>,
        > = std::collections::BTreeMap::new();
        for (cell, alias) in
            song.required_by_cell(&rules, preset.set, &cells, cells.default_color())
        {
            if !covered.get(&cell).is_some_and(|s| s.contains(&alias)) {
                missing.entry(cell).or_default().insert(alias);
            }
        }
        // 枠ごとに、その枠の方式と録音リストで選ぶ。 録る行は足し合わせる。
        let lists = full_lists_by_cell(ledger, &rules, &cells, preset)?;
        let mut plan = koeru_core::plan::Plan {
            rows: Vec::new(),
            covers: 0,
            unreachable: std::collections::BTreeSet::new(),
            seconds: 0.0,
        };
        for (cell, want) in &missing {
            let (Some(here), Some(list)) = (cells.get(*cell), lists.get(cell)) else {
                continue;
            };
            let part = koeru_core::plan::rows_to_cover(&rules, here.method, want, list);
            // 同じ録音リストの枠が並ぶと、同じ行が何度も出る。 行としては1つ。
            for row in part.rows {
                if !plan
                    .rows
                    .iter()
                    .any(|r| r.id == row.id && r.text == row.text)
                {
                    plan.rows.push(row);
                }
            }
            plan.covers += part.covers;
            plan.unreachable.extend(part.unreachable);
            plan.seconds += part.seconds;
        }
        Ok(plan)
    }

    /// UST / USTX を取り込む（`REQ-HY9FJS`）。
    ///
    /// 主経路はこれ。 曲バンクを持たないので、何を目標にするかは本人が決める。
    /// 取り込んだ曲データは配布パッケージに含めない。
    ///
    /// **USTX は1トラックが1曲になる。** 返すのは (識別子, 曲) の並び。
    ///
    /// 歌詞を読めない曲は取り込まない。 `REQ-HY9FJS` が「必要単位集合は
    /// 読み込み時に算出する」と定めている以上、算出できない曲を台帳へ入れると、
    /// 要求が空の曲として「いま歌えます」に並ぶ。**押すまで嘘だと分からない。**
    ///
    /// # Errors
    ///
    /// プロジェクトを開いていない、ファイルを読めない、歌詞を読めない、
    /// 台帳を書けない。
    #[tracing::instrument(
        skip(self, bytes, file_name, titles),
        fields(len = bytes.len(), count = titles.len())
    )]
    pub fn import_songs(
        &mut self,
        bytes: &[u8],
        file_name: &str,
        titles: &[String],
    ) -> Result<Vec<(String, Song)>> {
        let plan = importing::prepare(bytes, file_name)?;
        let open = self.opened()?;
        // 識別子はここで振る。 **画面が振って送る形になるまでの仮の置き場**（`DEC-NWRM7M` の
        // `operationId`、T09 / T11）。 いまは押すたびに新しい操作なので、応答が失われた
        // 送り直しは、まだ二重に取り込む。 取り込みの側（`importing::commit`）は冪等になっている。
        let operation = OperationId::generate();
        // 題は本人が決める（`REQ-HY9FJS`）。 ファイル名から採るのは候補まで。
        match importing::commit(&open.runtime, &open.lease, &operation, &plan, titles)? {
            importing::Outcome::Imported(songs) | importing::Outcome::Replayed(songs) => Ok(songs),
            importing::Outcome::OperationIdReused(_) => Err(AppError::new(
                "song.operation_id_reused",
                Class::Conflict,
                "同じ操作の識別子で、別の取り込みが来た",
            )),
            importing::Outcome::Rejected(r) => Err(rejection_error(r)),
        }
    }

    /// 取り込む前に中身を見る（`REQ-HY9FJS`）。**台帳へ入れない。**
    ///
    /// 題を決めさせるために要る。 ファイル名から採った候補と、
    /// トラックごとのノート数を返し、本人が題を打ってから
    /// [`Self::import_songs`] が確定させる。
    ///
    /// # Errors
    ///
    /// プロジェクトを開いていない、ファイルを読めない、歌詞を読めない。
    #[tracing::instrument(skip(self, bytes, file_name), fields(len = bytes.len()))]
    pub fn song_file_preview(&mut self, bytes: &[u8], file_name: &str) -> Result<Vec<Song>> {
        self.opened()?;
        let plan = importing::prepare(bytes, file_name)?;
        if let Some(d) = plan.diagnostics().first() {
            return Err(diagnostic_error(*d));
        }
        Ok(plan.songs().to_vec())
    }

    /// 曲の題を変える（`REQ-HY9FJS`）。
    ///
    /// 題はファイル名から採るので、そのままでは一覧に並べられないことがある
    /// （`New Project`、`テスト2_final`）。取り込むときにも後からも変えられる。
    ///
    /// # Errors
    ///
    /// プロジェクトを開いていない、その曲がバンクに無い、台帳を書けない。
    #[tracing::instrument(skip(self, id, title))]
    pub fn rename_song(&mut self, id: &str, title: &str) -> Result<()> {
        let title = title.trim();
        if title.is_empty() {
            return Err(empty_title());
        }
        self.writer()?.rename_song(id, title)?;
        Ok(())
    }

    /// 曲のノート列（`REQ-HY9FJS` (a)(b)）。
    ///
    /// 範囲を選ぶ画面が要る。 どの拍がどの歌詞かが見えないと、
    /// 「サビだけ」を指せない。
    ///
    /// # Errors
    ///
    /// プロジェクトを開いていない、その曲がバンクに無い。
    #[tracing::instrument(skip(self, id))]
    pub fn song_notes(&mut self, id: &str) -> Result<Vec<koeru_core::song::Note>> {
        self.writer()?
            .songs_in_bank()?
            .into_iter()
            .find(|(sid, _)| sid == id)
            .map(|(_, s)| s.notes)
            .ok_or_else(no_song)
    }

    /// 選んだノート群から録音リストを詰め直す（`REQ-3C7JZY`, `DEC-1PBZ93`）。
    ///
    /// `selections` は `(曲 ID, [開始, 終了) の並び)`。 範囲が空なら曲全体。
    /// 複数の曲から選べる——自分の曲バンクを構成して、その集合に対する
    /// 被覆を狙う（`REQ-HY9FJS`）。
    ///
    /// **フルリストの部分集合に限らない。** 選択が要求するエイリアスだけを
    /// 覆う行を作るので、行の途中を読まされない。詰め直した行が生む綴りは
    /// フルリストと同じなので、録った分はそのままフル方式の被覆に効く。
    ///
    /// 台帳へは足すだけ。 既にある行は消さない——録ったものが消える。
    ///
    /// # Errors
    ///
    /// プロジェクトを開いていない、曲がバンクに無い、歌詞を読めない、
    /// リストを作れない、台帳を書けない。
    #[tracing::instrument(skip(self, selections), fields(songs = selections.len()))]
    pub fn repack_for_selection(
        &mut self,
        selections: &[(String, Vec<(usize, usize)>)],
    ) -> Result<usize> {
        let preset = self.current_preset()?;
        let rules = self.current_rules()?;
        // 収録音高・声色・方式は枠が持つ（`REQ-QSVF0D`, `DEC-SN979J`）。
        let tones = self.writer()?.recording_tones()?;
        let cells = self.writer()?.cells()?;
        let presets = cell_presets(&mut *self.writer()?, preset)?;
        let songs = self.writer()?.songs_in_bank()?;
        // 要るものは（枠, 綴り）の組（`REQ-VQ3NW7`）。 ノートを受け持つ枠でだけ、その枠の
        // 方式の綴りが要る。
        //
        // **全部の音高に同じ行を入れていた。** 低い曲を選んでも、使わない高い
        // 区画の行まで読ませることになる。
        let mut required: std::collections::BTreeSet<(koeru_model::id::SubbankId, String)> =
            std::collections::BTreeSet::new();
        for (id, ranges) in selections {
            let song = songs
                .iter()
                .find(|(sid, _)| sid == id)
                .map(|(_, s)| s)
                .ok_or_else(no_song)?;
            let part = if ranges.is_empty() {
                song.clone()
            } else {
                song.select(ranges)
            };
            required.extend(part.required_by_cell(
                &rules,
                preset.set,
                &cells,
                cells.default_color(),
            ));
        }

        // 一度録った綴りは読ませない（`DEC-V4M7BS`）。 まだ録っていない詰め直しの
        // 行が既に作る綴りも除く——選び直すたびに同じ綴りを別の行でもう一度読ませない。
        let covered = self.writer()?.covered_aliases_by_cell()?;
        let suffixed = tones.len() > 1;
        // 返すのは台帳に実際に入った行の数。 **作った数を返していた**ので、
        // 同じ範囲を2度詰め直しても「N 行を足しました」と出ていた
        // ——既にある行は飛ばすので、台帳は増えていない。
        let mut added = 0;
        for cell in cells.as_slice() {
            // 被覆は枠で数える。 声色や方式の違う枠が同じ音階にあっても、混ぜない。
            let waiting: std::collections::BTreeSet<String> = self
                .writer()?
                .untaken_rows(cell.id, koeru_core::db::RowOrigin::Repack)?
                .into_iter()
                .flat_map(|(_, a)| a)
                .collect();
            let want: std::collections::BTreeSet<String> = required
                .iter()
                .filter(|(c, a)| {
                    *c == cell.id
                        && !waiting.contains(a)
                        && !covered.get(c).is_some_and(|s| s.contains(a))
                })
                .map(|(_, a)| a.clone())
                .collect();
            if want.is_empty() {
                continue;
            }
            // 行はその枠の方式プリセットが作る。 方式の違う枠へ、別の方式の行を入れない。
            let here = presets.get(&cell.id).copied().unwrap_or(preset);
            let rows = here
                .reclist_for(&rules, &want)
                .map_err(AppError::from_failure)?;
            added += self.writer()?.install_rows(
                &rows,
                &rules,
                cell.method,
                cell.id,
                suffixed,
                koeru_core::db::RowOrigin::Repack,
            )?;
        }
        tracing::info!(count = added, "選択から録音リストを詰め直した");
        Ok(added)
    }

    /// 録った行と別の出どころの、まだ録っていない行を組み直す（`DEC-V4M7BS`）。
    ///
    /// フルリストの行を録ったら詰め直しの行を、詰め直しの行を録ったらフルリストの
    /// 行を、まだ録っていない綴りだけを覆う行へ作り直す。**一度録った綴りを
    /// 二度読ませない。** 曲のために録った `さ` を、フルリストの「さしすせそ」で
    /// もう一度読ませていた。
    ///
    /// 録っている側は組み直さない。 本人が読み進めている並びが、読むたびに
    /// 足元で変わる。組み直すのはテイクを1本も持たない行だけ（`Ledger::untaken_rows`）。
    pub(super) fn reconcile_other_origin(&mut self, row_id: &str) -> Result<()> {
        let project_preset = self.current_preset()?;
        let rules = self.current_rules()?;
        let ledger = &mut *self.writer()?;
        let origin = ledger.row_origin(row_id)?.other();
        // 組み直すのは録った行の枠だけ。 同じ音階でも、声色の違う枠の行は動かさない。
        let subbank = ledger.row_subbank(row_id)?;
        let preset = subbank_preset(ledger, subbank)?.unwrap_or(project_preset);
        let waiting = ledger.untaken_rows(subbank, origin)?;
        let covered = ledger
            .covered_aliases_by_cell()?
            .remove(&subbank)
            .unwrap_or_default();
        // 録った綴りを1つも含まないなら、組み直しても同じ行になる。
        if !waiting
            .iter()
            .any(|(_, a)| a.iter().any(|x| covered.contains(x)))
        {
            return Ok(());
        }
        let want: std::collections::BTreeSet<String> = waiting
            .iter()
            .flat_map(|(_, a)| a.iter())
            .filter(|a| !covered.contains(*a))
            .cloned()
            .collect();
        let rows = if want.is_empty() {
            Vec::new()
        } else {
            preset
                .reclist_for(&rules, &want)
                .map_err(AppError::from_failure)?
        };
        let suffixed = ledger.recording_tones()?.len() > 1;
        ledger.replace_untaken_rows(&rows, &rules, preset.method, subbank, suffixed, origin)?;
        tracing::info!(
            rows = rows.len(),
            count = waiting.len(),
            "まだ録っていない行を組み直した"
        );
        Ok(())
    }

    /// 取り込んだ曲すべて（`REQ-HY9FJS`）。バンクに入っているかを添える。
    ///
    /// 歌える曲の一覧（[`Self::song_status`]）とは別。 あちらはバンクの中だけを
    /// 見せる。ここはバンクを組み替えるための一覧なので、外した曲も並ぶ。
    ///
    /// # Errors
    ///
    /// プロジェクトを開いていない、台帳を読めない。
    #[tracing::instrument(skip(self))]
    pub fn all_songs(&mut self) -> Result<Vec<(String, Song, bool)>> {
        Ok(self.writer()?.all_songs()?)
    }

    /// 曲のキーを決める（`REQ-111XHB`, `DEC-0578FF`）。
    ///
    /// **自動では動かさない。** 勧めはするが、当てるのは本人の操作だけ。
    /// 1オクターブの上下までに収める——それを超える移調は、元の曲と別の曲になる。
    ///
    /// # Errors
    ///
    /// プロジェクトを開いていない、範囲の外、台帳を書けない。
    // `semitones` は skip していないので自動で載る。宣言し直すと空の欄が増える。
    #[tracing::instrument(skip(self, id))]
    pub fn set_song_transpose(&mut self, id: &str, semitones: i32) -> Result<()> {
        if !(-12..=12).contains(&semitones) {
            return Err(AppError::new(
                "song.transpose_out_of_range",
                Class::InvalidInput,
                "移調は1オクターブの上下まで",
            ));
        }
        let open = self.opened()?;
        let mut ledger = open.writer()?;
        ledger.set_song_transpose(id, semitones)?;
        // 移調すると、ノートを受け持つ枠が変わり、要る綴りが揃うことがある。
        recording::follow_order(&mut ledger, open.dir());
        Ok(())
    }

    /// 曲をバンクから外す／戻す（`REQ-HY9FJS`）。曲そのものは消さない。
    #[tracing::instrument(skip(self))]
    pub fn set_song_in_bank(&mut self, id: &str, in_bank: bool) -> Result<()> {
        let open = self.opened()?;
        let mut ledger = open.writer()?;
        ledger.set_song_in_bank(id, in_bank)?;
        recording::follow_order(&mut ledger, open.dir());
        Ok(())
    }
}
