# KOERU の正本（FSL の外側）

FSL が扱わない情報はここが正本。 形式的な契約（状態・遷移・不変条件・受入・禁止）は [meta/specs/](specs/) にある。

| 何の正本か | 場所 | ID |
|---|---|---|
| 満たさなければ製品が成立しない条件 | `knowledge/requirements/REQ-*.toml` | `REQ-{乱数6字}` |
| 何を選び、なぜ選び、何が起きたら覆すか | `knowledge/decisions/DEC-*.toml` | `DEC-{乱数6字}` |
| まだ決まっていないこと | `knowledge/questions/Q-*.toml` | `Q-{乱数6字}` |
| 判断の根拠。調査資料、実測 | `knowledge/evidence/EVID-*.toml` | `EVID-{乱数6字}` |
| 確かめる前の見込み | `knowledge/hypotheses/HYP-*.toml` | `HYP-{乱数6字}` |
| リリース対象 | `profiles/PROFILE-*.toml` | `PROFILE-{名前}` |
| 何をどう確かめるか。試験は、実行した件数と前提で判定する | `verification/probes/PROBE-*.toml` | `PROBE-{乱数6字}` |
| 代表プロジェクトの規模。上限と配分はここから導く | `verification/workloads/{名前}.toml` | `workload:{名前}` |
| 観測方法が、どの種類の仮説について証言できるか | `verification/capabilities.toml` | 無し。鍵は（仮説の種類、観測方法）の組 |

すべての項目が ID を持ち、ID で引ける。 1件1ファイルのものも、収集ファイルの中の1件も同じ。
例外は `verification/capabilities.toml` の行だけ。 ほかの記録から引かれない表で、鍵は組そのもの。
**引けないものは参照できず、参照できないものは検査できない。** 名前で参照すると、改名で黙って古くなる。

## ファイルは自分の形を名乗る

すべての meta ファイルは先頭で `schema` を宣言する。 名乗らないファイルは検査で落ちる。

| schema | 置き場所 | 形 |
|---|---|---|
| `requirement` | `knowledge/requirements/` | 1件1ファイル。`REQ-*` |
| `decision` | `knowledge/decisions/` | 1件1ファイル。`DEC-*` |
| `question` | `knowledge/questions/` | 1件1ファイル。`Q-*` |
| `evidence` | `knowledge/evidence/` | 1件1ファイル。`EVID-*` |
| `design-hypothesis` | `knowledge/hypotheses/` | 1件1ファイル。`HYP-*` |
| `profile` | `profiles/` | 1件1ファイル。`PROFILE-*` |
| `probe` | `verification/probes/` | 1件1ファイル。`PROBE-*` |
| `workload` | `verification/workloads/` | 1件1ファイル。`workload:*`。基点と `[[derived]]` の導出式を持つ |
| `evidence-capability` | `verification/` | `[[capability]]` の配列。行は ID を持たない。出典（`source`）を必ず書く |

**形を名乗らせるのは、黙って0件になる経路を塞ぐため。** ディレクトリの中身から形を推測すると、
`[[capability]]` を `[[capabilty]]` と書いたファイルが「収集ファイルではない」とみなされ、
その分だけ件数が減ったまま検査を通ってしまう。 261件あると言っていたのに本文が118件しか
なかったのと同じ故障で、次のものはいずれも検査が落とす。

- `schema` を書き忘れる / 知らない `schema` を書く / 置き場所と形が合わない
- `id` が無い（1件1ファイルでも、収集ファイルの1件でも。 資格の表の行を除く）
- `id` の接頭辞が形と合わない / `id` が重複する
- 収集キーを打ち間違える（**一部だけ間違えた場合も含む**）
- 収集ファイルの項目が0件
- 存在しない ID を参照する

次は検査が落とさない。 書く人が守る。

- 件数を散文に書かない。 数は `cargo xtask check-meta` が数える。書くと片方だけが古くなる

定量の上限は要件が持つ。 工程ごとの配分（`[[allocations]]`）を書いた要件は、合計が上限を
超えていないかを `check-budgets` が算術で検査する。

まだ実装していない要件をコードのコメントが引いていると、`check-coverage` では実装したように見える。
そのときは要件に `unimplemented = '理由'` を書く（`DEC-AMNQ23`）。 実装したら、同じ PR で消す。

部品の台帳は持たない（`DEC-3E0Q1W`）。 採否の理由は判断記録が、ライセンスは
`cargo deny check` と `bun run check:licenses` が見る。

## 確度の読み方

| タグ | 意味 |
|---|---|
| [Fact] | 一次情報（ソース実物、ライセンス原文、実測）で確認済み |
| [Assumption] | 妥当と考えるが検証していない。外れたら要件が動く |
| [Unknown] | 分かっていない。分かっていないことを明示するために書く |
| [Risk] | 成立しなかった場合に何が壊れるか |

## 規律

同じ命題を2箇所に書かない。 ある要件が FSL で形式化されているなら、その要件の `formalized_as` に FSL の ID を書き、契約そのものは FSL が持つ。食い違ったら FSL 側が正。

手書きの文書（`docs/`）に規範的な内容を書かない。 背景・物語・意図・調査の説明だけを持たせ、規範は ID で参照する。

> 悪い例: `F0 推定は SwiftF0 を採用する。`
> 良い例: `F0 推定の方針は DEC-YQHP7C を参照。`

論点（`knowledge/questions/`）では判断はしない。選択肢と帰結だけを並べる。 決めたら判断を `knowledge/decisions/` に新しく書き、論点は `status` を `resolved` か `closed` にして決着を書くか、ファイルごと消す。

要らなくなった記録は、種類を問わず消してよい（`DEC-2Y18YQ`）。 経緯は git の履歴で辿る。 **消す PR で、その ID を引いている所を全部直し**、何をなぜ消したかを PR の本文に書く。

確度は下げる方向にしか動かない。 [Fact] と書いたものは一次情報で確認済みという意味で、推測を [Fact] にしない。

**記録を足すときは、ID を `new-id` で取る。** FSL の要求の ID（`OBL-*` など）も同じ。

```bash
cargo xtask new-id DEC   # まだ使われていない ID を1つ出す
```

FSL に ID を足すか消したら `cargo xtask index-fsl-ids` を走らせる。 `fslc lint` に渡す規約（`specs/id-policy.toml`）を作り直すもので、忘れると `check-meta` が落ちる。

ID を自分で決めない。 既にあるファイルへ上書きすると、そのファイルが持っていた判断が消え、それを引用していた記録（`decided_by`）だけが残って別のことを指す。検査は素通りする——形も参照先も壊れていないので。**踏んだ。** `DEC-QM0QGJ`（署名配布と dlopen）を SPDX の判断で上書きし、部品の記録が挙げていた「ALSA へは dlopen 経由でのみ到達する」の根拠が消えた。

変更が触れた契約は `touched` が出す。 レビューの前に読む。

```bash
cargo xtask touched          # main との差分が引いている ID を、本文ごと
```

## 検査

```bash
cargo xtask check-meta       # 必須項目と、参照先 ID の実在
cargo xtask check-budgets    # 配分の合計が上限を超えていないか
cargo xtask check-coverage   # 要件ごとに、形式・コードの引用・試験のどれが覆うかを並べる。 覆われない要件があっても落とさない
cargo xtask check-profile ID # 未決の論点がリリースを塞いでいないか
cargo xtask check-portfolio  # 試験の target がどれも登録されているか
cargo xtask test-receipt     # 試験を走らせ、件数を登録と突き合わせて受領証を書く
```

`check-meta` は、要件が参照する `REQ-*` が登録簿に実在すること、`formalized_as` が FSL に実在すること、`depends_on` が解決することを検査する。本文の無い ID を参照する状態には戻れない。 Probe の `targets` も同じく実在を見る。

`check-meta` は前の版とも比べる（`DEC-FDA2XB`）。 落とすのは次の3つと、試験の登録の契約が弱くなったもの（下の「試験の登録」）。

- 採用済みの判断の `selected` が、同じ ID のまま書き換わった。 意味を変えるなら新しい判断を作って `supersedes` で繋ぐ。 意味を変えない修正なら、同じ変更で、その判断の `meaning_preserving_edits`（文字列の配列、省略可能）に1件足す
- 同じ種類のファイルが改名され、ID が変わった。 ID は内容を直しても変わらない
- 比べる版が ID を付け直す前で、判断・問い・調査・仮説・技術要件の記録が消えた（`DEC-2Y18YQ`）。 技術要件だけは、取り除く判断の `removes_requirements` に ID を書けば通る

消えた記録と FSL の要求の ID は、`基準から消えた ID` の1行で知らせる。 上の3つ目に当たらなければ、消えたことでは落ちない。 消した ID の引用が残っていれば、欄は `check-meta` が、文書とコードは `check-references` が落とす。 `removes_requirements` に書いた技術要件の ID は、その判断の中では引いてよい。

置き場所の移動、ID の付け直し、技術要件の分割をする切り替えの PR（`DEC-GR0QPN`）では、上の3つの代わりに、記録・仕様・引用のすべてが、置き場所と ID の読み替えのほかに変わっていないことを見る。

基準は、PR では `origin/main` との merge-base、main の先頭では親コミット。 `--base <rev>` で変えられる（`<rev>` と HEAD の merge-base）。 どの基準と比べたかを `比較の基準:` の1行で出す。 **基準が取れないとき（浅い clone など）は、飛ばさずに落ちる**。 CI の checkout は `fetch-depth: 0` で全履歴を取る。

## 試験の登録

**試験 binary はどれも、ちょうど1件の Probe に属する**（`DEC-60V7MK`）。 crate の lib、`tests/*.rs`、bin のそれぞれが1つの試験 binary になる。 登録の無いものは `check-portfolio` が落とすので、試験ファイルを足したら `verification/probes/` にも足す。

doctest は試験 binary にならないので、crate ごとに `target = 'doc'` の Probe として数える。 登録を求めるのは doctest を持つ crate だけで、持つのに登録が無いものは `test-receipt` が落とす（`check-portfolio` は組み立てないので、doctest の有無が分からない）。

`test-receipt` は試験 binary を1本ずつ走らせ、libtest の要約行から件数を数える。 doctest はワークスペースを1回で走らせ、crate の見出しごとに数える。 Windows では doctest を組めないので走らせず、doc の Probe の `platforms` に `windows` を書かない（理由は `xtask/src/probe/receipt.rs`）。 登録と合わないものは落とす。

- `min_cases` — 実行した件数の下限。 これを割ると落ちる。 数え方が壊れて 0 件になったり、cfg で丸ごと外れたりしたのを見つけるための床で、正確な件数ではない
- `manual` — `#[ignore]` にしてある手動のハーネスの数。 これより多く無視すると落ちる。 黙って外した試験を見つける
- `platforms` / `backends` — 件数を求める環境。 `unsupported` は書いていない OS の席で、Linux・Windows が当たる。 `--cfg koeru_force_unsupported_backend` で組んだ macOS も当たるが、受領証は求めない（`DEC-FBV5BE`）。 手元で走らせて届けば判定する

**契約は、理由を書かずに弱められない。** 登録を下げれば、試験が減っても `test-receipt` は緑のまま通るので、`check-meta` が `verification/probes/` の登録を前の版と比べる。 落とすのは、`min_cases` が減った、`manual` が増えた、`platforms` か `backends` から消えたものがある、`requires_native` が false になった、試験の target が残っているのに登録が消えた、のどれか。

本当に減らすか移すときは、同じ変更で、その Probe の `reduction_reasons`（文字列の配列）に `'欄の名前: 理由'` を1件足す。 効くのは書いた欄だけで、前の版のどれかの Probe にある文は、写しても効かない。 試験が1件も無くなっても target（crate の doctest など）が残るなら、登録は消さずに `min_cases` を 0 にして理由を書く。

```toml
min_cases = 12
reduction_reasons = ['min_cases: 符号化の試験 8 件を koeru-formats へ移した']
```

前提（モデル・fixture・マイク・実音声）を欠いたときの扱いは `DEC-60V7MK` が決めている。 手動のハーネスは `#[ignore = "理由"]` を付け、その数を `manual` に書く。 試験の中に `return` があれば、`check-portfolio` が落とす。 前提が無くて抜けた試験は、件数の上では通った試験と同じになる。
