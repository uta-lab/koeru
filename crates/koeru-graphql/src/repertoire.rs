//! 曲（`repertoire.graphql`）。

use std::sync::Arc;

use async_graphql::{Context, Enum, InputObject, Object, Result, SimpleObject, Union};
use koeru_failure::{Class, Failure, Outcome};
use koeru_model::song as model;
use koeru_runtime::host::{Applied, HostFailure};
use koeru_runtime::repertoire::{self as port, SongBoard, SongRefusal, note_id};
use koeru_runtime::{ProjectReadSession, RepertoireSong, importing};

use crate::Services;
use crate::intent::{Settled, expired, reused, settle, storage, unhandled, unread};
use crate::problem::{
    ActionRejected, Details, DeviceUnavailable, EngineFailed, InputViolation, InvalidRequest,
    MutationReceipt, OperationIdReused, ProjectLeaseExpired, ReferenceNotFound, StorageProblem,
    Unexpected,
};
use crate::recording::RecordingRow;
use crate::scalars::{NoteId, OperationId, PlaybackId, ProjectLease, SongId};
use crate::shared::{FileInput, Tone, WindowInput, int};

const READ: &str = "repertoire.read";

fn unreadable(e: &(impl Failure + ?Sized)) -> Unexpected {
    Unexpected::of(e, Outcome::NotCommitted, READ)
}

// ## 読み

/// 曲の面。 曲は最初に引かれたときに1回だけ、まとめて読む
/// （[`ProjectReadSession::repertoire`]、[`ProjectReadSession::song_board`]）。 曲ごとに
/// 台帳へ行かない。
#[derive(Debug)]
pub(crate) struct RepertoireFacet(pub(crate) Arc<ProjectReadSession>);

#[Object]
impl RepertoireFacet {
    async fn bank(&self) -> Result<Vec<Song>> {
        let facet = self.0.repertoire().map_err(|e| unreadable(&e))?;
        let songs = facet.songs();
        let board = self.0.song_board().map_err(|e| unreadable(&e))?;
        Ok(board
            .statuses()
            .iter()
            .filter_map(|status| songs.iter().position(|s| s.id == status.id && s.in_bank))
            .map(|at| Song::at(&self.0, at))
            .collect())
    }

    async fn songs(&self) -> Result<Vec<Song>> {
        let facet = self.0.repertoire().map_err(|e| unreadable(&e))?;
        Ok((0..facet.songs().len())
            .map(|at| Song::at(&self.0, at))
            .collect())
    }

    async fn song(&self, id: SongId) -> Result<Option<Song>> {
        Song::find(&self.0, &id.0)
    }

    async fn preview_latency(&self, ctx: &Context<'_>) -> Result<Vec<PreviewLatency>> {
        Ok(ctx
            .data::<Services>()?
            .songs
            .preview_latency()
            .into_iter()
            .map(PreviewLatency::from)
            .collect())
    }
}

/// 曲1件。 `at` は [`koeru_runtime::RepertoireFacet::songs`] の中の位置。
#[derive(Debug)]
struct Song {
    session: Arc<ProjectReadSession>,
    at: usize,
}

impl Song {
    fn at(session: &Arc<ProjectReadSession>, at: usize) -> Self {
        Self {
            session: Arc::clone(session),
            at,
        }
    }

    fn find(session: &Arc<ProjectReadSession>, id: &str) -> Result<Option<Self>> {
        let facet = session.repertoire().map_err(|e| unreadable(&e))?;
        let at = facet.songs().iter().position(|s| s.id == id);
        Ok(at.map(|at| Self::at(session, at)))
    }

    fn read<T>(&self, get: impl FnOnce(&RepertoireSong) -> T) -> Result<T> {
        let facet = self.session.repertoire().map_err(|e| unreadable(&e))?;
        Ok(get(&facet.songs()[self.at]))
    }

    fn board(&self) -> Result<Arc<SongBoard>> {
        Ok(self.session.song_board().map_err(|e| unreadable(&e))?)
    }

    fn status<T>(&self, get: impl FnOnce(&model::SongStatus) -> T) -> Result<T> {
        let board = self.board()?;
        let facet = self.session.repertoire().map_err(|e| unreadable(&e))?;
        let status = board.status(&facet.songs()[self.at].id);
        status.map(get).ok_or_else(|| {
            Unexpected::of(
                &crate::problem::Stated {
                    code: "repertoire.status_missing",
                    class: Class::Internal,
                    message: "曲の状態を組み立てられていない",
                },
                Outcome::NotCommitted,
                READ,
            )
            .into()
        })
    }
}

#[Object]
impl Song {
    async fn id(&self) -> Result<SongId> {
        self.read(|s| SongId(s.id.clone()))
    }

    async fn title(&self) -> Result<String> {
        self.read(|s| s.song.title.clone())
    }

    async fn in_bank(&self) -> Result<bool> {
        self.read(|s| s.in_bank)
    }

    async fn license(&self) -> Result<String> {
        self.read(|s| s.song.provenance.license.clone())
    }

    async fn note_count(&self) -> Result<i32> {
        self.read(|s| int(s.song.notes.len()))
    }

    async fn mora_count(&self) -> Result<i32> {
        self.status(|s| int(s.total_moras))
    }

    async fn singability(&self) -> Result<Singability> {
        self.status(|s| s.singability.into())
    }

    async fn singable(&self) -> Result<bool> {
        self.status(|s| s.singability.is_singable())
    }

    async fn coverage(&self) -> Result<SongCoverage> {
        self.status(|s| SongCoverage {
            covered: int(s.covered),
            required: int(s.required),
            missing_units: int(s.missing_units),
            missing_rows: int(s.missing_rows),
            estimated_seconds: s.seconds,
        })
    }

    async fn key(&self) -> Result<SongKey> {
        self.status(|s| SongKey {
            transpose: s.range_fit.transpose,
            recommended_transpose: s.recommended_transpose,
            near_recorded_tones: s.range_fit.is_previewable(),
            rescuing_tone: s.rescuing_tone.map(Tone::of),
        })
    }

    async fn range(&self) -> Result<Option<SongRange>> {
        self.status(|s| {
            s.range.map(|(low, high)| SongRange {
                low: Tone::of(low),
                high: Tone::of(high),
            })
        })
    }

    async fn notes(&self, window: WindowInput) -> Result<NotePage> {
        self.read(|s| {
            let range = window.range(s.song.notes.len())?;
            Ok(NotePage {
                total: int(s.song.notes.len()),
                offset: int(range.start),
                items: range
                    .map(|i| {
                        let note = &s.song.notes[i];
                        Note {
                            id: NoteId(note_id(&s.id, i)),
                            lyric: note.lyric.clone(),
                            tone: Tone::of(note.midi),
                            ticks: int(note.ticks),
                        }
                    })
                    .collect(),
            })
        })?
    }

    async fn plan(&self) -> Result<SongPlan> {
        let board = self.board()?;
        let recording = self.session.recording().map_err(|e| unreadable(&e))?;
        let plan = self.read(|s| board.plan(&s.song, recording.rows()))?;
        let mut rows = Vec::with_capacity(plan.rows.len());
        for id in &plan.rows {
            rows.extend(RecordingRow::find(&self.session, id)?);
        }
        Ok(SongPlan {
            rows,
            covers: int(plan.covers),
            unreachable: int(plan.unreachable),
            estimated_seconds: plan.seconds,
        })
    }
}

#[derive(Enum, Clone, Copy, Debug, PartialEq, Eq)]
enum Singability {
    Complete,
    WithFallback,
    Unavailable,
}

impl From<model::Singability> for Singability {
    fn from(s: model::Singability) -> Self {
        match s {
            model::Singability::Complete => Self::Complete,
            model::Singability::WithFallback => Self::WithFallback,
            model::Singability::Unavailable => Self::Unavailable,
        }
    }
}

#[derive(SimpleObject, Debug)]
struct SongCoverage {
    covered: i32,
    required: i32,
    missing_units: i32,
    missing_rows: i32,
    estimated_seconds: f64,
}

#[derive(SimpleObject, Debug)]
struct SongKey {
    transpose: i32,
    recommended_transpose: i32,
    near_recorded_tones: bool,
    rescuing_tone: Option<Tone>,
}

#[derive(SimpleObject, Debug)]
struct SongRange {
    low: Tone,
    high: Tone,
}

#[derive(SimpleObject, Debug)]
struct NotePage {
    total: i32,
    offset: i32,
    items: Vec<Note>,
}

#[derive(SimpleObject, Debug)]
struct Note {
    id: NoteId,
    lyric: String,
    tone: Tone,
    ticks: i32,
}

#[derive(SimpleObject)]
struct SongPlan {
    rows: Vec<RecordingRow>,
    covers: i32,
    unreachable: i32,
    estimated_seconds: f64,
}

#[derive(SimpleObject, Debug)]
struct PreviewLatency {
    case: LatencyCase,
    count: i32,
    median_ms: Option<i32>,
    budget_ms: i32,
    verdict: LatencyVerdict,
}

impl From<port::PreviewLatency> for PreviewLatency {
    fn from(l: port::PreviewLatency) -> Self {
        Self {
            case: match l.case {
                port::LatencyCase::First => LatencyCase::First,
                port::LatencyCase::Warm => LatencyCase::Warm,
                port::LatencyCase::Incremental => LatencyCase::Incremental,
                port::LatencyCase::Replay => LatencyCase::Replay,
            },
            count: int(l.count),
            median_ms: l.median_ms.map(int),
            budget_ms: int(l.budget_ms),
            verdict: match l.meets {
                Some(true) => LatencyVerdict::Meets,
                Some(false) => LatencyVerdict::Misses,
                None => LatencyVerdict::TooFewSamples,
            },
        }
    }
}

#[derive(Enum, Clone, Copy, Debug, PartialEq, Eq)]
enum LatencyCase {
    First,
    Warm,
    Incremental,
    Replay,
}

#[derive(Enum, Clone, Copy, Debug, PartialEq, Eq)]
enum LatencyVerdict {
    Meets,
    Misses,
    TooFewSamples,
}

// ## 取り込む前の中身

#[derive(InputObject)]
struct SongFileDraftsInput {
    file: FileInput,
}

#[derive(Union)]
enum SongFileDraftsResult {
    SongFileDrafts(SongFileDrafts),
    InvalidRequest(InvalidRequest),
}

#[derive(SimpleObject)]
struct SongFileDrafts {
    drafts: Vec<SongDraft>,
}

#[derive(SimpleObject)]
struct SongDraft {
    title_hint: String,
    note_count: i32,
    lowest: Option<Tone>,
    highest: Option<Tone>,
}

#[derive(Debug, Default)]
pub(crate) struct RepertoireQuery;

#[Object]
impl RepertoireQuery {
    async fn song_file_drafts(&self, input: SongFileDraftsInput) -> Result<SongFileDraftsResult> {
        const PHASE: &str = "repertoire.drafts";
        let file = input.file;
        let plan = match importing::prepare(&file.content.0, &file.name) {
            Ok(plan) => plan,
            Err(e) if e.class() == Class::InvalidInput => {
                let details = Details::expected(&e, Outcome::NotCommitted, PHASE)?;
                return Ok(SongFileDraftsResult::InvalidRequest(unimportable(
                    details,
                    "file",
                    e.code(),
                )));
            }
            Err(e) => return Err(Unexpected::of(&e, Outcome::NotCommitted, PHASE).into()),
        };
        if let Some(d) = plan.diagnostics().first() {
            let refusal = SongRefusal::from(importing::Rejection::Unimportable(*d));
            let details = Details::expected(&refusal, Outcome::NotCommitted, PHASE)?;
            return Ok(SongFileDraftsResult::InvalidRequest(unimportable(
                details,
                "file",
                refusal.code(),
            )));
        }
        Ok(SongFileDraftsResult::SongFileDrafts(SongFileDrafts {
            drafts: plan
                .songs()
                .iter()
                .map(|song| {
                    let range = song.range();
                    SongDraft {
                        title_hint: song.title.clone(),
                        note_count: int(song.notes.len()),
                        lowest: range.map(|(low, _)| Tone::of(low)),
                        highest: range.map(|(_, high)| Tone::of(high)),
                    }
                })
                .collect(),
        }))
    }
}

fn unimportable(details: Details, field: &str, code: &str) -> InvalidRequest {
    InvalidRequest::new(
        details,
        vec![InputViolation {
            field: field.to_owned(),
            code: code.to_owned(),
        }],
    )
}

// ## 意図

/// 意図の結果の曲を、確定したあとの版で読み直す。
fn fresh(services: &Services, lease: &str, phase: &'static str) -> Result<Arc<ProjectReadSession>> {
    let read = |e: &koeru_runtime::RuntimeError| Unexpected::of(e, Outcome::Unknown, phase);
    let (runtime, lease) = services.project(lease).map_err(|e| read(&e))?;
    Ok(Arc::new(runtime.read(&lease).map_err(|e| read(&e))?))
}

fn one(services: &Services, lease: &str, id: &str, phase: &'static str) -> Result<Song> {
    let session = fresh(services, lease, phase)?;
    Song::find(&session, id)?
        .ok_or_else(|| Unexpected::of(&SongRefusal::NotInBank, Outcome::Unknown, phase).into())
}

fn not_found(
    refusal: SongRefusal,
    phase: &'static str,
) -> std::result::Result<ReferenceNotFound, Unexpected> {
    Ok(ReferenceNotFound::new(Details::expected(
        &refusal,
        Outcome::NotCommitted,
        phase,
    )?))
}

fn invalid_input(
    refusal: SongRefusal,
    field: &str,
    phase: &'static str,
) -> std::result::Result<InvalidRequest, Unexpected> {
    let details = Details::expected(&refusal, Outcome::NotCommitted, phase)?;
    Ok(unimportable(details, field, refusal.code()))
}

/// 値を返す意図で、union に枝の無い断りが来た。 実装の欠陥で、結果ではない（`DEC-F4THVT`）。
fn unexpected(refusal: SongRefusal, phase: &'static str) -> Unexpected {
    Unexpected::of(&refusal, Outcome::NotCommitted, phase)
}

// ### 取り込む

#[derive(InputObject)]
struct ImportSongsInput {
    lease: ProjectLease,
    operation_id: OperationId,
    file: FileInput,
    titles: Vec<String>,
}

#[derive(SimpleObject)]
struct ImportSongsPayload {
    receipt: MutationReceipt,
    outcome: ImportSongsOutcome,
}

#[derive(Union)]
enum ImportSongsOutcome {
    SongsImported(SongsImported),
    InvalidRequest(InvalidRequest),
    StorageProblem(StorageProblem),
    ProjectLeaseExpired(ProjectLeaseExpired),
    OperationIdReused(OperationIdReused),
}

#[derive(SimpleObject)]
struct SongsImported {
    songs: Vec<Song>,
}

/// 台帳が取り込みに返した答え。
#[derive(Clone)]
enum Imported {
    Songs {
        ids: Vec<String>,
        replayed: bool,
    },
    /// 台帳の控えが、同じ識別子の別の取り込みを覚えていた。
    Reused,
}

fn import(
    services: &Services,
    lease: koeru_runtime::ProjectLease,
    operation: &koeru_runtime::OperationId,
    (bytes, file_name, titles): &(Vec<u8>, String, Vec<String>),
) -> std::result::Result<Applied<Imported>, HostFailure> {
    let runtime = services.opened(&lease)?;
    let plan = importing::prepare(bytes, file_name)
        .map_err(|e| HostFailure::of(e, Outcome::NotCommitted))?;
    let applied = port::write(&runtime, &lease, |l| {
        Ok::<_, importing::ImportError>(match importing::commit_on(l, operation, &plan, titles)? {
            importing::Outcome::Imported(songs) => Ok((songs, false)),
            importing::Outcome::Replayed(songs) => Ok((songs, true)),
            importing::Outcome::OperationIdReused(_) => Err(None),
            importing::Outcome::Rejected(r) => Err(Some(r)),
        })
    })?;
    let (value, committed) = match applied.value {
        Ok((songs, replayed)) => (
            Imported::Songs {
                ids: songs.into_iter().map(|(id, _)| id).collect(),
                replayed,
            },
            true,
        ),
        Err(None) => (Imported::Reused, false),
        Err(Some(r)) => {
            let refusal = SongRefusal::from(r);
            return Err(HostFailure::of(refusal, Outcome::NotCommitted).at(Some(applied.revision)));
        }
    };
    Ok(Applied {
        value,
        revision: applied.revision,
        committed,
    })
}

// ### 題とキーとバンク

#[derive(InputObject)]
struct RenameSongInput {
    lease: ProjectLease,
    operation_id: OperationId,
    song: SongId,
    title: String,
}

#[derive(SimpleObject)]
struct RenameSongPayload {
    receipt: MutationReceipt,
    outcome: RenameSongOutcome,
}

#[derive(Union)]
enum RenameSongOutcome {
    SongRenamed(SongRenamed),
    ReferenceNotFound(ReferenceNotFound),
    InvalidRequest(InvalidRequest),
    ProjectLeaseExpired(ProjectLeaseExpired),
    OperationIdReused(OperationIdReused),
}

#[derive(SimpleObject)]
struct SongRenamed {
    song: Song,
}

#[derive(InputObject)]
struct TransposeSongInput {
    lease: ProjectLease,
    operation_id: OperationId,
    song: SongId,
    semitones: i32,
}

#[derive(SimpleObject)]
struct TransposeSongPayload {
    receipt: MutationReceipt,
    outcome: TransposeSongOutcome,
}

#[derive(Union)]
enum TransposeSongOutcome {
    SongTransposed(SongTransposed),
    ReferenceNotFound(ReferenceNotFound),
    ProjectLeaseExpired(ProjectLeaseExpired),
    OperationIdReused(OperationIdReused),
}

#[derive(SimpleObject)]
struct SongTransposed {
    song: Song,
}

#[derive(InputObject)]
struct AddSongToBankInput {
    lease: ProjectLease,
    operation_id: OperationId,
    song: SongId,
}

#[derive(SimpleObject)]
struct AddSongToBankPayload {
    receipt: MutationReceipt,
    outcome: AddSongToBankOutcome,
}

#[derive(Union)]
enum AddSongToBankOutcome {
    SongBankChanged(SongBankChanged),
    ReferenceNotFound(ReferenceNotFound),
    ProjectLeaseExpired(ProjectLeaseExpired),
    OperationIdReused(OperationIdReused),
}

#[derive(InputObject)]
struct RemoveSongFromBankInput {
    lease: ProjectLease,
    operation_id: OperationId,
    song: SongId,
}

#[derive(SimpleObject)]
struct RemoveSongFromBankPayload {
    receipt: MutationReceipt,
    outcome: RemoveSongFromBankOutcome,
}

#[derive(Union)]
enum RemoveSongFromBankOutcome {
    SongBankChanged(SongBankChanged),
    ReferenceNotFound(ReferenceNotFound),
    ProjectLeaseExpired(ProjectLeaseExpired),
    OperationIdReused(OperationIdReused),
}

#[derive(SimpleObject)]
struct SongBankChanged {
    song: Song,
}

/// バンクの出し入れ。 戻す union の型だけが、足すと外すで違う。
fn set_in_bank(
    services: &Services,
    lease: &str,
    operation_id: OperationId,
    phase: &'static str,
    song: &str,
    in_bank: bool,
) -> std::result::Result<Settled<std::result::Result<(), SongRefusal>>, Unexpected> {
    settle(
        services,
        lease,
        operation_id,
        phase,
        (song.to_owned(), in_bank),
        |lease, (song, in_bank)| {
            let runtime = services.opened(&lease)?;
            port::write(&runtime, &lease, |l| {
                port::set_in_bank(l, runtime.dir(), song, *in_bank)
            })
        },
    )
}

// ### 詰め直す

#[derive(InputObject)]
struct NoteSpanInput {
    first: NoteId,
    last: NoteId,
}

#[derive(InputObject)]
struct SongSelectionInput {
    song: SongId,
    spans: Vec<NoteSpanInput>,
}

#[derive(InputObject)]
struct RepackRecordingListInput {
    lease: ProjectLease,
    operation_id: OperationId,
    selections: Vec<SongSelectionInput>,
}

#[derive(SimpleObject)]
struct RepackRecordingListPayload {
    receipt: MutationReceipt,
    outcome: RepackRecordingListOutcome,
}

#[derive(Union)]
enum RepackRecordingListOutcome {
    RecordingListRepacked(RecordingListRepacked),
    ReferenceNotFound(ReferenceNotFound),
    InvalidRequest(InvalidRequest),
    ProjectLeaseExpired(ProjectLeaseExpired),
    OperationIdReused(OperationIdReused),
}

#[derive(SimpleObject)]
struct RecordingListRepacked {
    added_rows: i32,
}

/// 曲ごとの `(曲, [(始まり, 終わり)])`。 控えが要求を比べる形。
type Spans = Vec<(String, Vec<(String, String)>)>;

fn repack(
    services: &Services,
    lease: koeru_runtime::ProjectLease,
    picked: &Spans,
) -> std::result::Result<Applied<std::result::Result<usize, SongRefusal>>, HostFailure> {
    let selections = picked
        .iter()
        .map(|(song, spans)| port::selection(song, spans))
        .collect::<std::result::Result<Vec<_>, _>>();
    let selections = match selections {
        Ok(s) => s,
        Err(refusal) => return Ok(unread(services, lease, Err(refusal))),
    };
    let runtime = services.opened(&lease)?;
    port::write(&runtime, &lease, |l| {
        port::repack_open(l, runtime.dir(), &selections)
    })
}

// ### 歌わせる

#[derive(InputObject)]
struct SingSongInput {
    lease: ProjectLease,
    song: SongId,
}

#[derive(SimpleObject)]
struct SingSongPayload {
    outcome: SingSongOutcome,
}

#[derive(Union)]
enum SingSongOutcome {
    SongPlaybackStarted(SongPlaybackStarted),
    ActionRejected(ActionRejected),
    ReferenceNotFound(ReferenceNotFound),
    EngineFailed(EngineFailed),
    DeviceUnavailable(DeviceUnavailable),
    ProjectLeaseExpired(ProjectLeaseExpired),
}

#[derive(SimpleObject)]
struct SongPlaybackStarted {
    playback: PlaybackId,
    phrases: i32,
    dropped_phrases: i32,
    duration_ms: f64,
    pitch_region_switches: Vec<PitchRegionSwitch>,
}

#[derive(SimpleObject)]
struct PitchRegionSwitch {
    note: NoteId,
    from: Option<Tone>,
    to: Option<Tone>,
}

fn sing_refused(e: &HostFailure, phase: &'static str) -> Result<SingSongOutcome> {
    let details = || Details::expected(e, e.outcome, phase);
    Ok(if expired(e) {
        SingSongOutcome::ProjectLeaseExpired(ProjectLeaseExpired::new(details()?))
    } else if e.code == "app.unknown_song" {
        SingSongOutcome::ReferenceNotFound(ReferenceNotFound::new(details()?))
    // 鳴らせる長さが足りないのは、合成器の故障ではなく録りの不足。
    } else if e.code == "synth.too_short"
        || e.code == "app.unreadable_lyrics"
        || e.class == Class::Rejected
    {
        SingSongOutcome::ActionRejected(ActionRejected::new(details()?))
    } else if e.code.starts_with("synth.") || e.class == Class::EngineFailed {
        SingSongOutcome::EngineFailed(EngineFailed::new(details()?))
    } else if matches!(e.class, Class::DeviceUnavailable | Class::Unsupported) {
        SingSongOutcome::DeviceUnavailable(DeviceUnavailable::new(details()?, None))
    } else {
        return Err(unhandled(e, phase).into());
    })
}

#[derive(Debug, Default)]
pub(crate) struct RepertoireMutation;

#[Object]
impl RepertoireMutation {
    async fn import_songs(
        &self,
        ctx: &Context<'_>,
        input: ImportSongsInput,
    ) -> Result<ImportSongsPayload> {
        const PHASE: &str = "repertoire.import";
        let services = ctx.data::<Services>()?;
        let lease = input.lease.0.clone();
        let operation = input.operation_id.0.clone();
        let operation_id = input.operation_id.clone();
        let settled = settle(
            services,
            &lease,
            input.operation_id,
            PHASE,
            (input.file.content.0, input.file.name, input.titles),
            |lease, request| import(services, lease, &operation, request),
        )?;
        let (receipt, outcome) = match settled {
            Settled::Answered(Imported::Songs { ids, replayed }, mut receipt) => {
                receipt.replayed |= replayed;
                let session = fresh(services, &lease, PHASE)?;
                let mut songs = Vec::with_capacity(ids.len());
                for id in &ids {
                    songs.extend(Song::find(&session, id)?);
                }
                (
                    receipt,
                    ImportSongsOutcome::SongsImported(SongsImported { songs }),
                )
            }
            Settled::Answered(Imported::Reused, receipt) => {
                let (problem, receipt) = reused(operation_id, Some(receipt.revision.0), PHASE)?;
                (receipt, ImportSongsOutcome::OperationIdReused(problem))
            }
            Settled::Reused(p, receipt) => (receipt, ImportSongsOutcome::OperationIdReused(p)),
            Settled::Expired(p, receipt) => (receipt, ImportSongsOutcome::ProjectLeaseExpired(p)),
            Settled::Failed(e, receipt) if e.class == Class::InvalidInput => {
                let field = match e.code {
                    "app.empty_title" | "song.title_count" => "titles",
                    _ => "file",
                };
                let details = Details::expected(&e, e.outcome, PHASE)?;
                (
                    receipt,
                    ImportSongsOutcome::InvalidRequest(unimportable(details, field, e.code)),
                )
            }
            Settled::Failed(e, receipt) => (
                receipt,
                ImportSongsOutcome::StorageProblem(storage(&e, PHASE)?),
            ),
        };
        Ok(ImportSongsPayload { receipt, outcome })
    }

    async fn rename_song(
        &self,
        ctx: &Context<'_>,
        input: RenameSongInput,
    ) -> Result<RenameSongPayload> {
        const PHASE: &str = "repertoire.rename";
        let services = ctx.data::<Services>()?;
        let lease = input.lease.0.clone();
        let song = input.song.0.clone();
        let settled = settle(
            services,
            &lease,
            input.operation_id,
            PHASE,
            (input.song.0, input.title),
            |lease, (song, title)| {
                let runtime = services.opened(&lease)?;
                port::write(&runtime, &lease, |l| port::rename(l, song, title))
            },
        )?;
        let (receipt, outcome) = match settled {
            Settled::Answered(Ok(()), receipt) => (
                receipt,
                RenameSongOutcome::SongRenamed(SongRenamed {
                    song: one(services, &lease, &song, PHASE)?,
                }),
            ),
            Settled::Answered(Err(r @ SongRefusal::NotInBank), receipt) => (
                receipt,
                RenameSongOutcome::ReferenceNotFound(not_found(r, PHASE)?),
            ),
            Settled::Answered(Err(r @ SongRefusal::EmptyTitle), receipt) => (
                receipt,
                RenameSongOutcome::InvalidRequest(invalid_input(r, "title", PHASE)?),
            ),
            Settled::Answered(Err(r), _) => return Err(unexpected(r, PHASE).into()),
            Settled::Reused(p, receipt) => (receipt, RenameSongOutcome::OperationIdReused(p)),
            Settled::Expired(p, receipt) => (receipt, RenameSongOutcome::ProjectLeaseExpired(p)),
            Settled::Failed(e, _) => return Err(unhandled(&e, PHASE).into()),
        };
        Ok(RenameSongPayload { receipt, outcome })
    }

    async fn transpose_song(
        &self,
        ctx: &Context<'_>,
        input: TransposeSongInput,
    ) -> Result<TransposeSongPayload> {
        const PHASE: &str = "repertoire.transpose";
        let services = ctx.data::<Services>()?;
        // 範囲の外は、この union に枝が無い。 画面は範囲の内しか送らないので、要求の誤り。
        if !(-port::TRANSPOSE_LIMIT..=port::TRANSPOSE_LIMIT).contains(&input.semitones) {
            return Err(Unexpected::of(
                &SongRefusal::TransposeOutOfRange,
                Outcome::NotStarted,
                PHASE,
            )
            .into());
        }
        let lease = input.lease.0.clone();
        let song = input.song.0.clone();
        let settled = settle(
            services,
            &lease,
            input.operation_id,
            PHASE,
            (input.song.0, input.semitones),
            |lease, (song, semitones)| {
                let runtime = services.opened(&lease)?;
                port::write(&runtime, &lease, |l| {
                    port::transpose(l, runtime.dir(), song, *semitones)
                })
            },
        )?;
        let (receipt, outcome) = match settled {
            Settled::Answered(Ok(()), receipt) => (
                receipt,
                TransposeSongOutcome::SongTransposed(SongTransposed {
                    song: one(services, &lease, &song, PHASE)?,
                }),
            ),
            Settled::Answered(Err(r @ SongRefusal::NotInBank), receipt) => (
                receipt,
                TransposeSongOutcome::ReferenceNotFound(not_found(r, PHASE)?),
            ),
            Settled::Answered(Err(r), _) => return Err(unexpected(r, PHASE).into()),
            Settled::Reused(p, receipt) => (receipt, TransposeSongOutcome::OperationIdReused(p)),
            Settled::Expired(p, receipt) => (receipt, TransposeSongOutcome::ProjectLeaseExpired(p)),
            Settled::Failed(e, _) => return Err(unhandled(&e, PHASE).into()),
        };
        Ok(TransposeSongPayload { receipt, outcome })
    }

    async fn add_song_to_bank(
        &self,
        ctx: &Context<'_>,
        input: AddSongToBankInput,
    ) -> Result<AddSongToBankPayload> {
        const PHASE: &str = "repertoire.add_to_bank";
        let services = ctx.data::<Services>()?;
        let lease = input.lease.0;
        let song = input.song.0;
        let settled = set_in_bank(services, &lease, input.operation_id, PHASE, &song, true)?;
        let (receipt, outcome) = match settled {
            Settled::Answered(Ok(()), receipt) => (
                receipt,
                AddSongToBankOutcome::SongBankChanged(SongBankChanged {
                    song: one(services, &lease, &song, PHASE)?,
                }),
            ),
            Settled::Answered(Err(r @ SongRefusal::NotInBank), receipt) => (
                receipt,
                AddSongToBankOutcome::ReferenceNotFound(not_found(r, PHASE)?),
            ),
            Settled::Answered(Err(r), _) => return Err(unexpected(r, PHASE).into()),
            Settled::Reused(p, receipt) => (receipt, AddSongToBankOutcome::OperationIdReused(p)),
            Settled::Expired(p, receipt) => (receipt, AddSongToBankOutcome::ProjectLeaseExpired(p)),
            Settled::Failed(e, _) => return Err(unhandled(&e, PHASE).into()),
        };
        Ok(AddSongToBankPayload { receipt, outcome })
    }

    async fn remove_song_from_bank(
        &self,
        ctx: &Context<'_>,
        input: RemoveSongFromBankInput,
    ) -> Result<RemoveSongFromBankPayload> {
        const PHASE: &str = "repertoire.remove_from_bank";
        let services = ctx.data::<Services>()?;
        let lease = input.lease.0;
        let song = input.song.0;
        let settled = set_in_bank(services, &lease, input.operation_id, PHASE, &song, false)?;
        let (receipt, outcome) = match settled {
            Settled::Answered(Ok(()), receipt) => (
                receipt,
                RemoveSongFromBankOutcome::SongBankChanged(SongBankChanged {
                    song: one(services, &lease, &song, PHASE)?,
                }),
            ),
            Settled::Answered(Err(r @ SongRefusal::NotInBank), receipt) => (
                receipt,
                RemoveSongFromBankOutcome::ReferenceNotFound(not_found(r, PHASE)?),
            ),
            Settled::Answered(Err(r), _) => return Err(unexpected(r, PHASE).into()),
            Settled::Reused(p, receipt) => {
                (receipt, RemoveSongFromBankOutcome::OperationIdReused(p))
            }
            Settled::Expired(p, receipt) => {
                (receipt, RemoveSongFromBankOutcome::ProjectLeaseExpired(p))
            }
            Settled::Failed(e, _) => return Err(unhandled(&e, PHASE).into()),
        };
        Ok(RemoveSongFromBankPayload { receipt, outcome })
    }

    async fn repack_recording_list(
        &self,
        ctx: &Context<'_>,
        input: RepackRecordingListInput,
    ) -> Result<RepackRecordingListPayload> {
        const PHASE: &str = "repertoire.repack";
        let services = ctx.data::<Services>()?;
        let picked: Spans = input
            .selections
            .into_iter()
            .map(|s| {
                let spans = s.spans.into_iter().map(|n| (n.first.0, n.last.0)).collect();
                (s.song.0, spans)
            })
            .collect();
        let settled = settle(
            services,
            &input.lease.0,
            input.operation_id,
            PHASE,
            picked,
            |lease, picked| repack(services, lease, picked),
        )?;
        let (receipt, outcome) = match settled {
            Settled::Answered(Ok(added), receipt) => (
                receipt,
                RepackRecordingListOutcome::RecordingListRepacked(RecordingListRepacked {
                    added_rows: int(added),
                }),
            ),
            Settled::Answered(
                Err(r @ (SongRefusal::NotInBank | SongRefusal::UnknownNote)),
                receipt,
            ) => (
                receipt,
                RepackRecordingListOutcome::ReferenceNotFound(not_found(r, PHASE)?),
            ),
            Settled::Answered(Err(r @ SongRefusal::ReversedSpan), receipt) => (
                receipt,
                RepackRecordingListOutcome::InvalidRequest(invalid_input(r, "spans", PHASE)?),
            ),
            Settled::Answered(Err(r), _) => return Err(unexpected(r, PHASE).into()),
            Settled::Reused(p, receipt) => {
                (receipt, RepackRecordingListOutcome::OperationIdReused(p))
            }
            Settled::Expired(p, receipt) => {
                (receipt, RepackRecordingListOutcome::ProjectLeaseExpired(p))
            }
            Settled::Failed(e, _) => return Err(unhandled(&e, PHASE).into()),
        };
        Ok(RepackRecordingListPayload { receipt, outcome })
    }

    async fn sing_song(&self, ctx: &Context<'_>, input: SingSongInput) -> Result<SingSongPayload> {
        const PHASE: &str = "repertoire.sing";
        let services = ctx.data::<Services>()?;
        let song = input.song.0;
        let sung = services
            .project(&input.lease.0)
            .map_err(HostFailure::from)
            .and_then(|(_, lease)| services.songs.sing(lease, &song));
        let outcome = match sung {
            Ok(s) => SingSongOutcome::SongPlaybackStarted(SongPlaybackStarted {
                playback: PlaybackId(s.playback.to_string()),
                phrases: int(s.phrases),
                dropped_phrases: int(s.dropped_phrases),
                duration_ms: s.duration_ms,
                pitch_region_switches: s
                    .switches
                    .into_iter()
                    .map(|w| PitchRegionSwitch {
                        note: NoteId(note_id(&song, w.note_index)),
                        from: w.from.map(Tone::of),
                        to: w.to.map(Tone::of),
                    })
                    .collect(),
            }),
            Err(e) => sing_refused(&e, PHASE)?,
        };
        Ok(SingSongPayload { outcome })
    }
}
