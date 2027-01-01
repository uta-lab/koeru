//! 書き出し。手前の関門、配布に出す値、書き出しと履歴、書き出したものを見せる。

use koeru_core::db::{Ledger, LedgerError};
use koeru_core::project::Method;
use koeru_failure::Class;
use koeru_runtime::distribution;

use super::{Preflight, Studio};
use crate::error::{AppError, Result};
use crate::packaging;

/// [`Studio::start_new_export_generation`] の台帳の側。
pub(super) fn new_export_generation(ledger: &mut Ledger) -> std::result::Result<(), LedgerError> {
    let mut s = ledger.review_state()?;
    if !s.exported {
        return Ok(());
    }
    s.exported = false;
    ledger.put_review_state(&s)
}

impl Studio {
    /// 採用している素材が変わったので、書き出しの単位を1つ進める（`REQ-DVG4ZR`）。
    ///
    /// `exported` を下ろす。 **下ろさないと、一度書き出したあとは何も触れない**
    /// ——`ReviewQueue` の書き出し済みは終端で、確認も編集も録り直しも
    /// `AlreadyExported` で断られる。録り足したものを書き出す経路も無くなる。
    ///
    /// モードと上限超過は動かさない。 まとめて確認へ移った人を、
    /// テイクを1つ録るたびに1件ずつの確認へ戻すことになる。
    pub(super) fn start_new_export_generation(&mut self) -> Result<()> {
        Ok(new_export_generation(&mut *self.writer()?)?)
    }

    /// ファイル名を NFC に揃える（`REQ-BF3CAC`）。
    ///
    /// macOS はファイル作成後の名前を分解形で返すことがある。
    /// 揃えないと、同じ「が」が別の文字列として台帳と食い違う。
    /// 書き出しの直前にも通す。 分解形のまま配ると、受け手の環境で見つからない。
    ///
    /// 返るのは直した数。
    #[tracing::instrument(skip(self))]
    pub fn normalize_file_names(&mut self) -> Result<usize> {
        let dir = self.opened()?.dir().audio_dir();
        Ok(koeru_core::text::normalize_names_to_nfc(&dir)?)
    }

    /// NFC でない名前が残っていないか（`REQ-BF3CAC`）。
    ///
    /// 書き出しの関門。 残っていたら書き出さない。
    #[tracing::instrument(skip(self))]
    pub fn non_nfc_names(&mut self) -> Result<Vec<String>> {
        let dir = self.opened()?.dir().audio_dir();
        Ok(koeru_core::text::find_non_nfc_names(&dir)?)
    }

    /// 書き出す前の関門（`REQ-XBTGR5`, `REQ-BF3CAC`）。
    ///
    /// 収録中の判定ではない。 ここでだけ、壊れた成果物が完成へ到達する経路を塞ぐ。
    #[tracing::instrument(skip(self))]
    pub fn preflight(&mut self) -> Result<Preflight> {
        // 名前は先に直す。 直せるものを関門で止めない。
        let renamed = self.normalize_file_names()?;
        let non_nfc = self.non_nfc_names()?;
        let clipped = self.writer()?.clipped_adopted_takes()?;
        Ok(Preflight {
            renamed_to_nfc: renamed,
            non_nfc_names: non_nfc,
            clipped_takes: clipped
                .into_iter()
                .map(|(row_id, _, runs)| (row_id, runs))
                .collect(),
        })
    }

    /// 配布に出す値を読む（`PROFILE-M4`）。
    ///
    /// まだ決めていなければ既定値。 表示名から作った配布名が入っている
    /// （`DEC-S4WCKF`）ので、画面は空欄から始めなくてよい。
    #[tracing::instrument(skip(self))]
    pub fn package_settings(&mut self) -> Result<koeru_core::db::Distribution> {
        let manifest = self.opened()?.dir().read_manifest()?;
        Ok(distribution::settings(&mut *self.writer()?, &manifest)?)
    }

    /// 配布に出す値を保存する（`PROFILE-M4`）。
    ///
    /// # Errors
    ///
    /// プロジェクトを開いていない、受け付けられない設定、台帳を書けない。
    #[tracing::instrument(skip(self, d))]
    pub fn set_package_settings(&mut self, d: &koeru_core::db::Distribution) -> Result<()> {
        Ok(distribution::save_settings(&mut *self.writer()?, d)?)
    }

    /// 画面から来た設定を、保存してある値に重ねて保存する。 画像は変えない。
    ///
    /// 読みと書きを、1回取った書き手の鍵の下で行う。 GraphQL の意図は `Studio` の鍵を取らずに
    /// 同じ値を書くので、鍵を離すと、あいだに入れ替わった画像を元へ戻してしまう。
    ///
    /// # Errors
    ///
    /// プロジェクトを開いていない、受け付けられない設定、台帳を読み書きできない。
    #[tracing::instrument(skip(self, input))]
    pub fn merge_package_settings(&mut self, input: &distribution::SettingsInput) -> Result<()> {
        let manifest = self.opened()?.dir().read_manifest()?;
        let mut ledger = self.writer()?;
        let next = distribution::merged(distribution::settings(&mut ledger, &manifest)?, input);
        Ok(distribution::save_settings(&mut ledger, &next)?)
    }

    /// アイコンか立ち絵を入れ替える（`REQ-350GRR`）。 `None` は外す。 画像は受け取った側が
    /// [`distribution::prepare_image`] で確かめてから渡す。
    ///
    /// # Errors
    ///
    /// プロジェクトを開いていない、台帳を読み書きできない。
    #[tracing::instrument(skip(self, role, image))]
    pub fn set_package_image(
        &mut self,
        role: distribution::ImageRole,
        image: Option<distribution::PreparedImage>,
    ) -> Result<()> {
        let manifest = self.opened()?.dir().read_manifest()?;
        Ok(distribution::set_image(
            &mut *self.writer()?,
            &manifest,
            role,
            image,
        )?)
    }

    /// いま書き出せるか（`REQ-PE3VX3`, `REQ-96JNRE`）。
    #[tracing::instrument(skip(self))]
    pub fn package_state(&mut self) -> Result<packaging::PackageState> {
        let dir = self.opened()?.dir().clone();
        let manifest = dir.read_manifest()?;
        let gates = self.package_gates()?;
        let rules = self.current_rules()?;
        packaging::state(&dir, &mut *self.writer()?, &rules, &manifest, gates)
    }

    /// 書き出しの手前にある、配布物の外の関門（`INV-4Q5G7H`）。
    ///
    /// **読むだけ。** `ensure_otos_ready` の検証は値を直すので、状態を
    /// 引くだけのつもりで呼ばれるものが台帳を書き換えてはいけない。
    /// 直しの結果はキューに残る（直せない違反は `Blocked` になる）ので、
    /// ここで読む `all_confirmed` が一度直したあとの姿を映す。
    ///
    /// 素材の名前はここで見ない（`REQ-BF3CAC`）。 判定するには先に直しを
    /// 走らせる必要があり、`preflight` がそれを持っている。**同じことを
    /// 2箇所で判定すると、どちらが先に走ったかで答えが変わる。**
    #[tracing::instrument(skip(self))]
    fn package_gates(&mut self) -> Result<packaging::Gates> {
        let missing = self.writer()?.adopted_rows_without_oto()?;
        let conflicting = self.writer()?.adopted_conflicting_aliases()?;
        let confirmed = self.opened()?.review.all_confirmed();
        Ok(packaging::Gates {
            otos_ready: confirmed && missing.is_empty() && conflicting.is_empty(),
        })
    }

    /// 配布物に入るファイルの一覧（`REQ-JM685Q` の同梱物）。
    #[tracing::instrument(skip(self))]
    pub fn package_contents(&mut self) -> Result<Vec<(String, u64)>> {
        let dir = self.opened()?.dir().clone();
        let manifest = dir.read_manifest()?;
        let rules = self.current_rules()?;
        packaging::preview(&dir, &mut *self.writer()?, &rules, &manifest)
    }

    /// 書き出す（`OBL-7ZW7JC`, `OBL-1MTJD6`）。
    ///
    /// 先に `REQ-BF3CAC` の関門を通す。 素材の名前が受け手の環境で
    /// 見つからなくなる状態のまま包まない。
    ///
    /// 版の札は受け取らない。 配布に出す値として保存してあるものを使う
    /// （`REQ-DVG4ZR`）——**2箇所で打たせると、配布物と履歴で違う値になる。**
    #[tracing::instrument(skip(self))]
    pub fn export_package(&mut self) -> Result<packaging::Exported> {
        // 先頭の配布物を、その下書きの番号で（`DEC-XA52CJ`）。 配布物と版を選ぶ口は
        // `export_distribution`。
        let target = self.first_target()?;
        self.export_package_to(&target)
    }

    /// 下位方式へ書き出す（`REQ-D0H2D5`, `REQ-Z29XFW`, `REQ-T5MVAR`）。
    ///
    /// 独立した音源ルート・独立した ZIP になる。 元の書き出しと同じ関門を
    /// 通す——名前も確認も、方式を変えても緩まない。
    ///
    /// **5値は対象方式の規約プリセットで作り直す**（`REQ-B7E6YV`）。
    /// 流用すると、語頭の子音区間を持ったままの oto が単独音として配られる。
    ///
    /// # Errors
    ///
    /// 確認が残っている、名前が使えない、被覆が満ちていない、
    /// 検証に通らない、包めない。
    #[tracing::instrument(skip(self), fields(method = method.as_str()))]
    pub fn export_downgrade(&mut self, method: Method) -> Result<packaging::Exported> {
        let target = self.first_target()?;
        self.export_downgrade_to(method, &target)
    }

    /// 書き出したものを、OS のファイルマネージャで見せる（`REQ-KW0AR4`）。
    ///
    /// **利用者にフォルダ操作を要求しないが、到達経路は残す。**
    /// 作れるのに手が届かないと、配り物として成立しない。
    ///
    /// 画面へパスを渡さない（`REQ-KW0AR4`）。 受け取るのは連番で、
    /// 在り処は台帳から引く。渡すと、通常モードの画面にパスが出る経路ができる。
    ///
    /// # Errors
    ///
    /// その連番の記録が無い、ファイルが消えている、開けない。
    #[tracing::instrument(skip(self), fields(seq))]
    pub fn reveal_release(&mut self, seq: i32) -> Result<()> {
        let dir = self.opened()?.dir().exports_dir();
        let release = self
            .writer()?
            .releases()?
            .into_iter()
            .find(|r| r.seq == seq)
            .ok_or_else(|| {
                AppError::new(
                    "package.unknown_release",
                    Class::Conflict,
                    "その書き出しの記録が無い",
                )
            })?;

        let path = dir.join(&release.archive_name);
        if !path.is_file() {
            // 本人が配り物を動かした・消したこともありうる。記録を直さず、無いと伝える。
            return Err(AppError::new(
                "package.archive_missing",
                Class::Rejected,
                "その配り物が見つからない",
            ));
        }
        // OS の失敗の中身はパスを含みうるので捨てる。
        tauri_plugin_opener::reveal_item_in_dir(&path).map_err(|_| {
            AppError::new(
                "package.reveal_failed",
                Class::Unsupported,
                "配り物の置き場所を開けない",
            )
        })
    }

    /// 開いている音源のフォルダを、OS のファイルマネージャで見せる（`REQ-KW0AR4`）。
    ///
    /// 画面へパスを渡さない。 在り処は開いている音源から引く。 見せるだけで、
    /// フォルダの中身は読まない。
    ///
    /// # Errors
    ///
    /// プロジェクトを開いていない、OS が開けない。
    #[tracing::instrument(skip(self))]
    pub fn reveal_project(&self) -> Result<()> {
        let root = self.opened()?.dir().root().to_path_buf();
        // OS の失敗の中身はパスを含みうるので捨てる。
        tauri_plugin_opener::reveal_item_in_dir(&root).map_err(|_| {
            AppError::new(
                "project.reveal_failed",
                Class::Unsupported,
                "音源のフォルダを開けない",
            )
        })
    }

    /// 書き出しの履歴（`REQ-DVG4ZR`）。古い順。
    #[tracing::instrument(skip(self))]
    pub fn releases(&mut self) -> Result<Vec<koeru_core::release::Release>> {
        Ok(self.writer()?.releases()?)
    }
}
