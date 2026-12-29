//! `cargo xtask new-id <接頭辞>`

use std::collections::BTreeSet;
use std::hash::{BuildHasher, Hasher, RandomState};
use std::path::Path;
use std::process::ExitCode;

use crate::diagnostic::Report;
use crate::knowledge::{
    Entry, Id, OPAQUE_LEN, TARGET_PREFIXES, fsl_ids, id_index, is_renumbered, is_sample_opaque,
};

/// Crockford Base32 の32字。 読み違えやすい I・L・O・U を持たない。
const ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";

/// 引き直しの上限。 空きは10億近くあるので、ここに届くのは乱数の側が壊れたとき。
const ATTEMPTS: usize = 1000;

/// 使われていない opaque の ID を1つ出す（`DEC-PLT-048`）。
///
/// 番号と違い、並行する2本のブランチが同じ ID を取ることがまず無い。
pub(crate) fn new_id(root: &Path, entries: &[Entry], prefix: &str, mut rep: Report) -> ExitCode {
    if !TARGET_PREFIXES.contains(&prefix) {
        rep.error(format!(
            "`{prefix}` は opaque の ID を持たない。 使えるのは {}",
            TARGET_PREFIXES.join(" / ")
        ));
        return rep.finish("new-id");
    }
    let mut known: BTreeSet<String> = id_index(entries).into_keys().collect();
    known.extend(fsl_ids(root));
    if !is_renumbered(known.iter().map(String::as_str)) && !matches!(prefix, "HYP" | "PROBE") {
        rep.note(format!(
            "`{prefix}` の付け直しはまだ済んでいない。 いま記録を足すなら `cargo xtask next-id` で番号を取る"
        ));
    }
    match generate(&taken_opaques(&known), entropy) {
        Some(opaque) => println!("{prefix}-{opaque}"),
        None => rep.error("空いている ID を引けなかった".to_owned()),
    }
    rep.finish("new-id")
}

/// 使われている opaque。 接頭辞が違っても、同じ opaque は2度使わない
/// ——opaque だけで探したときに、別の種類の記録に当たらないように。
pub(crate) fn taken_opaques(known: &BTreeSet<String>) -> BTreeSet<String> {
    known
        .iter()
        .filter_map(|raw| raw.parse::<Id>().ok())
        .filter_map(|id| id.opaque().map(str::to_owned))
        .collect()
}

/// `taken` に無い opaque を1つ引く。
///
/// 例示に空けてあるものは払い出さない。 英字と数字の両方を持つものだけを出す
/// ——字数を打ち間違えた引用を、普通の語と区別して拾えるようにするため。
pub(crate) fn generate(
    taken: &BTreeSet<String>,
    mut random: impl FnMut() -> u64,
) -> Option<String> {
    (0..ATTEMPTS).map(|_| encode(random())).find(|opaque| {
        opaque.bytes().any(|b| b.is_ascii_digit())
            && opaque.bytes().any(|b| b.is_ascii_uppercase())
            && !is_sample_opaque(opaque)
            && !taken.contains(opaque)
    })
}

/// 下の桁から5ビットずつを1字にする。
fn encode(mut bits: u64) -> String {
    let mut out = String::with_capacity(OPAQUE_LEN);
    for _ in 0..OPAQUE_LEN {
        out.push(char::from(ALPHABET[(bits & 31) as usize]));
        bits >>= 5;
    }
    out
}

/// 標準ライブラリが OS の乱数で種を作るハッシュから、1つ引く。
///
/// 秘密ではなく、ぶつからなければ足りる。 そのために乱数の crate を足さない。
pub(crate) fn entropy() -> u64 {
    RandomState::new().build_hasher().finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bits(opaque: &str) -> u64 {
        opaque.bytes().rev().fold(0, |acc, b| {
            let digit = ALPHABET.iter().position(|a| *a == b).expect("32字の1つ");
            (acc << 5) | digit as u64
        })
    }

    #[test]
    fn 出すものは目標の形の_id_として読める() {
        let mut seen = BTreeSet::new();
        for _ in 0..200 {
            let opaque = generate(&seen, entropy).expect("空きがある");
            let id: Id = format!("DEC-{opaque}").parse().expect("ID の形");
            assert_eq!(id.opaque(), Some(opaque.as_str()));
            assert!(seen.insert(opaque), "使われているものを出した");
        }
    }

    /// 使用中、例示、英字だけ、数字だけを飛ばして、次を引く。
    #[test]
    fn 使えないものは引き直す() {
        let taken = BTreeSet::from(["B2C3D4".to_owned()]);
        let mut queue = ["B2C3D4", "A00001", "4K7DP2", "ABCDEF", "234567", "E5F6G7"].into_iter();
        let got = generate(&taken, || bits(queue.next().expect("引きすぎ")));
        assert_eq!(got.as_deref(), Some("E5F6G7"));
    }

    #[test]
    fn 空きが無ければ諦める() {
        let taken = BTreeSet::from(["B2C3D4".to_owned()]);
        assert_eq!(generate(&taken, || bits("B2C3D4")), None);
    }

    /// 接頭辞が違っても、opaque が同じなら使用中とみなす。 今の形の ID は opaque を持たない。
    #[test]
    fn 使用中の_opaque_は接頭辞を問わない() {
        let known = BTreeSet::from([
            format!("HYP-{}", "B2C3D4"),
            format!("DEC-{}", "E5F6G7"),
            "TR-fix-01".to_owned(),
        ]);
        assert_eq!(
            taken_opaques(&known),
            BTreeSet::from(["B2C3D4".to_owned(), "E5F6G7".to_owned()])
        );
    }
}
