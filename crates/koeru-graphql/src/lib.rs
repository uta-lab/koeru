//! consumer への契約を process 内で実行する層（`DEC-NWRM7M`）。
//!
//! 契約の正本は `meta/specs/application/schema/` の SDL で、ここの型はその実装。 型の形が
//! SDL とずれていないことは `tests/contract/` が見る（`DEC-TNRJ1G`）。
//!
//! 業務の規則を持たない。 [`koeru_runtime`] を呼び、結果を SDL の形へ写すだけ。
//! domain の型に GraphQL の derive を付けず、写す型をここに置く。
//!
//! # 領域を足すとき
//!
//! 1. 領域のファイル（`src/<領域>.rs`、SDL のファイルと同じ名前）を足す
//! 2. root に欄があるなら [`Query`] / [`Mutation`] / [`Subscription`] の組に1つ足す
//! 3. runtime の新しい入口が要るなら [`Services`] に欄を1つ足す
//! 4. `KOERU_WRITE_PENDING=1 cargo test -p koeru-graphql --test contract` で
//!    未実装の一覧（`pending.txt`）を作り直す
//!
//! resolver の失敗は、どれも `problem::Unexpected` にして返す。 async-graphql の
//! `Error` を文だけで作ると、code も確定の状態も失われ、内部の誤りとして出る。
//!
//! 確定を伴う Mutation の結果に、あとから読む面（`Project` など）を入れると、それが
//! 読めなかったとき、その失敗の確定の状態は `unknown` になる（[`Executor`]）。 同じ
//! `operationId` の送り直しで受領証を読み直せる。

mod audio;
mod context;
mod diagnostics;
mod distribution;
mod editor;
mod executor;
mod inputs;
mod intent;
mod jobs;
mod library;
mod operations;
mod privacy;
mod problem;
mod project;
mod recording;
mod repertoire;
mod review;
mod scalars;
mod shared;
mod subbank;
mod target;
mod voice;

use std::sync::LazyLock;

use async_graphql::{MergedObject, MergedSubscription, SDLExportOptions, SchemaBuilder};
use koeru_model::fingerprint::Digest;

pub use context::{OpenProjects, ProjectLifecycle, Refusal, Services};
pub use executor::{ExecuteRequest, ExecutionPanicked, Executor};
pub use operations::{Kind, Operations, OperationsError};

/// 応答。 GraphQL の `data` と `errors` をそのまま直列化する。
pub use async_graphql::Response;

/// 読みの root。 領域ごとの型を束ねる。
#[derive(MergedObject, Debug, Default)]
struct Query(
    project::ProjectQuery,
    library::LibraryQuery,
    privacy::PrivacyQuery,
    diagnostics::DiagnosticsQuery,
    audio::AudioQuery,
    recording::RecordingQuery,
    repertoire::RepertoireQuery,
);

/// 意図の root。
#[derive(MergedObject, Debug, Default)]
struct Mutation(
    project::ProjectMutation,
    library::LibraryMutation,
    privacy::PrivacyMutation,
    diagnostics::DiagnosticsMutation,
    audio::AudioMutation,
    subbank::SubbankMutation,
    recording::RecordingMutation,
    distribution::DistributionMutation,
    review::ReviewMutation,
    editor::EditorMutation,
    repertoire::RepertoireMutation,
);

/// 観測の root。
#[derive(MergedSubscription, Debug, Default)]
struct Subscription(
    project::ProjectSubscription,
    audio::AudioSubscription,
    jobs::JobSubscription,
);

type Schema = async_graphql::Schema<Query, Mutation, Subscription>;

fn builder() -> SchemaBuilder<Query, Mutation, Subscription> {
    Schema::build(
        Query::default(),
        Mutation::default(),
        Subscription::default(),
    )
    // `Problem` はどの欄の型にもなっていない。 登録しないと `... on Problem` が
    // 検証を通らず、SDL からも `implements Problem` ごと消える。
    .register_output_type::<problem::Problem>()
}

/// この実行が約束している契約の hash。 実行時の SDL の SHA-256。
///
/// canonical SDL の文字からは採らない。 説明の書き直しで変わり、まだ実装していない欄まで
/// 約束したことになる。
#[must_use]
pub fn contract_hash() -> &'static str {
    static HASH: LazyLock<String> =
        LazyLock::new(|| Digest::of(runtime_sdl().as_bytes()).to_string());
    &HASH
}

/// 実行時の schema を SDL にする。 canonical SDL との突き合わせに使う。
#[must_use]
pub fn runtime_sdl() -> String {
    builder()
        .finish()
        // 指定しないと `@specifiedBy` を書き出さず、canonical と一致しない。
        .sdl_with_options(SDLExportOptions::new().include_specified_by())
}
