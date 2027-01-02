//! 確認キューを台帳と繋ぐ（`REQ-585TAP`、`REQ-2MGP75`、`REQ-1ZH3EF`, `REQ-SPXC84`）。
//!
//! 状態機械そのものは [`koeru_align::review::ReviewQueue`] が持ち、
//! その正本は `meta/specs/requirements/align-review.fsl`。ここがするのは、
//! 書き出しの関門（[`require_reviewed`]、[`require_repaired`]）と、5値の名前の変換
//! （[`slot_of`] / [`slot_name`]）だけ。
//!
//! 台帳から組み直す本体と、確認の操作と書き戻しは `koeru-runtime` にある（T13）。
//! 旧いコマンドと GraphQL が同じ関数を通る。 ここの再輸出は、`crate::review::…` の
//! 経路を保つためのもの。
//!
//! # 正本は台帳
//!
//! oto はプロジェクトのデータで、DB を正とする（`REQ-KRMEA8`）。
//! キューは開いている間だけ持つ写しで、遷移の可否を判定する係。
//! **判定をキューに任せ、値の保存を台帳に任せる。** 両方に判定を書くと、
//! 片方だけが `INV-7GK2P2`、`INV-A5TE05`、`INV-4Q5G7H`、`INV-PA4P17` を守る形になる。

use std::collections::HashMap;

use koeru_align::review::{ReviewError, ReviewQueue, Slot};
use koeru_core::db::Ledger;
use koeru_failure::Class;

use crate::error::{AppError, Result};

pub use koeru_runtime::review::{EntryKey, save_entry, save_mode};

/// 台帳からキューを組み直す。 本体は [`koeru_runtime::review::load`]。
///
/// 返るのは `(キュー, 鍵 → 書き戻す先のテイク)`。
/// 書き戻す先を別に持つのは、キューが鍵にしているのが（音高, 綴り）だけで、
/// どのテイクの行に書くかを知らないため。
pub fn load(ledger: &mut Ledger) -> Result<(ReviewQueue, HashMap<String, i32>)> {
    Ok(koeru_runtime::review::load(ledger)?)
}

/// 原音設定の確認が済んでいるか（`INV-4Q5G7H`）。 台帳は読むだけ。
///
/// # Errors
///
/// 切り出しの取れていない行がある、同じ名前の音が2つの回にある、確認が残っている、
/// 台帳を読めない。
pub(crate) fn require_reviewed(ledger: &mut Ledger, queue: &ReviewQueue) -> Result<()> {
    // 切り出しが1つも取れなかった行は、キューにも現れない（`INV-4Q5G7H`）。
    //
    // **発声が見つからなかったテイクも採用される。** そのテイクは
    // `oto_values` に1行も書かないので、キューが空でも書き出しから
    // 黙って落ちる。キューの関門はエントリしか見られないので、
    // ここで別に見る。
    let missing = ledger.adopted_rows_without_oto()?;
    if !missing.is_empty() {
        return Err(AppError::new(
            "review.missing_oto",
            Class::Rejected,
            format!("切り出しの取れていない行が {} 件ある", missing.len()),
        ));
    }
    // エイリアスが WAV をまたいで重なると、キューが片方を落とす。
    // 落ちたほうは確認もされず `oto.ini` にも出ない。
    let conflicting = ledger.adopted_conflicting_aliases()?;
    if !conflicting.is_empty() {
        return Err(AppError::new(
            "review.conflicting_alias",
            Class::Rejected,
            format!("別の回と同じ名前の音が {} 件ある", conflicting.len()),
        ));
    }
    if !queue.all_confirmed() {
        return Err(AppError::from_failure(ReviewError::ReviewPending));
    }
    Ok(())
}

/// 書き出し前の検証で直すところが残っていないか（`REQ-JM8TNV`）。 台帳は読むだけ。
///
/// 旧い書き出しは、その場で直してから包んでいた。 計画は project を変えないので、直しが
/// 要るなら先に検証（`validateEntries`）を通してもらう。
///
/// # Errors
///
/// 直すところが残っている、台帳を読めない。
pub(crate) fn require_repaired(ledger: &mut Ledger) -> Result<()> {
    let left = koeru_runtime::review::check_otos(ledger)?
        .iter()
        .filter(|c| c.unrepairable || c.repaired != c.entry.oto)
        .count();
    if left > 0 {
        return Err(AppError::new(
            "review.unvalidated",
            Class::Rejected,
            format!("書き出し前の検証で直すところが {left} 件残っている"),
        ));
    }
    Ok(())
}

/// 画面から来る5値の名前を [`Slot`] へ。
///
/// 知らない名前は `None`。 既定へ倒さない——倒すと、打ち間違えた名前が
/// オフセットを書き換える。
#[must_use]
pub fn slot_of(name: &str) -> Option<Slot> {
    match name {
        "offset" => Some(Slot::Offset),
        "consonant" => Some(Slot::Consonant),
        "cutoff" => Some(Slot::Cutoff),
        "preutterance" => Some(Slot::Preutterance),
        "overlap" => Some(Slot::Overlap),
        _ => None,
    }
}

/// [`Slot`] を画面へ渡す名前へ。[`slot_of`] の裏。
#[must_use]
pub const fn slot_name(s: Slot) -> &'static str {
    match s {
        Slot::Offset => "offset",
        Slot::Consonant => "consonant",
        Slot::Cutoff => "cutoff",
        Slot::Preutterance => "preutterance",
        Slot::Overlap => "overlap",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use koeru_align::review::EntryState;

    #[test]
    fn 名前と_slot_が往復する() {
        for s in Slot::ALL {
            assert_eq!(slot_of(slot_name(s)), Some(s));
        }
    }

    /// 知らない名前は倒さない。
    #[test]
    fn 知らない名前は弾く() {
        assert_eq!(slot_of("offsett"), None);
        assert_eq!(slot_of(""), None);
    }

    /// 鍵は往復する（`DEC-P4KK0K`）。
    #[test]
    fn 鍵が往復する() {
        for (tone, alias) in [(60, "か"), (55, "- あ"), (127, "a k"), (0, "aー")] {
            let k = EntryKey::new(tone, alias);
            let back = EntryKey::parse(&k.handle()).expect("読み戻せる");
            assert_eq!(back, k);
            assert_eq!(back.alias(), alias);
            assert_eq!(back.tone(), tone);
        }
    }

    /// 壊れた鍵は既定へ倒さない。
    ///
    /// 倒すと、画面から来た鍵が別のエントリを書き換える。
    #[test]
    fn 形の違う鍵は読まない() {
        assert_eq!(EntryKey::parse("か"), None, "区切りが無い");
        assert_eq!(EntryKey::parse("か\u{1f}C4"), None, "音高が数でない");
        assert_eq!(EntryKey::parse(""), None);
    }

    /// 単音階の並びは綴り順のまま（`REQ-75FAYQ`）。
    ///
    /// 音高を先に置くと、音階を増やしただけで `oto.ini` の行順が入れ替わる。
    #[test]
    fn 単音階の鍵は綴り順に並ぶ() {
        let mut keys: Vec<String> = ["さ", "あ", "か"]
            .into_iter()
            .map(|a| EntryKey::new(60, a).handle())
            .collect();
        keys.sort();
        let aliases: Vec<String> = keys
            .iter()
            .map(|k| EntryKey::parse(k).expect("読める").alias().to_owned())
            .collect();
        assert_eq!(aliases, ["あ", "か", "さ"]);
    }

    /// 同じ綴りでも音高が違えば別の鍵（`DEC-P4KK0K`）。
    ///
    /// 数の順に並ぶ。 桁を揃えていないと `110` が `62` より前に来る。
    #[test]
    fn 音高が違えば別の鍵() {
        let mut keys: Vec<String> = [62, 110, 55]
            .into_iter()
            .map(|t| EntryKey::new(t, "あ").handle())
            .collect();
        keys.sort();
        keys.dedup();
        assert_eq!(keys.len(), 3, "潰れない");
        let tones: Vec<i32> = keys
            .iter()
            .map(|k| EntryKey::parse(k).expect("読める").tone())
            .collect();
        assert_eq!(tones, [55, 62, 110]);
    }

    /// 採用テイクが1つだけある台帳を作る。返るのは `(台帳, テイク, 行)`。
    fn 一件だけ入れた台帳() -> (Ledger, i32, String) {
        use koeru_core::inventory::UnitSet;
        use koeru_core::reclist::generate_single;

        let mut l = Ledger::open_in_memory().expect("開ける");
        let list = generate_single(UnitSet::Core, 5).expect("生成できる");
        l.install_reclist(&list, 60).expect("書き込める");
        let sid = l
            .start_session(&koeru_core::db::SessionSnapshot {
                started_at: "2026-09-18T00:00:00Z".into(),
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
        let row = &list[0].id;
        let take = l
            .commit_take(&koeru_core::db::FinalizedTake {
                row_id: row.clone(),
                session_id: sid,
                rel_path: "masters/a_1.wav".into(),
                frames: 44_100,
                recorded_at: "2026-09-18T00:00:01Z".into(),
            })
            .expect("確定できる");
        l.adopt_take(row, take).expect("採用できる");
        (l, take, row.clone())
    }

    /// 台帳へ書いた状態が、開き直したキューにそのまま載る。
    ///
    /// 遷移をやり直さない。 やり直すと、確認し終えたものが未推定へ戻る。
    #[test]
    fn 台帳から確認キューを組み直せる() {
        use koeru_core::db::koeru_oto;

        let (mut l, take, _) = 一件だけ入れた台帳();
        l.put_oto(
            take,
            "か",
            &koeru_oto::Oto {
                offset_ms: 10.0,
                consonant_ms: 20.0,
                cutoff_ms: -30.0,
                preutterance_ms: 15.0,
                overlap_ms: 5.0,
            },
            0.5,
            None,
            false,
        )
        .expect("書ける");
        l.set_oto_pins(take, "か", [true, false, false, false, false])
            .expect("書ける");

        let (q, takes) = load(&mut l).expect("組み直せる");
        // 鍵は（音高, 綴り）（`DEC-P4KK0K`）。綴りでは引けない。
        let key = EntryKey::new(60, "か").handle();
        assert_eq!(takes.get(&key), Some(&take), "書き戻す先を持っている");
        assert!(q.get("か").is_none(), "綴りだけでは指せない");
        let e = q.get(&key).expect("エントリがある");
        assert_eq!(e.state, EntryState::InQueue);
        assert!(e.is_pinned(Slot::Offset));
        assert!(!e.is_pinned(Slot::Cutoff));
        assert_eq!(q.pending_count(), 1);
        // 確認が残っているうちは書き出せない（`INV-4Q5G7H`）。
        assert!(q.needs_review());
    }

    /// 成分を持たないエントリには確信度を載せない。
    ///
    /// 合成スコアから成分は作り直せない。 積で畳んであるので、
    /// 同じ値を3つ置くとスコアが3乗になる。
    #[test]
    fn 成分が無ければ確信度を載せない() {
        use koeru_core::db::koeru_oto;

        let (mut l, take, row) = 一件だけ入れた台帳();
        let _ = row;
        // `put_oto` に成分を渡していないので、読み戻しても成分は無い。
        l.put_oto(
            take,
            "き",
            &koeru_oto::Oto {
                offset_ms: 1.0,
                consonant_ms: 2.0,
                cutoff_ms: -3.0,
                preutterance_ms: 1.5,
                overlap_ms: 0.5,
            },
            0.4,
            None,
            false,
        )
        .expect("書ける");

        let (q, _) = load(&mut l).expect("組み直せる");
        let key = EntryKey::new(60, "き").handle();
        assert!(q.get(&key).expect("ある").confidence.is_none());
    }

    /// 成分を渡したものは、合成スコアが往復する。
    #[test]
    fn 成分を持つものは点数が歪まない() {
        use koeru_core::db::{ConfidenceParts, koeru_oto};

        let (mut l, take, _) = 一件だけ入れた台帳();
        let parts = ConfidenceParts {
            path: Some(0.8),
            sharpness: 0.5,
            prior: 1.0,
            acoustic: 0.9,
        };
        let score = 0.8 * 0.5 * 1.0 * 0.9;
        l.put_oto(
            take,
            "き",
            &koeru_oto::Oto {
                offset_ms: 1.0,
                consonant_ms: 2.0,
                cutoff_ms: -3.0,
                preutterance_ms: 1.5,
                overlap_ms: 0.5,
            },
            score,
            Some(&parts),
            false,
        )
        .expect("書ける");

        let (q, _) = load(&mut l).expect("組み直せる");
        let key = EntryKey::new(60, "き").handle();
        let c = q.get(&key).expect("ある").confidence.expect("成分がある");
        assert!(
            (c.score() - score).abs() < 1e-9,
            "点数が歪んでいる: {}",
            c.score()
        );
        // 主因は落ちた成分を指す（`REQ-2MGP75` (3)）。
        assert_eq!(
            c.cause(0.6),
            Some(koeru_align::confidence::Cause::Sharpness)
        );
    }
}
