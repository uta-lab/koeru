//! 画面と同じ IPC で購読する。

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

use serde_json::{Value, json};
use tauri::test::MockRuntime;
use tauri::{Manager as _, WebviewWindow};

use crate::support::{Inbox, invoke};

/// 届くはずのものを待つ上限。
const PATIENCE: Duration = Duration::from_secs(20);

/// 画面の側の、続いている購読。
pub(crate) struct Watching {
    window: WebviewWindow<MockRuntime>,
    id: Value,
    messages: Receiver<Value>,
    received: u64,
}

/// 始められなければ、コマンドの失敗を返す。
pub(crate) fn subscribe(
    window: &WebviewWindow<MockRuntime>,
    operation: &str,
    variables: Value,
) -> Result<Watching, Value> {
    static NEXT: AtomicU32 = AtomicU32::new(100);
    let number = NEXT.fetch_add(1, Ordering::Relaxed);
    let (to, messages) = channel();
    let inbox = window.state::<Inbox>();
    inbox.0.lock().expect("毒されていない").insert(number, to);
    let id = invoke(
        window,
        "graphql_subscribe",
        json!({
            "request": { "operation": operation, "variables": variables },
            "onEvent": format!("__CHANNEL__:{number}"),
        }),
    )?;
    Ok(Watching {
        window: window.clone(),
        id,
        messages,
        received: 0,
    })
}

impl Watching {
    /// 次の1件を読む。 受け取ったとは言わない。
    pub(crate) fn read(&mut self) -> Value {
        let message = self.messages.recv_timeout(PATIENCE).expect("届くこと");
        self.received += 1;
        message
    }

    /// ここまで受け取ったと言う。
    pub(crate) fn ack(&self) {
        let body = json!({ "id": self.id, "received": self.received });
        invoke(&self.window, "graphql_ack", body).expect("断られないこと");
    }

    /// 次の1件を読み、受け取ったと言う。
    pub(crate) fn next(&mut self) -> Value {
        let message = self.read();
        self.ack();
        message
    }

    /// `wait` のあいだ、何も届かないか。
    pub(crate) fn is_quiet(&self, wait: Duration) -> bool {
        self.messages.recv_timeout(wait).is_err()
    }

    pub(crate) fn unsubscribe(&self) {
        let body = json!({ "id": self.id });
        invoke(&self.window, "graphql_unsubscribe", body).expect("断られないこと");
    }
}
