//! 配布に出す値と、名前を付けて残す配布物（`DEC-XA52CJ`）。 読む・写す・直す・消す。
//!
//! 配布物は台帳が持つ（`koeru_core::db::shelf`）。 ここは画面に出す形へ読み替え、入力を
//! 確かめる。 書き出しは [`export`] の口を通る。 下位方式の5値をアライナの規約で作り直す
//! ので、移行中の中身は `koeru-app` が持つ。
//!
//! **どれも収録セッションを始め直さない**（`REQ-RJ3JMN`）。 旧いコマンドは `Studio` から、
//! GraphQL は [`intent`] から、ここの同じ関数を呼ぶ。
//!
//! 断る理由は値で返す（`DEC-F4THVT`）。 [`DistributionError`] になるのは台帳やファイルを
//! 扱えないときと、受け付けられない設定のとき。

use std::collections::BTreeSet;

pub use koeru_core::db::Distribution;
pub use koeru_core::db::shelf::DistributionRefusal;
use koeru_core::db::shelf::{DistributionRecord, DistributionRevision, PackagedSubbankRecord};
use koeru_core::db::{Ledger, LedgerError};
use koeru_core::names;
use koeru_core::project::{Manifest, ProjectError};
pub use koeru_core::release::{Release, Validation};
use koeru_failure::{Class, Failure, Outcome};
use koeru_model::distribution::{next_version, uncovered};
use koeru_model::id::{DistributionId, SubbankId};
use koeru_model::subbank::{ToneRange, VoiceColor};
use koeru_package::icon::{self, IconError};
use koeru_package::profile::Profile;

use crate::ProjectReadSession;
use crate::host::HostFailure;
use crate::recording::{SubbankSummary, subbanks};
use crate::subbank::{Violation, preset_of, range_violation};

pub mod export;
pub mod intent;

// ## 配布に出す値

/// 音源で1つの配布の値（画像・名義・声の提供者・web・サンプル音声・規約）。 無ければ既定値。
///
/// 配布物ごとに変わる値（フォルダ名・版・規約の上書き）は入っていない。
fn source_settings(ledger: &mut Ledger, manifest: &Manifest) -> Result<Distribution, LedgerError> {
    Ok(ledger.distribution()?.unwrap_or_else(|| Distribution {
        distribution_name: names::default_distribution_name(&manifest.display_name),
        profile: Profile::default().as_str().to_owned(),
        portrait_opacity: 1.0,
        ..Distribution::default()
    }))
}

/// 配布に出す値を読む。 無ければ既定値を作る（`DEC-S4WCKF`）。
///
/// 既定の配布名は表示名から作る。 空欄から始めさせない。
///
/// フォルダ名と版は配布物ごとの値（`DEC-XA52CJ`）で、ここでは先頭の配布物（既定の「すべて」）の
/// ものを重ねて返す。 配布物が1つの音源の画面は、同じ口のまま同じに見える。
///
/// # Errors
///
/// 台帳を読めない。
#[tracing::instrument(skip(ledger, manifest))]
pub fn settings(ledger: &mut Ledger, manifest: &Manifest) -> Result<Distribution, LedgerError> {
    let mut d = source_settings(ledger, manifest)?;
    if let Some(first) = ledger.distributions()?.into_iter().next() {
        if let Some(name) = first.archive_name {
            d.distribution_name = name;
        }
        d.version = first.draft_version;
    }
    Ok(d)
}

/// 画面から来る設定。 画像と、画像から決まる値は持たない。
#[derive(Debug, Clone, PartialEq)]
pub struct SettingsInput {
    pub distribution_name: String,
    pub profile: String,
    pub author: Option<String>,
    pub voice: Option<String>,
    pub sample: Option<String>,
    pub web: Option<String>,
    pub version: VersionInput,
    /// `None` は今の値のまま。
    pub portrait_opacity: Option<f64>,
    pub tone_range_note: Option<String>,
    pub terms: Option<String>,
    pub credit_example: Option<String>,
    pub contact: Option<String>,
    pub disclaimer: Option<String>,
    pub character_note: Option<String>,
}

/// 先頭の配布物の下書きの番号をどうするか。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VersionInput {
    Keep,
    /// 空は下書きを消す。
    Set(Option<String>),
}

/// `current` に `input` を重ねる。 画像と立ち絵の高さは `current` のまま。
///
/// 外から入る文字列はここで NFC へ揃える（`REQ-N4GQGY`）。 貼り付けで分解形が入ると、
/// 受け手の環境で別の文字列として突き合わされる。
#[must_use]
pub fn merged(current: Distribution, input: &SettingsInput) -> Distribution {
    let nfc = |v: &Option<String>| v.as_deref().map(koeru_core::text::to_nfc);
    Distribution {
        distribution_name: koeru_core::text::to_nfc(&input.distribution_name),
        profile: input.profile.clone(),
        author: nfc(&input.author),
        voice: nfc(&input.voice),
        sample: nfc(&input.sample),
        web: nfc(&input.web),
        version: match &input.version {
            VersionInput::Keep => current.version,
            VersionInput::Set(v) => nfc(v),
        },
        icon: current.icon,
        portrait: current.portrait,
        portrait_opacity: input.portrait_opacity.unwrap_or(current.portrait_opacity),
        portrait_height: current.portrait_height,
        tone_range_note: nfc(&input.tone_range_note),
        terms: nfc(&input.terms),
        credit_example: nfc(&input.credit_example),
        contact: nfc(&input.contact),
        disclaimer: nfc(&input.disclaimer),
        character_note: nfc(&input.character_note),
    }
}

/// 設定を受け付けなかった理由。
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum SettingsRejection {
    /// 中身は、名前の何が使えないかの code。
    #[error("その配布名は使えない")]
    BadName(&'static str),
    #[error("保存してある書き出し方が分からない")]
    UnknownProfile,
    #[error("その配布名は別の配布物が使っている")]
    ArchiveNameTaken,
    #[error("その版は、この配布物でもう書き出している")]
    VersionTaken,
    #[error("配布の設定が想定していない理由で断られた")]
    Unexpected,
}

impl Failure for SettingsRejection {
    fn code(&self) -> &'static str {
        match self {
            Self::BadName(code) => code,
            Self::UnknownProfile => "package.unknown_profile",
            Self::ArchiveNameTaken => "package.archive_name_taken",
            Self::VersionTaken => "package.version_taken",
            Self::Unexpected => "package.unexpected_refusal",
        }
    }

    fn class(&self) -> Class {
        match self {
            Self::BadName(_) => Class::InvalidInput,
            Self::UnknownProfile => Class::Corrupt,
            Self::ArchiveNameTaken => Class::Conflict,
            Self::VersionTaken => Class::Rejected,
            Self::Unexpected => Class::Internal,
        }
    }
}

/// 保存してある書き出し方（`REQ-P17Y7Y`）。
///
/// **知らない名前を既定へ倒さない。** `Profile::parse` が `None` を返すのは「その名前を
/// 知らない」という意味で、両対応のつもりで CP932 を出すのとは違う。 新しい版が書いた値や、
/// 打ち間違えた値が黙って別の符号化になる。
///
/// # Errors
///
/// 知らない名前。
pub fn profile_of(d: &Distribution) -> Result<Profile, SettingsRejection> {
    Profile::parse(&d.profile).ok_or(SettingsRejection::UnknownProfile)
}

/// 保存してよい設定か（`REQ-SCB5W6`、`REQ-P17Y7Y`）。
///
/// 使えない配布名と、知らない書き出し方を保存させない。 保存できてしまうと、書き出しの直前まで
/// 気づかない。 旧いコマンドは書き出し方を文字列で受けるので、ここが最後の関門。
///
/// # Errors
///
/// 配布名が使えない、書き出し方を知らない。
pub fn check_settings(d: &Distribution) -> Result<(), SettingsRejection> {
    if let Some(p) = names::check_segment(&d.distribution_name).first() {
        return Err(SettingsRejection::BadName(p.kind()));
    }
    profile_of(d)?;
    Ok(())
}

/// 配布に出す値を保存する（`PROFILE-M4`）。
///
/// フォルダ名と下書きの版は配布物ごとの値（`DEC-XA52CJ`）。 配布物を意識しない口はこれを音源の
/// 設定として読み書きするので、先頭の配布物へ書く。 断られたら何も書かない。
///
/// # Errors
///
/// 受け付けられない設定、台帳を書けない。
#[tracing::instrument(skip(ledger, d))]
pub fn save_settings(ledger: &mut Ledger, d: &Distribution) -> Result<(), DistributionError> {
    check_settings(d)?;
    if let Some(first) = ledger.distributions()?.into_iter().next() {
        let version = d.version.as_deref().filter(|v| !v.is_empty());
        let change = DistributionRevision {
            archive_name: Some(&d.distribution_name),
            draft_version: version,
            clear_draft_version: version.is_none(),
            ..Default::default()
        };
        if let Err(refusal) = ledger.revise_distribution(first.id, &change)? {
            return Err(match refusal {
                DistributionRefusal::Conflict { .. } => SettingsRejection::ArchiveNameTaken,
                DistributionRefusal::VersionTaken => SettingsRejection::VersionTaken,
                DistributionRefusal::UnknownDistribution
                | DistributionRefusal::UnknownSubbank
                | DistributionRefusal::LastOne => SettingsRejection::Unexpected,
            }
            .into());
        }
    }
    ledger.set_distribution(d)?;
    Ok(())
}

// ## 画像

/// 画像の役割（`REQ-350GRR`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ImageRole {
    Icon,
    Portrait,
}

/// 受け取って確かめた画像。 保存する形になっている。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreparedImage {
    pub bytes: Vec<u8>,
    /// 立ち絵の高さ。 アイコンは 0。
    pub height: i32,
}

/// 使える画像かを確かめ、保存する形にする（`DEC-Y97RRD`）。
///
/// アイコンは 100×100 の BMP にできるかを確かめて、元のまま持つ。 立ち絵は PNG へ揃える——
/// 配布物に入る名前は `portrait.png` に固定してあるので、JPEG のまま持つと中身と拡張子が
/// 食い違う。 高さは絵そのものから決める。
///
/// # Errors
///
/// 画像として読めない、大きすぎる。
pub fn prepare_image(role: ImageRole, bytes: Vec<u8>) -> Result<PreparedImage, IconError> {
    Ok(match role {
        ImageRole::Icon => {
            icon::to_bmp(&bytes)?;
            PreparedImage { bytes, height: 0 }
        }
        ImageRole::Portrait => {
            let p = icon::to_portrait(&bytes)?;
            PreparedImage {
                height: i32::try_from(p.height).unwrap_or(i32::MAX),
                bytes: p.png,
            }
        }
    })
}

/// 画像を入れ替える。 `None` は外す。
///
/// # Errors
///
/// 台帳を読み書きできない、保存してある設定が受け付けられない。
#[tracing::instrument(skip(ledger, manifest, role, image))]
pub fn set_image(
    ledger: &mut Ledger,
    manifest: &Manifest,
    role: ImageRole,
    image: Option<PreparedImage>,
) -> Result<(), DistributionError> {
    let mut d = settings(ledger, manifest)?;
    match role {
        ImageRole::Icon => d.icon = image.map(|i| i.bytes),
        ImageRole::Portrait => {
            d.portrait_height = image.as_ref().map_or(0, |i| i.height);
            d.portrait = image.map(|i| i.bytes);
        }
    }
    save_settings(ledger, &d)
}

// ## 配布物

/// 配布物が入れる枠1つ（SDL の `PackagedSubbank`）。
#[derive(Debug, Clone, PartialEq)]
pub struct PackagedSubbankSummary {
    /// 枠そのもの。 `range` は枠の担当音域で、この配布物で直した範囲ではない。
    pub subbank: SubbankSummary,
    /// この配布物で書く担当音域（`REQ-VN9RZ3`）。
    pub range: ToneRange,
    /// この配布物で直した範囲か。
    pub range_edited: bool,
}

/// 配布物1つ（SDL の `Distribution`）。
#[derive(Debug, Clone, PartialEq)]
pub struct DistributionSummary {
    pub id: DistributionId,
    pub name: String,
    pub archive_name: String,
    /// 枠の並びの順。
    pub subbanks: Vec<PackagedSubbankSummary>,
    /// 声色ごとの、入れた枠のどれも受け持たない高さ（`REQ-VN9RZ3`）。
    pub uncovered: Vec<(Option<VoiceColor>, ToneRange)>,
    pub terms: Option<String>,
    pub draft_version: Option<String>,
    /// この配布物の書き出し。 古い順。
    pub releases: Vec<Release>,
    /// 最後に書き出したあとに採用が変わった行の数（`REQ-F0PM6D`）。 書き出していなければ `None`。
    pub rows_changed_since_release: Option<usize>,
}

/// 配布物の操作を断った理由。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DistributionDenied {
    /// 台帳が断った。
    Refused(DistributionRefusal),
    /// 入力が通らない。 直さずに送り直しても同じになる。
    Invalid(Violation),
}

impl From<DistributionRefusal> for DistributionDenied {
    fn from(r: DistributionRefusal) -> Self {
        Self::Refused(r)
    }
}

/// 配布物の操作の答え。 外側の `Result` は台帳やファイルを扱えなかったこと。
pub type DistributionAnswer<T> = std::result::Result<T, DistributionDenied>;

/// 配布物の操作が台帳やファイルを扱えなかった、または設定を受け付けなかった。
#[derive(Debug, thiserror::Error)]
pub enum DistributionError {
    #[error(transparent)]
    Ledger(#[from] LedgerError),
    #[error(transparent)]
    Project(#[from] ProjectError),
    #[error(transparent)]
    Settings(#[from] SettingsRejection),
}

impl Failure for DistributionError {
    fn code(&self) -> &'static str {
        match self {
            Self::Ledger(e) => e.code(),
            Self::Project(e) => e.code(),
            Self::Settings(e) => e.code(),
        }
    }

    fn class(&self) -> Class {
        match self {
            Self::Ledger(e) => e.class(),
            Self::Project(e) => e.class(),
            Self::Settings(e) => e.class(),
        }
    }

    fn action(&self) -> koeru_failure::Action {
        match self {
            Self::Ledger(e) => e.action(),
            Self::Project(e) => e.action(),
            Self::Settings(e) => e.action(),
        }
    }
}

/// 配布物の枠1つの指定（SDL の `PackagedSubbankInput`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PackagedSubbankChange {
    pub subbank: SubbankId,
    /// `(下端, 上端)` の MIDI。 省くと枠の担当音域。
    pub range: Option<(i32, i32)>,
}

/// 直す欄（SDL の `ReviseDistributionInput`）。 `None` の欄は変えない。
#[derive(Debug, Clone, Default)]
pub struct ReviseDistribution<'a> {
    pub name: Option<&'a str>,
    pub archive_name: Option<&'a str>,
    /// 渡すと入れる枠をこれに置き換える。 空にはできない。
    pub subbanks: Option<&'a [PackagedSubbankChange]>,
    pub terms: Option<&'a str>,
    pub clear_terms: bool,
    pub draft_version: Option<&'a str>,
    pub clear_draft_version: bool,
}

fn invalid(field: &'static str, code: &'static str) -> DistributionDenied {
    DistributionDenied::Invalid(Violation { field, code })
}

/// 版の番号に使える文字列か。 空と、長すぎるものは通さない。
#[must_use]
pub fn is_version(v: &str) -> bool {
    !v.trim().is_empty() && v.len() <= koeru_model::names::MAX_NAME_BYTES
}

/// 配布物を足した順で（SDL の `DistributionFacet.distributions`、`REQ-J4D5M9`）。
///
/// # Errors
///
/// 台帳を読めない。
#[tracing::instrument(skip(ledger, manifest))]
pub fn list(
    ledger: &mut Ledger,
    manifest: &Manifest,
) -> Result<Vec<DistributionSummary>, LedgerError> {
    let fallback = names::default_distribution_name(&manifest.display_name);
    let subbanks = subbanks(ledger, preset_of(manifest))?;
    let records = ledger.distributions()?;
    let releases = ledger.releases()?;
    let mut out = Vec::with_capacity(records.len());
    for r in records {
        let changed = ledger.rows_changed_since_release(r.id)?;
        let mine = releases
            .iter()
            .filter(|rel| rel.distribution == r.id)
            .cloned()
            .collect();
        out.push(summary(&r, &subbanks, &fallback, mine, changed));
    }
    Ok(out)
}

/// 1つの配布物を、一覧と同じ形で。 足した・直した直後に返す。
fn one(
    ledger: &mut Ledger,
    manifest: &Manifest,
    id: DistributionId,
) -> Result<DistributionAnswer<DistributionSummary>, LedgerError> {
    Ok(list(ledger, manifest)?
        .into_iter()
        .find(|d| d.id == id)
        .ok_or_else(|| DistributionRefusal::UnknownDistribution.into()))
}

/// 配布物を写して足す（SDL の `duplicateDistribution`、`REQ-J4D5M9`）。
///
/// # Errors
///
/// 台帳を書けない。
pub fn duplicate(
    ledger: &mut Ledger,
    manifest: &Manifest,
    source: DistributionId,
) -> Result<DistributionAnswer<DistributionSummary>, LedgerError> {
    let added = match ledger.duplicate_distribution(source)? {
        Ok(id) => id,
        Err(r) => return Ok(Err(r.into())),
    };
    one(ledger, manifest, added)
}

/// 配布物の欄を直す（SDL の `reviseDistribution`、`REQ-J4D5M9`、`REQ-VN9RZ3`、`REQ-X1F7AX`）。
///
/// 担当音域を直しても、枠の担当音域は変わらない（`REQ-VN9RZ3`）。
///
/// # Errors
///
/// 台帳を書けない。
pub fn revise(
    ledger: &mut Ledger,
    manifest: &Manifest,
    id: DistributionId,
    input: &ReviseDistribution<'_>,
) -> Result<DistributionAnswer<DistributionSummary>, LedgerError> {
    // 外から入る文字列は境界で NFC へ揃える（`REQ-N4GQGY`）。
    let nfc = koeru_core::text::to_nfc;
    let name = input.name.map(nfc);
    let archive_name = input.archive_name.map(nfc);
    let terms = input.terms.map(nfc);
    let draft_version = input.draft_version.map(nfc);

    if let Some(n) = &name
        && (n.trim().is_empty() || n.len() > koeru_model::names::MAX_NAME_BYTES)
    {
        return Ok(Err(invalid("name", "distribution.bad_name")));
    }
    if let Some(a) = &archive_name
        && let Some(p) = names::check_segment(a).first()
    {
        return Ok(Err(invalid("archiveName", p.kind())));
    }
    if draft_version.as_deref().is_some_and(|v| !is_version(v)) {
        return Ok(Err(invalid("draftVersion", "distribution.bad_version")));
    }
    if input.terms.is_some() && input.clear_terms {
        return Ok(Err(invalid("clearTerms", "distribution.terms_and_clear")));
    }
    if input.draft_version.is_some() && input.clear_draft_version {
        return Ok(Err(invalid(
            "clearDraftVersion",
            "distribution.version_and_clear",
        )));
    }
    let members = match input.subbanks.map(members_of).transpose() {
        Ok(m) => m,
        Err(d) => return Ok(Err(d)),
    };

    let change = DistributionRevision {
        name: name.as_deref(),
        archive_name: archive_name.as_deref(),
        subbanks: members.as_deref(),
        terms: terms.as_deref(),
        clear_terms: input.clear_terms,
        draft_version: draft_version.as_deref(),
        clear_draft_version: input.clear_draft_version,
    };
    if let Err(r) = ledger.revise_distribution(id, &change)? {
        return Ok(Err(r.into()));
    }
    one(ledger, manifest, id)
}

/// 配布物を消す（SDL の `removeDistribution`、`REQ-J4D5M9`）。 書き出しの記録と ZIP は残る
/// （`REQ-DVG4ZR`）。 最後の1つは消せない。
///
/// # Errors
///
/// 台帳を書けない。
pub fn remove(
    ledger: &mut Ledger,
    id: DistributionId,
) -> Result<DistributionAnswer<()>, LedgerError> {
    Ok(ledger
        .remove_distribution(id)?
        .map_err(DistributionDenied::from))
}

/// 入れる枠の指定を、台帳へ渡す形へ。 空・重複・範囲の誤りは通さない。
fn members_of(changes: &[PackagedSubbankChange]) -> DistributionAnswer<Vec<PackagedSubbankRecord>> {
    if changes.is_empty() {
        return Err(invalid("subbanks", "distribution.no_subbanks"));
    }
    let mut seen = BTreeSet::new();
    let mut out = Vec::with_capacity(changes.len());
    for c in changes {
        if !seen.insert(c.subbank) {
            return Err(invalid("subbanks", "distribution.duplicate_subbank"));
        }
        let edited_range = match c.range.map(|(low, high)| ToneRange::edited(low, high)) {
            None => None,
            Some(Ok(r)) => Some(r),
            Some(Err(e)) => {
                return Err(invalid("subbanks.toneRange", range_violation(e).code));
            }
        };
        out.push(PackagedSubbankRecord {
            subbank: c.subbank,
            edited_range,
        });
    }
    Ok(out)
}

fn summary(
    r: &DistributionRecord,
    all: &[SubbankSummary],
    fallback_archive_name: &str,
    releases: Vec<Release>,
    rows_changed_since_release: Option<usize>,
) -> DistributionSummary {
    // 枠の並びの順（`RecordingFacet.subbanks` と同じ）。 台帳が消えた枠を持ち越すことは無いが、
    // 読めない枠で一覧を落とさない。
    let subbanks: Vec<PackagedSubbankSummary> = all
        .iter()
        .filter_map(|s| {
            let member = r.subbanks.iter().find(|m| m.subbank == s.id)?;
            Some(PackagedSubbankSummary {
                subbank: s.clone(),
                range: member.edited_range.unwrap_or(s.range),
                range_edited: member.edited_range.is_some(),
            })
        })
        .collect();
    let gaps = uncovered(
        &subbanks
            .iter()
            .map(|m| (m.subbank.voice_color.as_ref(), m.range))
            .collect::<Vec<_>>(),
    );
    DistributionSummary {
        id: r.id,
        name: r.name.clone(),
        archive_name: r
            .archive_name
            .clone()
            .unwrap_or_else(|| fallback_archive_name.to_owned()),
        subbanks,
        uncovered: gaps,
        terms: r.terms.clone(),
        draft_version: r.draft_version.clone(),
        releases,
        rows_changed_since_release,
    }
}

// ## 読みの版から

/// 固定した版の台帳と manifest で読む。
fn at_revision<T>(
    session: &ProjectReadSession,
    read: impl FnOnce(&mut Ledger, &Manifest) -> Result<T, LedgerError>,
) -> Result<T, HostFailure> {
    let manifest = session
        .dir()?
        .read_manifest()
        .map_err(|e| HostFailure::of(e, Outcome::NotStarted))?;
    session.with_ledger(|ledger| {
        read(ledger, &manifest).map_err(|e| HostFailure::of(e, Outcome::NotStarted))
    })
}

/// [`settings`] を、固定した版で。
///
/// # Errors
///
/// 台帳や manifest を読めない、閉じている。
pub fn settings_of(session: &ProjectReadSession) -> Result<Distribution, HostFailure> {
    at_revision(session, settings)
}

/// [`list`] を、固定した版で。
///
/// # Errors
///
/// 台帳や manifest を読めない、閉じている。
pub fn list_of(session: &ProjectReadSession) -> Result<Vec<DistributionSummary>, HostFailure> {
    at_revision(session, list)
}

/// すべての配布物の書き出し。 古い順。 消した配布物のものも残る（`REQ-DVG4ZR`）。
///
/// # Errors
///
/// 台帳を読めない、閉じている。
pub fn releases_of(session: &ProjectReadSession) -> Result<Vec<Release>, HostFailure> {
    at_revision(session, |ledger, _| ledger.releases())
}

// ## 書き出す先

/// 書き出す配布物と版（`REQ-J4D5M9`, `REQ-X1F7AX`）。
#[derive(Debug, Clone)]
pub struct Target {
    pub distribution: DistributionId,
    /// この配布物で書き出すときの値。 音源で1つの値に、配布物のフォルダ名・規約の上書き・版を
    /// 載せたもの。
    pub settings: Distribution,
}

/// 書き出す配布物を決める。 `id` を省くと先頭の配布物。 配布物が無ければ `None`。
///
/// 版は `version`、無ければ下書きの番号、下書きも無ければ最後に書き出した番号の次
/// （`REQ-X1F7AX`）。 規約は配布物の上書きがあればそれ、無ければ音源の規約。
///
/// # Errors
///
/// 台帳を読めない。
pub fn target_of(
    ledger: &mut Ledger,
    manifest: &Manifest,
    id: Option<DistributionId>,
    version: Option<&str>,
) -> Result<Option<Target>, LedgerError> {
    let records = ledger.distributions()?;
    let Some(record) = records
        .into_iter()
        .find(|r| id.is_none_or(|want| r.id == want))
    else {
        return Ok(None);
    };
    let released = ledger.released_versions(record.id)?;
    let version = match (version, &record.draft_version) {
        (Some(v), _) => v.to_owned(),
        (None, Some(draft)) => draft.clone(),
        (None, None) => {
            let taken: Vec<&str> = released.iter().map(String::as_str).collect();
            next_version(released.last().map(String::as_str), &taken)
        }
    };
    let mut settings = source_settings(ledger, manifest)?;
    if let Some(name) = record.archive_name {
        settings.distribution_name = name;
    }
    if record.terms.is_some() {
        settings.terms = record.terms;
    }
    settings.version = Some(version);
    Ok(Some(Target {
        distribution: record.id,
        settings,
    }))
}
