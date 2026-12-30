//! 書き出しのファイル入出力（`REQ-ZPR57G`、`INV-A8G31S`）。
//!
//! 方針は `koeru-package`（何を入れ、何と突き合わせるか）、符号化は `koeru-formats`
//! （WAV と ZIP）が持ち、どちらもファイルを開かない。 ここがファイルを開く側で、
//! 書き出し先の作成、素材を開いて 16 bit へ落とすこと、書いた ZIP を開き直して
//! 読み戻すこと、通らなければ消すこと、最終名へ移すこと、を受け持つ。
//!
//! 順序は [`stage`]（仮の名前に書いて読み戻す）→ [`Staged::publish`]（最終名へ移す）→
//! 台帳へ記録 → [`Published::keep`]（確定）。 番号を決めて記録するのは呼び出し側。
//!
//! **確定する前に手放すと、書き出す前の `exports/` に戻る。** 片付けを失敗の経路ごとに
//! 書いていた頃は、番号を引くのに落ちると仮の名前が残り、記録に落ちると、前からあった
//! 同じ名前のファイルまで消えた。
//!
//! **移行中。** 台帳から音源を組み立てる側は `koeru-app` の `packaging` に残っている。
//! 下位方式の5値を `koeru-align` で作り直すので、この crate へは移せない（`tests/purity.rs`）。

use std::borrow::Cow;
use std::fs::{self, File};
use std::path::{Path, PathBuf};

use koeru_formats::archive::{self, ArchiveError, Entry};
use koeru_formats::text::TextError;
use koeru_formats::wav::{self, WavError};
use koeru_package::archive::{UAR_EXT, Written, ZIP_EXT, expect, install_txt, text_encoding_of};
use koeru_package::bank::VoiceBank;
use koeru_package::profile::Profile;
use koeru_package::tree::{Content, PackagedFile};
use koeru_package::validate::{self, MasterFact, MasterFacts};

/// 書き出しのファイル入出力が失敗した理由。
///
/// 下の層の code と分類は、そのまま通す。 どの層で落ちたかで code が変わらない。
#[derive(Debug, thiserror::Error)]
pub enum ExportError {
    /// ZIP の組み立て、読み戻し検証、書き出し先の操作。
    #[error("アーカイブを書けない")]
    Archive(#[from] ArchiveError),

    /// マスター WAV を読めない。
    #[error("マスター WAV を読めない")]
    Wav(#[from] WavError),

    /// テキストを書けない。
    #[error("この符号化で書けない文字がある")]
    Text(#[from] TextError),
}

impl From<std::io::Error> for ExportError {
    fn from(e: std::io::Error) -> Self {
        Self::Archive(e.into())
    }
}

impl koeru_failure::Failure for ExportError {
    fn code(&self) -> &'static str {
        match self {
            Self::Archive(e) => e.code(),
            Self::Wav(e) => e.code(),
            Self::Text(e) => e.code(),
        }
    }

    fn class(&self) -> koeru_failure::Class {
        match self {
            Self::Archive(e) => e.class(),
            Self::Wav(e) => e.class(),
            Self::Text(e) => e.class(),
        }
    }
}

type Result<T> = std::result::Result<T, ExportError>;

/// マスター1本のヘッダを読んで、検証が要る事実にする（`REQ-PE3VX3`）。
///
/// サンプルは読まない。 画面の状態を引くたびに全テイクを読み直さないため。
/// ヘッダが宣言した長さにファイルが足りているかまでは見る。
#[must_use]
pub fn probe_master(path: &Path) -> MasterFact {
    if !path.is_file() {
        return MasterFact::Missing;
    }
    let header = File::open(path)
        .map_err(|source| WavError::Io { op: "open", source })
        .and_then(|mut file| wav::inspect(&mut file));
    MasterFact::from_header(&header)
}

/// `bank` の素材それぞれの事実を、ファイルから集める（`validate::validate` へ渡す）。
#[must_use]
pub fn master_facts(bank: &VoiceBank) -> MasterFacts {
    validate::collect_facts(bank, probe_master)
}

/// マスターの大きさ（バイト）。 読めなければ 0。
#[must_use]
pub fn master_len(path: &Path) -> u64 {
    fs::metadata(path).map_or(0, |m| m.len())
}

/// 配布物に入るときの大きさ（バイト）。
///
/// マスターは 32 bit float なので、16 bit にすると半分になる。
/// ヘッダぶんは数えない——一覧の桁が変わるほどの差ではない。
#[must_use]
pub fn packaged_len(f: &PackagedFile) -> u64 {
    match &f.content {
        Content::Bytes(b) => b.len() as u64,
        Content::Master(p) => master_len(p) / 2,
    }
}

/// 番号が決まるまでの仮の名前。
const PENDING: &str = "pending";

/// `exports` の下の、同じ回の ZIP と UAR の置き場所。
fn pair(exports: &Path, base_name: &str) -> Written {
    Written {
        zip: exports.join(format!("{base_name}.{ZIP_EXT}")),
        uar: exports.join(format!("{base_name}.{UAR_EXT}")),
    }
}

/// 仮の名前にある、読み戻しに通った ZIP と UAR。 [`Self::publish`] せずに手放すと消える。
///
/// 書いている途中もこの値が持つので、読み戻しに通らなかったものも残らない（`INV-A8G31S`）。
/// 片方だけ残すと、中身の違う2つが配られる。
#[derive(Debug)]
#[must_use = "手放すと、書いた ZIP と UAR が消える"]
pub struct Staged {
    exports: PathBuf,
    pending: Written,
}

impl Staged {
    fn new(exports: &Path) -> Self {
        let staged = Self {
            exports: exports.to_path_buf(),
            pending: pair(exports, PENDING),
        };
        // 前の書き出しがプロセスごと落ちていたら、ここに残っている。
        staged.discard();
        staged
    }

    fn discard(&self) {
        let _ = fs::remove_file(&self.pending.zip);
        let _ = fs::remove_file(&self.pending.uar);
    }

    /// 2つを、同じ回の最終名へまとめて移す。
    ///
    /// 最終名にもうファイルがあれば、脇へよける。 **記録の無いファイルは孤児。**
    /// 連番は台帳の最大値の次なので、前の回が改名まで進んで記録の手前で落ちたときにある。
    /// 捨てるのは [`Published::keep`] で、それより前には消さない。
    ///
    /// # Errors
    ///
    /// 改名できない。 `exports/` は [`stage`] の前に戻る。
    pub fn publish(self, base_name: &str) -> std::io::Result<Published> {
        let mut published = Published {
            written: pair(&self.exports, base_name),
            placed: Vec::new(),
        };
        let Written { zip, uar } = published.written.clone();
        published.place(&self.pending.zip, zip)?;
        published.place(&self.pending.uar, uar)?;
        Ok(published)
    }
}

impl Drop for Staged {
    fn drop(&mut self) {
        self.discard();
    }
}

/// 最終名に置いたが、まだ台帳に記録していない ZIP と UAR。 [`Self::keep`] せずに
/// 手放すと消え、よけてあったファイルが元の名前に戻る。
///
/// 記録の無いファイルを残すと、次の回が同じ番号を採って、別の内容が同じ名前で並ぶ
/// （`REQ-WS5XTK`）。
#[derive(Debug)]
#[must_use = "手放すと、置いた ZIP と UAR が消える"]
pub struct Published {
    written: Written,
    placed: Vec<Placed>,
}

#[derive(Debug)]
struct Placed {
    path: PathBuf,
    /// `path` に前からあったファイルの、よけた先。
    set_aside: Option<PathBuf>,
}

impl Published {
    fn place(&mut self, from: &Path, path: PathBuf) -> std::io::Result<()> {
        let set_aside = if path.is_file() {
            let mut aside = path.clone().into_os_string();
            aside.push(".old");
            let aside = PathBuf::from(aside);
            fs::rename(&path, &aside)?;
            Some(aside)
        } else {
            None
        };
        // よけた時点で控える。 このあとの改名に落ちても、よけたものを戻せる。
        self.placed.push(Placed {
            path: path.clone(),
            set_aside,
        });
        fs::rename(from, &path)
    }

    /// 台帳に記録したので確定する。 よけてあったファイルはここで捨てる。
    pub fn keep(mut self) -> Written {
        for old in self.placed.drain(..).filter_map(|p| p.set_aside) {
            let _ = fs::remove_file(old);
        }
        self.written.clone()
    }
}

impl Drop for Published {
    fn drop(&mut self) {
        for p in self.placed.drain(..) {
            let _ = fs::remove_file(&p.path);
            if let Some(old) = p.set_aside {
                let _ = fs::rename(old, &p.path);
            }
        }
    }
}

/// 仮の名前で ZIP と UAR を書き、どちらも読み戻して確かめる（`REQ-ZPR57G`, `DEC-7VG621`）。
///
/// # Errors
///
/// 書き出し先を作れない、素材を読めない、ZIP を組み立てられない、読み戻し検証に通らない。
#[tracing::instrument(
    skip(bank, files, exports),
    fields(profile = profile.as_str(), entries = files.len())
)]
pub fn stage(
    bank: &VoiceBank,
    files: &[PackagedFile],
    profile: Profile,
    exports: &Path,
) -> Result<Staged> {
    fs::create_dir_all(exports)?;
    let root = &bank.distribution_name;
    let install = install_txt(bank, profile)?;

    let staged = Staged::new(exports);
    let Written { zip, uar } = &staged.pending;
    write(files, root, None, zip)?;
    verify(zip, files, root, profile, None)?;
    write(files, root, Some(&install), uar)?;
    verify(uar, files, root, profile, Some(&install))?;
    Ok(staged)
}

/// アーカイブを1つ書く（`REQ-5RFCZX`, `REQ-ZB6SK4`）。
///
/// マスターは取り出すたびに開いて 16 bit へ落とす。 全部を一度に持たない。
fn write(files: &[PackagedFile], root: &str, install: Option<&[u8]>, dest: &Path) -> Result<()> {
    let entries = files.iter().map(|f| {
        let body = match &f.content {
            Content::Bytes(b) => Cow::Borrowed(b.as_slice()),
            Content::Master(path) => Cow::Owned(distribution_wav(path)?),
        };
        Ok::<_, ExportError>(Entry {
            path: &f.path,
            compression: f.compression,
            body,
        })
    });
    archive::write(File::create(dest)?, root, install, entries)?;
    Ok(())
}

/// マスターを開き、配布用の WAV のバイト列にする（`REQ-EN4WFF`）。
///
/// マスターは 32 bit float。配布は 16 bit。 レートは `distribution_bytes` が 44100 で
/// 固定する。
///
/// **ディザを入れる。** `REQ-BSEF8W` が「TPDF ディザ（振幅 1 LSB）のみを適用する」と
/// 定めている。切ると、静かなところの量子化誤差が信号と相関して歪みとして聞こえる。
fn distribution_wav(path: &Path) -> Result<Vec<u8>> {
    let mut file = File::open(path).map_err(|source| WavError::Io { op: "open", source })?;
    let master = wav::read(&mut file)?;
    Ok(wav::distribution_bytes(&master.samples, true))
}

/// 書いたアーカイブを開き直して読み戻す（`REQ-ZPR57G`）。
fn verify(
    path: &Path,
    files: &[PackagedFile],
    root: &str,
    profile: Profile,
    install: Option<&[u8]>,
) -> Result<()> {
    archive::verify(File::open(path)?, &expect(files, root, install), |name| {
        text_encoding_of(name, profile)
    })?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use koeru_failure::Failure as _;
    use koeru_formats::oto_ini::IniEntry;
    use koeru_model::alias::Method;
    use koeru_model::oto::Oto;
    use koeru_package::bank::{Character, Readme, Sample, Subbank};
    use koeru_package::tree;
    use std::collections::BTreeMap;
    use std::sync::atomic::{AtomicU32, Ordering};

    fn tmp(tag: &str) -> PathBuf {
        static N: AtomicU32 = AtomicU32::new(0);
        let n = N.fetch_add(1, Ordering::Relaxed);
        let d =
            std::env::temp_dir().join(format!("koeru-export-io-{}-{tag}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).expect("一時ディレクトリを作れること");
        d
    }

    /// 疑似乱数と正弦波の入力。 ディザの効きが見え、サンプルごとに値が違う。
    fn signal(seed: u32, n: usize) -> Vec<f32> {
        let mut s = seed;
        (0..n)
            .map(|i| {
                s = s.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let noise = (s >> 16) as f32 / 65536.0 - 0.5;
                (i as f32 * 0.05).sin() * 0.4 + noise * 0.05
            })
            .collect()
    }

    /// `samples` 点のマスターを覆う周波数表。 検証（`REQ-BZ2WHV`、`REQ-PE3VX3`）を通る形。
    fn frq_for(samples: usize) -> Vec<u8> {
        let frames = samples.div_ceil(koeru_formats::frq::HOP_SIZE as usize);
        let mut out = Vec::new();
        out.extend_from_slice(b"FREQ0003");
        out.extend_from_slice(&koeru_formats::frq::HOP_SIZE.to_le_bytes());
        out.extend_from_slice(&440.0_f64.to_le_bytes());
        out.extend_from_slice(&[0_u8; 16]);
        out.extend_from_slice(&u32::try_from(frames).unwrap_or(0).to_le_bytes());
        for _ in 0..frames {
            out.extend_from_slice(&220.0_f64.to_le_bytes());
            out.extend_from_slice(&0.1_f64.to_le_bytes());
        }
        out
    }

    /// マスター（32 bit float）を置く。 録音と同じヘッダを使う。
    fn master(dir: &Path, name: &str, rate_hz: u32, samples: &[f32]) -> PathBuf {
        let path = dir.join(name);
        let mut bytes = Vec::new();
        wav::write_master_header(&mut bytes, rate_hz, samples.len() as u64 * 4)
            .expect("書けること");
        bytes.extend(samples.iter().flat_map(|s| s.to_le_bytes()));
        fs::write(&path, bytes).expect("書けること");
        path
    }

    fn read_master(path: &Path) -> wav::Wav {
        wav::read(&mut File::open(path).expect("開けること")).expect("マスターを読めること")
    }

    /// 2区画・3本ずつのマスターを持つ音源。
    fn bank(dir: &Path) -> VoiceBank {
        let subbanks = ["C4", "G4"]
            .iter()
            .enumerate()
            .map(|(k, folder)| Subbank {
                folder: Some((*folder).to_owned()),
                color: String::new(),
                voice_color: None,
                prefix: String::new(),
                suffix: String::new(),
                tone: Some(60 + i32::try_from(k).unwrap_or(0)),
                samples: (0..3_usize)
                    .map(|i| {
                        let file = format!("s{k}{i}.wav");
                        Sample {
                            master: master(
                                dir,
                                &format!("master-{file}"),
                                44_100,
                                &signal(
                                    u32::try_from(k * 10 + i).unwrap_or(0) + 1,
                                    44_100 + i * 1000,
                                ),
                            ),
                            frq: Some(frq_for(44_100 + i * 1000)),
                            entries: vec![IniEntry {
                                file: file.clone(),
                                alias: format!("あ{k}{i}"),
                                oto: Oto {
                                    offset_ms: 10.0,
                                    consonant_ms: 20.0,
                                    cutoff_ms: -50.0,
                                    preutterance_ms: 15.0,
                                    overlap_ms: 5.0,
                                },
                            }],
                            file,
                        }
                    })
                    .collect(),
            })
            .collect();
        VoiceBank {
            distribution_name: "koeru".to_owned(),
            character: Character {
                name: "こえる".to_owned(),
                ..Character::default()
            },
            readme: Readme::default(),
            methods: vec![Method::Single],
            tones: vec![60, 61],
            subbanks,
            rules: koeru_model::presamp::Rules::builtin(koeru_model::inventory::UnitSet::Core),
        }
    }

    fn names(path: &Path) -> Vec<String> {
        archive::entry_names(&mut File::open(path).expect("開けること")).expect("読めること")
    }

    #[test]
    fn zip_と_uar_を書いて読み戻せる() {
        let d = tmp("ok");
        let b = bank(&d);
        let files = tree::build(&b, Profile::Both).expect("組み立てられること");
        let w = stage(&b, &files, Profile::Both, &d.join("exports"))
            .expect("書けること")
            .publish("000001-v1")
            .expect("移せること")
            .keep();
        assert!(w.zip.is_file());
        assert!(w.uar.is_file());

        // UAR だけが install.txt を持つ（`REQ-J6VJAN`）。
        let (zip, uar) = (names(&w.zip), names(&w.uar));
        assert!(!zip.contains(&"install.txt".to_owned()));
        assert!(uar.contains(&"install.txt".to_owned()));
        assert_eq!(zip.len() + 1, uar.len(), "他の中身は同じ");
        for name in &zip {
            assert!(name.starts_with("koeru/"), "{name}");
            assert!(name.is_ascii(), "{name}");
        }
    }

    /// 同じ入力から同じ ZIP が出る（`REQ-E87SAD`）。 2回書き出して、どちらもバイト単位で一致する。
    #[test]
    fn 同じ入力を2回書き出すと_zip_も_uar_もバイト単位で一致する() {
        let d = tmp("golden");
        let b = bank(&d);
        let files = tree::build(&b, Profile::Both).expect("組み立てられること");
        let a = stage(&b, &files, Profile::Both, &d.join("first")).expect("書けること");
        let c = stage(&b, &files, Profile::Both, &d.join("second")).expect("書けること");
        assert_eq!(
            fs::read(&a.pending.zip).expect("読めること"),
            fs::read(&c.pending.zip).expect("読めること"),
            "ZIP"
        );
        assert_eq!(
            fs::read(&a.pending.uar).expect("読めること"),
            fs::read(&c.pending.uar).expect("読めること"),
            "UAR"
        );
    }

    /// 配布 WAV は、マスターを 16 bit へ落としたものとバイト単位で一致する
    /// （`REQ-EN4WFF`、`REQ-BSEF8W`）。 WAV は無圧縮で入るので、ZIP の中にそのまま現れる。
    #[test]
    fn zip_の中の配布_wav_はマスターから作った16ビットそのもの() {
        let d = tmp("bits");
        let b = bank(&d);
        let files = tree::build(&b, Profile::Both).expect("組み立てられること");
        let staged = stage(&b, &files, Profile::Both, &d.join("exports")).expect("書けること");
        let zip = fs::read(&staged.pending.zip).expect("読めること");

        for s in b.subbanks.iter().flat_map(|s| &s.samples) {
            let read = read_master(&s.master);
            let want = wav::distribution_bytes(&read.samples, true);
            let info = wav::parse_header(&want).expect("ヘッダを読めること");
            assert!(info.is_distribution(), "44100 Hz / 16 bit / モノラル");
            assert!(
                zip.windows(want.len()).any(|w| w == want.as_slice()),
                "{} が ZIP の中にそのまま入っている",
                s.file
            );
        }
    }

    /// `INV-A8G31S`。読み戻しに通らないものを残さない。
    #[test]
    fn 検証に落ちたらファイルを残さない() {
        let d = tmp("discard");
        let b = bank(&d);
        let mut files = tree::build(&b, Profile::Both).expect("組み立てられること");
        // 必須ファイルを1つ抜く。読み戻しで MissingFile になる。
        files.retain(|f| f.path != "character.txt");

        let exports = d.join("exports");
        let e = stage(&b, &files, Profile::Both, &exports).expect_err("落ちること");
        assert_eq!(e.code(), "archive.missing_file");
        assert!(listing(&exports).is_empty());
    }

    /// 書いている途中でマスターが読めなくなっても、半端な ZIP を残さず、前の回に触らない。
    #[test]
    fn 素材が読めなくなったらファイルを残さない() {
        let d = tmp("vanished");
        let b = bank(&d);
        let files = tree::build(&b, Profile::Both).expect("組み立てられること");
        let exports = exports_with(&d, &["000001-v1.zip", "000001-v1.uar"]);
        let before = listing(&exports);
        // 組み立てたあとで、マスターの1本が消える。
        fs::remove_file(&b.subbanks[1].samples[2].master).expect("消せること");

        let e = stage(&b, &files, Profile::Both, &exports).expect_err("落ちること");
        assert_eq!(e.code(), "wav.io_failed");
        assert_eq!(listing(&exports), before);
    }

    /// `dir` の直下の名前と中身。 ディレクトリの中身は `None`。
    fn listing(dir: &Path) -> BTreeMap<String, Option<Vec<u8>>> {
        fs::read_dir(dir)
            .expect("読めること")
            .map(|e| {
                let e = e.expect("読めること");
                let name = e.file_name().into_string().expect("名前");
                (name, fs::read(e.path()).ok())
            })
            .collect()
    }

    /// `files` を、名前と同じ中身で置いた `exports/`。
    fn exports_with(d: &Path, files: &[&str]) -> PathBuf {
        let exports = d.join("exports");
        fs::create_dir_all(&exports).expect("作れること");
        for name in files {
            fs::write(exports.join(name), name).expect("書けること");
        }
        exports
    }

    fn staged(d: &Path, exports: &Path) -> Staged {
        let b = bank(d);
        let files = tree::build(&b, Profile::Both).expect("組み立てられること");
        stage(&b, &files, Profile::Both, exports).expect("書けること")
    }

    /// 書いたあとで番号を引くのに落ちると、仮の名前が残っていた。
    #[test]
    fn 移さずに手放すと仮の名前は残らない() {
        let d = tmp("unpublished");
        let exports = d.join("exports");
        let s = staged(&d, &exports);
        assert_eq!(listing(&exports).len(), 2, "前提: 仮の名前に2つある");
        drop(s);
        assert!(listing(&exports).is_empty());
    }

    #[test]
    fn 前の回が残した仮の名前は作り直す() {
        let d = tmp("stale");
        let exports = exports_with(&d, &["pending.zip", "pending.uar"]);
        let w = staged(&d, &exports)
            .publish("000001-v1")
            .expect("移せること")
            .keep();
        assert!(names(&w.zip).contains(&"koeru/character.txt".to_owned()));
        let left: Vec<String> = listing(&exports).into_keys().collect();
        assert_eq!(left, ["000001-v1.uar", "000001-v1.zip"]);
    }

    /// 台帳の記録に落ちた回。 記録の無いファイルを残さず、前からあったものは元に戻す。
    #[test]
    fn 記録せずに手放すと同じ名前のファイルが元に戻る() {
        let d = tmp("unrecorded");
        let exports = exports_with(&d, &["000001-v1.zip", "000002-v1.zip", "000002-v1.uar"]);
        let before = listing(&exports);
        let p = staged(&d, &exports)
            .publish("000002-v1")
            .expect("移せること");
        assert!(names(&p.written.zip).contains(&"koeru/character.txt".to_owned()));
        drop(p);
        assert_eq!(listing(&exports), before);
    }

    #[test]
    fn 確定すると同じ名前の孤児は置き換わり_よけたものも残らない() {
        let d = tmp("orphan");
        let exports = exports_with(&d, &["000001-v1.zip", "000002-v1.zip", "000002-v1.uar"]);
        let w = staged(&d, &exports)
            .publish("000002-v1")
            .expect("移せること")
            .keep();
        assert!(names(&w.zip).contains(&"koeru/character.txt".to_owned()));
        assert!(names(&w.uar).contains(&"install.txt".to_owned()));
        let left: Vec<String> = listing(&exports).into_keys().collect();
        assert_eq!(left, ["000001-v1.zip", "000002-v1.uar", "000002-v1.zip"]);
    }

    /// ZIP を移したあとで UAR だけ移せない。 片方だけの回を残さない（`DEC-7VG621`）。
    #[test]
    fn 片方しか移せなければ両方とも元に戻る() {
        let d = tmp("half");
        let exports = exports_with(&d, &["000001-v1.zip"]);
        fs::create_dir(exports.join("000001-v1.uar")).expect("作れること");
        fs::write(exports.join("000001-v1.uar/keep"), b"x").expect("書けること");
        let before = listing(&exports);

        let s = staged(&d, &exports);
        assert!(s.publish("000001-v1").is_err());
        assert_eq!(listing(&exports), before);
        assert!(exports.join("000001-v1.uar/keep").is_file());
    }

    #[test]
    fn 書き出し先が途中で消えたら失敗を返す() {
        let d = tmp("gone");
        let exports = d.join("exports");
        let s = staged(&d, &exports);
        fs::remove_dir_all(&exports).expect("消せること");
        assert!(s.publish("000001-v1").is_err());
        assert!(!exports.exists());
    }

    #[test]
    fn 書き出し先を作れなければ前からあるものに触らない() {
        let d = tmp("blocked");
        let b = bank(&d);
        let files = tree::build(&b, Profile::Both).expect("組み立てられること");
        let exports = d.join("exports");
        fs::write(&exports, b"file").expect("書けること");
        stage(&b, &files, Profile::Both, &exports).expect_err("落ちること");
        assert_eq!(fs::read(&exports).expect("読めること"), b"file");
    }

    #[test]
    fn ヘッダの事実はファイルの在り方を言い分ける() {
        let d = tmp("probe");
        let ok = master(&d, "ok.wav", 44_100, &signal(1, 4410));
        let slow = master(&d, "slow.wav", 22_050, &signal(2, 2205));
        let empty = master(&d, "empty.wav", 44_100, &[]);
        let garbage = d.join("garbage.wav");
        fs::write(&garbage, b"RIFF....").expect("書けること");
        let cut = d.join("cut.wav");
        let mut bytes = fs::read(&ok).expect("読めること");
        bytes.truncate(bytes.len() - 8);
        fs::write(&cut, bytes).expect("書けること");

        assert_eq!(
            probe_master(&ok),
            MasterFact::Wav {
                rate_hz: 44_100,
                samples: 4410
            }
        );
        assert_eq!(
            probe_master(&slow),
            MasterFact::Wav {
                rate_hz: 22_050,
                samples: 2205
            }
        );
        assert_eq!(
            probe_master(&empty),
            MasterFact::Wav {
                rate_hz: 44_100,
                samples: 0
            }
        );
        assert_eq!(probe_master(&garbage), MasterFact::Unreadable);
        assert_eq!(probe_master(&cut), MasterFact::Unreadable, "宣言より短い");
        assert_eq!(probe_master(&d.join("nothing.wav")), MasterFact::Missing);
        assert_eq!(
            probe_master(&d),
            MasterFact::Missing,
            "ディレクトリは素材ではない"
        );
    }

    /// 検証が見る事実は、全部読んだときと同じ答えになる。 ヘッダだけにしても、
    /// 44100 でないマスターを書き出しの手前で止める（`REQ-GV2THK`）。
    #[test]
    fn 検証はヘッダの事実で_44100_でないマスターを止める() {
        let d = tmp("rate");
        let mut b = bank(&d);
        let ok = validate::validate(&b, Profile::Both, &master_facts(&b));
        assert!(ok.may_export(), "{:?}", ok.findings);

        let slow = master(&d, "slow.wav", 22_050, &signal(9, 22_050));
        b.subbanks[0].samples[0].master = slow;

        let report = validate::validate(&b, Profile::Both, &master_facts(&b));
        let kinds: Vec<&str> = report.findings.iter().map(|f| f.problem.kind()).collect();
        assert_eq!(kinds, ["package.wrong_sample_rate"]);
        assert!(!report.may_export());
    }

    /// 検証が要る事実は、全部読んだときのレートと長さと同じ。
    #[test]
    fn ヘッダの事実は全部読んだ結果と一致する() {
        let d = tmp("consistent");
        let b = bank(&d);
        for s in b.subbanks.iter().flat_map(|s| &s.samples) {
            let full = read_master(&s.master);
            assert_eq!(
                probe_master(&s.master),
                MasterFact::Wav {
                    rate_hz: full.rate_hz,
                    samples: full.samples.len() as u64
                }
            );
        }
    }
}
