//! 聴く・見る。テイクの再生と試唱、曲を歌わせる、波形とスペクトログラム、待ち時間。

use std::collections::HashMap;
use std::sync::Arc;

use koeru_audio::backend::current as mac;
use koeru_audio::wav;
use koeru_core::waveform;
use koeru_failure::{Class, Failure};
use koeru_model::materials::{Role, UseContext};
use koeru_runtime::jobs::{CoalesceKey, JobKind, JobSpec, OverflowPolicy, Priority};
use koeru_synth::resampler::{FrequencyTable, RenderRequest, render};

use super::{
    DEFAULT_TONE_MIDI, LATENCY_MIN_SAMPLES, LatencyRow, MIPMAP_CACHE, Materials, PRERENDER_KEY,
    StreamSink, Studio, SubbankSwitch, SungSong, no_song, unknown_take,
};
use crate::error::{AppError, Result};
use crate::latency::{self, Case, ms_u32};
use crate::preview::{self, WavSamples};

impl Studio {
    /// 収録済みのテイクを、指定した音高で合成する。鳴らさない。
    ///
    /// 周波数表は台帳から取る。 書き出しのためだけでなく、試唱もここを使う
    /// （`REQ-BZ2WHV` の「再推定を要しない」）。
    ///
    /// 返るのは `(サンプル, サンプルレート)`。
    #[tracing::instrument(skip(self))]
    pub fn render_take(
        &mut self,
        take_id: i32,
        midi: i32,
        length_ms: f64,
    ) -> Result<(Vec<f32>, u32)> {
        let root = self.opened()?.dir().root().to_path_buf();
        let take = self.writer()?.take(take_id)?.ok_or_else(unknown_take)?;
        // 1テイクに複数のエントリがある（`DEC-5X407T`）。試聴は先頭の1つで鳴らす。
        // 並びはエイリアス順で常に同じ（`REQ-75FAYQ`）。
        //
        // **素材の解決（`DEC-A8ZMX9`）を通していない。** 引き数が綴りではなくテイクで、
        // 「このテイクを聴く」入口だから。 どの綴りを鳴らすかを決める経路ではないので、
        // 持ち主の規則は掛からない。 先頭の1つを選ぶ決め方を解決へ寄せるなら、
        // 候補に「テイクの代表」という用途を足す判断が要る（T08c の後続、未決）。
        let oto = self
            .writer()?
            .otos_of(take_id)?
            .into_iter()
            .next()
            .map(|(_, o)| o)
            .ok_or_else(|| {
                AppError::new(
                    "app.no_oto",
                    Class::Rejected,
                    "そのテイクにまだ原音設定が無い",
                )
            })?;
        let analysis = self.writer()?.analysis_of(take_id)?;

        let w = wav::read(root.join(&take.rel_path))?;
        let samples: Vec<f64> = w.samples.iter().map(|s| f64::from(*s)).collect();
        let table = analysis.map(|a| a.frq.f0).unwrap_or_default();

        let out = render(&RenderRequest {
            samples: &samples,
            sample_rate_hz: w.rate_hz,
            // `tone` は鳴らしたい音高。収録音高ではない（resampler の doc を参照）。
            // ここに収録音高を渡すと、どの音高を選んでも同じ高さで鳴る。
            tone: midi,
            oto,
            required_length_ms: length_ms,
            consonant_velocity: 100.0,
            volume: 100.0,
            modulation: 0.0,
            tempo: 120.0,
            pitch_bend_cents: &[],
            // 表はファイル全体・hop=256 の `.frq`（`REQ-BZ2WHV`）。
            // 切り出しと 5ms 格子への載せ替えは合成器がする。
            frequency_table: (!table.is_empty()).then_some(FrequencyTable {
                f0: &table,
                hop_samples: koeru_core::frq::HOP_SIZE,
            }),
        })?;

        #[allow(
            clippy::cast_possible_truncation,
            reason = "合成結果は -1.0..=1.0 付近。f32 で鳴らす"
        )]
        let pcm: Vec<f32> = out.iter().map(|v| *v as f32).collect();
        Ok((pcm, w.rate_hz))
    }

    /// 収録済みのテイクを、指定した音高で鳴らす。縦切りの終点。
    #[tracing::instrument(skip(self))]
    pub fn preview(&mut self, take_id: i32, midi: i32, length_ms: f64) -> Result<usize> {
        let (pcm, rate) = self.render_take(take_id, midi, length_ms)?;
        let n = pcm.len();
        let ms = crate::playback_lease::clip_ms(n, rate);

        // 前の出力は止める。 重ねると何を聴いているか分からなくなる（`DEC-7E2BE7`）。
        self.output.stop();
        self.output.set_clip(mac::play(pcm, rate)?, ms);
        Ok(n)
    }

    /// いま録ったものを含む曲のフレーズを、背後で合成しておく（`REQ-A6W13F`）。
    ///
    /// ユーザー操作を待たない。 押されたときには、もう出来ている。
    /// 録音入力より低い優先度で回す（`REQ-2BNB31`）ので、収録の邪魔にならない。
    pub(super) fn prerender_songs(&mut self) {
        // どの曲がいま歌えるかだけ見て、歌えるものの先頭フレーズを温めておく。
        let Ok(status) = self.song_status() else {
            return;
        };
        let singable = status
            .iter()
            .filter(|s| s.singability.is_singable())
            .count();
        if singable == 0 {
            return;
        }
        // 写しは、いま開いているプロジェクトのもの。 仕事が捕まえた `Arc` は、
        // プロジェクトを移れば（`release_project` が貸与の仕事を取り消す）使われない。
        let Some((cache, lease)) = self
            .open
            .as_ref()
            .map(|o| (Arc::clone(&o.caches.song_cache), o.lease))
        else {
            return;
        };
        // **中身は以前のまま。** 実際には何も温めていない（`held` を数えて記録するだけ）。
        // `Workers` から `JobRuntime` へ移しただけで、温める計算を足してはいない。
        let spec = JobSpec::new(
            lease,
            JobKind::PreviewRender,
            Priority::PostRecording,
            move |_probe| {
                // 鍵に素材の内容ハッシュが入っているので、古い結果は自然に使われない。
                // ここでできるのは、次に押されたときに載っている確率を上げることだけ。
                let held = cache.lock().map_or(0, |c| c.len());
                tracing::debug!(held, singable, "試唱の前処理を進めた");
                Ok(())
            },
        )
        // 積み重ならない。 前処理は「いまの状態」を温めるだけなので、待っている古い
        // 前処理は新しいものに置き換えてよい。
        .overflow(OverflowPolicy::Coalesce(CoalesceKey::new(PRERENDER_KEY)));
        // 完了の callback は何も書かずに公開して仕事を終わらせ、`JobRuntime` を弱く持つ
        // （試唱の仕事と同じもの。 理由は `preview::publish_nothing`）。
        let submitted = self
            .jobs
            .submit_notify(spec, preview::publish_nothing(&self.jobs));
        match submitted {
            Ok(handle) => self.prerender = Some(handle.job()),
            // 前処理が積めなくても、押されたときに合成するだけ。 失敗にしない。
            Err(e) => tracing::debug!(code = e.code(), "試唱の前処理を積めなかった"),
        }
    }

    /// 見えている範囲の波形（`REQ-BV92MN`）。
    ///
    /// 読む量は画素数に比例する。 範囲の広さには比例しない。
    /// 段はテイクごとに一度だけ積んで持ち回す。
    #[tracing::instrument(skip(self), fields(take_id, pixels))]
    pub fn waveform_window(
        &mut self,
        take_id: i32,
        from_ms: f64,
        to_ms: f64,
        pixels: usize,
    ) -> Result<Vec<(f32, f32)>> {
        let (map, rate) = self.mipmap_of(take_id)?;
        let at = |ms: f64| {
            #[allow(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "位置はミリ秒から作る非負の値"
            )]
            let v = ((ms.max(0.0) / 1000.0) * f64::from(rate)) as usize;
            v
        };
        Ok(map
            .window(at(from_ms), at(to_ms), pixels)
            .into_iter()
            .map(|v| (v.min, v.max))
            .collect())
    }

    /// 見えている範囲のスペクトログラム（`REQ-BV92MN`）。
    ///
    /// 素材ファイル全体の STFT を一括で先行計算しない。
    #[tracing::instrument(skip(self), fields(take_id, columns, rows))]
    pub fn spectrogram_window(
        &mut self,
        take_id: i32,
        from_ms: f64,
        to_ms: f64,
        columns: usize,
        rows: usize,
    ) -> Result<waveform::Spectrogram> {
        let (samples, rate) = self.samples_of(take_id)?;
        let at = |ms: f64| {
            #[allow(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "位置はミリ秒から作る非負の値"
            )]
            let v = ((ms.max(0.0) / 1000.0) * f64::from(rate)) as usize;
            v
        };
        Ok(waveform::spectrogram(
            &samples,
            at(from_ms),
            at(to_ms),
            columns,
            rows,
        ))
    }

    /// テイクの段を積む。一度積んだら持ち回す。
    fn mipmap_of(&mut self, take_id: i32) -> Result<(Arc<waveform::Mipmap>, u32)> {
        if let Some((map, rate)) = self.opened()?.caches.mipmaps.get(&take_id) {
            return Ok((Arc::clone(map), *rate));
        }
        let (samples, rate) = self.samples_of(take_id)?;
        let map = Arc::new(waveform::Mipmap::build(&samples));
        // 上限を置く。 3時間ぶんの段を全部持つとメモリが尽きる。
        let mipmaps = &mut self.opened_mut()?.caches.mipmaps;
        if mipmaps.len() >= MIPMAP_CACHE {
            mipmaps.clear();
        }
        mipmaps.insert(take_id, (Arc::clone(&map), rate));
        Ok((map, rate))
    }

    /// テイクの波形を読む。
    fn samples_of(&mut self, take_id: i32) -> Result<(Vec<f32>, u32)> {
        let root = self.opened()?.dir().root().to_path_buf();
        let take = self.writer()?.take(take_id)?.ok_or_else(unknown_take)?;
        let w = wav::read(root.join(&take.rel_path))?;
        Ok((w.samples, w.rate_hz))
    }

    /// 録れたものをそのまま鳴らす（`REQ-H6C037`）。
    ///
    /// 合成を通さない。 `preview` は oto で切り出して目標音高へ寄せた音で、
    /// 「録れているか」を確かめるための音ではない。
    /// 声が入っていないテイクを、合成の失敗と区別できるようにする。
    ///
    /// # Errors
    ///
    /// そのテイクが台帳に無い、素材を読めない、出力を開けない。
    #[tracing::instrument(skip(self))]
    pub fn play_take(&mut self, take_id: i32) -> Result<f64> {
        let root = self.opened()?.dir().root().to_path_buf();
        let take = self.writer()?.take(take_id)?.ok_or_else(unknown_take)?;
        let w = wav::read(root.join(&take.rel_path))?;
        #[allow(
            clippy::cast_precision_loss,
            reason = "テイクの長さは表示用。桁は十分に収まる"
        )]
        let ms = w.samples.len() as f64 * 1000.0 / f64::from(w.rate_hz);

        // 前の出力は止める。 重ねると何を聴いているか分からなくなる（`DEC-7E2BE7`）。
        self.output.stop();
        self.output.set_clip(mac::play(w.samples, w.rate_hz)?, ms);
        Ok(ms)
    }

    /// 鳴らしている音を止める（`REQ-E923SW`）。
    ///
    /// 進行中の合成も止める。 200ms 以内に抜ける。 合図 → 再生 → 合成の
    /// 待ち合わせの順は `PlaybackLease`（`crate::playback_lease`）が持つ。
    /// 合成は `JobRuntime` の試唱 lane の仕事で、出力を落とすときに取り消される
    /// （`preview::Running`）。 新しい試唱の前にも呼ぶので、古い試唱は新しい試唱が
    /// 積まれる前に取り消される。
    pub fn stop_preview(&mut self) {
        self.output.stop();
        // 積んである前処理も捨てる（`REQ-E923SW`）。曲を切り替えたときに、
        // 前の曲のための前処理を回し続ける意味は無い。 これは出力の資源ではなく
        // 前景の仕事の後始末なので、`PlaybackLease` の外、ここで行う。
        //
        // **試唱の仕事と前処理だけを取り消す**（`JobRuntime::cancel`）。 貸与の仕事を全部取り消す
        // `cancel_lease` は、テイクの解析まで止める。 試唱を止めても、録ったテイクの
        // 解析は進める——以前の `workers.clear()` も、積んであった前処理だけを捨てていた。
        if let Some(job) = self.prerender.take() {
            // 終わっていれば何も起きない（`AlreadyFinished` など）。 結果は要らない。
            let _ = self.jobs.cancel(job);
        }
    }

    /// 曲を歌わせる（`REQ-Q7K7RG`、`REQ-0QA9JC`、`REQ-XY15X1`、`REQ-A6W13F`, `REQ-0QA00K`）。
    ///
    /// 先頭フレーズができた時点で鳴らしはじめ、残りは並行して作る（`REQ-XY15X1`）。
    ///
    /// 鳴らせない音符があるフレーズは、フレーズごと落とす（`REQ-0QA00K` (2)）。
    /// 落とした位置に無音・別音・代替音を挿入しない。
    /// 残りが短すぎれば、そもそも鳴らさない（`REQ-0QA00K` (3)）。
    ///
    /// 返るのは（フレーズ数, 落としたフレーズ数, 鳴らす長さ ms）。
    #[tracing::instrument(skip(self, id))]
    pub fn sing_song(&mut self, id: &str) -> Result<SungSong> {
        let started = std::time::Instant::now();
        // 先に止める。 重ねると何を聴いているか分からなくなる。
        self.stop_preview();

        // この音源の作り方（`REQ-QSVF0D`）。 どの綴りを引くかがこれで決まる。
        let preset = self.current_preset()?;
        let rules = self.current_rules()?;

        let rate = 44_100_u32;
        let root = self.opened()?.dir().root().to_path_buf();
        let song = self
            .writer()?
            .songs_in_bank()?
            .into_iter()
            .find(|(sid, _)| sid == id)
            .map(|(_, s)| s)
            .ok_or_else(no_song)?;

        // ## キー（`REQ-111XHB`, `DEC-0578FF`）
        //
        // **本人が指定した調で鳴らす。** 自動では動かさない——本人が
        // 「この曲でこの声はどう聴こえるか」を確かめるために入れた曲を
        // 黙って別の調にすると、確かめた結果が別の曲のものになる。
        //
        // 遠くても止めない。 ±7 半音・二乗平均 4 半音という線に実測の裏付けが
        // 無い（`HYP-7P7205`）ので、その線で鳴らすことを禁じない。
        // どうなるかは画面が先に出していて、押したのは本人。
        //
        // ## 素材を集める
        //
        // 採用テイクだけを使う。 無効にしたテイク（取りこぼし）は入らない。
        // 枠ごとの素材（`REQ-1MVSM3`, `DEC-SN979J`）。 鍵は枠。 同じ高さに、声色や方式の
        // 違う枠も並ぶので、高さでは素材の持ち主が決まらない。
        let (by_cell, cells) = self.materials_by_cell(&root, &rules, preset)?;
        // 歌わせる声色は、声色を選ぶ口が画面に無い間は、並びの先頭の枠のもの。
        let color = cells.default_color();
        let tones = cells.tones(color);
        let fit = koeru_core::song::range_fit(&song, &tones);
        if fit.transpose != 0 {
            tracing::info!(semitones = fit.transpose, "指定されたキーで鳴らす");
        }
        // 解決はノートごとに、そのノートが使える枠だけで、その枠の方式で行う（`DEC-9VVVG0`）。
        //
        // **全体の和集合で綴りを選んでいた。** 選んだ綴りがそのノートの区画に
        // 無いと、素材を引く段で落ちて黙って鳴らなかった——代用の綴りが
        // その区画にあっても使わなかった。
        let have: std::collections::BTreeMap<
            koeru_model::id::SubbankId,
            std::collections::BTreeSet<String>,
        > = by_cell
            .iter()
            .map(|(c, m)| (*c, m.paths.keys().cloned().collect()))
            .collect();
        /*
          周波数表は素材のパスで引く（`REQ-S2YZD7`）。

          **エイリアスで引かない。** 多音階では音高ごとに同じエイリアスがあるので
          （`REQ-M5YW6F`）、エイリアスの表へ畳むと1音高ぶんしか残らない。
          そのまま渡すと、下の `pick` が選んだ音高と違う素材の表が当たって、
          **選んだ音高の素材に別の音高の f0 が乗る。**
        */
        let tables: HashMap<std::path::PathBuf, Vec<f64>> = by_cell
            .values()
            .flat_map(|m| {
                m.tables.iter().filter_map(|(alias, f0)| {
                    m.paths.get(alias).map(|path| (path.clone(), f0.clone()))
                })
            })
            .collect();

        // ## フレーズに割る
        //
        // この音源の作り方で解決する（`REQ-7JKQW6`）。 単独音で解決すると、
        // 連続音の音源が持っている `a か` を一度も引かない。
        // 休符で綴りの文脈を切る（`REQ-HY9FJS`）。 繋げて解決すると、
        // 休符のあとの音符が語頭形ではなく継続に解決される。
        // 曲の状態と同じ入口を通る（`REQ-MH6FCN`）。
        let resolved = song
            .resolve_by_cell(&rules, preset.set, &cells, color, &have)
            .ok_or_else(|| {
                AppError::new(
                    "app.unreadable_lyrics",
                    Class::InvalidInput,
                    "この曲の歌詞を読めない",
                )
            })?;

        let mut phrases: Vec<(koeru_synth::phrase::Phrase, bool)> = Vec::new();
        // フレーズの手前に置く無音（`REQ-HY9FJS` の休符）。`phrases` と同じ並び。
        let mut leads: Vec<f64> = Vec::new();
        let mut lead_ms = 0.0_f64;
        let mut current: Vec<koeru_synth::phrase::NoteSpec> = Vec::new();
        let mut playable = true;
        // 区画が切り替わった位置（`REQ-1MVSM3`）。原音設定側の確認対象になる。
        let mut switches: Vec<(usize, Option<i32>, Option<i32>)> = Vec::new();
        let mut last_cell: Option<koeru_model::id::SubbankId> = None;
        let tone_of = |cell: koeru_model::id::SubbankId| cells.get(cell).map(|c| c.tone);

        // UST の 480 ティック = 4分音符。曲のテンポで長さを出す（`REQ-MJYN12`）。
        // **120 BPM を決め打っていた。** 読み込んだ UST のテンポが落ちていて、
        // どの曲も同じ速さで鳴っていた。
        let beat_ms = 60_000.0 / song.tempo_bpm.max(1.0);

        for (k, e) in resolved.iter().enumerate() {
            // 添字では音符を引けない。 CVVC は渡りを挟むので数が合わない
            // （`alias::PhraseEntry::mora`）。
            let i = e.mora;
            // 移調を当てた音高で鳴らす（`REQ-111XHB`）。
            let midi = song.notes.get(i).map_or(DEFAULT_TONE_MIDI, |n| n.midi) + fit.transpose;
            let ticks = song.notes.get(i).map_or(480, |n| n.ticks);
            // 合成器は長さから出力の標本数を決めて確保する。 取り込んだ曲の
            // 長さを信じると、極端な BPM や `Length` で確保が落ちる
            // （`preview::MAX_SEGMENT_MS`。休みの無音と同じ上限）。
            let duration_ms =
                (f64::from(ticks) / 480.0 * beat_ms).min(crate::preview::MAX_SEGMENT_MS);

            /*
              休符（`REQ-HY9FJS`）。

              **鳴らさない時間もそのまま流す。** 詰めると、取り込んだ曲が
              元と違うリズムで鳴る。フレーズを切って、手前の無音として持つ
              ——`Phrase` は音符の並びで、無音を中に持てない。
            */
            if e.is_main() {
                let rest_ticks = song.notes.get(i).map_or(0, |n| n.rest_ticks);
                if rest_ticks > 0 {
                    if !current.is_empty() {
                        phrases.push((
                            koeru_synth::phrase::Phrase::new(std::mem::take(&mut current)),
                            playable,
                        ));
                        leads.push(std::mem::take(&mut lead_ms));
                        // 札はフレーズごと。 **戻していなかった**ので、
                        // 1つ素材が欠けると、それ以降のフレーズが全部
                        // 鳴らせない扱いになり、短縮版が丸ごと落ちていた。
                        playable = true;
                    }
                    lead_ms += f64::from(rest_ticks) / 480.0 * beat_ms;
                }
            }

            match &e.unit {
                koeru_core::alias::PhraseUnit::Sound(res) => {
                    // 休みを挟んだら隣ではない。 渡りは隣り合う音符のあいだにだけ置く
                    // （OpenUtau の `nextNeighbour`）。
                    if !e.is_main()
                        && resolved
                            .get(k + 1)
                            .and_then(|n| song.notes.get(n.mora))
                            .is_some_and(|n| n.rest_ticks > 0)
                    {
                        continue;
                    }
                    // 解決した区画から素材を引く（`REQ-6P2SDA`, `REQ-1MVSM3`）。
                    // どの区画かは解決が決めている（`DEC-9VVVG0`）。 **ここで
                    // 引き直さない**——別の順で引くと、判定と違う素材で鳴る。
                    let Some(m) = res.cell.and_then(|c| by_cell.get(&c)) else {
                        playable = false;
                        continue;
                    };
                    // 切り替わった位置を記録する（`REQ-1MVSM3`）。
                    // 切り替えは音符境界でのみ——1音符の途中では変わらない。
                    if let (Some(prev), Some(now)) = (last_cell, res.cell)
                        && prev != now
                    {
                        switches.push((i, tone_of(prev), tone_of(now)));
                    }
                    last_cell = res.cell.or(last_cell);

                    let Some(oto) = m.otos.get(&res.alias) else {
                        playable = false;
                        continue;
                    };

                    /*
                      渡り（CVVC の VC）は直前の音符の尾に乗る（`REQ-AQPB3Q`）。

                      長さは**次の CV の先行発声**から決まる（`oto::transition_ms`）。
                      その時間は直前の音符から取る——足すのではない。足すと曲が伸びる。
                    */
                    let length_ms = if e.is_main() {
                        duration_ms
                    } else {
                        let owner_ms = current.last().map_or(duration_ms, |n| n.duration_ms);
                        // 次は必ず本体（`resolve_phrase` が渡りの直後に押す）。
                        //
                        // **渡りの持ち主の素材から読んでいた。** 次の音符が
                        // 別の収録音高へ切り替わる境界では、違う区画の
                        // 先行発声で直前の音符を削ることになる。
                        // 次の本体が実際に使う素材を引き直す。
                        let next_oto = resolved
                            .get(k + 1)
                            .and_then(|n| match &n.unit {
                                koeru_core::alias::PhraseUnit::Sound(r) => Some((n, r)),
                                _ => None,
                            })
                            .and_then(|(_, r)| by_cell.get(&r.cell?)?.otos.get(&r.alias));
                        let vc_ms = koeru_core::oto::transition_ms(next_oto, owner_ms, beat_ms);
                        if let Some(prev) = current.last_mut() {
                            prev.duration_ms = (prev.duration_ms - vc_ms).max(0.0);
                        }
                        vc_ms
                    };

                    current.push(koeru_synth::phrase::NoteSpec {
                        alias: res.alias.clone(),
                        sample_path: m.paths.get(&res.alias).cloned().unwrap_or_default(),
                        sample_hash: self.material_digest(m.paths.get(&res.alias))?,
                        oto: *oto,
                        midi,
                        duration_ms: length_ms,
                    });
                }
                // 促音は鳴らさない拍。 ここでフレーズを切るが、
                // 素材が足りないわけではないので `playable` は倒さない。
                koeru_core::alias::PhraseUnit::Rest => {
                    if !current.is_empty() {
                        phrases.push((
                            koeru_synth::phrase::Phrase::new(std::mem::take(&mut current)),
                            playable,
                        ));
                        leads.push(std::mem::take(&mut lead_ms));
                        playable = true;
                    }
                }
                koeru_core::alias::PhraseUnit::Missing(_) => {
                    // 鳴らせない音符が出たら、そこでフレーズを切る（`REQ-0QA00K`）。
                    if !current.is_empty() {
                        phrases.push((
                            koeru_synth::phrase::Phrase::new(std::mem::take(&mut current)),
                            playable,
                        ));
                        leads.push(std::mem::take(&mut lead_ms));
                    }
                    playable = true;
                }
            }
        }
        if !current.is_empty() {
            phrases.push((koeru_synth::phrase::Phrase::new(current), playable));
            leads.push(lead_ms);
        }

        let total_phrases = phrases.len();
        let kept = koeru_synth::phrase::shortened(&phrases, preview::MIN_PLAYABLE_MS).ok_or_else(
            || {
                AppError::new(
                    "synth.too_short",
                    Class::Rejected,
                    "続けて鳴らせる長さが足りないので、この曲はまだ出せない",
                )
            },
        )?;
        let dropped = total_phrases - kept.len();
        let duration_ms: f64 = kept.iter().map(|i| phrases[*i].0.duration_ms()).sum();
        // 休みを連れて渡す。 落としたフレーズの手前の休みは、残った側へ足す
        // ——鳴らせない音符を飛ばしても、そこにあった間は残る。
        let mut owned: Vec<(koeru_synth::phrase::Phrase, f64)> = Vec::with_capacity(kept.len());
        let mut carried = 0.0_f64;
        for (i, (phrase, _)) in phrases.iter().enumerate() {
            let lead = leads.get(i).copied().unwrap_or_default();
            if kept.contains(&i) {
                owned.push((phrase.clone(), lead + std::mem::take(&mut carried)));
            } else {
                carried += lead;
            }
        }
        let phrase_count = owned.len();

        // ## 鳴らす
        //
        // 素材の場所は渡さない。 `NoteSpec` が実際のパスを持っていて、
        // `WavSamples` はそれをそのまま読む（`REQ-1MVSM3`）。
        let samples: Arc<dyn koeru_synth::phrase::Samples + Send + Sync> =
            Arc::new(WavSamples { tables });

        // 合成の写しは、いま開いているプロジェクトのもの。 背後の仕事へ渡した
        // `Arc` は、プロジェクトを移るときに `stop_preview` が止めて待つ。
        let (song_cache, lease) = {
            let open = self.opened()?;
            (Arc::clone(&open.caches.song_cache), open.lease)
        };
        let stream = mac::play_streaming(Vec::new(), rate)?;
        let sink = StreamSink {
            feed: stream.feed(),
        };
        // 先頭フレーズも背後の仕事（試唱 lane）が流す。 ここで流すと、リングが満杯のあいだ
        // 状態のロックを握ったまま待つ（`preview::start`）。
        let running = preview::start(
            &self.jobs,
            lease,
            owned,
            samples,
            song_cache,
            Box::new(sink),
            rate,
        )
        .map_err(AppError::from_failure)?;

        self.output.set_song(stream, running);

        // ## 押してから鳴るまでを測る（`REQ-JB00FB`）
        //
        // 場面ごとに分けて溜める。 同じ目標でひとくくりにすると、
        // 初回の重さと2回目以降の軽さのどちらかが説明できなくなる。
        let case = if self.ever_previewed {
            Case::Warm
        } else {
            Case::First
        };
        self.ever_previewed = true;
        let elapsed = started.elapsed();
        self.observed.entry(case).or_default().record(elapsed);
        tracing::info!(
            case = ?case,
            elapsed_ms = elapsed.as_millis(),
            budget_ms = latency::budget(case).median.as_millis(),
            "試唱の待ち時間"
        );

        Ok(SungSong {
            title: song.title,
            phrases: phrase_count,
            dropped_phrases: dropped,
            duration_ms,
            subbank_switches: switches
                .into_iter()
                .map(|(note_index, from, to)| SubbankSwitch {
                    note_index,
                    from,
                    to,
                })
                .collect(),
        })
    }

    /// 試唱の待ち時間の実測（`REQ-JB00FB`）。
    ///
    /// 回数が少ないうちは判定しない。
    #[must_use]
    pub fn latency_report(&self) -> Vec<LatencyRow> {
        let mut out: Vec<LatencyRow> = self
            .observed
            .iter()
            .map(|(case, o)| LatencyRow {
                case: *case,
                count: o.count(),
                median_ms: o.median().map(ms_u32),
                budget_ms: ms_u32(latency::budget(*case).median),
                meets: o.meets(*case, LATENCY_MIN_SAMPLES),
            })
            .collect();
        out.sort_by_key(|r| r.case.as_str());
        out
    }

    /// 枠ごとの、鳴らす素材・周波数表・oto（`REQ-1MVSM3`, `DEC-SN979J`）。 あわせて、
    /// 同じ版の枠の並びを返す。
    ///
    /// 鍵は枠。 **音高を跨いで拾わない**——高音階の素材を低音階の音符に当てると、
    /// 1音だけ別人の声になる。 同じ高さの別の枠（声色や方式が違う）も混ぜない。
    /// 1テイクも録っていない枠も、空の素材として持つ（解決が枠を数える）。
    ///
    /// どの素材を使うかは、書き出しと同じ解決が決める（`DEC-A8ZMX9`）。 綴りの持ち主の
    /// 行（`DEC-V4M7BS`）の採用テイクで、5値があるものだけ。 **並びが前の行のテイクを
    /// 引いていた。** 先に録ったのが並びの後ろの行だと、5値の無いテイクを引いて、
    /// 持ち主の素材があるのに綴りが黙って鳴らなかった。
    ///
    /// 台帳の1つの版から読む。 解いている間に録音が確定しても、途中の版を混ぜない。
    pub(super) fn materials_by_cell(
        &mut self,
        root: &std::path::Path,
        rules: &koeru_core::presamp::Rules,
        preset: koeru_core::preset::MethodPreset,
    ) -> Result<(
        std::collections::BTreeMap<koeru_model::id::SubbankId, Materials>,
        koeru_model::subbank::Cells,
    )> {
        let (runtime, lease) = {
            let open = self.opened()?;
            (Arc::clone(&open.runtime), open.lease)
        };
        let session = runtime.read(&lease)?;
        let facet = session.materials()?;
        let cells = facet.cells().clone();
        // 試唱が鳴らさない役割（語尾）を引くための一覧。 書き出しは同じ事実から語尾も配る。
        // 一覧は方式ごとに描く——枠の方式で語尾の綴りが違う。 空の音源は事前設定の方式で描く。
        let mut catalogs = Vec::new();
        for method in cells
            .as_slice()
            .iter()
            .map(|c| c.method)
            .chain(std::iter::once(preset.method))
        {
            if !catalogs.iter().any(|(m, _)| *m == method) {
                catalogs.push((
                    method,
                    koeru_model::target::Catalog::new(rules, method, preset.set),
                ));
            }
        }
        let resolution = facet.resolve(UseContext::Preview, |(cell, alias)| {
            let method = cells.get(*cell).map_or(preset.method, |c| c.method);
            catalogs
                .iter()
                .find(|(m, _)| *m == method)
                .map_or(Role::Cv, |(_, catalog)| Role::of(catalog, alias))
        });

        let mut out: std::collections::BTreeMap<koeru_model::id::SubbankId, Materials> = cells
            .as_slice()
            .iter()
            .map(|c| (c.id, Materials::default()))
            .collect();
        // 周波数表はテイクごとに1度だけ引く。 綴りごとに引くと、同じ表を何度も読む。
        let mut tables: HashMap<koeru_model::id::TakeId, Option<Vec<f64>>> = HashMap::new();
        for c in resolution.used() {
            let (cell, alias) = &c.key;
            let (Some(rel), Some(oto)) = (facet.rel_path(c.take), facet.oto(c)) else {
                continue;
            };
            let table = match tables.get(&c.take) {
                Some(t) => t.clone(),
                None => {
                    let t = session.analysis_of(c.take)?.map(|a| a.frq.f0);
                    tables.insert(c.take, t.clone());
                    t
                }
            };
            let m = out.entry(*cell).or_default();
            m.paths.insert(alias.clone(), root.join(rel));
            if let Some(f0) = table {
                m.tables.insert(alias.clone(), f0);
            }
            m.otos.insert(alias.clone(), *oto);
        }
        Ok((out, cells))
    }
}
