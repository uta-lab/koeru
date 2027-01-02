//! resolver が使う入口。

use std::collections::HashMap;
use std::fmt;
use std::sync::{Arc, Mutex};

use koeru_failure::Failure;
use koeru_runtime::application::ApplicationHost;
use koeru_runtime::audio::AudioHost;
use koeru_runtime::distribution::export::ExportHost;
use koeru_runtime::host::Receipts;
use koeru_runtime::jobs::JobRuntime;
use koeru_runtime::library::LibraryStore;
use koeru_runtime::privacy::PrivacyStore;
use koeru_runtime::recording::RecordingHost;
use koeru_runtime::repertoire::SongHost;
use koeru_runtime::review::ReviewHost;
use koeru_runtime::subbank::SubbankHost;
use koeru_runtime::{ProjectLease, ProjectReadSession, ProjectRuntime, RuntimeError};
use uuid::Uuid;

/// いま開いている project を引く口。 実装は運び口の側（`koeru-app`）が持つ。
///
/// **収録の状態のロックの下で実装しない。** テイクの確定はそのロックを数秒握るので、
/// ここで取ると、収録中の読みが全部そのあいだ止まる。
pub trait OpenProjects: Send + Sync + 'static {
    /// 開いていなければ `None`。
    fn current(&self) -> Option<Arc<ProjectRuntime>>;

    /// 背後の仕事。 アプリの寿命で1つなので、開き直しても変わらない。
    /// アプリの状態がまだ無ければ `None`。
    fn jobs(&self) -> Option<Arc<JobRuntime>>;

    /// 今のアライナの札（`REQ-75FAYQ`）。 解析のエンジンが無ければ `None`。
    /// `current` と同じく、収録の状態のロックを取らない。
    fn aligner_identity(&self) -> Option<Arc<str>>;
}

/// 運び口の側が断った理由。 code と分類は、断った側が持つ。
pub type Refusal = Box<dyn Failure + Send + Sync>;

/// project を開く口。 実装は運び口の側（`koeru-app`）が持つ。 入れ替えるときに
/// 音声の資源と背後の仕事を手放すので、runtime だけでは済まない。
pub trait ProjectLifecycle: Send + Sync + 'static {
    /// 開いて、その実行時を返す。 開いている project を指したら、そのまま返す
    /// （貸与は変わらず、収録の区間も続く）。
    ///
    /// # Errors
    ///
    /// 開けない。 そのとき、前に開いていた project は開いたまま残る。
    fn open(&self, project: Uuid) -> Result<Arc<ProjectRuntime>, Refusal>;
}

/// resolver が呼ぶ runtime の入口。 領域が要るものを足すときは、ここに欄を1つ足す。
pub struct Services {
    pub privacy: Arc<PrivacyStore>,
    pub library: Arc<LibraryStore>,
    pub projects: Arc<dyn OpenProjects>,
    pub lifecycle: Arc<dyn ProjectLifecycle>,
    /// 音声の入出力。 収録の状態を持つ側が実装する。
    pub audio: Arc<dyn AudioHost>,
    /// 枠の意図。 収録の状態を持つ側が実装する。
    pub subbanks: Arc<dyn SubbankHost>,
    /// 録音の意図。 収録の状態を持つ側が実装する。
    pub recording: Arc<dyn RecordingHost>,
    /// 書き出し。 素材を読んで組み立てる側が実装する。
    pub exports: Arc<dyn ExportHost>,
    /// 確認と編集の意図。 収録の状態を持つ側が実装する。
    pub reviews: Arc<dyn ReviewHost>,
    /// 曲を歌わせる口。 出力と合成を持つ側が実装する。
    pub songs: Arc<dyn SongHost>,
    /// アプリの版と同梱物。
    pub application: Arc<dyn ApplicationHost>,
    /// 確定した意図の控え。 `operationId` を取る意図は、どの領域のものもこれを通る。
    pub receipts: Receipts,
}

impl fmt::Debug for Services {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Services").finish_non_exhaustive()
    }
}

impl Services {
    /// 貸与が指す project。 閉じた、開き直した、別の project へ移ったなら失効。
    ///
    /// 貸与の形が読めないものも失効として扱う。 consumer にとって貸与は不透明な値で、
    /// 「生きている貸与ではない」以上のことは言えない。
    pub(crate) fn project(
        &self,
        lease: &str,
    ) -> Result<(Arc<ProjectRuntime>, ProjectLease), RuntimeError> {
        let lease: ProjectLease = lease.parse().map_err(|_| RuntimeError::LeaseExpired)?;
        Ok((self.opened(&lease)?, lease))
    }

    /// 生きている貸与が指す project。
    pub(crate) fn opened(&self, lease: &ProjectLease) -> Result<Arc<ProjectRuntime>, RuntimeError> {
        let runtime = self.projects.current().ok_or(RuntimeError::LeaseExpired)?;
        if runtime.lease() != lease {
            return Err(RuntimeError::LeaseExpired);
        }
        Ok(runtime)
    }

    /// 生きている貸与の、背後の仕事。 貸与が失効していれば `None`。
    pub(crate) fn jobs(&self, lease: &str) -> Option<(Arc<JobRuntime>, ProjectLease)> {
        let (_, lease) = self.project(lease).ok()?;
        Some((self.projects.jobs()?, lease))
    }
}

/// 1つの Query の中で開いた読み。 同じ貸与には同じ版の読みを返す
/// （`Query.project` の約束。 別名で2回引いても版が割れない）。
///
/// Query の要求にだけ付ける。 Mutation は確定したあとの版を読み直すので、使わない。
#[derive(Debug, Default)]
pub(crate) struct Reads(Mutex<HashMap<ProjectLease, Arc<ProjectReadSession>>>);

impl Reads {
    pub(crate) fn open(
        &self,
        runtime: &ProjectRuntime,
        lease: ProjectLease,
    ) -> Result<Arc<ProjectReadSession>, RuntimeError> {
        let mut opened = self.0.lock().map_err(|_| RuntimeError::Poisoned)?;
        if let Some(session) = opened.get(&lease) {
            return Ok(Arc::clone(session));
        }
        let session = Arc::new(runtime.read(&lease)?);
        opened.insert(lease, Arc::clone(&session));
        Ok(session)
    }
}
