//! `check-meta` の一部: 試験の登録の契約が、前の版より弱くなっていないか（`DEC-60V7MK`）。
//!
//! `test-receipt` は実行した件数を登録と突き合わせるので、登録のほうを下げると、試験が減っても
//! 緑のまま通る。 ここは登録そのものを前の版と比べる。
//!
//! 本当に減らすときは、同じ変更の中で、その Probe の `reduction_reasons` に
//! `'<弱めた欄>: <理由>'` を1件足す。 前からある理由は数えない——1度書いた理由で、
//! 次の引き下げまで通ってしまう。

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use super::model::ProbeDefinition;
use super::receipt::{cargo_targets, registrations};
use crate::diagnostic::{Location, Report};
use crate::knowledge::{Entry, list_of, str_of, with_schema};

const REASONS: &str = "reduction_reasons";

/// `old` の版の登録を、`new` の版の登録と比べる。 `root` は `new` の側の作業ツリー。
pub(crate) fn check_reductions(root: &Path, old: &[Entry], new: &[Entry], rep: &mut Report) {
    let mut cargo = None;
    compare(old, new, rep, |d| match d.runner.as_str() {
        // 消えた登録があるときだけ cargo を起動する。
        "cargo" => cargo
            .get_or_insert_with(|| cargo_targets(root))
            .as_ref()
            .map(|targets| targets.contains(&(d.package.clone(), d.target.clone())))
            .map_err(Clone::clone),
        "bun" => has_script(root, d),
        // 知らない runner の試験が無くなったとは言えない。
        _ => Ok(true),
    });
}

/// bun の登録が指す script が残っているか。
fn has_script(root: &Path, d: &ProbeDefinition) -> Result<bool, String> {
    let path = root.join(&d.package).join("package.json");
    if !path.exists() {
        return Ok(false);
    }
    let unreadable = |e: &dyn std::fmt::Display| format!("{} を読めない: {e}", path.display());
    let text = fs::read_to_string(&path).map_err(|e| unreadable(&e))?;
    let manifest: serde_json::Value = serde_json::from_str(&text).map_err(|e| unreadable(&e))?;
    Ok(manifest["scripts"].get(&d.target).is_some())
}

fn compare(
    old: &[Entry],
    new: &[Entry],
    rep: &mut Report,
    mut target_exists: impl FnMut(&ProbeDefinition) -> Result<bool, String>,
) {
    let mut old_problems = Report::default();
    let was = registrations(old, &mut old_problems).definitions;
    // 新しい側の形の誤りは `check-portfolio` が言う。
    let now = registrations(new, &mut Report::default()).definitions;
    rep.note_code(
        "meta.probes-compared",
        format!("基準にある試験の登録 {} 件と比べた", was.len()),
    );
    // 形の規則を変えた PR では、正しかった前の版も読めないことがある。 落とさずに、比べて
    // いないものがあると言う。
    for d in old_problems.diagnostics() {
        rep.note_code(
            "meta.probes-compared",
            format!("基準の登録の誤り: {}", d.message),
        );
    }

    for before in &was {
        let mut after = now.iter().find(|d| d.is_same_test(before));
        if after.is_none() {
            let lost = match target_exists(before) {
                Ok(false) => None,
                Ok(true) => Some(format!(
                    "（消えたか、読めない）。 試験の target は残っている。 試験が1件も無くなったのなら、\
                     登録は残して min_cases を 0 に下げ、{REASONS} に理由を書く"
                )),
                Err(e) => Some(format!(
                    "。 試験の target が残っているかを確かめられない: {e}"
                )),
            };
            if let Some(how) = lost {
                rep.error_code(
                    "meta.probe-lost",
                    format!(
                        "{}（{} の {}）の登録が無い{how}",
                        before.id, before.package, before.target
                    ),
                );
                continue;
            }
            // target の改名なら、同じ Probe が新しい名前を指している。
            after = now.iter().find(|d| d.id == before.id);
        }
        let Some(after) = after else { continue };
        let reasons = added_reasons(old, probe(new, &after.id));
        for (field, how) in after.weakened_from(before) {
            let what = format!(
                "{}（{} の {}）の {field} {how}",
                after.id, after.package, after.target
            );
            if let Some(reason) = reasons.get(field) {
                rep.note_code(
                    "meta.probe-reduced",
                    format!("試験の契約を弱めた: {what}。 理由: {reason}"),
                );
            } else {
                rep.error_at(
                    "meta.probe-weakened",
                    probe(new, &after.id).map(|e| Location::new(&e.path, None)),
                    format!(
                        "{what}。 試験を本当に減らしたのなら、同じ変更で {REASONS} に '{field}: 理由' を1件足す。 \
                         前の版のどこかにある文は数えない"
                    ),
                );
            }
        }
    }
}

fn probe<'e>(entries: &'e [Entry], id: &str) -> Option<&'e Entry> {
    with_schema(entries, "probe").find(|e| str_of(&e.table, "id") == Some(id))
}

/// この変更で足した理由を、弱めた欄の名前で引く。 理由が空のものは入れない。
///
/// 前の版のどの Probe にあった理由も、この変更のものではない。 同じ Probe の分だけを除くと、
/// 登録を別の Probe へ移すか ID を変えるときに、古い理由が新しく足したものに見える。
fn added_reasons(old: &[Entry], new: Option<&Entry>) -> BTreeMap<String, String> {
    let known: BTreeSet<String> = with_schema(old, "probe")
        .flat_map(|e| list_of(&e.table, REASONS))
        .collect();
    new.map_or_else(Vec::new, |e| list_of(&e.table, REASONS))
        .into_iter()
        .filter(|entry| !known.contains(entry))
        .filter_map(|entry| {
            let (field, reason) = entry.split_once(':')?;
            let (field, reason) = (field.trim(), reason.trim());
            (!reason.is_empty()).then(|| (field.to_owned(), reason.to_owned()))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diagnostic::Severity;
    use crate::knowledge::load_view;
    use crate::repo::RepoView;

    const CONTRACT: &str = "runner = 'cargo'\npackage = 'fx'\ntarget = 'lib'\n\
         platforms = ['macos', 'linux']\nmin_cases = 3\nmanual = 1\n";

    /// Probe だけを持つ版。 `meta/suites/` は無い。
    fn version(probes: &[(&str, &str)]) -> Vec<Entry> {
        let files = probes
            .iter()
            .map(|(id, body)| {
                (
                    format!("meta/verification/probes/{id}.toml"),
                    format!(
                        "schema = 'probe'\nid = '{id}'\nmethod = 'executed-test'\n\
                         targets = ['HYP-F00002']\n{body}"
                    ),
                )
            })
            .collect();
        let mut rep = Report::default();
        let view = RepoView::in_memory(Path::new("/fixture"), files);
        let entries = load_view(&view, &mut rep);
        assert!(!rep.has_errors(), "{:?}", rep.diagnostics());
        entries
    }

    /// 落とした理由の code と文言。
    fn errors(
        old: &[(&str, &str)],
        new: &[(&str, &str)],
        target_exists: Result<bool, String>,
    ) -> Vec<(&'static str, String)> {
        let mut rep = Report::default();
        compare(&version(old), &version(new), &mut rep, |_| {
            target_exists.clone()
        });
        rep.diagnostics()
            .iter()
            .filter(|d| d.severity == Severity::Error)
            .map(|d| (d.code, d.message.clone()))
            .collect()
    }

    const ID: &str = "PROBE-P00001";

    #[test]
    fn 前からある理由では次の引き下げを通さない() {
        let first = format!(
            "{}reduction_reasons = ['min_cases: 移した']\n",
            CONTRACT.replace("min_cases = 3", "min_cases = 2")
        );
        assert_eq!(
            errors(&[(ID, CONTRACT)], &[(ID, &first)], Ok(true)),
            Vec::new()
        );

        let second = first.replace("min_cases = 2", "min_cases = 1");
        let found = errors(&[(ID, &first)], &[(ID, &second)], Ok(true));
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].1.contains("min_cases が 2 から 1 に減った"));

        let explained = second.replace("移した'", "移した', 'min_cases: もう1件移した'");
        assert_eq!(
            errors(&[(ID, &first)], &[(ID, &explained)], Ok(true)),
            Vec::new()
        );
    }

    /// 試験の登録が、前から理由を持つ別の Probe へ移った。
    #[test]
    fn 移った先が前から持つ理由でも次の引き下げを通さない() {
        const OTHER: &str = "PROBE-P00002";
        let reason = "reduction_reasons = ['min_cases: 移した']\n";
        // 移った先がもともと指していた試験は、契約が弱まらない数にする。
        let other = format!("{}{reason}", CONTRACT.replace("'lib'", "'extra'"))
            .replace("min_cases = 3", "min_cases = 2");
        let taken = format!(
            "{}{reason}",
            CONTRACT.replace("min_cases = 3", "min_cases = 2")
        );
        let old = [(ID, CONTRACT), (OTHER, other.as_str())];
        let found = errors(&old, &[(OTHER, &taken)], Ok(false));
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].1.contains("min_cases が 3 から 2 に減った"));

        let explained = taken.replace("移した'", "移した', 'min_cases: もう1件移した'");
        assert_eq!(errors(&old, &[(OTHER, &explained)], Ok(false)), Vec::new());
    }

    /// ID も変えると、前の版に同じ ID の Probe は無い。
    #[test]
    fn 無関係な_probe_の古い理由を写しても引き下げを通さない() {
        let reason = "reduction_reasons = ['min_cases: 移した']\n";
        let other = format!("{}{reason}", CONTRACT.replace("'lib'", "'extra'"));
        let renamed = format!(
            "{}{reason}",
            CONTRACT.replace("min_cases = 3", "min_cases = 2")
        );
        let (old, new) = (
            [(ID, CONTRACT), ("PROBE-P00002", other.as_str())],
            [
                ("PROBE-P00003", renamed.as_str()),
                ("PROBE-P00002", other.as_str()),
            ],
        );
        let found = errors(&old, &new, Ok(true));
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].1.contains("min_cases が 3 から 2 に減った"));
    }

    #[test]
    fn native_でしか数えない登録をやめたら落ちる() {
        let native = format!("{CONTRACT}backends = ['native']\nrequires_native = true\n");
        let both =
            format!("{CONTRACT}backends = ['native', 'unsupported']\nrequires_native = false\n");
        let found = errors(&[(ID, &native)], &[(ID, &both)], Ok(true));
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(
            found[0]
                .1
                .contains("requires_native が true から false になった"),
            "{found:?}"
        );
        let explained =
            format!("{both}reduction_reasons = ['requires_native: 装置に触らなくなった']\n");
        assert_eq!(
            errors(&[(ID, &native)], &[(ID, &explained)], Ok(true)),
            Vec::new()
        );
    }

    #[test]
    fn 理由が空なら落ちる() {
        let weaker = CONTRACT.replace("min_cases = 3", "min_cases = 2");
        for reasons in [
            "",
            "reduction_reasons = []",
            "reduction_reasons = ['']",
            "reduction_reasons = ['min_cases']",
            "reduction_reasons = ['min_cases: ']",
            "reduction_reasons = [': 移した']",
            "reduction_reasons = 'min_cases: 一覧ではない'",
            "reduction_reasons = [1]",
        ] {
            let found = errors(
                &[(ID, CONTRACT)],
                &[(ID, &format!("{weaker}{reasons}\n"))],
                Ok(true),
            );
            assert_eq!(found.len(), 1, "{reasons}: {found:?}");
            assert_eq!(found[0].0, "meta.probe-weakened", "{reasons}");
        }
    }

    /// 1つの理由に隠れて、ほかの欄まで弱まらない。
    #[test]
    fn 理由は書いた欄にだけ効く() {
        let new = format!(
            "{}reduction_reasons = ['min_cases: 移した']\n",
            CONTRACT
                .replace("min_cases = 3", "min_cases = 2")
                .replace("['macos', 'linux']", "['macos']")
        );
        let found = errors(&[(ID, CONTRACT)], &[(ID, &new)], Ok(true));
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(
            found[0].1.contains("platforms から linux が消えた"),
            "{found:?}"
        );
    }

    #[test]
    fn 消えた登録は_target_が残っているときだけ落ちる() {
        let rest = CONTRACT.replace("'lib'", "'extra'");
        let old = [(ID, CONTRACT), ("PROBE-P00002", rest.as_str())];
        let new = [("PROBE-P00002", rest.as_str())];
        let lost = errors(&old, &new, Ok(true));
        assert_eq!(lost.len(), 1, "{lost:?}");
        assert_eq!(lost[0].0, "meta.probe-lost");
        assert_eq!(errors(&old, &new, Ok(false)), Vec::new());
        // 残っているかが分からなければ、通さない。
        let unknown = errors(&old, &new, Err("cargo が無い".to_owned()));
        assert_eq!(unknown.len(), 1, "{unknown:?}");
        assert!(unknown[0].1.contains("cargo が無い"), "{unknown:?}");
    }

    /// 同じ試験かは runner・crate・target で決まるので、改名すると別の試験に見える。
    #[test]
    fn target_の改名に紛れた引き下げも落ちる() {
        let renamed = CONTRACT.replace("'lib'", "'renamed'");
        assert_eq!(
            errors(&[(ID, CONTRACT)], &[(ID, &renamed)], Ok(false)),
            Vec::new()
        );
        let lowered = renamed.replace("min_cases = 3", "min_cases = 0");
        let found = errors(&[(ID, CONTRACT)], &[(ID, &lowered)], Ok(false));
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].0, "meta.probe-weakened");
    }

    #[test]
    fn 契約を強めた変更は通る() {
        let stronger = CONTRACT
            .replace("min_cases = 3", "min_cases = 4")
            .replace("manual = 1", "manual = 0")
            .replace("['macos', 'linux']", "['linux', 'windows', 'macos']");
        assert_eq!(
            errors(&[(ID, CONTRACT)], &[(ID, &stronger)], Ok(true)),
            Vec::new()
        );
    }
}
