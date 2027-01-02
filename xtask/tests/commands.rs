//! コマンドの振る舞いを、小さな fixture のリポジトリに対して固定する。
//!
//! 固定したのは main の `931a4ae` の振る舞い。 xtask を組み替えるあいだ（X01 以降）、
//! 意図しない変化をここで落とす。 出力を変えるなら、この試験を変えることが差分に出る。
//!
//! 実リポジトリの出力は突き合わせない。 meta が1件増えるたびに数が変わり、
//! 試験が壊れるのは meta を足した人になる。 ここでは一時ディレクトリに meta と specs の
//! 最小集合を組み、binary を外から叩いて、stdout・stderr・終了コード・書いたものを見る。
//!
//! 通過・失敗・未実行を分けて見る。 未実行は、`test-receipt` の対象外（`not-applicable`）、
//! 組み立たなかった試験 binary、知らない実行器で1件も数えなかった場合の3つ。
//!
//! fixture の ID は、このファイルの中では領域を小文字で書く（`TR-fix-01`）。 このファイルも
//! 実リポジトリの `check-references` が走査するので、大文字で書くと実在しない ID として落ちる。
//! 小文字の領域は ID の形に当たらない。 fixture へ書くとき・引数に渡すとき・出力と比べるときに
//! [`ids`] で大文字へ直す。

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

/// このファイルの中の書き方（`TR-fix-01`）を、fixture の ID（領域が `FIX`）に直す。
/// 付け直したあとの ID は `DEC-tgt011` のように書き、opaque を大文字に直す。
fn ids(text: &str) -> String {
    text.replace("-fix", "-FIX").replace("-tgt", "-TGT")
}

/// 一時ディレクトリに組んだリポジトリ。
struct Fixture {
    root: PathBuf,
}

/// 1回の実行の結果。 パスは `<root>` に置き換え、区切りは `/` に揃えてある。
#[derive(Debug)]
struct Run {
    code: i32,
    stdout: String,
    stderr: String,
}

impl Fixture {
    /// 空の `meta/` と `specs/` だけを持つリポジトリ。 名前は試験ごとに変える
    /// ——試験は並んで走るので、同じ場所を2つの試験が書き換えないように。
    fn empty(name: &str) -> Self {
        let root = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join("xtask-commands")
            .join(name);
        if root.exists() {
            fs::remove_dir_all(&root).expect("前の実行の fixture を消せる");
        }
        fs::create_dir_all(root.join("meta")).expect("meta を作れる");
        fs::create_dir_all(root.join("specs")).expect("specs を作れる");
        Self { root }
    }

    /// 検査が全部通る meta と specs と文書。
    fn valid(name: &str) -> Self {
        let fx = Self::empty(name);
        for (rel, text) in VALID {
            fx.write(rel, text);
        }
        fx
    }

    fn write(&self, rel: &str, text: &str) -> &Self {
        let p = self.root.join(ids(rel));
        if let Some(dir) = p.parent() {
            fs::create_dir_all(dir).expect("親を作れる");
        }
        fs::write(&p, ids(text)).expect("書ける");
        self
    }

    fn remove(&self, rel: &str) -> &Self {
        fs::remove_file(self.root.join(ids(rel))).expect("消せる");
        self
    }

    fn read(&self, rel: &str) -> String {
        fs::read_to_string(self.root.join(ids(rel))).expect("読める")
    }

    fn run(&self, args: &[&str]) -> Run {
        run_in(&self.root, args, &self.root)
    }

    /// fixture の中で git を叩く。 手元の設定（署名・改行の変換）に左右されないよう、
    /// fixture のリポジトリにだけ設定を置く。
    fn git(&self, args: &[&str]) -> String {
        let out = Command::new("git")
            .current_dir(&self.root)
            .args(args)
            .output()
            .expect("git を起動できる");
        assert!(
            out.status.success(),
            "git {args:?} が失敗した: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout)
            .expect("git の出力が UTF-8")
            .trim()
            .to_owned()
    }

    fn git_init(&self) {
        self.git(&["init", "-q"]);
        self.git(&["checkout", "-q", "-b", "main"]);
        for (k, v) in [
            ("user.name", "fixture"),
            ("user.email", "fixture@example.invalid"),
            ("commit.gpgsign", "false"),
            ("core.autocrlf", "false"),
        ] {
            self.git(&["config", k, v]);
        }
    }

    fn commit(&self, message: &str) {
        self.git(&["add", "-A"]);
        self.git(&["commit", "-q", "-m", message]);
    }
}

fn run_in(cwd: &Path, args: &[&str], root: &Path) -> Run {
    let out = Command::new(env!("CARGO_BIN_EXE_xtask"))
        .current_dir(cwd)
        .args(args.iter().map(|a| ids(a)))
        // CI の job の要約へ fixture の受領証を書き足さない。
        .env_remove("GITHUB_STEP_SUMMARY")
        // 組み立ては fixture の中に閉じる。 手元で `CARGO_TARGET_DIR` を指していると、
        // fixture の試験 binary が外の target に混ざる。
        .env("CARGO_TARGET_DIR", root.join("target"))
        .output()
        .expect("xtask を起動できる");
    Run {
        code: out.status.code().expect("終了コードがある"),
        stdout: normalize_output(&String::from_utf8_lossy(&out.stdout), root),
        stderr: normalize(&String::from_utf8_lossy(&out.stderr), root),
    }
}

/// [`normalize`] を、JSON の出力にも効くようにする。
///
/// JSON は文字列の中の `\` を `\\` と書くので、外側の文字列のまま置き換えると Windows の
/// パスが `<root>` にならず、区切りだけが `//` に化ける。 読んでから文字列ごとに直す。
fn normalize_output(text: &str, root: &Path) -> String {
    if let Ok(mut v) = serde_json::from_str::<serde_json::Value>(text.trim_end())
        && v.is_object()
    {
        normalize_json(&mut v, root);
        return format!("{v}\n");
    }
    normalize(text, root)
}

fn normalize_json(v: &mut serde_json::Value, root: &Path) {
    match v {
        serde_json::Value::String(s) => *s = normalize(s, root),
        serde_json::Value::Array(items) => items.iter_mut().for_each(|x| normalize_json(x, root)),
        serde_json::Value::Object(map) => map.values_mut().for_each(|x| normalize_json(x, root)),
        _ => {}
    }
}

/// 出力の中の fixture の場所を `<root>` にし、区切りを `/` に揃える。
///
/// macOS では作業ディレクトリが実体のパスで返ってくることがあるので、
/// 正規化したパスも置き換える。
fn normalize(text: &str, root: &Path) -> String {
    let mut out = text.to_owned();
    let mut roots = vec![root.display().to_string()];
    if let Ok(canonical) = fs::canonicalize(root) {
        roots.push(canonical.display().to_string());
    }
    // 長いほうから置き換える。 短いほうが長いほうの先頭と一致していると、半端に残る。
    roots.sort_by_key(|r| std::cmp::Reverse(r.len()));
    for r in roots {
        out = out.replace(&r, "<root>");
    }
    out.replace('\\', "/")
}

/// 期待する出力を、行の並びから作る。 各行に改行を付けてつなぎ、ID を [`ids`] で直す。
///
/// 報告の行は2字下げで始まる。 行継続（`\` 改行）で書くと字下げが消えるので、
/// 行ごとに書く。
fn lines(ls: &[&str]) -> String {
    ids(&ls.iter().map(|l| format!("{l}\n")).collect::<String>())
}

impl Run {
    #[track_caller]
    fn expect(&self, code: i32, stdout: &[&str], stderr: &[&str]) {
        assert_eq!(self.stdout, lines(stdout), "stdout が違う: {self:?}");
        assert_eq!(self.stderr, lines(stderr), "stderr が違う: {self:?}");
        assert_eq!(self.code, code, "終了コードが違う: {self:?}");
    }
}

const REQUIREMENTS: &str = r"schema = 'requirement-set'

[[requirement]]
id = 'TR-fix-01'
title = 'マスターを 44100 Hz で保つ'
confidence = 'Fact'
statement = 'マスターは 44100 Hz で保存する。'
formalized_as = ['REQ-fix-001']

[[requirement]]
id = 'TR-fix-02'
title = '名前を正規化する'
confidence = 'Assumption'
statement = '名前は TR-fix-01 のあとで正規化する。'
depends_on = ['TR-fix-01']
needs_component = false
notes = ['一つ目の注記', '二つ目の注記']
";

const DECISION_1: &str = r"schema = 'decision'
id = 'DEC-fix-001'
constraint_label = '保存の形式'
title = 'WAV で保存する'
status = 'accepted'
owner = 'fixture'
options = ['WAV', 'FLAC']
selected = 'WAV'
rationale = '読み書きが単純。'
review_triggers = ['FLAC が要るようになったとき', '容量が問題になったとき']
affects_requirements = ['TR-fix-01']
";

const DECISION_2: &str = r"schema = 'decision'
id = 'DEC-fix-002'
constraint_label = '名前の規則'
title = '名前は NFD にする'
status = 'superseded'
superseded_by = 'DEC-fix-003'
owner = 'fixture'
options = ['NFD', 'NFC']
selected = 'NFD'
rationale = '古い判断。'
review_triggers = ['なし']
";

const DECISION_3: &str = r"schema = 'decision'
id = 'DEC-fix-003'
constraint_label = '名前の規則'
title = '名前は NFC にする'
status = 'accepted'
supersedes = ['DEC-fix-002']
owner = 'fixture'
options = ['NFD', 'NFC']
selected = 'NFC'
rationale = '配布先が NFC を前提にしている。'
review_triggers = ['配布先が変わったとき']
";

const QUESTION: &str = r"schema = 'question'
id = 'Q-fix-001'
title = 'FLAC は要るか'
status = 'open'
owner = 'fixture'
why_it_matters = '配布の容量が変わる。'
how_to_close = '利用者に聞く。'
blocks_profiles = ['PROFILE-fix-2']
affects_decisions = ['DEC-fix-001']
";

const PROFILE_1: &str = r"schema = 'profile'
id = 'PROFILE-fix-1'
title = '最初のリリース'
status = 'active'
includes_requirements = ['TR-fix-01', 'TR-fix-02']
includes_fsl = ['REQ-fix-001']
decisions = ['DEC-fix-001']
budgets = ['BUDGET-fix-001']
";

const PROFILE_2: &str = r"schema = 'profile'
id = 'PROFILE-fix-2'
title = '次のリリース'
status = 'planned'
";

const BUDGET: &str = r"schema = 'budget'
id = 'BUDGET-fix-001'
title = 'メモリ'
limit = 1000
unit = 'MB'
scope = '常駐'

[[allocations]]
item = '共通'
value = 300
measured = true

[[allocations]]
item = '収録'
value = 400
mode = '収録中'

[[allocations]]
item = '編集'
value = 500
mode = '編集中'

[[allocations]]
item = '小計'
kind = 'subtotal'
value = 9999

[[allocations]]
item = '未定'
mode = '編集中'
";

const COMPONENTS: &str = r"schema = 'component-ledger'

[[component]]
id = 'CMP-fix-001'
name = 'hound'
purpose = 'WAV の読み書き'
license = 'Apache-2.0'
status = '採用'
decided_by = 'DEC-fix-001'
supports_requirements = ['TR-fix-01']

[[component]]
id = 'CMP-fix-002'
name = 'flac'
purpose = 'FLAC の読み書き'
license = 'MIT'
status = '不適'
decided_by = 'DEC-fix-001'
supports_requirements = ['TR-fix-02']
";

const PROBE: &str = r"schema = 'probe'
id = 'PROBE-P00001'
title = 'fixture'
method = 'executed-test'
targets = ['TR-fix-01', 'REQ-fix-001']
runner = 'cargo'
package = 'fx'
target = 'lib'
platforms = ['macos', 'linux', 'windows']
min_cases = 1
";

const PROBE_REL: &str = "meta/verification/probes/PROBE-P00001.toml";

/// 観測方法の資格の表。 Probe の方法と仮説の種類は、ここにある語でなければ落ちる。
const CAPABILITIES: &str = r"schema = 'evidence-capability'

[[capability]]
hypothesis_kind = 'fixture'
method = 'executed-test'
support = 'can-support'
source = 's'
";

const CAPABILITIES_REL: &str = "meta/verification/capabilities.toml";

const FSL: &str = r#"// fixture
@requirement("REQ-fix-001")
acceptance AC-fix-001 {
}
"#;

const GUIDE: &str = r"# 手引き

保存は `TR-fix-01` の「44100 Hz で保存する」に従う。
形式は `DEC-fix-001`、リリースは `PROFILE-fix-1`。
";

const VALID: &[(&str, &str)] = &[
    ("meta/requirements/core.toml", REQUIREMENTS),
    ("meta/decisions/DEC-fix-001.toml", DECISION_1),
    ("meta/decisions/DEC-fix-002.toml", DECISION_2),
    ("meta/decisions/DEC-fix-003.toml", DECISION_3),
    ("meta/questions/Q-fix-001.toml", QUESTION),
    ("meta/profiles/PROFILE-fix-1.toml", PROFILE_1),
    ("meta/profiles/PROFILE-fix-2.toml", PROFILE_2),
    ("meta/budgets/BUDGET-fix-001.toml", BUDGET),
    ("meta/evidence/components.toml", COMPONENTS),
    (PROBE_REL, PROBE),
    (CAPABILITIES_REL, CAPABILITIES),
    ("specs/fixture.fsl", FSL),
    ("docs/guide.md", GUIDE),
];

const USAGE: &[&str] = &[
    "使い方: cargo xtask <check-meta|check-budgets|check-coverage",
    "  check-references|check-profile <ID>",
    "  index-decisions|index-fsl-ids|next-id <接頭辞>|new-id <接頭辞>|dump-requirements",
    "  migrate <expand|move|renumber|split> [--apply]",
    "  touched [<base>]",
    "  context --root <ID|パス>... [--at <rev>] [--from <rev>] [--format md|json] [--budget <n>]",
    "  check-portfolio|test-receipt [--runner cargo|bun]",
    "  portfolio [--receipts <dir>]... [--format human|json]",
    "  design-debt [--human | --receipts <dir>...] [--format human|json]",
    "  check-schema>",
];

// ## 入口

#[test]
fn 引数が無ければ使い方を出して失敗する() {
    let fx = Fixture::valid("usage");
    fx.run(&[]).expect(1, USAGE, &[]);
    fx.run(&["no-such-command"]).expect(1, USAGE, &[]);
}

#[test]
fn meta_と_specs_を持つ親が無ければ失敗する() {
    let dir = std::env::temp_dir().join(format!("xtask-no-root-{}", std::process::id()));
    fs::create_dir_all(&dir).expect("作れる");
    let run = run_in(&dir, &["check-meta"], &dir);
    fs::remove_dir_all(&dir).expect("消せる");
    run.expect(
        1,
        &[],
        &["リポジトリのルートが見つからない: meta/ と specs/ を持つ親が無い"],
    );
}

/// 作業ディレクトリが下の階層でも、`meta/` と `specs/` を持つ親を根にする。
#[test]
fn 下の階層からでも根を見つける() {
    let fx = Fixture::valid("nested-cwd");
    let run = run_in(&fx.root.join("docs"), &["next-id", "DEC-fix"], &fx.root);
    assert_eq!(run.code, 0, "{run:?}");
    assert!(run.stdout.starts_with(&ids("DEC-fix-004\n")), "{run:?}");
}

// ## check-meta

/// git のリポジトリではない fixture では、前の版と比べる相手が無い。 `check-meta` はそう1行出す。
/// fixture は別のリポジトリの `target/` の下にあるが、根ではないので親を基準にはしない。
const NO_BASELINE: &str = "  比較の基準: なし（git のリポジトリの根ではない）";

#[test]
fn check_meta_は整った_meta_を通す() {
    Fixture::valid("check-meta-ok").run(&["check-meta"]).expect(
        0,
        &[
            "  FSL の要求 2 件 / 技術要件 2 件 / 部品台帳 2 件 / 性能目標 0 件",
            "  budget 1 / component-ledger 1 / decision 3 / evidence-capability 1 / probe 1 / profile 2 / question 1 / requirement-set 1",
            NO_BASELINE,
            "check-meta: ok",
        ],
        &[],
    );
}

/// 収集ファイルの各項目だけでなく、ファイル直下の relation も検査する。
#[test]
fn check_meta_は収集ファイル直下の参照切れを落とす() {
    let fx = Fixture::valid("check-meta-collection-source");
    fx.write(
        "meta/requirements/core.toml",
        &REQUIREMENTS.replace(
            "schema = 'requirement-set'",
            "schema = 'requirement-set'\naffects_requirements = ['TR-fix-404']",
        ),
    );
    fx.run(&["check-meta"]).expect(
        1,
        &[
            "  FSL の要求 2 件 / 技術要件 2 件 / 部品台帳 2 件 / 性能目標 0 件",
            "  budget 1 / component-ledger 1 / decision 3 / evidence-capability 1 / probe 1 / profile 2 / question 1 / requirement-set 1",
            NO_BASELINE,
            "  NG <root>/meta/requirements/core.toml: affects_requirements の `TR-fix-404` は技術要件に存在しない",
            "check-meta: 1 件",
        ],
        &[],
    );
}

/// 観測方法の資格の表（D02）。 表の誤りは `check-meta` が落とす。 表が正しければ通る。
#[test]
fn check_meta_は資格の表の誤りを落とす() {
    let fx = Fixture::valid("check-meta-capability");
    let ok = fx.run(&["check-meta"]);
    assert_eq!(ok.code, 0, "{ok:?}");
    fx.write(
        CAPABILITIES_REL,
        &format!(
            "{CAPABILITIES}\n[[capability]]\nhypothesis_kind = 'other'\n\
             method = 'executed-test'\nsupport = 'maybe'\nsource = 's'\n"
        ),
    );
    let run = fx.run(&["check-meta"]);
    assert_eq!(run.code, 1, "{run:?}");
    assert!(
        run.stdout.contains(
            "資格の表の support `maybe` は can-support / cannot-support / \
             hypothesis-generation-only / context-dependent のいずれでもない"
        ),
        "{run:?}"
    );
    assert!(run.stdout.ends_with("check-meta: 1 件\n"), "{run:?}");
}

/// 読み込みの段の失敗（形を名乗らない・知らない形・置き場所の違い・形と中身の不一致）。
#[test]
fn check_meta_は形の崩れた_meta_を落とす() {
    let fx = Fixture::valid("check-meta-shape");
    fx.write("meta/decisions/nameless.toml", "id = 'DEC-fix-900'\n")
        .write("meta/questions/weird.toml", "schema = 'nonsense'\n")
        .write("meta/profiles/misplaced.toml", DECISION_1)
        .write(
            "meta/decisions/DEC-fix-009.toml",
            r"schema = 'decision'
id = 'DEC-fix-010'
title = 'あ'
status = 'accepted'
options = []
selected = ''
rationale = ''
review_triggers = []

[[optoins]]
x = 1
",
        )
        .write(
            "meta/budgets/BUDGET-fix-002.toml",
            "schema = 'budget'\nid = 'BUDGET-fix-002'\ntitle = 'あ'\nlimit = 1\nunit = 'MB'\nscope = 'あ'\n",
        )
        .write(
            "meta/budgets/targets.toml",
            "schema = 'target-set'\n\n[[targt]]\nid = 'TGT-001'\n\n[[target]]\nid = 'X-001'\nitem = 'a'\n",
        )
        .write(
            "meta/verification/empty.toml",
            "schema = 'evidence-capability'\n",
        );
    // 読み込みの失敗が先に、パスの順で並ぶ。 形の検査の失敗はその後に、読めたものの順で。
    fx.run(&["check-meta"]).expect(
        1,
        &[
            "  FSL の要求 2 件 / 技術要件 2 件 / 部品台帳 2 件 / 性能目標 1 件",
            "  budget 2 / component-ledger 1 / decision 4 / evidence-capability 2 / probe 1 / profile 2 / question 1 / requirement-set 1 / target-set 1",
            NO_BASELINE,
            "  NG <root>/meta/decisions/nameless.toml: `schema` が無い。ファイルは自分の形を名乗る必要がある",
            "  NG <root>/meta/profiles/misplaced.toml: schema `decision` は meta/decisions/ に置く",
            "  NG <root>/meta/questions/weird.toml: 知らない schema `nonsense`",
            "  NG <root>/meta/budgets/BUDGET-fix-002.toml: schema `budget` は `[[allocations]]` を1件以上持つ必要がある",
            "  NG <root>/meta/budgets/targets.toml: schema `target-set` の知らない `[[targt]]` がある。`[[target]]` の打ち間違いではないか",
            "  NG <root>/meta/budgets/targets.toml: [[target]] の 0 件目に `goal` が無い",
            "  NG <root>/meta/budgets/targets.toml: [[target]] の id `X-001` は `TGT-` で始まる必要がある",
            "  NG <root>/meta/decisions/DEC-fix-009.toml: 必須項目 `owner` が無い",
            "  NG <root>/meta/decisions/DEC-fix-009.toml: ファイル名が id `DEC-fix-010` と一致しない",
            "  NG <root>/meta/decisions/DEC-fix-009.toml: schema `decision` の知らない `[[optoins]]` がある。許すのは [] だけ",
            "  NG <root>/meta/verification/empty.toml: schema `evidence-capability` は `[[capability]]` を1件以上持つ必要がある",
            "check-meta: 11 件",
        ],
        &[],
    );
}

/// TOML として読めないファイル。 文言の後ろ半分は toml crate の診断なので、版で変わる。
/// 固定するのは先頭と、落ちることだけ。
#[test]
fn check_meta_は_toml_として読めないファイルを落とす() {
    let fx = Fixture::valid("check-meta-toml");
    fx.write("meta/evidence/broken.toml", "schema = \n");
    let run = fx.run(&["check-meta"]);
    assert_eq!(run.code, 1, "{run:?}");
    assert!(
        run.stdout.contains(
            "\n  NG <root>/meta/evidence/broken.toml: TOML として読めない: TOML parse error"
        ),
        "{run:?}"
    );
    assert!(run.stdout.ends_with("check-meta: 1 件\n"), "{run:?}");
}

/// 読み込んだあとの意味の検査（参照先の実在、置き換えの両側、所属、重複）。
#[test]
fn check_meta_は参照の切れた_meta_を落とす() {
    let fx = Fixture::valid("check-meta-refs");
    fx.write(
        "meta/requirements/core.toml",
        &format!(
            "{REQUIREMENTS}
[[requirement]]
id = 'TR-fix-03'
title = '孤児'
confidence = 'Maybe'
statement = ''
depends_on = ['TR-fix-77']
formalized_as = ['REQ-fix-404']
notes = ['TR-fix-88 を見る']

[[requirement]]
id = 'TR-fix-01'
title = '重複'
confidence = 'Fact'
statement = '重複した'
"
        ),
    )
    .write(
        "meta/decisions/DEC-fix-003.toml",
        &DECISION_3.replace(
            "supersedes = ['DEC-fix-002']",
            "supersedes = ['DEC-fix-001', 'DEC-fix-404']",
        ),
    )
    .write(
        "meta/decisions/DEC-fix-001.toml",
        &DECISION_1.replace(
            "affects_requirements = ['TR-fix-01']",
            "affects_requirements = ['TR-fix-01', 'TR-fix-01', 'TR-fix-55']\naffects_fsl = ['REQ-fix-999']\naffects_budgets = ['BUDGET-fix-404']\nundecided_in = ['specs/fixture.fsl', 'specs/missing.fsl']",
        ),
    )
    .write(
        "meta/profiles/PROFILE-fix-2.toml",
        &format!("{PROFILE_2}includes_requirements = ['TR-fix-02']\n"),
    )
    .write(
        "meta/evidence/components.toml",
        &format!(
            "{COMPONENTS}
[[component]]
id = 'CMP-fix-003'
name = 'x'
purpose = 'x'
license = 'MIT'
status = '採用'

[[component]]
id = 'CMP-fix-004'
name = 'y'
purpose = 'y'
license = 'MIT'
status = '採用候補'
decided_by = 'DEC-fix-404'
"
        ),
    )
    .write(
        PROBE_REL,
        &PROBE.replace("'REQ-fix-001']", "'REQ-fix-001', 'TR-fix-404']"),
    );
    fx.run(&["check-meta"]).expect(
        1,
        &[
            "  FSL の要求 2 件 / 技術要件 3 件 / 部品台帳 4 件 / 性能目標 0 件",
            "  budget 1 / component-ledger 1 / decision 3 / evidence-capability 1 / probe 1 / profile 2 / question 1 / requirement-set 1",
            NO_BASELINE,
            "  NG <root>/meta/requirements/core.toml: id `TR-fix-01` が重複している",
            "  NG TR-fix-03: 確度 `Maybe` は Fact / Assumption / Unknown のいずれでもない",
            "  NG TR-fix-03: 本文が空",
            "  NG TR-fix-03: depends_on の `TR-fix-77` は登録簿に存在しない",
            "  NG TR-fix-03: formalized_as の `REQ-fix-404` は FSL に存在しない",
            "  NG TR-fix-03 が参照する `TR-fix-88` は登録簿に存在しない",
            "  NG DEC-fix-003 が DEC-fix-001 を置き換えているのに、DEC-fix-001 の status が `accepted` のまま",
            "  NG DEC-fix-001 に superseded_by = 'DEC-fix-003' が無い",
            "  NG DEC-fix-003 の supersedes が指す DEC-fix-404 が無い",
            "  NG DEC-fix-404 に superseded_by = 'DEC-fix-003' が無い",
            "  NG DEC-fix-002 は DEC-fix-003 に置き換えられたと言うが、DEC-fix-003 の supersedes に無い",
            "  NG PROBE-P00001: targets の `TR-fix-404` は存在しない",
            "  NG TR-fix-02 が複数のマイルストーンに属している: PROFILE-fix-1, PROFILE-fix-2",
            "  NG どのマイルストーンにも属さない要件が 1 件ある: TR-fix-03 ...",
            "  NG <root>/meta/evidence/components.toml: `CMP-fix-003` は採否を決めているのに decided_by が無い。理由と撤回条件を持つ判断記録へ繋ぐこと",
            "  NG <root>/meta/evidence/components.toml: decided_by の `DEC-fix-404` という判断記録は存在しない",
            "  NG <root>/meta/requirements/core.toml: id `TR-fix-01` が <root>/meta/requirements/core.toml と重複している",
            "  NG <root>/meta/decisions/DEC-fix-001.toml: affects_requirements に `TR-fix-01` が2度出ている",
            "  NG <root>/meta/decisions/DEC-fix-001.toml: affects_requirements の `TR-fix-55` は技術要件に存在しない",
            "  NG <root>/meta/decisions/DEC-fix-001.toml: affects_fsl の `REQ-fix-999` はFSL の要求に存在しない",
            "  NG <root>/meta/decisions/DEC-fix-001.toml: affects_budgets の `BUDGET-fix-404` という meta は存在しない",
            "  NG <root>/meta/decisions/DEC-fix-001.toml: specs/fixture.fsl に未決の印が無い",
            "  NG <root>/meta/decisions/DEC-fix-001.toml: specs/missing.fsl が読めない",
            "  NG <root>/meta/decisions/DEC-fix-003.toml: supersedes の `DEC-fix-404` という meta は存在しない",
            "check-meta: 24 件",
        ],
        &[],
    );
}

/// 読み込みの段の失敗は、どのコマンドでも落ちる。 ただし入口の2つだけは例外。
#[test]
fn 読み込みの失敗はコマンドを問わず落とす() {
    let fx = Fixture::valid("load-error");
    fx.write("meta/decisions/nameless.toml", "id = 'DEC-fix-900'\n");
    // 自分の検査は最後まで走り、読み込みの失敗が報告に混ざる。
    fx.run(&["check-budgets"]).expect(
        1,
        &[
            "  BUDGET-fix-001: 山 800MB（編集中） / 上限 1000MB（80%）工程 4 件 / 実測済みでない 3 / 数値未設定 1",
            "      収録中: 700MB（共通 300MB を含む）",
            "      編集中: 800MB（共通 300MB を含む）",
            "  NG <root>/meta/decisions/nameless.toml: `schema` が無い。ファイルは自分の形を名乗る必要がある",
            "check-budgets: 1 件",
        ],
        &[],
    );
    // 番号は出す。 終了コードだけが失敗になる。
    fx.run(&["next-id", "DEC-fix"]).expect(
        1,
        &[
            "DEC-fix-004",
            "  `DEC-fix` は 3 件、最大は DEC-fix-003",
            "  NG <root>/meta/decisions/nameless.toml: `schema` が無い。ファイルは自分の形を名乗る必要がある",
            "next-id: 1 件",
        ],
        &[],
    );
    // 使い方と `dump-requirements` は、読み込みの失敗を報告せずに終わる。
    fx.run(&[]).expect(1, USAGE, &[]);
    let dump = fx.run(&["dump-requirements"]);
    assert_eq!(dump.code, 0, "{dump:?}");
    assert!(dump.stderr.is_empty(), "{dump:?}");
}

// ## check-budgets

#[test]
fn check_budgets_はモードごとの山を上限と比べる() {
    let fx = Fixture::valid("check-budgets");
    // 小計行は数えない。 値の無い行は 0 として数え、数値未設定として出す。
    fx.run(&["check-budgets"]).expect(
        0,
        &[
            "  BUDGET-fix-001: 山 800MB（編集中） / 上限 1000MB（80%）工程 4 件 / 実測済みでない 3 / 数値未設定 1",
            "      収録中: 700MB（共通 300MB を含む）",
            "      編集中: 800MB（共通 300MB を含む）",
            "check-budgets: ok",
        ],
        &[],
    );
    fx.write(
        "meta/budgets/BUDGET-fix-001.toml",
        &BUDGET.replace("limit = 1000", "limit = 700"),
    );
    fx.run(&["check-budgets"]).expect(
        1,
        &[
            "  BUDGET-fix-001: 山 800MB（編集中） / 上限 700MB（114%）工程 4 件 / 実測済みでない 3 / 数値未設定 1",
            "      収録中: 700MB（共通 300MB を含む）",
            "      編集中: 800MB（共通 300MB を含む）",
            "  NG BUDGET-fix-001: 編集中 の合計 800MB が上限 700MB を超えている（100MB 超過）",
            "check-budgets: 1 件",
        ],
        &[],
    );
    fx.write(
        "meta/budgets/BUDGET-fix-001.toml",
        &BUDGET.replace("limit = 1000", "limit = '千'"),
    );
    fx.run(&["check-budgets"]).expect(
        1,
        &[
            "  NG <root>/meta/budgets/BUDGET-fix-001.toml: `limit` が整数でない",
            "check-budgets: 1 件",
        ],
        &[],
    );
}

// ## check-coverage

#[test]
fn check_coverage_は支えの無い要件を落とす() {
    let fx = Fixture::valid("check-coverage");
    // `不適` の部品は支えない。 `needs_component = false` の要件は数えない。
    fx.run(&["check-coverage"]).expect(
        0,
        &[
            "  採る見込みの部品 1 件 / うち要件を指しているもの 1 件",
            "  要件 2 件 / 外部部品が要らないと宣言 1 件 / 支える部品がある 1 件 / 無い 0 件",
            "check-coverage: ok",
        ],
        &[],
    );
    fx.write(
        "meta/requirements/core.toml",
        &format!(
            "{REQUIREMENTS}
[[requirement]]
id = 'TR-fix-03'
title = '支えが無い'
confidence = 'Unknown'
statement = '誰も支えない。'
"
        ),
    )
    .write(
        "meta/evidence/components.toml",
        &COMPONENTS.replace("status = '不適'", "status = '参照のみ'"),
    );
    // `参照のみ` の部品は支える側に数える。
    fx.run(&["check-coverage"]).expect(
        1,
        &[
            "  採る見込みの部品 2 件 / うち要件を指しているもの 2 件",
            "  要件 3 件 / 外部部品が要らないと宣言 1 件 / 支える部品がある 2 件 / 無い 1 件",
            "  NG TR-fix-03 を支える部品が1つも無い",
            "  NG TR-fix-02 は needs_component = false なのに、支える部品が宣言されている",
            "check-coverage: 2 件",
        ],
        &[],
    );
}

// ## check-references

#[test]
fn check_references_は実体の無い_id_と古い引用を落とす() {
    let fx = Fixture::valid("check-references");
    fx.run(&["check-references"]).expect(
        0,
        &[
            "  ID 参照 3 件、実体 14 種",
            "  引用 1 件",
            "check-references: ok",
        ],
        &[],
    );
    fx.write(
        "src/lib.rs",
        "//! `TR-fix-99` と `DEC-fix-404` を引く。\n//! `TR-fix-01` の「48000 Hz で保存する」\n// `REQ-fix-001` と `AC-fix-001` は FSL にある。\n// `TR-fix02` は形が違うので拾わない。\n",
    )
    // 生成物と走査外の拡張子は見ない。
    .write("src/bindings.gen.ts", "// `TR-fix-98`\n")
    .write("notes.txt", "`TR-fix-97`\n")
    .write("target/x.md", "`TR-fix-96`\n")
    .write("talks/refs/owner/repo/deck/script.md", "`TR-fix-95`\n");
    fx.run(&["check-references"]).expect(
        1,
        &[
            "  ID 参照 8 件、実体 14 種",
            "  引用 2 件",
            "  NG DEC-fix-404 の実体が無い（src/lib.rs:1）",
            "  NG TR-fix-99 の実体が無い（src/lib.rs:1）",
            "  NG src/lib.rs:2: TR-fix-01 に「48000 Hz で保存する」という文字列が無い",
            "check-references: 3 件",
        ],
        &[],
    );
}

// ## check-profile

#[test]
fn check_profile_は未決の問いが塞ぐプロファイルを落とす() {
    let fx = Fixture::valid("check-profile");
    fx.run(&["check-profile", "PROFILE-fix-1"]).expect(
        0,
        &[
            "  PROFILE-fix-1: FSL の要求 1 件 / 決定 1 件 / 予算 1 件",
            "check-profile: ok",
        ],
        &[],
    );
    fx.run(&["check-profile", "PROFILE-fix-2"]).expect(
        1,
        &[
            "  PROFILE-fix-2: FSL の要求 0 件 / 決定 0 件 / 予算 0 件",
            "  NG Q-fix-001 が未決のまま PROFILE-fix-2 を塞いでいる: FLAC は要るか",
            "check-profile: 1 件",
        ],
        &[],
    );
    fx.run(&["check-profile", "PROFILE-fix-9"]).expect(
        1,
        &[
            "  NG `PROFILE-fix-9` というプロファイルが無い",
            "check-profile: 1 件",
        ],
        &[],
    );
    fx.run(&["check-profile"])
        .expect(1, &[], &["使い方: cargo xtask check-profile <PROFILE-ID>"]);
    // 閉じた問いは塞がない。
    fx.write(
        "meta/questions/Q-fix-001.toml",
        &QUESTION.replace("status = 'open'", "status = 'closed'"),
    );
    fx.run(&["check-profile", "PROFILE-fix-2"]).expect(
        0,
        &[
            "  PROFILE-fix-2: FSL の要求 0 件 / 決定 0 件 / 予算 0 件",
            "check-profile: ok",
        ],
        &[],
    );
}

// ## index-decisions

#[test]
fn index_decisions_は索引を書き_check_で古さを見る() {
    let fx = Fixture::valid("index-decisions");
    // 索引が無いうちは古い。
    fx.run(&["index-decisions", "--check"]).expect(
        1,
        &[
            "  判断記録 3 件",
            "  NG meta/decisions/README.md が古い。`cargo xtask index-decisions` で作り直す",
            "index-decisions: 1 件",
        ],
        &[],
    );
    fx.run(&["index-decisions"]).expect(
        0,
        &["  判断記録 3 件を索引にした", "index-decisions: ok"],
        &[],
    );
    assert_eq!(
        fx.read("meta/decisions/README.md"),
        lines(&[
            "# 判断記録の索引",
            "",
            "`schema = 'decision'` のファイルの一覧。この索引は手で書かない。",
            "`cargo xtask index-decisions` が `meta/decisions/*.toml` から作る。",
            "中身を直すのは各 TOML 側で、索引は作り直す。",
            "",
            "読み方と規律は [../README.md](../README.md)。置き換えの関係（`supersedes` /",
            "`superseded_by` / `status = 'superseded'`）は `cargo xtask check-meta` が双方向で検査する。",
            "",
            "| ID | 何についての判断か | 決めたこと | 状態 |",
            "|---|---|---|---|",
            "| [DEC-fix-001](DEC-fix-001.toml) | 保存の形式 | WAV で保存する | accepted |",
            "| [DEC-fix-002](DEC-fix-002.toml) | 名前の規則 | 名前は NFD にする | superseded |",
            "| [DEC-fix-003](DEC-fix-003.toml) | 名前の規則 | 名前は NFC にする | accepted |",
            "",
            "3 件。",
        ])
    );
    fx.run(&["index-decisions", "--check"]).expect(
        0,
        &["  判断記録 3 件", "index-decisions: ok"],
        &[],
    );
    fx.write(
        "meta/decisions/DEC-fix-001.toml",
        &DECISION_1.replace("WAV で保存する", "WAV で残す"),
    );
    fx.run(&["index-decisions", "--check"]).expect(
        1,
        &[
            "  判断記録 3 件",
            "  NG meta/decisions/README.md が古い。`cargo xtask index-decisions` で作り直す",
            "index-decisions: 1 件",
        ],
        &[],
    );
}

// ## next-id

#[test]
fn next_id_は既にある番号の次を桁を揃えて出す() {
    let fx = Fixture::valid("next-id");
    fx.run(&["next-id", "DEC-fix"]).expect(
        0,
        &[
            "DEC-fix-004",
            "  `DEC-fix` は 3 件、最大は DEC-fix-003",
            "next-id: ok",
        ],
        &[],
    );
    // 収集ファイルの中の ID も数える。 桁は既にあるものに合わせる。
    fx.run(&["next-id", "TR-fix"]).expect(
        0,
        &[
            "TR-fix-03",
            "  `TR-fix` は 2 件、最大は TR-fix-02",
            "next-id: ok",
        ],
        &[],
    );
    // 1件も無ければ3桁から始める。
    fx.run(&["next-id", "NEW-fix"]).expect(
        0,
        &["NEW-fix-001", "  `NEW-fix` はまだ1件も無い", "next-id: ok"],
        &[],
    );
    fx.run(&["next-id"])
        .expect(1, &[], &["使い方: cargo xtask next-id <接頭辞>"]);
    // 抜けは言うが、埋めない。
    fx.write(
        "meta/decisions/DEC-fix-005.toml",
        &DECISION_1.replace("DEC-fix-001", "DEC-fix-005"),
    );
    fx.run(&["next-id", "DEC-fix"]).expect(
        0,
        &[
            "DEC-fix-006",
            "  抜けている番号がある: DEC-fix-004",
            "  `DEC-fix` は 4 件、最大は DEC-fix-005",
            "next-id: ok",
        ],
        &[],
    );
}

// ## dump-requirements

#[test]
fn dump_requirements_は区切り文字で要件を書き出す() {
    let fx = Fixture::valid("dump-requirements");
    let run = fx.run(&["dump-requirements"]);
    // US(0x1f) 区切りの欄、RS(0x1e) 区切りのレコード。 欄は ID・題・確信度・
    // depends_on（`,` 区切り）・本文・注記（1件1欄）。 末尾に改行は無い。
    assert_eq!(
        run.stdout,
        ids(&[
            "TR-fix-01\u{1f}マスターを 44100 Hz で保つ\u{1f}Fact\u{1f}\u{1f}マスターは 44100 Hz で保存する。\u{1e}",
            "TR-fix-02\u{1f}名前を正規化する\u{1f}Assumption\u{1f}TR-fix-01\u{1f}名前は TR-fix-01 のあとで正規化する。\u{1f}一つ目の注記\u{1f}二つ目の注記\u{1e}",
        ]
        .concat()),
        "{run:?}"
    );
    assert_eq!(run.stderr, "", "{run:?}");
    assert_eq!(run.code, 0, "{run:?}");
}

// ## touched

#[test]
fn touched_は差分が引く_id_を本文ごと出す() {
    let fx = Fixture::valid("touched");
    fx.write("src/lib.rs", "pub fn a() {}\n").write(
        "meta/requirements/extra.toml",
        "schema = 'requirement-set'\n\n[[requirement]]\nid = 'TR-fix-03'\ntitle = '消える'\nconfidence = 'Fact'\nstatement = '消える要件。'\n",
    );
    fx.git_init();
    fx.write(".gitignore", "target/\n");
    fx.commit("base");
    let base = fx.git(&["rev-parse", "HEAD"]);

    fx.git(&["checkout", "-q", "-b", "feature"]);
    fx.write(
        "src/lib.rs",
        "/// 44100 Hz で保つ（`TR-fix-01`）。 形は `REQ-fix-001`。\n/// `TR-fix-99` は無い。\npub fn a() {}\n",
    )
    .write(
        "meta/requirements/core.toml",
        &REQUIREMENTS.replace("のあとで正規化する", "の前に正規化する"),
    )
    .remove("meta/requirements/extra.toml")
    .write("config.yml", "on: push\n");
    fx.commit("feature");
    // コミットしていない変更と、追跡していないファイルも見る。
    fx.write(
        "docs/guide.md",
        &format!("{GUIDE}\n判断は `DEC-fix-001` を見る。\n"),
    )
    .write("docs/new.md", "`Q-fix-001` が残っている。\n")
    .write("notes.txt", "メモ\n");

    // 消えた要件は base の原文を指す。 書き換えた要件は、変わった行の旧側と新側の両方で引く。
    let run = fx.run(&["touched"]);
    let expected = lines(&[
        "# main...HEAD が触れた契約",
        "",
        "## DEC-fix-001 — WAV で保存する",
        "",
        "正本: `meta/decisions/DEC-fix-001.toml`",
        "引いている場所: docs/guide.md:4, docs/guide.md:6",
        "状態: accepted ／ 選んだ案: WAV",
        "",
        "覆る条件:",
        "- FLAC が要るようになったとき",
        "- 容量が問題になったとき",
        "",
        "## PROFILE-fix-1 — 最初のリリース",
        "",
        "正本: `meta/profiles/PROFILE-fix-1.toml`",
        "引いている場所: docs/guide.md:4",
        "状態: active",
        "",
        "## Q-fix-001 — FLAC は要るか",
        "",
        "正本: `meta/questions/Q-fix-001.toml`",
        "引いている場所: docs/new.md:1",
        "状態: open",
        "",
        "配布の容量が変わる。",
        "",
        "閉じ方: 利用者に聞く。",
        "",
        "## REQ-fix-001",
        "",
        "正本: `specs/fixture.fsl:2`（FSL）",
        "引いている場所: src/lib.rs:1",
        "",
        "## TR-fix-01 — マスターを 44100 Hz で保つ",
        "",
        "正本: `meta/requirements/core.toml`",
        "引いている場所: docs/guide.md:3, src/lib.rs:1",
        "確信度: Fact",
        "",
        "マスターは 44100 Hz で保存する。",
        "",
        "## TR-fix-02 — 名前を正規化する",
        "",
        "正本: `meta/requirements/core.toml`",
        "引いている場所: meta/requirements/core.toml（削除）, meta/requirements/core.toml（書き換え）",
        "確信度: Assumption",
        "",
        "名前は TR-fix-01 の前に正規化する。",
        "",
        "## TR-fix-03",
        "",
        "**この変更で消えた。** 元の本文は `git show <base>:<path>`。",
        "消えた場所: meta/requirements/extra.toml（削除）",
        "",
        "## TR-fix-99",
        "",
        "**実体が無い。**（`check-references` が落とす）",
        "引いている場所: src/lib.rs:2",
        "",
        "## ID を1つも引いていない変更ファイル",
        "",
        "ここは契約との対応が機械では出ない。読んで決める。",
        "",
        "- `config.yml`",
        "- `notes.txt`",
        "",
        "  変更 7 ファイル、うち引用があったのは 3、触れた ID 8 件",
        "touched: ok",
    ])
    .replace("<base>", &base);
    assert_eq!(run.stdout, expected, "{run:?}");
    assert_eq!(run.stderr, "", "{run:?}");
    assert_eq!(run.code, 0, "{run:?}");

    // base を変えられる。 自分自身との差分は、コミットしていない分だけ。
    fx.run(&["touched", "HEAD"]).expect(
        0,
        &[
            "# HEAD...HEAD が触れた契約",
            "",
            "## DEC-fix-001 — WAV で保存する",
            "",
            "正本: `meta/decisions/DEC-fix-001.toml`",
            "引いている場所: docs/guide.md:4, docs/guide.md:6",
            "状態: accepted ／ 選んだ案: WAV",
            "",
            "覆る条件:",
            "- FLAC が要るようになったとき",
            "- 容量が問題になったとき",
            "",
            "## PROFILE-fix-1 — 最初のリリース",
            "",
            "正本: `meta/profiles/PROFILE-fix-1.toml`",
            "引いている場所: docs/guide.md:4",
            "状態: active",
            "",
            "## Q-fix-001 — FLAC は要るか",
            "",
            "正本: `meta/questions/Q-fix-001.toml`",
            "引いている場所: docs/new.md:1",
            "状態: open",
            "",
            "配布の容量が変わる。",
            "",
            "閉じ方: 利用者に聞く。",
            "",
            "## TR-fix-01 — マスターを 44100 Hz で保つ",
            "",
            "正本: `meta/requirements/core.toml`",
            "引いている場所: docs/guide.md:3",
            "確信度: Fact",
            "",
            "マスターは 44100 Hz で保存する。",
            "",
            "## ID を1つも引いていない変更ファイル",
            "",
            "ここは契約との対応が機械では出ない。読んで決める。",
            "",
            "- `notes.txt`",
            "",
            "  変更 3 ファイル、うち引用があったのは 2、触れた ID 4 件",
            "touched: ok",
        ],
        &[],
    );
}

#[test]
fn touched_は引けない_base_で失敗する() {
    let fx = Fixture::valid("touched-bad-base");
    fx.git_init();
    fx.commit("base");
    let run = fx.run(&["touched", "no-such-ref"]);
    assert_eq!(run.code, 1, "{run:?}");
    assert!(
        run.stdout
            .starts_with("  NG git diff --name-only -z no-such-ref...HEAD が失敗した: "),
        "{run:?}"
    );
    assert!(run.stdout.ends_with("touched: 1 件\n"), "{run:?}");
}

// ## context

#[test]
fn context_は版を開いて現在の_context_と比較元からの変化を出す() {
    let fx = Fixture::valid("context");
    fx.git_init();
    fx.write(".gitignore", "target/\n");
    fx.commit("base");
    fx.write(
        "meta/decisions/DEC-fix-001.toml",
        &DECISION_1.replace("WAV で保存する", "WAV で保存する（改題）"),
    );
    fx.commit("retitle");

    let run = fx.run(&[
        "context",
        "--root",
        "DEC-fix-001",
        "--from",
        "HEAD~1",
        "--at",
        "HEAD",
        "--format",
        "json",
    ]);
    assert_eq!(run.code, 0, "{run:?}");
    assert_eq!(run.stderr, "", "{run:?}");
    let v: serde_json::Value = serde_json::from_str(&run.stdout).expect("JSON");
    assert_eq!(v["command"], "context");
    assert_eq!(v["ok"], true);
    let context = &v["context"];
    assert_eq!(context["at"]["kind"], "revision");
    assert_eq!(context["from"]["rev"], "HEAD~1");
    // 比較しても、current の項目は省かれない。
    let items = context["items"].as_array().expect("配列");
    assert!(items.iter().any(|i| i["id"] == ids("DEC-fix-001")));
    // 内容が変わったことが、変更として出る。
    let changed = context["changes"]["changed"].as_array().expect("配列");
    assert!(
        changed
            .iter()
            .any(|c| c["id"] == ids("DEC-fix-001") && c["how"] == "content"),
        "{run:?}"
    );

    // 既定は Markdown。 作業ツリーを読むと言う。
    let md = fx.run(&["context", "--root", "DEC-fix-001"]);
    assert_eq!(md.code, 0, "{md:?}");
    assert!(md.stdout.starts_with("# Context\n"), "{md:?}");
    assert!(md.stdout.contains("作業ツリー"), "{md:?}");
    assert!(md.stdout.contains("### 1. 今回決めること"), "{md:?}");
}

#[test]
fn context_は解決できない版と無い引数で失敗する() {
    let fx = Fixture::valid("context-bad");
    fx.git_init();
    fx.commit("base");
    let run = fx.run(&["context", "--root", "DEC-fix-001", "--at", "no-such-rev"]);
    assert_eq!(run.code, 1, "{run:?}");
    assert!(run.stdout.starts_with("context: "), "{run:?}");
    let run = fx.run(&[
        "context",
        "--root",
        "DEC-fix-001",
        "--from",
        "no-such-rev",
        "--format",
        "json",
    ]);
    assert_eq!(run.code, 1, "{run:?}");
    let v: serde_json::Value = serde_json::from_str(&run.stdout).expect("JSON");
    assert_eq!(v["ok"], false);
    assert_eq!(v["diagnostics"][0]["code"], "context.revision-unresolved");

    // 比較の起点は `--from`、読む地点は `--at`。 `--base` と `--to` は無い。
    for flag in ["--base", "--to"] {
        let run = fx.run(&["context", "--root", "DEC-fix-001", flag, "HEAD"]);
        assert_eq!(run.code, 1, "{run:?}");
        assert!(run.stderr.contains("--from"), "{run:?}");
    }
    // 存在しない root は不完全で終わる。
    let run = fx.run(&["context", "--root", "DEC-fix-099", "--format", "json"]);
    assert_eq!(run.code, 1, "{run:?}");
    let v: serde_json::Value = serde_json::from_str(&run.stdout).expect("JSON");
    assert_eq!(v["context"]["complete"], false);
}

// ## check-schema

const SCHEMA: &str = r#"schema { query: Query mutation: Mutation subscription: Subscription }

scalar ProjectLease
scalar OperationId
scalar Revision
scalar EventCursor
scalar ThingId

enum FailureClass { REJECTED CONFLICT }

interface Problem { code: String! class: FailureClass! }
type ProjectLeaseExpired implements Problem { code: String! class: FailureClass! }
type OperationIdReused implements Problem { code: String! class: FailureClass! }
type RevisionConflict implements Problem { code: String! class: FailureClass! }
type EventGap { resumeAfter: EventCursor! }
type MutationReceipt { operationId: OperationId! revision: Revision! }

type Thing { id: ThingId! name: String! }
union ThingResult = Thing | ProjectLeaseExpired
type Query { thing(lease: ProjectLease!): ThingResult! }

input RenameThingInput {
  lease: ProjectLease!
  operationId: OperationId!
  baseRevision: Revision!
  thing: ThingId!
  name: String!
}
type RenameThingPayload { receipt: MutationReceipt! outcome: RenameThingOutcome! }
union RenameThingOutcome = ThingRenamed | ProjectLeaseExpired | OperationIdReused | RevisionConflict
type ThingRenamed { thing: Thing! }
type Mutation { renameThing(input: RenameThingInput!): RenameThingPayload! }

union ThingEvent = ThingChanged | EventGap | ProjectLeaseExpired
type ThingChanged { cursor: EventCursor! }
type Subscription { thingEvents(lease: ProjectLease!, after: EventCursor): ThingEvent! }
"#;

const OPERATION: &str = r"query ReadThing($lease: ProjectLease!) {
  thing(lease: $lease) {
    __typename
    ... on Thing { id name }
  }
}
";

const CAPABILITY_MAP: &str = r"schema = 'capability-map'
[vocabulary]
capabilities = ['thing.read', 'thing.modify']
costs = ['cheap-read', 'durable-write']
[fields]
'Query.thing' = { capability = 'thing.read', cost = 'cheap-read' }
'Mutation.renameThing' = { capability = 'thing.modify', cost = 'durable-write' }
'Subscription.thingEvents' = { capability = 'thing.read', cost = 'cheap-read' }
";

#[test]
fn check_schema_は契約と見本と能力の表を検査する() {
    let fx = Fixture::valid("check-schema");
    fx.write("specs/application/schema/shared.graphql", SCHEMA)
        .write("specs/application/operations/read.graphql", OPERATION)
        .write("specs/application/capabilities.toml", CAPABILITY_MAP);
    fx.run(&["check-schema"]).expect(
        0,
        &[
            "  operation 1 件（query 1 / mutation 0 / subscription 0）、fragment 0 件、文書 1 本",
            "  見本の operation が使っていない root の欄 2 個: Mutation.renameThing, Subscription.thingEvents",
            "  型 23 個、root の欄 3 個、SDL 1 本",
            "check-schema: ok",
        ],
        &[],
    );

    // 能力の表が root の欄を覆っていない。
    fx.write(
        "specs/application/capabilities.toml",
        &CAPABILITY_MAP.replace(
            "'Subscription.thingEvents' = { capability = 'thing.read', cost = 'cheap-read' }\n",
            "",
        ),
    );
    fx.run(&["check-schema"]).expect(
        1,
        &[
            "  operation 1 件（query 1 / mutation 0 / subscription 0）、fragment 0 件、文書 1 本",
            "  見本の operation が使っていない root の欄 2 個: Mutation.renameThing, Subscription.thingEvents",
            "  型 23 個、root の欄 3 個、SDL 1 本",
            "  NG specs/application/capabilities.toml: root の欄 `Subscription.thingEvents` に能力が無い",
            "check-schema: 1 件",
        ],
        &[],
    );

    // 見本が1本も無い。
    fx.write("specs/application/capabilities.toml", CAPABILITY_MAP)
        .remove("specs/application/operations/read.graphql");
    fx.run(&["check-schema"]).expect(
        1,
        &[
            "  型 23 個、root の欄 3 個、SDL 1 本",
            "  NG specs/application/operations に operation の文書が1本も無い",
            "check-schema: 1 件",
        ],
        &[],
    );
}

#[test]
fn check_schema_は_sdl_の置き場所が無ければ落とす() {
    let run = Fixture::valid("check-schema-missing").run(&["check-schema"]);
    assert_eq!(run.code, 1, "{run:?}");
    assert!(
        run.stdout
            .starts_with("  NG <root>/specs/application/schema を読めない: "),
        "{run:?}"
    );
    assert!(run.stdout.ends_with("check-schema: 1 件\n"), "{run:?}");
}

// ## 機械が読む出力（`--format json`）と、検査ごとの code
//
// 載せ替えた検査が、壊した fixture で期待する code で落ちること。 文言の固定は上の試験が
// 持つので、ここは code・場所・封筒の形と、人向けの出力を変えていないことだけを見る。

/// `--format json` の出力を読む。 1行の JSON で、stderr は空。
#[track_caller]
fn json(run: &Run) -> serde_json::Value {
    assert!(run.stderr.is_empty(), "{run:?}");
    assert_eq!(run.stdout.matches('\n').count(), 1, "{run:?}");
    serde_json::from_str(&run.stdout).expect("JSON として読める")
}

fn diagnostics_of<'a>(v: &'a serde_json::Value, severity: &str) -> Vec<&'a serde_json::Value> {
    v["diagnostics"]
        .as_array()
        .expect("配列")
        .iter()
        .filter(|d| d["severity"] == severity)
        .collect()
}

/// 失敗の code を、積んだ順に。
fn error_codes(v: &serde_json::Value) -> Vec<String> {
    diagnostics_of(v, "error")
        .iter()
        .map(|d| d["code"].as_str().expect("code は文字列").to_owned())
        .collect()
}

/// check-schema が通る fixture の SDL・見本・能力の表。
fn with_schema_files(fx: &Fixture) -> &Fixture {
    fx.write("specs/application/schema/shared.graphql", SCHEMA)
        .write("specs/application/operations/read.graphql", OPERATION)
        .write("specs/application/capabilities.toml", CAPABILITY_MAP)
}

#[test]
fn json_は通る_fixture_で_ok_を返し失敗を持たない() {
    let fx = Fixture::valid("json-ok");
    with_schema_files(&fx);
    for args in [
        &["--format", "json", "check-meta"][..],
        &["--format", "json", "check-budgets"][..],
        &["--format", "json", "check-coverage"][..],
        &["--format", "json", "check-references"][..],
        &["--format", "json", "check-profile", "PROFILE-fix-1"][..],
        &["check-schema", "--format", "json"][..],
    ] {
        let run = fx.run(args);
        assert_eq!(run.code, 0, "{args:?}: {run:?}");
        let v = json(&run);
        assert_eq!(
            v["command"],
            args.iter()
                .find(|a| a.starts_with("check-"))
                .copied()
                .expect("コマンド")
        );
        assert_eq!(v["ok"], true, "{args:?}");
        assert!(diagnostics_of(&v, "error").is_empty(), "{args:?}");
        // 知らせは落とさず、同じ配列に入る。
        assert!(!diagnostics_of(&v, "note").is_empty(), "{args:?}");
    }
}

/// 失敗する fixture でも、人向けの出力は指定の有無で変わらず、JSON の文言から
/// 同じ出力を組み直せる。 code と場所が文言を変えていないことの確かめ。
#[test]
fn json_を足しても人向けの出力は変わらない() {
    let fx = Fixture::valid("json-human");
    fx.write(
        "meta/decisions/DEC-fix-001.toml",
        &DECISION_1.replace(
            "affects_requirements = ['TR-fix-01']",
            "affects_requirements = ['TR-fix-01', 'TR-fix-55']\naffects_budgets = ['BUDGET-fix-404']",
        ),
    );
    let plain = fx.run(&["check-meta"]);
    assert_eq!(plain.code, 1, "{plain:?}");
    let explicit = fx.run(&["--format", "human", "check-meta"]);
    assert_eq!(explicit.stdout, plain.stdout);
    assert_eq!(explicit.code, plain.code);

    let run = fx.run(&["check-meta", "--format=json"]);
    assert_eq!(run.code, plain.code);
    let v = json(&run);
    assert_eq!(v["ok"], false);
    let line = |d: &serde_json::Value| d["message"].as_str().expect("文言").to_owned();
    let mut rebuilt = String::new();
    for d in diagnostics_of(&v, "note") {
        rebuilt.push_str(&format!("  {}\n", line(d)));
    }
    let errors = diagnostics_of(&v, "error");
    for d in &errors {
        rebuilt.push_str(&format!("  NG {}\n", line(d)));
    }
    rebuilt.push_str(&format!("check-meta: {} 件\n", errors.len()));
    assert_eq!(rebuilt, plain.stdout);
}

#[test]
fn json_は検査ではないコマンドと知らない形式を拒む() {
    let fx = Fixture::valid("json-reject");
    let run = fx.run(&["--format", "json", "next-id", "DEC-fix"]);
    run.expect(
        1,
        &[],
        &["--format json は check-*・check-portfolio・portfolio・design-debt だけで使える"],
    );
    let run = fx.run(&["check-meta", "--format", "xml"]);
    run.expect(1, &[], &["使い方: --format <human|json>"]);
    // 引数が足りないときの使い方は、形式を問わず変わらない。
    let run = fx.run(&["--format", "json", "check-profile"]);
    run.expect(1, &[], &["使い方: cargo xtask check-profile <PROFILE-ID>"]);
    // 値が既定の `human` でも、指定を受けないコマンドに付いていれば断る。
    let run = fx.run(&["--format", "human", "next-id", "DEC-fix"]);
    run.expect(
        1,
        &[],
        &["--format human は check-*・check-portfolio・portfolio・design-debt だけで使える"],
    );
}

/// 読み込みは `Id` の文法より緩い（接頭辞とファイル名が合えば通す）。 そうして読んだ ID も、
/// 載せ替える前と同じく参照先として引ける。
#[test]
fn check_meta_は_id_の文法に合わない_id_への参照も引ける() {
    let fx = Fixture::valid("check-meta-unparsed-id");
    fx.write(
        "meta/decisions/DEC-fixfoo.toml",
        &DECISION_1.replace("DEC-fix-001", "DEC-fixfoo"),
    );
    fx.write(
        "meta/decisions/DEC-fix-001.toml",
        &DECISION_1.replace(
            "affects_requirements = ['TR-fix-01']",
            "affects_requirements = ['TR-fix-01']\naffects_decisions = ['DEC-fixfoo']",
        ),
    );
    let run = fx.run(&["--format", "json", "check-meta"]);
    let v = json(&run);
    assert!(diagnostics_of(&v, "error").is_empty(), "{v}");
    assert_eq!(run.code, 0, "{run:?}");
}

#[test]
fn check_meta_の参照切れは_code_と場所を持つ() {
    let fx = Fixture::valid("json-meta-refs");
    fx.write(
        "meta/decisions/DEC-fix-001.toml",
        &DECISION_1.replace(
            "affects_requirements = ['TR-fix-01']",
            "affects_requirements = ['TR-fix-01', 'TR-fix-55']\naffects_fsl = ['REQ-fix-999']\naffects_budgets = ['BUDGET-fix-404']",
        ),
    );
    let run = fx.run(&["--format", "json", "check-meta"]);
    assert_eq!(run.code, 1, "{run:?}");
    let v = json(&run);
    assert_eq!(
        error_codes(&v),
        [
            "meta.unknown-requirement-reference",
            "meta.unknown-fsl-reference",
            "meta.unknown-reference",
        ]
    );
    let first = diagnostics_of(&v, "error")[0];
    assert_eq!(
        first["location"]["path"],
        ids("meta/decisions/DEC-fix-001.toml")
    );
    // 場所はファイルまで。 行は、ファイル直下の欄には引く手掛かりが無い。
    assert_eq!(first["location"]["line"], serde_json::Value::Null);
}

/// 収集ファイル直下の欄は、`code` と、ファイルを指す場所（行は無い）を持つ。
/// 同じ値が2度出ていることと、meta を指す欄の行き先が無いことも同じ口で落ちる。
#[test]
fn check_meta_の収集ファイル直下の参照切れは_code_と場所を持つ() {
    let fx = Fixture::valid("json-meta-collection-source");
    fx.write(
        "meta/requirements/core.toml",
        &REQUIREMENTS.replace(
            "schema = 'requirement-set'",
            "schema = 'requirement-set'\naffects_requirements = ['TR-fix-404']\ndecisions = ['DEC-fix-001', 'DEC-fix-001', 'DEC-fix-404']",
        ),
    );
    let run = fx.run(&["--format", "json", "check-meta"]);
    assert_eq!(run.code, 1, "{run:?}");
    let v = json(&run);
    assert_eq!(
        error_codes(&v),
        [
            "meta.duplicate-list-entry",
            "meta.unknown-requirement-reference",
            "meta.unknown-reference",
        ]
    );
    for d in diagnostics_of(&v, "error") {
        assert_eq!(d["location"]["path"], "meta/requirements/core.toml");
        assert_eq!(d["location"]["line"], serde_json::Value::Null);
    }
}

/// 欄の行き先は、実在するだけでなく種類が合う。 graph が node の種類を持つので、
/// 別の種類の ID を指していても「存在しない」になる——文字列の集合で引いていたときと同じ。
#[test]
fn check_meta_は行き先の種類が違う参照も落とす() {
    let fx = Fixture::valid("json-meta-kind");
    fx.write(
        "meta/decisions/DEC-fix-001.toml",
        &DECISION_1.replace(
            "affects_requirements = ['TR-fix-01']",
            // 判断記録は技術要件ではなく、FSL の要求は meta ではない。
            "affects_requirements = ['DEC-fix-002']\naffects_decisions = ['REQ-fix-001']\nincludes_fsl = ['TR-fix-01']",
        ),
    );
    let run = fx.run(&["check-meta"]);
    run.expect(
        1,
        &[
            "  FSL の要求 2 件 / 技術要件 2 件 / 部品台帳 2 件 / 性能目標 0 件",
            "  budget 1 / component-ledger 1 / decision 3 / evidence-capability 1 / probe 1 / profile 2 / question 1 / requirement-set 1",
            NO_BASELINE,
            "  NG <root>/meta/decisions/DEC-fix-001.toml: affects_requirements の `DEC-fix-002` は技術要件に存在しない",
            "  NG <root>/meta/decisions/DEC-fix-001.toml: includes_fsl の `TR-fix-01` はFSL の要求に存在しない",
            "  NG <root>/meta/decisions/DEC-fix-001.toml: affects_decisions の `REQ-fix-001` という meta は存在しない",
            "check-meta: 3 件",
        ],
        &[],
    );
}

/// 欄の中の並びは、文言の並びを決める。 graph の edge の並びに任せていない。
/// 起点の ID が後でも、ファイルの順が先なら先に出る。
#[test]
fn check_meta_の参照切れはファイルの順_欄の順_値の順に並ぶ() {
    let fx = Fixture::valid("json-meta-order");
    fx.write(
        "meta/decisions/DEC-fix-001.toml",
        &DECISION_1.replace(
            "affects_requirements = ['TR-fix-01']",
            "affects_requirements = ['TR-fix-90', 'TR-fix-10']\nsupersedes = ['DEC-fix-98', 'DEC-fix-97']\nbudgets = ['BUDGET-fix-99']",
        ),
    )
    .write(
        "meta/budgets/BUDGET-fix-001.toml",
        &BUDGET.replace("scope = '常駐'", "scope = '常駐'\ndecisions = ['DEC-fix-96']"),
    );
    let run = fx.run(&["check-meta"]);
    assert_eq!(run.code, 1, "{run:?}");
    let ng: Vec<&str> = run
        .stdout
        .lines()
        .filter(|l| l.starts_with("  NG "))
        .filter(|l| l.contains("存在しない"))
        .collect();
    // `meta/budgets/` が `meta/decisions/` より先。 欄は宣言の順（要件 → meta の並び）で、
    // 欄の中は書いた順。
    let tail = |l: &&str| l.rsplit_once(": ").expect("区切り").1.to_owned();
    assert_eq!(
        ng.iter().map(tail).collect::<Vec<_>>(),
        lines(&[
            "decisions の `DEC-fix-96` という meta は存在しない",
            "affects_requirements の `TR-fix-90` は技術要件に存在しない",
            "affects_requirements の `TR-fix-10` は技術要件に存在しない",
            "budgets の `BUDGET-fix-99` という meta は存在しない",
            "supersedes の `DEC-fix-98` という meta は存在しない",
            "supersedes の `DEC-fix-97` という meta は存在しない",
        ])
        .lines()
        .collect::<Vec<_>>()
    );
    assert!(
        ng[0].contains(&ids("/meta/budgets/BUDGET-fix-001.toml")),
        "{ng:?}"
    );
}

#[test]
fn check_meta_は重複と置き換えの食い違いを_code_で分ける() {
    let fx = Fixture::valid("json-meta-dup");
    fx.write(
        "meta/requirements/core.toml",
        &format!(
            "{REQUIREMENTS}
[[requirement]]
id = 'TR-fix-01'
title = '重複'
confidence = 'Fact'
statement = '重複した'
"
        ),
    )
    .write(
        "meta/decisions/DEC-fix-003.toml",
        &DECISION_3.replace(
            "supersedes = ['DEC-fix-002']",
            "supersedes = ['DEC-fix-001']",
        ),
    );
    let v = json(&fx.run(&["--format", "json", "check-meta"]));
    let codes = error_codes(&v);
    for want in [
        "meta.duplicate-requirement-id",
        "meta.duplicate-id",
        "meta.supersession-status-mismatch",
        "meta.supersession-back-reference-missing",
        "meta.supersession-not-listed",
    ] {
        assert!(codes.iter().any(|c| c == want), "{want} が無い: {codes:?}");
    }
}

#[test]
fn check_budgets_は上限超過を_code_で返す() {
    let fx = Fixture::valid("json-budgets");
    fx.write(
        "meta/budgets/BUDGET-fix-001.toml",
        &BUDGET.replace("limit = 1000", "limit = 700"),
    );
    let run = fx.run(&["--format", "json", "check-budgets"]);
    assert_eq!(run.code, 1, "{run:?}");
    let v = json(&run);
    assert_eq!(v["ok"], false);
    assert_eq!(error_codes(&v), ["budgets.over-limit"]);
    assert_eq!(
        diagnostics_of(&v, "error")[0]["location"]["path"],
        ids("meta/budgets/BUDGET-fix-001.toml")
    );
    fx.write(
        "meta/budgets/BUDGET-fix-001.toml",
        &BUDGET.replace("limit = 1000", "limit = '千'"),
    );
    let v = json(&fx.run(&["--format", "json", "check-budgets"]));
    assert_eq!(error_codes(&v), ["budgets.limit-not-integer"]);
}

#[test]
fn check_coverage_は支えの無い要件を_code_で返す() {
    let fx = Fixture::valid("json-coverage");
    fx.write(
        "meta/requirements/core.toml",
        &format!(
            "{REQUIREMENTS}
[[requirement]]
id = 'TR-fix-03'
title = '支えが無い'
confidence = 'Unknown'
statement = '誰も支えない。'
"
        ),
    );
    let run = fx.run(&["--format", "json", "check-coverage"]);
    assert_eq!(run.code, 1, "{run:?}");
    assert_eq!(error_codes(&json(&run)), ["coverage.uncovered-requirement"]);
}

#[test]
fn check_references_は場所つきの_code_を返す() {
    let fx = Fixture::valid("json-references");
    fx.write(
        "src/lib.rs",
        "//! `TR-fix-99` を引く。\n//! `TR-fix-01` の「48000 Hz で保存する」\n",
    );
    let run = fx.run(&["--format", "json", "check-references"]);
    assert_eq!(run.code, 1, "{run:?}");
    let v = json(&run);
    assert_eq!(
        error_codes(&v),
        ["references.unknown-id", "references.stale-citation"]
    );
    let errors = diagnostics_of(&v, "error");
    assert_eq!(errors[0]["location"]["path"], "src/lib.rs");
    assert_eq!(errors[0]["location"]["line"], 1);
    assert_eq!(errors[1]["location"]["path"], "src/lib.rs");
    assert_eq!(errors[1]["location"]["line"], 2);
}

#[test]
fn check_profile_は塞ぐ問いと知らないプロファイルを_code_で返す() {
    let fx = Fixture::valid("json-profile");
    let run = fx.run(&["--format", "json", "check-profile", "PROFILE-fix-2"]);
    assert_eq!(run.code, 1, "{run:?}");
    let v = json(&run);
    assert_eq!(error_codes(&v), ["profile.blocked-by-open-question"]);
    assert_eq!(
        diagnostics_of(&v, "error")[0]["location"]["path"],
        ids("meta/questions/Q-fix-001.toml")
    );
    let v = json(&fx.run(&["--format", "json", "check-profile", "PROFILE-fix-9"]));
    assert_eq!(error_codes(&v), ["profile.unknown-profile"]);
}

#[test]
fn check_schema_は規則ごとの_code_を返す() {
    let fx = Fixture::valid("json-schema");
    with_schema_files(&fx).write(
        "specs/application/capabilities.toml",
        &CAPABILITY_MAP.replace(
            "'Subscription.thingEvents' = { capability = 'thing.read', cost = 'cheap-read' }\n",
            "",
        ),
    );
    let run = fx.run(&["--format", "json", "check-schema"]);
    assert_eq!(run.code, 1, "{run:?}");
    assert_eq!(
        error_codes(&json(&run)),
        ["capabilities.root-field-without-capability"]
    );

    // SDL の規則違反は、文言の先頭の場所が構造になる。
    fx.write("specs/application/capabilities.toml", CAPABILITY_MAP)
        .write(
            "specs/application/schema/shared.graphql",
            &SCHEMA.replace("id: ThingId!", "id: String!"),
        );
    let v = json(&fx.run(&["--format", "json", "check-schema"]));
    let codes = error_codes(&v);
    assert!(
        codes.iter().any(|c| c == "schema.plain-scalar-identifier"),
        "{codes:?}"
    );
    let e = diagnostics_of(&v, "error")
        .into_iter()
        .find(|d| d["code"] == "schema.plain-scalar-identifier")
        .expect("ある");
    assert_eq!(
        e["location"]["path"],
        "specs/application/schema/shared.graphql"
    );
    assert!(e["location"]["line"].is_u64(), "{e}");

    // 見本が1本も無い。
    fx.remove("specs/application/operations/read.graphql");
    let v = json(&fx.run(&["--format", "json", "check-schema"]));
    assert!(
        error_codes(&v)
            .iter()
            .any(|c| c == "operations.no-documents")
    );
}

// ## check-portfolio と test-receipt
//
// cargo を本当に走らせる。 fixture は依存の無い crate 1つで、試験 binary は2本
// （lib と `tests/extra.rs`）。 lib は通る試験2件と手動の試験1件を持つ。
//
// crate は package と同じ名前のディレクトリ `fx/` に置く。 `test-receipt` は組み立ての
// JSON の `package_id` から名前を取るが、今の cargo の形（`path+file:///…/fx#0.0.0`）では
// ディレクトリの名前を読んでいる。 名前が違うと、どの試験 binary も「登録されていない」になる。

const FX_WORKSPACE: &str = r#"# 外のワークスペースに入らない。
[workspace]
members = ["fx"]
resolver = "2"
"#;

const FX_MANIFEST: &str = r#"[package]
name = "fx"
version = "0.0.0"
edition = "2021"
publish = false
"#;

const FX_LIB: &str = r#"#[cfg(test)]
mod tests {
    #[test]
    fn one() {}

    #[test]
    fn two() {}

    #[test]
    #[ignore = "手動"]
    fn manual() {}
}
"#;

const FX_EXTRA: &str = "#[test]\nfn extra() {}\n";

fn cargo_fixture(name: &str) -> Fixture {
    let fx = Fixture::empty(name);
    fx.write("Cargo.toml", FX_WORKSPACE)
        .write("fx/Cargo.toml", FX_MANIFEST)
        .write("fx/src/lib.rs", FX_LIB)
        .write("fx/tests/extra.rs", FX_EXTRA)
        .write(".gitignore", "target/\nCargo.lock\n");
    fx
}

const ALL: &str = "['macos', 'linux', 'windows']";

/// 試験の登録（Probe の記録）を1件置く。 `rest` には件数と、何を確かめるかを書く。
fn register(fx: &Fixture, id: &str, target: &str, platforms: &str, rest: &str) {
    fx.write(
        &format!("meta/verification/probes/{id}.toml"),
        &format!(
            "schema = 'probe'\nid = '{id}'\ntitle = 'fixture'\nmethod = 'executed-test'\n\
             runner = 'cargo'\npackage = 'fx'\ntarget = '{target}'\nplatforms = {platforms}\n{rest}\n"
        ),
    );
}

/// この環境（`test-receipt` が見るのと同じ規則で決まる）。
fn platform_and_backend() -> (&'static str, &'static str) {
    let platform = std::env::consts::OS;
    let forced = std::env::var("RUSTFLAGS")
        .unwrap_or_default()
        .contains("koeru_force_unsupported_backend");
    let backend = if platform == "macos" && !forced {
        "native"
    } else {
        "unsupported"
    };
    (platform, backend)
}

/// この環境ではない platform。 対象外の suite を作るのに使う。
fn other_platform() -> &'static str {
    ["macos", "linux", "windows"]
        .into_iter()
        .find(|p| *p != std::env::consts::OS)
        .expect("ほかの platform がある")
}

#[test]
fn check_portfolio_は試験の_target_と登録を突き合わせる() {
    let fx = cargo_fixture("check-portfolio");
    let rest = |counts: &str| format!("{counts}\ntargets = ['HYP-F00002']");
    register(&fx, "PROBE-P00001", "lib", ALL, &rest("min_cases = 2"));
    register(&fx, "PROBE-P00002", "extra", ALL, &rest("min_cases = 1"));
    let untargeted = "  何を確かめるかを空にした登録 0 件（理由は各記録の untargeted_reason）";
    fx.run(&["check-portfolio"]).expect(
        0,
        &[
            "  suite 2 件 / cargo の試験 target 2 個",
            untargeted,
            "check-portfolio: ok",
        ],
        &[],
    );

    register(
        &fx,
        "PROBE-P00002",
        "lib",
        "['plan9']",
        &rest("min_cases = 1"),
    );
    register(&fx, "PROBE-P00003", "ghost", ALL, &rest("min_cases = 1"));
    register(&fx, "PROBE-P00004", "test", ALL, &rest("min_cases = 1"));
    edit(
        &fx,
        "meta/verification/probes/PROBE-P00004.toml",
        "runner = 'cargo'",
        "runner = 'bun'",
    );
    register(&fx, "PROBE-P00005", "lib", "[]", &rest(""));
    // 形の崩れた登録は数えない。 bun の登録は突き合わせの外。
    fx.run(&["check-portfolio"]).expect(
        1,
        &[
            "  suite 4 件 / cargo の試験 target 2 個",
            untargeted,
            "  NG PROBE-P00002: platforms の `plan9` を知らない",
            "  NG <root>/meta/verification/probes/PROBE-P00005.toml: PROBE-P00005: `min_cases` が無い、または負",
            "  NG fx の lib を複数の suite が名乗っている: PROBE-P00001, PROBE-P00002",
            "  NG fx の extra がどの suite にも登録されていない。`meta/verification/probes/` に足す",
            "  NG PROBE-P00003: fx の ghost という target は無い",
            "check-portfolio: 5 件",
        ],
        &[],
    );
}

/// target の突き合わせも、件数と手動の件数の判定もできる。
#[test]
fn probe_の登録で_check_portfolio_と_test_receipt_が通る() {
    let (platform, backend) = platform_and_backend();
    let fx = cargo_fixture("probe-portfolio");
    register(
        &fx,
        "PROBE-P00001",
        "lib",
        ALL,
        "min_cases = 2\nmanual = 1\ntargets = []\nuntargeted_reason = '単体試験をまとめて走らせる'",
    );
    register(
        &fx,
        "PROBE-P00002",
        "extra",
        ALL,
        "min_cases = 1\ntargets = ['HYP-F00002']",
    );
    fx.run(&["check-portfolio"]).expect(
        0,
        &[
            "  suite 2 件 / cargo の試験 target 2 個",
            "  何を確かめるかを空にした登録 1 件（理由は各記録の untargeted_reason）: fx の lib",
            "check-portfolio: ok",
        ],
        &[],
    );
    let run = fx.run(&["test-receipt"]);
    assert_eq!(run.code, 0, "{run:?}");
    assert_has_line(
        &run,
        &format!("{platform} / {backend} / cargo: suite 2 件、実行 3 件、無視 1 件"),
    );
    let receipt = receipt(&fx, "cargo");
    assert_eq!(receipt["suites"][0]["suite"], "PROBE-P00001");
    assert_eq!(receipt["suites"][1]["suite"], "PROBE-P00002");

    // 登録を1件消すと、その target が残る。 無い target の登録も落ちる。
    fx.remove("meta/verification/probes/PROBE-P00002.toml");
    register(
        &fx,
        "PROBE-P00003",
        "ghost",
        ALL,
        "min_cases = 1\ntargets = ['HYP-F00002']",
    );
    let run = fx.run(&["check-portfolio"]);
    assert_eq!(run.code, 1, "{run:?}");
    assert_has_line(
        &run,
        "NG fx の extra がどの suite にも登録されていない。`meta/verification/probes/` に足す",
    );
    assert_has_line(&run, "NG PROBE-P00003: fx の ghost という target は無い");
    assert_has_line(&run, "check-portfolio: 2 件");
}

/// 受領証を読む。 suite の並びは組み立ての順で決まり、実行ごとに変わりうるので揃える。
fn receipt(fx: &Fixture, runner: &str) -> serde_json::Value {
    let (platform, backend) = platform_and_backend();
    let text = fx.read(&format!(
        "target/receipts/{runner}-{platform}-{backend}.json"
    ));
    let mut v: serde_json::Value = serde_json::from_str(&text).expect("受領証は JSON");
    if let Some(suites) = v["suites"].as_array_mut() {
        suites.sort_by_key(|s| s["suite"].as_str().unwrap_or_default().to_owned());
    }
    v
}

/// 報告の部分だけ。 試験 binary の出力（所要時間を含む）はそのまま流れてくるので、
/// 最後の `test result:` の行と、それに続く libtest の空行より後ろを見る。
fn report_part(stdout: &str) -> String {
    let lines: Vec<&str> = stdout.lines().collect();
    let start = lines
        .iter()
        .rposition(|l| l.starts_with("test result:"))
        .map_or(0, |i| i + 1);
    lines[start..]
        .iter()
        .skip_while(|l| l.is_empty())
        .map(|l| format!("{l}\n"))
        .collect()
}

#[test]
fn test_receipt_は実行した件数で通過と失敗と未実行を分ける() {
    let (platform, backend) = platform_and_backend();
    let fx = cargo_fixture("test-receipt");
    let other = format!("['{}']", other_platform());

    // ## 通過。 対象外の suite は件数を求めず、`not-applicable` として残す。
    let counts = |rest: &str| format!("{rest}\ntargets = ['HYP-F00002']");
    register(
        &fx,
        "PROBE-P00001",
        "lib",
        ALL,
        &counts("min_cases = 2\nmanual = 1"),
    );
    register(
        &fx,
        "PROBE-P00002",
        "extra",
        &other,
        &counts("min_cases = 5"),
    );
    fx.git_init();
    fx.commit("base");
    let sha = fx.git(&["rev-parse", "HEAD"]);
    let receipt_line = format!("  受領証: <root>/target/receipts/cargo-{platform}-{backend}.json");
    // suite ごとの環境（D07c で足した欄）。 最上位の4欄と同じ。
    let environment = serde_json::json!({
        "platform": platform, "backend": backend, "git": sha, "dirty": false,
    });
    let run = fx.run(&["test-receipt"]);
    assert_eq!(
        report_part(&run.stdout),
        lines(&[
            &format!("  {platform} / {backend} / cargo: suite 2 件、実行 3 件、無視 1 件"),
            &receipt_line,
            "test-receipt: ok",
        ]),
        "{run:?}"
    );
    assert_eq!(run.code, 0, "{run:?}");
    assert_eq!(
        receipt(&fx, "cargo"),
        serde_json::json!({
            "git": sha,
            "dirty": false,
            "platform": platform,
            "backend": backend,
            "runner": "cargo",
            "suites": [
                {
                    "suite": "PROBE-P00001", "package": "fx", "target": "lib",
                    "applies": true, "discovered": 3, "passed": 2, "failed": 0, "ignored": 1,
                    "result": "passed", "problems": [],
                    "environment": environment, "missing_prerequisites": [],
                },
                {
                    "suite": "PROBE-P00002", "package": "fx", "target": "extra",
                    "applies": false, "discovered": 1, "passed": 1, "failed": 0, "ignored": 0,
                    "result": "not-applicable", "problems": [],
                    "environment": environment, "missing_prerequisites": [],
                },
            ],
        })
    );

    // ## 失敗。 下限に届かない・登録より多い無視・登録の無い試験 binary・
    // 組み立たなかった suite（未実行）。
    fx.remove("meta/verification/probes/PROBE-P00002.toml");
    register(&fx, "PROBE-P00001", "lib", ALL, &counts("min_cases = 5"));
    register(&fx, "PROBE-P00003", "ghost", ALL, &counts("min_cases = 1"));
    let run = fx.run(&["test-receipt"]);
    assert_eq!(
        report_part(&run.stdout),
        lines(&[
            &format!("  {platform} / {backend} / cargo: suite 1 件、実行 2 件、無視 1 件"),
            &receipt_line,
            "  NG fx の extra がどの suite にも登録されていない",
            "  NG PROBE-P00003: fx の ghost の試験 binary が組み立たなかった",
            "  NG PROBE-P00001（fx の lib）: 実行したのが 2 件で、登録の下限 5 件に届かない",
            "  NG PROBE-P00001（fx の lib）: 1 件を無視した。登録は手動 0 件まで",
            "test-receipt: 4 件",
        ]),
        "{run:?}"
    );
    assert_eq!(run.code, 1, "{run:?}");
    assert_eq!(
        receipt(&fx, "cargo"),
        serde_json::json!({
            "git": sha,
            "dirty": true,
            "platform": platform,
            "backend": backend,
            "runner": "cargo",
            "suites": [
                {
                    "suite": "PROBE-P00001", "package": "fx", "target": "lib",
                    "applies": true, "discovered": 3, "passed": 2, "failed": 0, "ignored": 1,
                    "result": "failed",
                    "problems": [
                        "実行したのが 2 件で、登録の下限 5 件に届かない",
                        "1 件を無視した。登録は手動 0 件まで",
                    ],
                    "environment": {
                        "platform": platform, "backend": backend, "git": sha, "dirty": true,
                    },
                    "missing_prerequisites": [],
                },
            ],
        })
    );

    // ## 知らない実行器。 1件も数えず、それでも受領証は書く。
    fx.run(&["test-receipt", "--runner", "nope"]).expect(
        1,
        &[
            &format!("  {platform} / {backend} / nope: suite 0 件、実行 0 件、無視 0 件"),
            &format!("  受領証: <root>/target/receipts/nope-{platform}-{backend}.json"),
            "  NG runner の `nope` を知らない（cargo か bun）",
            "  NG 1件も数えられなかった",
            "test-receipt: 2 件",
        ],
        &[],
    );
    assert_eq!(receipt(&fx, "nope")["suites"], serde_json::json!([]));
}

// ## check-meta: 前の版と比べる（採用済みの判断の上書き、ID の付け直し）

/// main に基準のコミットを置き、`feature` の枝へ移った fixture。 基準は main との merge-base。
fn compared_fixture(name: &str) -> Fixture {
    let fx = Fixture::valid(name);
    fx.git_init();
    fx.write(".gitignore", "target/\n");
    fx.commit("base");
    fx.git(&["checkout", "-q", "-b", "feature"]);
    fx
}

const BASELINE_LINE: &str = "  比較の基準: ";

/// `check-meta` の出力から、基準の行を取り出す。
fn baseline_line(run: &Run) -> &str {
    run.stdout
        .lines()
        .find(|l| l.starts_with(BASELINE_LINE))
        .unwrap_or_else(|| panic!("基準の行が無い: {run:?}"))
}

#[track_caller]
fn assert_has_line(run: &Run, needle: &str) {
    // fixture の ID は小文字の領域で書く（このファイルの冒頭）。 出力は大文字なので直す。
    let needle = ids(needle);
    assert!(
        run.stdout.lines().any(|l| l.contains(&needle)),
        "`{needle}` を含む行が無い: {run:?}"
    );
}

/// 採用済みの判断の `selected` を変えると落ちる。 どの基準と比べたかを1行出す。
#[test]
fn check_meta_は採用済みの判断の_selected_を変えると落ちる() {
    let fx = compared_fixture("check-meta-overwrite");
    let sha = fx.git(&["rev-parse", "main"]);
    fx.write(
        "meta/decisions/DEC-fix-001.toml",
        &DECISION_1.replace("selected = 'WAV'", "selected = 'FLAC'"),
    );
    fx.commit("overwrite");

    let run = fx.run(&["check-meta"]);
    assert_eq!(run.code, 1, "{run:?}");
    assert_has_line(
        &run,
        "  NG <root>/meta/decisions/DEC-fix-001.toml: 採用済みの判断 `DEC-fix-001` の selected が書き換わった。",
    );
    assert_eq!(
        baseline_line(&run),
        format!("{BASELINE_LINE}{}（main との merge-base）", &sha[..12])
    );

    // コミットしていない変更も、作業ツリーとして比べる。
    let fx = compared_fixture("check-meta-overwrite-uncommitted");
    fx.write("docs/note.md", "枝の最初のコミット。\n");
    fx.commit("feature");
    fx.write(
        "meta/decisions/DEC-fix-001.toml",
        &DECISION_1.replace("selected = 'WAV'", "selected = 'FLAC'"),
    );
    let run = fx.run(&["check-meta"]);
    assert_eq!(run.code, 1, "{run:?}");
    assert_has_line(
        &run,
        "採用済みの判断 `DEC-fix-001` の selected が書き換わった",
    );
}

/// 同じ変更で `meaning_preserving_edits` が増えていれば通る。
#[test]
fn check_meta_は意味を変えない修正の記録があれば通す() {
    let fx = compared_fixture("check-meta-edits");
    fx.write(
        "meta/decisions/DEC-fix-001.toml",
        &format!(
            "{}meaning_preserving_edits = ['表記を直した']\n",
            DECISION_1.replace("selected = 'WAV'", "selected = 'wav'")
        ),
    );
    fx.commit("fix typo");
    let run = fx.run(&["check-meta"]);
    assert_eq!(run.code, 0, "{run:?}");
    baseline_line(&run);

    // 記録だけを足して、記録の件数が変わらない次の変更で selected を直すと、また落ちる。
    fx.git(&["checkout", "-q", "-b", "next"]);
    fx.write(
        "meta/decisions/DEC-fix-001.toml",
        &format!(
            "{}meaning_preserving_edits = ['表記を直した']\n",
            DECISION_1.replace("selected = 'WAV'", "selected = 'Wav'")
        ),
    );
    fx.commit("again without a record");
    // 基準は main の merge-base なので、main からの変更として見れば記録は1件増えている。
    // 前の変更の続きとして `--base HEAD~1` で見れば、増えていないので落ちる。
    assert_eq!(fx.run(&["check-meta"]).code, 0);
    let run = fx.run(&["check-meta", "--base", "HEAD~1"]);
    assert_eq!(run.code, 1, "{run:?}");
    assert_has_line(&run, "--base HEAD~1 との merge-base");
}

/// 新しい判断と、採用済みでない判断の変更、`selected` 以外の変更は通る。
#[test]
fn check_meta_は新しい判断と未採用の判断と_selected_以外の変更を通す() {
    let fx = compared_fixture("check-meta-allowed");
    // 新しい判断。
    fx.write(
        "meta/decisions/DEC-fix-004.toml",
        &DECISION_1
            .replace("DEC-fix-001", "DEC-fix-004")
            .replace("affects_requirements = ['TR-fix-01']\n", ""),
    );
    // 置き換えられた（採用済みではない）判断の `selected`。
    fx.write(
        "meta/decisions/DEC-fix-002.toml",
        &DECISION_2.replace("selected = 'NFD'", "selected = 'NFC'"),
    );
    // 採用済みの判断の `selected` 以外（理由・案）。
    fx.write(
        "meta/decisions/DEC-fix-003.toml",
        &DECISION_3
            .replace("配布先が NFC を前提にしている。", "直した理由。")
            .replace(
                "options = ['NFD', 'NFC']",
                "options = ['NFD', 'NFC', 'NFKC']",
            ),
    );
    fx.commit("allowed changes");
    let run = fx.run(&["check-meta"]);
    assert_eq!(run.code, 0, "{run:?}");
    baseline_line(&run);
}

/// 同じ種類のファイルの改名で ID が変わると落ちる。 ID が同じままの内容の変更は通る。
#[test]
fn check_meta_は_id_の付け直しを落とす() {
    let fx = compared_fixture("check-meta-identity");
    fx.remove("meta/questions/Q-fix-001.toml");
    fx.write(
        "meta/questions/Q-fix-009.toml",
        &QUESTION.replace("Q-fix-001", "Q-fix-009"),
    );
    fx.commit("rename");
    let run = fx.run(&["check-meta"]);
    assert_eq!(run.code, 1, "{run:?}");
    assert_has_line(
        &run,
        "  NG <root>/meta/questions/Q-fix-009.toml: `Q-fix-001` のファイルが `Q-fix-009` に改名された。",
    );
    // 消したとは言わない。
    assert!(!run.stdout.contains("基準から消えた ID"), "{run:?}");

    // 内容を直しただけ（ID もファイル名もそのまま）なら通る。
    let fx = compared_fixture("check-meta-identity-edit");
    fx.write(
        "meta/questions/Q-fix-001.toml",
        &QUESTION.replace("利用者に聞く。", "利用者に聞いて決める。"),
    );
    fx.commit("edit");
    assert_eq!(fx.run(&["check-meta"]).code, 0);
}

/// main に直接積んだ変更は、親コミットと比べる（main への push）。
#[test]
fn check_meta_は_main_の先頭では親コミットと比べる() {
    let fx = Fixture::valid("check-meta-main-parent");
    fx.git_init();
    fx.write(".gitignore", "target/\n");
    fx.commit("base");
    let parent = fx.git(&["rev-parse", "HEAD"]);
    fx.write(
        "meta/decisions/DEC-fix-001.toml",
        &DECISION_1.replace("selected = 'WAV'", "selected = 'FLAC'"),
    );
    fx.commit("overwrite on main");
    let run = fx.run(&["check-meta"]);
    assert_eq!(run.code, 1, "{run:?}");
    assert_eq!(
        baseline_line(&run),
        format!(
            "{BASELINE_LINE}{}（main の先頭にいるので親コミット）",
            &parent[..12]
        )
    );

    // 最初のコミットには比べる相手が無い。 そう出して通る。
    let fx = Fixture::valid("check-meta-first-commit");
    fx.git_init();
    fx.write(".gitignore", "target/\n");
    fx.commit("only");
    let run = fx.run(&["check-meta"]);
    assert_eq!(run.code, 0, "{run:?}");
    assert_eq!(
        baseline_line(&run),
        format!("{BASELINE_LINE}なし（最初のコミット）")
    );
}

/// 基準が取れないときは、比べずに通さず落ちる。 浅い clone と、main の無い clone。
#[test]
fn check_meta_は基準が取れなければ落ちる() {
    // 浅い clone（CI の既定の checkout）。 親も分岐点も引けない。
    let fx = Fixture::valid("check-meta-shallow-source");
    fx.git_init();
    fx.write(".gitignore", "target/\n");
    fx.commit("one");
    fx.write("docs/note.md", "二つ目。\n");
    fx.commit("two");
    fx.write("docs/note.md", "三つ目。\n");
    fx.commit("three");

    let clone = fx.root.with_file_name("check-meta-shallow-clone");
    if clone.exists() {
        fs::remove_dir_all(&clone).expect("前の実行の clone を消せる");
    }
    let path = fx.root.display().to_string().replace('\\', "/");
    let url = if path.starts_with('/') {
        format!("file://{path}")
    } else {
        format!("file:///{path}")
    };
    let cloned = Command::new("git")
        .args(["clone", "-q", "--depth", "1", &url])
        .arg(&clone)
        .output()
        .expect("git を起動できる");
    assert!(
        cloned.status.success(),
        "{}",
        String::from_utf8_lossy(&cloned.stderr)
    );
    let run = run_in(&clone, &["check-meta"], &clone);
    assert_eq!(run.code, 1, "{run:?}");
    assert_has_line(
        &run,
        "比較の基準を決められない: 親コミットが無い。 浅い clone",
    );
    assert_has_line(&run, "fetch-depth: 0");
    // 基準の行は出さない（比べていない）。
    assert!(!run.stdout.contains(BASELINE_LINE), "{run:?}");

    // main も origin/main も無い。
    let fx = Fixture::valid("check-meta-no-main");
    fx.git_init();
    fx.write(".gitignore", "target/\n");
    fx.commit("one");
    fx.git(&["checkout", "-q", "-b", "other"]);
    fx.git(&["branch", "-q", "-D", "main"]);
    let run = fx.run(&["check-meta"]);
    assert_eq!(run.code, 1, "{run:?}");
    assert_has_line(
        &run,
        "比較の基準を決められない: 基準にする `origin/main` も `main` も無い。",
    );

    // 渡した版が解決できない。
    let fx = compared_fixture("check-meta-bad-base");
    let run = fx.run(&["check-meta", "--base", "no-such-ref"]);
    assert_eq!(run.code, 1, "{run:?}");
    assert_has_line(&run, "--base `no-such-ref` を版として解決できない");
    let run = fx.run(&["check-meta", "--base"]);
    assert_eq!(run.code, 1, "{run:?}");
    assert_has_line(&run, "使い方: --base <rev>");
}

/// `--base` で基準を変えられる。 `--format json` では、基準の行も診断として出る。
#[test]
fn check_meta_は_base_で基準を変えられる() {
    let fx = compared_fixture("check-meta-explicit-base");
    let first = fx.git(&["rev-parse", "HEAD"]);
    fx.write("docs/note.md", "足した。\n");
    fx.commit("note");
    fx.write(
        "meta/decisions/DEC-fix-001.toml",
        &DECISION_1.replace("selected = 'WAV'", "selected = 'FLAC'"),
    );
    fx.commit("overwrite");
    // 直前のコミットとだけ比べても、main との merge-base と比べても落ちる。
    for base in ["HEAD~1", &first, "main"] {
        let run = fx.run(&["check-meta", "--base", base]);
        assert_eq!(run.code, 1, "{base}: {run:?}");
    }
    // HEAD と比べれば、作業ツリーの未コミット分だけ。 無いので通る。
    let run = fx.run(&["check-meta", &format!("--base={}", "HEAD")]);
    assert_eq!(run.code, 0, "{run:?}");
    assert_has_line(&run, "--base HEAD との merge-base");

    let run = fx.run(&["check-meta", "--format", "json"]);
    assert_eq!(run.code, 1, "{run:?}");
    let v: serde_json::Value = serde_json::from_str(run.stdout.trim()).expect("JSON");
    let codes: Vec<&str> = v["diagnostics"]
        .as_array()
        .expect("配列")
        .iter()
        .filter_map(|d| d["code"].as_str())
        .collect();
    assert!(codes.contains(&"meta.baseline"), "{codes:?}");
    assert!(codes.contains(&"meta.decision-overwritten"), "{codes:?}");
}

/// 試験の登録の契約を弱めると落ちる。
#[test]
fn check_meta_は試験の登録の契約が弱くなると落ちる() {
    const LIB: &str = "meta/verification/probes/PROBE-P00001.toml";
    const DOC: &str = "meta/verification/probes/PROBE-P00002.toml";
    const UI: &str = "meta/verification/probes/PROBE-P00003.toml";
    let probe = |id: &str, runner: &str, package: &str, target: &str| {
        format!(
            "schema = 'probe'\nid = '{id}'\ntitle = 'fixture'\nmethod = 'executed-test'\n\
             targets = ['TR-fix-01']\nrunner = '{runner}'\npackage = '{package}'\n\
             target = '{target}'\nplatforms = {ALL}\nmin_cases = 2\nmanual = 1\n"
        )
    };
    let lib = probe("PROBE-P00001", "cargo", "fx", "lib");
    let fx = Fixture::valid("check-meta-weakened");
    fx.write("Cargo.toml", FX_WORKSPACE)
        .write("fx/Cargo.toml", FX_MANIFEST)
        .write("fx/src/lib.rs", FX_LIB)
        .write(
            "ui/package.json",
            "{ \"scripts\": { \"test\": \"vitest\" } }\n",
        )
        .write(".gitignore", "target/\nCargo.lock\n")
        .write(LIB, &lib)
        .write(DOC, &probe("PROBE-P00002", "cargo", "fx", "doc"))
        .write(UI, &probe("PROBE-P00003", "bun", "ui", "test"));
    fx.git_init();
    fx.commit("base");
    fx.git(&["checkout", "-q", "-b", "feature"]);
    fx.write("docs/note.md", "枝の最初のコミット。\n");
    fx.commit("feature");
    let run = fx.run(&["check-meta"]);
    assert_eq!(run.code, 0, "{run:?}");
    assert_has_line(&run, "  基準にある試験の登録 3 件と比べた");

    for (from, to, field, how) in [
        (
            "min_cases = 2",
            "min_cases = 1",
            "min_cases",
            "が 2 から 1 に減った",
        ),
        ("manual = 1", "manual = 2", "manual", "が 1 から 2 に増えた"),
        (
            ALL,
            "['macos', 'linux']",
            "platforms",
            "から windows が消えた",
        ),
        // 書かない既定は両方。
        (
            "min_cases = 2",
            "min_cases = 2\nbackends = ['native']",
            "backends",
            "から unsupported が消えた",
        ),
    ] {
        let weaker = lib.replace(from, to);
        let what = format!("PROBE-P00001（fx の lib）の {field} {how}");
        fx.write(LIB, &weaker);
        let run = fx.run(&["check-meta"]);
        assert_eq!(run.code, 1, "{run:?}");
        assert_has_line(&run, &format!("  NG {what}"));
        assert_has_line(&run, "check-meta: 1 件");
        fx.write(
            LIB,
            &format!("{weaker}reduction_reasons = ['{field}: 別の crate へ移した']\n"),
        );
        let run = fx.run(&["check-meta"]);
        assert_eq!(run.code, 0, "{run:?}");
        assert_has_line(
            &run,
            &format!("  試験の契約を弱めた: {what}。 理由: 別の crate へ移した"),
        );
    }
    fx.write(LIB, &lib);

    // 登録を消す。 doctest と bun の登録は、`check-portfolio` では消えたことが分からない。
    for (rel, what) in [
        (LIB, "PROBE-P00001（fx の lib）"),
        (DOC, "PROBE-P00002（fx の doc）"),
        (UI, "PROBE-P00003（ui の test）"),
    ] {
        let text = fx.read(rel);
        fx.remove(rel);
        let run = fx.run(&["check-meta"]);
        assert_eq!(run.code, 1, "{run:?}");
        assert_has_line(
            &run,
            &format!(
                "  NG {what}の登録が無い（消えたか、読めない）。 試験の target は残っている。"
            ),
        );
        fx.write(rel, &text);
    }

    // 試験ごと無くしたのなら、登録も消してよい。
    fx.remove(UI).remove("ui/package.json");
    let run = fx.run(&["check-meta"]);
    assert_eq!(run.code, 0, "{run:?}");

    // 比べる版が引けなければ、弱めていなくても通らない。
    let run = fx.run(&["check-meta", "--base", "no-such-ref"]);
    assert_eq!(run.code, 1, "{run:?}");
}

/// もう無い台帳の形。 （置き場所、`schema`、本文）。 前の版には残っている。
const REMOVED_LEDGERS: &[(&str, &str, &str)] = &[(
    "meta/suites/cargo.toml",
    "test-portfolio",
    r"schema = 'test-portfolio'

[[suite]]
id = 'SUITE-fix-001'
title = 'fixture'
runner = 'cargo'
package = 'fx'
target = 'lib'
platforms = ['macos', 'linux', 'windows']
min_cases = 1
contracts = ['TR-fix-01', 'REQ-fix-001', 'DEC-fix-001']
",
)];

/// 消した台帳を置き直しても、読まれないまま緑にはならない。
#[test]
fn 消した台帳の_schema_を名乗るファイルは落ちる() {
    for (rel, schema, text) in REMOVED_LEDGERS {
        let fx = Fixture::valid(&format!("removed-{schema}"));
        fx.write(rel, text);
        for command in ["check-meta", "check-portfolio"] {
            let run = fx.run(&[command]);
            assert_eq!(run.code, 1, "{schema} {command}: {run:?}");
            assert_has_line(
                &run,
                &format!("  NG <root>/{rel}: 知らない schema `{schema}`"),
            );
        }
    }
}

/// 前の版にだけ台帳があっても、残る記録は今までどおりに比べる。
#[test]
fn 基準に消した台帳が残っていても_残る記録は前の版と比べる() {
    let fx = Fixture::valid("removed-in-baseline");
    fx.write("Cargo.toml", FX_WORKSPACE)
        .write("fx/Cargo.toml", FX_MANIFEST)
        .write("fx/src/lib.rs", FX_LIB)
        .write(".gitignore", "target/\nCargo.lock\n");
    for (rel, _, text) in REMOVED_LEDGERS {
        fx.write(rel, text);
    }
    fx.git_init();
    fx.commit("base");
    fx.git(&["checkout", "-q", "-b", "feature"]);
    for (rel, ..) in REMOVED_LEDGERS {
        fx.remove(rel);
    }
    fx.commit("drop the ledgers");
    let run = fx.run(&["check-meta"]);
    assert_eq!(run.code, 0, "{run:?}");
    assert_has_line(&run, "  基準にある試験の登録 1 件と比べた");
    assert!(!run.stdout.contains("読み切れない"), "{run:?}");

    for (rel, old, new, needle) in [
        (
            PROBE_REL,
            "min_cases = 1",
            "min_cases = 0",
            "  NG PROBE-P00001（fx の lib）の min_cases が 1 から 0 に減った",
        ),
        (
            "meta/decisions/DEC-fix-001.toml",
            "selected = 'WAV'",
            "selected = 'FLAC'",
            "採用済みの判断 `DEC-fix-001` の selected が書き換わった",
        ),
    ] {
        let was = fx.read(rel);
        edit(&fx, rel, old, new);
        let run = fx.run(&["check-meta"]);
        assert_eq!(run.code, 1, "{rel}: {run:?}");
        assert_has_line(&run, needle);
        fx.write(rel, &was);
    }
    fx.remove("meta/questions/Q-fix-001.toml");
    let run = fx.run(&["check-meta"]);
    assert_eq!(run.code, 1, "{run:?}");
    assert_has_line(&run, "`Q-fix-001` が消えた");
    assert_has_line(&run, "  基準から消えた ID 1 件: Q-fix-001");
}

// ## portfolio と design-debt（D07c）
//
// 合否ではなく view。 不足があっても終了コードは 0 で、受領証のディレクトリが読めないときだけ落ちる。

/// `PROBE-P00001`（macOS・Linux・Windows、床は 1 件）の受領証。 `git` が `None` なら、環境の欄が
/// 無い古い形。
fn receipt_json(platform: &str, backend: &str, git: Option<&str>, passed: u64) -> String {
    let mut suite = serde_json::json!({
        "suite": "PROBE-P00001",
        "package": "fx",
        "target": "lib",
        "applies": true,
        "discovered": passed,
        "passed": passed,
        "failed": 0,
        "ignored": 0,
        "result": "passed",
        "problems": [],
    });
    let mut doc = serde_json::json!({ "runner": "cargo" });
    if let Some(git) = git {
        suite["environment"] = serde_json::json!({
            "platform": platform, "backend": backend, "git": git, "dirty": false,
        });
        doc["git"] = git.into();
    }
    doc["suites"] = serde_json::json!([suite]);
    doc.to_string()
}

fn portfolio_json(run: &Run) -> serde_json::Value {
    let v: serde_json::Value = serde_json::from_str(run.stdout.trim()).expect("JSON");
    assert_eq!(v["command"], "portfolio", "{run:?}");
    v
}

fn cell_states(v: &serde_json::Value) -> Vec<String> {
    v["portfolio"]["probes"][0]["cells"]
        .as_array()
        .expect("セルの配列")
        .iter()
        .map(|c| {
            format!(
                "{}/{}:{}",
                c["platform"].as_str().unwrap_or_default(),
                c["backend"].as_str().unwrap_or_default(),
                c["state"].as_str().unwrap_or_default()
            )
        })
        .collect()
}

#[test]
fn portfolio_は複数のディレクトリの受領証を重ねて_不足があっても_0_で終わる() {
    let fx = Fixture::valid("portfolio-overlay");
    // macOS の native は通った。 Linux は 0 件を開いて通った。 Windows の artifact は古い形。
    fx.write(
        "artifacts/macos/cargo.json",
        &receipt_json("macos", "native", Some("abc1234"), 3),
    );
    fx.write(
        "artifacts/linux/cargo.json",
        &receipt_json("linux", "unsupported", Some("abc1234"), 0),
    );
    // 環境の欄が無い古い形は、合格に数えない。
    fx.write(
        "artifacts/old/cargo.json",
        &receipt_json("windows", "unsupported", None, 3),
    );
    let run = fx.run(&[
        "portfolio",
        "--receipts",
        "artifacts/macos",
        "--receipts",
        "artifacts/linux",
        "--receipts=artifacts/old",
        "--format",
        "json",
    ]);
    assert_eq!(run.code, 0, "{run:?}");
    let v = portfolio_json(&run);
    assert_eq!(v["ok"], true);
    assert_eq!(
        cell_states(&v),
        [
            "macos/native:executed-and-passed",
            "macos/unsupported:not-applicable",
            "linux/native:not-applicable",
            "linux/unsupported:insufficient",
            "windows/native:not-applicable",
            "windows/unsupported:missing",
        ]
    );
    let s = &v["portfolio"]["summary"];
    assert_eq!(s["executed-and-passed"], 1);
    assert_eq!(s["insufficient"], 1);
    assert_eq!(s["unplaced"], 1);
    assert_eq!(
        v["portfolio"]["unplaced"][0]["reason"],
        "unknown-environment"
    );
    assert_eq!(
        v["portfolio"]["probes"][0]["cells"][3]["insufficiencies"][0]["code"],
        "no-actual-work"
    );

    // 人向けの出力。 要約が出て、最後の行は合否。
    let run = fx.run(&["portfolio", "--receipts", "artifacts/macos"]);
    assert_eq!(run.code, 0, "{run:?}");
    assert!(run.stdout.contains("executed-and-passed 1"), "{run:?}");
    assert!(run.stdout.ends_with("portfolio: ok\n"), "{run:?}");
}

#[test]
fn portfolio_は受領証が無ければ全セルが_missing_か_not_applicable() {
    let fx = Fixture::valid("portfolio-empty");
    fx.write("artifacts/empty/.keep", "");
    let run = fx.run(&[
        "portfolio",
        "--receipts",
        "artifacts/empty",
        "--format",
        "json",
    ]);
    assert_eq!(run.code, 0, "{run:?}");
    assert_eq!(
        cell_states(&portfolio_json(&run)),
        [
            "macos/native:missing",
            "macos/unsupported:not-applicable",
            "linux/native:not-applicable",
            "linux/unsupported:missing",
            "windows/native:not-applicable",
            "windows/unsupported:missing",
        ]
    );
    // 省略した `target/receipts/` がまだ無いのは、何も走らせていないだけ。
    let run = fx.run(&["portfolio", "--format", "json"]);
    assert_eq!(run.code, 0, "{run:?}");
    assert_eq!(portfolio_json(&run)["portfolio"]["summary"]["missing"], 3);
}

#[test]
fn portfolio_は読めない受領証のディレクトリと壊れた受領証で落ちる() {
    let fx = Fixture::valid("portfolio-unreadable");
    let run = fx.run(&["portfolio", "--receipts", "nowhere", "--format", "json"]);
    assert_eq!(run.code, 1, "{run:?}");
    assert_eq!(portfolio_json(&run)["ok"], false);
    assert!(run.stdout.contains("nowhere"), "{run:?}");
    // 壊れた受領証を黙って飛ばすと、そのセルが missing に見える。
    fx.write("artifacts/bad/cargo.json", "{ not json");
    let run = fx.run(&["portfolio", "--receipts", "artifacts/bad"]);
    assert_eq!(run.code, 1, "{run:?}");
    assert!(run.stdout.contains("artifacts/bad/cargo.json"), "{run:?}");
    // 知らない引数は使い方の誤り。
    let run = fx.run(&["portfolio", "--receipt", "x"]);
    run.expect(
        1,
        &[],
        &["使い方: cargo xtask portfolio [--receipts <dir>]... [--format human|json]"],
    );
}

#[test]
fn design_debt_は_human_で人の観察だけに絞り_待ち行列が空でも落ちない() {
    let fx = Fixture::valid("design-debt-human");
    let run = fx.run(&["design-debt", "--human"]);
    assert_eq!(run.code, 0, "{run:?}");
    assert!(run.stdout.contains("人の観察が要る仮説 0 件"), "{run:?}");
    let run = fx.run(&["design-debt", "--human", "--format", "json"]);
    assert_eq!(run.code, 0, "{run:?}");
    let v: serde_json::Value = serde_json::from_str(run.stdout.trim()).expect("JSON");
    assert_eq!(v["command"], "design-debt");
    assert_eq!(v["design_debt"]["count"], 0);
    // `--human` は受領証を読まない。 `--receipts` を付けても黙って無視せず、使い方の誤り。
    let usage =
        "使い方: cargo xtask design-debt [--human | --receipts <dir>...] [--format human|json]";
    fx.run(&["design-debt", "--human", "--receipts", "x"])
        .expect(1, &[], &[usage]);
    fx.run(&["design-debt", "--bogus"]).expect(1, &[], &[usage]);
}

#[test]
fn design_debt_は_human_が無ければ全種類を種類ごとに出す() {
    let fx = Fixture::valid("design-debt-all");
    // macOS の native は通った。 Linux は 0 件を開いて通った。 Windows は渡さない。
    fx.write(
        "artifacts/macos/cargo.json",
        &receipt_json("macos", "native", Some("abc1234"), 3),
    );
    fx.write(
        "artifacts/linux/cargo.json",
        &receipt_json("linux", "unsupported", Some("abc1234"), 0),
    );
    // 環境の欄が無い古い形は、セルに置けない。
    fx.write(
        "artifacts/old/cargo.json",
        &receipt_json("windows", "unsupported", None, 3),
    );
    let run = fx.run(&[
        "design-debt",
        "--receipts=artifacts/macos",
        "--receipts",
        "artifacts/linux",
        "--receipts",
        "artifacts/old",
        "--format",
        "json",
    ]);
    assert_eq!(run.code, 0, "{run:?}");
    let v: serde_json::Value = serde_json::from_str(run.stdout.trim()).expect("JSON");
    assert_eq!(v["command"], "design-debt");
    assert_eq!(v["ok"], true);
    let d = &v["design_debt"];
    let probes = |kind: &str| -> Vec<String> {
        d[kind]
            .as_array()
            .expect("配列")
            .iter()
            .map(|c| {
                format!(
                    "{}/{}",
                    c["platform"].as_str().unwrap_or_default(),
                    c["backend"].as_str().unwrap_or_default()
                )
            })
            .collect()
    };
    // 受領証が無いのは Windows の unsupported。 macOS の unsupported は求めない（`DEC-FBV5BE`）。
    assert_eq!(probes("missing"), ["windows/unsupported"]);
    assert_eq!(probes("false_green"), ["linux/unsupported"]);
    assert_eq!(d["false_green"][0]["insufficiencies"][0], "no-actual-work");
    assert_eq!(d["unplaced"][0]["reason"], "unknown-environment");
    assert_eq!(d["human"], serde_json::json!([]));
    assert_eq!(d["count"], 3);

    // 人向けの出力は種類ごとの節に分かれ、最後の行は合否。 優先度は付けない。
    let run = fx.run(&["design-debt", "--receipts", "artifacts/macos"]);
    assert_eq!(run.code, 0, "{run:?}");
    assert!(run.stdout.contains("[missing]"), "{run:?}");
    assert!(run.stdout.contains("優先度は付けない"), "{run:?}");
    assert!(run.stdout.ends_with("design-debt: ok\n"), "{run:?}");

    // 受領証が読めなければ、`portfolio` と同じく落ちる。 省略時の `target/receipts/` が
    // 無いのは、何も走らせていないだけ。
    assert_eq!(
        fx.run(&["design-debt", "--receipts", "nowhere"]).code,
        1,
        "読めないディレクトリで落ちない"
    );
    let run = fx.run(&["design-debt", "--format", "json"]);
    assert_eq!(run.code, 0, "{run:?}");
    let v: serde_json::Value = serde_json::from_str(run.stdout.trim()).expect("JSON");
    assert_eq!(
        v["design_debt"]["missing"].as_array().map(Vec::len),
        Some(3)
    );
}

// ## 置き場所の移動と ID の付け直しの途中（D08）
//
// `VALID` と同じ中身を、切り替えの段ごとの形にして読ませる。 どの段でも、正しいものは全検査を
// 通り、壊したものは落ちる。

/// 切り替えの段。 後ろの段は、前の段の変化を含む。
#[derive(Clone, Copy, PartialEq, PartialOrd)]
enum Stage {
    /// 置き場所だけが新しい。
    Moved,
    /// ID が opaque になった。 技術要件はまだ収集ファイルの中。
    Renumbered,
    /// 技術要件が1件1ファイルになった。
    Split,
}

/// 付け直しの対応。 FSL の `REQ` を先に置く——技術要件の移り先と同じ接頭辞なので。
const RENUMBERED: &[(&str, &str)] = &[
    ("REQ-fix-001", "OBL-tgt021"),
    ("AC-fix-001", "ACC-tgt031"),
    ("TR-fix-01", "REQ-tgt001"),
    ("TR-fix-02", "REQ-tgt002"),
    ("DEC-fix-001", "DEC-tgt011"),
    ("DEC-fix-002", "DEC-tgt012"),
    ("DEC-fix-003", "DEC-tgt013"),
    ("Q-fix-001", "Q-tgt041"),
];

const SPLIT_1: &str = r"schema = 'requirement'
id = 'REQ-tgt001'
title = 'マスターを 44100 Hz で保つ'
confidence = 'Fact'
statement = 'マスターは 44100 Hz で保存する。'
formalized_as = ['OBL-tgt021']
";

const SPLIT_2: &str = r"schema = 'requirement'
id = 'REQ-tgt002'
title = '名前を正規化する'
confidence = 'Assumption'
statement = '名前は REQ-tgt001 のあとで正規化する。'
depends_on = ['REQ-tgt001']
notes = ['一つ目の注記', '二つ目の注記']
";

/// 要件を引く製品のコード。 `check-coverage` が `implements` に数える。
const CODE: &str = "crates/fx/src/lib.rs";
const UI_CODE: &str = "crates/fx/ui/src/app.tsx";

const EVIDENCE: &str = r"schema = 'evidence'
id = 'EVID-tgt061'
title = '調査'
kind = 'observation'
source = '出典'
provenance = '出どころ'
confidence = 'Fact'
";

const HYPOTHESIS: &str = r"schema = 'design-hypothesis'
id = 'HYP-tgt071'
hypothesis_kind = 'fixture'
statement = '予測'
assessment = 'untested'
";

/// 走査の範囲に製品のコードが無ければ落ちる。 部品の台帳を消しても、コードの引用は残る。
#[test]
fn check_coverage_はコードの引用が1件も無ければ落とす() {
    let fx = Stage::Split.fixture("coverage-code");
    let covered = "REQ-tgt001: 形式 1 / コード 2 / Probe 1 — マスターを 44100 Hz で保つ";
    fx.remove("meta/knowledge/evidence/components.toml");
    let run = fx.run(&["check-coverage"]);
    assert_eq!(run.code, 0, "{run:?}");
    assert_has_line(&run, covered);

    // 引用はあるが、製品のコードの置き場所から外れた。 片方の言語だけでも落ちる。
    for (code, moved) in [
        (CODE, "moved/fx/src/lib.rs"),
        (UI_CODE, "moved/fx/ui/src/app.tsx"),
    ] {
        fx.write(moved, "// `REQ-tgt001` を守る。\n").remove(code);
        let run = fx.run(&["--format", "json", "check-coverage"]);
        assert_eq!(run.code, 1, "{code}: {run:?}");
        assert_eq!(
            error_codes(&json(&run)),
            ["coverage.no-code-citation"],
            "{code}"
        );
        fx.write(code, "// `REQ-tgt001` を守る。\n");
    }
}

#[test]
fn check_coverage_は形式か_probe_の軸が丸ごと無ければ落とす() {
    let fx = Stage::Split.fixture("coverage-empty-axis");
    let codes = || {
        let run = fx.run(&["--format", "json", "check-coverage"]);
        (run.code, error_codes(&json(&run)))
    };
    assert_eq!(codes(), (0, Vec::new()));
    edit(
        &fx,
        "meta/knowledge/requirements/REQ-tgt001.toml",
        "formalized_as = ['OBL-tgt021']\n",
        "",
    );
    assert_eq!(codes(), (1, vec!["coverage.no-formalization".to_owned()]));
    // この fixture の Probe は1件だけ。
    fx.remove(PROBE_REL);
    assert_eq!(
        codes(),
        (
            1,
            vec![
                "coverage.no-formalization".to_owned(),
                "coverage.no-probe".to_owned()
            ]
        )
    );
}

/// 未実装と書いた要件（`DEC-AMNQ23`）は、覆われない数から外れ、理由つきで別に出る。
#[test]
fn check_coverage_は未実装と書いた要件を別に出し_probe_が確かめていれば落とす() {
    let fx = without_ledgers("coverage-unimplemented");
    let summary = |tail: &str| {
        format!(
            "要件 2 件（定量の上限を含む） / 形式にした 1 件 / コードが引く 1 件 / Probe が確かめる 1 件 / {tail}"
        )
    };
    let run = fx.run(&["check-coverage"]);
    assert_has_line(
        &run,
        &summary("どれにも覆われない 1 件 / 未実装と書いた 0 件"),
    );

    let req = "meta/knowledge/requirements/REQ-tgt002.toml";
    fx.write(req, &format!("{SPLIT_2}unimplemented = '入口が無い'\n"));
    let run = fx.run(&["check-coverage"]);
    assert_eq!(run.code, 0, "{run:?}");
    assert_has_line(
        &run,
        &summary("どれにも覆われない 0 件 / 未実装と書いた 1 件"),
    );
    assert_has_line(&run, "未実装 REQ-tgt002: 入口が無い");

    // 未実装だと断るコメントも ID を引くので、引用では落とさない。 実装した数には入れない。
    fx.write("crates/fx/src/a.rs", "// まだ無い（`REQ-tgt002`）。\n");
    let run = fx.run(&["check-coverage"]);
    assert_eq!(run.code, 0, "{run:?}");
    assert_has_line(
        &run,
        &summary("どれにも覆われない 0 件 / 未実装と書いた 1 件"),
    );
    assert_has_line(
        &run,
        "未実装 REQ-tgt002: 入口が無い。 コードの引用: crates/fx/src/a.rs",
    );

    fx.write(
        PROBE_REL,
        &ids(
            "schema = 'probe'\nid = 'PROBE-P00001'\ntitle = 'fixture'\nmethod = 'executed-test'\n\
             targets = ['REQ-tgt002']\n",
        ),
    );
    let run = fx.run(&["check-coverage"]);
    assert_eq!(run.code, 1, "{run:?}");
    assert_has_line(
        &run,
        "NG REQ-tgt002 は未実装と書いてあるのに、PROBE-P00001 が確かめている。 実装したなら unimplemented を消す",
    );
}

#[test]
fn check_meta_は理由の無い未実装を落とす() {
    let fx = Stage::Split.fixture("unimplemented-reason");
    let req = "meta/knowledge/requirements/REQ-tgt002.toml";
    for (value, code) in [("'入口が無い'", 0), ("''", 1), ("' '", 1), ("true", 1)] {
        fx.write(req, &format!("{SPLIT_2}unimplemented = {value}\n"));
        let run = fx.run(&["check-meta"]);
        assert_eq!(run.code, code, "{value}: {run:?}");
        if code == 1 {
            assert_has_line(
                &run,
                "NG REQ-tgt002: unimplemented には、まだ実装していない理由を文字列で書く",
            );
        }
    }
}

/// 読めなかった分だけ数が減っても、ほかの引用が残っていれば一覧は出る。
#[test]
fn check_coverage_は読めないコードを飛ばさずに落とす() {
    let fx = Stage::Split.fixture("coverage-unreadable");
    let failed = |what: &str| {
        let run = fx.run(&["--format", "json", "check-coverage"]);
        assert_eq!(run.code, 1, "{what}: {run:?}");
        assert_eq!(
            error_codes(&json(&run)),
            ["coverage.unreadable-code"],
            "{what}"
        );
    };
    let bad = fx.root.join("crates/fx/src/bad.rs");
    fs::write(&bad, b"// `REQ-tgt002` \xff\n").expect("書ける");
    failed("UTF-8 ではないファイル");
    // 同じ引用を読む `context` は、欠けたと言うだけで落とさない。
    let run = fx.run(&["context", "--root", "REQ-tgt001"]);
    assert_eq!(run.code, 0, "{run:?}");
    assert!(
        run.stdout
            .contains("- 読めないコード: crates/fx/src/bad.rs: "),
        "{run:?}"
    );
    fs::remove_file(&bad).expect("消せる");
    assert_eq!(fx.run(&["check-coverage"]).code, 0);

    // ディレクトリごと読めないと、ファイルの一覧にも出ない。
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        fx.write("crates/fx/src/closed/a.rs", "// `REQ-tgt002`\n");
        let closed = fx.root.join("crates/fx/src/closed");
        let set = |mode| {
            fs::set_permissions(&closed, fs::Permissions::from_mode(mode)).expect("変えられる");
        };
        set(0o000);
        let run = fx.run(&["--format", "json", "check-coverage"]);
        set(0o755);
        assert_eq!(run.code, 1, "{run:?}");
        assert_eq!(error_codes(&json(&run)), ["coverage.unreadable-code"]);
    }
}

/// 一覧を取れないと、その下の記録が 0 件と同じに見える。
#[cfg(unix)]
#[test]
fn meta_の読めないディレクトリを飛ばさずに落とす() {
    use std::os::unix::fs::PermissionsExt as _;
    let fx = Stage::Split.fixture("meta-closed");
    fx.write("meta/knowledge/hypotheses/HYP-tgt071.toml", HYPOTHESIS);
    let closed = fx.root.join("meta/knowledge/hypotheses");
    let set = |mode| {
        fs::set_permissions(&closed, fs::Permissions::from_mode(mode)).expect("変えられる");
    };
    for command in ["check-meta", "check-coverage"] {
        set(0o000);
        let run = fx.run(&["--format", "json", command]);
        set(0o755);
        assert_eq!(run.code, 1, "{command}: {run:?}");
        assert_eq!(error_codes(&json(&run)), ["meta.unreadable"], "{command}");
        assert!(
            run.stdout.contains("meta/knowledge/hypotheses: "),
            "{command}: {run:?}"
        );
    }

    // 移す前の仕様は meta の外にある。
    let fx = Fixture::valid("specs-closed");
    fx.write("specs/closed/a.fsl", "");
    let closed = fx.root.join("specs/closed");
    let set = |mode| {
        fs::set_permissions(&closed, fs::Permissions::from_mode(mode)).expect("変えられる");
    };
    assert_eq!(fx.run(&["check-references"]).code, 0);
    set(0o000);
    let run = fx.run(&["--format", "json", "check-references"]);
    set(0o755);
    assert_eq!(run.code, 1, "{run:?}");
    assert_eq!(error_codes(&json(&run)), ["meta.unreadable"]);
}

/// 読めない仕様を飛ばすと、そこにある要求の分だけ数が減り、ほかが残っていれば緑のまま出る。
#[test]
fn 読めない仕様を飛ばさずに落とす() {
    let fx = Stage::Split.fixture("fsl-unreadable");
    let commands = ["check-meta", "check-coverage", "check-references"];
    for command in commands {
        assert_eq!(fx.run(&[command]).code, 0, "{command}");
    }
    let bad = fx.root.join("meta/specs/bad.fsl");
    fs::write(&bad, b"// \xff\n").expect("書ける");
    for command in commands {
        let run = fx.run(&["--format", "json", command]);
        assert_eq!(run.code, 1, "{command}: {run:?}");
        assert_eq!(error_codes(&json(&run)), ["meta.unreadable"], "{command}");
        assert!(run.stdout.contains("bad.fsl: "), "{command}: {run:?}");
    }
    // 読めた分だけで作り直すと、読めない仕様の ID が規約から消える。
    let policy = fx.root.join("meta/specs/id-policy.toml");
    fs::write(&policy, "# 前の規約\n").expect("書ける");
    assert_eq!(fx.run(&["index-fsl-ids"]).code, 1);
    assert_eq!(fs::read_to_string(&policy).expect("読める"), "# 前の規約\n");
}

/// 付け直しの PR に置く、旧と新の一覧（[`RENUMBERED`] から作る）。
fn rename_list() -> String {
    RENUMBERED
        .iter()
        .fold("schema = 'id-renames'\n".to_owned(), |t, (old, new)| {
            t + &format!("\n[[rename]]\nfrom = '{old}'\nto = '{new}'\n")
        })
}

impl Stage {
    fn text(self, text: &str) -> String {
        if self < Self::Renumbered {
            return text.to_owned();
        }
        RENUMBERED
            .iter()
            .fold(text.to_owned(), |t, (old, new)| t.replace(old, new))
    }

    fn rel(self, rel: &str) -> String {
        let moved = ["requirements", "decisions", "questions", "evidence"]
            .iter()
            .find_map(|dir| {
                rel.strip_prefix(&format!("meta/{dir}/"))
                    .map(|name| format!("meta/knowledge/{dir}/{name}"))
            })
            .or_else(|| {
                rel.strip_prefix("specs/")
                    .map(|name| format!("meta/specs/{name}"))
            });
        self.text(&moved.unwrap_or_else(|| rel.to_owned()))
    }

    /// この段の形の、検査が全部通る fixture。 `specs/` は持たない。
    fn fixture(self, name: &str) -> Fixture {
        let fx = Fixture::empty(name);
        fs::remove_dir(fx.root.join("specs")).expect("空の specs を消せる");
        for (rel, text) in VALID {
            fx.write(&self.rel(rel), &self.text(text));
        }
        for (rel, text) in [
            // `schema` を名乗らない。 `fslc` が読む。
            ("specs/fsl-project.toml", "[project]\nname = 'fixture'\n"),
            ("specs/application/schema/shared.graphql", SCHEMA),
            ("specs/application/operations/read.graphql", OPERATION),
            ("specs/application/capabilities.toml", CAPABILITY_MAP),
        ] {
            fx.write(&self.rel(rel), &self.text(text));
        }
        if self == Self::Split {
            fx.remove("meta/knowledge/requirements/core.toml")
                .write("meta/knowledge/requirements/REQ-tgt001.toml", SPLIT_1)
                .write("meta/knowledge/requirements/REQ-tgt002.toml", SPLIT_2)
                .write(CODE, "// `REQ-tgt001` を守る。\n")
                .write(UI_CODE, "// `REQ-tgt001` を守る。\n");
        }
        let run = fx.run(&["index-decisions"]);
        assert_eq!(run.code, 0, "{run:?}");
        fx
    }
}

#[test]
fn 切り替えのどの段でも正しい_meta_は全検査を通る() {
    for (stage, name) in [
        (Stage::Moved, "stage-moved"),
        (Stage::Renumbered, "stage-renumbered"),
        (Stage::Split, "stage-split"),
    ] {
        let fx = stage.fixture(name);
        for args in [
            &["check-meta"][..],
            &["check-budgets"],
            &["check-coverage"],
            &["check-references"],
            &["check-schema"],
            &["check-profile", "PROFILE-fix-1"],
            &["index-decisions", "--check"],
        ] {
            let run = fx.run(args);
            assert_eq!(run.code, 0, "{name} {args:?}: {run:?}");
        }
        // 通ったのは、読めなかったからではない。
        let run = fx.run(&["check-meta"]);
        assert_has_line(
            &run,
            "FSL の要求 2 件 / 技術要件 2 件 / 部品台帳 2 件 / 性能目標 0 件",
        );
        let run = fx.run(&["check-profile", "PROFILE-fix-1"]);
        assert_has_line(&run, "FSL の要求 1 件 / 決定 1 件 / 予算 1 件");
        let run = fx.run(&["check-references"]);
        assert_has_line(&run, "引用 1 件");
        // 技術要件を読む口は、分けたあとも同じ件数を読む。
        let run = fx.run(&["dump-requirements"]);
        assert_eq!(run.code, 0, "{name}: {run:?}");
        assert_eq!(run.stdout.matches('\u{1e}').count(), 2, "{name}: {run:?}");
        let run = fx.run(&["check-coverage"]);
        if stage == Stage::Split {
            // 収集ファイルが無くなると、合否の無い一覧になる（`DEC-GR0QPN`）。 予算も1件の要件。
            assert_has_line(
                &run,
                "要件 3 件（定量の上限を含む） / 形式にした 1 件 / コードが引く 1 件 / Probe が確かめる 1 件",
            );
            assert_has_line(
                &run,
                "REQ-tgt002: 形式 0 / コード 0 / Probe 0 — 名前を正規化する",
            );
        } else {
            assert!(!run.stdout.contains("定量の上限を含む"), "{name}: {run:?}");
        }
        // 索引は、判断と同じ場所に作る。
        let index = fx.read("meta/knowledge/decisions/README.md");
        assert!(
            index.contains("`meta/knowledge/decisions/*.toml`")
                && index.contains("(../../README.md)"),
            "{index}"
        );
        assert!(!fx.root.join("meta/decisions").exists());
    }
}

/// fixture を `edit` で壊すと、`args` が落ちて、`needle` を言う。
#[track_caller]
fn assert_breaks(
    stage: Stage,
    name: &str,
    args: &[&str],
    needle: &str,
    edit: impl FnOnce(&Fixture),
) {
    let fx = stage.fixture(name);
    edit(&fx);
    let run = fx.run(args);
    assert_eq!(run.code, 1, "{name} が落ちない: {run:?}");
    assert_has_line(&run, needle);
}

#[test]
fn 移したあとの置き場所の誤りは落ちる() {
    let at = Stage::Moved;
    let meta = &["check-meta"][..];
    // 移し残した記録。
    assert_breaks(
        at,
        "moved-left-behind",
        meta,
        "<root>/meta/questions/Q-fix-002.toml: schema `question` は meta/knowledge/questions/ に置く",
        |fx| {
            fx.write(
                "meta/questions/Q-fix-002.toml",
                &QUESTION.replace("Q-fix-001", "Q-fix-002"),
            );
        },
    );
    // 直上のディレクトリ名は合っているが、途中が違う。
    assert_breaks(
        at,
        "moved-nested",
        meta,
        "meta/knowledge/old/questions/Q-fix-002.toml: schema `question` は meta/knowledge/questions/ に置く",
        |fx| {
            fx.write(
                "meta/knowledge/old/questions/Q-fix-002.toml",
                &QUESTION.replace("Q-fix-001", "Q-fix-002"),
            );
        },
    );
    // `schema` を名乗らないファイル。 `meta/specs/` でも、`fslc` の manifest のほかは許さない。
    for (name, rel) in [
        (
            "moved-no-schema",
            "meta/knowledge/decisions/DEC-fix-009.toml",
        ),
        ("moved-no-schema-specs", "meta/specs/notes.toml"),
        (
            "moved-no-schema-verification",
            "meta/verification/probes/PROBE-tgt051.toml",
        ),
    ] {
        assert_breaks(
            at,
            name,
            meta,
            &format!("<root>/{rel}: `schema` が無い"),
            |fx| {
                fx.write(rel, "id = 'DEC-fix-009'\n");
            },
        );
    }
    // 移し残した仕様。 片方しか読まないので、残ったほうの要求が消える。
    assert_breaks(
        at,
        "moved-two-specs",
        meta,
        "specs/ と meta/specs/ の両方に仕様がある",
        |fx| {
            fx.write("specs/old.fsl", "acceptance AC-fix-009 {\n}\n");
        },
    );
    // 判断も FSL も、新しい場所から消えれば参照が切れる。
    assert_breaks(
        at,
        "moved-fsl-gone",
        meta,
        "formalized_as の `REQ-fix-001` は FSL に存在しない",
        |fx| {
            fx.write("meta/specs/fixture.fsl", "// 空\n");
        },
    );
    assert_breaks(
        at,
        "moved-capabilities",
        &["check-schema"],
        "meta/specs/application/capabilities.toml を読めない",
        |fx| {
            fx.remove("meta/specs/application/capabilities.toml");
        },
    );
}

#[test]
fn 付け直したあとの引用の誤りは落ちる() {
    let at = Stage::Renumbered;
    let refs = &["check-references"][..];
    for (name, rel, text, needle) in [
        // 実体の無い ID。
        (
            "renumbered-unknown",
            "docs/extra.md",
            "`REQ-tgt099` に従う。\n",
            "REQ-tgt099 の実体が無い（docs/extra.md:1）",
        ),
        // 接頭辞だけを取り違えた ID。
        (
            "renumbered-wrong-prefix",
            "docs/extra.md",
            "`REQ-tgt021` に従う。\n",
            "REQ-tgt021 の実体が無い",
        ),
        // 字数の違う ID。
        (
            "renumbered-typo",
            "docs/extra.md",
            "`REQ-tgt01` に従う。\n",
            "REQ-tgt01 の実体が無い",
        ),
        // 書き残した今の形。 付け直す前は見ていなかった種類のファイルでも。
        (
            "renumbered-legacy-md",
            "docs/extra.md",
            "`TR-fix-01` に従う。\n",
            "TR-fix-01 の実体が無い（docs/extra.md:1）",
        ),
        (
            "renumbered-legacy-sql",
            "crates/x/migrations/up.sql",
            "-- DEC-fix-001\n",
            "DEC-fix-001 の実体が無い（crates/x/migrations/up.sql:1）",
        ),
        (
            "renumbered-legacy-yml",
            ".github/workflows/ci.yml",
            "# DEC-fix-001\n",
            "DEC-fix-001 の実体が無い（.github/workflows/ci.yml:1）",
        ),
        (
            "renumbered-legacy-fsl",
            "meta/specs/other.fsl",
            "// TR-fix-01\n",
            "TR-fix-01 の実体が無い（meta/specs/other.fsl:1）",
        ),
        // 番号の並びに頼った略記。
        (
            "renumbered-range",
            "docs/extra.md",
            "`REQ-tgt001`〜`02` に従う。\n",
            "docs/extra.md:1: `REQ-tgt001`〜`02` は略記",
        ),
        // 逐語でない引用。
        (
            "renumbered-stale",
            "docs/extra.md",
            "`REQ-tgt001` の「48000 Hz で保存する」。\n",
            "REQ-tgt001 に「48000 Hz で保存する」という文字列が無い",
        ),
    ] {
        assert_breaks(at, name, refs, needle, |fx| {
            fx.write(rel, text);
        });
    }
}

/// 例示は実体が無くてよい。 数だけを出す。
#[test]
fn 付け直したあとも例示の_id_は通る() {
    let fx = Stage::Renumbered.fixture("renumbered-samples");
    fx.write("docs/extra.md", "例: `DEC-A00001` と `HYP-91MTWX`。\n")
        .write(
            "docs/reports/design-system/implementation-plan.md",
            "旧い採番は `TR-fix-01`。\n",
        );
    let run = fx.run(&["check-references"]);
    assert_eq!(run.code, 0, "{run:?}");
    assert_has_line(&run, "例示の ID 3 件");

    // 今の形を例示として許すのは、決めた文書の中だけ。 目標の形の誤りは、そこでも落ちる。
    fx.write(
        "docs/reports/design-system/implementation-plan.md",
        "`DEC-tgt099`\n",
    );
    assert_has_line(&fx.run(&["check-references"]), "DEC-tgt099 の実体が無い");
}

/// 付け直しの途中で残った記録は、互いを今の形で引き合っていても落ちる。
#[test]
fn 付け直されずに残った記録は落ちる() {
    let at = Stage::Renumbered;
    let meta = &["check-meta"][..];
    assert_breaks(
        at,
        "remains-decision",
        meta,
        "meta/knowledge/decisions/DEC-fix-001.toml: `DEC-fix-001` が付け直されずに残っている",
        |fx| {
            // 引用の側も今の形のまま揃っているので、参照は切れない。
            for (rel, text) in VALID {
                let keep = |s: &str| at.text(s).replace("DEC-tgt011", "DEC-fix-001");
                let path = keep(&at.rel(rel));
                fx.write(&path, &keep(text));
            }
            fx.remove("meta/knowledge/decisions/DEC-tgt011.toml");
        },
    );
    assert_breaks(
        at,
        "remains-fsl",
        meta,
        "FSL の要求 `REQ-fix-009` が付け直されずに残っている",
        |fx| {
            fx.write(
                "meta/specs/other.fsl",
                "@requirement(\"REQ-fix-009\")\n@requirement(\"MODEL-fix-001\")\n",
            );
        },
    );
    // 付け直す種類ごとに1件。 種類を1つ見落とすと、その記録だけが今の形のまま残る。
    for (name, rel, text) in [
        (
            "remains-question",
            "meta/knowledge/questions/Q-fix-002.toml",
            QUESTION
                .replace("Q-fix-001", "Q-fix-002")
                .replace("DEC-fix-001", "DEC-tgt011"),
        ),
        (
            "remains-evidence",
            "meta/knowledge/evidence/EVID-fix-001.toml",
            EVIDENCE.replace("EVID-tgt061", "EVID-fix-001"),
        ),
        (
            "remains-hypothesis",
            "meta/knowledge/hypotheses/HYP-fix-001.toml",
            HYPOTHESIS.replace("HYP-tgt071", "HYP-fix-001"),
        ),
        (
            "remains-probe",
            "meta/verification/probes/PROBE-fix-001.toml",
            "schema = 'probe'\nid = 'PROBE-fix-001'\n".to_owned(),
        ),
    ] {
        let id = rel
            .rsplit('/')
            .next()
            .and_then(|f| f.strip_suffix(".toml"))
            .expect("ファイル名が ID");
        assert_breaks(
            at,
            name,
            meta,
            &format!("{rel}: `{id}` が付け直されずに残っている"),
            |fx| {
                fx.write(rel, &text);
            },
        );
    }
    // 仮説は、付け直す前の版でも目標の形しか持たない。
    let fx = Fixture::valid("remains-hypothesis-legacy");
    fx.write(
        "meta/hypotheses/HYP-fix-001.toml",
        &HYPOTHESIS.replace("HYP-tgt071", "HYP-fix-001"),
    );
    let run = fx.run(meta);
    assert_eq!(run.code, 1, "{run:?}");
    assert_has_line(&run, "`HYP-fix-001` が付け直されずに残っている");
    // `MODEL-` の仮定は付け直さない。
    let fx = at.fixture("remains-model");
    fx.write(
        "meta/specs/other.fsl",
        "@requirement(\"MODEL-fix-001\")\nacceptance ACC-tgt032 {\n}\n",
    );
    let run = fx.run(meta);
    assert_eq!(run.code, 0, "{run:?}");
    assert_has_line(&run, "FSL の要求 4 件");
    // FSL の要求が、技術要件の接頭辞を名乗ったまま opaque になった。
    assert_breaks(
        at,
        "remains-fsl-prefix",
        meta,
        "FSL の要求 `REQ-tgt021` が付け直されずに残っている",
        |fx| {
            fx.write("meta/specs/other.fsl", "@requirement(\"REQ-tgt021\")\n");
        },
    );
    // 収集ファイルに残った技術要件。
    assert_breaks(
        at,
        "remains-requirement",
        meta,
        "`TR-fix-02` が付け直されずに残っている",
        |fx| {
            fx.write(
                "meta/knowledge/requirements/core.toml",
                &at.text(REQUIREMENTS).replace("REQ-tgt002", "TR-fix-02"),
            );
        },
    );
    // 本文の中の参照。 欄だけでなく文章も見る。
    assert_breaks(
        at,
        "remains-text",
        meta,
        "REQ-tgt002 が参照する `REQ-tgt099` は登録簿に存在しない",
        |fx| {
            fx.write(
                "meta/knowledge/requirements/core.toml",
                &at.text(REQUIREMENTS)
                    .replace("名前は REQ-tgt001 の", "名前は REQ-tgt099 の"),
            );
        },
    );
}

#[test]
fn 重複した_id_はどの段でも落ちる() {
    let meta = &["check-meta"][..];
    // 1件1ファイルに分けたのに、収集ファイルにも残っている。
    assert_breaks(
        Stage::Split,
        "duplicate-split",
        meta,
        "id `REQ-tgt001` が重複している",
        |fx| {
            fx.write(
                "meta/knowledge/requirements/core.toml",
                &Stage::Renumbered.text(REQUIREMENTS),
            );
        },
    );
    assert_breaks(
        Stage::Renumbered,
        "duplicate-renumbered",
        meta,
        "id `REQ-tgt001` が重複している",
        |fx| {
            fx.write(
                "meta/knowledge/requirements/more.toml",
                &Stage::Renumbered.text(REQUIREMENTS),
            );
        },
    );
}

#[test]
fn 分けた技術要件の誤りは落ちる() {
    let meta = &["check-meta"][..];
    assert_breaks(
        Stage::Split,
        "split-file-name",
        meta,
        "ファイル名が id `REQ-tgt002` と一致しない",
        |fx| {
            fx.remove("meta/knowledge/requirements/REQ-tgt002.toml")
                .write("meta/knowledge/requirements/REQ-tgt003.toml", SPLIT_2);
        },
    );
    assert_breaks(
        Stage::Split,
        "split-empty",
        meta,
        "REQ-tgt002: 本文が空",
        |fx| {
            fx.write(
                "meta/knowledge/requirements/REQ-tgt002.toml",
                "schema = 'requirement'\nid = 'REQ-tgt002'\nstatement = ''\n",
            );
        },
    );
    assert_breaks(
        Stage::Split,
        "split-gone",
        meta,
        "affects_requirements の `REQ-tgt001` は技術要件に存在しない",
        |fx| {
            fx.remove("meta/knowledge/requirements/REQ-tgt001.toml");
        },
    );
}

/// 置き場所の移動は、ID も採用済みの判断も変えない。 移す前の版を基準に比べて通る。
#[test]
fn 置き場所の移動は前の版との比較を通る() {
    let fx = compared_fixture("moved-from-flat");
    let moved = Stage::Moved.fixture("moved-from-flat-new");
    for dir in ["meta", "specs"] {
        fs::remove_dir_all(fx.root.join(dir)).expect("消せる");
    }
    fs::rename(moved.root.join("meta"), fx.root.join("meta")).expect("移せる");
    fx.commit("move");
    let run = fx.run(&["check-meta"]);
    assert_eq!(run.code, 0, "{run:?}");
    assert!(baseline_line(&run).contains("merge-base"), "{run:?}");

    // 移したうえで採用済みの判断を書き換えれば、移動に紛れずに落ちる。
    fx.write(
        "meta/knowledge/decisions/DEC-fix-001.toml",
        &DECISION_1.replace("selected = 'WAV'", "selected = 'FLAC'"),
    );
    let run = fx.run(&["check-meta"]);
    assert_eq!(run.code, 1, "{run:?}");
    assert_has_line(
        &run,
        "`DEC-fix-001` の selected が切り替えの前（`DEC-fix-001`）と違う",
    );

    // 版ごとに置き場所を決めて読む。 移す前の版も空にならない。
    let run = fx.run(&[
        "context",
        "--root",
        "TR-fix-01",
        "--from",
        "main",
        "--format",
        "json",
    ]);
    assert_eq!(run.code, 0, "{run:?}");
    let v: serde_json::Value = serde_json::from_str(&run.stdout).expect("JSON");
    assert_eq!(
        v["context"]["changes"]["added"].as_array().map(Vec::len),
        Some(0),
        "{run:?}"
    );
}

/// `from` の段を基準に置き、作業ツリーを `to` の段にした fixture。 `None` は移す前の形。
///
/// `before` は基準の側だけを直す。 付け直しをまたぐときは、一覧も置く。
fn switched(name: &str, from: Option<Stage>, to: Stage, before: impl FnOnce(&Fixture)) -> Fixture {
    let fx = match from {
        Some(stage) => stage.fixture(name),
        None => Fixture::valid(name),
    };
    before(&fx);
    fx.git_init();
    fx.write(".gitignore", "target/\n");
    fx.commit("base");
    fx.git(&["checkout", "-q", "-b", "feature"]);
    let next = to.fixture(&format!("{name}-next"));
    for dir in ["meta", "specs", "docs"] {
        if fx.root.join(dir).exists() {
            fs::remove_dir_all(fx.root.join(dir)).expect("消せる");
        }
        if next.root.join(dir).exists() {
            fs::rename(next.root.join(dir), fx.root.join(dir)).expect("移せる");
        }
    }
    if from.is_none_or(|s| s < Stage::Renumbered) && to >= Stage::Renumbered {
        fx.write("meta/id-renames.toml", &rename_list());
    }
    fx.commit("switch");
    fx
}

const MOVE: (Option<Stage>, Stage) = (None, Stage::Moved);
const RENUMBER: (Option<Stage>, Stage) = (Some(Stage::Moved), Stage::Renumbered);
const SPLIT: (Option<Stage>, Stage) = (Some(Stage::Renumbered), Stage::Split);

#[test]
fn 切り替えの正しい変更はどれも前の版との比較を通る() {
    for ((from, to), name, renames) in [
        (MOVE, "switch-move", 0),
        (RENUMBER, "switch-renumber", RENUMBERED.len()),
        (SPLIT, "switch-split", 0),
    ] {
        let fx = switched(name, from, to, |_| {});
        for args in [&["check-meta"][..], &["check-references"]] {
            let run = fx.run(args);
            assert_eq!(run.code, 0, "{name} {args:?}: {run:?}");
        }
        // 数が出ていれば、比べないまま通ったのではない。
        let run = fx.run(&["check-meta"]);
        assert_has_line(&run, "切り替えの比較: 記録 12 件、FSL の要求 2 件、引用 ");
        assert_has_line(&run, &format!("改名 {renames} 件を当てて突き合わせた"));
        assert!(!run.stdout.contains("引用 0 件"), "{name}: {run:?}");
    }
}

/// 切り替えの1段を `edit` で壊すと、`check-meta` が落ちて `needle` を言う。
#[track_caller]
fn assert_switch_breaks(
    (from, to): (Option<Stage>, Stage),
    name: &str,
    needle: &str,
    edit: impl FnOnce(&Fixture),
) {
    let fx = switched(name, from, to, |_| {});
    edit(&fx);
    let run = fx.run(&["check-meta"]);
    assert_eq!(run.code, 1, "{name} が落ちない: {run:?}");
    assert_has_line(&run, needle);
}

/// `rel` の中の `old` を `new` にする。 `old` が無ければ、壊したつもりで壊していない。
fn edit(fx: &Fixture, rel: &str, old: &str, new: &str) {
    let text = fx.read(rel);
    assert!(text.contains(&ids(old)), "{rel} に {old} が無い");
    fx.write(rel, &text.replace(&ids(old), new));
}

#[test]
fn 置き場所を移す変更に紛れた消失と書き換えは落ちる() {
    let core = "meta/knowledge/requirements/core.toml";
    assert_switch_breaks(
        MOVE,
        "switch-move-lost",
        "`Q-fix-001` が切り替えで消えた",
        |fx| {
            fx.remove("meta/knowledge/questions/Q-fix-001.toml");
        },
    );
    assert_switch_breaks(
        MOVE,
        "switch-move-item-lost",
        "`CMP-fix-002` が切り替えで消えた",
        |fx| {
            let ledger = fx.read("meta/knowledge/evidence/components.toml");
            let first = ledger
                .split(&ids("[[component]]\nid = 'CMP-fix-002'"))
                .next();
            fx.write(
                "meta/knowledge/evidence/components.toml",
                first.expect("先頭がある"),
            );
        },
    );
    assert_switch_breaks(
        MOVE,
        "switch-move-fsl-lost",
        "`AC-fix-001` が切り替えで消えた",
        |fx| {
            edit(
                fx,
                "meta/specs/fixture.fsl",
                "acceptance AC-fix-001 {\n}\n",
                "",
            )
        },
    );
    assert_switch_breaks(
        MOVE,
        "switch-move-fsl-changed",
        "meta/specs/fixture.fsl:4: 本文が切り替えの前（specs/fixture.fsl）と違う",
        |fx| edit(fx, "meta/specs/fixture.fsl", "{\n}\n", "{\n  x\n}\n"),
    );
    // 収集ファイルの直下の欄は、どの項目にも属さない。
    assert_switch_breaks(
        MOVE,
        "switch-move-own-field",
        "ファイル直下の domain_title が切り替えの前と違う",
        |fx| {
            edit(
                fx,
                core,
                "schema = 'requirement-set'\n",
                "schema = 'requirement-set'\ndomain_title = '別の領域'\n",
            )
        },
    );
    assert_switch_breaks(
        MOVE,
        "switch-move-statement",
        "`TR-fix-01` の statement が切り替えの前（`TR-fix-01`）と違う",
        |fx| edit(fx, core, "44100 Hz で保存する。", "48000 Hz で保存する。"),
    );
    // 実在する別の ID へ化けた引用は、参照の検査を通る。
    assert_switch_breaks(
        MOVE,
        "switch-move-citation",
        "docs/guide.md: `DEC-fix-001` への引用が 1 件あるはずなのに 0 件しか無い",
        |fx| edit(fx, "docs/guide.md", "DEC-fix-001", "DEC-fix-003"),
    );
}

#[test]
fn 付け直しの一覧と合わない変更は落ちる() {
    let list = "meta/id-renames.toml";
    assert_switch_breaks(
        RENUMBER,
        "switch-renumber-no-list",
        "`TR-fix-01` が切り替えで消えた。 付け直したのなら meta/id-renames.toml に載せる",
        |fx| {
            fx.remove(list);
        },
    );
    // 一覧に無い改名。
    assert_switch_breaks(
        RENUMBER,
        "switch-renumber-unlisted",
        "`Q-fix-001` が切り替えで消えた",
        |fx| {
            edit(
                fx,
                list,
                "\n[[rename]]\nfrom = 'Q-fix-001'\nto = 'Q-tgt041'\n",
                "",
            );
        },
    );
    // 記録が1件落ち、一覧にだけ残っている。
    assert_switch_breaks(
        RENUMBER,
        "switch-renumber-lost",
        "meta/id-renames.toml: `Q-tgt041` の実体が無い",
        |fx| {
            fx.remove("meta/knowledge/questions/Q-tgt041.toml");
        },
    );
    assert_switch_breaks(
        RENUMBER,
        "switch-renumber-unknown",
        "`DEC-fix-077` は比較の基準に無い",
        |fx| edit(fx, list, "from = 'DEC-fix-001'", "from = 'DEC-fix-077'"),
    );
    // 2件の移り先を取り違えた一覧。 どちらの ID も実在する。
    assert_switch_breaks(
        RENUMBER,
        "switch-renumber-swapped",
        "`DEC-tgt012` の affects_requirements と constraint_label",
        |fx| {
            edit(fx, list, "to = 'DEC-tgt011'", "to = 'DEC-tgt099'");
            edit(fx, list, "to = 'DEC-tgt012'", "to = 'DEC-tgt011'");
            edit(fx, list, "to = 'DEC-tgt099'", "to = 'DEC-tgt012'");
        },
    );
    assert_switch_breaks(
        RENUMBER,
        "switch-renumber-bad-pair",
        "`Q-fix-001` の移り先は `Q-<opaque>`",
        |fx| edit(fx, list, "to = 'Q-tgt041'", "to = 'DEC-tgt041'"),
    );
    // 付け直しと一緒に中身も変えた。
    assert_switch_breaks(
        RENUMBER,
        "switch-renumber-content",
        "`DEC-tgt013` の rationale が切り替えの前（`DEC-fix-003`）と違う",
        |fx| {
            edit(
                fx,
                "meta/knowledge/decisions/DEC-tgt013.toml",
                "配布先が NFC を前提にしている。",
                "直した理由。",
            );
        },
    );
    assert_switch_breaks(
        RENUMBER,
        "switch-renumber-citation",
        "docs/guide.md: `REQ-tgt001` への引用が 1 件あるはずなのに 0 件しか無い",
        |fx| edit(fx, "docs/guide.md", "REQ-tgt001", "REQ-tgt002"),
    );
}

/// 一覧は付け直しの PR だけのもの。 次の PR に残っていれば、別の付け直しを許してしまう。
#[test]
fn 前の_pr_の付け直しの一覧が残っていれば落ちる() {
    let fx = switched("renames-left", RENUMBER.0, RENUMBER.1, |_| {});
    assert_eq!(fx.run(&["check-meta"]).code, 0);
    fx.git(&["checkout", "-q", "-B", "main"]);
    fx.git(&["checkout", "-q", "-b", "next"]);
    fx.write("docs/note.md", "次の変更。\n");
    fx.commit("next");
    let run = fx.run(&["check-meta"]);
    assert_eq!(run.code, 1, "{run:?}");
    assert_has_line(
        &run,
        "前の PR の付け直しの一覧が残っている。 この PR で消す",
    );
    fx.remove("meta/id-renames.toml");
    fx.commit("drop the list");
    let run = fx.run(&["check-meta"]);
    assert_eq!(run.code, 0, "{run:?}");

    // 比べる版が無いのに一覧だけがある。
    let fx = Stage::Renumbered.fixture("renames-no-baseline");
    fx.write("meta/id-renames.toml", &rename_list());
    let run = fx.run(&["check-meta"]);
    assert_eq!(run.code, 1, "{run:?}");
    assert_has_line(&run, "meta/id-renames.toml があるのに、比べる版が無い");
}

#[test]
fn 技術要件を分ける変更に紛れた消失と書き換えは落ちる() {
    let second = "meta/knowledge/requirements/REQ-tgt002.toml";
    assert_switch_breaks(
        SPLIT,
        "switch-split-lost",
        "`REQ-tgt002` が切り替えで消えた",
        |fx| {
            fx.remove(second);
        },
    );
    assert_switch_breaks(
        SPLIT,
        "switch-split-content",
        "`REQ-tgt002` の confidence が切り替えの前（`REQ-tgt002`）と違う",
        |fx| edit(fx, second, "'Assumption'", "'Fact'"),
    );
    // 注記を写し忘れた。
    assert_switch_breaks(
        SPLIT,
        "switch-split-field-lost",
        "`REQ-tgt002` の notes が切り替えの前",
        |fx| edit(fx, second, "notes = ['一つ目の注記', '二つ目の注記']\n", ""),
    );
    // 落とすはずの欄が残った。
    assert_switch_breaks(
        SPLIT,
        "switch-split-field-left",
        "`REQ-tgt002` の needs_component が切り替えの前",
        |fx| edit(fx, second, "notes =", "needs_component = false\nnotes ="),
    );
    // 分割は ID を変えない。
    assert_switch_breaks(
        SPLIT,
        "switch-split-renamed",
        "`REQ-tgt002` が切り替えで消えた",
        |fx| {
            let text = fx.read(second).replace(&ids("REQ-tgt002"), "REQ-tgt003");
            fx.remove(second)
                .write("meta/knowledge/requirements/REQ-tgt003.toml", &text);
        },
    );
}

/// 収集ファイルの直下にある領域のリスクは、1件1ファイルの技術要件に行き先が無い。
#[test]
fn 分ける変更で領域のリスクが消えれば落ちる() {
    let with_risks = |fx: &Fixture| {
        edit(
            fx,
            "meta/knowledge/requirements/core.toml",
            "schema = 'requirement-set'\n",
            "schema = 'requirement-set'\ndomain_risks = ['容量が足りなくなる。', '形式が古びる。']\n",
        );
    };
    let fx = switched("switch-split-risks", SPLIT.0, SPLIT.1, with_risks);
    let run = fx.run(&["check-meta"]);
    assert_eq!(run.code, 1, "{run:?}");
    assert_has_line(
        &run,
        "meta/knowledge/requirements/core.toml の domain_risks のうち 2 件が、分割でどの記録にも残らない",
    );
    // 記録へ移せば通る。
    fx.write(
        "meta/knowledge/questions/Q-tgt042.toml",
        &Stage::Renumbered.text(&QUESTION.replace("Q-fix-001", "Q-tgt042").replace(
            "配布の容量が変わる。",
            "容量が足りなくなる。 形式が古びる。",
        )),
    );
    let run = fx.run(&["check-meta"]);
    assert_eq!(run.code, 0, "{run:?}");
    assert_has_line(&run, "切り替えと一緒に足された ID 1 件: Q-tgt042");
}

/// 消す記録と、それを引く欄を持つ版。 `main` に置いて、`feature` で消す。
struct Removal {
    stage: Option<Stage>,
    fx: Fixture,
}

impl Removal {
    /// `None` は切り替える前の版、`Some(Stage::Split)` は切り替えを終えた版。
    fn new(stage: Option<Stage>, name: &str) -> Self {
        let name = format!("{name}-{}", stage.map_or("before", |_| "after"));
        let fx = stage.map_or_else(|| Fixture::valid(&name), |s| s.fixture(&name));
        let it = Self { stage, fx };
        it.write(
            "meta/decisions/DEC-fix-004.toml",
            &(DECISION_1.replace("DEC-fix-001", "DEC-fix-004")
                + "evidence = ['EVID-fix-001']\nrelies_on_hypotheses = ['HYP-tgt071']\n"),
        );
        it.write(
            "meta/evidence/EVID-fix-001.toml",
            &EVIDENCE.replace("EVID-tgt061", "EVID-fix-001"),
        );
        it.write(
            "meta/hypotheses/HYP-tgt071.toml",
            &format!("{HYPOTHESIS}question = 'Q-fix-001'\n"),
        );
        it.edit(
            "meta/questions/Q-fix-001.toml",
            "['DEC-fix-001']",
            "['DEC-fix-001', 'DEC-fix-004']",
        );
        it.index();
        it.fx.git_init();
        it.fx.write(".gitignore", "target/\n");
        it.fx.commit("base");
        it.fx.git(&["checkout", "-q", "-b", "feature"]);
        it
    }

    fn text(&self, text: &str) -> String {
        self.stage.map_or_else(
            || text.to_owned(),
            |s| {
                s.text(text)
                    .replace("DEC-fix-004", "DEC-tgt014")
                    .replace("EVID-fix-001", "EVID-tgt061")
            },
        )
    }

    fn rel(&self, rel: &str) -> String {
        let moved = self.stage.map_or_else(
            || rel.to_owned(),
            |s| {
                s.rel(rel)
                    .replace("meta/hypotheses/", "meta/knowledge/hypotheses/")
            },
        );
        self.text(&moved)
    }

    fn write(&self, rel: &str, text: &str) {
        self.fx.write(&self.rel(rel), &self.text(text));
    }

    fn edit(&self, rel: &str, old: &str, new: &str) {
        edit(&self.fx, &self.rel(rel), &self.text(old), &self.text(new));
    }

    fn index(&self) {
        let run = self.fx.run(&["index-decisions"]);
        assert_eq!(run.code, 0, "{run:?}");
    }

    /// 記録だけを消す。 引いている側は触らない。
    fn remove(&self, id: &str) {
        let dir = match id.split_once('-').expect("接頭辞がある").0 {
            "DEC" => "decisions",
            "Q" => "questions",
            "EVID" => "evidence",
            "HYP" => "hypotheses",
            _ if self.stage.is_none() => {
                let item = format!("\n[[requirement]]\nid = '{id}'");
                let first = REQUIREMENTS.split(&item).next();
                self.write("meta/requirements/core.toml", first.expect("先頭がある"));
                return;
            }
            _ => "requirements",
        };
        self.fx.remove(&self.rel(&format!("meta/{dir}/{id}.toml")));
    }

    #[track_caller]
    fn expect(&self, args: &[&str], code: i32, needle: &str) -> Run {
        let run = self.fx.run(args);
        assert_eq!(run.code, code, "{args:?} {needle}: {run:?}");
        assert_has_line(&run, &self.text(needle));
        run
    }
}

#[test]
fn 切り替える前の版で記録を消すと_引用も消しても落ちる() {
    assert_removal(None);
}

#[test]
fn 切り替えたあとの版で記録を消すと_引用が残っていれば落ち_引用も消せば通る() {
    assert_removal(Some(Stage::Split));
}

/// 引用が残っていれば、どちらの版でも落ちる。 引用も消したあとは、付け直した版なら通り、付け直す前の
/// 版なら記録の削除で落ちる。 技術要件だけは `removes_requirements` に書けば通る（`DEC-2Y18YQ`）。
fn assert_removal(stage: Option<Stage>) {
    // 引いている欄の直し方（ファイル、前、後）。
    type Fix = (&'static str, &'static str, &'static str);
    let cases: &[(&str, &[Fix], &str)] = &[
        (
            "DEC-fix-004",
            &[("meta/questions/Q-fix-001.toml", ", 'DEC-fix-004'", "")],
            "affects_decisions の `DEC-fix-004` という meta は存在しない",
        ),
        (
            "Q-fix-001",
            &[(
                "meta/hypotheses/HYP-tgt071.toml",
                "question = 'Q-fix-001'\n",
                "",
            )],
            "HYP-tgt071: question の `Q-fix-001` は存在しない",
        ),
        (
            "EVID-fix-001",
            &[(
                "meta/decisions/DEC-fix-004.toml",
                "evidence = ['EVID-fix-001']\n",
                "",
            )],
            "DEC-fix-004: evidence の `EVID-fix-001` は存在しない",
        ),
        (
            "HYP-tgt071",
            &[(
                "meta/decisions/DEC-fix-004.toml",
                "relies_on_hypotheses = ['HYP-tgt071']\n",
                "",
            )],
            "DEC-fix-004: relies_on_hypotheses の `HYP-tgt071` は存在しない",
        ),
        (
            "TR-fix-02",
            &[
                ("meta/profiles/PROFILE-fix-1.toml", ", 'TR-fix-02'", ""),
                (
                    "meta/evidence/components.toml",
                    "supports_requirements = ['TR-fix-02']\n",
                    "",
                ),
            ],
            "PROFILE-fix-1: includes_requirements の `TR-fix-02` は存在しない",
        ),
    ];
    for (id, fixes, left) in cases {
        let it = Removal::new(stage, &format!("remove-{id}"));
        it.write("docs/extra.md", &format!("`{id}` に従う。\n"));
        it.remove(id);
        it.index();
        it.fx.commit("drop");
        let removed = format!("基準から消えた ID 1 件: {id}");
        // 欄に残っている。 消えたことも、同じ実行で知らせる。
        let run = it.expect(&["check-meta"], 1, left);
        assert_has_line(&run, &it.text(&removed));
        for (rel, old, new) in *fixes {
            it.edit(rel, old, new);
        }
        if stage.is_some() {
            it.expect(&["check-meta"], 0, &removed);
        } else {
            let lost = format!("`{id}` が消えた。 ID を付け直すまでは消さない");
            it.expect(&["check-meta"], 1, &lost);
            if id.starts_with("TR-") {
                it.edit(
                    "meta/decisions/DEC-fix-004.toml",
                    "rationale = '",
                    &format!("removes_requirements = ['{id}']\nrationale = '"),
                );
                it.expect(&["check-meta"], 0, &removed);
            }
        }
        // 文書に残っている。
        it.expect(
            &["check-references"],
            1,
            &format!("{id} の実体が無い（docs/extra.md:1）"),
        );
        it.fx.remove("docs/extra.md");
        it.expect(&["check-references"], 0, "check-references: ok");
    }
}

/// `removes_requirements` に書けば、その判断の中でだけ、取り除いた技術要件を引ける。
#[test]
fn 取り除いた技術要件は_それを書いた判断の中でだけ引ける() {
    for stage in [None, Some(Stage::Split)] {
        let it = Removal::new(stage, "removes-requirement");
        it.remove("TR-fix-02");
        it.edit("meta/profiles/PROFILE-fix-1.toml", ", 'TR-fix-02'", "");
        it.edit(
            "meta/evidence/components.toml",
            "supports_requirements = ['TR-fix-02']\n",
            "",
        );
        it.edit(
            "meta/decisions/DEC-fix-004.toml",
            "rationale = '",
            "removes_requirements = ['TR-fix-02']\nrationale = '`TR-fix-02` は満たせない。 ",
        );
        it.fx.commit("drop");
        it.expect(&["check-meta"], 0, "基準から消えた ID 1 件: TR-fix-02");
        it.expect(&["check-references"], 0, "check-references: ok");
        it.write("docs/extra.md", "`TR-fix-02` に従う。\n");
        it.expect(
            &["check-references"],
            1,
            "TR-fix-02 の実体が無い（docs/extra.md:1）",
        );

        // ほかの種類を書いて、残った引用を通す抜け道にはしない。
        it.remove("Q-fix-001");
        it.edit(
            "meta/hypotheses/HYP-tgt071.toml",
            "question = 'Q-fix-001'\n",
            "",
        );
        it.expect(
            &["check-meta"],
            i32::from(stage.is_none()),
            "基準から消えた ID 2 件: Q-fix-001, TR-fix-02",
        );
        it.edit(
            "meta/decisions/DEC-fix-004.toml",
            "['TR-fix-02']",
            "['TR-fix-02', 'Q-fix-001']",
        );
        let run = it.expect(
            &["check-meta"],
            1,
            "DEC-fix-004: removes_requirements の `Q-fix-001` は存在しない",
        );
        // 付け直す前は、書いても問いの削除は消えたまま。
        if stage.is_none() {
            assert_has_line(&run, "`Q-fix-001` が消えた。 ID を付け直すまでは消さない");
        }
    }
}

/// 付け直す前でも、止めるのは引用が番号で残る記録だけ。 部品と FSL の要求は知らせるだけにする。
#[test]
fn 切り替える前の版でも_部品と_fsl_の要求の削除は知らせるだけにする() {
    let fx = compared_fixture("remove-unnumbered");
    let ledger = fx.read("meta/evidence/components.toml");
    let first = ledger
        .split(&ids("[[component]]\nid = 'CMP-fix-002'"))
        .next();
    fx.write("meta/evidence/components.toml", first.expect("先頭がある"));
    edit(&fx, "specs/fixture.fsl", "acceptance AC-fix-001 {\n}\n", "");
    fx.commit("drop");
    let run = fx.run(&["check-meta"]);
    assert_eq!(run.code, 0, "{run:?}");
    assert_has_line(&run, "基準から消えた ID 2 件: CMP-fix-002, AC-fix-001");
}

/// 出どころには PR やパスも書く。 それを、無い記録の ID とは読まない。
#[test]
fn 出どころに書いた_pr_とパスは_check_meta_を通る() {
    let fx = Fixture::valid("provenance-locators");
    let locators = "['github:pr/123@0123abc', 'crates/x/src/lib.rs']";
    fx.write(
        "meta/decisions/DEC-fix-001.toml",
        &format!("{DECISION_1}provenance = {locators}\n"),
    );
    fx.write(
        "meta/evidence/EVID-fix-001.toml",
        &format!(
            "{}derived_from = {locators}\n",
            EVIDENCE.replace("EVID-tgt061", "EVID-fix-001")
        ),
    );
    let run = fx.run(&["check-meta"]);
    assert_eq!(run.code, 0, "{run:?}");
}

/// 追跡している全ファイルの `from` を `to` にし、名前が `from` のファイルは改名してコミットする。
/// 引用も一緒に書き換わるので、残った引用の検査には当たらない。
fn rename_everywhere(fx: &Fixture, from: &str, to: &str) {
    let (from, to) = (ids(from), ids(to));
    for rel in fx.git(&["ls-files"]).lines() {
        let path = fx.root.join(rel);
        let text = fs::read_to_string(&path).expect("読める");
        fs::write(&path, text.replace(&from, &to)).expect("書ける");
        if rel.contains(&from) {
            fs::rename(&path, fx.root.join(rel.replace(&from, &to))).expect("改名できる");
        }
    }
    fx.commit("rename");
}

#[test]
fn 切り替える前の版で_技術要件の_id_を引用ごと改名すると落ちる() {
    let fx = compared_fixture("rename-requirement-before");
    rename_everywhere(&fx, "TR-fix-01", "TR-fix-09");
    let run = fx.run(&["check-meta"]);
    assert_eq!(run.code, 1, "{run:?}");
    assert_has_line(&run, "`TR-fix-01` が消えた。 ID を付け直すまでは消さない");
}

#[test]
fn 切り替えたあとの版で_技術要件の_id_を引用ごと改名すると落ちる() {
    let fx = Stage::Split.fixture("rename-requirement-after");
    fx.git_init();
    fx.write(".gitignore", "target/\n");
    fx.commit("base");
    fx.git(&["checkout", "-q", "-b", "feature"]);
    rename_everywhere(&fx, "REQ-tgt001", "REQ-tgt009");
    let run = fx.run(&["check-meta"]);
    assert_eq!(run.code, 1, "{run:?}");
    assert_has_line(&run, "`REQ-tgt001` のファイルが `REQ-tgt009` に改名された");
}

#[test]
fn ふだんの変更でも_基準を読めなければ落ち_消えた契約は知らせる() {
    // 消えた記録の本文を基準から取り出せない（blob を持たない clone で、remote に届かない）。
    let fx = compared_fixture("loss-unreadable");
    let blob = fx.git(&["rev-parse", &ids("main:meta/questions/Q-fix-001.toml")]);
    fx.remove("meta/questions/Q-fix-001.toml");
    fx.commit("drop");
    let (dir, name) = blob.split_at(2);
    fs::rename(
        fx.root.join(".git/objects").join(dir).join(name),
        fx.root.join(".git/taken-away"),
    )
    .expect("退けられる");
    let run = fx.run(&["check-meta"]);
    assert_eq!(run.code, 1, "{run:?}");
    assert_has_line(&run, "Q-fix-001.toml: 読めない");

    // 基準の仕様が読めないと、そこから消えた契約を知らせられない。
    let fx = compared_fixture("loss-unreadable-fsl");
    fx.git(&["checkout", "-q", "main"]);
    fs::write(fx.root.join("specs/bad.fsl"), b"// \xff\n").expect("書ける");
    fx.commit("broken");
    fx.git(&["checkout", "-q", "-b", "repair"]);
    fx.remove("specs/bad.fsl");
    fx.commit("drop");
    let run = fx.run(&["check-meta"]);
    assert_eq!(run.code, 1, "{run:?}");
    assert_has_line(&run, "specs/bad.fsl: ");

    let fx = compared_fixture("loss-noted");
    edit(&fx, "specs/fixture.fsl", "acceptance AC-fix-001 {\n}\n", "");
    fx.commit("drop");
    let run = fx.run(&["check-meta"]);
    assert_eq!(run.code, 0, "{run:?}");
    assert_has_line(&run, "基準から消えた ID 1 件: AC-fix-001");
}

/// 読むものが無いまま緑になるコマンドは無い。
#[test]
fn 読むものが無ければどのコマンドも落ちる() {
    let fx = Fixture::empty("nothing");
    // `test-receipt` が、外のワークスペースを組み立てに行かないように。
    fx.write("Cargo.toml", FX_WORKSPACE)
        .write("fx/Cargo.toml", FX_MANIFEST)
        .write("fx/src/lib.rs", FX_LIB);
    for args in [
        &["check-meta"][..],
        &["check-budgets"],
        &["check-coverage"],
        &["check-references"],
        &["check-profile", "PROFILE-fix-1"],
        &["check-schema"],
        &["check-portfolio"],
        &["test-receipt"],
        &["index-decisions"],
        &["index-decisions", "--check"],
        &["dump-requirements"],
        &["next-id", "DEC-fix"],
        &["new-id", "DEC"],
        &["portfolio"],
        &["design-debt"],
        &["design-debt", "--human"],
        &["touched"],
    ] {
        let run = fx.run(args);
        assert_eq!(run.code, 1, "{args:?} が落ちない: {run:?}");
        assert!(
            run.stdout.contains("meta の記録が1件も読めない") || args == ["dump-requirements"],
            "{args:?}: {run:?}"
        );
    }
    assert!(!fx.root.join("meta/decisions").exists());

    // ほかの記録はあり、その検査が見る種類だけが無い。
    for (name, gone, args, needle) in [
        (
            "nothing-requirements",
            "meta/requirements",
            &["check-coverage"][..],
            "技術要件が1件も無い",
        ),
        (
            "nothing-requirements-meta",
            "meta/requirements",
            &["check-meta"],
            "技術要件が1件も無い",
        ),
        (
            "nothing-decisions-meta",
            "meta/decisions",
            &["check-meta"],
            "判断記録が1件も無い",
        ),
        (
            "nothing-fsl",
            "specs",
            &["check-meta"],
            "FSL の要求が1件も無い",
        ),
        (
            "nothing-questions",
            "meta/questions",
            &["check-profile", "PROFILE-fix-1"],
            "問いが1件も無い",
        ),
        (
            "nothing-decisions",
            "meta/decisions",
            &["index-decisions"],
            "判断記録が1件も無い",
        ),
        (
            "nothing-cited",
            "docs",
            &["check-references"],
            "ID の参照が1件も無い",
        ),
    ] {
        let fx = Fixture::valid(name);
        fs::remove_dir_all(fx.root.join(gone)).expect("消せる");
        // 空のディレクトリは残す。 `specs/` が無いと、根を見つけられない。
        fs::create_dir_all(fx.root.join(gone)).expect("作れる");
        let run = fx.run(args);
        assert_eq!(run.code, 1, "{name} が落ちない: {run:?}");
        assert_has_line(&run, needle);
    }

    // 仮説はあるのに、観測の資格の表が無い。
    let fx = Fixture::valid("nothing-capabilities");
    fx.remove(CAPABILITIES_REL)
        .write("meta/hypotheses/HYP-tgt071.toml", HYPOTHESIS);
    let run = fx.run(&["design-debt", "--human"]);
    assert_eq!(run.code, 1, "{run:?}");
    assert_has_line(&run, "仮説があるのに資格の表が無い");
}

/// 旧い台帳（予算、部品）を1つも持たない fixture。 予算は配分を持つ要件が持つ。
fn without_ledgers(name: &str) -> Fixture {
    let fx = Stage::Split.fixture(name);
    fs::remove_dir_all(fx.root.join("meta/budgets")).expect("消せる");
    fx.remove("meta/knowledge/evidence/components.toml");
    edit(
        &fx,
        "meta/profiles/PROFILE-fix-1.toml",
        "budgets = ['BUDGET-fix-001']\n",
        "",
    );
    with_budget_requirement(&fx);
    fx.write(
        "Cargo.toml",
        &FX_WORKSPACE.replace("\"fx\"", "\"crates/fx\""),
    )
    .write("crates/fx/Cargo.toml", FX_MANIFEST)
    // 引用のすぐ下を試験だけの項目にすると、製品のコードの引用に数えない。
    .write(
        CODE,
        &format!("// `REQ-tgt001` を守る。\npub fn kept() {{}}\n\n{FX_LIB}"),
    )
    .write(
        PROBE_REL,
        &format!(
            "schema = 'probe'\nid = 'PROBE-P00001'\ntitle = 'fixture'\n\
                 method = 'executed-test'\ntargets = ['REQ-tgt001']\nrunner = 'cargo'\n\
                 package = 'fx'\ntarget = 'lib'\nplatforms = {ALL}\nmin_cases = 2\nmanual = 1\n"
        ),
    );
    fx
}

#[test]
fn 旧い台帳が無くても_正しい_meta_は全検査を通る() {
    let fx = without_ledgers("no-ledgers");
    for args in [
        &["check-meta"][..],
        &["check-budgets"],
        &["check-coverage"],
        &["check-references"],
        &["check-schema"],
        &["check-profile", "PROFILE-fix-1"],
        &["check-portfolio"],
        &["index-decisions", "--check"],
        &["portfolio"],
        &["design-debt"],
        &["test-receipt"],
    ] {
        let run = fx.run(args);
        assert_eq!(run.code, 0, "{args:?}: {run:?}");
    }
    // 通ったのは、読めなかったからではない。
    let run = fx.run(&["check-budgets"]);
    assert_has_line(&run, "REQ-tgt002: 山 800MB（編集中） / 上限 1000MB（80%）");
    let run = fx.run(&["check-coverage"]);
    assert_has_line(&run, "REQ-tgt001: 形式 1 / コード 2 / Probe 1");
}

/// 試験の登録と予算は、1件も無いまま緑にならない。 登録を持つのは Probe、予算を持つのは
/// 配分を書いた要件だけなので、そのどちらかを空にして見る。
#[test]
fn probe_か配分が1件も無ければ落ちる() {
    let fx = without_ledgers("nothing-probes");
    fx.remove(PROBE_REL);
    for args in [
        &["portfolio"][..],
        &["design-debt"],
        &["check-portfolio"],
        &["test-receipt"],
        &["test-receipt", "--runner", "bun"],
    ] {
        let run = fx.run(args);
        assert_eq!(run.code, 1, "{args:?} が落ちない: {run:?}");
        assert_has_line(&run, "試験の登録が1件も無い");
    }

    let fx = without_ledgers("nothing-allocations");
    fx.write("meta/knowledge/requirements/REQ-tgt002.toml", SPLIT_2);
    let run = fx.run(&["check-budgets"]);
    assert_eq!(run.code, 1, "{run:?}");
    assert_has_line(&run, "予算が1件も無い");
}

/// 両側に書く関係（`DEC-GR0QPN`）は、片側だけでは通らない。
#[test]
fn 両側に書く関係が食い違えば落ちる() {
    let at = Stage::Split;
    let meta = &["check-meta"][..];
    let dec = "meta/knowledge/decisions/DEC-tgt011.toml";
    let q = "meta/knowledge/questions/Q-tgt041.toml";
    let req = "meta/knowledge/requirements/REQ-tgt001.toml";
    let hyp = "meta/knowledge/hypotheses/HYP-tgt071.toml";
    let evid = "meta/knowledge/evidence/EVID-tgt061.toml";
    let add = |fx: &Fixture, rel: &str, line: &str| {
        let text = fx.read(rel) + line + "\n";
        fx.write(rel, &text);
    };

    let fx = at.fixture("mirror-ok");
    add(&fx, dec, "question = 'Q-tgt041'");
    add(&fx, dec, "establishes_requirements = ['REQ-tgt001']");
    add(&fx, q, "resolved_by = ['DEC-tgt011']");
    add(&fx, req, "established_by = ['DEC-tgt011']");
    let run = fx.run(meta);
    assert_eq!(run.code, 0, "{run:?}");

    for (name, rel, line, needle) in [
        (
            "mirror-question",
            dec,
            "question = 'Q-tgt041'",
            "DEC-tgt011 の question に `Q-tgt041` があるのに、Q-tgt041 の resolved_by に `DEC-tgt011` が無い",
        ),
        (
            "mirror-establishes",
            dec,
            "establishes_requirements = ['REQ-tgt001']",
            "DEC-tgt011 の establishes_requirements に `REQ-tgt001` があるのに",
        ),
        (
            "mirror-established-by",
            req,
            "established_by = ['DEC-tgt011']",
            "REQ-tgt001 の established_by に `DEC-tgt011` があるのに",
        ),
        // 行き先と欄。
        (
            "target-unknown",
            dec,
            "revises_requirements = ['REQ-tgt009']",
            "DEC-tgt011: revises_requirements の `REQ-tgt009` は存在しない",
        ),
        (
            "target-kind",
            dec,
            "revises_requirements = ['Q-tgt041']",
            "DEC-tgt011: revises_requirements に `Q-tgt041`",
        ),
        (
            "field-unknown",
            req,
            "establishd_by = ['DEC-tgt011']",
            "REQ-tgt001: schema `requirement` に `establishd_by` という欄は無い",
        ),
    ] {
        assert_breaks(at, name, meta, needle, |fx| add(fx, rel, line));
    }
    // 判断が別の問いを閉じたと言っている。
    assert_breaks(
        at,
        "mirror-resolved-by",
        meta,
        "Q-tgt041 の resolved_by に `DEC-tgt011` があるのに、DEC-tgt011 の question に `Q-tgt041` が無い",
        |fx| {
            fx.write(
                "meta/knowledge/questions/Q-tgt042.toml",
                &(at.text(QUESTION).replace("Q-tgt041", "Q-tgt042")
                    + "resolved_by = ['DEC-tgt011']\n"),
            );
            add(fx, dec, "question = 'Q-tgt042'");
            add(fx, q, "resolved_by = ['DEC-tgt011']");
        },
    );
    assert_breaks(
        at,
        "mirror-evidence",
        meta,
        "HYP-tgt071 の supporting_evidence に `EVID-tgt061` があるのに、EVID-tgt061 の assesses に `HYP-tgt071` が無い",
        |fx| {
            fx.write(evid, EVIDENCE).write(hyp, HYPOTHESIS);
            add(fx, hyp, "supporting_evidence = ['EVID-tgt061']");
        },
    );
    // 判断が `question` を持たないのは、付け直す前からある形。 数だけを出す。
    let fx = at.fixture("mirror-one-sided");
    add(&fx, q, "resolved_by = ['DEC-tgt011']");
    let run = fx.run(meta);
    assert_eq!(run.code, 0, "{run:?}");
    assert_has_line(&run, "閉じた判断の側に question が無い問い 1 件: Q-tgt041");
}

const WORKLOAD_REL: &str = "meta/verification/workloads/fixture-3pitch.toml";

const WORKLOAD: &str = r"schema = 'workload'
id = 'workload:fixture-3pitch'
title = '3音階'
scope = '試験'
derived_from = ['REQ-tgt001']

[[derived]]
name = '総行数'
unit = '行'
op = 'product'
inputs = [
  { name = '1音階の行数', value = 312, unit = '行/音階' },
  { name = '音階の数', value = 3, unit = '音階' },
]
value = 936
measured = false

[[derived]]
name = '収録にかかる時間'
unit = '秒'
op = 'product'
inputs = [{ ref = '総行数' }, { name = '1行の秒数', unit = '秒/行' }]
measured = false
";

/// 旧い [`BUDGET`] と同じ配分を持つ、定量の要件。
const BUDGET_REQUIREMENT: &str = r"
kind = 'quantitative'
metric = 'peak_memory'
operator = '<='
limit = 1000
unit = 'MB'
scope = '常駐'
workloads = ['workload:fixture-3pitch']

[[allocations]]
name = '共通'
value = 300
measured = true

[[allocations]]
name = '収録'
group = '録る'
value = 400
mode = '収録中'

[[allocations]]
name = '編集'
value = 500
mode = '編集中'

[[allocations]]
name = '未定'
mode = '編集中'
";

/// [`BUDGET`] を、配分を持つ要件と規模に置き換えた fixture。
fn with_budget_requirement(fx: &Fixture) {
    fx.write(WORKLOAD_REL, WORKLOAD);
    fx.write(
        "meta/knowledge/requirements/REQ-tgt002.toml",
        &format!("{SPLIT_2}{BUDGET_REQUIREMENT}"),
    );
}

/// 旧い予算と、配分を持つ要件が、同じ数になる。 旧い側だけを消しても検査は続く。
#[test]
fn check_budgets_は配分を持つ要件も同じ数え方で読む() {
    let fx = Stage::Split.fixture("budgets-both");
    with_budget_requirement(&fx);
    let meta = fx.run(&["check-meta"]);
    assert_eq!(meta.code, 0, "{meta:?}");
    let old = [
        "  BUDGET-fix-001: 山 800MB（編集中） / 上限 1000MB（80%）工程 4 件 / 実測済みでない 3 / 数値未設定 1",
        "      収録中: 700MB（共通 300MB を含む）",
        "      編集中: 800MB（共通 300MB を含む）",
    ];
    let new = [
        "  REQ-tgt002: 山 800MB（編集中） / 上限 1000MB（80%）工程 4 件 / 実測済みでない 3 / 数値未設定 1",
        "      収録中: 700MB（共通 300MB を含む）",
        "      編集中: 800MB（共通 300MB を含む）",
        "      録る: 400MB（小計、収録中）",
    ];
    let ok = ["check-budgets: ok"];
    fx.run(&["check-budgets"])
        .expect(0, &[&old[..], &new[..], &ok[..]].concat(), &[]);

    fx.remove("meta/budgets/BUDGET-fix-001.toml");
    fx.run(&["check-budgets"])
        .expect(0, &[&new[..], &ok[..]].concat(), &[]);
}

/// 予算の要件と規模の誤りは落ちる。 旧い予算を消したあとに、配分の無い定量の要件だけが
/// 残っても、0件で通らない。
#[test]
fn 配分を持つ要件と規模の誤りは落ちる() {
    let at = Stage::Split;
    let budgets = &["check-budgets"][..];
    let meta = &["check-meta"][..];
    let req = "meta/knowledge/requirements/REQ-tgt002.toml";
    for (name, args, rel, old, new, needle) in [
        (
            "budget-over",
            budgets,
            req,
            "limit = 1000",
            "limit = 700",
            "REQ-tgt002: 編集中 の合計 800MB が上限 700MB を超えている（100MB 超過）",
        ),
        (
            "budget-operator",
            budgets,
            req,
            "operator = '<='",
            "operator = '>='",
            "REQ-tgt002: 配分を持つ要件の `operator` は `<=` で書く",
        ),
        (
            "budget-value",
            budgets,
            req,
            "value = 400",
            "value = 400.5",
            "REQ-tgt002: 配分「収録」の `value` が整数でない",
        ),
        (
            "budget-row-field",
            meta,
            req,
            "group = '録る'",
            "gruop = '録る'",
            "REQ-tgt002: allocations[1] に `gruop` という欄は無い",
        ),
        (
            "budget-row-name",
            meta,
            req,
            "name = '収録'\n",
            "",
            "REQ-tgt002: allocations[1] に `name` が無い",
        ),
        (
            "budget-workload",
            meta,
            req,
            "workloads = ['workload:fixture-3pitch']",
            "workloads = ['workload:fixture-4pitch']",
            "REQ-tgt002: workloads の `workload:fixture-4pitch` は存在しない",
        ),
        (
            "budget-workload-kind",
            meta,
            req,
            "workloads = ['workload:fixture-3pitch']",
            "workloads = ['Q-tgt041']",
            "REQ-tgt002: workloads に `Q-tgt041`",
        ),
        (
            "workload-ref",
            budgets,
            WORKLOAD_REL,
            "ref = '総行数'",
            "ref = '行の総数'",
            "workload:fixture-3pitch: 導出「収録にかかる時間」: `ref` の「行の総数」という行が、これより上に無い",
        ),
        (
            "workload-value",
            budgets,
            WORKLOAD_REL,
            "value = 936",
            "value = 444",
            "workload:fixture-3pitch: 導出「総行数」: 書いてある値は 444 だが、計算すると 936 になる",
        ),
        (
            "workload-input-field",
            meta,
            WORKLOAD_REL,
            "value = 312",
            "valeu = 312",
            "workload:fixture-3pitch: derived[0].inputs[0] に `valeu` という欄は無い",
        ),
        (
            "workload-id",
            meta,
            WORKLOAD_REL,
            "id = 'workload:fixture-3pitch'",
            "id = 'workload:fixture-4pitch'",
            "ファイル名が id `workload:fixture-4pitch` と一致しない",
        ),
    ] {
        assert_breaks(at, name, args, needle, |fx| {
            with_budget_requirement(fx);
            edit(fx, rel, old, new);
        });
    }

    assert_breaks(
        at,
        "workload-slug",
        meta,
        "id `workload:Three_Pitch` の名前に使えるのは、小文字の英数字とハイフンだけ",
        |fx| {
            fx.write(
                "meta/verification/workloads/Three_Pitch.toml",
                &WORKLOAD.replace("fixture-3pitch", "Three_Pitch"),
            );
        },
    );
    assert_breaks(at, "budget-none", budgets, "予算が1件も無い", |fx| {
        with_budget_requirement(fx);
        let text = fx.read(req);
        let (head, _) = text.split_once("\n[[allocations]]").expect("配分がある");
        fx.write(req, head);
        fx.remove("meta/budgets/BUDGET-fix-001.toml");
    });
    assert_breaks(
        at,
        "budget-empty",
        budgets,
        "`allocations` は、1件以上の表の配列で書く",
        |fx| {
            fx.write(req, &format!("{SPLIT_2}allocations = []\n"));
        },
    );
}

/// 初めから opaque の種類への引用は、付け直す前でも、記録が1件も無くても実体を確かめる。
#[test]
fn 付け直す前でも仮説への引用の誤りは落ちる() {
    let refs = &["check-references"][..];
    let fx = Fixture::valid("hyp-reference");
    fx.write("docs/extra.md", "`HYP-tgt071` に従う。\n");
    let run = fx.run(refs);
    assert_eq!(run.code, 1, "{run:?}");
    assert_has_line(&run, "HYP-tgt071 の実体が無い（docs/extra.md:1）");

    fx.write("meta/hypotheses/HYP-tgt071.toml", HYPOTHESIS);
    let run = fx.run(refs);
    assert_eq!(run.code, 0, "{run:?}");

    // 仮説が1件あっても、付け直しが始まったことにはならない。 見る種類も略記の扱いも変わらない。
    fx.write(".github/workflows/ci.yml", "# DEC-fix-099\n")
        .write("docs/more.md", "`TR-fix-01`〜`02` に従う。\n");
    let run = fx.run(refs);
    assert_eq!(run.code, 0, "{run:?}");

    for prefix in ["HYP", "PROBE"] {
        let run = fx.run(&["next-id", prefix]);
        assert_eq!(run.code, 1, "{run:?}");
        assert_has_line(&run, &format!("`cargo xtask new-id {prefix}` を使う"));
    }
}

#[test]
fn 付け直したあとの_touched_と_context_は_opaque_の引用を引く() {
    let fx = Stage::Renumbered.fixture("renumbered-touched");
    fx.git_init();
    fx.write(".gitignore", "target/\n");
    fx.commit("base");
    fx.write("docs/extra.md", "`REQ-tgt001` と `OBL-tgt021` に従う。\n");
    let run = fx.run(&["touched", "HEAD"]);
    assert_eq!(run.code, 0, "{run:?}");
    assert_has_line(&run, "## REQ-tgt001 — マスターを 44100 Hz で保つ");
    assert_has_line(&run, "正本: `meta/specs/fixture.fsl:2`（FSL）");
    // 索引は人が書いた引用ではない。
    assert!(!run.stdout.contains("decisions/README.md"), "{run:?}");

    let run = fx.run(&["context", "--root", "docs/extra.md", "--format", "json"]);
    assert_eq!(run.code, 0, "{run:?}");
    let v: serde_json::Value = serde_json::from_str(&run.stdout).expect("JSON");
    let items = v["context"]["items"].as_array().expect("配列");
    assert!(
        items.iter().any(|i| i["id"] == ids("REQ-tgt001")),
        "{run:?}"
    );
}

/// 付け直す前は番号を、付け直したあとは opaque を払い出す。
#[test]
fn new_id_は使える接頭辞だけに_opaque_を払い出す() {
    let fx = Stage::Renumbered.fixture("new-id");
    let run = fx.run(&["new-id", "DEC"]);
    assert_eq!(run.code, 0, "{run:?}");
    let id = run.stdout.lines().next().unwrap_or_default();
    let opaque = id.strip_prefix("DEC-").unwrap_or_default();
    assert!(
        opaque.len() == 6
            && opaque
                .chars()
                .all(|c| "0123456789ABCDEFGHJKMNPQRSTVWXYZ".contains(c)),
        "{run:?}"
    );

    let run = fx.run(&["new-id", "TR"]);
    assert_eq!(run.code, 1, "{run:?}");
    assert_has_line(&run, "`TR` は opaque の ID を持たない");
    fx.run(&["new-id"])
        .expect(1, &[], &["使い方: cargo xtask new-id <接頭辞>   例: DEC"]);

    // 番号の払い出しは、付け直した種類では断る。 付け直さない種類では変わらない。
    let run = fx.run(&["next-id", "TR-fix"]);
    assert_eq!(run.code, 1, "{run:?}");
    assert_has_line(&run, "`cargo xtask new-id REQ` を使う");
    let run = fx.run(&["next-id", "CMP-fix"]);
    assert_eq!(run.code, 0, "{run:?}");
    assert_has_line(&run, "CMP-fix-003");

    // 付け直す前の版では、番号を採るよう言う。
    let fx = Fixture::valid("new-id-legacy");
    let run = fx.run(&["new-id", "DEC"]);
    assert_eq!(run.code, 0, "{run:?}");
    assert_has_line(&run, "`DEC` の付け直しはまだ済んでいない");
}

/// 同じファイルの中で引用が入れ替わると、件数は変わらない。
#[test]
fn 切り替えに紛れた引用の入れ替わりと消えたファイルは落ちる() {
    let fx = switched(
        "switch-swapped",
        Some(Stage::Moved),
        Stage::Renumbered,
        |fx| {
            fx.write("src/a.rs", "// DEC-fix-001 に従う\n// DEC-fix-002 は古い\n")
                .write("src/b.rs", "// 引用は無い\n")
                .write("src/c.rs", "// DEC-fix-003 と\n// DEC-fix-003\n");
        },
    );
    let twice = "// DEC-tgt013 と\n// DEC-tgt013\n";
    fx.write("src/a.rs", "// DEC-tgt011 に従う\n// DEC-tgt012 は古い\n")
        .write("src/c.rs", twice);
    let run = fx.run(&["check-meta"]);
    assert_eq!(run.code, 0, "{run:?}");
    assert!(!run.stdout.contains("説明できない差"), "{run:?}");

    // 同じ ID への引用が2件あれば、1件残っていても足りない。
    fx.write("src/c.rs", "// DEC-tgt013 と\n// もう1件\n");
    let run = fx.run(&["check-meta"]);
    assert_eq!(run.code, 1, "{run:?}");
    assert_has_line(
        &run,
        "src/c.rs: `DEC-tgt013` への引用が 2 件あるはずなのに 1 件しか無い",
    );
    fx.write("src/c.rs", twice);

    fx.write("src/a.rs", "// DEC-tgt012 に従う\n// DEC-tgt011 は古い\n");
    let run = fx.run(&["check-meta"]);
    assert_eq!(run.code, 1, "{run:?}");
    assert_has_line(
        &run,
        "src/a.rs: 引用の並びが切り替えの前と違う。 `DEC-tgt012` への引用が、前と同じ順では見つからない（本文が最初に違うのは 1 行目）",
    );

    // 足された引用は許す。 本文が違うことは言う。
    fx.write(
        "src/a.rs",
        "// DEC-tgt011 に従う\n// DEC-tgt013 も見る\n// DEC-tgt012 は古い\n",
    );
    let run = fx.run(&["check-meta"]);
    assert_eq!(run.code, 0, "{run:?}");
    assert_has_line(
        &run,
        "説明できない差があるファイル 1 個（最初に違う行）。 人が読む: src/a.rs:2",
    );

    // 引用を持たないファイルは、消えても引用は減らない。
    fx.remove("src/b.rs");
    assert_eq!(fx.run(&["check-meta"]).code, 0);
    fx.remove("src/a.rs");
    let run = fx.run(&["check-meta"]);
    assert_eq!(run.code, 1, "{run:?}");
    assert_has_line(&run, "引用を持つ src/a.rs が切り替えで消えた");
}

/// `fslc` と `check-schema` が読むファイルは、どの記録の検査も中身を見ていない。
#[test]
fn 切り替えに紛れた仕様のファイルの書き換えは落ちる() {
    for ((from, to), name) in [
        (MOVE, "switch-spec-move"),
        (RENUMBER, "switch-spec-renumber"),
    ] {
        // 移す前の形の fixture は、これらを持たない。
        let sources = [
            ("fsl-project.toml", "[project]\nname = 'fixture'\n"),
            ("application/schema/shared.graphql", SCHEMA),
            ("application/operations/read.graphql", OPERATION),
            ("application/capabilities.toml", CAPABILITY_MAP),
        ];
        let fx = switched(name, from, to, |fx| {
            if from.is_none() {
                for (rel, text) in sources {
                    fx.write(&format!("specs/{rel}"), text);
                }
            }
        });
        let run = fx.run(&["check-meta"]);
        assert_eq!(run.code, 0, "{name}: {run:?}");
        for (rel, old, new) in [
            (sources[0].0, "[project]\n", "[project]\ndepth = 1\n"),
            (sources[1].0, "scalar ThingId\n", ""),
            (sources[3].0, "'capability-map'", "'other'"),
        ] {
            let path = format!("meta/specs/{rel}");
            let was = fx.read(&path);
            edit(&fx, &path, old, new);
            let run = fx.run(&["check-meta"]);
            assert_eq!(run.code, 1, "{name} {rel}: {run:?}");
            assert_has_line(&run, "本文が切り替えの前（");
            fx.write(&path, &was);
        }
    }
}

/// 比べる側が欠けていれば、消えたものを見逃す。 比べたふりをしない。
#[test]
fn 切り替えの基準を読み切れないか空なら落ちる() {
    let broken = "meta/knowledge/decisions/DEC-fix-077.toml";
    for (name, needle, before) in [
        (
            "switch-base-broken",
            "比較の基準を読み切れない: ",
            &(|fx: &Fixture| {
                fx.write(broken, "schema = \n");
            }) as &dyn Fn(&Fixture),
        ),
        (
            "switch-base-empty",
            "比較の基準に、記録か FSL の要求が1件も無い",
            &|fx| {
                fx.remove("meta/specs/fixture.fsl");
            },
        ),
    ] {
        let fx = switched(name, RENUMBER.0, RENUMBER.1, before);
        let run = fx.run(&["check-meta"]);
        assert_eq!(run.code, 1, "{name}: {run:?}");
        assert_has_line(&run, needle);
    }
}

// ## migrate: 切り替えの書き換え（D08）

/// 切り替えが書き換えるものを、ひと通り持つ fixture。 索引も持つ。
fn migrated_fixture(name: &str) -> Fixture {
    let fx = compared_fixture(name);
    fx.write(
        "docs/guide.md",
        &format!(
            "{GUIDE}\n`TR-fix-01`〜`02` は [仕様](../specs/fixture.fsl) と `meta/decisions/` を見る。\n"
        ),
    )
    .write("src/a.rs", "// TR-fix-01 / 02\n// `REQ-fix-001` と DEC-fix-002\n")
    .write("src/a.gen.ts", "// DEC-fix-001\n")
    .write(CODE, "// TR-fix-01\n")
    .write(UI_CODE, "// TR-fix-01\n")
    .write(
        ".github/ci.yml",
        "run: fslc lint specs/ --project specs/fsl-project.toml\n",
    )
    .write("specs/fsl-project.toml", "[project]\nname = 'fixture'\n")
    .write(
        "crates/koeru-conformance/generate.sh",
        "generate specs/fixture.fsl fixture\n",
    )
    .write("meta/README.md", "[判断](decisions/README.md)、`specs/`\n");
    assert_eq!(fx.run(&["index-decisions"]).code, 0);
    fx.commit("before the switch");
    fx
}

fn status(fx: &Fixture) -> String {
    fx.git(&["status", "--porcelain"])
}

/// 1段を当てて、コミットし、全検査と前の段との比較を通す。
#[track_caller]
fn migrate_stage(fx: &Fixture, stage: &str) {
    let run = fx.run(&["migrate", stage]);
    assert_eq!(run.code, 0, "{stage}: {run:?}");
    assert_has_line(&run, "まだ書いていない");
    assert_eq!(status(fx), "", "{stage}: 指定なしで書いた");

    let run = fx.run(&["migrate", stage, "--apply"]);
    assert_eq!(run.code, 0, "{stage}: {run:?}");
    assert!(!status(fx).contains("xtask-migrate"), "{}", status(fx));
    fx.commit(stage);
    for args in [
        &["check-meta", "--base", "HEAD~1"][..],
        &["check-references"],
        &["index-decisions", "--check"],
        &["check-coverage"],
        &["check-budgets"],
    ] {
        let run = fx.run(args);
        assert_eq!(run.code, 0, "{stage} {args:?}: {run:?}");
    }

    // 2度当てても変わらない。
    let run = fx.run(&["migrate", stage, "--apply"]);
    assert_eq!(run.code, 0, "{stage}: {run:?}");
    assert_has_line(&run, "書き換えるものは無い");
    assert_eq!(status(fx), "", "{stage}: 2度目に書いた");
}

/// 付け直したあとの ID。 払い出しは乱数なので、一覧から引く。
fn renumbered_id(fx: &Fixture, old: &str) -> String {
    let list: toml::Table = fx.read("meta/id-renames.toml").parse().expect("TOML");
    list["rename"]
        .as_array()
        .expect("配列")
        .iter()
        .find(|r| r["from"].as_str() == Some(&ids(old)))
        .and_then(|r| r["to"].as_str())
        .expect("一覧にある")
        .to_owned()
}

#[test]
fn migrate_は4つの段を通して_どの段でも検査を満たす() {
    let fx = migrated_fixture("migrate-all");
    migrate_stage(&fx, "expand");
    assert!(
        fx.read("docs/guide.md")
            .contains(&ids("`TR-fix-01`、`TR-fix-02` は"))
    );
    assert!(fx.read("src/a.rs").contains(&ids("TR-fix-01 / TR-fix-02")));

    // 仕様から作った試験は、仕様の本文が変わる段でだけ古くなる。
    let stale = "crates/koeru-conformance/generate.sh で作り直す";
    let run = fx.run(&["migrate", "move"]);
    assert!(!run.stdout.contains(stale), "{run:?}");
    // 書かずに走らせると、変わるファイルを挙げる。
    for line in [
        "移す: specs/fixture.fsl → meta/specs/fixture.fsl",
        "直す: docs/guide.md",
    ] {
        assert_has_line(&run, line);
    }
    migrate_stage(&fx, "move");
    let run = fx.run(&["migrate", "renumber"]);
    for line in [
        stale,
        "移す: meta/knowledge/decisions/DEC-fix-001.toml → meta/knowledge/decisions/DEC-",
        "直す: src/a.rs",
        "作る: meta/id-renames.toml",
    ] {
        assert_has_line(&run, line);
    }
    assert!(!fx.root.join("specs").exists() && !fx.root.join("meta/decisions").exists());
    assert!(
        fx.read("docs/guide.md")
            .contains("(../meta/specs/fixture.fsl) と `meta/knowledge/decisions/`")
    );
    assert_eq!(
        fx.read("meta/README.md"),
        "[判断](knowledge/decisions/README.md)、`meta/specs/`\n"
    );

    migrate_stage(&fx, "renumber");
    let (tr1, tr2) = (
        renumbered_id(&fx, "TR-fix-01"),
        renumbered_id(&fx, "TR-fix-02"),
    );
    let obligation = renumbered_id(&fx, "REQ-fix-001");
    assert!(obligation.starts_with("OBL-") && tr1.starts_with("REQ-"));
    assert!(
        fx.read("docs/guide.md")
            .contains(&format!("`{tr1}`、`{tr2}` は"))
    );
    let source = fx.read("src/a.rs");
    assert!(
        source.contains(&obligation) && !source.contains("FIX"),
        "{source}"
    );
    // 生成物は書き換えない。
    assert_eq!(fx.read("src/a.gen.ts"), ids("// DEC-fix-001\n"));
    // `fslc lint` は、作った規約を読む。
    assert_eq!(
        fx.read(".github/ci.yml"),
        "run: fslc lint meta/specs/ --project meta/specs/id-policy.toml\n"
    );
    assert!(
        fx.read("meta/specs/id-policy.toml")
            .contains(&format!("requirement = [\"{obligation}\"]"))
    );

    migrate_stage(&fx, "split");
    assert!(!fx.root.join("meta/id-renames.toml").exists());
    assert!(
        !fx.root
            .join("meta/knowledge/requirements/core.toml")
            .exists()
    );
    assert_eq!(
        fx.read(&format!("meta/knowledge/requirements/{tr2}.toml")),
        format!(
            "schema = 'requirement'\nid = '{tr2}'\ntitle = '名前を正規化する'\nconfidence = 'Assumption'\nstatement = '名前は {tr1} のあとで正規化する。'\ndepends_on = ['{tr1}']\nnotes = ['一つ目の注記', '二つ目の注記']\n"
        )
    );
}

/// 移動を決めた2件の判断の、移る前と後の書き方を持つ fixture。
///
/// 実在する ID を1語で書くと、このファイルを付け直したときに変わるので、組み立てる。
fn fixture_with_move_decisions(name: &str) -> (Fixture, [String; 2]) {
    let fx = migrated_fixture(name);
    let ids = ["050", "058"].map(|number| format!("DEC-{}-{number}", "PLT"));
    for id in &ids {
        let body = DECISION_1
            .replace("DEC-fix-001", id)
            .replace("保存の形式", id)
            .replace("selected = 'WAV'", &format!("selected = '{KEPT_PATHS}'"));
        fx.write(&format!("meta/decisions/{id}.toml"), &body);
    }
    assert_eq!(fx.run(&["index-decisions"]).code, 0);
    fx.commit("decisions about the move");
    (fx, ids)
}

/// 書き換えると意味が変わる文。
const KEPT_PATHS: &str = "`specs/` は最上位に残し、`meta/decisions/` を動かさない";

/// 付け直すとファイル名が変わるので、あとから `move` を流しても名前では見分けられない。
#[test]
fn migrate_の移動は_あとの段で流し直しても判断の記録を書き換えない() {
    let (fx, decisions) = fixture_with_move_decisions("migrate-rerun");
    migrate_stage(&fx, "expand");
    migrate_stage(&fx, "move");
    let mut names = Vec::new();
    for stage in ["renumber", "split"] {
        migrate_stage(&fx, stage);
        if names.is_empty() {
            names = decisions.iter().map(|id| renumbered_id(&fx, id)).collect();
        }
        let run = fx.run(&["migrate", "move", "--apply"]);
        assert_eq!(run.code, 0, "{stage}: {run:?}");
        assert_eq!(status(&fx), "", "{stage} のあとの move が書いた");
        assert_has_line(&run, "移し終えた記録は書き換えない");
    }
    for name in names {
        let record = fx.read(&format!("meta/knowledge/decisions/{name}.toml"));
        assert!(record.contains(KEPT_PATHS), "{record}");
    }
}

/// 切り替えと並行していた枝は、改名の一覧を置いて `move` と `renumber` で追いつく。
#[test]
fn migrate_の移動と付け直しは_並行する枝を切り替えた側にそろえる() {
    let (fx, _) = fixture_with_move_decisions("migrate-parallel");
    migrate_stage(&fx, "expand");
    fx.git(&["branch", "parallel"]);
    migrate_stage(&fx, "move");
    migrate_stage(&fx, "renumber");
    let list = fx.read("meta/id-renames.toml");

    fx.git(&["checkout", "-q", "parallel"]);
    fx.write("meta/id-renames.toml", &list);
    fx.commit("renames from the switch");
    for stage in ["move", "renumber"] {
        let run = fx.run(&["migrate", stage, "--apply"]);
        assert_eq!(run.code, 0, "{stage}: {run:?}");
        fx.commit(stage);
    }
    assert_eq!(fx.git(&["diff", "--name-only", "feature", "parallel"]), "");
}

/// main を取り込んで今の形の ID が増えたら、もう一度走らせて追いつく。 もう払い出した対は変えない。
#[test]
fn migrate_の付け直しは_増えた分だけを足す() {
    let fx = migrated_fixture("migrate-again");
    for stage in ["expand", "move", "renumber"] {
        assert_eq!(fx.run(&["migrate", stage, "--apply"]).code, 0, "{stage}");
        fx.commit(stage);
    }
    let first = renumbered_id(&fx, "DEC-fix-001");
    fx.write(
        "meta/knowledge/decisions/DEC-fix-004.toml",
        &DECISION_1
            .replace("DEC-fix-001", "DEC-fix-004")
            .replace("TR-fix-01", &renumbered_id(&fx, "TR-fix-01")),
    )
    .write("docs/new.md", "`DEC-fix-004` は DEC-fix-001 の続き。\n");
    fx.commit("merge main");
    let run = fx.run(&["migrate", "renumber", "--apply"]);
    assert_eq!(run.code, 0, "{run:?}");
    assert_eq!(renumbered_id(&fx, "DEC-fix-001"), first);
    let added = renumbered_id(&fx, "DEC-fix-004");
    assert_eq!(
        fx.read("docs/new.md"),
        format!("`{added}` は {first} の続き。\n")
    );
    fx.commit("renumber again");
    // 1つの PR としては、移したあとの版と比べる。
    let run = fx.run(&["check-meta", "--base", "HEAD~3"]);
    assert_eq!(run.code, 1, "基準に無い DEC-fix-004 が一覧にある: {run:?}");
    assert_has_line(&run, "`DEC-fix-004` は比較の基準に無い");
}

/// 始められない理由を言い、何も書かない。
#[track_caller]
fn assert_refuses(fx: &Fixture, stage: &str, needle: &str) {
    let before = (status(fx), fx.git(&["diff", "HEAD"]));
    let run = fx.run(&["migrate", stage, "--apply"]);
    assert_eq!(run.code, 1, "{stage}: {run:?}");
    assert_has_line(&run, needle);
    assert_eq!((status(fx), fx.git(&["diff", "HEAD"])), before, "書いた");
}

#[test]
fn migrate_は始められないとき理由を言って何も書かない() {
    let fx = migrated_fixture("migrate-refuse");
    assert_refuses(&fx, "renumber", "先に `cargo xtask migrate move`");
    assert_refuses(&fx, "split", "先に `cargo xtask migrate renumber`");
    fx.run(&["migrate", "rename"]);
    assert_eq!(fx.run(&["migrate", "rename"]).code, 1);

    // 未追跡を出さない設定でも断る。 戻し方の `git clean -fd` は、未追跡のファイルを消す。
    fx.git(&["config", "status.showUntrackedFiles", "no"]);
    fx.write("docs/draft.md", "書きかけ\n");
    assert_refuses(&fx, "expand", "未コミットの変更が 1 件ある");
    fx.remove("docs/draft.md");

    // 途中で止まった印。
    fx.write(".xtask-migrate.lock", "");
    assert_refuses(&fx, "expand", "`git reset --hard && git clean -fd`");
    fx.remove(".xtask-migrate.lock");

    // 略記と、実体の無い ID が残ったままでは付け直さない。
    fx.write("docs/loose.md", "TR-fix-01 と\nDEC-fix-099 を参照\n");
    fx.commit("loose");
    assert_eq!(fx.run(&["migrate", "move", "--apply"]).code, 0);
    fx.commit("move");
    assert_refuses(&fx, "renumber", "docs/loose.md:2: DEC-fix-099 の実体が無い");
    assert_refuses(&fx, "renumber", "src/a.rs:1: TR-fix-01 / 02 は略記");
}

/// 機械で直せないものは、書けるものを書いたうえで、残りを挙げて失敗する。
#[test]
fn migrate_の展開は_人が直す場所を残りとして挙げる() {
    let fx = migrated_fixture("migrate-todo");
    fx.write(
        "meta/decisions/DEC-fix-001.toml",
        &DECISION_1.replace("selected = 'WAV'", "selected = 'WAV（TR-fix-01〜02）'"),
    )
    .write("docs/loose.md", "DEC-fix-099 と TR-fix-02〜04\n")
    .write(
        "meta/decisions/DEC-fix-002.toml",
        &DECISION_2.replacen(
            "rationale = '",
            "rationale = 'meta/requirements/core.toml による。 ",
            1,
        ),
    );
    fx.commit("loose");
    let run = fx.run(&["migrate", "expand", "--apply"]);
    assert_eq!(run.code, 1, "{run:?}");
    for needle in [
        "meta/decisions/DEC-fix-001.toml:8: TR-fix-01〜02 →",
        "docs/loose.md:1: DEC-fix-099 の実体が無い",
        "docs/loose.md:1: TR-fix-02〜04 を展開できない（TR-fix-03 の実体が無い）",
        "無くなる requirements/core.toml を指している。 切り替えの PR では直せない",
    ] {
        assert_has_line(&run, needle);
    }
    // 書けるものは書いた。 採用済みの判断には触れていない。
    assert!(fx.read("src/a.rs").contains(&ids("TR-fix-01 / TR-fix-02")));
    assert!(
        fx.read("meta/decisions/DEC-fix-001.toml")
            .contains(&ids("TR-fix-01〜02"))
    );
}

/// 領域全体にかかる欄は、行き先が無いまま消さない。
#[test]
fn migrate_の分割は_domain_risks_の行き先が決まるまで始めない() {
    let fx = Stage::Renumbered.fixture("migrate-risks");
    let core = "meta/knowledge/requirements/core.toml";
    let text = fx.read(core).replacen(
        "\n[[requirement]]",
        "domain_risks = ['[Risk] 容量が足りない。']\n\n[[requirement]]",
        1,
    );
    fx.write(core, &text);
    fx.git_init();
    fx.write(".gitignore", "target/\n");
    fx.commit("base");
    assert_refuses(&fx, "split", "domain_risks のうち 1 件が");

    fx.write(
        "meta/knowledge/questions/Q-tgt041.toml",
        &fx.read("meta/knowledge/questions/Q-tgt041.toml").replace(
            "why_it_matters = '",
            "why_it_matters = '[Risk] 容量が足りない。 ",
        ),
    );
    fx.commit("keep the risk");
    assert_eq!(fx.run(&["migrate", "split", "--apply"]).code, 0);
}

/// FSL に ID を足して規約を作り直し忘れると、`fslc lint` を待たずに落ちる。
#[test]
fn check_meta_は古い_id_規約を落とし_index_fsl_ids_が作り直す() {
    let fx = Stage::Renumbered.fixture("id-policy");
    assert_eq!(fx.run(&["index-fsl-ids"]).code, 0);
    assert_eq!(fx.run(&["check-meta"]).code, 0);
    fx.write(
        "meta/specs/more.fsl",
        "@requirement(\"OBL-tgt022\")\nforbidden FB-tgt032 {\n}\n",
    );
    let run = fx.run(&["check-meta"]);
    assert_eq!(run.code, 1, "{run:?}");
    assert_has_line(&run, "`cargo xtask index-fsl-ids` で作り直す");
    assert_eq!(fx.run(&["index-fsl-ids"]).code, 0);
    assert_eq!(fx.run(&["check-meta"]).code, 0);
    assert!(
        fx.read("meta/specs/id-policy.toml")
            .contains(&ids("forbidden = [\"FB-tgt032\"]"))
    );

    let fx = Fixture::valid("id-policy-legacy");
    assert_eq!(fx.run(&["index-fsl-ids"]).code, 1);
}
