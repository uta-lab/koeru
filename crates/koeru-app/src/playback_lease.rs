//! 単一の出力枠（`T06d`、`DEC-7E2BE7`）。
//!
//! 音高提示・基準音・試唱・録れたテイクの再生・曲の試唱は、どれも同じ
//! 出力枠を取り合う。 新しい出力を始めるときは、必ず前の出力を止めてから
//! 始める——重ねると、いま聴いているのがどちらの音か分からなくなる。
//!
//! 曲の試唱（[`Output::Song`]）は単発の再生と違い、背後で合成し続ける
//! 仕事（`JobRuntime` の試唱 lane。[`Running`]）を持つ。 これを止める順序は、もともと
//! `Studio::stop_preview` が持っていたものと同じ——合図 → 再生 → 合成の
//! 待ち合わせ。 満杯のリングへの継ぎ足しで待っている合成の仕事は、
//! 再生（`stream`）を先に落とせば、その待ちが抜ける。 合成を先に待つと、
//! 鳴らして空くまで待つことになる。
//!
//! 落ちる順は宣言順に頼らず [`crate::capture_lease::DropFirst`] へ寄せてある
//! （そちらが持つ Pump → Capture の骨格そのもの）。 合図は `Drop` の本体で
//! `.second()` を借りて先に呼び、そのあと自然に `first`（再生）→
//! `second`（合成の待ち合わせ）の順で落ちる。
//!
//! 前景に積んである仕事（試唱の前処理の取消。`JobRuntime::cancel`）はここでは持たない。
//! 出力の資源ではなく `Studio` が持つ背後の仕事の話なので、境界を混ぜない
//! ——「曲を止めると、積んである合成の前処理も捨てる」という規則は
//! `Studio::stop_preview` 側にコメントで残す。

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use futures_util::StreamExt as _;
use futures_util::stream;
use koeru_audio::backend::current as mac;
use koeru_runtime::audio::{PlaybackEnd, PlaybackId, PlaybackSeen, Watch};
use tokio::sync::watch;

use crate::capture_lease::DropFirst;
use crate::preview::Running;

/// 標本数とレートから、鳴る長さ（ミリ秒）を出す。
pub(crate) fn clip_ms(samples: usize, rate_hz: u32) -> f64 {
    f64::from(u32::try_from(samples).unwrap_or(u32::MAX)) * 1000.0 / f64::from(rate_hz.max(1))
}

/// 再生1回ぶん。
///
/// 鳴り終わりは鳴らし始めてからの時刻で数える。 出力の callback が読んだ位置ではないので、
/// 出力の遅れのぶん先に終わったと言う。
#[derive(Debug, Clone, Copy)]
pub struct Clip {
    pub id: PlaybackId,
    pub duration_ms: f64,
    started: Instant,
}

impl Clip {
    #[must_use]
    pub fn is_playing(&self) -> bool {
        self.position_ms() < self.duration_ms
    }

    fn position_ms(&self) -> f64 {
        self.started.elapsed().as_secs_f64() * 1000.0
    }
}

/// 再生の経過を知らせる間隔（`DEC-RM0QCP`）。
const PROGRESS: Duration = Duration::from_millis(50);

/// 覚えておく再生の数。 購読が届く前に鳴り終わっても、終わり方を答えられるようにする。
const REMEMBERED: usize = 8;

/// 最近の再生を、`Studio` のロックの外から読む持ち手。
///
/// 覚えるのは [`REMEMBERED`] 件まで。 読む側は時刻と終わり方だけを見るので、購読を
/// 付けても外しても再生には触らない。
#[derive(Debug, Clone, Default)]
pub struct PlaybackLog(Arc<Mutex<VecDeque<Logged>>>);

#[derive(Debug, Clone)]
struct Logged {
    clip: Clip,
    /// 終わり方。 鳴り終わりは時刻で分かるので、止めるか差し替えるまで `None` のまま。
    end: watch::Receiver<Option<PlaybackEnd>>,
}

impl PlaybackLog {
    fn push(&self, logged: Logged) {
        let mut log = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if log.len() == REMEMBERED {
            log.pop_front();
        }
        log.push_back(logged);
    }

    /// 再生の経過。 位置は引かれたときに読むので、受け手が遅れても溜まらない。
    ///
    /// 覚えていない再生は、止まったものとして答える。
    pub fn events(&self, id: PlaybackId) -> Watch<PlaybackSeen> {
        let found = {
            let log = self.0.lock().unwrap_or_else(PoisonError::into_inner);
            log.iter().find(|l| l.clip.id == id).cloned()
        };
        let Some(Logged { clip, end }) = found else {
            return stream::iter([PlaybackSeen::Ended(PlaybackEnd::Stopped)]).boxed();
        };
        // 最初の1件は待たずに、いまの位置を言う。
        stream::unfold(Some((end, false)), move |state| async move {
            let (mut end, sent) = state?;
            if sent {
                let left = (clip.duration_ms - clip.position_ms()).max(0.0) / 1000.0;
                let wait = PROGRESS.min(Duration::from_secs_f64(left));
                // 止められたら、間隔を待たずに起きる。
                let _ = tokio::time::timeout(wait, end.changed()).await;
            }
            let ended = *end.borrow();
            let ended = ended.or((!clip.is_playing()).then_some(PlaybackEnd::Completed));
            Some(match ended {
                Some(end) => (PlaybackSeen::Ended(end), None),
                None => {
                    let position_ms = clip.position_ms().min(clip.duration_ms);
                    (PlaybackSeen::Progress { position_ms }, Some((end, true)))
                }
            })
        })
        .boxed()
    }
}

/// 鳴らしている再生。 落とすと、終わり方を [`PlaybackLog`] の読み手へ知らせる。
#[derive(Debug)]
struct Sounding {
    clip: Clip,
    end: watch::Sender<Option<PlaybackEnd>>,
}

impl Drop for Sounding {
    fn drop(&mut self) {
        let end = if self.clip.is_playing() {
            PlaybackEnd::Stopped
        } else {
            PlaybackEnd::Completed
        };
        self.end.send_replace(Some(end));
    }
}

/// いま鳴っている出力。1つだけ持てる。
#[derive(Debug)]
enum Output {
    /// 単発の再生（音高提示・基準音・試唱・テイクの再生・回り込みの検査）。
    ///
    /// 中身を読まない。 持つ理由は `Drop` で止まることだけ
    /// ——差し替え・`stop` で `Option` を書き換えると、古い方が自然に落ちる。
    #[allow(dead_code, reason = "RAII で持つだけ。中身は読まず Drop だけを使う")]
    Clip(mac::Playback),
    /// 継ぎ足しながら鳴らす曲の試唱（`REQ-XY15X1`）。 落ちる順は再生 → 合成の待ち合わせ。
    Song(DropFirst<mac::Playback, Running>),
}

impl Drop for Output {
    fn drop(&mut self) {
        if let Self::Song(resources) = self {
            // 合図を先に立てる。 資源そのものは、この関数から戻ったあと
            // `resources`（`DropFirst`）が再生 → 合成の待ち合わせの順で落とす。
            resources.second().cancel();
        }
    }
}

/// 単一の出力枠。 `Studio` はこれを1つだけ持つ。
#[derive(Debug, Default)]
pub struct PlaybackLease {
    current: Option<Output>,
    /// いまの再生。 曲の試唱も持つ。 契約の停止は、この id で相手を指す。
    clip: Option<Sounding>,
    log: PlaybackLog,
}

impl PlaybackLease {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// いまの再生。 鳴り終わっていても、次に差し替えるまで残る。
    #[must_use]
    pub fn clip(&self) -> Option<Clip> {
        self.clip.as_ref().map(|s| s.clip)
    }

    /// 最近の再生の持ち手。 出力枠の寿命で1つなので、差し替えのたびに取り直さない。
    #[must_use]
    pub fn log(&self) -> PlaybackLog {
        self.log.clone()
    }

    /// いまの出力を止める。 曲を歌わせていれば、その合成も止まる。
    ///
    /// 次の出力を作る前に呼ぶ（`mac::play` は失敗しうるので、成否に関わらず
    /// 前の出力を止めておきたい呼び出し側のために、差し替えとは別の手にしてある）。
    pub fn stop(&mut self) {
        self.clip = None;
        self.current = None;
    }

    /// 単発の再生に差し替える。 前の出力を止めるのは呼び出し側の役目
    /// （[`Self::stop`]）——ここでは差し替えるだけ。
    pub fn set_clip(&mut self, playback: mac::Playback, duration_ms: f64) {
        self.sound(duration_ms);
        self.current = Some(Output::Clip(playback));
    }

    /// テスト用。 OS の出力を開かずに、鳴らし始めたことだけを覚える。
    #[cfg(any(test, feature = "test-hooks"))]
    pub(crate) fn set_silent(&mut self, duration_ms: f64) {
        self.sound(duration_ms);
    }

    /// 鳴らし始めたことを覚え、その再生の id を返す。
    fn sound(&mut self, duration_ms: f64) -> PlaybackId {
        let clip = Clip {
            id: PlaybackId::generate(),
            duration_ms,
            started: Instant::now(),
        };
        let (end, ended) = watch::channel(None);
        self.log.push(Logged { clip, end: ended });
        self.clip = Some(Sounding { clip, end });
        clip.id
    }

    /// 曲の試唱に差し替える。 前提は [`Self::set_clip`] と同じ。
    pub fn set_song(
        &mut self,
        stream: mac::Playback,
        running: Running,
        duration_ms: f64,
    ) -> PlaybackId {
        let id = self.sound(duration_ms);
        self.current = Some(Output::Song(DropFirst::new(stream, running)));
        id
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 新規のレースは何も鳴っていない() {
        let lease = PlaybackLease::new();
        assert!(lease.current.is_none());
    }

    /// 鳴らしてから終わるまでに流れたものを全部読む。
    fn seen(events: Watch<PlaybackSeen>) -> Vec<PlaybackSeen> {
        tauri::async_runtime::block_on(events.collect())
    }

    #[test]
    fn 鳴り終わると_進みのあとに終わりを1件流して閉じる() {
        let mut lease = PlaybackLease::new();
        lease.sound(120.0);
        let id = lease.clip().expect("鳴らしている").id;
        let all = seen(lease.log().events(id));
        let (last, progress) = all.split_last().expect("終わりがある");
        assert_eq!(*last, PlaybackSeen::Ended(PlaybackEnd::Completed));
        // 何件届くかは言わない。 混んだ機械では、待つあいだに鳴り終わる。
        let positions: Vec<f64> = progress
            .iter()
            .map(|p| match p {
                PlaybackSeen::Progress { position_ms } => *position_ms,
                PlaybackSeen::Ended(_) => panic!("途中で終わった: {all:?}"),
            })
            .collect();
        assert!(positions.is_sorted(), "{positions:?}");
        // 終わってから購読しても、終わり方を答える。 差し替えたあとも変わらない。
        let completed = [PlaybackSeen::Ended(PlaybackEnd::Completed)];
        assert_eq!(seen(lease.log().events(id)), completed);
        lease.sound(1_000.0);
        assert_eq!(seen(lease.log().events(id)), completed);
    }

    /// 曲を歌わせたとき（[`PlaybackLease::set_song`]）に返すのも、この名前。
    #[test]
    fn 鳴らし始めに返した名前が_差し替えるまでいまの再生を指す() {
        let mut lease = PlaybackLease::new();
        let sung = lease.sound(600_000.0);
        assert_eq!(lease.clip().map(|c| c.id), Some(sung));
        let next = lease.sound(600_000.0);
        assert_ne!(sung, next);
        assert_eq!(lease.clip().map(|c| c.id), Some(next));
        lease.stop();
        assert!(lease.clip().is_none());
    }

    #[test]
    fn 止めるとすぐに終わりが届き_購読をやめても再生は止まらない() {
        let mut lease = PlaybackLease::new();
        lease.sound(600_000.0);
        let id = lease.clip().expect("鳴らしている").id;
        let log = lease.log();

        // 進みは繰り返し届く。 読み終えると購読は落ちる。
        let progress = seen(log.events(id).take(2).boxed());
        assert!(
            matches!(progress[..], [PlaybackSeen::Progress { position_ms: a }, PlaybackSeen::Progress { position_ms: b }] if a < b),
            "{progress:?}"
        );
        assert!(lease.clip().is_some_and(|c| c.is_playing()));

        let waiting = std::thread::spawn(move || seen(log.events(id)));
        std::thread::sleep(Duration::from_millis(20));
        lease.stop();
        let all = waiting.join().expect("終わること");
        assert_eq!(all.last(), Some(&PlaybackSeen::Ended(PlaybackEnd::Stopped)));
    }

    #[test]
    fn 覚える数には上限があり_忘れた再生は止まったものと答える() {
        let mut lease = PlaybackLease::new();
        lease.sound(600_000.0);
        let first = lease.clip().expect("鳴らしている").id;
        for _ in 0..REMEMBERED {
            lease.sound(600_000.0);
        }
        assert_eq!(
            lease.log.0.lock().expect("毒されていない").len(),
            REMEMBERED
        );
        for id in [first, PlaybackId::generate()] {
            assert_eq!(
                seen(lease.log().events(id)),
                [PlaybackSeen::Ended(PlaybackEnd::Stopped)]
            );
        }
    }

    #[test]
    // 見るのは代入そのものが前の値を落とすことで、`current` を読み直さない。
    #[allow(unused_assignments, reason = "再代入で前の値が落ちることを見る試験")]
    fn 差し替えると前の出力が落ちる() {
        // `mac::Playback` は実機が要るので作れない。 差し替えが前の値を
        // 落とすことは `Option` への再代入がふつうに持つ性質で、ここでは
        // その代入そのものを、実機を積む代わりに素の値で確かめる。
        let log: Arc<Mutex<Vec<&'static str>>> = Arc::new(Mutex::new(Vec::new()));
        struct Spy(Arc<Mutex<Vec<&'static str>>>, &'static str);
        impl Drop for Spy {
            fn drop(&mut self) {
                self.0.lock().expect("ロックを取れる").push(self.1);
            }
        }
        let mut current = Some(Spy(Arc::clone(&log), "old"));
        current = Some(Spy(Arc::clone(&log), "new"));
        drop(current);
        assert_eq!(*log.lock().expect("ロックを取れる"), vec!["old", "new"]);
    }

    /// `Output::Song` が使う骨格——合図（cancel 相当）を先に立て、そのあと
    /// `DropFirst` の宣言順（`first` → `second`）で落ちること。
    ///
    /// 実際の `mac::Playback` / `Running` は実機が要るので、
    /// `crate::capture_lease::DropFirst` を汎用の資源で試す
    /// （`capture_lease` 自身の試験と同じ考え方）。
    #[test]
    fn 曲の出力は合図してから再生_合成の順で落ちる() {
        let log: Arc<Mutex<Vec<&'static str>>> = Arc::new(Mutex::new(Vec::new()));

        struct Spy(Arc<Mutex<Vec<&'static str>>>, &'static str);
        impl Drop for Spy {
            fn drop(&mut self) {
                self.0.lock().expect("ロックを取れる").push(self.1);
            }
        }

        /// `Running` の代わり。 `cancel()` を持ち、`Drop` でも同じことをする
        /// （`preview::Running` 自身の `Drop` が cancel してから join するのと同じ形）。
        struct FakeRunning(Arc<Mutex<Vec<&'static str>>>);
        impl FakeRunning {
            fn cancel(&self) {
                self.0.lock().expect("ロックを取れる").push("cancel");
            }
        }
        impl Drop for FakeRunning {
            fn drop(&mut self) {
                self.cancel();
                self.0.lock().expect("ロックを取れる").push("running");
            }
        }

        {
            let resources = DropFirst::new(
                Spy(Arc::clone(&log), "stream"),
                FakeRunning(Arc::clone(&log)),
            );
            // `Output::drop` がここで呼ぶもの。
            resources.second().cancel();
            // resources はここで落ち、`stream` → `FakeRunning`（cancel してから
            // 待ち合わせる）の順になる。
        }

        let seen = log.lock().expect("ロックを取れる").clone();
        assert_eq!(seen.first(), Some(&"cancel"), "合図が最初: {seen:?}");
        let stream_at = seen.iter().position(|s| *s == "stream").expect("stream");
        let running_at = seen.iter().position(|s| *s == "running").expect("running");
        assert!(
            stream_at < running_at,
            "stream が running より先に落ちる: {seen:?}"
        );
    }
}
