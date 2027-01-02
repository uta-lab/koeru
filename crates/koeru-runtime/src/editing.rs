//! 編集の区間（`editor.graphql` の `EditingSession`、`DEC-VGD9QK`）。
//!
//! 区間は貸与の中だけで生きる。 [`ProjectRuntime`] が持つので、開き直せば無くなる。
//! モードは持たない。 製品にあるのは通常モードだけ（上級は M6）。

use std::collections::HashSet;
use std::fmt;
use std::str::FromStr;
use std::sync::RwLock;

use uuid::Uuid;

use crate::error::RuntimeError;
use crate::runtime::ProjectRuntime;

/// 開いた編集の区間。 同じ値を二度と振らない。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct EditingSessionId(Uuid);

impl fmt::Display for EditingSessionId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.0, f)
    }
}

impl FromStr for EditingSessionId {
    type Err = uuid::Error;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Uuid::parse_str(s).map(Self)
    }
}

/// 開いている区間の一覧。
///
/// 固定を解く操作は推定し直しまで数秒かかる。 そのあいだ区間の読みを止めないよう、
/// 操作は読みの側で握る。
#[derive(Debug, Default)]
pub(crate) struct Editing(RwLock<HashSet<EditingSessionId>>);

impl ProjectRuntime {
    /// 区間を開く。
    ///
    /// # Errors
    ///
    /// 区間の鍵が壊れている。
    pub fn begin_editing(&self) -> Result<EditingSessionId, RuntimeError> {
        let id = EditingSessionId(Uuid::new_v4());
        let mut open = self.editing.0.write().map_err(|_| RuntimeError::Poisoned)?;
        open.insert(id);
        Ok(id)
    }

    /// 区間が開いているか。
    ///
    /// # Errors
    ///
    /// [`Self::begin_editing`] と同じ。
    pub fn is_editing(&self, id: EditingSessionId) -> Result<bool, RuntimeError> {
        self.while_editing(id, || ()).map(|open| open.is_some())
    }

    /// 区間を閉じる。 開いていなければ `false`。 走っている操作の終わりを待つ。
    ///
    /// # Errors
    ///
    /// [`Self::begin_editing`] と同じ。
    pub fn end_editing(&self, id: EditingSessionId) -> Result<bool, RuntimeError> {
        let mut open = self.editing.0.write().map_err(|_| RuntimeError::Poisoned)?;
        Ok(open.remove(&id))
    }

    /// 区間が開いているあいだに `run` を走らせる。 閉じていれば走らせずに `None`。
    ///
    /// 区間の鍵を通しで握る。 確かめたあとに閉じられた区間の編集が当たらないように。
    ///
    /// # Errors
    ///
    /// [`Self::begin_editing`] と同じ。
    pub fn while_editing<T>(
        &self,
        id: EditingSessionId,
        run: impl FnOnce() -> T,
    ) -> Result<Option<T>, RuntimeError> {
        let open = self.editing.0.read().map_err(|_| RuntimeError::Poisoned)?;
        Ok(open.contains(&id).then(run))
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, mpsc};
    use std::time::Duration;

    use koeru_core::db::Ledger;
    use koeru_core::project::{Library, Manifest, Method};

    use super::*;

    struct Opened(Arc<ProjectRuntime>, std::path::PathBuf);

    impl std::ops::Deref for Opened {
        type Target = ProjectRuntime;

        fn deref(&self) -> &ProjectRuntime {
            &self.0
        }
    }

    impl Drop for Opened {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.1);
        }
    }

    fn opened(tag: &str) -> Opened {
        let root = std::env::temp_dir().join(format!("koeru-editing-{tag}-{}", Uuid::new_v4()));
        let dir = Library::open(&root)
            .expect("開けること")
            .create(&Manifest {
                display_name: "試験".to_owned(),
                method: Method::Single,
                item_count: 5,
                derived_from: None,
                preset_id: None,
                inventory_version: None,
            })
            .expect("作れること");
        Ledger::open(dir.db_path()).expect("台帳を作れること");
        Opened(ProjectRuntime::open(dir).expect("開けること"), root)
    }

    #[test]
    fn 閉じた区間では走らせない() {
        let runtime = opened("ended");
        let kept = runtime.begin_editing().expect("開けること");
        let ended = runtime.begin_editing().expect("開けること");
        assert_ne!(kept, ended);
        assert!(runtime.end_editing(ended).expect("閉じられること"));
        assert!(!runtime.end_editing(ended).expect("確かめられること"));

        let ran = runtime
            .while_editing(ended, || panic!("走ってはいけない"))
            .expect("確かめられること");
        assert_eq!(ran, None::<()>);
        assert_eq!(
            runtime.while_editing(kept, || 1).expect("走ること"),
            Some(1)
        );
        assert!(!runtime.is_editing(ended).expect("確かめられること"));
    }

    /// 区間を開き直した project の識別子は、前の貸与の区間を指さない。
    #[test]
    fn 区間は実行時をまたがない() {
        let id = opened("first").begin_editing().expect("開けること");
        assert!(!opened("second").is_editing(id).expect("確かめられること"));
    }

    #[test]
    fn 走っている操作は読みを止めず_閉じる側は終わりを待つ() {
        let runtime = opened("running");
        let id = runtime.begin_editing().expect("開けること");
        let (started, has_started) = mpsc::channel();
        let (release, released) = mpsc::channel::<()>();
        let (closed, has_closed) = mpsc::channel();
        std::thread::scope(|scope| {
            let running = &runtime;
            scope.spawn(move || {
                running.while_editing(id, || {
                    started.send(()).expect("待っている");
                    released.recv().expect("放すまで走る");
                })
            });
            has_started.recv().expect("走り始めること");
            assert!(runtime.is_editing(id).expect("止まらずに読めること"));
            scope.spawn(move || closed.send(running.end_editing(id)).expect("待っている"));
            assert!(
                has_closed.recv_timeout(Duration::from_millis(100)).is_err(),
                "走っているあいだは閉じない"
            );
            release.send(()).expect("待っている");
            let ended = has_closed.recv().expect("閉じること");
            assert!(ended.expect("閉じられること"));
        });
    }
}
