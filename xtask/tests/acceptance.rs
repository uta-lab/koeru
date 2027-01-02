//! デザインシステムの受入（`docs/reports/design-system/implementation-plan.md` の 8.1）の索引と、
//! ほかの試験が守っていなかった行の試験。
//!
//! [`ROWS`] が、表の行ごとに、それを守る試験を名指す。 名指した試験が消えるか、表に行が増えれば
//! 落ちる。 試験の中身の写しは置かない。 名指せるのは、対象を壊すと落ちることを確かめたものだけ。
//!
//! fixture の ID は、例示に空けてある形（`<英大文字>000<数字2つ>`）で書く。

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

/// 表の行の1列目と、それを守る試験（ファイル、名前）。
const ROWS: &[(&str, &[(&str, &str)])] = &[
    (
        "old command behavior changes during xtask split",
        &[(
            "tests/commands.rs",
            "check_budgets_はモードごとの山を上限と比べる",
        )],
    ),
    (
        "old revision にしか node がない",
        &[(
            "src/context/tests.rs",
            "旧い版にしか無い_node_は消えた事実ごと残る",
        )],
    ),
    (
        "source に ID 引用がない",
        &[(
            "src/context/tests.rs",
            "引用が1つも無い_path_は_unmapped_で_関係が無いとは言わない",
        )],
    ),
    (
        "accepted DEC の selected を意味変更で上書き",
        &[(
            "tests/commands.rs",
            "check_meta_は採用済みの判断の_selected_を変えると落ちる",
        )],
    ),
    (
        "`formalizes` を完全同値として扱う",
        &[
            (
                "src/context/tests.rs",
                "形式_contract_は一部だけを形式にしていると出る",
            ),
            (
                "src/knowledge/design/ontology.rs",
                "formalizes_だけが部分的な被覆",
            ),
        ],
    ),
    (
        "HYP に contradicting EVID がある",
        &[
            (
                "src/context/tests.rs",
                "反証する調査は新しい反証として出て_支持と同じ面に並ぶ",
            ),
            (
                "tests/acceptance.rs",
                "反証は_context_の人が読む面でも支持のすぐ下に並ぶ",
            ),
        ],
    ),
    (
        "native Probe が fixture 無しで return",
        &[
            (
                "tests/acceptance.rs",
                "前提を欠いて途中で抜ける試験は_check_portfolio_が落とす",
            ),
            (
                "src/views/portfolio/tests.rs",
                "前提が無かったと言う合格は合格に数えない",
            ),
        ],
    ),
    (
        "browser mock だけで native REQ を verified",
        &[
            (
                "src/verification/tests.rs",
                "mock_は音声処理の支持にならない",
            ),
            (
                "src/views/portfolio/tests.rs",
                "native_が要る_probe_を_native_でない_backend_で走らせた合格は合格に数えない",
            ),
        ],
    ),
    (
        "human-only HYP に synthetic novice",
        &[
            (
                "src/verification/tests.rs",
                "synthetic_novice_は意味理解を支持できない",
            ),
            (
                "tests/acceptance.rs",
                "資格の無い方法も_方法を書かない調査も_仮説を支持できない",
            ),
        ],
    ),
    (
        "Probe registry はあるが Receipt がない",
        &[(
            "src/views/portfolio/tests.rs",
            "受領証が無ければ作れる環境のセルは_missing_で作れない組は_not_applicable",
        )],
    ),
    (
        "BUDGET memory peak",
        &[
            (
                "src/views/budget.rs",
                "共通分はどのモードにも乗り_モード同士は足さない",
            ),
            (
                "src/views/budget.rs",
                "実在する_meta_の予算の山と規模の値は名指しの数になる",
            ),
        ],
    ),
    (
        "TGT item の意味が ambiguous",
        &[(
            "tests/commands.rs",
            "消した台帳の_schema_を名乗るファイルは落ちる",
        )],
    ),
    (
        "SCALE derived formula",
        &[(
            "src/views/derivation.rs",
            "書いてある値が計算と違えば食い違いとして出る",
        )],
    ),
    (
        "CMP rejected candidate",
        &[("tests/commands.rs", "正しい_meta_は全コマンドを通る")],
    ),
    (
        "Requirement without external component",
        &[(
            "src/views/coverage/tests.rs",
            "外部部品が要らないという宣言は被覆を変えない",
        )],
    ),
    (
        "filename stem != semantic ID",
        &[(
            "src/knowledge/design/identity.rs",
            "ファイル名と_id_が食い違えば落ちる",
        )],
    ),
    (
        "content edit changes opaque ID",
        &[("tests/commands.rs", "check_meta_は_id_の付け直しを落とす")],
    ),
    (
        "Pattern candidate loses source",
        &[(
            "src/views/pattern/tests.rs",
            "共有の対象の仮説が_superseded_になると候補が消える",
        )],
    ),
    (
        "`context --from` returns changes-only",
        &[(
            "src/context/tests.rs",
            "from_があっても_current_state_を省略しない",
        )],
    ),
];

#[test]
fn 受入の表のどの行にも_守る試験がある() {
    let xtask = Path::new(env!("CARGO_MANIFEST_DIR"));
    let plan =
        fs::read_to_string(xtask.join("../docs/reports/design-system/implementation-plan.md"))
            .expect("実装計画を読める");
    let core = plan
        .split_once("## 8.1 ")
        .and_then(|(_, rest)| rest.split_once("## 8.2 "))
        .map(|(core, _)| core)
        .expect("8.1 がある");
    let written: Vec<&str> = core
        .lines()
        .filter_map(|l| l.strip_prefix("| ")?.split(" | ").next())
        .skip(1)
        .collect();
    let listed: Vec<&str> = ROWS.iter().map(|(row, _)| *row).collect();
    assert_eq!(written, listed, "計画の表と、この索引の行が違う");
    for (row, guards) in ROWS {
        assert!(!guards.is_empty(), "{row}: 守る試験が無い");
        for (file, name) in *guards {
            let source = fs::read_to_string(xtask.join(file)).expect("試験のファイルを読める");
            assert!(
                source.contains(&format!("fn {name}()")),
                "{row}: {file} に `{name}` が無い"
            );
        }
    }
}

/// 一時ディレクトリに組んだリポジトリ。 `commands.rs` の fixture の写しではなく、ここで要る分だけ。
struct Fixture {
    root: PathBuf,
}

impl Fixture {
    fn new(name: &str) -> Self {
        let root = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join("xtask-acceptance")
            .join(name);
        if root.exists() {
            fs::remove_dir_all(&root).expect("前の実行の fixture を消せる");
        }
        let fx = Self { root };
        fx.write("meta/specs/README.md", "");
        fx
    }

    fn write(&self, rel: &str, text: &str) -> &Self {
        let p = self.root.join(rel);
        fs::create_dir_all(p.parent().expect("親がある")).expect("親を作れる");
        fs::write(&p, text).expect("書ける");
        self
    }

    /// 終了コードと、標準出力。
    fn run(&self, args: &[&str]) -> (i32, String) {
        let out = Command::new(env!("CARGO_BIN_EXE_xtask"))
            .current_dir(&self.root)
            .args(args)
            .env("CARGO_TARGET_DIR", self.root.join("target"))
            .output()
            .expect("xtask を起動できる");
        (
            out.status.code().expect("終了コードがある"),
            String::from_utf8_lossy(&out.stdout).into_owned(),
        )
    }
}

// ## native Probe が fixture 無しで return
//
// 途中で抜けた試験は、libtest では通った試験と同じに数える。 受領証の件数からは見分けられない。

const VOICE_RETURNS: &str = "#[test]\nfn 声を合わせる() {\n    let Ok(voice) = std::env::var(\"FX_VOICE\") else {\n        return;\n    };\n    assert!(!voice.is_empty());\n}\n";
const VOICE_FAILS: &str = "#[test]\nfn 声を合わせる() {\n    let voice = std::env::var(\"FX_VOICE\").expect(\"実音声が要る\");\n    assert!(!voice.is_empty());\n}\n";

fn crate_with(name: &str, voice: &str) -> Fixture {
    let fx = Fixture::new(name);
    fx.write(
        "Cargo.toml",
        "[workspace]\nresolver = \"2\"\nmembers = [\"fx\"]\n",
    )
    .write(
        "fx/Cargo.toml",
        "[package]\nname = \"fx\"\nversion = \"0.0.0\"\nedition = \"2021\"\npublish = false\n",
    )
    .write("fx/src/lib.rs", voice)
    .write(
        "meta/verification/probes/PROBE-P00001.toml",
        "schema = 'probe'\nid = 'PROBE-P00001'\ntitle = 'fixture'\nmethod = 'executed-test'\ntargets = []\nuntargeted_reason = 'fixture'\nrunner = 'cargo'\npackage = 'fx'\ntarget = 'lib'\nplatforms = ['macos', 'linux', 'windows']\nmin_cases = 1\n",
    );
    fx
}

#[test]
fn 前提を欠いて途中で抜ける試験は_check_portfolio_が落とす() {
    let (code, out) = crate_with("returns", VOICE_RETURNS).run(&["check-portfolio"]);
    assert_eq!(code, 1, "{out}");
    assert!(
        out.contains("fx/src/lib.rs:4: 試験 `声を合わせる` の中に `return` がある"),
        "{out}"
    );
    let (code, out) = crate_with("fails", VOICE_FAILS).run(&["check-portfolio"]);
    assert_eq!(code, 0, "{out}");
}

/// 走査が空振りしたときに、抜ける試験が無いことと取り違えない。
#[test]
fn 試験の関数が1件も見つからなければ_check_portfolio_が落とす() {
    let (code, out) = crate_with("no-test", "").run(&["check-portfolio"]);
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("試験の関数が1件も見つからない"), "{out}");
}

// ## browser mock だけで native REQ を verified、human-only HYP に synthetic novice

/// 調査1件に支持される仮説を1件持つ、それ以外に誤りの無いリポジトリ。
fn supported_by(name: &str, kind: &str, method: &str) -> Fixture {
    let fx = Fixture::new(name);
    fx.write(
        "meta/specs/fixture.fsl",
        "@requirement(\"OBL-B00001\")\nacceptance ACC-A00001 {\n}\n",
    )
    .write(
        "meta/knowledge/requirements/REQ-R00001.toml",
        "schema = 'requirement'\nid = 'REQ-R00001'\ntitle = '要件'\nconfidence = 'Fact'\nstatement = '本文'\n",
    )
    .write(
        "meta/knowledge/decisions/DEC-D00001.toml",
        "schema = 'decision'\nid = 'DEC-D00001'\ntitle = '判断'\nstatus = 'accepted'\nowner = 'fixture'\noptions = ['甲', '乙']\nselected = '甲'\nrationale = '理由'\nreview_triggers = ['条件']\n",
    )
    .write(
        "meta/verification/capabilities.toml",
        include_str!("../../meta/verification/capabilities.toml"),
    )
    .write(
        "meta/knowledge/hypotheses/HYP-S00001.toml",
        &format!(
            "schema = 'design-hypothesis'\nid = 'HYP-S00001'\nhypothesis_kind = '{kind}'\nstatement = '見込み'\nscope = '範囲'\nassessment = 'supported'\nsupporting_evidence = ['EVID-E00001']\ncontradicting_evidence = []\n"
        ),
    )
    .write(
        "meta/knowledge/evidence/EVID-E00001.toml",
        &format!(
            "schema = 'evidence'\nid = 'EVID-E00001'\ntitle = '調査'\nkind = 'observation'\nsource = '出典'\nprovenance = '出どころ'\nconfidence = 'Fact'\nassesses = ['HYP-S00001']\n{method}\n"
        ),
    );
    fx.run(&["index-fsl-ids"]);
    fx
}

#[test]
fn 資格の無い方法も_方法を書かない調査も_仮説を支持できない() {
    for (name, kind, method, why) in [
        (
            "mock",
            "audio-processing-validity",
            "method = 'mock'",
            "それだけでは Evidence にならない",
        ),
        (
            "novice",
            "semantic-comprehension",
            "method = 'synthetic-novice'",
            "それだけでは Evidence にならない",
        ),
        (
            "unstated",
            "semantic-comprehension",
            "",
            "観測方法（`method`）が無く",
        ),
    ] {
        let (code, out) = supported_by(name, kind, method).run(&["check-meta"]);
        assert_eq!(code, 1, "{name}: {out}");
        assert!(out.contains(why), "{name}: {out}");
        assert!(out.ends_with("check-meta: 1 件\n"), "{name}: {out}");
    }
    let (code, out) = supported_by(
        "first-contact",
        "semantic-comprehension",
        "method = 'first-contact-comprehension'",
    )
    .run(&["check-meta"]);
    assert_eq!(code, 0, "{out}");
}

// ## HYP に contradicting EVID がある

#[test]
fn 反証は_context_の人が読む面でも支持のすぐ下に並ぶ() {
    let fx = supported_by(
        "contradicted",
        "semantic-comprehension",
        "method = 'first-contact-comprehension'",
    );
    let rel = "meta/knowledge/hypotheses/HYP-S00001.toml";
    let hypothesis = fs::read_to_string(fx.root.join(rel)).expect("仮説を読める");
    fx.write(
        rel,
        &hypothesis.replace(
            "contradicting_evidence = []",
            "contradicting_evidence = ['EVID-E00002']",
        ),
    )
    .write(
        "meta/knowledge/evidence/EVID-E00002.toml",
        "schema = 'evidence'\nid = 'EVID-E00002'\ntitle = '逆の結果'\nkind = 'observation'\nsource = '出典'\nprovenance = '出どころ'\nconfidence = 'Fact'\nassesses = ['HYP-S00001']\nmethod = 'first-contact-comprehension'\n",
    );
    let (code, out) = fx.run(&["check-meta"]);
    assert_eq!(code, 0, "{out}");
    let (code, out) = fx.run(&["context", "--root", "HYP-S00001"]);
    assert_eq!(code, 0, "{out}");
    assert!(
        out.contains("  - 支持: `EVID-E00001`\n  - 反証: `EVID-E00002`\n"),
        "{out}"
    );
}
