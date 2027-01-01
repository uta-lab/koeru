//! project を作るときに選べるもの（`Query.catalog`）。 project に属さない。

use koeru_core::preset::{MethodPreset, PresetError};
/// 作り方（`RecordingMethod`）。
pub use koeru_core::project::Method;

use crate::subbank::manifest_method;

/// 方式プリセット1つ（`REQ-2X53XQ`）。
///
/// 選ぶときだけオブジェクトになるもの（`docs/reports/ux/ooui-model.md`）。 選ばれたら
/// 音源の属性に落ちるので、永続する実体を持たない。
#[derive(Debug, Clone)]
pub struct MethodOffer {
    /// 方式の識別子。画面に出さない——出すのは `label` のほう。
    pub id: &'static str,
    pub method: Method,
    pub label: &'static str,
    /// ひとことで何をする方式か。
    pub summary: &'static str,
    /// 読み上げる行の数。
    pub rows: usize,
    /// そこから取れる音の数。カバレッジの分母になる。
    pub units: usize,
    /// 全部読み終えるまでの見積もり（秒、`REQ-859NB4`）。
    pub seconds: u32,
    /// 何周録るか。音階の数（`REQ-M5YW6F`）。
    pub passes: usize,
    /// 読み終えると何ができるか（`REQ-2X53XQ` の到達点）。
    pub reach: &'static str,
    /// 読み上げの難しさ（`REQ-2X53XQ`）。良し悪しではなく、何が起きるかを書く。
    pub reading: &'static str,
}

/// 収録音高の推奨値1件（`REQ-4RW96S`）。
#[derive(Debug, Clone)]
pub struct ToneOffer {
    pub label: &'static str,
    /// なぜこれを勧めるか。1行。
    pub why: &'static str,
    pub midi: Vec<i32>,
}

/// 選べる作り方（`REQ-2X53XQ`）。
///
/// プリセットは `koeru_core::preset` が正本。 数はそこから導く——所要時間も到達点も値と
/// して持たない（`REQ-QSVF0D`）。
///
/// **収録音高の本数を受け取る。** 方式と音高は別の選択で（`REQ-QSVF0D`）、本数は所要時間
/// にだけ効く。リストは本数を変えても同じ（`REQ-M5YW6F`）。
///
/// **差が5分未満のものを2つ並べない**（`REQ-2X53XQ`）。並べると、選ぶ側は
/// 「どちらでもいい」と読む。畳むのは `pace::distinct_offers`。
///
/// # Errors
///
/// 同梱のプリセットから録音リストを作れない。
pub fn method_offers(tones: usize) -> Result<Vec<MethodOffer>, PresetError> {
    let passes = tones.max(1);
    let mut offers = Vec::new();
    for p in koeru_core::preset::builtin() {
        // まだ project が無いので、綴りは同梱の既定（`REQ-7JKQW6`）。
        let rules = koeru_core::presamp::Rules::builtin(p.set);
        let rows = p.reclist(&rules)?;
        offers.push((p, koeru_core::pace::offer_of(&rows), rows));
    }
    let kept = koeru_core::pace::distinct_offers(
        offers
            .iter()
            .map(|(p, _, rows)| p.offer_for(rows, passes))
            .collect(),
    );

    Ok(offers
        .into_iter()
        .filter(|(p, _, rows)| {
            kept.iter()
                .any(|k| (k.seconds - p.offer_for(rows, passes).seconds).abs() < 1e-6)
        })
        .map(|(p, units, rows)| MethodOffer {
            id: p.id,
            method: manifest_method(&p, passes > 1),
            label: p.title,
            summary: summary_of(&p),
            rows: rows.len() * passes,
            units,
            #[allow(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "見積もりは秒。u32 に収まらない長さの録音リストは作れない"
            )]
            seconds: koeru_core::pace::fixed_seconds(p.method, &rows, passes).max(0.0) as u32,
            passes,
            reach: reach_of(&p),
            reading: reading_of(&p, &rows, passes),
        })
        .collect())
}

/// 収録音高の推奨値（`REQ-4RW96S`）。
///
/// 推奨であって制約ではない。 本数も音高も本人が決める（`REQ-QSVF0D`）。
#[must_use]
pub fn tone_offers() -> Vec<ToneOffer> {
    vec![
        ToneOffer {
            label: "1本で始める",
            why: "まず1本録って、足りなければ後で作り直します。",
            midi: vec![koeru_core::preset::DEFAULT_TONE_MIDI],
        },
        ToneOffer {
            label: "女声の目安",
            why: "高い曲も低い曲も無理なく歌えます。録る量は3倍。",
            midi: koeru_core::tone::DEFAULT_TONES_FEMALE.to_vec(),
        },
        ToneOffer {
            label: "男声の目安",
            why: "高い曲も低い曲も無理なく歌えます。録る量は3倍。",
            midi: koeru_core::tone::DEFAULT_TONES_MALE.to_vec(),
        },
    ]
}

/// ひとことで何をする方式か。
fn summary_of(p: &MethodPreset) -> &'static str {
    match p.method {
        koeru_core::alias::Method::Single => "1音ずつ、間をあけて読む",
        koeru_core::alias::Method::Cvvc => "短い並びを読む。音のつなぎ目も録る",
        koeru_core::alias::Method::Sequential => "続けて読む。音のつながりが滑らかになる",
    }
}

/// 読み終えると何ができるか（`REQ-2X53XQ` の到達点）。
///
/// 具体語で1行。 「高品質」のような評価語を使わない（`REQ-0G4YNG`）。
fn reach_of(p: &MethodPreset) -> &'static str {
    match p.method {
        koeru_core::alias::Method::Single => "ゆっくりした曲が歌えます。",
        koeru_core::alias::Method::Cvvc => "速い曲でも言葉が聞き取れます。",
        koeru_core::alias::Method::Sequential => "言葉のつながりが自然になります。",
    }
}

/// 読み上げの難しさ（`REQ-2X53XQ` (d)）。
///
/// リストから機械算出する。 1行あたりモーラ数と難読音の含有率。 良し悪しではなく、
/// 何が起きるかを書く。
fn reading_of(p: &MethodPreset, rows: &[koeru_core::reclist::Row], passes: usize) -> &'static str {
    let o = p.offer_for(rows, passes);
    if o.moras_per_row <= 1.5 {
        "1音ずつ読むので、読み間違えにくい。"
    } else if o.hard_ratio > 0.05 {
        "続けて読みます。読みにくい並びが混ざります。"
    } else {
        "続けて読みます。行は短めです。"
    }
}
