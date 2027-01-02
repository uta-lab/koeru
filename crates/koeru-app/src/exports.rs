//! 書き出しの計画と確定（SDL の `prepareExport` → `commitExport`）。
//!
//! 1回で書き出す `Studio::export_distribution` と同じ組み立て（[`crate::packaging`]）を、2手に
//! 分けて走らせる。 関門の順と断る理由は同じで、違うのは2つ。
//!
//! - 計画は何も書き換えない。 `export_distribution` は、書き出す前の検証で5値を直してから包む。
//!   直すところが残っていれば、ここでは断る（[`review::require_repaired`]）
//! - 台帳の版が計画のときと同じでなければ、確定しない
//!
//! 読みと計画は、収録の状態（`Studio`）の鍵を取らない。 要るのは台帳と素材のファイルだけで、
//! 確認キューは固定した版から組み直す。 確定は鍵を取って呼ぶ（[`crate::graphql_export`]）。

use std::collections::BTreeMap;
use std::sync::{Mutex, PoisonError};

use koeru_core::db::Ledger;
use koeru_core::presamp::Rules;
use koeru_core::project::{Manifest, ProjectDir};
use koeru_core::release::Release;
use koeru_core::text::NfcOutlook;
use koeru_failure::{Class, Failure as _};
use koeru_model::id::{RowId, TakeId};
use koeru_model::review::ReviewQueue;
use koeru_package::validate::{Finding, Place, Problem, Unencodable};
use koeru_runtime::distribution::export::{
    self as port, ClippedTake, Committed, ExportPlan, ExportReadiness, PackageFile, PrepareRequest,
    Prepared,
};
use koeru_runtime::distribution::{self, Target};
use koeru_runtime::exporting;
use koeru_runtime::host::{self, Applied, Based, HostFailure};
use koeru_runtime::subbank::{Violation, preset_of};
use koeru_runtime::time::now_rfc3339;
use koeru_runtime::voice::rules_of;
use koeru_runtime::{ProjectLease, ProjectReadSession, ProjectRuntime};
use uuid::Uuid;

use crate::error::{AppError, Result};
use crate::graphql_export::refused;
use crate::graphql_host::failure;
use crate::packaging::{self, Gates, PackageState};
use crate::review;
use crate::studio::non_nfc_names;

/// 確定を待つ計画。
#[derive(Debug, Clone)]
struct Kept {
    /// 計画を作った貸与。 開き直すと変わり、前の計画はもう確定できない。
    lease: ProjectLease,
    plan: ExportPlan,
    /// 音源の方式のまま出すなら `None`。
    downgrade: Option<port::Method>,
    /// 計画を作ったときの音源の姿。 表示名は台帳の外にあり、変えても版が進まない。
    manifest: Manifest,
}

/// 作った計画を、識別子で覚えておく場所。
///
/// 台帳の版が進んだ計画も残す。 消すと、「古い」ではなく「無い」と答えることになる。
/// 計画は小さく（素材も画像も持たない）、増えるのは本人が書き出そうとした回数だけ。
#[derive(Debug, Default)]
pub(crate) struct Plans(Mutex<BTreeMap<String, Kept>>);

impl Plans {
    fn keep(&self, kept: Kept) {
        // 途中で panic しても、中身は1件足すか足さないかのどちらかで壊れない。
        let mut plans = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        plans.insert(kept.plan.id.clone(), kept);
    }

    fn find(&self, lease: &ProjectLease, id: &str) -> Option<Kept> {
        let plans = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        plans.get(id).filter(|kept| kept.lease == *lease).cloned()
    }
}

/// 固定した版から、書き出しに要るものを揃えた読み。
struct Source {
    dir: ProjectDir,
    manifest: Manifest,
    queue: std::sync::Arc<koeru_runtime::ReviewFacet>,
    names: NfcOutlook,
}

impl Source {
    fn of(session: &ProjectReadSession) -> Result<Self> {
        let dir = session.dir()?;
        Ok(Self {
            manifest: dir.read_manifest()?,
            names: koeru_core::text::nfc_outlook(&dir.audio_dir())?,
            queue: session.review()?,
            dir,
        })
    }

    fn rules(&self, ledger: &mut Ledger) -> Result<Rules> {
        Ok(rules_of(ledger, preset_of(&self.manifest).set)?)
    }

    /// 組み立てる前の関門。 録っている途中は出さない。 ほかの順は `Studio::export_gate` と同じ。
    fn gate(&self, ledger: &mut Ledger) -> Result<()> {
        ledger.require_idle()?;
        require_settings(ledger, &self.queue.queue)?;
        if !self.names.stuck.is_empty() {
            return Err(non_nfc_names());
        }
        Ok(())
    }

    /// 何も指さずに計画を作ったときの設定。 規約の上書きも載せる。 載せないと、書き出せると
    /// 答えた直後の計画が、上書きした規約の文字で断られる。
    fn default_settings(&self, ledger: &mut Ledger) -> Result<koeru_core::db::Distribution> {
        let target = distribution::target_of(ledger, &self.manifest, None, None)?;
        Ok(target.ok_or_else(packaging::no_distribution)?.settings)
    }

    fn readiness(
        &self,
        ledger: &mut Ledger,
        settings: koeru_core::db::Distribution,
    ) -> Result<ExportReadiness> {
        let otos_ready = match require_settings(ledger, &self.queue.queue) {
            Ok(()) => true,
            Err(e) if e.class() == Class::Rejected => false,
            Err(e) => return Err(e),
        };
        let rules = self.rules(ledger)?;
        let state = packaging::state_with(
            &self.dir,
            ledger,
            &rules,
            &self.manifest,
            Gates { otos_ready },
            settings,
        )?;
        let clipped = ledger.clipped_adopted_takes()?;
        Ok(readiness(state, &self.names, clipped))
    }
}

/// 原音設定の確認が済み、書き出し前の検証で直すところも残っていないか。
fn require_settings(ledger: &mut Ledger, queue: &ReviewQueue) -> Result<()> {
    review::require_reviewed(ledger, queue)?;
    review::require_repaired(ledger)
}

fn finding(f: &Finding, rows: &BTreeMap<String, String>) -> port::Finding {
    port::Finding {
        code: f.problem.kind(),
        file: f.file.clone(),
        alias: f.alias.clone(),
        row: rows.get(&f.file).map(RowId::new),
        detail: finding_detail(&f.problem),
    }
}

/// 数値を伴う指摘だけ、値を文字列で添える。
pub(crate) fn finding_detail(p: &Problem) -> Option<String> {
    match p {
        Problem::WrongSampleRate { found } => Some(format!("{found} Hz")),
        Problem::FrqTooShort { frames, needed } => Some(format!("{frames} / {needed}")),
        Problem::OtoValue { violation } => Some(violation.kind().to_owned()),
        Problem::AliasShape { problem } => Some(problem.kind().to_owned()),
        _ => None,
    }
}

fn unencodable(u: &Unencodable, rows: &BTreeMap<String, String>) -> port::Unencodable {
    let (place, label, row) = match &u.place {
        Place::VoiceName => (port::Place::VoiceName, None, None),
        Place::CharacterField { key } => {
            (port::Place::CharacterField, Some((*key).to_owned()), None)
        }
        Place::ReadmeSection { title } => {
            (port::Place::ReadmeSection, Some((*title).to_owned()), None)
        }
        Place::Alias { file, alias } => (
            port::Place::Alias,
            Some(alias.clone()),
            rows.get(file).map(RowId::new),
        ),
        Place::Presamp => (port::Place::RulesFile, None, None),
    };
    port::Unencodable {
        place,
        label,
        chars: u.chars.clone(),
        suggestion: u.suggestion.clone(),
        row,
    }
}

fn readiness(
    state: PackageState,
    names: &NfcOutlook,
    clipped: Vec<(String, i32, u32)>,
) -> ExportReadiness {
    let rows = &state.rows_by_file;
    ExportReadiness {
        may_export: state.may_export() && names.stuck.is_empty(),
        findings: state.findings.iter().map(|f| finding(f, rows)).collect(),
        unencodable: state
            .unencodable
            .iter()
            .map(|u| unencodable(u, rows))
            .collect(),
        downgrades: state
            .downgrades
            .iter()
            .map(|d| port::Downgrade {
                method: d.method,
                duplicated_bytes: d.bytes,
            })
            .collect(),
        available_profiles: state.available_profiles,
        file_count: state.file_count,
        alias_count: state.alias_count,
        exportable_methods: state.exportable,
        missing_targets: state.missing_targets,
        required_table_known: state.required_table_known,
        settings_reviewed: state.otos_ready,
        non_nfc_names: names.stuck.clone(),
        clipped_takes: clipped
            .into_iter()
            .map(|(row, take, runs)| ClippedTake {
                row: RowId::new(row),
                take: TakeId::new(take),
                runs,
            })
            .collect(),
    }
}

/// いま書き出せるか（`REQ-PE3VX3`）。
pub(crate) fn readiness_of(
    session: &ProjectReadSession,
) -> std::result::Result<ExportReadiness, HostFailure> {
    let source = Source::of(session).map_err(failure)?;
    session.with_ledger(|ledger| {
        source
            .default_settings(ledger)
            .and_then(|s| source.readiness(ledger, s))
            .map_err(failure)
    })
}

/// 配布物に入るファイル（`REQ-JM685Q`）。
///
/// 選んだ文字コードで書けない値があると、組み立てられない。 そのときは空で返す
/// （`ExportReadiness.fileCount` の 0 と同じ）。 失敗にすると、同じ読みで引いた `readiness` まで
/// 失われ、どの文字が書けないのかを画面が言えない。
pub(crate) fn contents_of(
    session: &ProjectReadSession,
) -> std::result::Result<Vec<PackageFile>, HostFailure> {
    let source = Source::of(session).map_err(failure)?;
    let files = session.with_ledger(|ledger| {
        let settings = source.default_settings(ledger).map_err(failure)?;
        let rules = source.rules(ledger).map_err(failure)?;
        let listed =
            packaging::preview_with(&source.dir, ledger, &rules, &source.manifest, &settings);
        match listed {
            Err(e) if refused(e.class()) => Ok(Vec::new()),
            listed => listed.map_err(failure),
        }
    })?;
    Ok(files
        .into_iter()
        .map(|(name, bytes)| PackageFile { name, bytes })
        .collect())
}

impl Plans {
    /// 計画を作って覚える。
    pub(crate) fn prepare(
        &self,
        session: &ProjectReadSession,
        request: &PrepareRequest,
    ) -> std::result::Result<Prepared, HostFailure> {
        let source = Source::of(session).map_err(failure)?;
        let made = session
            .with_ledger(|ledger| plan(session, &source, ledger, request).map_err(failure))?;
        Ok(match made {
            Made::Planned(kept) => {
                let plan = kept.plan.clone();
                self.keep(kept);
                Prepared::Planned(plan)
            }
            Made::Answered(answer) => answer,
        })
    }

    /// 計画どおりに書き出し、履歴に1件足す。
    pub(crate) fn commit(
        &self,
        runtime: &ProjectRuntime,
        lease: &ProjectLease,
        plan: &str,
    ) -> std::result::Result<Applied<Committed>, HostFailure> {
        let mut ledger = runtime.writer(lease)?;
        let Some(kept) = self.find(lease, plan) else {
            let revision = ledger.revision().map_err(|e| failure(e.into()))?;
            return Ok(Applied {
                value: Committed::UnknownPlan,
                revision: revision.to_string(),
                committed: false,
            });
        };
        let based_on = kept.plan.based_on;
        // 包んで読み戻すあいだ、書き手の鍵を握る。 手放すと、計画に無い素材が混ざる。
        let applied = host::write_based(&mut ledger, Some(&based_on.to_string()), |ledger| {
            publish(runtime.dir(), ledger, &kept)
                .map(Ok::<_, std::convert::Infallible>)
                .map_err(failure)
        })?;
        Ok(applied.map(|based| match based {
            Based::Ran(Ok(release)) => Committed::Published(release),
            Based::Ran(Err(never)) => match never {},
            Based::Stale { actual, .. } => Committed::Stale {
                expected: based_on,
                actual,
            },
        }))
    }
}

enum Made {
    Planned(Kept),
    Answered(Prepared),
}

fn invalid(field: &'static str, code: &'static str) -> Made {
    Made::Answered(Prepared::Invalid(Violation { field, code }))
}

fn plan(
    session: &ProjectReadSession,
    source: &Source,
    ledger: &mut Ledger,
    request: &PrepareRequest,
) -> Result<Made> {
    let version = request.version.as_deref().map(koeru_core::text::to_nfc);
    if version
        .as_deref()
        .is_some_and(|v| !distribution::is_version(v))
    {
        return Ok(invalid("version", "distribution.bad_version"));
    }
    let target = distribution::target_of(
        ledger,
        &source.manifest,
        request.distribution,
        version.as_deref(),
    )?;
    let mut target = match (target, request.distribution) {
        (Some(target), _) => target,
        (None, Some(_)) => return Ok(invalid("distribution", "distribution.unknown")),
        (None, None) => return Err(packaging::no_distribution()),
    };
    if let Some(profile) = request.profile {
        profile.as_str().clone_into(&mut target.settings.profile);
    }
    let downgrade = request.method.filter(|m| *m != source.manifest.method);
    match assemble(source, ledger, &target, downgrade) {
        Ok(size) => Ok(Made::Planned(Kept {
            lease: *session.lease(),
            plan: ExportPlan {
                id: Uuid::new_v4().to_string(),
                based_on: session.revision(),
                distribution: target.distribution,
                version: target.settings.version.clone().unwrap_or_default(),
                method: size.method,
                profile: distribution::profile_of(&target.settings)?,
                file_count: size.files,
                alias_count: size.aliases,
                total_bytes: size.bytes,
                normalized_names: source.names.fixable,
            },
            downgrade,
            manifest: source.manifest.clone(),
        })),
        Err(Refused { reason, .. }) if reason.class() == Class::Unsupported => {
            Ok(Made::Answered(Prepared::Unavailable(failure(reason))))
        }
        Err(Refused { reason, report }) if reason.class() == Class::Rejected => {
            let mut readiness = source.readiness(ledger, target.settings)?;
            readiness.may_export = false;
            // 下位方式で組んだ中身への指摘は、音源の方式で見た状態には出てこない。
            if let Some(report) = report.filter(|_| downgrade.is_some()) {
                let rows = BTreeMap::new();
                readiness.findings = report.findings.iter().map(|f| finding(f, &rows)).collect();
                readiness.unencodable = report
                    .unencodable
                    .iter()
                    .map(|u| unencodable(u, &rows))
                    .collect();
            }
            Ok(Made::Answered(Prepared::Blocked {
                reason: failure(reason),
                readiness: Box::new(readiness),
            }))
        }
        Err(Refused { reason, .. }) => Err(reason),
    }
}

/// 組み立ててみて分かった大きさ。
struct Size {
    method: port::Method,
    files: usize,
    aliases: usize,
    bytes: u64,
}

struct Refused {
    reason: AppError,
    report: Option<koeru_package::validate::Report>,
}

impl From<AppError> for Refused {
    fn from(reason: AppError) -> Self {
        Self {
            reason,
            report: None,
        }
    }
}

fn assemble(
    source: &Source,
    ledger: &mut Ledger,
    target: &Target,
    downgrade: Option<port::Method>,
) -> std::result::Result<Size, Refused> {
    source.gate(ledger)?;
    let rules = source.rules(ledger)?;
    let package = packaging::assemble(
        &source.dir,
        ledger,
        &rules,
        &source.manifest,
        target,
        downgrade,
    )?;
    match package.files() {
        Ok(files) => Ok(Size {
            method: package.method(),
            files: files.len(),
            aliases: package.alias_count(),
            bytes: files.iter().map(exporting::packaged_len).sum(),
        }),
        Err(reason) => Err(Refused {
            reason,
            report: Some(package.report),
        }),
    }
}

/// 計画のあとで、素材のファイルだけが変わっていた。
///
/// 台帳の版は計画のときと同じなので、計画で通った関門に今は通らない理由は、台帳の外にしか無い。
fn materials_changed(e: AppError) -> AppError {
    if e.class() != Class::Rejected {
        return e;
    }
    AppError::new(
        "package.materials_changed",
        Class::Corrupt,
        "計画を作ったあとで、素材のファイルが変わっている",
    )
}

fn publish(dir: &ProjectDir, ledger: &mut Ledger, kept: &Kept) -> Result<Release> {
    let audio = dir.audio_dir();
    // 計画が数えた名前を、ここで直す（`REQ-BF3CAC`）。
    koeru_core::text::normalize_names_to_nfc(&audio)?;
    if !koeru_core::text::find_non_nfc_names(&audio)?.is_empty() {
        return Err(materials_changed(non_nfc_names()));
    }
    let plan = &kept.plan;
    let mut target = distribution::target_of(
        ledger,
        &kept.manifest,
        Some(plan.distribution),
        Some(&plan.version),
    )?
    .ok_or_else(packaging::no_distribution)?;
    plan.profile
        .as_str()
        .clone_into(&mut target.settings.profile);
    let rules = rules_of(ledger, preset_of(&kept.manifest).set)?;
    let at = now_rfc3339();
    let exported = match kept.downgrade {
        None => packaging::export(dir, ledger, &rules, &kept.manifest, &at, &target),
        Some(method) => {
            packaging::export_downgrade(dir, ledger, &rules, &kept.manifest, method, &at, &target)
        }
    };
    Ok(exported.map_err(materials_changed)?.release)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::path::PathBuf;
    use std::sync::Arc;

    use koeru_audio::wav::PartialTake;
    use koeru_core::db::{CaptureId, FinalizedTake, NewIntent, SessionSnapshot, koeru_oto::Oto};
    use koeru_core::oto::Boundary;
    use koeru_core::project::Library;
    use koeru_core::reclist::Slot;
    use koeru_runtime::distribution::ReviseDistribution;

    use super::*;

    const RATE: u32 = 44_100;

    /// 台帳を直に組んだ音源1つ。 `Studio` を開かないので、どの OS でも走る。
    struct Bank {
        root: PathBuf,
        runtime: Arc<ProjectRuntime>,
        plans: Plans,
    }

    impl Drop for Bank {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    impl Bank {
        /// 先頭 `rows` 行だけ録った、単独音の音源。
        fn with(rows: usize) -> Self {
            Self::of("single", port::Method::Single, rows)
        }

        fn of(preset: &str, method: port::Method, rows: usize) -> Self {
            let root = std::env::temp_dir().join(format!("koeru-exports-{}", Uuid::new_v4()));
            let preset = koeru_core::preset::by_id(preset).expect("同梱にある");
            let rules = Rules::builtin(preset.set);
            let list = preset.reclist(&rules).expect("組める");
            let dir = Library::open(&root)
                .and_then(|l| {
                    l.create(&Manifest {
                        display_name: "試験".to_owned(),
                        method,
                        item_count: 0,
                        derived_from: None,
                        preset_id: Some(preset.id.to_owned()),
                        inventory_version: Some(preset.inventory_version),
                    })
                })
                .expect("作れる");
            let mut ledger = Ledger::open(dir.db_path()).expect("作れる");
            let snapshot = koeru_core::presamp::write(&rules, koeru_package::profile::NEWLINE);
            ledger.put_presamp_snapshot(&snapshot).expect("書ける");
            dir.write_presamp(&snapshot).expect("書ける");
            ledger
                .install_reclist_for_tones(&list, &rules, preset.method, Some(preset.id), &[60])
                .expect("書ける");
            std::fs::create_dir_all(dir.audio_dir()).expect("作れる");
            let session = start_session(&mut ledger);
            let all = ledger.rows_with_takes().expect("引ける");
            for row in all.iter().take(rows) {
                let units = ledger
                    .row_units_of(&row.row_id, preset.set)
                    .expect("引ける");
                let entries = koeru_core::reclist::row_entries(&rules, preset.method, &units);
                record(&mut ledger, &dir, session, &row.row_id, &entries);
            }
            drop(ledger);
            Self {
                root,
                runtime: ProjectRuntime::open(dir).expect("開ける"),
                plans: Plans::default(),
            }
        }

        fn full() -> Self {
            Self::with(usize::MAX)
        }

        fn read(&self) -> ProjectReadSession {
            self.runtime.read(self.runtime.lease()).expect("読める")
        }

        fn write<T>(&self, run: impl FnOnce(&mut Ledger) -> T) -> T {
            run(&mut self.runtime.writer(self.runtime.lease()).expect("書ける"))
        }

        fn prepare(&self, request: &PrepareRequest) -> Prepared {
            self.plans
                .prepare(&self.read(), request)
                .expect("計画の答えが返る")
        }

        fn planned(&self, request: &PrepareRequest) -> ExportPlan {
            match self.prepare(request) {
                Prepared::Planned(plan) => plan,
                other => panic!("計画できる: {other:?}"),
            }
        }

        fn commit(&self, plan: &str) -> Applied<Committed> {
            self.plans
                .commit(&self.runtime, self.runtime.lease(), plan)
                .expect("確定の答えが返る")
        }

        /// 台帳の版と、project のディレクトリにあるファイルの名前と長さ。
        fn state(&self) -> (String, BTreeSet<(PathBuf, u64)>) {
            let mut files = BTreeSet::new();
            let mut dirs = vec![self.runtime.dir().root().to_path_buf()];
            while let Some(dir) = dirs.pop() {
                for entry in std::fs::read_dir(dir).expect("読める") {
                    let entry = entry.expect("読める");
                    let meta = entry.metadata().expect("読める");
                    if meta.is_dir() {
                        dirs.push(entry.path());
                    } else if !entry
                        .file_name()
                        .to_string_lossy()
                        .starts_with("project.db")
                    {
                        files.insert((entry.path(), meta.len()));
                    }
                }
            }
            (self.read().revision().to_string(), files)
        }

        fn wav(&self) -> PathBuf {
            std::fs::read_dir(self.runtime.dir().audio_dir())
                .expect("読める")
                .map(|e| e.expect("読める").path())
                .min()
                .expect("録った素材がある")
        }
    }

    fn start_session(ledger: &mut Ledger) -> i32 {
        ledger
            .start_session(&SessionSnapshot {
                started_at: now_rfc3339(),
                device_id: "test".to_owned(),
                sample_rate_hz: 44_100,
                channels: 1,
                effects_state: "clean".to_owned(),
                route: "test".to_owned(),
                source_channel: 0,
                master_rate_hz: 44_100,
                resampler: "test".to_owned(),
                upstream_conversion: "unknown".to_owned(),
            })
            .expect("始められる")
    }

    /// 1行を録り、原音設定を自動で確定したことにする。
    fn record(
        ledger: &mut Ledger,
        dir: &ProjectDir,
        session: i32,
        row: &str,
        entries: &[(String, Slot)],
    ) {
        let rel = format!("audio/{row}_1.wav");
        let samples = vec![0.2_f32; RATE as usize * 3 / 2];
        let mut part = PartialTake::create(dir.root().join(&rel), RATE).expect("書ける");
        part.write(&samples).expect("書ける");
        part.finalize().expect("書ける");
        let take = ledger
            .commit_take(&FinalizedTake {
                row_id: row.to_owned(),
                session_id: session,
                rel_path: rel,
                frames: i64::try_from(samples.len()).expect("収まる"),
                recorded_at: now_rfc3339(),
            })
            .expect("確定できる");
        ledger.adopt_take(row, take).expect("採用できる");
        // 下位方式の5値は、境界から作り直す。
        let boundaries: Vec<(String, Boundary)> = entries
            .iter()
            .filter_map(|(alias, slot)| {
                let Slot::Cv { mora } = slot else { return None };
                let at = f64::from(u32::try_from(*mora).expect("収まる")) * 160.0;
                Some((
                    alias.clone(),
                    Boundary {
                        voice_start_ms: 10.0 + at,
                        vowel_start_ms: 25.0 + at,
                        vowel_end_ms: 145.0 + at,
                    },
                ))
            })
            .collect();
        ledger.put_boundaries(take, &boundaries).expect("書ける");
        for alias in ledger.owned_aliases_of_row(row).expect("引ける") {
            ledger
                .put_oto(
                    take,
                    &alias,
                    &Oto {
                        offset_ms: 50.0,
                        consonant_ms: 60.0,
                        cutoff_ms: -300.0,
                        preutterance_ms: 40.0,
                        overlap_ms: 20.0,
                    },
                    1.0,
                    None,
                    false,
                )
                .expect("書ける");
            ledger
                .set_oto_state(
                    take,
                    &alias,
                    koeru_align::review::EntryState::AutoConfirmed.as_str(),
                )
                .expect("書ける");
        }
        let analysis =
            koeru_core::analysis::TakeAnalysis::compute(&samples, RATE, &[220.0_f64; 200], 0.005);
        ledger.put_analysis(take, &analysis).expect("書ける");
    }

    #[test]
    fn 読みと計画は何も書き換えない() {
        let bank = Bank::full();
        let before = bank.state();
        let session = bank.read();
        let readiness = readiness_of(&session).expect("読める");
        assert!(readiness.may_export, "{readiness:?}");
        let contents = contents_of(&session).expect("読める");
        let plan = bank.planned(&PrepareRequest::default());
        assert_eq!(bank.state(), before);

        assert_eq!(plan.based_on.to_string(), before.0);
        assert_eq!(plan.alias_count, readiness.alias_count);
        assert_eq!(plan.file_count, contents.len());
        assert_eq!(
            plan.total_bytes,
            contents.iter().map(|f| f.bytes).sum::<u64>()
        );
    }

    #[test]
    fn 計画どおりに書き出し_記録が1件増える() {
        let bank = Bank::full();
        let plan = bank.planned(&PrepareRequest {
            version: Some("2.0".to_owned()),
            ..PrepareRequest::default()
        });
        let done = bank.commit(&plan.id);
        assert!(done.committed);
        let Committed::Published(release) = done.value else {
            panic!("書き出せる: {:?}", done.value)
        };
        assert_eq!(release.version, "2.0");
        assert_eq!(release.distribution, plan.distribution);
        assert_eq!(usize::try_from(release.alias_count), Ok(plan.alias_count));
        assert!(
            bank.runtime
                .dir()
                .exports_dir()
                .join(&release.archive_name)
                .is_file()
        );
        assert_eq!(
            distribution::releases_of(&bank.read()).expect("読める"),
            [release]
        );
        assert_eq!(done.revision, bank.read().revision().to_string());
    }

    #[test]
    fn 下位方式の計画は_その方式の音源として書き出す() {
        let bank = Bank::of("sequential", port::Method::Sequential, usize::MAX);
        let own = bank.planned(&PrepareRequest::default());
        assert_eq!(own.method, port::Method::Sequential);
        let down = bank.planned(&PrepareRequest {
            method: Some(port::Method::Single),
            ..PrepareRequest::default()
        });
        assert_eq!(down.method, port::Method::Single);
        assert!(down.alias_count < own.alias_count);
        let Committed::Published(release) = bank.commit(&down.id).value else {
            panic!("書き出せる")
        };
        assert_eq!(release.method, port::Method::Single);
        assert_eq!(usize::try_from(release.alias_count), Ok(down.alias_count));
    }

    /// 録り終えると採用が変わりうるので、途中の音源から計画を作らない。
    #[test]
    fn 録っている途中は_計画を断る() {
        let bank = Bank::full();
        let earlier = bank.planned(&PrepareRequest::default());
        let capture = CaptureId::generate();
        bank.write(|ledger| {
            let session_id = start_session(ledger);
            let row = ledger.rows_with_takes().expect("引ける").swap_remove(0);
            ledger.declare_capture(&NewIntent {
                capture: &capture,
                row_id: &row.row_id,
                session_id,
                rel_path: "audio/now_2.wav",
                declared_at: &now_rfc3339(),
            })
        })
        .expect("予定を書ける");

        let Prepared::Blocked { reason, readiness } = bank.prepare(&PrepareRequest::default())
        else {
            panic!("断る")
        };
        assert_eq!(reason.code, "ledger.recording");
        assert!(!readiness.may_export);
        assert!(matches!(
            bank.commit(&earlier.id).value,
            Committed::Stale { .. }
        ));

        bank.write(|ledger| ledger.discard_capture(&capture, &now_rfc3339()))
            .expect("捨てられる");
        bank.planned(&PrepareRequest::default());
    }

    /// 1つの計画で2回書き出すと、本人が見ていない版の上に2件目が載る。
    #[test]
    fn 台帳が進んだ計画は_古いと答える() {
        let bank = Bank::full();
        let plan = bank.planned(&PrepareRequest::default());
        let first = bank.commit(&plan.id);
        let again = bank.commit(&plan.id);
        assert!(!again.committed);
        assert_eq!(again.revision, first.revision);
        let Committed::Stale { expected, actual } = again.value else {
            panic!("古いと答える: {:?}", again.value)
        };
        assert_eq!(expected, plan.based_on);
        assert_eq!(actual.to_string(), first.revision);
        assert_eq!(
            distribution::releases_of(&bank.read())
                .expect("読める")
                .len(),
            1
        );
    }

    #[test]
    fn 開き直す前の計画は_無いと答える() {
        let mut bank = Bank::full();
        let plan = bank.planned(&PrepareRequest::default());
        let dir = bank.runtime.dir().clone();
        bank.runtime
            .close(bank.runtime.lease())
            .expect("閉じられる");
        bank.runtime = ProjectRuntime::open(dir).expect("開ける");
        for id in [plan.id.as_str(), "知らない"] {
            let answer = bank.commit(id);
            assert_eq!(answer.value, Committed::UnknownPlan);
            assert!(!answer.committed);
        }
    }

    #[test]
    fn 録りきっていなければ_足りない対象を全部挙げて断る() {
        let bank = Bank::with(1);
        let Prepared::Blocked { reason, readiness } = bank.prepare(&PrepareRequest::default())
        else {
            panic!("断る")
        };
        assert_eq!(reason.class, Class::Rejected);
        assert!(!readiness.may_export);

        let preset = koeru_core::preset::by_id("single").expect("同梱にある");
        let rules = Rules::builtin(preset.set);
        let rows = preset.reclist(&rules).expect("組める");
        let mut all = BTreeSet::new();
        for row in &rows {
            for (alias, slot) in koeru_core::reclist::row_entries(&rules, preset.method, &row.units)
            {
                assert!(matches!(slot, Slot::Cv { .. }), "単独音は CV だけ");
                all.insert(alias);
            }
        }
        let missing: BTreeSet<String> = readiness
            .missing_targets
            .iter()
            .map(|t| t.alias.clone())
            .collect();
        assert_eq!(missing.len(), readiness.missing_targets.len());
        let recorded: BTreeSet<String> = bank.write(|l| {
            let row = l.rows_with_takes().expect("引ける").remove(0).row_id;
            l.owned_aliases_of_row(&row)
                .expect("引ける")
                .into_iter()
                .collect()
        });
        assert!(missing.is_disjoint(&recorded));
        assert_eq!(&missing | &recorded, all);
        assert!(readiness.missing_targets.iter().all(|t| t.key.tone == 60));
    }

    /// `Studio::export_distribution` はここで5値を直してから包む。 計画は直さずに断る。
    #[test]
    fn 検証で直るところが残っていれば_直さずに断る() {
        let bank = Bank::full();
        bank.write(|l| {
            let first = l.adopted_otos().expect("引ける").remove(0);
            // 先行発声が子音部より長い。 検証が直せる誤り。
            l.put_oto(
                first.take_id,
                &first.alias,
                &Oto {
                    offset_ms: 50.0,
                    consonant_ms: 60.0,
                    cutoff_ms: -300.0,
                    preutterance_ms: 80.0,
                    overlap_ms: 20.0,
                },
                1.0,
                None,
                false,
            )
            .expect("書ける");
        });
        let before = bank.state();
        let Prepared::Blocked { reason, readiness } = bank.prepare(&PrepareRequest::default())
        else {
            panic!("断る")
        };
        assert_eq!(reason.code, "review.unvalidated");
        assert!(!readiness.settings_reviewed);
        assert_eq!(bank.state(), before);
    }

    #[test]
    fn 分解形の名前は_数えるだけで_確定のときに直す() {
        let bank = Bank::full();
        let audio = bank.runtime.dir().audio_dir();
        let decomposed = audio.join("か\u{3099}.txt");
        std::fs::write(&decomposed, "覚え書き").expect("書ける");
        let plan = bank.planned(&PrepareRequest::default());
        assert_eq!(plan.normalized_names, 1);
        assert!(
            !koeru_core::text::find_non_nfc_names(&audio)
                .expect("読める")
                .is_empty()
        );
        assert!(matches!(
            bank.commit(&plan.id).value,
            Committed::Published(_)
        ));
        assert!(
            koeru_core::text::find_non_nfc_names(&audio)
                .expect("読める")
                .is_empty()
        );
    }

    /// 素材のファイルは台帳の外にあり、消えても版は進まない。
    #[test]
    fn 計画のあとで素材が消えていたら_記録を足さない() {
        let bank = Bank::full();
        let plan = bank.planned(&PrepareRequest::default());
        std::fs::remove_file(bank.wav()).expect("消せる");
        let before = bank.state();
        let e = bank
            .plans
            .commit(&bank.runtime, bank.runtime.lease(), &plan.id)
            .expect_err("書き出せない");
        assert_eq!(e.class, Class::Corrupt, "{e}");
        assert_eq!(bank.state(), before);
    }

    #[test]
    fn 省いた欄は配布物と保存した値で埋め_指した欄はその計画だけに効く() {
        let bank = Bank::full();
        let manifest = bank.runtime.dir().read_manifest().expect("読める");
        let first = distribution::list_of(&bank.read()).expect("読める")[0].id;
        bank.write(|l| {
            distribution::revise(
                l,
                &manifest,
                first,
                &ReviseDistribution {
                    draft_version: Some("3.1"),
                    ..ReviseDistribution::default()
                },
            )
            .expect("書ける")
            .expect("直せる")
        });
        let plan = bank.planned(&PrepareRequest::default());
        assert_eq!(
            (plan.distribution, plan.version.as_str(), plan.profile),
            (first, "3.1", port::Profile::Both)
        );
        let plan = bank.planned(&PrepareRequest {
            version: Some("4.0".to_owned()),
            profile: Some(port::Profile::OpenUtau),
            ..PrepareRequest::default()
        });
        assert_eq!(
            (plan.version.as_str(), plan.profile),
            ("4.0", port::Profile::OpenUtau)
        );
        let kept = distribution::settings_of(&bank.read()).expect("読める");
        assert_eq!(kept.version.as_deref(), Some("3.1"));
        assert_eq!(kept.profile, "both");
    }

    /// 計画が指した配布物・書き出し方・表示名で包む。 どれも、確定のときに読み直すと変わりうる。
    #[test]
    fn 確定は_計画が指したものを包む() {
        let export = |profile, rename: bool| {
            let bank = Bank::full();
            let dir = bank.runtime.dir().clone();
            let mut manifest = dir.read_manifest().expect("読める");
            let first = distribution::list_of(&bank.read()).expect("読める")[0].id;
            let copy = bank.write(|l| {
                distribution::duplicate(l, &manifest, first)
                    .expect("書ける")
                    .expect("写せる")
            });
            let plan = bank.planned(&PrepareRequest {
                distribution: Some(copy.id),
                profile: Some(profile),
                ..PrepareRequest::default()
            });
            if rename {
                "計画のあとで付けた、ずっと長い名前".clone_into(&mut manifest.display_name);
                dir.write_manifest(&manifest).expect("書ける");
            }
            let Committed::Published(release) = bank.commit(&plan.id).value else {
                panic!("書き出せる")
            };
            assert_eq!(release.distribution, copy.id);
            let zip = dir.exports_dir().join(&release.archive_name);
            let bytes = std::fs::metadata(zip).expect("読める").len();
            (bytes, release.oto_hash)
        };
        let utf8 = export(port::Profile::OpenUtau, false);
        assert_eq!(
            export(port::Profile::OpenUtau, true),
            utf8,
            "計画のときの名前"
        );
        let cp932 = export(port::Profile::Both, false);
        assert_ne!(cp932.1, utf8.1, "計画で選んだ文字コード");
    }

    #[test]
    fn 規約の上書きに書けない文字があれば_読みも計画も同じく断る() {
        let bank = Bank::full();
        let manifest = bank.runtime.dir().read_manifest().expect("読める");
        let first = distribution::list_of(&bank.read()).expect("読める")[0].id;
        bank.write(|l| {
            distribution::revise(
                l,
                &manifest,
                first,
                &ReviseDistribution {
                    terms: Some("♡"),
                    ..ReviseDistribution::default()
                },
            )
            .expect("書ける")
            .expect("直せる")
        });
        let readiness = readiness_of(&bank.read()).expect("読める");
        assert!(!readiness.may_export);
        assert_eq!(readiness.unencodable.len(), 1);
        assert_eq!(contents_of(&bank.read()).expect("読める"), []);
        assert!(matches!(
            bank.prepare(&PrepareRequest::default()),
            Prepared::Blocked { .. }
        ));
    }

    #[test]
    fn 無い配布物と使えない番号は_直す欄を言う() {
        let bank = Bank::with(0);
        for (request, want) in [
            (
                PrepareRequest {
                    distribution: Some(koeru_model::id::DistributionId::new(999)),
                    ..PrepareRequest::default()
                },
                ("distribution", "distribution.unknown"),
            ),
            (
                PrepareRequest {
                    version: Some(" ".to_owned()),
                    ..PrepareRequest::default()
                },
                ("version", "distribution.bad_version"),
            ),
        ] {
            let Prepared::Invalid(v) = bank.prepare(&request) else {
                panic!("断る: {request:?}")
            };
            assert_eq!((v.field, v.code), want);
        }
    }
}
