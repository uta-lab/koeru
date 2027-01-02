# AGENTS.md

このリポジトリでエージェントが作業するときの前提。人間向けの入口は [README.md](README.md)、貢献の手順は [CONTRIBUTING.md](CONTRIBUTING.md)。

## このリポジトリは何か

KOERU — UTAU 向けの歌声ライブラリ制作スタジオ。録音から配布パッケージ生成までを一つのプロジェクトで扱い、録音の途中でも自分の声で歌を聴けることを中核に置く。

M2 と M4 を実装中。 録音 → テイク確定 → 試唱 → 配布パッケージの書き出しまでが動く。実装より先に、触る領域の文書を読むこと。 要件と FSL が先にあり、コードはその写しになる。

正本は3面に分かれている。どれが何を持つかを取り違えないこと。

| 面 | 何の正本か | 場所 |
|---|---|---|
| FSL | 形式的な契約。状態・遷移・不変条件・受入・禁止 | `meta/specs/` |
| Meta | 決定・未決の論点・調査 Evidence・実測予算・リリース対象 | `meta/` |
| Markdown | 背景・物語・意図・調査の説明 | `docs/` |

`docs/` の各文書は [README.md](README.md) が一覧している。`docs/product-vision.md` は確定している方針で、ここに反することはしない。

**アーキテクチャを移行中。** 境界は `DEC-PN82FW`、consumer への契約は `DEC-NWRM7M`、`DEC-RM0QCP`、`DEC-582HQC`、失敗の分類は `DEC-F4THVT`、テストの判定は `DEC-60V7MK` が決めた。進め方は [docs/reports/architecture/03-task-dag.md](docs/reports/architecture/03-task-dag.md)。コードはまだ旧構成（`koeru-core` / `koeru-package` / `koeru-app` と tauri-specta）のところが多い。下の「移行中」と書いた行は、今のコードの事実と、新しく足すときの規則を分けて書いてある。

技術的なことは `docs/` には無い。 ID の住所は次のとおり。

- `REQ-*` → [meta/knowledge/requirements/](meta/knowledge/requirements/) ／ `DEC-*` → [meta/knowledge/decisions/](meta/knowledge/decisions/) ／ `Q-*` → [meta/knowledge/questions/](meta/knowledge/questions/)
- `PROFILE-M1`〜`M7` → [meta/profiles/](meta/profiles/)（要件はちょうど1つに属する） ／ `HYP-*` → [meta/knowledge/hypotheses/](meta/knowledge/hypotheses/) ／ `EVID-*` → [meta/knowledge/evidence/](meta/knowledge/evidence/)
- `PROBE-*` → [meta/verification/probes/](meta/verification/probes/)（試験 binary はちょうど1つに属する。試験ファイルを足したらここにも足す）

読み方と規律は [meta/README.md](meta/README.md) と [meta/specs/README.md](meta/specs/README.md)。

**meta にファイルを足すときは、先頭で `schema` を宣言する。** 名乗らないファイルは検査で落ちる。ディレクトリの中身から形を推測すると、打ち間違えたファイルが黙って0件を貢献する。

**ID は `cargo xtask new-id <接頭辞>` で取る。** 自分で決めない。既にある ID へ上書きすると、そこにあった判断が消え、それを引用していた記録だけが別のことを指す。形も参照先も壊れないので、検査は素通りする。**踏んだ**（`meta/README.md`）。

## Skills

正本は `.agents/skills/`。`.claude/skills/` は symlink。 追加・編集は必ず `.agents/skills/` 側で行い、`.claude/skills/` には symlink を張るだけにする。実体を両方に置かない。

このリポジトリが持っているのは6つ。

| Skill | いつ使うか |
|---|---|
| `writing-comments` | コメントや説明文を書く・直すとき。言語を問わない。何を書き何を書かないか、要件の引用の形 |
| `rust-conventions` | Rust のコードを書く・直す・レビューするとき。 エラー型、tracing、clippy、依存追加の方針 |
| `react-conventions` | 画面を書く・直すとき。tailwind-variants、注入してよいクラスの決め方、部品の粒度、Rust との境界 |
| `setup-koeru` | 環境を用意するとき。Nix の導入、direnv、submodule と LFS の順序、Nix で覆えないもの |
| `verify-koeru` | 変更を検証するとき。何をどの順に走らせるか、CI が何を見ているか |
| `talk-conventions` | 発表資料（`talks/`、dek）を作る・直すとき。台本から書く順序、資料を単体で読めるものにすること、何をコミットするか |

次の skill はリポジトリの外にある（保守者の環境やプラグイン由来）。clone しただけでは付いてこない。
無い環境では、`meta/specs/README.md` と `fslc --help` を読んでから書くこと。

| Skill | いつ使うか |
|---|---|
| `fsl` | `meta/specs/` の FSL を書く・直すとき。言語仕様、検証器、反例からの修復手順 |
| `fsl-requirements` / `fsl-design` | 要求層 / 設計層を自然言語から起こすとき |

FSL を書く前に、形式化メモをチャットに出して確認を取ること。 出典に無い要件を推測で埋めない。`fslc` が保証するのは「書かれたモデルの内部整合性」であって、モデルが KOERU の意図を正しく表しているかは人が確かめる。

## 破ってはいけないもの

1. ドメイン層で `anyhow::Error` を返さない。 `thiserror` の列挙体を返す。境界では、分類・code・確定したかどうかを持つ失敗に写す。予期できる結果（解析の保留や衝突）は失敗にせず値で返す（`DEC-F4THVT`）。詳細は `rust-conventions` skill。

2. `println!` / `eprintln!` / `dbg!` を使わない。 出力は `tracing` に統一する。lint で deny されている。例外は実機ハーネス（`tests/guide_leak.rs` など）だけで、そこはファイル先頭の `#![allow(clippy::print_stdout)]` に理由を添える。`dbg!` はテストでも禁止のまま。

3. トレースに音源名・ファイルパス・歌詞・プロジェクト名を載せない。 送信フィールドはホワイトリスト方式にする。送ってよいフィールド名を列挙した定数を1箇所に置き、そこに無いものは通さない。KOERU は「非公開のまま完成できる」ことを担保している製品なので、これが漏れると前提が崩れる。

**4. 依存を追加するときはライセンスを確認する。** AGPL-3.0-or-later に取り込めるものだけ。許可リストは `deny.toml`、判定は `cargo deny check`。**学習済みモデルは、モデル側の表示ライセンスが学習コーパスの条件を上書きできるとは限らない。** これは注意であって禁止ではない。**通すなら、コーパスの状態と「判断で通した」ことを判断記録に残す**（例: `DEC-H0JJVA`）。黙って通さない。

5. コミットには `Signed-off-by` を付ける。 `git commit -s`。DCO を採用している。CI が全コミットを検査する。

6. FSL と meta が所有する命題を、手書き文書で再定義しない。 同じ規則を2箇所に書くと、片方だけが変わる。手書き文書には ID で参照させる。

> 悪い例: `F0 推定は SwiftF0 を採用する。`
> 良い例: `F0 推定の方針は DEC-YQHP7C を参照。`

7. `docs/` に日付を書かない。 これらは継続的に参照するリファレンスで、決定ログではない。「2026年時点」「現在」のような時点表現も避け、常に現在を語る文書として書く。方針が変わったら該当行を書き換える。履歴は残さない。

## 検証

手順は `verify-koeru` skill が持つ。 ここには最短の入口だけ置く。

**開発ツールは `flake.nix` が供給する**（`DEC-EPMMM5`）。 rustup も Homebrew も
apt も要らない。以下は devShell の中で走らせる——direnv を入れていれば
ディレクトリに入った時点で揃っている。

```bash
nix develop                                    # 入る
cargo fmt --all --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace --all-features
```

エージェントは `nix develop --command` で明示的に包む。 シェルのフックに
依存しない形のほうが決定的で、`flake.lock` が同じなら機械が変わっても同じ版になる。

```bash
nix develop --command cargo test --workspace --all-features
```

**緑は「実行した」ではない。** CI が見るのは `cargo xtask test-receipt` で、試験 binary を
1本ずつ走らせて件数を `meta/verification/probes/` の登録と突き合わせる（`DEC-60V7MK`）。 0 件で通った、
前提を欠いて `return` した、黙って `#[ignore]` した、を落とす。 マイクや実音声が要る
ハーネスは `#[ignore]` で、`-- --ignored` を付けて手元で走らせる。

```bash
nix develop --command cargo xtask test-receipt     # CI と同じ判定。受領証は target/receipts/
nix develop --command cargo xtask check-portfolio  # 試験ファイルを足したら。組み立てずに見る
```

`flake.nix` も整形と lint の対象。 `nix fmt` と `statix` と `deadnix` を CI が強制する。
`systems` を足したら `bunAssets` と `fslcAssets` にも足す——忘れると評価が落ちる。

**レビューに入る前に、変更が触れた契約を出す。** 検査ではなく、読む前の準備。

```bash
cargo xtask touched            # main との差分が引いている ID を、本文ごと
```

要件なら条文と確信度、判断なら選んだ案と覆る条件が出る。 引用の無い変更ファイルは
別に並ぶ——そこは機械では対応が出ないので、読んで決める。詳細は `verify-koeru` skill。

**トップレベルだけ clone し、`nix develop` に入ってから submodule を取る。**
`git-lfs` は devShell が供給する。`--recurse-submodules` を付けて clone すると、
`git-lfs` が無い環境では途中で死ぬ。手順は `setup-koeru` skill。

書いていない OS 向けの組み立ても手元で通す。
音声のバックエンドは macOS しか無く、他 OS では `backend/unsupported.rs` が選ばれる。
見ないと、アプリが組み立たないことに CI で初めて気づく。**一度やった。**

```bash
F='--cfg koeru_force_unsupported_backend'
RUSTFLAGS="$F" cargo clippy --workspace --all-targets --all-features -- -D warnings
RUSTFLAGS="$F" RUSTDOCFLAGS="$F" cargo test --workspace --all-features
```

`RUSTDOCFLAGS` を忘れない。 `RUSTFLAGS` は rustdoc に届かないので、
doctest だけが違う設定でコンパイルされ、存在しないはずの差分で落ちる。

アライメントと合成は実音声で見る。 合成音の試験は構造しか見ておらず、
位置が全部ずれていても1つも落ちない（`EVID-Q7BSV7`）。手順は `verify-koeru`。

WebView 側、アプリの起動、仕様側（`fslc` / `cargo xtask`）も `verify-koeru` にある。

## 実装で押さえておくこと

- 実装は Rust + Tauri。 単一のネイティブアプリ、PC 前提。処理はローカル完結で、声をサーバへ送らない
- 音声 I/O は各 OS の API を直接叩く（`DEC-8AYKHJ`）。必要なのは OS 側の音声加工を無効化する経路（排他モード、または共有モード＋ RAW ストリーム要求）へ到達できることで、`cpal` はそのどちらにも降りられない。抽象レイヤも採らない。 REQ-BS19BB、REQ-YJTNG5、REQ-ZW74EH、REQ-6TJV2S、REQ-8CAXSF が要求する制御をどの抽象も出さず、省けるのはデバイス列挙とコールバックの配管だけだった。束ねるのは windows-rs / coreaudio-rs / pipewire-rs
- アライナは MFA の日本語音響モデルを Kaldi 経由で叩く（`DEC-5G2CEN`）。Python は要らない。 OpenFst も引かない——`OPENFST_VER=10800` を定義し、`hmm/transition-model.h` が引く `fst/fst-decl.h` に空スタブを置けば、推論に要る8モジュールは通る（`EVID-Q7BSV7`）
- **MFA のモデルは 16kHz 前提。** KOERU のマスターは 44100 Hz なので、アライメントの入口でダウンサンプルが要る。**特徴は LDA+MLLT の 40 次で、`meta.json` の `uses_splices` / `uses_deltas` は当てにならない**（バイナリを読んで確かめた）
- MFCC の dither は 0 にしてある。 `meta.json` は 1 だが、乱数を足すので `REQ-75FAYQ` の「ビット単位で同一」と両立しない。戻さないこと
- MFA の topology は音素の飛び越しを許す。 `k` も `a` も3状態だが `HmmTopology::MinLength` は 1。「状態数＝最短の継続長」ではない（`EVID-Q7BSV7`）
- **1パス目は `final.alimdl`（話者非依存）。** `final.mdl` は SAT で fMLLR 済みの特徴を前提にしており、素の特徴に当てると尤度が歪む。**踏んだ**
- `ComputeFmllrDiagGmm` は使えない。 ヘッダに宣言があるだけで Kaldi に定義が無く、リンクで初めて分かる。実際の口は `FmllrDiagGmmAccs::Update`
- **`koeru-align` にも「書いていない OS」の席がある**（`src/mfa/unsupported.rs`）。**trait を足したら両方に実装すること。踏んだ**
- **入出力を持たない規則は `koeru-model` に足す**（`DEC-PN82FW`）。**移行中。** `koeru-core` の `alias` / `reclist` / `song` などは `koeru-model` の再輸出で、既存の `koeru_core::…` の経路を通すためだけに残っている。依存とソースの純度は `crates/koeru-model/tests/purity.rs` が見る
- **外部形式の構文と符号化は `koeru-formats` に足す**（`DEC-PN82FW`）。受け取るのはバイト列と文字列で、ファイルは呼び出し側が読む。**移行中。** `koeru_core::text` / `koeru_core::frq` / `koeru_align::ini` は再輸出で、ファイルに触る口（名前の NFC 化、`.frq` の書き込み）だけが元に残っている。**取り込んだ `oto.ini` は `oto_ini::Document` で持ち、編集していない行を文字列から作り直さない**（`REQ-HAKV06`）——CP932 は同じ字に2つの符号を持つ（NEC 特殊文字の `≒` など）ので、読んで書き直すと字は同じでもバイトが変わる
- **エイリアスを新しい鍵にしない**（`DEC-TCD2G5`）。録る対象は `koeru_model::target` の構造の鍵で持ち、同値は `Catalog` が決める。**移行中**は台帳が（音高, 綴り）で持っている。綴りの持ち主の決め方は `koeru_model::selection` が持ち、台帳は事実を読んで渡すだけ
- 合成は WORLD ベース。 ニューラルボコーダへの置き換えは採らない（「あなたの声そのもの」が「生成された声」に変わるため）
- フロントは shadcn に依存しない。 レジストリからコードを写すだけで、実体は自前実装になる（`DEC-1ASN8V`）
- 部品へ注入してよいクラスは lint の contract が決める（`shadcn/no-restyle`、`vite.config.ts`）。型で言えるのは「受け取るか否か」までで、「幅は良いが高さは駄目」が書けない。畳むのは外から来たものと突き合わせる1箇所だけ——`~/lib/tv` の `cn`。`tv` は畳まない入口（`tailwind-variants/lite`）から取る。詳細は `react-conventions` skill
- consumer への契約の正本は canonical SDL で、Rust の型から生成しない（`DEC-NWRM7M`）。Rust の実装は `koeru-graphql` に領域ごとのファイルで足し、まだ実装していない欄は `pending.txt` が並べる（`DEC-TNRJ1G`）。Tauri の運び口は、実行の `graphql_execute` と、購読の `graphql_subscribe` / `graphql_ack` / `graphql_unsubscribe` だけで、領域が増えても変わらない。**移行中。** まだ移していない操作は [移行の表](meta/specs/application/README.md) が並べていて、画面はそれを tauri-specta の生成物 `ui/src/lib/bindings.gen.ts` で呼ぶ（手で直さない）。**新しい操作を tauri-specta に足さない**。刷新の例外で足したコマンドは、GraphQL へ移すまで残る。刷新でまだ終わっていない画面とデータのつなぎは、リアーキテクトとデザインシステムを終えてから書く（`DEC-R9D5SA`）
- 画面の読みは、部品の近くの fragment と経路の operation で宣言し、結果の寿命は TanStack Query が持つ（`DEC-582HQC`）。読みは `useSuspenseQuery`、押して初めて走るものは `useMutation`。待ちは `Suspense`、失敗は `RouteError` と `ErrorBoundary`。**移行中**は `ui/src/lib/queries.ts` の取得口と `ledgerKey` の無効化が残る。**`open_project` を読みの寿命に隠さない**——あれは収録セッションを始め直すので（`REQ-RJ3JMN`）、テイクのたびに呼ぶと録音の途中でセッションが切り替わる
- 画面へ流し続けるものは GraphQL Subscription にする。用途ごとの Channel を契約にしない（`DEC-RM0QCP`）。**移行中**は波形の Channel が1本残る。新しく足さない。`invoke` で引きに行かせない——応答の順序が保証されず、波形が巻き戻る。流し続けるものはアプリの状態ロックの外から読む（テイク確定中は数秒握られる）
- 収録画面の状態機械は `ui/src/lib/use-recorder.ts` が持つ。画面は組み立てだけ。二重確定を避ける札（`REQ-F5HF3B`）と連続収録のループは描画と別の寿命で回るので、`useRef` で持つ——state にすると押すたびに描き直す
- `Card` の見出しの段は入れ子の深さが決める。段を props で渡さない。渡すと、部品を移したときに数え直しを忘れて `h2` の中に `h2` が入る
- 色は役割の名前で引く（`bg-surface-1`、`text-2`）。値は `crates/koeru-app/ui/src/styles/globals.css` の役割のトークンにだけ置き、部品に hex を書かない（`DEC-W0WJQA`）。`slate-*` / `red-*` は移行の別名で、新しく使わない。検査は実ブラウザの axe で、字と面の組み合わせの網羅は `crates/koeru-app/ui/src/styles/palette.story.tsx` が並べたものだけ（`DEC-0YHGND`）
- リングの位置は総数で持つ。剰余で持たない（`DEC-4D16GJ`）。剰余で持つと容量が2の冪のときにしか合わず、環をまたぐたびに古い音を読み直す。リングの試験を2の冪の容量だけで書かない
- **マスターは常に 44100 Hz。** キャプチャはネイティブレートで受け、**pump が1回だけ変換する**（`REQ-GV2THK`、`DEC-XW9FX7`）。**そこから下流へレートを持ち回さない。**`write_distribution` はヘッダに 44100 と書くだけでサンプルを変換しないので、**マスターが 44100 でないまま配ると、44100 と名乗る別のレートの音になる**（踏んだ）
- **周波数表は素材ファイル全体を `.frq` の格子（hop=256）で渡す。切り出さない**（`DEC-5RXFBS`）。oto での切り出しと 5ms 格子への載せ替えは合成器がする。**切り出し済みのつもりで渡すと、offset 手前の無声フレームが発声の先頭に当たり、声が雑音になって音高も乗らない**（踏んだ）
- **`koeru-synth` の `RenderRequest.tone` は「鳴らしたい音高」。収録音高ではない。** ここに収録音高を渡すと、どの音高を選んでも同じ高さで鳴る（**踏んだ**）
- FSL の `const` を写す前に、契約か仮定かを見る。 `ASSUME-` で始まる前置きが「検証用に有限へ閉じる」と言っているものは製品の規則ではない（`MAX_TAKES` を写して、3テイクで収録が止まった。`DEC-7K3K46`）
- 未決の論点は `meta/knowledge/questions/` が正本。 メモリ予算に触るものは実装着手前に数値を積み直す。どれがリリースを塞いでいるかは `cargo xtask check-profile <ID>` が出す
- FSL 化してあるのは縦切り1本だけ（録音 → テイク確定 → 完成 → 非公開のまま終了 → ZIP 書き出し）。技術要件を一度に FSL へ移さないこと。形式化できない文章まで入れると、FSL が新しい巨大文書になる
- `fslc` はバージョンと SHA-256 で固定している（`flake.nix`）。**hash を手で書き換えない。** `.github/scripts/update-hashes.sh` が上流の公開 digest から作り直し、`nix-hash-fix` ワークフローが PR の中で当てる（`DEC-EPMMM5`）。major は PR にならず Dependency Dashboard に載る。FSL 内部の crate を直接 import せず、CLI の JSON 出力だけに依存する

## 注意

`.claude/skills/` の symlink は、Windows で `core.symlinks` が無効だとパス文字列のプレーンファイルとして展開される。その場合は `.agents/skills/` 側を直接参照すること。
