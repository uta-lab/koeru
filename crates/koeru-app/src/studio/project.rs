//! ライブラリと音源（プロジェクト）。作る、開く、閉じる、名前と色、方式と規則、進み具合。

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use koeru_audio::Session;
use koeru_core::db::Ledger;
use koeru_core::project::{HandoffState, Library, Manifest};
use koeru_core::{song, ust};
use koeru_failure::Class;
use koeru_model::image_color::ImageColor;
use koeru_runtime::ProjectRuntime;
use koeru_runtime::jobs::{JobConfig, JobRuntime};
use koeru_runtime::time::now_rfc3339;
use uuid::Uuid;

use super::{
    LibraryEntry, LibraryMigrationState, Open, Progress, ProjectCaches, Studio, VoiceState,
    already_recording, count_rows, library_migration_state, manifest_method, preset_of, rules_of,
    voice_state,
};
use crate::error::{AppError, Result};
use crate::playback_lease::PlaybackLease;

impl Studio {
    /// ライブラリを開く。無ければ作る。
    #[tracing::instrument(skip(library_root))]
    pub fn open(library_root: PathBuf) -> Result<Self> {
        Ok(Self {
            library: Library::open(library_root)?,
            boot: crate::LibraryBoot::default(),
            // 起動時に1度だけ選ぶ（`TGT-ALN-004`。テイクごとに 96MiB を読み直さない）。
            // モデルが無いのはビルドの失敗（`DEC-281C1R`）。ここで止める。
            aligner: crate::align::Chosen::detect()?,
            open: None,
            lease: None,
            session: Session::new(),
            recording: None,
            guide_offset_at_start: None,
            device: None,
            watch: None,
            gain_before: None,
            leak: None,
            may_mix: false,
            output: PlaybackLease::new(),
            // 作業スレッドを起こせなければ回復できない（`JobRuntime::start`）。
            jobs: JobRuntime::start(JobConfig::default()),
            prerender: None,
            #[cfg(any(test, feature = "test-hooks"))]
            test_analysis_deadline: None,
            observed: HashMap::new(),
            ever_previewed: false,
            #[cfg(any(test, feature = "test-hooks"))]
            test_device_alive: None,
        })
    }

    /// 起動時にライブラリの置き場所について分かったこと（`DEC-2Q60RX`）。
    ///
    /// 画面への表示はまだ持たない（表示は T09 の notices）。 ここは検出と結果の
    /// 保持まで。
    #[must_use]
    pub fn boot(&self) -> crate::LibraryBoot {
        self.boot
    }

    /// ライブラリの中身。manifest が読めないものも落とさず返す。
    #[tracing::instrument(skip(self))]
    pub fn projects(&self) -> Result<Vec<(Uuid, Option<Manifest>)>> {
        Ok(self
            .library
            .list()?
            .into_iter()
            .map(|(d, m)| (d.id(), m.ok()))
            .collect())
    }

    /// プロジェクトを作り、録音リストを入れる。
    ///
    /// 既定は単独音、収録音高は1本（A3）。 選ばせる画面が無いときの入口。
    ///
    /// # Errors
    ///
    /// ライブラリの作成か台帳の書き込みが失敗したとき。
    #[tracing::instrument(skip(self, display_name))]
    pub fn create_project(&mut self, display_name: &str) -> Result<Uuid> {
        self.create_project_with(
            display_name,
            "single",
            &[koeru_core::preset::DEFAULT_TONE_MIDI],
        )
    }

    /// 方式プリセットを選んでプロジェクトを作る（`REQ-QSVF0D`）。
    ///
    /// リスト生成まで一度に済ませる。 空のプロジェクトを作って
    /// 別の操作でリストを入れさせると、その間の状態が意味を持たない。
    ///
    /// 多音階では音高ごとにサブディレクトリを作る（`REQ-8KSMYN`）。
    /// 収録開始の時点で構成を確定させ、あとからファイルを移さない。
    ///
    /// # Errors
    ///
    /// プリセットが無い、リストを生成できない、台帳を書けないとき。
    // 画面から来た識別子はスパンに載せない。 固定の語彙のつもりでも、検査する前に載る。
    #[tracing::instrument(skip(self, display_name, preset_id, tones), fields(tones = tones.len()))]
    pub fn create_project_with(
        &mut self,
        display_name: &str,
        preset_id: &str,
        tones: &[i32],
    ) -> Result<Uuid> {
        self.create_project_with_presamp(display_name, preset_id, tones, None)
    }

    /// 綴りの表を選んでプロジェクトを作る（`REQ-7JKQW6`, `DEC-99N2X1`）。
    ///
    /// `presamp` は本人が選んだ `presamp.ini` の中身。 `None` なら同梱の既定。
    /// 選んだ表はここで固定し、台帳に写しを持つ——あとから変える道は無い。
    ///
    /// **作ったあとでフォルダへ置かせていた。** 台帳は作った瞬間に既定の表で
    /// 綴りを書くので、あとから置いた表は台帳と噛み合わず、差し替えた綴りは
    /// 一度も効かなかった。
    ///
    /// # Errors
    ///
    /// 表を読めない、プリセットが無い、リストを生成できない、台帳を書けないとき。
    #[tracing::instrument(
        skip(self, display_name, preset_id, tones, presamp),
        fields(tones = tones.len(), presamp = presamp.is_some())
    )]
    pub fn create_project_with_presamp(
        &mut self,
        display_name: &str,
        preset_id: &str,
        tones: &[i32],
        presamp: Option<&[u8]>,
    ) -> Result<Uuid> {
        // 画面から来た識別子を文言へ差し込まない（`DEC-F4THVT`）。
        let preset = koeru_core::preset::by_id(preset_id).ok_or_else(|| {
            AppError::new(
                "preset.unknown",
                Class::InvalidInput,
                "知らない方式プリセット",
            )
        })?;
        // 本数も音高も本人が決める（`REQ-QSVF0D`）。弾くのは鳴らせないものだけ。
        let tones = koeru_core::tone::normalize(tones)?;
        // 綴りの表（`REQ-7JKQW6`）。 書いていない節は既定で埋める——テンプレート
        // だけ差し替えた表でも、所属表が空のまま録音リストを作らない。
        let rules = match presamp {
            None => koeru_core::presamp::Rules::builtin(preset.set),
            Some(bytes) => {
                let text = koeru_core::text::decode(bytes, koeru_core::text::TextEncoding::Utf8)
                    .or_else(|_| {
                        koeru_core::text::decode(bytes, koeru_core::text::TextEncoding::Cp932)
                    })
                    .map_err(|_| {
                        AppError::new(
                            "presamp.unreadable",
                            Class::InvalidInput,
                            "presamp.ini を読めない。UTF-8 か Shift_JIS で保存してほしい",
                        )
                    })?;
                koeru_core::presamp::parse(&text).or_builtin(preset.set)
            }
        };
        // 写しは表そのものではなく、書き直した形で持つ。 開いたときに突き合わせる
        // 控え（`ProjectDir::restore_presamp`）と同じ文字列になる。改行は配布する
        // `presamp.ini` と揃える——控えを開いた人が見比べられる。
        let snapshot = koeru_core::presamp::write(&rules, koeru_package::profile::NEWLINE);
        let list = preset.reclist(&rules)?;
        let dir = self.library.create(&Manifest {
            // 外から入る文字列は境界で NFC へ（`REQ-N4GQGY`）。
            // 分解形のまま持つと、配布物の全ファイルがそれを引き継ぐ。
            display_name: koeru_core::text::to_nfc(display_name),
            method: manifest_method(&preset, tones.len() > 1),
            item_count: u32::try_from(list.len() * tones.len()).unwrap_or(0),
            derived_from: None,
            preset_id: Some(preset.id.to_owned()),
            inventory_version: Some(preset.inventory_version),
        })?;

        // 音高ごとのサブディレクトリ（`REQ-8KSMYN`）。ASCII の英語音名。
        // 収録後に移す処理は持たないので、ここで全部作っておく。
        if tones.len() > 1 {
            for t in &tones {
                std::fs::create_dir_all(dir.audio_dir().join(koeru_core::tone::name(*t)))?;
            }
        }

        let mut ledger = Ledger::open(dir.db_path())?;
        ledger.put_presamp_snapshot(&snapshot)?;
        dir.write_presamp(&snapshot)?;
        ledger.install_reclist_for_tones(&list, &rules, preset.method, Some(preset.id), &tones)?;

        // 初回のとっかかりに要る最小限だけ入れる（`REQ-HY9FJS`）。
        // 曲バンクではない。本人が外せる。
        let at = now_rfc3339();
        for (i, song) in ust::bundled_songs().iter().enumerate() {
            ledger.put_song(&format!("bundled-{i}"), song, true, &at)?;
        }
        Ok(dir.id())
    }

    /// ライブラリを、環と色まで含めて挙げる（`Q-N5K70M`）。
    ///
    /// 音源ごとに台帳を**読み取り専用で**開く（`DEC-32RA06`）。 [`Self::projects`] は
    /// manifest しか読まないので、到達度も環も出せない——名前と数字の行になる。
    /// 開いている音源の台帳とは別に、ここで一時的に開いて読み、閉じる。
    ///
    /// **一覧では移行しない。** 台帳の migration の状態を [`LibraryEntry::migration`]
    /// に出すだけで、`Current` のときだけ今までどおり [`LibraryEntry::state`] を読む。
    /// 移行が要る台帳を一覧を出すだけで書き換えると、一覧を開いただけで
    /// 全プロジェクトが黙って移行されることになる。移行するのは `open_project`。
    ///
    /// 読めない音源も落とさない。 manifest が壊れていても席は残す
    /// （`crate::studio::Studio::projects` と同じ扱い）。
    ///
    /// # Errors
    ///
    /// ライブラリのディレクトリを読めないとき。個々の音源の失敗では返らない。
    #[tracing::instrument(skip(self))]
    pub fn library(&self) -> Result<Vec<LibraryEntry>> {
        Ok(self
            .library
            .list()?
            .into_iter()
            .map(|(dir, manifest)| {
                let manifest = manifest.ok();
                // manifest が読めなければ作り方も分からない。 単独音として読む
                // ——一覧に出す数が少し違うだけで、台帳は書き換えない。
                let preset = manifest.as_ref().map_or_else(
                    || {
                        koeru_core::preset::by_id("single")
                            .unwrap_or_else(|| unreachable!("同梱プリセットに single がある"))
                    },
                    preset_of,
                );
                let migration = library_migration_state(&dir);
                // 今の版のときだけ、開いていない音源でも綴りはその音源のものを使う
                // （`REQ-7JKQW6`）。 台帳の写しから読む（`DEC-99N2X1`）。 フォルダの控えは
                // 読まない——書き換えられたままの表で数えると、開いたときと数が変わる。
                let state = matches!(migration, LibraryMigrationState::Current)
                    .then(|| Ledger::open(dir.db_path()).ok())
                    .flatten()
                    .and_then(|mut l| {
                        let rules = rules_of(&mut l, preset.set).ok()?;
                        voice_state(&mut l, &rules, preset).ok()
                    });
                LibraryEntry {
                    id: dir.id(),
                    manifest,
                    state,
                    migration,
                }
            })
            .collect())
    }

    /// 表示名を変える（`DEC-DC5MGR`）。
    ///
    /// 動くのは表示名だけ。 ディレクトリ名は不変の UUID なので（`REQ-KBGD0X`）、
    /// 改名でパスは動かず、録れたものも原音設定も触らない。
    ///
    /// 空にはできない。 表示名は完成の条件（`REQ-993MGY`）なので、
    /// 空へ改名できると、完成していた音源を後から未完成に落とせてしまう。
    ///
    /// # Errors
    ///
    /// 名前が空のとき、音源が無いとき、manifest を書けないとき。
    #[tracing::instrument(skip(self, display_name))]
    pub fn rename_project(&mut self, id: Uuid, display_name: &str) -> Result<()> {
        let name = display_name.trim();
        if name.is_empty() {
            return Err(AppError::new(
                "app.empty_name",
                Class::InvalidInput,
                "名前を空にはできない。1文字以上入れてほしい",
            ));
        }
        let dir = self.library.open_project(id)?;
        let manifest = Manifest {
            display_name: koeru_core::text::to_nfc(name),
            ..dir.read_manifest()?
        };
        dir.write_manifest(&manifest)?;
        Ok(())
    }

    /// 開いている音源のいまの姿（`DEC-ZKQGJ0`、`DEC-V1HS9G`）。
    ///
    /// 名前と作り方も一緒に返す。 画面の帯にも設定の面にも要るので、
    /// 分けると同じ音源のために2回往復することになる。改名で変わるが、
    /// 改名も台帳を無効化する側の操作なので、取り直しの契機は同じ。
    ///
    /// # Errors
    ///
    /// 音源を開いていないとき、manifest か台帳を読めないとき。
    #[tracing::instrument(skip(self))]
    pub fn voice_state(&mut self) -> Result<VoiceState> {
        let manifest = self.opened()?.dir().read_manifest()?;
        let preset = preset_of(&manifest);
        let open = self.opened_mut()?;
        let rules = open.rules.clone();
        let mut state = voice_state(&mut *open.writer()?, &rules, preset)?;
        state.display_name = manifest.display_name;
        state.method = manifest.method.as_str().to_owned();
        state.rows = count_rows(&mut *open.writer()?)?;
        Ok(state)
    }

    /// イメージカラーを選ぶ。 `None` は選んでいない状態へ戻す（`DEC-DE1SN0`）。
    ///
    /// 選んだあとの色を返す。 録ったものにも収録セッションにも触らない。 `open_project` を
    /// 呼ばないので、録っている途中でも変えられる。
    ///
    /// # Errors
    ///
    /// プロジェクトを開いていない、台帳を書けない。
    #[tracing::instrument(skip(self, color))]
    pub fn choose_image_color(&mut self, color: Option<ImageColor>) -> Result<Option<ImageColor>> {
        self.writer()?.choose_image_color(color)?;
        Ok(color)
    }

    /// プロジェクトを開く。収録セッションを1つ始める（`REQ-RJ3JMN`）。
    ///
    /// **同じ音源を開き直すときは、何もしない。** 画面は経路を移るたびに
    /// ここを通る（`queries.ts` の `openProjectQuery` は `gcTime: 0`）。
    /// 毎回 `Open` を作り直すと `session_id` が 0 に戻るので、
    /// **開いたままのストリームで録った次のテイクが、`takes.session_id` の
    /// 外部キーに当たって落ちる。WAV を確定させたあとに落ちる**
    /// （`finish_take` の「ここまででファイルは確定している」より下）。
    /// 音・曲・テイクの面を行き来するだけで起きる。**踏んだ。**
    ///
    /// **別の音源へ移るときは、開いているストリームを落とす。**
    /// セッションは音源ごとの台帳に属する（`REQ-RJ3JMN`）ので、前の音源の
    /// ストリームを残したままだと、`chosen_device` がそれを「開いている」と
    /// 答えて `arm_device` を飛ばさせ、同じ外部キーに当たる。
    ///
    /// 収録中は移らせない。 途中のテイクを捨てるしかなくなるが、
    /// 排出スレッドは止められると書きかけを確定させる（`pump` の
    /// 「書きかけを捨てない」）。台帳に載らない WAV が孤児として残る。
    ///
    /// 開くときに、落ちたあとに残ったものを見て回る（`koeru_core::capture::verify`）。
    /// 孤児は予定と突き合わせて [`Self::capture_report`] に並べるだけで、採りも消しもしない。
    ///
    /// **移行はここで走らせる。** 一覧（[`Self::library`]）は読み取り専用で状態を
    /// 出すだけで、台帳を書き換えない（`DEC-32RA06`）。 移行できない・新しい版の
    /// 台帳は、型のついた失敗で断って開かない。
    ///
    /// **台帳を開く・移行する・検証する部分は [`ProjectRuntime::open`] が持つ**
    /// （`DEC-PN82FW`）。 ここは、その書き手を使う綴りの表の確認と確認キューの
    /// 組み直しだけを足す。
    ///
    /// **別の音源へ移るときは、次が開けると分かってから前を閉じる。** 失敗しうる
    /// こと（一覧の照会、移行、検証、綴りの表、確認キュー）を全部先に済ませ、
    /// 開けたときだけ前の音源を手放す。 開けなかったら前の音源は何も変わらず、
    /// ストリームも開いたまま残る。 別々の台帳なので、2つの実行時は一瞬だけ並ぶ。
    /// 前を手放すときは、前の実行時を `close` して貸与を失効させ（それを握っていた
    /// 呼び出し側、`AppState` の枠や将来の GraphQL の resolver は
    /// `runtime.lease_expired` を受け取る）、背後の仕事と再生も止める
    /// （[`Self::stop_preview`]）。 前の音源のための仕事が、移った先の資源を
    /// 触らないようにする。
    #[tracing::instrument(skip(self))]
    pub fn open_project(&mut self, id: Uuid) -> Result<()> {
        if let Some(open) = &self.open {
            if open.dir().id() == id {
                return Ok(());
            }
            if self.recording.is_some() {
                return Err(already_recording());
            }
        }
        let dir = self.library.open_project(id)?;
        let switching = self.open.is_some();
        let runtime = ProjectRuntime::open(dir)?;
        match Self::build_open(&runtime) {
            Ok(open) => {
                // ここまで失敗しうるものは全部済んでいる。 前の音源を手放す。
                // 閉じられなくても（もう閉じていた）、次は開けているので進む。
                if let Err(e) = self.release_project() {
                    e.record("project.switch_close");
                }
                self.open = Some(open);
                tracing::info!(switching, "プロジェクトを開いた");
                Ok(())
            }
            Err(e) => {
                // 開けなかった。 貸与を振ったまま放り出さない。
                if let Err(close) = runtime.close(runtime.lease()) {
                    koeru_failure::record_failure(
                        &close,
                        koeru_failure::Outcome::NotCommitted,
                        "project.open_rollback",
                    );
                }
                Err(e)
            }
        }
    }

    /// 開いたばかりの実行時から、書き手の側の状態を組む。
    ///
    /// 書き手は文ごとに取って手放す（`Open::writer` の doc）。 ファイルを触る
    /// `restore_presamp` は書き手を握らずに行う。
    fn build_open(runtime: &Arc<ProjectRuntime>) -> Result<Open> {
        let lease = *runtime.lease();
        let dir = runtime.dir();
        // 確認キューは開くときに組み直す（`crate::review`）。
        // 遷移をやり直すのではなく、書いてあった状態をそのまま載せる。
        let (review, review_takes) = crate::review::load(&mut *runtime.writer(&lease)?)?;
        let set = preset_of(&dir.read_manifest()?).set;
        // 綴りの表は台帳の写し（`DEC-99N2X1`）。 写しを持たない古いプロジェクトは、
        // 作ったときの台帳が既定の表で書かれているので、既定を写しにする。
        let stored = runtime.writer(&lease)?.presamp_snapshot()?;
        let snapshot = if let Some(t) = stored {
            t
        } else {
            let t = koeru_core::presamp::write(
                &koeru_core::presamp::Rules::builtin(set),
                koeru_package::profile::NEWLINE,
            );
            runtime.writer(&lease)?.put_presamp_snapshot(&t)?;
            t
        };
        // 配布物のフォルダ名の既定は表示名から作る（`DEC-S4WCKF`）。 SQL の移行では作れないので、
        // まだ決まっていない配布物へここで入れる。 決まっているものには触れない。
        let display_name = dir.read_manifest()?.display_name;
        runtime.writer(&lease)?.fill_default_archive_name(
            &koeru_core::names::default_distribution_name(&display_name),
        )?;
        // フォルダの控えが書き換えられていれば戻し、中身を別名で残す。
        let presamp_restored = dir.restore_presamp(&snapshot)?;
        if presamp_restored.is_some() {
            tracing::info!("書き換えられた綴りの表を戻した");
        }
        let rules = koeru_core::presamp::parse(&snapshot).or_builtin(set);
        Ok(Open {
            runtime: Arc::clone(runtime),
            lease,
            session_id: 0,
            rules,
            review,
            review_takes,
            presamp_restored,
            caches: ProjectCaches::new(),
        })
    }

    /// 開いているプロジェクトを閉じる。
    ///
    /// 収録中は閉じない（[`Self::open_project`] が移るのを断るのと同じ理由。
    /// `app.already_recording`）。 閉じられるなら、再生と背後の仕事を止め、
    /// ストリームを落とし、実行時の貸与を閉じて、何も開いていない状態へ戻る。
    ///
    /// 閉じたあとはプロジェクトが要る操作が `app.no_project` で断られ、
    /// 開き直せば新しい貸与が振られる（同じ値は二度と出ない）。
    ///
    /// **tauri-specta の操作にしない**（`DEC-NWRM7M`）。 Rust の呼び出し側と
    /// 試験が使い、画面からは T09 の GraphQL `closeProject` が呼ぶ。
    ///
    /// # Errors
    ///
    /// プロジェクトを開いていないとき（`app.no_project`）、収録中のとき
    /// （`app.already_recording`）。
    #[tracing::instrument(skip(self))]
    pub fn close_project(&mut self) -> Result<()> {
        self.opened()?;
        if self.recording.is_some() {
            return Err(already_recording());
        }
        self.release_project()?;
        tracing::info!("プロジェクトを閉じた");
        Ok(())
    }

    /// 開いているプロジェクトを手放す。 無ければ何もしない。
    ///
    /// 順序が要る。 まず再生と背後の仕事を止め、ストリームを落とす（排出スレッドが
    /// 先。`disarm`）。 そのあとで実行時の貸与を閉じる——閉じたあとに残った仕事が
    /// 書き手を取ろうとすれば、`runtime.lease_expired` で断られる。
    /// `Open` を捨てることで、プロジェクトの寿命を持つ写し（[`ProjectCaches`]）も
    /// 一緒に捨てる。
    ///
    /// **`JobRuntime` の貸与も、実行時を閉じる前に取り消す**（[`JobRuntime::cancel_lease`]）。
    /// 前でも後でもよい（台帳への書き込みは貸与が閉じていれば writer が断る）が、前にする——
    /// 実行時が閉じているのに「公開してよい」と言える間を作らない。 取り消すと、走っている解析には
    /// 合図が立ち、待っている仕事は外れ、遅れて戻った完了は公開されない。 これで、閉じた
    /// project へ（開き直した同じ project へも）背後の仕事が書き戻さない（A → B → A）。
    fn release_project(&mut self) -> Result<()> {
        if self.open.is_none() {
            return Ok(());
        }
        self.stop_preview();
        self.disarm();
        if let Some(open) = self.open.take() {
            self.jobs.cancel_lease(&open.lease);
            open.runtime.close(&open.lease)?;
        }
        Ok(())
    }

    /// 背後の仕事の実行域。 アプリの寿命で1つ。
    ///
    /// **`Studio` の状態ロックの外から使うための持ち手。** `AppState` が組み立てのときに
    /// 写しを取り、待ち数（`REQ-JB00FB`）をロックの外から読む。 テイクの確定は解析を待つので、
    /// 待ち数がいちばん動くときに状態ロックが握られている。
    #[must_use]
    pub fn jobs(&self) -> Arc<JobRuntime> {
        Arc::clone(&self.jobs)
    }

    /// 背後で待っている仕事の数（`REQ-JB00FB`）。
    ///
    /// 「録音終了 → 試唱ボタン活性化」の間に、無言の待ち時間を作らない（`REQ-JB00FB`）。
    /// 画面はこれを見て、進んでいることを出す。
    ///
    /// 状態ロックの外から読むときは [`Self::jobs`] の写しから [`JobRuntime::counts`] を引く。
    #[must_use]
    pub fn pending_work(&self) -> usize {
        self.jobs.counts().pending
    }

    /// 開いているプロジェクトの実行時。
    ///
    /// **`Studio` の状態ロックの外から使うための持ち手。** `AppState` が
    /// `commands` の経路で開く・移る・閉じるたびにここから写しを取り、ロックの外の
    /// 枠へ置く（`AppState::project_runtime`）。 T09 の resolver はその枠を読む
    /// ——`finish_take` が数秒握るロックを待たない。
    ///
    /// 貸与が切れたあとに握り続けた持ち手は、`read` / `writer` が
    /// `runtime.lease_expired` を返す。
    #[must_use]
    pub fn runtime(&self) -> Option<Arc<ProjectRuntime>> {
        self.open.as_ref().map(|o| Arc::clone(&o.runtime))
    }

    /// 開いたときの検証が見つけた、落ちたあとに残った録音（`REQ-SBRJ8T`）。
    ///
    /// 孤児はどの行・どの収録セッションの録音かを予定から示す。 画面へはまだ出していない
    /// ——新しい操作を tauri-specta に足さず（`DEC-NWRM7M`）、consumer の契約の経路で出す。
    ///
    /// # Errors
    ///
    /// プロジェクトを開いていない。
    pub fn capture_report(&self) -> Result<koeru_core::capture::Report> {
        Ok((*self.opened()?.runtime.open_report()).clone())
    }

    /// 開いたときに戻した `presamp.ini` の中身を残したファイル名（`DEC-99N2X1`）。
    ///
    /// 戻していなければ `None`。
    ///
    /// # Errors
    ///
    /// プロジェクトを開いていない。
    pub fn presamp_notice(&self) -> Result<Option<String>> {
        Ok(self.opened()?.presamp_restored.clone())
    }

    /// 戻したことを本人が読んだので、知らせを下ろす（`DEC-99N2X1`）。
    ///
    /// # Errors
    ///
    /// プロジェクトを開いていない。
    pub fn dismiss_presamp_notice(&mut self) -> Result<()> {
        self.opened_mut()?.presamp_restored = None;
        Ok(())
    }

    /// いまの進み具合。
    #[tracing::instrument(skip(self))]
    pub fn progress(&mut self) -> Result<Progress> {
        let name = self.display_name()?;
        let preset = self.current_preset()?;
        // 提示順の先頭（`REQ-H7KYYF`）。 正準順で引くと、モードを切り替えても
        // 次のフレーズが変わらない。
        let next_row = self.next_presented_row()?;
        let open = self.opened_mut()?;
        let covered = open.writer()?.covered_units()?;
        let handoff = if open.writer()?.has_been_exported()? {
            HandoffState::Exported
        } else {
            HandoffState::NotExported
        };

        let required: std::collections::BTreeSet<String> = koeru_core::inventory::units(preset.set)
            .iter()
            .map(|u| u.kana.to_owned())
            .collect();

        // oto の検証はまだ通していない。 全部録れても AwaitingOto で止まる。
        let coverage = koeru_core::project::coverage_state(&required, &covered, false, &name);

        // いま歌える曲の数（`REQ-TX88WX`）。曲が1本も無くても進捗は読める。
        let status = self.song_status()?;

        // 音高ごとの消化率は詳細表示へ（`REQ-M5YW6F`）。跨いで足さない。
        let by_tone: Vec<(i32, usize, usize)> = self
            .writer()?
            .progress_by_tone()?
            .into_iter()
            .map(|(tone, (done, total))| (tone, done, total))
            .collect();

        // 残り（`REQ-859NB4`）。固定の見積もりで出す——実測は採らない（`DEC-7GMPAZ`）。
        //
        // 枠ごとに、台帳にある行のうち採用の無いものを、その枠の方式で数える
        // （`REQ-QSVF0D`, `REQ-TWR4K4`, `DEC-SN979J`）。 **作ったときの方式で数える**
        // ——方式の違う枠が並ぶと、音源に1つの方式で全部の枠を数えた残りは、どの枠の残りでも
        // なくなる。 台帳の行そのもので数えるので、行の ID の形（`s001@G3`、枠の番号つき）
        // に依らず、録った行は減り、詰め直した行は数に入る。
        let (remaining_rows, remaining_seconds) = {
            let ledger = &mut *self.writer()?;
            let cells = ledger.cells()?;
            let mut rows = 0_usize;
            let mut seconds = 0.0_f64;
            for cell in cells.as_slice() {
                let left = ledger.unrecorded_rows_of(cell.id, preset.set)?;
                seconds += koeru_core::pace::fixed_seconds(cell.method, &left, 1);
                rows += left.len();
            }
            (rows, seconds)
        };

        Ok(Progress {
            next_row,
            remaining_seconds,
            remaining_rows,
            covered: covered.len(),
            required: required.len(),
            coverage,
            handoff,
            by_tone,
            singable_songs: song::singable_count(&status),
            songs_in_bank: status.len(),
        })
    }

    /// いま開いているプロジェクトの方式プリセット（`REQ-QSVF0D`）。
    ///
    /// manifest が持つのは識別子だけ。 古いプロジェクトは識別子を持たないので、
    /// 方式から引く（`Manifest::preset_id` は後から足した）。
    ///
    /// **収録音高はここから来ない。** 方式と音高は別の選択なので、音高は
    /// 台帳（[`Ledger::recording_tones`]）が持つ。
    pub(super) fn current_preset(&mut self) -> Result<koeru_core::preset::MethodPreset> {
        Ok(preset_of(&self.opened()?.dir().read_manifest()?))
    }

    /// いま開いている音源のエイリアス規則（`REQ-7JKQW6`）。
    ///
    /// 写しを返す。 借りたまま台帳へ書きに行く箇所が多く、借用では通らない。
    /// 表は数百の文字列なので、経路あたり1回なら写しで足りる。
    pub(super) fn current_rules(&self) -> Result<koeru_core::presamp::Rules> {
        Ok(self.opened()?.rules.clone())
    }
}
