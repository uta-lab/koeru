//! 落とさない観測の元（`DEC-RM0QCP`）。 直近の変化を番号つきで持ち、受け手が続きから読む。
//!
//! 持つのは決めた件数まで。 受け手を待たないので、遅れた受け手には欠けたことを知らせ、
//! そこから先を続ける。 欠けたぶんは Query で取り直す。

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use futures_util::StreamExt as _;
use futures_util::stream;
use tokio::sync::watch;
use uuid::Uuid;

/// 観測の流れ。 落とすと観測だけをやめ、見ていた作業は止まらない。
///
/// 引かれたときにはじめて次を読む。 引かない受け手のために溜めるものは無い。
pub type Watch<T> = stream::BoxStream<'static, T>;

/// 続きから読むための位置。 中身は「どの流れの何番目まで読んだか」で、consumer は解釈しない。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cursor {
    feed: Uuid,
    number: u64,
}

impl std::fmt::Display for Cursor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}:{}", self.feed, self.number)
    }
}

impl Cursor {
    fn parse(text: &str) -> Option<Self> {
        let (feed, number) = text.split_once(':')?;
        Some(Self {
            feed: Uuid::parse_str(feed).ok()?,
            number: number.parse().ok()?,
        })
    }
}

/// 受け手に届く1件。
#[derive(Debug, Clone, PartialEq)]
pub enum Seen<T> {
    Event {
        cursor: Cursor,
        value: T,
    },
    /// 続きが欠けた。 この流れは `resume_after` の続き（いちばん新しい1件から）へ進む。
    Gap {
        resume_after: Cursor,
    },
    /// 貸与が閉じた。 これが最後。
    LeaseClosed,
    /// 見ていたものが無い、または保持の期間を過ぎた。 これが最後。
    Gone,
}

impl<T: Send + 'static> Seen<T> {
    /// この1件だけで終わる流れ。
    pub(crate) fn only(self) -> Watch<Self> {
        stream::iter([self]).boxed()
    }
}

/// 変化の元。 落とすと、読んでいる側に [`Seen::Gone`] が届いて閉じる。
#[derive(Debug)]
pub(crate) struct Feed<T>(Arc<Shared<T>>);

#[derive(Debug)]
struct Shared<T> {
    id: Uuid,
    cap: usize,
    kept: Mutex<Kept<T>>,
    /// 変わったことだけを知らせる。 中身は `kept` を読む。
    moved: watch::Sender<()>,
}

#[derive(Debug)]
struct Kept<T> {
    /// 直近の変化。 末尾の番号が `latest`。
    events: VecDeque<T>,
    /// いちばん新しい番号。 1から。 0 は、まだ何も無い。
    latest: u64,
    ended: Option<Ended>,
}

#[derive(Debug, Clone, Copy)]
enum Ended {
    LeaseClosed,
    Gone,
}

impl<T> Shared<T> {
    fn kept(&self) -> MutexGuard<'_, Kept<T>> {
        // 中の操作は値の出し入れだけで、毒されても崩れない。
        self.kept.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn change(&self, run: impl FnOnce(&mut Kept<T>)) {
        {
            let mut kept = self.kept();
            if kept.ended.is_some() {
                return;
            }
            run(&mut kept);
        }
        self.moved.send_replace(());
    }

    fn cursor(&self, number: u64) -> Cursor {
        Cursor {
            feed: self.id,
            number,
        }
    }
}

impl<T> Feed<T> {
    /// 直近の `cap` 件を持つ。
    pub(crate) fn new(cap: usize) -> Self {
        Self(Arc::new(Shared {
            // 流れごとに振る。 別の流れの位置を、自分の続きと取り違えない。
            id: Uuid::new_v4(),
            cap,
            kept: Mutex::new(Kept {
                events: VecDeque::new(),
                latest: 0,
                ended: None,
            }),
            moved: watch::Sender::new(()),
        }))
    }

    pub(crate) fn push(&self, value: T) {
        self.0.change(|kept| {
            if kept.events.len() == self.0.cap {
                kept.events.pop_front();
            }
            kept.events.push_back(value);
            kept.latest += 1;
        });
    }

    /// 変わったが、何に変わったか言えない。 読んでいる側には欠けとして届く。
    pub(crate) fn lose(&self) {
        self.0.change(|kept| {
            kept.events.clear();
            kept.latest += 1;
        });
    }

    /// 貸与が閉じた。 ここまでの変化を渡してから閉じる。
    pub(crate) fn close(&self) {
        self.0.change(|kept| kept.ended = Some(Ended::LeaseClosed));
    }
}

impl<T: Clone + Send + 'static> Feed<T> {
    /// 続きを読む。 `after` が無ければ、いちばん新しい1件から。
    ///
    /// 読めない位置、別の流れの位置、もう持っていない位置は、欠けとして答える。
    /// 最後まで読んだとき、いちばん新しい1件が `is_last` ならそこで閉じる。
    pub(crate) fn follow(&self, after: Option<&str>, is_last: fn(&T) -> bool) -> Watch<Seen<T>> {
        let feed = Arc::clone(&self.0);
        let latest = feed.kept().latest;
        // 読み終えた番号。 `None` は、続きが分からない。
        let read = match after {
            None => latest.checked_sub(1),
            Some(text) => Cursor::parse(text)
                .filter(|c| c.feed == feed.id && c.number <= latest)
                .map(|c| c.number),
        };
        let moved = feed.moved.subscribe();
        stream::unfold(Some((feed, moved, read)), move |state| async move {
            let (feed, mut moved, read) = state?;
            loop {
                // 読む前に印を付ける。 読んだあとの変化で、必ずもう一度起きる。
                moved.borrow_and_update();
                match feed.next(read, is_last) {
                    Next::Seen(seen, read) => return Some((seen, Some((feed, moved, read)))),
                    Next::Last(seen) => return Some((seen, None)),
                    Next::Finished => return None,
                    Next::Wait => moved.changed().await.ok()?,
                }
            }
        })
        .boxed()
    }
}

enum Next<T> {
    Seen(Seen<T>, Option<u64>),
    Last(Seen<T>),
    Finished,
    Wait,
}

impl<T: Clone> Shared<T> {
    fn next(&self, read: Option<u64>, is_last: fn(&T) -> bool) -> Next<T> {
        let kept = self.kept();
        // 持っているのは `(gone, latest]`。
        let gone = kept.latest - kept.events.len() as u64;
        let Some(read) = read.filter(|read| *read >= gone) else {
            // いちばん新しい1件は、持っていれば欠けのあとに渡す。 それが終わりの状態なら、
            // 飛ばすと二度と届かない。
            let from = gone.max(kept.latest.saturating_sub(1));
            let resume_after = self.cursor(from);
            return Next::Seen(Seen::Gap { resume_after }, Some(from));
        };
        let unread = usize::try_from(read - gone).unwrap_or(usize::MAX);
        if let Some(value) = kept.events.get(unread) {
            let (cursor, value) = (self.cursor(read + 1), value.clone());
            return Next::Seen(Seen::Event { cursor, value }, Some(read + 1));
        }
        if kept.events.back().is_some_and(is_last) {
            return Next::Finished;
        }
        match kept.ended {
            Some(Ended::LeaseClosed) => Next::Last(Seen::LeaseClosed),
            Some(Ended::Gone) => Next::Last(Seen::Gone),
            None => Next::Wait,
        }
    }
}

impl<T> Drop for Feed<T> {
    fn drop(&mut self) {
        self.0.change(|kept| kept.ended = Some(Ended::Gone));
    }
}

#[cfg(test)]
mod tests {
    use futures_util::FutureExt as _;

    use super::*;

    /// いま届くものを全部読む。 まだ続くなら `false`。
    fn drain(watch: &mut Watch<Seen<u32>>) -> (Vec<Seen<u32>>, bool) {
        let mut all = Vec::new();
        // 進まなくなった流れは同じものを返し続ける。 溜めきる前に落とす。
        while all.len() < 100 {
            match watch.next().now_or_never() {
                Some(Some(seen)) => all.push(seen),
                Some(None) => return (all, true),
                None => return (all, false),
            }
        }
        panic!("流れが尽きない: {:?}", &all[..8]);
    }

    fn event(feed: &Feed<u32>, number: u64, value: u32) -> Seen<u32> {
        let cursor = feed.0.cursor(number);
        Seen::Event { cursor, value }
    }

    fn gap(feed: &Feed<u32>, number: u64) -> Seen<u32> {
        let resume_after = feed.0.cursor(number);
        Seen::Gap { resume_after }
    }

    fn feed(cap: usize, values: impl IntoIterator<Item = u32>) -> Feed<u32> {
        let feed = Feed::new(cap);
        for v in values {
            feed.push(v);
        }
        feed
    }

    const NEVER: fn(&u32) -> bool = |_| false;

    #[test]
    fn 最初はいちばん新しい1件から_以後の変化を順に読む() {
        let f = feed(8, [10, 20]);
        let mut w = f.follow(None, NEVER);
        assert_eq!(drain(&mut w), (vec![event(&f, 2, 20)], false));
        f.push(30);
        f.push(40);
        let want = vec![event(&f, 3, 30), event(&f, 4, 40)];
        assert_eq!(drain(&mut w), (want, false));
    }

    #[test]
    fn 位置を渡すと_その続きから欠けずに読む() {
        let f = feed(8, [10, 20, 30]);
        let after = f.0.cursor(1).to_string();
        let mut w = f.follow(Some(&after), NEVER);
        let want = vec![event(&f, 2, 20), event(&f, 3, 30)];
        assert_eq!(drain(&mut w), (want, false));
        // 最後まで読んでいれば、次の変化まで何も届かない。
        let after = f.0.cursor(3).to_string();
        assert_eq!(
            drain(&mut f.follow(Some(&after), NEVER)),
            (Vec::new(), false)
        );
    }

    #[test]
    fn 遅れた受け手には欠けたことが届き_そこから先を続ける() {
        let f = feed(2, [1]);
        let mut w = f.follow(None, NEVER);
        drain(&mut w);
        for v in 2..=5 {
            f.push(v);
        }
        assert_eq!(f.0.kept().events.len(), 2, "持つ数は増えない");
        assert_eq!(drain(&mut w), (vec![gap(&f, 4), event(&f, 5, 5)], false));
        f.push(6);
        assert_eq!(drain(&mut w), (vec![event(&f, 6, 6)], false));
    }

    #[test]
    fn 続きにできない位置は_どれも欠けとして答える() {
        let f = feed(2, [1, 2, 3, 4]);
        let other = feed(2, [1, 2, 3, 4]).0.cursor(3).to_string();
        let old = f.0.cursor(1).to_string();
        let ahead = f.0.cursor(5).to_string();
        for after in [old, ahead, other, "読めない".to_owned()] {
            let mut w = f.follow(Some(&after), NEVER);
            let want = vec![gap(&f, 3), event(&f, 4, 4)];
            assert_eq!(drain(&mut w), (want, false), "{after}");
        }
        // まだ持っている位置は欠けにしない。
        let held = f.0.cursor(2).to_string();
        assert_eq!(drain(&mut f.follow(Some(&held), NEVER)).0.len(), 2);
    }

    /// 受け手は欠けたところで取り直し、`resume_after` から見直すことがある。
    #[test]
    fn 欠けたあとで見直しても_終わりの1件が届いて閉じる() {
        let is_last: fn(&u32) -> bool = |v| *v == 9;
        let f = feed(2, [1, 2, 3, 9]);
        let old = f.0.cursor(1).to_string();
        let mut w = f.follow(Some(&old), is_last);
        let Some(Some(Seen::Gap { resume_after })) = w.next().now_or_never() else {
            panic!("欠けが届くこと");
        };
        let mut again = f.follow(Some(&resume_after.to_string()), is_last);
        for w in [&mut w, &mut again] {
            assert_eq!(drain(w), (vec![event(&f, 4, 9)], true));
        }
    }

    #[test]
    fn 何に変わったか言えないときは_欠けになる() {
        let f = feed(8, [1]);
        let mut w = f.follow(None, NEVER);
        drain(&mut w);
        f.lose();
        assert_eq!(drain(&mut w), (vec![gap(&f, 2)], false));
        assert_eq!(drain(&mut f.follow(None, NEVER)), (vec![gap(&f, 2)], false));
    }

    #[test]
    fn 閉じる前の変化を渡してから閉じる() {
        let f = feed(8, [1]);
        let mut w = f.follow(None, NEVER);
        f.push(2);
        f.close();
        f.push(3);
        let want = vec![event(&f, 1, 1), event(&f, 2, 2), Seen::LeaseClosed];
        assert_eq!(drain(&mut w), (want, true));
        let mut w = f.follow(None, NEVER);
        drop(f);
        assert_eq!(drain(&mut w).0.last(), Some(&Seen::LeaseClosed));
    }

    #[test]
    fn 元が落ちると_無くなったと答えて閉じる() {
        let f = feed(8, []);
        let mut w = f.follow(Some(&f.0.cursor(0).to_string()), NEVER);
        assert_eq!(drain(&mut w), (Vec::new(), false));
        drop(f);
        assert_eq!(drain(&mut w), (vec![Seen::Gone], true));
    }

    #[test]
    fn 最後の1件まで読むと閉じ_続きが来ていれば閉じない() {
        let f = feed(8, [1, 9]);
        let is_last: fn(&u32) -> bool = |v| *v == 9;
        let mut w = f.follow(None, is_last);
        assert_eq!(drain(&mut w), (vec![event(&f, 2, 9)], true));
        f.push(1);
        let after = f.0.cursor(1).to_string();
        let mut w = f.follow(Some(&after), is_last);
        let want = vec![event(&f, 2, 9), event(&f, 3, 1)];
        assert_eq!(drain(&mut w), (want, false));
    }
}
