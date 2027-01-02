//! 音源一式の複製を、本物のフォルダと台帳（SQLite・WAL）で確かめる。

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use koeru_core::db::{CaptureId, FinalizedTake, Ledger, NewIntent, SessionSnapshot};
use koeru_core::inventory::UnitSet;
use koeru_core::project::{Library, Manifest, Method, ProjectDir};
use koeru_core::reclist::generate_single;
use koeru_failure::Failure as _;
use koeru_runtime::backup::{self, BackupError, Step};

fn tmp(tag: &str) -> PathBuf {
    use std::sync::atomic::{AtomicU32, Ordering};
    static N: AtomicU32 = AtomicU32::new(0);
    let n = N.fetch_add(1, Ordering::Relaxed);
    let d = std::env::temp_dir().join(format!(
        "koeru-library-backup-{}-{tag}-{n}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).expect("一時ディレクトリを作れること");
    d
}

/// 音源が1つあるライブラリ。 台帳は開いたまま返すので、コミットの一部は `-wal` にしか無い。
struct Source {
    base: PathBuf,
    library: PathBuf,
    project: ProjectDir,
    ledger: Ledger,
    rows: Vec<String>,
    session: i32,
}

impl Source {
    fn new(tag: &str) -> Self {
        let base = tmp(tag);
        let library = base.join("library");
        let project = Library::open(&library)
            .expect("開ける")
            .create(&Manifest {
                display_name: "テスト用の音源".to_owned(),
                method: Method::Single,
                item_count: 5,
                derived_from: None,
                preset_id: None,
                inventory_version: None,
            })
            .expect("作れる");
        let mut ledger = Ledger::open(project.db_path()).expect("台帳を作れる");
        let list = generate_single(UnitSet::Core, 5).expect("生成できる");
        ledger.install_reclist(&list, 60).expect("書き込める");
        let session = ledger
            .start_session(&SessionSnapshot {
                started_at: "2026-09-28T00:00:00Z".into(),
                device_id: "test".into(),
                sample_rate_hz: 48_000,
                channels: 1,
                effects_state: "clean".into(),
                route: "test".into(),
                source_channel: 0,
                master_rate_hz: 44_100,
                resampler: "test".into(),
                upstream_conversion: "unknown".into(),
            })
            .expect("始められる");
        let mut made = Self {
            base,
            library,
            project,
            ledger,
            rows: list.into_iter().map(|r| r.id).collect(),
            session,
        };
        made.record(0);
        made
    }

    /// WAV を置いてから、テイクを確定する。 返すのは WAV の場所。
    fn record(&mut self, row: usize) -> PathBuf {
        let rel = format!("audio/{row}.wav");
        let wav = self.project.root().join(&rel);
        std::fs::write(&wav, format!("wav {row}")).expect("書ける");
        self.ledger
            .commit_take(&FinalizedTake {
                row_id: self.rows[row].clone(),
                session_id: self.session,
                rel_path: rel,
                frames: 44_100,
                recorded_at: "2026-09-28T00:00:01Z".into(),
            })
            .expect("確定できる");
        wav
    }

    fn at(&self, name: &str) -> PathBuf {
        self.base.join(name)
    }

    fn take(&self, dest: &Path) -> Result<backup::Receipt, BackupError> {
        backup::take(&self.library, dest, &mut |_| {})
    }

    /// 取れずに、先も出来かけも残らないこと。
    fn refuses(&self, dest: &Path, answer: Result<backup::Receipt, BackupError>, code: &str) {
        assert_eq!(answer.expect_err("断ること").code(), code);
        assert!(!dest.exists(), "先を作らない");
        assert!(!part(dest).exists(), "出来かけを残さない");
    }
}

impl Drop for Source {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.base);
    }
}

fn part(dest: &Path) -> PathBuf {
    let mut name = dest.as_os_str().to_owned();
    name.push(".part");
    PathBuf::from(name)
}

/// 中の全ファイルの中身。 `-shm` は中身を読まない——Windows では、開いている台帳の `-shm` が
/// ロックされている。
fn contents(root: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    fn walk(dir: &Path, root: &Path, out: &mut BTreeMap<PathBuf, Vec<u8>>) {
        for e in std::fs::read_dir(dir).expect("読める") {
            let p = e.expect("読める").path();
            if p.is_dir() {
                walk(&p, root, out);
            } else {
                let rel = p.strip_prefix(root).expect("中にある").to_path_buf();
                let bytes = if rel.to_string_lossy().ends_with("-shm") {
                    Vec::new()
                } else {
                    std::fs::read(&p).expect("読める")
                };
                out.insert(rel, bytes);
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(root, root, &mut out);
    out
}

fn project_in(library: &Path, source: &Source) -> PathBuf {
    library.join(source.project.id().to_string())
}

#[test]
fn walにしか無いコミットも写り_戻すと読める() {
    let source = Source::new("wal");
    let wal = source.project.root().join("project.db-wal");
    assert!(
        std::fs::metadata(&wal).expect("あること").len() > 0,
        "この試験は、チェックポイントの前に写すこと"
    );
    let before = contents(&source.library);

    let made = source.take(&source.at("backup")).expect("取れる");
    assert_eq!(contents(&source.library), before, "元を変えない");
    assert_eq!((made.counts.projects, made.counts.takes), (1, 1));
    assert!(made.counts.is_clean());
    assert_eq!(
        backup::check(&source.at("backup")).expect("確かめられる"),
        made
    );

    backup::restore(&source.at("backup"), &source.at("restored")).expect("戻せる");
    let restored = project_in(&source.at("restored"), &source);
    assert!(!restored.join("project.db-shm").exists());
    assert!(restored.join("exports").is_dir(), "空のフォルダも戻す");
    let mut expected = before;
    expected.retain(|path, _| !path.to_string_lossy().ends_with("-shm"));
    assert_eq!(contents(&source.at("restored")), expected);

    // `-wal` があって `-shm` が無い元。 台帳を開いていれば、ここで `-shm` ができる。
    backup::take(&source.at("restored"), &source.at("again"), &mut |_| {}).expect("取れる");
    backup::examine(&source.at("restored")).expect("数えられる");
    assert_eq!(contents(&source.at("restored")), expected, "元を開かない");

    let mut ledger = Ledger::open(restored.join("project.db")).expect("開ける");
    assert!(ledger.path_is_taken("audio/0.wav").expect("読める"));
    drop(ledger);
    backup::check(&source.at("backup")).expect("戻したあとも、複製は変わらない");
}

#[test]
fn 写しているあいだに台帳へ書かれたら断る() {
    let mut source = Source::new("ledger-moves");
    let (library, dest) = (source.library.clone(), source.at("backup"));
    let answer = backup::take(&library, &dest, &mut |step| {
        if step == Step::Copied {
            source.record(1);
        }
    });
    source.refuses(&dest, answer, "backup.changed");
}

#[test]
fn 写しているあいだにファイルが増減しても断る() {
    let source = Source::new("files-move");
    let dest = source.at("backup");
    let wav = source.project.root().join("audio/0.wav");
    let added = source.project.root().join("audio/9.wav.part");

    let answer = backup::take(&source.library, &dest, &mut |step| {
        if step == Step::Copied {
            std::fs::write(&added, "録りかけ").expect("書ける");
        }
    });
    source.refuses(&dest, answer, "backup.changed");

    let answer = backup::take(&source.library, &dest, &mut |step| {
        if step == Step::Copied {
            std::fs::remove_file(&wav).expect("消せる");
        }
    });
    source.refuses(&dest, answer, "backup.changed");
}

#[test]
fn 先にあるものを上書きしない() {
    let source = Source::new("exists");
    let dest = source.at("backup");
    std::fs::create_dir(&dest).expect("作れる");
    let answer = source.take(&dest);
    assert_eq!(
        answer.expect_err("断る").code(),
        "backup.destination_exists"
    );
    std::fs::remove_dir(&dest).expect("空のまま");

    // 確かめ終えるまでに、ほかの誰かが先を作った。
    let answer = backup::take(&source.library, &dest, &mut |step| {
        if step == Step::Compared {
            std::fs::create_dir(&dest).expect("作れる");
        }
    });
    assert_eq!(
        answer.expect_err("断る").code(),
        "backup.destination_exists"
    );
    assert_eq!(contents(&dest).len(), 0);
    assert!(!part(&dest).exists());
    std::fs::remove_dir(&dest).expect("空のまま");

    // 前の回の出来かけは、自分のものではないので消さない。
    std::fs::create_dir(part(&dest)).expect("作れる");
    std::fs::write(part(&dest).join("x"), "x").expect("書ける");
    let answer = source.take(&dest);
    assert_eq!(answer.expect_err("断る").code(), "backup.staging_exists");
    assert_eq!(contents(&part(&dest)).len(), 1);
}

#[test]
fn 戻すときに_いまの音源を上書きしない() {
    let source = Source::new("restore-exists");
    let dest = source.at("backup");
    source.take(&dest).expect("取れる");
    let before = contents(&source.library);
    let answer = backup::restore(&dest, &source.library);
    assert_eq!(
        answer.expect_err("断る").code(),
        "backup.destination_exists"
    );
    assert_eq!(contents(&source.library), before);
}

#[test]
fn 入れ子と_音源の無い所は断る() {
    let source = Source::new("nested");
    let inside = source.library.join("backup");
    source.refuses(&inside, source.take(&inside), "backup.nested");

    let dest = source.at("backup");
    let empty = source.at("empty");
    std::fs::create_dir(&empty).expect("作れる");
    let answer = backup::take(&empty, &dest, &mut |_| {});
    source.refuses(&dest, answer, "backup.no_projects");
}

#[test]
fn 出来かけや_変わった複製を_取れたものとして扱わない() {
    let source = Source::new("altered");
    let dest = source.at("backup");
    source.take(&dest).expect("取れる");
    let wav = project_in(&dest.join("library"), &source).join("audio/0.wav");
    let refused = |code: &str| {
        assert_eq!(backup::check(&dest).expect_err("断る").code(), code);
        let back = source.at("restored");
        source.refuses(&back, backup::restore(&dest, &back), code);
    };

    // 大きさが同じで、中身だけ違う。
    std::fs::write(&wav, "wav 1").expect("書ける");
    refused("backup.altered");
    std::fs::remove_file(&wav).expect("消せる");
    refused("backup.altered");
    std::fs::write(&wav, "wav 0").expect("書ける");
    backup::check(&dest).expect("元に戻せば通る");

    std::fs::write(wav.with_extension("extra"), "x").expect("書ける");
    refused("backup.altered");
    std::fs::remove_file(wav.with_extension("extra")).expect("消せる");

    std::fs::write(dest.join("receipt.json"), "{").expect("書ける");
    refused("backup.not_a_backup");
    std::fs::remove_file(dest.join("receipt.json")).expect("消せる");
    refused("backup.not_a_backup");
}

#[test]
fn 壊れた台帳と_巻き戻し待ちの台帳は断る() {
    let source = Source::new("broken");
    let dest = source.at("backup");
    let backups = source.project.root().join("migration-backup");
    std::fs::create_dir_all(&backups).expect("作れる");
    let control = backups.join("old.db");

    std::fs::write(&control, vec![7_u8; 4096]).expect("書ける");
    let answer = source.take(&dest);
    assert!(matches!(answer, Err(BackupError::Ledger(_))), "{answer:?}");
    assert!(!dest.exists() && !part(&dest).exists());
    std::fs::remove_file(&control).expect("消せる");

    std::fs::write(source.project.root().join("project.db-journal"), "x").expect("書ける");
    source.refuses(&dest, source.take(&dest), "backup.rollback_pending");
}

#[test]
fn 元から欠けているものは_数で知らせる() {
    let mut source = Source::new("missing");
    let wav = source.record(1);
    std::fs::remove_file(wav).expect("消せる");
    source
        .ledger
        .declare_capture(&NewIntent {
            capture: &CaptureId::generate(),
            row_id: &source.rows[2],
            session_id: source.session,
            rel_path: "audio/2.wav",
            declared_at: "2026-09-28T00:00:02Z",
        })
        .expect("予定を置ける");
    let made = source.take(&source.at("backup")).expect("取れる");
    assert_eq!(made.counts.takes, 2);
    assert_eq!(made.counts.missing_takes, 1);
    assert_eq!(made.counts.unfinished_captures, 1);
    assert!(!made.counts.is_clean());
}

#[cfg(unix)]
#[test]
fn symlinkは写さずに断る() {
    let source = Source::new("symlink");
    let dest = source.at("backup");
    std::os::unix::fs::symlink("/", source.project.root().join("link")).expect("作れる");
    source.refuses(&dest, source.take(&dest), "backup.unexpected_entry");
}
