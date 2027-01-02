//! 曲。取り込み、中身と状態、バンクへの出し入れ、曲に合わせた録音リストの詰め直し。

use koeru_core::db::OperationId;
use koeru_core::song::{Song, SongStatus};
use koeru_failure::Class;
use koeru_runtime::{importing, repertoire};

use super::{Studio, diagnostic_error, no_song, rejection_error, song_status_of, subbank_preset};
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

    /// 曲の題を変える（`REQ-HY9FJS`、[`repertoire::rename`]）。
    ///
    /// # Errors
    ///
    /// プロジェクトを開いていない、題が空、その曲が台帳に無い、台帳を書けない。
    #[tracing::instrument(skip(self, id, title))]
    pub fn rename_song(&mut self, id: &str, title: &str) -> Result<()> {
        repertoire::rename(&mut *self.writer()?, id, title)?.map_err(AppError::from_failure)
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

    /// 選んだノート群から録音リストを詰め直す（[`repertoire::repack`]）。
    ///
    /// `selections` は `(曲 ID, [開始, 終了) の並び)`。 範囲が空なら曲全体。
    ///
    /// # Errors
    ///
    /// プロジェクトを開いていない、曲がバンクに無い、リストを作れない、台帳を書けない。
    #[tracing::instrument(skip(self, selections), fields(songs = selections.len()))]
    pub fn repack_for_selection(
        &mut self,
        selections: &[(String, Vec<(usize, usize)>)],
    ) -> Result<usize> {
        let preset = self.current_preset()?;
        let rules = self.current_rules()?;
        let selections: Vec<_> = selections
            .iter()
            .map(|(song, ranges)| repertoire::Selection {
                song: song.clone(),
                ranges: ranges.clone(),
            })
            .collect();
        repertoire::repack(&mut *self.writer()?, &rules, preset, &selections)
            .map_err(AppError::from_failure)?
            .map_err(AppError::from_failure)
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

    /// 曲のキーを決める（[`repertoire::transpose`]）。
    ///
    /// # Errors
    ///
    /// プロジェクトを開いていない、範囲の外、その曲が台帳に無い、台帳を書けない。
    // `semitones` は skip していないので自動で載る。宣言し直すと空の欄が増える。
    #[tracing::instrument(skip(self, id))]
    pub fn set_song_transpose(&mut self, id: &str, semitones: i32) -> Result<()> {
        let open = self.opened()?;
        repertoire::transpose(&mut *open.writer()?, open.dir(), id, semitones)?
            .map_err(AppError::from_failure)
    }

    /// 曲をバンクから外す／戻す（[`repertoire::set_in_bank`]）。
    ///
    /// # Errors
    ///
    /// プロジェクトを開いていない、その曲が台帳に無い、台帳を書けない。
    #[tracing::instrument(skip(self))]
    pub fn set_song_in_bank(&mut self, id: &str, in_bank: bool) -> Result<()> {
        let open = self.opened()?;
        repertoire::set_in_bank(&mut *open.writer()?, open.dir(), id, in_bank)?
            .map_err(AppError::from_failure)
    }
}
