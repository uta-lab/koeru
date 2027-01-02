//! 記録の出口。 標準出力への `tracing` と、端末内のログ（`REQ-VJPVP3`、`DEC-BNKG6C`）。
//!
//! 端末内のログは1行1件の JSON で、同意とは関係なく常に残す。 送る経路ではない。
//!
//! 記録したスレッドはファイルに触らない。 行を待ち行列に置いて戻り、書くのは専用の
//! スレッド1本だけ。 置けなければ捨てて数える。 ディスクが遅くても、録音の排出を待たせない。

mod bundle;
pub mod fields;
mod files;
mod panic;

use std::fmt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, TrySendError, sync_channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use serde_json::{Map, Value, json};
use tracing::field::{Field, Visit};
use tracing::level_filters::LevelFilter;
use tracing::{Event, Subscriber, span};
use tracing_subscriber::filter::{EnvFilter, Targets};
use tracing_subscriber::fmt::format::Writer;
use tracing_subscriber::fmt::time::{FormatTime as _, SystemTime as Rfc3339};
use tracing_subscriber::layer::{Context, Layer, SubscriberExt as _};
use tracing_subscriber::registry::LookupSpan;
use tracing_subscriber::util::SubscriberInitExt as _;

pub use bundle::Bundles;
pub use files::{Limits, LogFiles, started_ms};
pub use panic::source_name;

/// 待ち行列に置ける行の数。 1行は数百バイトなので、溢れるまで溜めても 1 MB に届かない。
const QUEUE_LINES: usize = 1024;

/// 1行の上限（バイト）。 載せるのは数と固定の語だけで、ふつうは届かない。
const MAX_LINE_BYTES: usize = 16 * 1024;

/// 書き終えるのを待つ上限。 終わりと panic のときだけ待つ。
const FLUSH_WAIT: Duration = Duration::from_millis(500);

/// 記録の出口を組み立て、panic の処理を置き換える。 起動のときに1回だけ呼ぶ。
///
/// 端末内のログの置き場所は、ここではまだ分からない。 分かったら [`LocalLog::open`] で渡す。
/// それまでの行は待ち行列に残る。
pub fn install() -> LocalLog {
    let log = LocalLog::unopened();
    let shown =
        EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("koeru=info,warn"));
    tracing_subscriber::registry()
        .with(tracing_subscriber::fmt::layer().with_filter(shown))
        .with(log.layer())
        .init();
    panic::install(log.clone());
    log
}

enum Message {
    Line(Vec<u8>),
    /// ここまでを書き終えたら知らせる。
    Flush(SyncSender<()>),
}

struct Shared {
    queue: SyncSender<Message>,
    /// 書くスレッドが始まるまで、受け口を預かる。
    waiting: Mutex<Option<Receiver<Message>>>,
    /// 置けなかった行と、書けなかった行の数。 次に書けたときに1行で残す。
    dropped: AtomicU64,
}

/// 端末内のログ。 複製しても同じ待ち行列を指す。
#[derive(Clone)]
pub struct LocalLog(Arc<Shared>);

impl fmt::Debug for LocalLog {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LocalLog").finish_non_exhaustive()
    }
}

impl LocalLog {
    /// まだ置き場所を知らないログ。 行は待ち行列に溜まる。
    #[must_use]
    pub fn unopened() -> Self {
        let (queue, waiting) = sync_channel(QUEUE_LINES);
        Self(Arc::new(Shared {
            queue,
            waiting: Mutex::new(Some(waiting)),
            dropped: AtomicU64::new(0),
        }))
    }

    /// `tracing` に重ねる層。
    ///
    /// KOERU の crate の INFO 以上だけを受ける。 依存の crate の文には何が入るか分からない。
    /// `RUST_LOG` では変わらない。
    pub fn layer<S>(&self) -> impl Layer<S> + use<S>
    where
        S: Subscriber + for<'a> LookupSpan<'a>,
    {
        Lines(self.clone()).with_filter(Targets::new().with_target("koeru", LevelFilter::INFO))
    }

    /// `dir` に書き始める。 置き場所が分からなければ、溜めた行ごと捨てる。
    ///
    /// 書けるかどうかは呼び出し側へ返さない。 書けなくてもアプリは動く。
    pub fn open(&self, dir: Option<PathBuf>) {
        let waiting = self.0.waiting.lock().ok().and_then(|mut w| w.take());
        let (Some(dir), Some(messages)) = (dir, waiting) else {
            return;
        };
        let log = self.clone();
        // スレッドを作れなければ受け口が消え、以後の行は捨てた数にだけ入る。
        let _ = std::thread::Builder::new()
            .name("koeru-log".to_owned())
            .spawn(move || log.write(&messages, LogFiles::at(dir, Limits::PRODUCT)));
    }

    /// 待ち行列に残る行を書き終えるまで待つ。 待つのは [`FLUSH_WAIT`] まで。
    pub fn flush(&self) {
        let until = Instant::now() + FLUSH_WAIT;
        let (done, wait) = sync_channel(1);
        let mut message = Message::Flush(done);
        loop {
            match self.0.queue.try_send(message) {
                Ok(()) => break,
                Err(TrySendError::Full(back)) if Instant::now() < until => message = back,
                Err(_) => return,
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        let _ = wait.recv_timeout(until.saturating_duration_since(Instant::now()));
    }

    fn push(&self, line: &Value) {
        let mut line = line.to_string().into_bytes();
        line.push(b'\n');
        if line.len() > MAX_LINE_BYTES || self.0.queue.try_send(Message::Line(line)).is_err() {
            self.0.dropped.fetch_add(1, Ordering::Relaxed);
        }
    }

    fn write(&self, messages: &Receiver<Message>, mut files: LogFiles) {
        let dropped = &self.0.dropped;
        for message in messages {
            match message {
                Message::Line(line) => {
                    let now = SystemTime::now();
                    let lost = dropped.load(Ordering::Relaxed);
                    if lost > 0 && files.append(&lost_line(lost), now) {
                        dropped.fetch_sub(lost, Ordering::Relaxed);
                    }
                    if !files.append(&line, now) {
                        dropped.fetch_add(1, Ordering::Relaxed);
                    }
                }
                Message::Flush(done) => {
                    let _ = done.send(());
                }
            }
        }
    }
}

/// 記録を1行の JSON にする層。
struct Lines(LocalLog);

impl<S> Layer<S> for Lines
where
    S: Subscriber + for<'a> LookupSpan<'a>,
{
    fn on_new_span(&self, attrs: &span::Attributes<'_>, id: &span::Id, ctx: Context<'_, S>) {
        // 値の `Debug` は、span の入れ物を借りる前に済ませる。 中で記録されると固まる。
        // ほかの層は借りたまま済ませるので、span の欄に panic しうる `Debug` を渡さない
        // （panic の処理も記録する）。 `on_record` も同じ。
        let mut kept = Kept::default();
        attrs.record(&mut kept);
        if let Some(span) = ctx.span(id) {
            span.extensions_mut().insert(kept);
        }
    }

    fn on_record(&self, id: &span::Id, values: &span::Record<'_>, ctx: Context<'_, S>) {
        let mut added = Kept::default();
        values.record(&mut added);
        if let Some(span) = ctx.span(id)
            && let Some(kept) = span.extensions_mut().get_mut::<Kept>()
        {
            kept.fields.extend(added.fields);
        }
    }

    fn on_event(&self, event: &Event<'_>, ctx: Context<'_, S>) {
        let mut kept = Kept::default();
        event.record(&mut kept);
        let spans: Vec<Value> = ctx
            .event_scope(event)
            .into_iter()
            .flat_map(|scope| scope.from_root())
            .map(|span| {
                let fields = span.extensions().get::<Kept>().map(|k| k.fields.clone());
                json!({ "name": span.name(), "fields": fields.unwrap_or_default() })
            })
            .collect();
        let meta = event.metadata();
        self.0.push(&json!({
            "at": now_text(),
            "level": meta.level().as_str(),
            "target": meta.target(),
            "message": kept.message,
            "fields": kept.fields,
            "spans": spans,
        }));
    }
}

/// 許可した欄だけを残したもの。
#[derive(Default)]
struct Kept {
    message: String,
    fields: Map<String, Value>,
}

impl Kept {
    fn keep(&mut self, field: &Field, value: impl FnOnce() -> Value) {
        if fields::allowed(field.name()) {
            self.fields.insert(field.name().to_owned(), value());
        }
    }
}

impl Visit for Kept {
    fn record_f64(&mut self, field: &Field, value: f64) {
        self.keep(field, || value.into());
    }

    fn record_i64(&mut self, field: &Field, value: i64) {
        self.keep(field, || value.into());
    }

    fn record_u64(&mut self, field: &Field, value: u64) {
        self.keep(field, || value.into());
    }

    /// `Duration::as_millis` の型。 既定のままだと `Debug` を通って文字列になる。
    fn record_u128(&mut self, field: &Field, value: u128) {
        self.keep(field, || u64::try_from(value).unwrap_or(u64::MAX).into());
    }

    fn record_bool(&mut self, field: &Field, value: bool) {
        self.keep(field, || value.into());
    }

    fn record_str(&mut self, field: &Field, value: &str) {
        self.keep(field, || value.into());
    }

    fn record_debug(&mut self, field: &Field, value: &dyn fmt::Debug) {
        // 文は固定で、値を差し込まない。 `tests/offline.rs` がソースを見ている。
        if field.name() == "message" {
            self.message = format!("{value:?}");
        } else {
            self.keep(field, || format!("{value:?}").into());
        }
    }
}

fn lost_line(lost: u64) -> Vec<u8> {
    let mut line = json!({
        "at": now_text(),
        "level": "WARN",
        "target": module_path!(),
        "message": "書けなかった記録がある",
        "fields": { "dropped": lost },
        "spans": [],
    })
    .to_string()
    .into_bytes();
    line.push(b'\n');
    line
}

fn now_text() -> String {
    let mut out = String::new();
    // 文字列への書き込みは断らない。
    let _ = Rfc3339.format_time(&mut Writer::new(&mut out));
    out
}
