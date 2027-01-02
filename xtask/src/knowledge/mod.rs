//! meta と FSL を読んだもの。 検査もコマンドも、読み方はここから引く。
//!
//! 引くのは `repo` と `diagnostic` だけ。 検査やコマンドを引かない。 例外は [`design`]（D00）で、
//! graph の `Registry` に載せる語彙を作るので `graph` の型を引く。 `graph` が引くのは
//! この module の下の読み取りだけで、`design` は引かない。

mod citing;
pub(crate) mod design;
mod design_links;
mod fsl;
mod ids;
mod load;
mod model;
mod refs;
mod renames;
mod snapshot;

pub(crate) use citing::CodeCitations;
pub(crate) use design_links::{DESIGN_LINKS_PATH, DesignLink, DesignLinks, UI_DIR};
pub(crate) use fsl::{ID_POLICY_FILE, fsl_ids, fsl_sites, fsl_sites_view, id_policy};
pub(crate) use ids::{
    Id, OPAQUE_LEN, RENUMBERING, TARGET_PREFIXES, is_renumbered, is_sample_opaque,
};
pub(crate) use load::{UNREADABLE, load, load_view};
pub(crate) use model::{
    Entry, id_index, is_one_per_file, is_requirement, is_target_only, list_of, moved_path,
    record_dir, requirements, str_of, with_schema,
};
pub(crate) use refs::{
    Abbreviation, IdForms, ScanScope, abbreviations, checks_quotes, citations, find_tr, id_tokens,
    keeps_legacy_samples, legacy_abbreviations, scanned_files, squash,
};
pub(crate) use renames::Renames;
// `Provenance` はまだここでは要らない。 `Record::provenance` の戻り値としては使えていて、
// 名指しで欲しい消費者が出たときにここへ足す。
pub(crate) use snapshot::{Fields, KnowledgeSnapshot, Record};
