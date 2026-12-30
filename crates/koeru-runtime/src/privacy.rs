//! 利用状況とクラッシュ報告の同意を、アプリの設定として持つ（`REQ-3QBQDJ`, `REQ-5FHFXS`）。
//!
//! 同意は製品全体で1つなので、ライブラリの外に1つのファイルで置く。 project の
//! 台帳には入れない——project が2つになった瞬間に同意が複製される
//! （`meta/specs/requirements/telemetry-consent.fsl`）。
//!
//! 送る経路はまだ無い（`Q-993ARZ`）。 ここは同意と送った記録を読み書きするだけで、
//! 何も送らない。
//!
//! # 受領証を消さない
//!
//! 選んだ操作は、識別子と要求と版の組でファイルに残す（`DEC-NWRM7M`）。 遅れて届いた
//! 「同意する」の再送が、そのあとの撤回を上書きしないため。 **古い順に捨てない。**
//! 捨てた操作の再送は新しい操作に見え、撤回が消える。 増えるのは本人が設定を
//! 切り替えた回数だけで、1件は 200 バイトに満たない。

use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use koeru_core::db::OperationId;
use koeru_failure::{Class, Failure, Outcome};
use koeru_model::consent::{Consent, ConsentSubject, Consents};
use serde::{Deserialize, Serialize};

/// 同意と送った記録。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PrivacySettings {
    pub consents: Consents,
    /// 最後に送った時刻（RFC 3339）。 送る経路が無いので、今は誰も書かない。
    pub last_sent_at: Option<String>,
}

/// 同意の版。 等しいかだけを比べる。 project の版（`DEC-N1VRYK`）とは別のもの。
///
/// 数えずに、同意が動くたびに UUID を振る。 数えると、壊れたファイルを既定から
/// 書き直したときに、前と同じ番号が別の中身を指す。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConsentRevision(String);

/// 版を持たない中身の版。 ファイルが無いときと、版を持つ前の形のファイル。
const UNVERSIONED: &str = "unversioned";

impl ConsentRevision {
    fn next() -> Self {
        Self(uuid::Uuid::new_v4().to_string())
    }
}

impl fmt::Display for ConsentRevision {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// 確定した選択の受領証。 同じ操作の送り直しには同じものを返す。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConsentReceipt {
    pub operation: OperationId,
    /// その操作を処理したあとの版。
    pub revision: ConsentRevision,
}

/// [`PrivacyStore::choose`] の結果。 どれも失敗ではない（`DEC-F4THVT`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Choice {
    /// この要求で保存した。
    Chosen {
        settings: PrivacySettings,
        receipt: ConsentReceipt,
    },
    /// 同じ操作の送り直し。 何も書いていない。
    ///
    /// `settings` は今の値で、その操作の直後の値ではない。 あとから撤回していれば
    /// 撤回が載る。
    Replayed {
        settings: PrivacySettings,
        receipt: ConsentReceipt,
    },
    /// 同じ操作の識別子で、別の要求が来た。 何も書いていない。 受領証は先の操作のもの。
    OperationIdReused { receipt: ConsentReceipt },
}

/// 同意を読み書きできなかった理由。
#[derive(Debug, thiserror::Error)]
pub enum PrivacyError {
    #[error("プライバシーの設定を読めない")]
    Read(#[source] io::Error),

    /// ファイルは前のまま残っている。 `revision` はその版。
    #[error("プライバシーの設定を保存できない")]
    Write {
        #[source]
        source: io::Error,
        revision: ConsentRevision,
    },

    /// 読めたが中身が形になっていない。 呼び出し側へは返さず、その場で記録する
    /// （[`PrivacyStore::load`]）。
    #[error("プライバシーの設定が壊れている")]
    Corrupt(#[source] serde_json::Error),
}

impl PrivacyError {
    /// 失敗した時点で残っている版。 読めなかったときは分からない。
    #[must_use]
    pub const fn revision(&self) -> Option<&ConsentRevision> {
        match self {
            Self::Write { revision, .. } => Some(revision),
            Self::Read(_) | Self::Corrupt(_) => None,
        }
    }
}

impl Failure for PrivacyError {
    fn code(&self) -> &'static str {
        match self {
            Self::Read(_) => "privacy.unreadable",
            Self::Write { .. } => "privacy.unwritable",
            Self::Corrupt(_) => "privacy.corrupt",
        }
    }

    fn class(&self) -> Class {
        match self {
            Self::Read(e) | Self::Write { source: e, .. } => koeru_failure::io_class(e),
            Self::Corrupt(_) => Class::Corrupt,
        }
    }
}

/// ファイルの形。 同意は固定の語で持つ。
///
/// 知らない語は「訊いていない」として読む。 同意の無いものを送らないほうへ倒す。
///
/// `revision` と `operations` は、受領証を持つ前の形のファイルには無い。
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Stored {
    usage: String,
    crash_reports: String,
    last_sent_at: Option<String>,
    revision: Option<String>,
    operations: Vec<StoredOperation>,
}

/// 処理した操作1件。 要求そのもの（どちらを、どちらへ）を持ち、送り直しと突き合わせる。
///
/// 欄が欠けていても読む。 1件が読めないだけでファイル全部を壊れたものとして扱うと、
/// 次の書き込みで同意とほかの受領証まで消える。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct StoredOperation {
    id: String,
    subject: String,
    granted: bool,
    revision: String,
}

const NOT_ASKED: &str = "not_asked";
const GRANTED: &str = "granted";
const REVOKED: &str = "revoked";

const fn word(c: Consent) -> &'static str {
    match c {
        Consent::NotAsked => NOT_ASKED,
        Consent::Granted => GRANTED,
        Consent::Revoked => REVOKED,
    }
}

fn consent(word: &str) -> Consent {
    match word {
        GRANTED => Consent::Granted,
        REVOKED => Consent::Revoked,
        _ => Consent::NotAsked,
    }
}

const fn subject_word(s: ConsentSubject) -> &'static str {
    match s {
        ConsentSubject::Usage => "usage",
        ConsentSubject::CrashReports => "crash_reports",
    }
}

impl Stored {
    fn settings(&self) -> PrivacySettings {
        PrivacySettings {
            consents: Consents {
                usage: consent(&self.usage),
                crash_reports: consent(&self.crash_reports),
            },
            last_sent_at: self.last_sent_at.clone(),
        }
    }

    fn revision(&self) -> ConsentRevision {
        ConsentRevision(
            self.revision
                .clone()
                .unwrap_or_else(|| UNVERSIONED.to_owned()),
        )
    }
}

/// 同意を置くファイル。
#[derive(Debug)]
pub struct PrivacyStore {
    path: PathBuf,
    /// 読んで書き戻すあいだ、別の変更を待たせる。 2つのトグルを続けて押すと、
    /// 後の書き込みが先の変更を古い値で上書きする。
    ///
    /// 中身を持たないので、毒されても壊れた状態が残らない。 毒は無視する。
    writing: Mutex<()>,
}

impl PrivacyStore {
    /// `path` のファイルを使う。 ここでは読まず、作らない。
    #[must_use]
    pub fn at(path: impl Into<PathBuf>) -> Self {
        Self {
            path: path.into(),
            writing: Mutex::new(()),
        }
    }

    /// 今の同意。 ファイルが無ければ既定（どちらも訊いていない）。
    ///
    /// 壊れていても既定として読む。 同意を確かめられないものは、同意が無いものと
    /// して扱う（`REQ-3QBQDJ`）。 ファイルはそのまま残し、本人が次に選んだときに
    /// 書き直す。
    ///
    /// # Errors
    ///
    /// ファイルはあるが読めない（権限が無いなど）。
    pub fn load(&self) -> Result<PrivacySettings, PrivacyError> {
        Ok(self.read()?.settings())
    }

    fn read(&self) -> Result<Stored, PrivacyError> {
        let bytes = match fs::read(&self.path) {
            Ok(b) => b,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Stored::default()),
            Err(e) => return Err(PrivacyError::Read(e)),
        };
        match serde_json::from_slice::<Stored>(&bytes) {
            Ok(s) => Ok(s),
            Err(e) => {
                koeru_failure::record_failure(
                    &PrivacyError::Corrupt(e),
                    Outcome::NotCommitted,
                    "privacy.load",
                );
                Ok(Stored::default())
            }
        }
    }

    /// 1つの同意を本人の選んだ向きへ動かし、受領証と一緒に保存する。
    ///
    /// 同じ `operation` の送り直しには、書かずに先の受領証を返す。
    ///
    /// # Errors
    ///
    /// 読めない、または書けない。 書けなかったときファイルは前のままで、どちらも
    /// 確定していない。
    #[tracing::instrument(skip_all)]
    pub fn choose(
        &self,
        operation: &OperationId,
        subject: ConsentSubject,
        granted: bool,
    ) -> Result<Choice, PrivacyError> {
        let _writing = self
            .writing
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut stored = self.read()?;

        if let Some(done) = stored
            .operations
            .iter()
            .find(|o| o.id == operation.as_str())
        {
            let receipt = ConsentReceipt {
                operation: operation.clone(),
                revision: ConsentRevision(done.revision.clone()),
            };
            return Ok(
                if done.subject == subject_word(subject) && done.granted == granted {
                    Choice::Replayed {
                        settings: stored.settings(),
                        receipt,
                    }
                } else {
                    Choice::OperationIdReused { receipt }
                },
            );
        }

        let before = stored.settings();
        let revision_before = stored.revision();
        let settings = PrivacySettings {
            consents: before.consents.choose(subject, granted),
            ..before.clone()
        };
        // 訊く前のオフのように同意が動かない選択では、版も進めない。
        let revision = if settings.consents == before.consents {
            revision_before.clone()
        } else {
            ConsentRevision::next()
        };
        word(settings.consents.usage).clone_into(&mut stored.usage);
        word(settings.consents.crash_reports).clone_into(&mut stored.crash_reports);
        stored.revision = Some(revision.0.clone());
        stored.operations.push(StoredOperation {
            id: operation.as_str().to_owned(),
            subject: subject_word(subject).to_owned(),
            granted,
            revision: revision.0.clone(),
        });
        self.save(&stored).map_err(|source| PrivacyError::Write {
            source,
            revision: revision_before,
        })?;
        Ok(Choice::Chosen {
            settings,
            receipt: ConsentReceipt {
                operation: operation.clone(),
                revision,
            },
        })
    }

    /// 一時ファイルへ書いてから置き換える。 途中で落ちても、前の同意か新しい同意の
    /// どちらかが残る。 受領証も同じファイルなので、同意とずれない。
    fn save(&self, stored: &Stored) -> io::Result<()> {
        let text = serde_json::to_vec_pretty(stored).map_err(io::Error::other)?;
        if let Some(dir) = self.path.parent() {
            fs::create_dir_all(dir)?;
        }
        let tmp = self.path.with_extension("json.tmp");
        replace(&tmp, &self.path, &text).inspect_err(|_| {
            let _ = fs::remove_file(&tmp);
        })
    }
}

fn replace(tmp: &Path, path: &Path, bytes: &[u8]) -> io::Result<()> {
    use io::Write as _;
    let mut f = fs::File::create(tmp)?;
    f.write_all(bytes)?;
    f.sync_all()?;
    fs::rename(tmp, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "koeru-privacy-{name}-{}-{}",
            std::process::id(),
            uuid::Uuid::new_v4()
        ));
        fs::create_dir_all(&dir).expect("一時ディレクトリを作れること");
        dir.join("privacy.json")
    }

    /// 新しい操作として選び、保存したあとの値と受領証を取る。
    fn choose(
        store: &PrivacyStore,
        subject: ConsentSubject,
        granted: bool,
    ) -> (PrivacySettings, ConsentReceipt) {
        match store
            .choose(&OperationId::generate(), subject, granted)
            .expect("保存できること")
        {
            Choice::Chosen { settings, receipt } => (settings, receipt),
            other => panic!("新しい操作なのに {other:?}"),
        }
    }

    #[test]
    fn ファイルが無ければどちらもオフで送った記録も無い() {
        let path = tmp("default");
        let store = PrivacyStore::at(&path);
        let p = store.load().expect("読めること");
        assert_eq!(p, PrivacySettings::default());
        assert!(!p.consents.usage.allows_sending());
        assert!(!p.consents.crash_reports.allows_sending());
        assert_eq!(p.last_sent_at, None);
        assert!(!path.exists(), "読むだけでファイルを作らない");
    }

    #[test]
    fn 選んだ同意は開き直しても残る() {
        let path = tmp("roundtrip");
        let (p, _) = choose(&PrivacyStore::at(&path), ConsentSubject::CrashReports, true);
        assert_eq!(p.consents.crash_reports, Consent::Granted);
        assert_eq!(p.consents.usage, Consent::NotAsked);

        let again = PrivacyStore::at(&path).load().expect("読めること");
        assert_eq!(again, p);
        assert!(
            !path.with_extension("json.tmp").exists(),
            "一時ファイルを残さない"
        );
    }

    #[test]
    fn 撤回したものは撤回として残る() {
        let path = tmp("revoke");
        let store = PrivacyStore::at(&path);
        choose(&store, ConsentSubject::Usage, true);
        let (p, _) = choose(&store, ConsentSubject::Usage, false);
        assert_eq!(p.consents.usage, Consent::Revoked);
        assert_eq!(
            store.load().expect("読めること").consents.usage,
            Consent::Revoked
        );
    }

    /// 遅れて届いた「同意する」の再送が、そのあとの撤回を上書きしない。
    /// アプリを起動し直しても同じ。
    #[test]
    fn 遅れて届いた同意の再送は_あとの撤回を上書きしない() {
        let path = tmp("replay");
        let operation = OperationId::generate();
        let first = PrivacyStore::at(&path)
            .choose(&operation, ConsentSubject::Usage, true)
            .expect("保存できること");
        let Choice::Chosen { receipt, .. } = first else {
            panic!("最初の要求は保存されること: {first:?}");
        };
        let (_, revoked) = choose(&PrivacyStore::at(&path), ConsentSubject::Usage, false);
        assert_ne!(revoked.revision, receipt.revision, "撤回で版が進む");

        let bytes = fs::read(&path).expect("読めること");
        let again = PrivacyStore::at(&path)
            .choose(&operation, ConsentSubject::Usage, true)
            .expect("答えられること");
        let Choice::Replayed {
            settings,
            receipt: same,
        } = again
        else {
            panic!("送り直しとして答えること: {again:?}");
        };
        assert_eq!(same, receipt, "同じ操作には同じ受領証を返す");
        assert_eq!(settings.consents.usage, Consent::Revoked, "今の値を返す");
        assert_eq!(fs::read(&path).expect("読めること"), bytes, "何も書かない");
    }

    #[test]
    fn 同じ識別子で違う要求は_保存せずに先の受領証を返す() {
        let path = tmp("reused");
        let store = PrivacyStore::at(&path);
        let operation = OperationId::generate();
        let Choice::Chosen { settings, receipt } = store
            .choose(&operation, ConsentSubject::Usage, true)
            .expect("保存できること")
        else {
            panic!("最初の要求は保存されること");
        };
        for (subject, granted) in [
            (ConsentSubject::Usage, false),
            (ConsentSubject::CrashReports, true),
        ] {
            assert_eq!(
                store
                    .choose(&operation, subject, granted)
                    .expect("答えられること"),
                Choice::OperationIdReused {
                    receipt: receipt.clone()
                }
            );
        }
        assert_eq!(store.load().expect("読めること"), settings);
    }

    #[test]
    fn 同意が動かない選択では_版が進まない() {
        let store = PrivacyStore::at(tmp("unchanged"));
        // 訊く前のオフは撤回にならない（`Consent::choose`）。
        let (p, first) = choose(&store, ConsentSubject::Usage, false);
        assert_eq!(p.consents.usage, Consent::NotAsked);
        assert_eq!(first.revision.to_string(), UNVERSIONED);

        let (_, granted) = choose(&store, ConsentSubject::Usage, true);
        let (_, same) = choose(&store, ConsentSubject::Usage, true);
        assert_ne!(granted.revision, first.revision);
        assert_eq!(same.revision, granted.revision);
    }

    /// 配ったアプリが書いたファイル。 欄の名前や語を変えるなら、これを読めるままにする。
    /// 読めなくなると、撤回も受領証も黙って消える。
    const WRITTEN: &str = r#"{
  "usage": "revoked",
  "crash_reports": "granted",
  "last_sent_at": null,
  "revision": "3b0c5f1e-6f0b-4f6a-9a55-0a2f6f1d7c10",
  "operations": [
    {
      "id": "0d7a3c52-8e0f-4c1b-b2a4-5f3e9c6d1a01",
      "subject": "usage",
      "granted": true,
      "revision": "9c1f2a44-1d5e-4b7c-8f3a-2e6b0d9c4f22"
    },
    {
      "id": "0d7a3c52-8e0f-4c1b-b2a4-5f3e9c6d1a02",
      "subject": "crash_reports",
      "granted": true,
      "revision": "3b0c5f1e-6f0b-4f6a-9a55-0a2f6f1d7c10"
    }
  ]
}"#;

    #[test]
    fn 書いてあるファイルの形が変わらない() {
        let stored: Stored = serde_json::from_str(WRITTEN).expect("読めること");
        assert_eq!(
            serde_json::to_string_pretty(&stored).expect("書けること"),
            WRITTEN,
            "欄の名前か順が変わった"
        );

        let path = tmp("written");
        fs::write(&path, WRITTEN).expect("書けること");
        let store = PrivacyStore::at(&path);
        let p = store.load().expect("読めること");
        assert_eq!(p.consents.usage, Consent::Revoked);
        assert_eq!(p.consents.crash_reports, Consent::Granted);
        for (id, subject, revision) in [
            (
                "0d7a3c52-8e0f-4c1b-b2a4-5f3e9c6d1a01",
                ConsentSubject::Usage,
                "9c1f2a44-1d5e-4b7c-8f3a-2e6b0d9c4f22",
            ),
            (
                "0d7a3c52-8e0f-4c1b-b2a4-5f3e9c6d1a02",
                ConsentSubject::CrashReports,
                "3b0c5f1e-6f0b-4f6a-9a55-0a2f6f1d7c10",
            ),
        ] {
            let operation = OperationId::parse(id).expect("UUID であること");
            let Choice::Replayed { settings, receipt } = store
                .choose(&operation, subject, true)
                .expect("答えられること")
            else {
                panic!("書いてある操作の送り直しとして答えること: {id}");
            };
            assert_eq!(settings, p, "送り直しは同意を動かさない");
            assert_eq!(receipt.revision.to_string(), revision);
        }
    }

    #[test]
    fn 欄の欠けた受領証が1件あっても_同意とほかの受領証は残る() {
        let path = tmp("partial");
        fs::write(&path, WRITTEN.replacen(r#""granted": true,"#, "", 1)).expect("書けること");
        let store = PrivacyStore::at(&path);
        let (p, _) = choose(&store, ConsentSubject::CrashReports, false);
        assert_eq!(p.consents.usage, Consent::Revoked);
        let kept = OperationId::parse("0d7a3c52-8e0f-4c1b-b2a4-5f3e9c6d1a02").expect("UUID");
        assert!(matches!(
            store.choose(&kept, ConsentSubject::CrashReports, true),
            Ok(Choice::Replayed { .. })
        ));
    }

    /// 受領証を持つ前のファイル（版も操作の一覧も無い）を、そのまま読んで書き足せる。
    #[test]
    fn 受領証を持つ前の形のファイルを読んで書き足せる() {
        let path = tmp("legacy");
        fs::write(
            &path,
            br#"{
  "usage": "granted",
  "crash_reports": "revoked",
  "last_sent_at": "2026-09-21T18:24:00Z"
}"#,
        )
        .expect("書けること");
        let store = PrivacyStore::at(&path);
        let p = store.load().expect("読めること");
        assert_eq!(p.consents.usage, Consent::Granted);
        assert_eq!(p.consents.crash_reports, Consent::Revoked);

        let (after, _) = choose(&store, ConsentSubject::CrashReports, true);
        assert_eq!(after.consents.usage, Consent::Granted, "もう片方は動かない");
        assert_eq!(after.last_sent_at, p.last_sent_at, "送った記録を落とさない");
        assert_eq!(store.load().expect("読めること"), after);
    }

    #[test]
    fn 書けなかったら_前の版と一緒に返し_ファイルも前のまま() {
        let path = tmp("unwritable");
        let store = PrivacyStore::at(&path);
        let (before, receipt) = choose(&store, ConsentSubject::Usage, true);
        // 一時ファイルの名前にディレクトリを置いて、書き込みだけを失敗させる。
        fs::create_dir(path.with_extension("json.tmp")).expect("作れること");

        let e = store
            .choose(&OperationId::generate(), ConsentSubject::Usage, false)
            .expect_err("書けないこと");
        assert_eq!(e.code(), "privacy.unwritable");
        assert_eq!(e.revision(), Some(&receipt.revision));
        assert_eq!(store.load().expect("読めること"), before);
    }

    #[test]
    fn 壊れたファイルは同意が無いものとして読み_消さない() {
        let path = tmp("corrupt");
        fs::write(&path, b"{ not json").expect("書けること");
        let p = PrivacyStore::at(&path).load().expect("読めること");
        assert_eq!(p, PrivacySettings::default());
        assert_eq!(fs::read(&path).expect("残っていること"), b"{ not json");
    }

    #[test]
    fn 知らない語は訊いていないとして読む() {
        let path = tmp("unknown");
        fs::write(
            &path,
            br#"{"usage":"maybe","crash_reports":"granted","last_sent_at":null}"#,
        )
        .expect("書けること");
        let p = PrivacyStore::at(&path).load().expect("読めること");
        assert_eq!(p.consents.usage, Consent::NotAsked);
        assert_eq!(p.consents.crash_reports, Consent::Granted);
    }

    #[test]
    fn 失敗の_code_と分類() {
        let denied = || io::Error::from(io::ErrorKind::PermissionDenied);
        let e = PrivacyError::Write {
            source: denied(),
            revision: ConsentRevision(UNVERSIONED.to_owned()),
        };
        assert_eq!(e.code(), "privacy.unwritable");
        assert_eq!(e.class(), koeru_failure::io_class(&denied()));
        let e = PrivacyError::Corrupt(
            serde_json::from_slice::<Stored>(b"x").expect_err("壊れていること"),
        );
        assert_eq!(e.code(), "privacy.corrupt");
        assert_eq!(e.class(), Class::Corrupt);
    }
}
