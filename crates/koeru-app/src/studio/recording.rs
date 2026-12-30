//! 収録。残量の見積もり、録る順、ガイドと音高の提示、テイクの開始と確定、採用と名前。

use std::path::PathBuf;

use koeru_audio::backend::current as mac;
use koeru_audio::wav::MASTER_RATE_HZ;
use koeru_core::db::{CaptureId, Commit, CommitRequest, NewIntent, OperationId};
use koeru_core::guide::{self, GuideSpec, GuideTempo};
use koeru_failure::Class;
use koeru_model::id::SubbankId;
use koeru_runtime::time::now_rfc3339;

use super::{
    ActiveCapture, Finish, GuideTempoChange, SpaceEstimate, Studio, TakeResult, no_stream,
    song_status_of,
};
use crate::capture_lease::{TakeGaps, TakeGuard};
use crate::error::{AppError, Result};
use crate::pump::PREROLL_MS;
use crate::storage;
use crate::take_analysis::TakeFacts;

impl Studio {
    /// 残り全部を録り切れるかを見積もる（`OBL-ZD1SGQ`, `REQ-GF2NTS`）。
    ///
    /// 入る分だけ録らせる。 3時間の収録の途中で埋まると、その日の作業を失う。
    /// 判定は状態機械が一度だけ行い、選ばせない。
    ///
    /// 残量を引けない環境では「足りる」として通す。 引けないだけで
    /// 収録できなくなるほうが困る（`REQ-6BHMK8` は残量不足を止めるもので、
    /// 残量が読めないことを止めるものではない）。
    #[tracing::instrument(skip(self))]
    pub fn estimate_space(&mut self) -> Result<SpaceEstimate> {
        self.capture().ok_or_else(no_stream)?;
        let rate = MASTER_RATE_HZ;
        let root = self.opened()?.dir().root().to_path_buf();
        let remaining = self.writer()?.remaining_rows()?;

        let required = storage::required_bytes(remaining, rate);
        let available = storage::available_bytes(&root);
        self.session
            .estimate_space(required, available.unwrap_or(u64::MAX))?;

        // 足りないときは「その残量で何件録れるか」を出す（`REQ-GF2NTS`）。
        // 「足りません」だけでは、何を削れば足りるのか分からない。
        let fits = available.map_or(remaining, |a| storage::rows_that_fit(a, rate));
        Ok(SpaceEstimate {
            remaining_rows: remaining,
            required_bytes: required,
            available_bytes: available,
            rows_that_fit: fits.min(remaining),
        })
    }

    /// 次のテイクを始めてよいだけの残量があるか（`REQ-GF2NTS`）。
    ///
    /// 進行中のテイクは最後まで録りきる。 止めるのは次を始めるところだけ。
    #[tracing::instrument(skip(self))]
    pub fn has_room_for_one_more(&mut self) -> Result<bool> {
        self.capture().ok_or_else(no_stream)?;
        let rate = MASTER_RATE_HZ;
        let root = self.opened()?.dir().root().to_path_buf();
        // 引けない環境では止めない。
        let Some(available) = storage::available_bytes(&root) else {
            return Ok(true);
        };
        Ok(available >= storage::required_bytes(1, rate))
    }

    /// 音高を鳴らす（`REQ-XED0WY` の音高提示）。
    ///
    /// 回り込みが確かめられていなければ鳴らさない（`REQ-6BHMK8`）。
    /// 鳴らしたものが全テイクに混じる。
    #[tracing::instrument(skip(self))]
    pub fn play_pitch(&mut self, midi: i32) -> Result<()> {
        match self.leak {
            None => {
                // 収録セッションの前提と同じ（`INV-05B33B`）。 code を2つ名乗らない。
                return Err(AppError::from(koeru_audio::SessionError::LeakNotChecked)
                    .saying("先に回り込みを確かめてほしい"));
            }
            Some(l) if l.leaking => {
                return Err(AppError::new(
                    "recording.guide_leaks",
                    Class::Rejected,
                    "ガイドが録音へ回り込むので鳴らさない",
                ));
            }
            Some(_) => {}
        }
        self.require_stream()?;
        let rate = MASTER_RATE_HZ;
        let pcm = guide::render(&GuideSpec::pitch_reference(), midi, rate);
        // 先に止める。 単一の出力枠を取り合う（`DEC-7E2BE7`）ので、
        // 曲の試唱が鳴っていればここで止まる。
        self.output.stop();
        let ms = crate::playback_lease::clip_ms(pcm.len(), rate);
        self.output.set_clip(mac::play(pcm, rate)?, ms);
        Ok(())
    }

    /// いま録るべき行の収録を始める。
    ///
    /// 押した瞬間より前へ遡って書きはじめる（`REQ-GDEXJ3`）。
    /// 人は「録音」を押してから息を吸わない。指示の時点から書くと語頭が欠ける。
    #[tracing::instrument(skip(self))]
    pub fn start_take(&mut self) -> Result<String> {
        self.start_take_in(None)
    }

    /// 枠を指して、その枠で次に録る行の収録を始める（`DEC-SN979J`）。 `None` なら
    /// 全部の枠を通した録る順の先頭から（[`Studio::start_take`]）。
    ///
    /// # Errors
    ///
    /// その枠に録る行がもう無い、収録を始められない。
    #[tracing::instrument(skip(self, subbank))]
    pub fn start_take_in(&mut self, subbank: Option<SubbankId>) -> Result<String> {
        // 録るのは提示順の先頭（`REQ-H7KYYF`）。 **正準順で引いていた**
        // ——曲バンク優先を選んでも、録り始めるのは常に ordinal の最小だった。
        let row_id = self
            .next_row_in(subbank)?
            .ok_or_else(|| {
                AppError::new(
                    "app.nothing_to_record",
                    Class::Rejected,
                    "録るべき行がもう無い",
                )
            })?
            .0;
        self.start_take_for(&row_id)
    }

    /// 次に録る行を、提示順の先頭から引く（`REQ-H7KYYF`, `REQ-VCSD03`）。
    ///
    /// `REQ-H7KYYF` は「変わるのは『次に何を録るか』の並びだけ」と定めている。
    /// **一覧の並び替えだけに使っていた。** 次のフレーズの札も録音の開始も
    /// 台帳の正準順（`Ledger::next_row`）で引いていたので、モードを
    /// 切り替えても録る順は動かなかった。
    ///
    /// 提示順が空なら正準順へ落ちる。 提示は未収録の行だけを並べるので、
    /// 除外や再生成で空になっても、録れる行が残っていれば録れる。
    pub(super) fn next_presented_row(&mut self) -> Result<Option<(String, String)>> {
        self.next_row_in(None)
    }

    /// 枠の中で次に録る行（`REQ-H7KYYF`, `DEC-SN979J`）。 `None` なら全部の枠から。
    ///
    /// 提示順の先頭で、空なら枠の正準順へ落ちる。 画面が「次の行」に出す
    /// [`Studio::recording_order_in`] の先頭と同じ行を返す。
    ///
    /// # Errors
    ///
    /// プロジェクトを開いていない、台帳を読めない。
    pub fn next_row_in(&mut self, subbank: Option<SubbankId>) -> Result<Option<(String, String)>> {
        let (_, order) = self.recording_order_in(subbank)?;
        let open = self.opened_mut()?;
        for id in order {
            // 提示順は台帳の行 ID で来る（多音階なら `s001@G3`）。 音高を
            // 跨いだ並びは `recording_order` が決めるので、ここは先頭から引くだけ。
            if let Some(text) = open.writer()?.unrecorded_row_text(&id)? {
                return Ok(Some((id, text)));
            }
        }
        match subbank {
            Some(id) => open.writer()?.next_row_of(id).map_err(Into::into),
            None => open.writer()?.next_row().map_err(Into::into),
        }
    }

    /// 全部の行と、そのテイク（`REQ-TZ67WK`, `REQ-XZ0PTZ`）。
    ///
    /// 録り直しの一覧。 採用を戻すのにも使う。
    ///
    /// # Errors
    ///
    /// プロジェクトを開いていない、台帳を読めない。
    #[tracing::instrument(skip(self))]
    pub fn rows_with_takes(&mut self) -> Result<Vec<koeru_core::db::RowTakes>> {
        Ok(self.writer()?.rows_with_takes()?)
    }

    /// 対象音高の基準音を鳴らす（`REQ-RBX08S`）。
    ///
    /// > フレーズの収録開始前に対象音高の基準音を必ず鳴らす
    /// > （既定 1000 ms、正弦波またはガイド音源の該当音階ファイル）
    ///
    /// 回り込みが分かっているときは鳴らさない（`REQ-6BHMK8`）。 スピーカから
    /// 出すと、そのままマイクへ入って収録に混ざる。
    ///
    /// # Errors
    ///
    /// 出力を開けないとき。**鳴らせないことは収録を止める理由にしない**——
    /// 記録して進む。
    #[tracing::instrument(skip(self))]
    pub fn play_tone_reference(&mut self, midi: i32) -> Result<()> {
        if Self::output_kind().definitely_speakers() || self.leak.is_some_and(|l| l.leaking) {
            tracing::info!(midi, "回り込むので基準音を鳴らさない");
            return Ok(());
        }
        let spec = koeru_core::guide::GuideSpec::tone_reference();
        let pcm = koeru_core::guide::render(&spec, midi, MASTER_RATE_HZ);
        self.output.stop();
        let ms = crate::playback_lease::clip_ms(pcm.len(), MASTER_RATE_HZ);
        self.output.set_clip(mac::play(pcm, MASTER_RATE_HZ)?, ms);
        Ok(())
    }

    /// いまの録る順と、その並び（`REQ-H7KYYF`）。
    ///
    /// 台帳は書き換えない。 返すのは「次に何を録るか」の並びだけで、
    /// 録音リストの正準順も行集合も動かない。
    ///
    /// 曲バンクが空か、全曲が完全になったら被覆効率へ移る。 ただし本人が
    /// 明示的に選んでいれば動かさない（`REQ-H7KYYF` の (b)）。
    ///
    /// # Errors
    ///
    /// プロジェクトを開いていない、台帳を読めない。
    #[tracing::instrument(skip(self))]
    pub fn recording_order(&mut self) -> Result<(koeru_core::order::Mode, Vec<String>)> {
        let preset = self.current_preset()?;
        let rules = self.current_rules()?;
        let (stored, pinned) = self.writer()?.recording_order()?;
        let status = song_status_of(&mut *self.writer()?, &rules, preset)?;
        let empty = status.is_empty();
        // 「完全」は必要単位がすべて収録済みのこと（`REQ-H7KYYF` の (a)）。
        //
        // **歌えるかで見ていた。** 歌えるかは音域も含むので、収録音高から遠い曲が
        // 1つでもバンクにあると決して満たされず、自動の切り替えが起きなかった
        // ——その曲の音域は、どの行を録っても変わらない。
        let complete = !empty && status.iter().all(|s| s.missing_units == 0);

        let mode = if pinned || !koeru_core::order::auto_switches(empty, complete) {
            stored
        } else {
            koeru_core::order::Mode::CoverageEfficiency
        };
        if mode != stored {
            // 自動の移行では `pinned` を立てない。 立てると本人が選んだことになる。
            self.writer()?.set_recording_order(mode, false)?;
        }

        let rows = self.writer()?.rows_with_takes()?;
        let recorded: std::collections::BTreeSet<String> = rows
            .iter()
            .filter(|r| r.adopted.is_some())
            .map(|r| r.row_id.clone())
            .collect();
        let cells = self.writer()?.cells()?;
        // 曲が要る綴りは、そのノートを受け持つ枠ごとに（`REQ-VQ3NW7`, `DEC-SN979J`, `DEC-9VVVG0`）。
        let mut song_required: std::collections::BTreeMap<
            koeru_model::id::SubbankId,
            std::collections::BTreeSet<String>,
        > = std::collections::BTreeMap::new();
        let bank = self.writer()?.songs_in_bank()?;
        for (_, song) in bank {
            for (c, a) in song.required_by_cell(&rules, preset.set, &cells, cells.default_color()) {
                song_required.entry(c).or_default().insert(a);
            }
        }
        // 並べるのは台帳の行（`REQ-H7KYYF`, `DEC-V4M7BS`）。
        //
        // **プリセットから生成し直したリストを並べていた。** 詰め直した行も、
        // 録った綴りに合わせて組み直した行も一度も並ばず、録り終えた綴りを
        // もう一度読ませるフルリストの行が出続けた。
        let listed = self.writer()?.listed_rows(preset.set)?;

        // 枠ごとに並べ、枠の並びの順に繋ぐ（`REQ-M5YW6F`, `REQ-TWR4K4`）。
        //
        // **音高を跨いで1本で並べていた。** 被覆を和集合で渡したので、1音高を
        // 録り終えると全部の綴りが揃ったことになり、残りの音高ではどの行も
        // 点が 0——モードに関係なく正準順へ戻っていた。
        //
        // 枠の並びは録る順の既定で、移行した音源では収録音高の昇順と同じ。 並べ直すのは、
        // 各枠の中だけ。 点数は枠の方式で数える——方式の違う枠の綴りを混ぜない。
        let by_cell = self.writer()?.covered_aliases_by_cell()?;
        let empty = std::collections::BTreeSet::new();
        let mut order = Vec::new();
        for cell in cells.as_slice() {
            let here: Vec<koeru_core::reclist::Row> = listed
                .iter()
                .filter(|(c, _)| *c == cell.id)
                .map(|(_, r)| r.clone())
                .collect();
            order.extend(koeru_core::order::present(
                &rules,
                mode,
                cell.method,
                &here,
                &recorded,
                by_cell.get(&cell.id).unwrap_or(&empty),
                song_required.get(&cell.id).unwrap_or(&empty),
            ));
        }
        Ok((mode, order))
    }

    /// 枠の中の録る順（`REQ-H7KYYF`, `DEC-SN979J`）。 `None` なら全部の枠を通した順。
    ///
    /// 並べ方は [`Studio::recording_order`] のまま。 枠で絞るのは、並べたあとに1回だけ。
    /// 枠ごとに並べ直すと、曲バンク優先の点が枠をまたいで比べられなくなる。
    ///
    /// # Errors
    ///
    /// プロジェクトを開いていない、台帳を読めない。
    #[tracing::instrument(skip(self, subbank))]
    pub fn recording_order_in(
        &mut self,
        subbank: Option<SubbankId>,
    ) -> Result<(koeru_core::order::Mode, Vec<String>)> {
        let (mode, mut order) = self.recording_order()?;
        if let Some(id) = subbank {
            let inside: std::collections::BTreeSet<String> = self
                .writer()?
                .rows_with_takes()?
                .into_iter()
                .filter(|r| r.subbank == id)
                .map(|r| r.row_id)
                .collect();
            order.retain(|row| inside.contains(row));
        }
        Ok((mode, order))
    }

    /// 録る順を本人の操作で切り替える（`REQ-H7KYYF` の (b)）。
    ///
    /// 可逆。 被覆効率から曲バンク優先へも戻せる。
    ///
    /// # Errors
    ///
    /// プロジェクトを開いていない、台帳を書けない。
    #[tracing::instrument(skip(self), fields(mode = mode.as_str()))]
    pub fn set_recording_order(&mut self, mode: koeru_core::order::Mode) -> Result<()> {
        Ok(self.writer()?.set_recording_order(mode, true)?)
    }

    /// ガイドのテンポ（`REQ-XED0WY`、`DEC-0XVAY6`）。 本人が変えていなければ既定。
    ///
    /// # Errors
    ///
    /// プロジェクトを開いていない、台帳を読めない。
    #[tracing::instrument(skip(self))]
    pub fn guide_tempo(&self) -> Result<GuideTempo> {
        Ok(self.writer()?.guide_tempo()?)
    }

    /// ガイドのテンポを変える（`DEC-0XVAY6`）。 録ったテイクは変えない。
    ///
    /// 収録セッションを始めていれば切って始め直す（`REQ-RJ3JMN`）。 テイクは属する
    /// セッションのテンポで録られたことになるので、1つのセッションの中でテンポを変えない。
    /// 録っている途中は変えない——そのテイクは録り始めたセッションに属する。
    ///
    /// # Errors
    ///
    /// プロジェクトを開いていない、台帳を書けない。
    #[tracing::instrument(skip(self, tempo))]
    pub fn set_guide_tempo(&mut self, tempo: GuideTempo) -> Result<GuideTempoChange> {
        if self.recording.is_some() {
            return Ok(GuideTempoChange::Recording);
        }
        let open = self.opened_mut()?;
        let session = (open.session_id != 0).then_some(open.session_id);
        let started = open
            .writer()?
            .set_guide_tempo(tempo, session, &now_rfc3339())?;
        if let Some(started) = started {
            open.session_id = started;
        }
        Ok(GuideTempoChange::Set(tempo))
    }

    /// 1フレーズぶんのガイド。 テンポは台帳にある本人の値（`REQ-XED0WY`）。
    ///
    /// # Errors
    ///
    /// プロジェクトを開いていない、台帳を読めない。
    pub fn phrase_guide(&self, moras: u32) -> Result<GuideSpec> {
        Ok(GuideSpec::phrase(self.guide_tempo()?, moras))
    }

    /// 採用テイクを切り替える（`REQ-XZ0PTZ`）。
    ///
    /// カバレッジは変わらない。 行が生む単位は行が持っていて、テイクに依らない。
    /// 変わるのは原音設定の値だけ。だから再アライメントも要らない——
    /// oto はテイクごとに導出済みで、切り替えれば付いてくる。
    ///
    /// # Errors
    ///
    /// プロジェクトを開いていない、その行にそのテイクが無い。
    #[tracing::instrument(skip(self))]
    pub fn adopt_take(&mut self, row_id: &str, take_id: i32) -> Result<()> {
        self.writer()?.adopt_take(row_id, take_id)?;
        // 書き出したあとに採用を動かしたなら、次の書き出しへ進める。
        self.start_new_export_generation()?;
        // 書き出しに出るエントリが変わったので、キューを組み直す。
        //
        // **忘れると、確認も編集も書き出しも、採用していない世代の行へ向く。**
        // `review_takes` は採用したテイクを指しているので、切り替えたあとも
        // 古い世代を握ったままになる。組み直すと、その世代が自分で持っている
        // 状態と固定が載る——世代ごとに別の人の手が入っていることがある。
        self.refresh_review()?;
        // 試唱のキャッシュは消さなくてよい。 鍵に素材の内容ハッシュが
        // 入っているので、テイクが変われば別の鍵になり、古い結果は使われない。
        self.prerender_songs();
        Ok(())
    }

    /// 行を指定して録る。録り直しの入口（`REQ-TZ67WK`, `REQ-XZ0PTZ`, `REQ-1ZH3EF`）。
    ///
    /// 既存のテイクを消さない。 世代を1つ足して積み、
    /// `finish_take` が採用を新しい方へ切り替える。過去のテイクは非採用として残り、
    /// [`Self::adopt_take`] でいつでも戻せる。
    ///
    /// 書きかけを開く前に、どの行をどの収録セッションで録るかを台帳へ予定として書く
    /// （`DEC-D5XY1C`）。 途中で落ちても、残った WAV がどの録音かを予定から示せる。
    ///
    /// # Errors
    ///
    /// 収録中、ストリームが開いていない、その行が無い、残量が足りない、
    /// 落ちたときの予定に印を付けられずに残っている。
    #[tracing::instrument(skip(self))]
    pub fn start_take_for(&mut self, row_id: &str) -> Result<String> {
        if self.recording.is_some() {
            return Err(AppError::new(
                "app.already_recording",
                Class::Rejected,
                "すでに収録中",
            ));
        }
        // ストリームが開いていることだけ確かめる。 レートは持ち回さない——
        // マスターは常に 44100 で、変換は pump が1回だけ行う（`REQ-GV2THK`）。
        self.require_stream()?;
        // 遡る起点は指示の時点で取る（`REQ-GDEXJ3`）。 このあと台帳を読み、予定を書くので、
        // 排出スレッドが開始を受け取った時点から遡ると、そのぶん語頭が欠ける。
        let from = self.pump().ok_or_else(no_stream)?.position();
        let (root, audio_dir, session_id) = {
            let open = self.opened()?;
            (
                open.dir().root().to_path_buf(),
                open.dir().audio_dir(),
                open.session_id,
            )
        };
        let row_id = row_id.to_owned();
        // **知らない行では始めない。** 名前を打ち間違えたまま録ると、
        // 台帳に載らないファイルができる。
        self.writer()?.row_state(&row_id)?;

        // 多音階では、収録開始前に対象音高の基準音を必ず鳴らす（`REQ-RBX08S`）。
        //
        // **省略できない。** 3本を行き来すると、いま何を録っているのかを
        // 音で確かめる手が要る。回り込みが分かっているときは鳴らさない
        // （`REQ-6BHMK8`。ガイドが録音に入る）。
        let tones = self.writer()?.recording_tones()?;
        if tones.len() > 1 {
            let tone = self.writer()?.row_tone(&row_id)?;
            self.play_tone_reference(tone)?;
        }

        // 世代を名前に入れる。 録り直しても既存の WAV を上書きしない（`REQ-G2ZAEP`）。
        let generation = self.writer()?.takes_of(&row_id)?.len() + 1;
        // 音高ごとのサブディレクトリへ置く（`REQ-8KSMYN`）。
        // 収録後に別ディレクトリへ移す処理は持たない。
        let dir = if tones.len() > 1 {
            let tone = self.writer()?.row_tone(&row_id)?;
            audio_dir.join(koeru_core::tone::name(tone))
        } else {
            audio_dir.clone()
        };
        // 孤児・書きかけ・予定が持つ名前を避ける。 同じ名前へ rename すると孤児を上書きする。
        let path = koeru_core::capture::free_take_path(
            &mut *self.writer()?,
            &root,
            &dir,
            &row_id,
            generation,
        )
        .map_err(AppError::from_failure)?;

        // 残りが1テイクぶんを割ったら、次を始めさせない（`REQ-GF2NTS`）。
        // 進行中のテイクは最後まで録りきるので、止めるのはここだけ。
        if !self.has_room_for_one_more()? {
            // 収録セッションの前提と同じ（`REQ-GF2NTS`）。 code を2つ名乗らない。
            return Err(AppError::from(koeru_audio::SessionError::NotEnoughSpace)
                .saying("保存先の残量が1テイクぶんを割った"));
        }

        // 遡れる分が足りないことは止める理由にしない。 記録して進む。
        // 収録画面に入った直後は、まだプリロールが溜まりきっていない。
        let held = self.preroll_ms();
        if held < PREROLL_MS {
            tracing::warn!(
                held_ms = held,
                want_ms = PREROLL_MS,
                "プリロールが溜まりきっていない"
            );
        }

        // 録る前に予定を書く（`DEC-D5XY1C`）。 どの行を、どの収録セッションで録るか。
        let capture = CaptureId::generate();
        self.writer()?.declare_capture(&NewIntent {
            capture: &capture,
            row_id: &row_id,
            session_id,
            rel_path: &koeru_core::capture::rel_path(&root, &path),
            declared_at: &now_rfc3339(),
        })?;
        // ここから先で始められなければ、予定に場所を見て印を付ける。 付けないと予定が
        // 録音中のまま残り、次の録音の予定を書けない。
        let guard = match self.begin_capture(path, from) {
            Ok(guard) => guard,
            Err(e) => {
                self.settle_capture(&capture);
                return Err(e);
            }
        };

        self.recording = Some(ActiveCapture {
            row_id: row_id.clone(),
            capture,
            guard,
        });
        Ok(row_id)
    }

    /// 予定を書いたあと、状態機械を進めて書きかけを開く。
    ///
    /// このテイクの基準（`TakeGuard`）を、書きかけを開く直前に取る。 `from`
    /// （プリロールの起点）はここより前、予定を書く前に読んだ値
    /// （`REQ-GDEXJ3`）で、取り直さない。
    fn begin_capture(&mut self, path: PathBuf, from: u64) -> Result<TakeGuard> {
        self.session.start_take()?;
        let lease = self.lease.as_ref().ok_or_else(no_stream)?;
        let guard = TakeGuard::begin(lease, from);
        lease
            .pump()
            .start_take(path, from)
            .map_err(AppError::from_failure)?;
        Ok(guard)
    }

    /// 確定できなかった録音の予定へ、場所に残ったものを見て印を付ける
    /// （`koeru_core::capture::settle`）。
    ///
    /// 呼び出し側の失敗をそのまま返させるため、ここの失敗は記録だけする。
    fn settle_capture(&mut self, capture: &CaptureId) {
        let Ok(open) = self.opened() else { return };
        let root = open.dir().root().to_path_buf();
        let mut writer = match open.writer_raw() {
            Ok(w) => w,
            Err(e) => {
                koeru_failure::record_failure(
                    &e,
                    koeru_failure::Outcome::NotCommitted,
                    "capture.settle",
                );
                return;
            }
        };
        if let Err(e) = koeru_core::capture::settle(&mut writer, &root, capture, &now_rfc3339()) {
            koeru_failure::record_failure(
                &e,
                koeru_failure::Outcome::NotCommitted,
                "capture.settle",
            );
        }
    }

    /// 収録を止めて、テイクを確定させる。
    ///
    /// 順序は、ファイル確定 → DB コミット（`DEC-HJJJT1`）。
    /// 逆にすると、ファイルの無い行が DB に残る。
    ///
    /// 取りこぼしがあったテイクは、確定と同じ一手で無効として載せる（`REQ-H70YXC`）。
    /// 採用は動かさないので、同じフレーズがもう一度出てくる。
    ///
    /// 確定のあと、その場で解析と `.frq` と oto の導出まで済ませる
    /// （`REQ-BZ2WHV`, `REQ-NM3H6P`）。 **そこで落ちても失敗を返さない。**
    /// テイクは確定しているので、派生物の失敗は [`TakeResult::followup`] に入れて返す
    /// （`DEC-F4THVT`）。 一度は失敗として返していて、保存済みの録音が
    /// 「録れなかった」と見え、録り直すと同じ行に2本残った。
    ///
    /// 今の画面は操作の識別子を送ってこないので、ここで振る（[`Self::finish_capture`]）。
    ///
    /// # Errors
    ///
    /// 確定の前に落ちたとき。 ファイルの確定より後・台帳より前に落ちたら、
    /// 確定した WAV は孤児として残る（`OBL-1Z8DAG`）。消さない。
    #[tracing::instrument(skip(self))]
    pub fn finish_take(&mut self) -> Result<TakeResult> {
        let capture = self
            .recording
            .as_ref()
            .map(|r| r.capture.clone())
            .ok_or_else(|| AppError::new("app.not_recording", Class::Rejected, "収録していない"))?;
        match self.finish_capture(&OperationId::generate(), &capture)? {
            Finish::Committed { result, .. } => Ok(*result),
            // 振ったばかりの識別子と録音中の予定なので、受領証も孤児も無い。
            Finish::Answered(_) | Finish::RecoveryRequired => Err(AppError::new(
                "app.capture_not_committed",
                Class::Internal,
                "録音を確定できなかった",
            )),
        }
    }

    /// 操作の識別子を付けて、録音を止めてテイクを確定させる（`DEC-NWRM7M`）。
    ///
    /// 同じ識別子の送り直しには、録音がもう止まっていても受領証で答え、テイクを増やさない
    /// （`project-storage.fsl` の `retry_commit`）。 同じ識別子で別の録音を指したら、
    /// 先の受領証を返して何もしない。
    ///
    /// 録音していない予定を指したら、落ちたあとに残った録音なので [`Finish::RecoveryRequired`]。
    /// 確定の途中で失敗したら、予定に場所を見て印を付けてから失敗を返す——孤児になった
    /// WAV は次の検証を待たずに予定と結びつき、次の録音も始められる。
    ///
    /// # Errors
    ///
    /// 予定が無い、確定の前に落ちた（[`Self::finish_take`] と同じ）。
    #[tracing::instrument(skip(self, operation, capture))]
    pub fn finish_capture(
        &mut self,
        operation: &OperationId,
        capture: &CaptureId,
    ) -> Result<Finish> {
        // 送り直しは録音が止まったあとに来る。 「録音していない」と断る前に受領証で答える。
        let answered = self.writer()?.answer_retry(operation, capture)?;
        if let Some(answer) = answered {
            return Ok(Finish::Answered(answer));
        }
        if !self
            .recording
            .as_ref()
            .is_some_and(|active| active.capture == *capture)
        {
            return Ok(Finish::RecoveryRequired);
        }
        self.capture().ok_or_else(no_stream)?;
        // ここから先で返るときは、予定を録音中のまま残さない（`settle_capture`）。
        let (row_id, guard) = self
            .recording
            .take()
            .map(|active| (active.row_id, active.guard))
            .unwrap_or_default();
        let guide_offset = self.guide_offset_at_start.take();
        // 台帳に載る前の失敗は、どこで落ちても何も確定していない。
        let not_committed = |e: AppError| e.with_outcome(koeru_failure::Outcome::NotCommitted);

        // 指示のあとも `TAIL_MS` ぶん書く（`REQ-GDEXJ3`）。ここで待つ。
        let stopped = self
            .pump()
            .ok_or_else(no_stream)
            .and_then(|p| p.finish_take().map_err(AppError::from));
        let finished = match stopped {
            Ok(f) => f,
            Err(e) => {
                self.settle_capture(capture);
                return Err(not_committed(e));
            }
        };

        // このテイクの中で増えたぶんの3つの数と、範囲に入った欠落の位置（`REQ-H70YXC`）。
        let gaps = self
            .lease
            .as_ref()
            .map_or_else(TakeGaps::default, |lease| guard.finish(lease));
        let discontinuities = gaps.discontinuities;

        // ## ここまででファイルは確定している。台帳はこの先
        //
        // 台帳に載らなければ、確定した WAV は孤児になる（`OBL-1Z8DAG`）。
        if let Err(e) = self.session.finish_take() {
            self.settle_capture(capture);
            return Err(not_committed(e.into()));
        }
        // 無効化は、取りこぼし・不連続・レンダの失敗のどれかが増えたら（人が決めた）。
        let invalidated = gaps.invalidates_take();
        if invalidated {
            tracing::warn!(
                dropped = gaps.dropped,
                discontinuities,
                render_errors = gaps.render_errors,
                "取りこぼしたテイクを無効として載せる"
            );
        }
        // 行・収録セッション・WAV の場所は予定が持っている。 予定を閉じ、受領証を残すのも
        // テイクの行と同じ一手（`project-storage.fsl` の ASSUME-9）。
        let committed = self.writer()?.commit_capture(&CommitRequest {
            operation,
            capture,
            frames: i64::try_from(finished.samples.len()).unwrap_or(i64::MAX),
            recorded_at: &now_rfc3339(),
            valid: !invalidated,
        });
        let receipt = match committed {
            Ok(Commit::Committed(r)) => r,
            Ok(Commit::Answered(a)) => return Ok(Finish::Answered(a)),
            Err(e) => {
                self.settle_capture(capture);
                return Err(not_committed(e.into()));
            }
        };
        let take_id = receipt.take_id;
        self.seal_master_digest(take_id);

        // ## ここから先は派生物。落ちてもテイクは確定している
        //
        // 入力を集める → 計算する → 受理して書く、の順。 計算は `JobRuntime` の作業スレッドで
        // 走り、応答は解析を待つ（`DEC-BB77KC`。待たずに応答する形は T09 / T12）。
        let frames = finished.samples.len();
        let duration_ms = frames as f64 * 1000.0 / f64::from(MASTER_RATE_HZ);
        let preroll_ms = finished.preroll_frames as f64 * 1000.0 / f64::from(MASTER_RATE_HZ);
        let facts = TakeFacts {
            counts: koeru_core::db::TakeGapCounts {
                discontinuities,
                dropped: gaps.dropped,
                render_errors: gaps.render_errors,
                overflowed: gaps.overflowed,
            },
            gaps: gaps.entries.clone(),
            guide_offset,
            preroll_frames: finished.preroll_frames,
            duration_ms,
        };
        let derived = self.derive_take(take_id, &row_id, finished, facts);
        // 記録は画面へ渡すときに1回だけ（`crate::error::AppError` の直列化）。
        // `JobRuntime` が仕事の状態の遷移を記録しているが、それは失敗の記録（`record`）とは別の
        // 行で、ここで重ねて `record` はしない。
        let followup = derived
            .failure
            .map(|e| e.with_outcome(koeru_failure::Outcome::Committed));

        // ## 背後で前処理を進める（`REQ-A6W13F`, `REQ-2BNB31`）
        //
        // 完了期限は「次の録音項目まで」ではなく「試唱押下まで」。
        // 3時間の収録の途中で、次のフレーズを出すのを待たせない。
        //
        // いま録ったものを含むフレーズを、操作を待たずに合成しておく（`REQ-A6W13F`）。
        // 押されたときには、もう出来ている。
        self.prerender_songs();

        let result = TakeResult {
            take_id,
            row_id,
            duration_ms,
            peak: derived.peak,
            thumbnail: derived.thumbnail,
            oto: derived.oto,
            confidence: derived.confidence,
            discontinuities,
            dropped: gaps.dropped,
            render_errors: gaps.render_errors,
            invalidated,
            metrics: derived.metrics,
            preroll_ms,
            followup,
        };
        Ok(Finish::Committed {
            result: Box::new(result),
            receipt,
        })
    }

    /// テイクに名前を付ける・変える・消す（収録の画面のテイクの切り替え）。
    ///
    /// 前後の空白を除いて空なら消し、画面は既定の表示（何本目か）へ戻る。 長さも字も
    /// 制限しない——曲の題（[`Self::rename_song`]）と同じで、表示のためだけの文字列。
    /// 録音もエントリも触らない。
    ///
    /// 付け直したテイクを返す。 そのテイクが無ければ `None`。
    ///
    /// # Errors
    ///
    /// プロジェクトを開いていない、台帳を書けない。
    #[tracing::instrument(skip(self, label))]
    pub fn rename_take(
        &mut self,
        take_id: i32,
        label: Option<&str>,
    ) -> Result<Option<koeru_core::db::Take>> {
        let label = label.map(str::trim).filter(|l| !l.is_empty());
        Ok(self.writer()?.set_take_label(take_id, label)?)
    }
}
