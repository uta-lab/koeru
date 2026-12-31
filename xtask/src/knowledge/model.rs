//! meta のファイル形式と、読んだ1ファイル。
//!
//! 読んだものはまだ `toml::Table` のまま持つ。 型のついた記録にして上の層へ表を
//! 漏らさないようにするのは X03 の仕事で、ここはその置き場所。

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use super::ids::WORKLOAD_SCHEME;
use crate::repo::{META_DIR, MOVED_SPEC_DIR, SPEC_DIR};

/// meta のファイル形式。ファイル自身が `schema` で名乗る。
///
/// 名乗らないファイルは落とす。ディレクトリの中身から形を推測すると、
/// 打ち間違えた収集ファイルが「0件を貢献した」ことに誰も気づけない。
#[derive(Debug, Clone, Copy)]
pub(crate) struct Shape {
    pub(crate) schema: &'static str,
    /// `meta/` からの置き場所。 D08 の移動の前のもの。 移したあとは [`Shape::dir_in`]。
    pub(crate) dir: &'static str,
    /// 1件1ファイル。ID の接頭辞と必須項目。
    pub(crate) entity: Option<(&'static str, &'static [&'static str])>,
    /// 配列で複数件。配列のキー、項目 ID の接頭辞、各項目の必須項目。
    /// 項目にも ID を持たせる。 引けないものは参照できず、参照できないものは検査できない。
    /// 例外は、ほかから引かれない表の行（`evidence-capability`）。
    pub(crate) collection: Option<(&'static str, &'static str, &'static [&'static str])>,
    /// entity が持ってよい表の配列。ここに無い `[[key]]` は打ち間違いとして弾く。
    /// **collection と同じ穴が entity 側にも空いていた。** 一部だけ綴りを間違えると
    /// 配列は空にならず、その分だけ黙って減る。
    pub(crate) entity_arrays: &'static [RowArray],
}

/// entity が持つ表の配列。 書いたのに1件も無いものは、どちらでも落とす。
#[derive(Debug, Clone, Copy)]
pub(crate) struct RowArray {
    pub(crate) key: &'static str,
    /// 書かないことを許さない。
    pub(crate) required: bool,
}

const fn required_rows(key: &'static str) -> RowArray {
    RowArray {
        key,
        required: true,
    }
}

const fn optional_rows(key: &'static str) -> RowArray {
    RowArray {
        key,
        required: false,
    }
}

/// meta の版ごとの並べ方。 1つの版の中では混ぜない。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Layout {
    /// 判断や要件が `meta/` の直下にある。
    Flat,
    /// 判断や要件が `meta/knowledge/` の下にある（`DEC-5S5M91`）。
    Knowledge,
}

const KNOWLEDGE_DIR: &str = "knowledge";

/// `meta/knowledge/` へ移るもの。 ほか（budgets・profiles・suites・verification）は動かない。
const MOVED_DIRS: &[&str] = &[
    "requirements",
    "decisions",
    "questions",
    "evidence",
    "hypotheses",
];

/// `rel`（ファイルかディレクトリ）が切り替えで移る先（`DEC-5S5M91`）。 移らないものは `None`。
pub(crate) fn moved_path(rel: &str) -> Option<String> {
    let inside = |dir: &str| {
        rel.strip_prefix(dir)
            .filter(|rest| rest.is_empty() || rest.starts_with('/'))
    };
    if let Some(rest) = inside(SPEC_DIR) {
        return Some(format!("{MOVED_SPEC_DIR}{rest}"));
    }
    MOVED_DIRS.iter().find_map(|dir| {
        let rest = inside(&format!("{META_DIR}/{dir}"))?;
        Some(format!("{META_DIR}/{KNOWLEDGE_DIR}/{dir}{rest}"))
    })
}

impl Layout {
    /// `rels`（リポジトリの根からの相対パス）の並べ方。 `meta/knowledge/` に1件でもあれば
    /// 移したあととみなす。 移し残したファイルは、置き場所の検査が落とす。
    pub(crate) fn of(rels: &[String]) -> Self {
        let moved = format!("{META_DIR}/{KNOWLEDGE_DIR}/");
        if rels.iter().any(|rel| rel.starts_with(&moved)) {
            Self::Knowledge
        } else {
            Self::Flat
        }
    }
}

impl Shape {
    /// この並べ方での、`meta/` からの置き場所。
    pub(crate) fn dir_in(&self, layout: Layout) -> String {
        if layout == Layout::Knowledge && MOVED_DIRS.contains(&self.dir) {
            format!("{KNOWLEDGE_DIR}/{}", self.dir)
        } else {
            self.dir.to_owned()
        }
    }
}

pub(crate) const SHAPES: &[Shape] = &[
    Shape {
        schema: "requirement-set",
        dir: "requirements",
        entity: None,
        collection: Some((
            "requirement",
            "TR-",
            &["id", "title", "confidence", "statement"],
        )),
        entity_arrays: &[],
    },
    Shape {
        schema: "decision",
        dir: "decisions",
        entity: Some((
            "DEC-",
            &[
                "id",
                "title",
                "status",
                "owner",
                "options",
                "selected",
                "rationale",
                "review_triggers",
            ],
        )),
        collection: None,
        entity_arrays: &[],
    },
    Shape {
        schema: "question",
        dir: "questions",
        entity: Some((
            "Q-",
            &[
                "id",
                "title",
                "status",
                "owner",
                "why_it_matters",
                "how_to_close",
            ],
        )),
        collection: None,
        entity_arrays: &[],
    },
    Shape {
        schema: "evidence",
        dir: "evidence",
        entity: Some((
            "EVID-",
            &["id", "title", "kind", "source", "provenance", "confidence"],
        )),
        collection: None,
        entity_arrays: &[],
    },
    Shape {
        schema: "component-ledger",
        dir: "evidence",
        entity: None,
        collection: Some((
            "component",
            "CMP-",
            &["id", "name", "purpose", "license", "status"],
        )),
        entity_arrays: &[],
    },
    Shape {
        schema: "budget",
        dir: "budgets",
        entity: Some(("BUDGET-", &["id", "title", "limit", "unit", "scope"])),
        collection: None,
        entity_arrays: &[required_rows("allocations")],
    },
    Shape {
        schema: "target-set",
        dir: "budgets",
        entity: None,
        collection: Some(("target", "TGT-", &["id", "item", "goal"])),
        entity_arrays: &[],
    },
    Shape {
        schema: "scale-reference",
        dir: "budgets",
        entity: Some(("SCALE-", &["id", "title", "basis", "scope", "rationale"])),
        collection: None,
        entity_arrays: &[required_rows("derived")],
    },
    Shape {
        schema: "profile",
        dir: "profiles",
        entity: Some(("PROFILE-", &["id", "title", "status"])),
        collection: None,
        entity_arrays: &[],
    },
    // 必須の試験の登録（`DEC-60V7MK`）。 件数と前提は `receipt` が突き合わせる。
    Shape {
        schema: "test-portfolio",
        dir: "suites",
        entity: None,
        collection: Some((
            "suite",
            "SUITE-",
            &[
                "id",
                "title",
                "runner",
                "package",
                "target",
                "platforms",
                "min_cases",
            ],
        )),
        entity_arrays: &[],
    },
    // 観測方法が、どの種類の仮説について証言できるかの表（`DEC-5S5M91`: `verification/`、D02）。
    // **この形だけ、項目が ID を持たない。** 鍵は（仮説の種類、観測方法）の組で、ほかの記録から
    // 引かれない。 接頭辞が空なのは、ID を書いても形を縛らないため。
    Shape {
        schema: "evidence-capability",
        dir: "verification",
        entity: None,
        collection: Some((
            "capability",
            "",
            &["hypothesis_kind", "method", "support", "source"],
        )),
        entity_arrays: &[],
    },
];

/// 目標の形の ID でだけ書く schema。 提案書 5.4 と 5.5 の例に合わせた。 必須にしたのは、その
/// schema の記録が成り立つ最小の欄だけ——提案書の例は「最小の拡張」で、必須かどうかは書かれて
/// いない。
///
/// `decision` と `evidence` がここに無いのは、今の schema 名を引き継ぐため（`DEC-FDA2XB`）。
/// 目標の欄（`question`・`considers_evidence` など）は足せる任意の欄。
pub(crate) const TARGET_SHAPES: &[Shape] = &[
    // 経験的な予測。
    Shape {
        schema: "design-hypothesis",
        dir: "hypotheses",
        // 種類（`hypothesis_kind`）が無いと、どの観測方法がこの仮説を支持できるか決められない
        // （`verification`）。 種類が無い仮説は、判定の抜け道になる。
        entity: Some(("HYP-", &["id", "statement", "hypothesis_kind"])),
        collection: None,
        entity_arrays: &[],
    },
    // 現在の義務。 今の `requirement-set`（技術要件の収集ファイル）と同じ置き場所で、schema 名と
    // 1件1ファイルであることで区別する。
    Shape {
        schema: "requirement",
        dir: "requirements",
        entity: Some(("REQ-", &["id", "statement"])),
        collection: None,
        // 配分を持つものだけが予算になる。 空で書くと、予算が黙って1件減る。
        entity_arrays: &[optional_rows("allocations")],
    },
    // 目標値が想定する規模（`DEC-GR0QPN` の写し方の6と14）。
    Shape {
        schema: "workload",
        dir: "verification/workloads",
        entity: Some((WORKLOAD_SCHEME, &["id", "title", "scope"])),
        collection: None,
        entity_arrays: &[required_rows("derived")],
    },
    // 繰り返し使う検証方法（D02）。 必須にしたのは、何を（`targets`）どの方法で（`method`）
    // 観測するかだけ。 資格（`capabilities.toml`）はこの2つから決まる。 実行の契約は任意。
    // `targets` は、空にした理由（`untargeted_reason`）を書けば空でよい。 見るのは
    // `probe::registrations`。
    Shape {
        schema: "probe",
        dir: "verification/probes",
        entity: Some(("PROBE-", &["id", "targets", "method"])),
        collection: None,
        entity_arrays: &[],
    },
];

/// 名乗った schema の形。
pub(crate) fn shape_of(schema: &str) -> Option<&'static Shape> {
    SHAPES
        .iter()
        .chain(TARGET_SHAPES)
        .find(|s| s.schema == schema)
}

/// `entries` を読んだ版での、`schema` の置き場所。 根からの相対で、`/` 区切り。
pub(crate) fn record_dir(root: &Path, entries: &[Entry], schema: &str) -> Option<String> {
    let rels: Vec<String> = entries
        .iter()
        .filter_map(|e| e.path.strip_prefix(root).ok())
        .map(|rel| rel.to_string_lossy().replace('\\', "/"))
        .collect();
    let dir = shape_of(schema)?.dir_in(Layout::of(&rels));
    Some(format!("{META_DIR}/{dir}"))
}

/// この schema の記録は、1件1ファイルで、ファイル名が ID と一致する（収集ファイルではない）。
pub(crate) fn is_one_per_file(schema: &str) -> bool {
    shape_of(schema).is_some_and(|s| s.entity.is_some())
}

/// 記録の ID が、目標の形（`<接頭辞>-<opaque>`、規模は `workload:<slug>`）でなければならない
/// schema。
pub(crate) fn is_target_only(schema: &str) -> bool {
    TARGET_SHAPES.iter().any(|s| s.schema == schema)
}

/// 技術要件の記録か。 収集ファイルの項目でも、1件1ファイルでも同じに扱う。
pub(crate) fn is_requirement(schema: &str) -> bool {
    matches!(schema, "requirement-set" | "requirement")
}

#[derive(Debug)]
pub(crate) struct Entry {
    pub(crate) path: PathBuf,
    pub(crate) shape: &'static Shape,
    pub(crate) table: toml::Table,
    /// ファイルの生の本文。
    ///
    /// `snapshot::id_lines` が行番号を引くのに使う。 版から読んだ `Entry`
    /// （`load_view` が git の版から作ったもの）では、作業ツリーのファイルを
    /// 読み直さずに済ませるために持つ——版によって作業ツリーと中身が違うので、
    /// ここで一度読んだ本文を後段が使い回さないと、旧い版の記録に今の作業
    /// ツリーの行番号が付く。
    pub(crate) text: String,
}

impl Entry {
    /// 収集ファイルの各項目。1件1ファイルの形なら空。
    pub(crate) fn items(&self) -> Vec<toml::Table> {
        let Some((key, _, _)) = self.shape.collection else {
            return Vec::new();
        };
        self.table
            .get(key)
            .and_then(toml::Value::as_array)
            .map(|a| a.iter().filter_map(|v| v.as_table().cloned()).collect())
            .unwrap_or_default()
    }
}

pub(crate) fn str_of<'a>(t: &'a toml::Table, key: &str) -> Option<&'a str> {
    t.get(key).and_then(toml::Value::as_str)
}

pub(crate) fn list_of(t: &toml::Table, key: &str) -> Vec<String> {
    t.get(key)
        .and_then(toml::Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|v| v.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default()
}

pub(crate) fn with_schema<'a>(
    entries: &'a [Entry],
    schema: &'static str,
) -> impl Iterator<Item = &'a Entry> {
    entries.iter().filter(move |e| e.shape.schema == schema)
}

/// 技術要件の登録簿。重複した ID は別に返す。
pub(crate) fn requirements(entries: &[Entry]) -> (BTreeMap<String, toml::Table>, Vec<String>) {
    let mut out = BTreeMap::new();
    let mut dups = Vec::new();
    for e in entries.iter().filter(|e| is_requirement(e.shape.schema)) {
        let records = if e.shape.entity.is_some() {
            vec![e.table.clone()]
        } else {
            e.items()
        };
        for item in records {
            let Some(id) = item.get("id").and_then(toml::Value::as_str) else {
                continue;
            };
            if out.insert(id.to_owned(), item.clone()).is_some() {
                dups.push(format!("{}: id `{id}` が重複している", e.path.display()));
            }
        }
    }
    (out, dups)
}

/// ID から、それを持つ項目の本文を引く。
///
/// 1件1ファイルの形も、収集ファイルの中の1件も、同じ引き方で返す。
/// どちらなのかは呼び側には関係がない——欲しいのは本文で、置き方ではない。
pub(crate) fn id_index(
    entries: &[Entry],
) -> BTreeMap<String, (&'static str, PathBuf, toml::Table)> {
    let mut out = BTreeMap::new();
    for e in entries {
        if let Some(id) = str_of(&e.table, "id").map(str::to_owned) {
            out.insert(id, (e.shape.schema, e.path.clone(), e.table.clone()));
        }
        for item in e.items() {
            if let Some(id) = str_of(&item, "id").map(str::to_owned) {
                out.insert(id, (e.shape.schema, e.path.clone(), item));
            }
        }
    }
    out
}
