//! `check-meta` の一部: 前の版と比べて、意味が黙って書き換わっていないか。
//!
//! 落とすのは4つ。
//!
//! - 採用済みの判断の `selected` が、同じ ID のまま書き換わった（`DEC-FDA2XB`）。 意味を変えるなら
//!   新しい判断を作って `supersedes` で繋ぐ。 意味を変えない修正なら、同じ変更の中で
//!   `meaning_preserving_edits` に1件足す
//! - 同じ種類のファイルが改名され、ID が変わった（`DEC-FDA2XB`）。 ID は内容を直しても変わらない。
//!   付け直しの PR だけは、改名の一覧（`knowledge::Renames`）に載せたものを許す
//! - ID を付け直す前の版で、記録が消えた（`DEC-2Y18YQ`。 [`super::transition`]）。 付け直したあとは、
//!   引用も直すなら消してよく、消えた ID は知らせるだけにする
//! - 試験の登録の契約が、理由を書かずに弱くなった（[`crate::probe::check_reductions`]）
//!
//! 切り替えの PR だけは、初めの3つの代わりに、記録が1件も消えず中身も同じことを見る
//! （[`super::transition`]）。
//!
//! 古い側は [`crate::repo::resolve_baseline`] が決める基準、新しい側は作業ツリー。 基準が取れない
//! ときは失敗にする——比べないまま緑になると、比べていないことに誰も気づけない（`DEC-60V7MK`）。
//! どの基準と比べたかは、`meta.baseline` の1行で必ず出す。
//!
//! 基準は `--base <rev>` で変えられる（`<rev>` と HEAD の merge-base）。

use std::collections::BTreeSet;
use std::path::Path;

use super::CheckContext;
use super::transition::{Version, check_transition};
use crate::diagnostic::{Location, Report};
use crate::knowledge::design::{Design, DesignIssue};
use crate::knowledge::{Id, Renames, fsl_sites_view};
use crate::probe::check_reductions;
use crate::repo::{Baseline, RENAMES_PATH, RepoView, resolve_baseline};

/// 引数から `--base <rev>` / `--base=<rev>` を取り出す。
fn base_arg(args: &[String]) -> Result<Option<&str>, String> {
    let mut it = args.iter();
    while let Some(a) = it.next() {
        if a == "--base" {
            return match it.next() {
                Some(v) if !v.is_empty() => Ok(Some(v.as_str())),
                _ => Err("使い方: --base <rev>".to_owned()),
            };
        }
        if let Some(v) = a.strip_prefix("--base=") {
            return if v.is_empty() {
                Err("使い方: --base <rev>".to_owned())
            } else {
                Ok(Some(v))
            };
        }
    }
    Ok(None)
}

/// 前の版と比べる。
pub(super) fn check_continuity(ctx: &CheckContext<'_>, rep: &mut Report) {
    let explicit = match base_arg(ctx.args) {
        Ok(v) => v,
        Err(e) => {
            rep.error_code("meta.baseline-unavailable", e);
            return;
        }
    };
    match resolve_baseline(ctx.root, explicit) {
        Err(e) => rep.error_code("meta.baseline-unavailable", e),
        Ok(Baseline::Absent { reason }) => {
            rep.note_code("meta.baseline", format!("比較の基準: なし（{reason}）"));
            if ctx.root.join(RENAMES_PATH).exists() {
                rep.error_code(
                    "meta.renames-invalid",
                    format!("{RENAMES_PATH} があるのに、比べる版が無い"),
                );
            }
        }
        Ok(Baseline::Revision { sha, how }) => {
            rep.note_code(
                "meta.baseline",
                format!("比較の基準: {}（{how}）", short(&sha)),
            );
            compare(ctx.root, &sha, rep);
        }
    }
}

fn short(sha: &str) -> &str {
    sha.get(..12).unwrap_or(sha)
}

/// `base` の版と作業ツリーを比べて、問題を `rep` に積む。
fn compare(root: &Path, base: &str, rep: &mut Report) {
    let old_view = match RepoView::revision(root, base) {
        Ok(v) => v,
        Err(e) => {
            rep.error_code(
                "meta.baseline-unavailable",
                format!("比較の基準 {} を読めない: {e}", short(base)),
            );
            return;
        }
    };
    let new_view = RepoView::working_tree(root);
    let renames = match new_view.renames_from(&old_view) {
        Ok(r) => r,
        Err(e) => {
            rep.error_code(
                "meta.baseline-unavailable",
                format!("基準との改名を引けない: {e}"),
            );
            return;
        }
    };
    let listed = match read_renames(&old_view, &new_view) {
        Ok(r) => r,
        Err(problems) => {
            for p in problems {
                rep.error_at(
                    "meta.renames-invalid",
                    Some(Location::new(RENAMES_PATH, None)),
                    format!("{RENAMES_PATH}: {p}"),
                );
            }
            None
        }
    };
    let (before, after) = (Version::load(&old_view), Version::load(&new_view));
    check_reductions(root, before.entries(), after.entries(), rep);
    let design =
        |v: &Version<'_>, view| Design::from_entries(root, v.entries(), &fsl_sites_view(view));
    let old = design(&before, &old_view);
    let new = design(&after, &new_view);

    let changed: Vec<(Id, Id)> = old
        .changed_identities(&new, &renames)
        .into_iter()
        .filter_map(|issue| match issue {
            DesignIssue::IdentityChanged { from, to, .. } => Some((from, to)),
            _ => None,
        })
        .collect();
    let replaced: BTreeSet<String> = changed.iter().map(|(from, _)| from.to_string()).collect();
    if check_transition(&before, &after, listed.as_ref(), &replaced, rep) {
        // 切り替えの PR では、ID も中身も全部突き合わせた。 git の改名検出は、似たファイルを
        // 取り違えることがあるので、一緒には使わない。
        return;
    }

    for issue in old.overwritten_decisions(&new) {
        let DesignIssue::DecisionOverwritten { id } = issue else {
            continue;
        };
        let path = new.object(&id).map(|o| o.origin().path.to_path_buf());
        let file = path
            .as_ref()
            .map_or_else(String::new, |p| format!("{}: ", p.display()));
        rep.error_at(
            "meta.decision-overwritten",
            path.map(|p| Location::new(p, None)),
            format!(
                "{file}採用済みの判断 `{id}` の selected が書き換わった。 意味を変えるなら新しい判断を作って \
                 supersedes で繋ぐ。 意味を変えない修正なら、同じ変更で meaning_preserving_edits に1件足す"
            ),
        );
    }
    for (from, to) in changed {
        let path = new.object(&to).map(|o| o.origin().path.to_path_buf());
        let file = path
            .as_ref()
            .map_or_else(String::new, |p| format!("{}: ", p.display()));
        rep.error_at(
            "meta.identity-changed",
            path.map(|p| Location::new(p, None)),
            format!(
                "{file}`{from}` のファイルが `{to}` に改名された。 ID は内容を直しても変わらない。 \
                 付け直しなら移行の手順で、置き換えなら新しい記録を作って supersedes で繋ぐ"
            ),
        );
    }
}

/// 新しい版にある改名の一覧。 前の PR が置いたものは、許可として使わせず、消すように言う。
fn read_renames(old: &RepoView, new: &RepoView) -> Result<Option<Renames>, Vec<String>> {
    let listed = Renames::read(new)?;
    if listed.is_some() && old.exists(RENAMES_PATH) {
        return Err(vec![
            "前の PR の付け直しの一覧が残っている。 この PR で消す".to_owned(),
        ]);
    }
    Ok(listed)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn base_は空白区切りでも等号でも読める() {
        assert_eq!(base_arg(&args(&[])), Ok(None));
        assert_eq!(base_arg(&args(&["--base", "main"])), Ok(Some("main")));
        assert_eq!(
            base_arg(&args(&["--base=origin/main"])),
            Ok(Some("origin/main"))
        );
        assert!(base_arg(&args(&["--base"])).is_err());
        assert!(base_arg(&args(&["--base="])).is_err());
        assert!(base_arg(&args(&["--base", ""])).is_err());
    }
}
