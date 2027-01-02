//! 収録（`recording.graphql`）の読み。 意図は [`intents`]、枠は [`crate::subbank`]。

mod analysis;
mod intents;

use std::sync::Arc;

use async_graphql::{Context, Enum, InputObject, Object, Result, SimpleObject, Union};
use koeru_failure::{Failure, Outcome};
use koeru_model::guide::{AUTO_ADVANCE_MS, DEFAULT_LEAD_IN_MS, GuideTempo as Tempo};
use koeru_model::id::SubbankId as CellId;
use koeru_model::order::Mode;
use koeru_model::pace::{Reading, reading};
use koeru_runtime::recording::{
    self as stored, MAX_SPECTROGRAM_CELLS, MAX_WAVEFORM_PIXELS, SpaceEstimate as Estimate,
    duration_ms,
};
use koeru_runtime::{ProjectReadSession, ProjectRuntime, RuntimeError};

use crate::Services;
use crate::audio::InputLease;
use crate::context::Reads;
use crate::intent::{invalid, unhandled};
use crate::problem::{Details, InvalidRequest, ProjectLeaseExpired, ReferenceNotFound, Unexpected};
use crate::recording::analysis::AnalysisState;
use crate::review::SettingEntry;
use crate::scalars::{
    ByteCount, CaptureId, DateTime, DeviceId, ProjectLease, RowId, SampleCount, SubbankId, TakeId,
};
use crate::shared::{Base64Bytes, EnvelopeStep, Tone, WindowInput, int, whole_seconds};
use crate::subbank::{Subbank, all, subbank_id};
use crate::target::RecordingTarget;

pub(crate) use intents::RecordingMutation;

const READ: &str = "recording.read";

fn unreadable(e: &(impl Failure + ?Sized)) -> Unexpected {
    Unexpected::of(e, Outcome::NotCommitted, READ)
}

/// 読めない識別子は、この版のどのテイクも指さない。
fn take_id(id: &TakeId) -> Option<i32> {
    id.0.parse().ok()
}

/// 指した枠。 読めない識別子は、どの枠も指さない。
enum Cells {
    All,
    One(CellId),
    None,
}

impl Cells {
    fn of(id: Option<&SubbankId>) -> Self {
        id.map_or(Self::All, |id| {
            subbank_id(&id.0).map_or(Self::None, Self::One)
        })
    }
}

/// 収録の面。 どの欄も [`ProjectReadSession`] の1つの版から、引かれたときに読む。
#[derive(Debug)]
pub(crate) struct RecordingFacet(pub(crate) Arc<ProjectReadSession>);

#[Object]
impl RecordingFacet {
    async fn subbanks(&self) -> Result<Vec<Subbank>> {
        let subbanks = self.0.subbank_summaries().map_err(|e| unreadable(&e))?;
        Ok(all(&subbanks))
    }

    async fn voice_colors(&self) -> Result<Vec<VoiceColor>> {
        let subbanks = self.0.subbank_summaries().map_err(|e| unreadable(&e))?;
        let mut colors: Vec<VoiceColor> = Vec::new();
        for s in subbanks.iter() {
            let name = s.voice_color.as_ref().map(|c| c.as_str().to_owned());
            let subbank = Subbank::of(s);
            match colors.iter_mut().find(|c| c.name == name) {
                Some(color) => color.subbanks.push(subbank),
                None => colors.push(VoiceColor {
                    name,
                    subbanks: vec![subbank],
                }),
            }
        }
        Ok(colors)
    }

    async fn order(&self) -> RecordingOrder {
        RecordingOrder(Arc::clone(&self.0))
    }

    async fn rows(&self, window: WindowInput, subbank: Option<SubbankId>) -> Result<RowPage> {
        let at = match Cells::of(subbank.as_ref()) {
            Cells::All => self.0.rows_in_order(None),
            Cells::One(id) => self.0.rows_in_order(Some(id)),
            Cells::None => Ok(Vec::new()),
        }
        .map_err(|e| unreadable(&e))?;
        page(&self.0, window, &at)
    }

    async fn row(&self, id: RowId) -> Result<Option<RecordingRow>> {
        RecordingRow::find(&self.0, &id.0)
    }

    async fn take(&self, id: TakeId) -> Result<Option<Take>> {
        take_id(&id).map_or(Ok(None), |id| Take::find(&self.0, id))
    }

    async fn remaining(&self) -> Result<RemainingWork> {
        let left = self.0.remaining().map_err(|e| unreadable(&e))?;
        Ok(RemainingWork {
            seconds: whole_seconds(left.seconds),
            rows: int(left.rows),
        })
    }

    #[graphql(
        deprecation = "声色の違う枠が同じ音高を持てる（`DEC-SN979J`）。 `subbanks` の `progress` を読む"
    )]
    async fn by_tone(&self) -> Result<Vec<ToneProgress>> {
        let tones = self.0.progress_by_tone().map_err(|e| unreadable(&e))?;
        Ok(tones
            .into_iter()
            .map(|(tone, (done, total))| ToneProgress {
                tone: Tone::of(tone),
                done: int(done),
                total: int(total),
            })
            .collect())
    }

    async fn chosen_device(&self) -> Result<Option<DeviceId>> {
        let device = self.0.chosen_device().map_err(|e| unreadable(&e))?;
        Ok(device.map(DeviceId))
    }

    /// 台帳ではなく開いているストリームを読むので、この版の内容とは限らない。
    async fn input(&self, ctx: &Context<'_>) -> Result<Option<InputLease>> {
        let audio = &ctx.data::<Services>()?.audio;
        let input = audio
            .current_input(*self.0.lease())
            .map_err(|e| unhandled(&e, READ))?;
        Ok(input.map(InputLease::from))
    }

    async fn active_capture(&self) -> Result<Option<Capture>> {
        let capture = self.0.active_capture().map_err(|e| unreadable(&e))?;
        Ok(capture.map(Capture::of))
    }

    async fn space(&self, ctx: &Context<'_>) -> Result<SpaceEstimate> {
        let rows = self.0.rows_without_take().map_err(|e| unreadable(&e))?;
        let root = self.0.root().map_err(|e| unreadable(&e))?;
        let available = ctx
            .data::<Services>()?
            .recording
            .available_bytes(root.as_path());
        Ok(SpaceEstimate::of(&Estimate::of(rows, available)))
    }

    async fn auto_advance_ms(&self) -> f64 {
        AUTO_ADVANCE_MS
    }

    async fn guide_tempo(&self) -> Result<GuideTempo> {
        let tempo = self.0.guide_tempo().map_err(|e| unreadable(&e))?;
        Ok(GuideTempo::of(tempo))
    }
}

#[derive(SimpleObject, Debug)]
struct VoiceColor {
    name: Option<String>,
    subbanks: Vec<Subbank>,
}

#[derive(Enum, Clone, Copy, Debug, PartialEq, Eq)]
enum RecordingOrderMode {
    SongBankFirst,
    CoverageEfficiency,
}

impl From<Mode> for RecordingOrderMode {
    fn from(mode: Mode) -> Self {
        match mode {
            Mode::SongBankFirst => Self::SongBankFirst,
            Mode::CoverageEfficiency => Self::CoverageEfficiency,
        }
    }
}

impl From<RecordingOrderMode> for Mode {
    fn from(mode: RecordingOrderMode) -> Self {
        match mode {
            RecordingOrderMode::SongBankFirst => Self::SongBankFirst,
            RecordingOrderMode::CoverageEfficiency => Self::CoverageEfficiency,
        }
    }
}

#[derive(Debug)]
struct RecordingOrder(Arc<ProjectReadSession>);

#[Object]
impl RecordingOrder {
    async fn mode(&self) -> Result<RecordingOrderMode> {
        let order = self.0.recording_order().map_err(|e| unreadable(&e))?;
        Ok(order.mode.into())
    }

    async fn upcoming(&self, window: WindowInput, subbank: Option<SubbankId>) -> Result<RowPage> {
        let order = self.0.recording_order().map_err(|e| unreadable(&e))?;
        let facet = self.0.recording().map_err(|e| unreadable(&e))?;
        let ids: Vec<&str> = match Cells::of(subbank.as_ref()) {
            Cells::All => order.rows(None).collect(),
            Cells::One(id) => order.rows(Some(id)).collect(),
            Cells::None => Vec::new(),
        };
        // 並びの数は窓を切る前に要る。 行を引くのは窓の中だけ。
        let range = window.range(ids.len())?;
        Ok(RowPage {
            total: int(ids.len()),
            offset: int(range.start),
            items: ids[range]
                .iter()
                .filter_map(|id| facet.rows().iter().position(|r| r.row_id == *id))
                .map(|at| RecordingRow::at(&self.0, at))
                .collect(),
        })
    }
}

#[derive(SimpleObject, Debug)]
struct RowPage {
    total: i32,
    offset: i32,
    items: Vec<RecordingRow>,
}

fn page(session: &Arc<ProjectReadSession>, window: WindowInput, at: &[usize]) -> Result<RowPage> {
    let range = window.range(at.len())?;
    Ok(RowPage {
        total: int(at.len()),
        offset: int(range.start),
        items: at[range]
            .iter()
            .map(|&at| RecordingRow::at(session, at))
            .collect(),
    })
}

#[derive(Enum, Clone, Copy, Debug, PartialEq, Eq)]
enum RowState {
    Unrecorded,
    Recorded,
    NeedsRetake,
    Excluded,
}

impl From<stored::RowState> for RowState {
    fn from(state: stored::RowState) -> Self {
        match state {
            stored::RowState::Unrecorded => Self::Unrecorded,
            stored::RowState::Recorded => Self::Recorded,
            stored::RowState::NeedsRetake => Self::NeedsRetake,
            stored::RowState::Excluded => Self::Excluded,
        }
    }
}

/// 録音リストの行。 `at` は [`koeru_runtime::RecordingFacet::rows`] の中の位置。
#[derive(Debug)]
pub(crate) struct RecordingRow {
    session: Arc<ProjectReadSession>,
    at: usize,
}

impl RecordingRow {
    fn at(session: &Arc<ProjectReadSession>, at: usize) -> Self {
        Self {
            session: Arc::clone(session),
            at,
        }
    }

    pub(crate) fn find(session: &Arc<ProjectReadSession>, id: &str) -> Result<Option<Self>> {
        let facet = session.recording().map_err(|e| unreadable(&e))?;
        let at = facet.rows().iter().position(|r| r.row_id == id);
        Ok(at.map(|at| Self::at(session, at)))
    }

    fn read<T>(&self, get: impl FnOnce(&stored::RowTakes) -> T) -> Result<T> {
        let facet = self.session.recording().map_err(|e| unreadable(&e))?;
        Ok(get(&facet.rows()[self.at]))
    }

    fn reading(&self) -> Result<Reading> {
        self.read(|r| reading(&r.text))
    }
}

#[Object]
impl RecordingRow {
    async fn id(&self) -> Result<RowId> {
        self.read(|r| RowId(r.row_id.clone()))
    }

    async fn subbank(&self) -> Result<SubbankId> {
        self.read(|r| SubbankId(r.subbank.to_string()))
    }

    async fn prompt(&self) -> Result<String> {
        self.read(|r| r.text.clone())
    }

    async fn state(&self) -> Result<RowState> {
        self.read(|r| r.state.into())
    }

    async fn unit_count(&self) -> Result<i32> {
        self.read(|r| int(r.units))
    }

    async fn mora_count(&self) -> Result<i32> {
        Ok(int(self.reading()?.moras))
    }

    async fn hard_mora_count(&self) -> Result<i32> {
        Ok(int(self.reading()?.hard))
    }

    async fn targets(&self) -> Result<Vec<RecordingTarget>> {
        let targets = self
            .read(|r| self.session.row_targets(r))?
            .map_err(|e| unreadable(&e))?;
        Ok(targets
            .iter()
            .map(|t| RecordingTarget::of(t.key, &t.alias))
            .collect())
    }

    async fn takes(&self, window: WindowInput) -> Result<TakePage> {
        self.read(|r| {
            let range = window.range(r.takes.len())?;
            Ok(TakePage {
                total: int(r.takes.len()),
                offset: int(range.start),
                items: r.takes[range]
                    .iter()
                    .map(|take| Take::of(&self.session, take))
                    .collect(),
            })
        })?
    }

    async fn adopted_take(&self) -> Result<Option<TakeId>> {
        self.read(|r| r.adopted.map(|id| TakeId(id.to_string())))
    }
}

#[derive(SimpleObject, Debug)]
struct TakePage {
    total: i32,
    offset: i32,
    items: Vec<Take>,
}

#[derive(Enum, Clone, Copy, Debug, PartialEq, Eq)]
enum TakeValidity {
    Valid,
    InvalidatedByDropout,
    Interrupted,
}

/// 確定したテイク。
#[derive(Debug)]
struct Take {
    session: Arc<ProjectReadSession>,
    take: stored::Take,
}

impl Take {
    fn of(session: &Arc<ProjectReadSession>, take: &stored::Take) -> Self {
        Self {
            session: Arc::clone(session),
            take: take.clone(),
        }
    }

    fn find(session: &Arc<ProjectReadSession>, id: i32) -> Result<Option<Self>> {
        let take = session.take(id).map_err(|e| unreadable(&e))?;
        Ok(take.map(|take| Self::of(session, &take)))
    }
}

#[Object]
impl Take {
    async fn id(&self) -> TakeId {
        TakeId(self.take.id.to_string())
    }

    async fn row(&self) -> RowId {
        RowId(self.take.row_id.clone())
    }

    async fn generation(&self) -> i32 {
        self.take.generation
    }

    async fn recorded_at(&self) -> DateTime {
        DateTime(self.take.recorded_at.clone())
    }

    async fn duration_ms(&self) -> f64 {
        duration_ms(&self.take)
    }

    async fn validity(&self) -> TakeValidity {
        match self.take.invalid_reason {
            _ if !self.take.invalid => TakeValidity::Valid,
            Some(reason) if reason.interrupted() => TakeValidity::Interrupted,
            // 理由を記録する前は、無効にするのは取りこぼしだけだった。
            Some(_) | None => TakeValidity::InvalidatedByDropout,
        }
    }

    async fn capture(&self) -> Result<CaptureReport> {
        let report = self
            .session
            .capture_report(&self.take)
            .map_err(|e| unreadable(&e))?;
        Ok(CaptureReport::of(&report))
    }

    /// 派生物の状態。 テイクの確定とは別に進む。
    async fn analysis(&self, ctx: &Context<'_>) -> Result<AnalysisState> {
        analysis::state(ctx.data::<Services>()?, &self.session, self.take.id)
    }

    /// このテイクから作ったエントリ（`REQ-N1HMCP`）。
    async fn entries(&self) -> Result<Vec<SettingEntry>> {
        let entries = self
            .session
            .take_entries(self.take.id)
            .map_err(|e| unreadable(&e))?;
        Ok(entries
            .iter()
            .map(|e| SettingEntry::of(self.take.id, &self.take.row_id, e))
            .collect())
    }

    async fn label(&self) -> Option<&str> {
        self.take.label.as_deref()
    }

    async fn pitch(&self) -> Result<Option<PitchTrack>> {
        let pitch = self
            .session
            .pitch_of(self.take.id)
            .map_err(|e| unreadable(&e))?;
        Ok(pitch.map(|p| PitchTrack {
            hop: SampleCount(p.hop.into()),
            hz: p.hz,
        }))
    }
}

#[derive(SimpleObject, Debug)]
struct CaptureReport {
    preroll_ms: f64,
    discontinuities: i32,
    peak_dbfs: Option<f64>,
    clipped_runs: i32,
    leading_margin_ms: f64,
    trailing_margin_ms: f64,
    has_required_margins: bool,
}

impl CaptureReport {
    fn of(r: &stored::CaptureReport) -> Self {
        let m = &r.metrics;
        Self {
            preroll_ms: r.preroll_ms,
            discontinuities: int(r.discontinuities),
            peak_dbfs: m.peak_dbfs.is_finite().then_some(m.peak_dbfs),
            clipped_runs: int(m.full_scale_runs),
            leading_margin_ms: m.leading_margin_ms,
            trailing_margin_ms: m.trailing_margin_ms,
            has_required_margins: m.has_required_margins(),
        }
    }
}

#[derive(SimpleObject, Debug)]
struct PitchTrack {
    hop: SampleCount,
    hz: Vec<Option<f64>>,
}

/// いま録っている1回。
#[derive(SimpleObject, Debug)]
struct Capture {
    id: CaptureId,
    row: RowId,
    started_at: DateTime,
}

impl Capture {
    fn of(c: stored::CaptureIntent) -> Self {
        Self {
            id: CaptureId(c.capture.as_str().to_owned()),
            row: RowId(c.row_id),
            started_at: DateTime(c.declared_at),
        }
    }
}

#[derive(SimpleObject, Debug)]
struct RemainingWork {
    seconds: i32,
    rows: i32,
}

#[derive(SimpleObject, Debug)]
struct ToneProgress {
    tone: Tone,
    done: i32,
    total: i32,
}

#[derive(SimpleObject, Debug)]
struct SpaceEstimate {
    remaining_rows: i32,
    rows_that_fit: i32,
    sufficient: bool,
    required_bytes: ByteCount,
    available_bytes: Option<ByteCount>,
}

impl SpaceEstimate {
    fn of(e: &Estimate) -> Self {
        Self {
            remaining_rows: int(e.remaining_rows),
            rows_that_fit: int(e.rows_that_fit),
            sufficient: e.is_sufficient(),
            required_bytes: ByteCount(e.required_bytes),
            available_bytes: e.available_bytes.map(ByteCount),
        }
    }
}

#[derive(SimpleObject, Debug)]
struct GuideTempo {
    bpm: i32,
    beat_ms: f64,
    default_bpm: i32,
    min_bpm: i32,
    max_bpm: i32,
    step_bpm: i32,
    lead_in_ms: f64,
}

impl GuideTempo {
    fn of(t: Tempo) -> Self {
        Self {
            bpm: int(t.bpm()),
            beat_ms: t.beat_ms(),
            default_bpm: int(Tempo::DEFAULT.bpm()),
            min_bpm: int(Tempo::MIN_BPM),
            max_bpm: int(Tempo::MAX_BPM),
            step_bpm: int(Tempo::STEP_BPM),
            lead_in_ms: DEFAULT_LEAD_IN_MS,
        }
    }
}

// ## テイクの窓

/// 窓の欄が返す、テイク以外の答え。
enum NoWindow {
    Expired(ProjectLeaseExpired),
    Unknown(ReferenceNotFound),
    Invalid(InvalidRequest),
}

const INVALID: &str = "recording.invalid_window";

/// 窓の範囲と大きさのうち、通らない欄。
fn unfit(from_ms: f64, to_ms: f64, sizes: &[(&'static str, i32)]) -> Option<&'static str> {
    if from_ms > to_ms {
        return Some("toMs");
    }
    sizes.iter().find(|(_, n)| *n < 1).map(|(name, _)| *name)
}

/// 入力を断るか、テイクを引く。
fn window_of(
    ctx: &Context<'_>,
    lease: &ProjectLease,
    take: &TakeId,
    unfit: Option<&'static str>,
    phase: &'static str,
) -> Result<std::result::Result<(Arc<ProjectRuntime>, stored::Take), NoWindow>> {
    let reads = ctx.data::<Reads>()?;
    let opened = ctx
        .data::<Services>()?
        .project(&lease.0)
        .and_then(|(runtime, lease)| {
            let session = reads.open(&runtime, lease)?;
            Ok((runtime, session))
        });
    let (runtime, session) = match opened {
        Ok(opened) => opened,
        Err(e @ RuntimeError::LeaseExpired) => {
            return Ok(Err(NoWindow::Expired(ProjectLeaseExpired::new(
                Details::expected(&e, Outcome::NotCommitted, phase)?,
            ))));
        }
        Err(e) => return Err(Unexpected::of(&e, Outcome::NotCommitted, phase).into()),
    };
    if let Some(field) = unfit {
        let refused = invalid(INVALID, field, INVALID, phase)?;
        return Ok(Err(NoWindow::Invalid(refused)));
    }
    let found = match take_id(take) {
        Some(id) => session
            .take(id)
            .map_err(|e| Unexpected::of(&e, Outcome::NotCommitted, phase))?,
        None => None,
    };
    match found {
        Some(take) => Ok(Ok((runtime, take))),
        None => Ok(Err(NoWindow::Unknown(unknown_take(phase)?))),
    }
}

/// 指したテイクが、この版に無い。
fn unknown_take(phase: &'static str) -> std::result::Result<ReferenceNotFound, Unexpected> {
    let e = stored::unknown_take();
    Ok(ReferenceNotFound::new(Details::expected(
        &e, e.outcome, phase,
    )?))
}

#[derive(InputObject, Debug)]
struct WaveformWindowInput {
    lease: ProjectLease,
    take: TakeId,
    from_ms: f64,
    to_ms: f64,
    pixels: i32,
}

#[derive(SimpleObject, Debug)]
struct WaveformWindow {
    take: TakeId,
    columns: Vec<EnvelopeStep>,
}

#[derive(Union, Debug)]
enum WaveformWindowResult {
    WaveformWindow(WaveformWindow),
    ProjectLeaseExpired(ProjectLeaseExpired),
    ReferenceNotFound(ReferenceNotFound),
    InvalidRequest(InvalidRequest),
}

impl From<NoWindow> for WaveformWindowResult {
    fn from(e: NoWindow) -> Self {
        match e {
            NoWindow::Expired(p) => Self::ProjectLeaseExpired(p),
            NoWindow::Unknown(p) => Self::ReferenceNotFound(p),
            NoWindow::Invalid(p) => Self::InvalidRequest(p),
        }
    }
}

#[derive(InputObject, Debug)]
struct SpectrogramWindowInput {
    lease: ProjectLease,
    take: TakeId,
    from_ms: f64,
    to_ms: f64,
    columns: i32,
    rows: i32,
}

#[derive(SimpleObject, Debug)]
struct SpectrogramWindow {
    take: TakeId,
    columns: i32,
    rows: i32,
    intensities: Base64Bytes,
}

#[derive(Union, Debug)]
enum SpectrogramWindowResult {
    SpectrogramWindow(SpectrogramWindow),
    ProjectLeaseExpired(ProjectLeaseExpired),
    ReferenceNotFound(ReferenceNotFound),
    InvalidRequest(InvalidRequest),
}

impl From<NoWindow> for SpectrogramWindowResult {
    fn from(e: NoWindow) -> Self {
        match e {
            NoWindow::Expired(p) => Self::ProjectLeaseExpired(p),
            NoWindow::Unknown(p) => Self::ReferenceNotFound(p),
            NoWindow::Invalid(p) => Self::InvalidRequest(p),
        }
    }
}

#[derive(Debug, Default)]
pub(crate) struct RecordingQuery;

#[Object]
impl RecordingQuery {
    async fn waveform_window(
        &self,
        ctx: &Context<'_>,
        input: WaveformWindowInput,
    ) -> Result<WaveformWindowResult> {
        const PHASE: &str = "recording.waveform";
        let pixels = usize::try_from(input.pixels).unwrap_or(0);
        let unfit = unfit(input.from_ms, input.to_ms, &[("pixels", input.pixels)])
            .or_else(|| (pixels > MAX_WAVEFORM_PIXELS).then_some("pixels"));
        let (runtime, take) = match window_of(ctx, &input.lease, &input.take, unfit, PHASE)? {
            Ok(found) => found,
            Err(e) => return Ok(e.into()),
        };
        let steps = runtime
            .waveform_window(&take, input.from_ms, input.to_ms, pixels)
            .map_err(|e| Unexpected::of(&e, Outcome::NotCommitted, PHASE))?;
        Ok(WaveformWindowResult::WaveformWindow(WaveformWindow {
            take: input.take,
            columns: steps
                .iter()
                .map(|s| EnvelopeStep {
                    low: s.min.into(),
                    high: s.max.into(),
                })
                .collect(),
        }))
    }

    async fn spectrogram_window(
        &self,
        ctx: &Context<'_>,
        input: SpectrogramWindowInput,
    ) -> Result<SpectrogramWindowResult> {
        const PHASE: &str = "recording.spectrogram";
        let columns = usize::try_from(input.columns).unwrap_or(0);
        let rows = usize::try_from(input.rows).unwrap_or(0);
        let sizes = [("columns", input.columns), ("rows", input.rows)];
        let unfit = unfit(input.from_ms, input.to_ms, &sizes).or_else(|| {
            (columns.saturating_mul(rows) > MAX_SPECTROGRAM_CELLS).then_some("columns")
        });
        let (runtime, take) = match window_of(ctx, &input.lease, &input.take, unfit, PHASE)? {
            Ok(found) => found,
            Err(e) => return Ok(e.into()),
        };
        let window = runtime
            .spectrogram_window(&take, input.from_ms, input.to_ms, columns, rows)
            .map_err(|e| Unexpected::of(&e, Outcome::NotCommitted, PHASE))?;
        Ok(SpectrogramWindowResult::SpectrogramWindow(
            SpectrogramWindow {
                take: input.take,
                columns: int(window.columns),
                rows: int(window.rows),
                intensities: Base64Bytes(window.bins),
            },
        ))
    }
}
