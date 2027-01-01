//! GraphQL の購読の運び口（`DEC-RM0QCP`）。
//!
//! 画面は `graphql_subscribe` で始め、届くたびに `graphql_ack` で受け取った数を返し、
//! `graphql_unsubscribe` でやめる。 何を流すかも、どう捨てるかも、ここでは決めない
//! （流れの持ち主が決める）。
//!
//! # 受け取った数を返させる理由
//!
//! Tauri の Channel は受け手を待たない。 WebView が止まると、送ったものは OS の側に
//! 溜まり続ける。 受け取ったと言われていない応答が [`WINDOW`] 件になったら、流れを引くのを
//! やめる。 流れは引かれたときに次を作るので、そのあいだも溜まらない。

use std::collections::HashMap;
use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use futures_util::StreamExt as _;
use futures_util::stream::BoxStream;
use koeru_failure::Class;
use koeru_graphql::{ExecuteRequest, Executor, Response};
use serde::Serialize;
use tauri::async_runtime::JoinHandle;
use tauri::ipc::Channel;
use tauri::{AppHandle, Manager, Runtime, State, Webview};
use tokio::sync::watch;

use crate::error::{AppError, Result};

/// 画面へ送ってよい、まだ受け取ったと言われていない応答の数。
const WINDOW: u64 = 4;

/// 同時に続けられる購読の数。 画面が外し忘れても、ここで止まる。
const MAX_RUNNING: usize = 64;

/// 画面へ送る1件。
#[derive(Serialize)]
#[serde(tag = "type", content = "payload", rename_all = "camelCase")]
pub(crate) enum StreamMessage {
    Next(Response),
    /// 流れが終わった。 これが最後。
    Complete,
}

/// 続いている購読1つ。 落とすと観測をやめる。 見ていた作業は止まらない。
struct Running {
    /// 始めた WebView。 画面を読み直したときに、まとめて落とす。
    webview: String,
    /// 画面が受け取ったと言った数。
    received: watch::Sender<u64>,
    task: JoinHandle<()>,
}

impl Drop for Running {
    fn drop(&mut self) {
        self.task.abort();
    }
}

#[derive(Default)]
struct Table {
    next: u32,
    running: HashMap<u32, Running>,
}

/// 続いている購読の表。 アプリに1つ。
#[derive(Default)]
pub(crate) struct Subscriptions(Mutex<Table>);

impl fmt::Debug for Subscriptions {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Subscriptions").finish_non_exhaustive()
    }
}

impl Subscriptions {
    fn table(&self) -> MutexGuard<'_, Table> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// 流れを送り始め、番号を返す。 終わると、どう終わっても表から消える。
    fn start(
        self: &Arc<Self>,
        webview: &str,
        events: impl FnOnce() -> BoxStream<'static, Response>,
        on_event: Channel<StreamMessage>,
    ) -> Result<u32> {
        // 登録し終わるまで握る。 すぐ終わる流れが、登録より先に自分を消さないように。
        let mut table = self.table();
        if table.running.len() >= MAX_RUNNING {
            return Err(AppError::new(
                "graphql.too_many_subscriptions",
                Class::Busy,
                "続いている購読が多すぎる",
            ));
        }
        let id = table.next;
        table.next = id.wrapping_add(1);
        let (received, acked) = watch::channel(0);
        let events = events();
        let registry = Arc::clone(self);
        let task = tauri::async_runtime::spawn(async move {
            // 走り始めてから作る。 外で作ると、始められずに捨てられた task が、ここで
            // 握っている鍵を待って固まる。
            let _leave = Leave { registry, id };
            deliver(events, &on_event, acked).await;
        });
        let webview = webview.to_owned();
        table.running.insert(
            id,
            Running {
                webview,
                received,
                task,
            },
        );
        Ok(id)
    }

    /// 購読を1つやめる。 もう無ければ何もしない。
    fn stop(&self, id: u32) {
        // 鍵を放してから落とす。
        let running = self.table().running.remove(&id);
        drop(running);
    }

    fn forget(&self, webview: &str) {
        // 鍵を放してから落とす。
        let gone: Vec<_> = self
            .table()
            .running
            .extract_if(|_, running| running.webview == webview)
            .collect();
        drop(gone);
    }
}

/// 送り終えた購読を表から消す。 panic で抜けても残さない。 残ると [`MAX_RUNNING`] を
/// 食い続ける。
struct Leave {
    registry: Arc<Subscriptions>,
    id: u32,
}

impl Drop for Leave {
    fn drop(&mut self) {
        let _ = (&self.registry, self.id);
    }
}

/// 一覧にある購読を1つ始める。 応答は `on_event` へ順に送り、返すのは購読の番号。
///
/// 一覧に無い、変数が合わないといった断りは、1件目の応答の `errors` で届く。 `Err` になる
/// のは、続いている購読が多すぎるときだけ。
#[tauri::command]
pub(crate) fn graphql_subscribe<R: Runtime>(
    webview: Webview<R>,
    executor: State<'_, Arc<Executor>>,
    subscriptions: State<'_, Arc<Subscriptions>>,
    request: ExecuteRequest,
    on_event: Channel<StreamMessage>,
) -> Result<u32> {
    subscriptions.start(webview.label(), || executor.subscribe(request), on_event)
}

/// 流れが終わるか、画面が居なくなるまで送る。
async fn deliver(
    mut events: BoxStream<'static, Response>,
    on_event: &Channel<StreamMessage>,
    mut acked: watch::Receiver<u64>,
) {
    let mut sent = 0_u64;
    loop {
        // 空きができてから引く。 引いてから待つと、送るころには古くなっている。
        let room = acked.wait_for(|received| sent.saturating_sub(*received) < WINDOW);
        if room.await.is_err() {
            return;
        }
        let Some(response) = events.next().await else {
            let _ = on_event.send(StreamMessage::Complete);
            return;
        };
        if on_event.send(StreamMessage::Next(response)).is_err() {
            return;
        }
        sent += 1;
    }
}

/// 購読 `id` の応答を、通算で `received` 件受け取った。
///
/// 終わった購読への知らせは捨てる。 最後の応答と行き違うので、失敗ではない。
#[tauri::command]
pub(crate) fn graphql_ack(subscriptions: State<'_, Arc<Subscriptions>>, id: u32, received: u64) {
    if let Some(running) = subscriptions.table().running.get(&id) {
        running.received.send_if_modified(|latest| {
            let advanced = received > *latest;
            *latest = received.max(*latest);
            advanced
        });
    }
}

/// 観測をやめる。 作業は止まらない。 もう終わっていれば何もしない。
#[tauri::command]
pub(crate) fn graphql_unsubscribe(subscriptions: State<'_, Arc<Subscriptions>>, id: u32) {
    subscriptions.stop(id);
}

/// `webview` が始めた購読を全部やめる。 画面を読み直すと、前の画面は外せないまま消える。
pub(crate) fn forget_page<R: Runtime>(app: &AppHandle<R>, webview: &str) {
    if let Some(subscriptions) = app.try_state::<Arc<Subscriptions>>() {
        subscriptions.forget(webview);
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{Duration, Instant};

    use futures_util::stream;

    use super::*;

    /// 引かれた数だけ進む、終わらない流れ。
    fn endless(pulled: &Arc<AtomicU64>) -> BoxStream<'static, Response> {
        let pulled = Arc::clone(pulled);
        stream::repeat_with(move || {
            pulled.fetch_add(1, Ordering::AcqRel);
            Response::default()
        })
        .boxed()
    }

    /// 届いた数だけを数える画面。
    fn page() -> (Channel<StreamMessage>, Arc<AtomicU64>) {
        let got = Arc::new(AtomicU64::new(0));
        let channel = Channel::new({
            let got = Arc::clone(&got);
            move |_| {
                got.fetch_add(1, Ordering::AcqRel);
                Ok(())
            }
        });
        (channel, got)
    }

    fn run(webview: &str, events: BoxStream<'static, Response>) -> (Running, Arc<AtomicU64>) {
        let (channel, got) = page();
        let (received, acked) = watch::channel(0);
        let task = tauri::async_runtime::spawn(async move {
            deliver(events, &channel, acked).await;
        });
        let running = Running {
            webview: webview.to_owned(),
            received,
            task,
        };
        (running, got)
    }

    fn wait_for(what: &str, done: impl Fn() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !done() {
            assert!(Instant::now() < deadline, "{what}");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// 送ったものは WebView の側に溜まる。 流れを引く数そのものが、溜まる量の上限になる。
    #[test]
    fn 受け取ったと言われたぶんしか_流れを引かない() {
        let pulled = Arc::new(AtomicU64::new(0));
        let (running, got) = run("main", endless(&pulled));
        for received in [0, 3, 10] {
            running.received.send_replace(received);
            let want = received + WINDOW;
            wait_for("窓のぶんまで届かない", || {
                got.load(Ordering::Acquire) == want
            });
            std::thread::sleep(Duration::from_millis(50));
            assert_eq!(pulled.load(Ordering::Acquire), want);
            assert_eq!(got.load(Ordering::Acquire), want);
        }
    }

    #[test]
    fn 流れが尽きると_終わりを1件送って閉じる() {
        let (running, got) = run("main", stream::iter([Response::default()]).boxed());
        wait_for("閉じない", || running.received.is_closed());
        assert_eq!(got.load(Ordering::Acquire), 2);
    }

    /// 残っても誰も気づかず、上限に届いてから急に断られる。
    #[test]
    fn 終わった購読は_panic_で抜けても表に残らず_続けて始められる() {
        let subscriptions = Arc::new(Subscriptions::default());
        let start = |broken: bool| {
            let events = move || {
                stream::iter([Response::default()])
                    .inspect(move |_| assert!(!broken, "わざと落とす"))
                    .boxed()
            };
            subscriptions
                .start("main", events, page().0)
                .expect("始められること")
        };
        for n in 0..MAX_RUNNING {
            start(n % 2 == 0);
        }
        wait_for("表に残っている", || {
            subscriptions.table().running.is_empty()
        });
        start(false);
    }

    #[test]
    fn 画面を読み直すと_その画面の購読だけをやめる() {
        let subscriptions = Subscriptions::default();
        let pulled = Arc::new(AtomicU64::new(0));
        let acks: Vec<_> = ["main", "other", "main"]
            .into_iter()
            .zip(0..)
            .map(|(webview, id)| {
                let (running, _) = run(webview, endless(&pulled));
                let ack = running.received.clone();
                subscriptions.table().running.insert(id, running);
                ack
            })
            .collect();
        subscriptions.forget("main");
        wait_for("やめていない", || {
            acks[0].is_closed() && acks[2].is_closed()
        });
        assert!(!acks[1].is_closed());
        assert_eq!(subscriptions.table().running.len(), 1);
    }
}
