# 判断記録の索引

`schema = 'decision'` のファイルの一覧。この索引は手で書かない。
`cargo xtask index-decisions` が `meta/knowledge/decisions/*.toml` から作る。
中身を直すのは各 TOML 側で、索引は作り直す。

読み方と規律は [../../README.md](../../README.md)。置き換えの関係（`supersedes` /
`superseded_by` / `status = 'superseded'`）は `cargo xtask check-meta` が双方向で検査する。

| ID | 何についての判断か | 決めたこと | 状態 |
|---|---|---|---|
| [DEC-0578FF](DEC-0578FF.toml) | 曲のキーを誰が決めるか | 自動移調をやめる。キーは本人が決め、KOERU は勧めるだけにする | accepted |
| [DEC-06T0NC](DEC-06T0NC.toml) | 画面で色相を持ってよいもの | 押せるものの塗りとフォーカス環を無彩色へ移す。cyan と jade を画面から外す | accepted |
| [DEC-07PYTX](DEC-07PYTX.toml) | ライセンス | ライセンスを AGPL-3.0-or-later にする | accepted |
| [DEC-09Y1PE](DEC-09Y1PE.toml) | ファイル名 | 書き出すファイル名は ASCII 固定とし、読み込みは日本語にも対応する | accepted |
| [DEC-0TX566](DEC-0TX566.toml) | 目標値が想定する規模 | 代表プロジェクトを「連続音、1行8モーラ、拡張セット、3音階」の1つにし、残りの規模は計算で出す | accepted |
| [DEC-0XVAY6](DEC-0XVAY6.toml) | ガイドのテンポ | ガイドのテンポは音源ごとに 60〜180 BPM・5 刻みの整数で持ち、既定は 120。 変えたら収録セッションを切り、テイクのテンポはそのセッションの記録が持つ | accepted |
| [DEC-0YHGND](DEC-0YHGND.toml) | アクセシビリティの自動検査 | Storybook の story を検査範囲にし、axe を実ブラウザで当てる。自前の配色検査は廃止する | accepted |
| [DEC-13QKR2](DEC-13QKR2.toml) | プロジェクトの実体 | プロジェクトを UUID 名のディレクトリにし、人間可読な manifest を平文で添える | accepted |
| [DEC-1ASN8V](DEC-1ASN8V.toml) | フロントの枠組み | React + TanStack Start（SPA）+ Tailwind + Radix。shadcn は写す先であって依存先ではない | accepted |
| [DEC-1GBD8D](DEC-1GBD8D.toml) | 収録画面の入力の見せ方 | 収録画面から入力レベルの現在値と割れた回数の表示を外し、入力は中央の波形の欄だけで見せる | accepted |
| [DEC-1NYC76](DEC-1NYC76.toml) | メモ化の置き場所 | React Compiler を通す。手でメモ化しない | accepted |
| [DEC-1PBZ93](DEC-1PBZ93.toml) | 曲先行の録音リスト | 選んだノート群から録音リストを詰め直す。部分集合に限らない | accepted |
| [DEC-1TTK13](DEC-1TTK13.toml) | 辞書の同梱 | 歌詞の g2p を M2 から外す。UST は仮名を持っているので、主経路は g2p 無しで通る | superseded |
| [DEC-281C1R](DEC-281C1R.toml) | 退避経路の段数 | アライメントの退避経路を持たない。MFA が無ければ自動原音設定を行わない | accepted |
| [DEC-2AQBPY](DEC-2AQBPY.toml) | 対象 | まず UTAU エコシステムを対象とし、ニューラル音源データセット系は初期サポート外 | accepted |
| [DEC-2DTTZE](DEC-2DTTZE.toml) | ライセンス不明・非商用 | ライセンス不明または非商用限定の部品は採らない | accepted |
| [DEC-2Q60RX](DEC-2Q60RX.toml) | 壊れないと約束できる置き場所 | 耐障害を約束するのは内蔵ドライブのファイルシステムに限り、Windows ではライブラリを Local の app data へ置く | accepted |
| [DEC-2SV5BE](DEC-2SV5BE.toml) | 生成できる条文であること | 連続音・CVVC の条文の数と制約を、導出結果とグラフの性質に合わせる | accepted |
| [DEC-2XANVN](DEC-2XANVN.toml) | 録音条件 | 録音条件は、ある程度の品質のマイクと通常の声量を前提にする | accepted |
| [DEC-2Y18YQ](DEC-2Y18YQ.toml) | 記録の消し方 | 記録は種類を問わず消してよい。 消す PR で、その ID の引用も全部直す | accepted |
| [DEC-32RA06](DEC-32RA06.toml) | 移行で推し量らない | 行の並びから録る対象へ写せないエントリがあれば、移行を止めて元の台帳と控えを残し、そのプロジェクトは開かない | accepted |
| [DEC-34S7W5](DEC-34S7W5.toml) | phonemizer の差し替え | phonemizer の差し替えを presamp.ini に置き、音素の時間位置は KOERU の規約に残す | accepted |
| [DEC-3A2BDH](DEC-3A2BDH.toml) | 画面へ流し続けるものの経路 | 流し続けるものは Channel で送る。画面から引きに行かせない | superseded |
| [DEC-3E0Q1W](DEC-3E0Q1W.toml) |  | CMP（部品の台帳）は DEC と EVID だけに分解し、部品の inventory は作らない | accepted |
| [DEC-3P3WKK](DEC-3P3WKK.toml) | 進捗と課題曲 | カバレッジと歌える曲を常時両方見せ、曲は入口としてだけ使う | accepted |
| [DEC-3Q4MW2](DEC-3Q4MW2.toml) | 仕様と実装のずれを見つける場所 | 仕様から試験を生成し、同じアダプタを cargo test と fslc drive の両方に載せる。生成器は fsl-testgen のプラグインとして Rust で持つ | accepted |
| [DEC-4D16GJ](DEC-4D16GJ.toml) | リングバッファの位置の持ち方 | リングの位置は総数で持つ。剰余で持たない | accepted |
| [DEC-4GF36N](DEC-4GF36N.toml) | 刷新の表層を、色の段の規律の上に載せる | 刷新の表層は P6 の役割を Radix の段へ写す。 主ボタンだけ声の色で塗り、本人が選んだイメージカラーが声の色に勝つ。 立ち絵には手を入れない | superseded |
| [DEC-4T4ESC](DEC-4T4ESC.toml) | resampler | UTAU 互換 resampler を WORLD の上に自前で書く | accepted |
| [DEC-4X2A9Q](DEC-4X2A9Q.toml) | GraphQL の実装と検査の道具 | GraphQL は async-graphql で process 内で実行し、apollo-compiler で SDL と operation を検査し、画面の型は graphql-codegen の client-preset で作る | accepted |
| [DEC-52CEVG](DEC-52CEVG.toml) | 配布 | 配布は直接ダウンロードを主経路とし、Microsoft Store を取らない | accepted |
| [DEC-582HQC](DEC-582HQC.toml) | 読みの取り回し | 画面が読むものは部品の近くの fragment で宣言し、経路が1つの operation に束ねる。結果の寿命は TanStack Query が持つ | accepted |
| [DEC-59N7NF](DEC-59N7NF.toml) | 発表資料の置き場所と道具 | 発表資料は dek で作り、リポジトリ直下の talks/ に置く。dek は npm の版で固定し、書き出した HTML と PDF をコミットする。公開はしない | accepted |
| [DEC-5G2CEN](DEC-5G2CEN.toml) | 強制アライメントの一次経路 | MFA 日本語音響モデルを同梱し、Kaldi を Rust から直接叩く。上流コーパスの条件は判断で通す | accepted |
| [DEC-5RKQW3](DEC-5RKQW3.toml) | モデルの同梱方法 | MFA のモデルは HuggingFace の submodule のまま、v3.4.3 を同梱する。制限つきの学習コーパスは承知で通す | accepted |
| [DEC-5RXFBS](DEC-5RXFBS.toml) | 周波数表の呼び出し規約 | 周波数表はファイル全体・.frq の格子で渡し、切り出しは合成器がする | accepted |
| [DEC-5S5M91](DEC-5S5M91.toml) |  | 正本の置き場所は meta/ の下の knowledge・specs・verification に分け、移すのは D08 | accepted |
| [DEC-5X407T](DEC-5X407T.toml) | 1ファイルに入るモーラ数 | 単独音も1ファイルに複数モーラが入る。oto はモーラごとに持つ | accepted |
| [DEC-60V7MK](DEC-60V7MK.toml) | 検査が通ったことの意味 | テストは危険ごとに最も安い検出点を選び、必須の suite は meta に登録して実行した件数で判定する。前提を欠いたら黙って return しない | accepted |
| [DEC-62TMP8](DEC-62TMP8.toml) | データ | 処理はローカル完結とし、声をサーバへ送らない | accepted |
| [DEC-7E2BE7](DEC-7E2BE7.toml) | 出力は同時に1つ、デバイス消失は検知して状態を保つだけ | 再生を単一の出力枠へ集約し、選択済みデバイスの消失を検知して進行中テイクを破棄する。復帰は同一識別子のときだけ、本人の操作を待たずに再オープンする | accepted |
| [DEC-7G0YDM](DEC-7G0YDM.toml) | レビュー基盤 | ReviewGraphen は今は採らない。設計を読む対象として残す | accepted |
| [DEC-7GMPAZ](DEC-7GMPAZ.toml) | 残り時間の出どころ | 所要時間を実測で推定しない。固定の見積もり1本にし、残りは件数と併記する | accepted |
| [DEC-7K3K46](DEC-7K3K46.toml) | FSL の有界化を写さない | 検証用の有界化（MAX_TAKES）は写さない。テイク数に上限は無い | accepted |
| [DEC-7RA3B1](DEC-7RA3B1.toml) | 下位方式への移行 | 下位方式の書き出しから素材の由来を落とす。声質の推測材料も置かない | accepted |
| [DEC-7VG621](DEC-7VG621.toml) | アーカイブの形 | UAR を ZIP と併せて出す | accepted |
| [DEC-7XBXT1](DEC-7XBXT1.toml) | WORLD の取り込み方 | WORLD の C++ をリポジトリへ同梱し、cc でビルドする | superseded |
| [DEC-83ZKM3](DEC-83ZKM3.toml) | 所要時間の根拠 | 行読み上げの所要時間を 1行 12.0 秒で確定し、実測は残り時間の側だけに効かせる | accepted |
| [DEC-88MWYJ](DEC-88MWYJ.toml) | 同梱する日本語書体 | Noto Sans JP を1本だけ同梱する。カバレッジを個性より優先し、サブセット化しない | accepted |
| [DEC-8AYKHJ](DEC-8AYKHJ.toml) | 音声 I/O | 音声 I/O は各 OS の API を直接叩く。抽象レイヤを挟まない | accepted |
| [DEC-8KVDY9](DEC-8KVDY9.toml) | 単独音の境界検出 | 単独音も Julius を一次経路とし、いまのヒューリスティックは退避に置く | superseded |
| [DEC-8V7GYR](DEC-8V7GYR.toml) | ライセンスの示し方 | ファイル単位の SPDX ヘッダは置かない。示すのは LICENSE と Cargo.toml だけ | accepted |
| [DEC-8ZMQVV](DEC-8ZMQVV.toml) | 発表資料の置き場所と道具 | 発表資料は dek で作り、リポジトリ直下の talks/ に置く。dek は commit で固定し、書き出した HTML と PDF をコミットする。公開はしない | superseded |
| [DEC-91E294](DEC-91E294.toml) | 画面と Rust の型の一致 | tauri-specta で画面の型と呼び出し口を Rust から生成する。rspc は採らない | superseded |
| [DEC-99N2X1](DEC-99N2X1.toml) | 綴りの表の固定 | presamp.ini はプロジェクトを作るときに選ばせて固定し、あとからの書き換えは戻して別名で残す | accepted |
| [DEC-9A08DR](DEC-9A08DR.toml) | 試唱の流し込みと解析の lane の分け方 | 試唱の流し込みは JobRuntime の専用の lane（試唱）で回し、lane は前景・試唱・背景の3本にする | accepted |
| [DEC-9RGPBB](DEC-9RGPBB.toml) | 録音の観測をどこまで出すか | 機材と設定の不備も指摘しない。観測をフラットに報告するだけにする | accepted |
| [DEC-9TNYZ4](DEC-9TNYZ4.toml) | クラス名の組み立て | tailwind-variants を variants にだけ使う。tailwind-merge は使わず、className を props で受けない | superseded |
| [DEC-9VVVG0](DEC-9VVVG0.toml) | 多音階の解決順 | 多音階ではノートごとに使える収録音高の中で解き、同じ高さの中の代用を下の高さより先に試す | accepted |
| [DEC-A57FF2](DEC-A57FF2.toml) | USTX の取り込み | USTX は yaml_serde で読む。YAML パーサを自前で書かない | accepted |
| [DEC-A8ZMX9](DEC-A8ZMX9.toml) | 試唱と書き出しが同じ素材を、用途の違いを明示して選ぶ | 素材の解決は、用途（UseContext）を受ける1つの resolver が持つ | accepted |
| [DEC-AA2QMS](DEC-AA2QMS.toml) | CVVC の候補順 | CVVC の候補順にも直前の音符を見せる | accepted |
| [DEC-AAE1TA](DEC-AAE1TA.toml) | 方式変換 | 方式変換は上位から下位への書き出しだけを見込み、逆は採らない | accepted |
| [DEC-AMNQ23](DEC-AMNQ23.toml) |  | まだ実装していない要件は、要件の側に理由つきで「未実装」と書く | accepted |
| [DEC-AWC03S](DEC-AWC03S.toml) | 録音品質の判定 | 確認画面では、通常モードでも低確信度の理由を用語なしの言葉で出す | accepted |
| [DEC-AWGSF7](DEC-AWGSF7.toml) | 中核体験 | 録音の途中でも自分の声で歌を聴けることを中核体験に置く | accepted |
| [DEC-AZN4T6](DEC-AZN4T6.toml) | クラス名の畳み | 畳むのは外から来たものとの突き合わせ1箇所だけ。`tv` は畳まない入口から取り、`cn` で後勝ちにする | accepted |
| [DEC-B8NSBS](DEC-B8NSBS.toml) | 画面遷移の持ち場 | 画面遷移は Motion の AnimateView が持ち、CSS には root の抑止だけ残す | accepted |
| [DEC-BB77KC](DEC-BB77KC.toml) | 背後の計算の実行域と、結果の受理 | 解析は同じプロセスの作業スレッドで走らせ、計算する口は差し替えられるようにする。結果の公開は JobRuntime の表の下で線形化し、台帳へ書くのは呼び出し側だけにする | accepted |
| [DEC-BGMMZ0](DEC-BGMMZ0.toml) | 曲の取り込みの原文と冪等 | 取り込んだ曲は原文のバイト列を project の台帳に残し、OperationId で冪等にする | accepted |
| [DEC-BNKG6C](DEC-BNKG6C.toml) | 端末内のログ | 端末内のログは OS のログの置き場所に JSON Lines で置き、14 日か 10 MiB で古い順に捨てる。 panic は場所だけを残す | accepted |
| [DEC-BSXC76](DEC-BSXC76.toml) | 画面が成立する窓の範囲 | 3列に下限を持たせて 1200px で段を切る。マイクの選択は Rust が持つ | accepted |
| [DEC-CDV0V8](DEC-CDV0V8.toml) | プロジェクトの台帳の置き場所 | プロジェクトの台帳は同梱した SQLite に置き、diesel で読み書きする | accepted |
| [DEC-CE4M4H](DEC-CE4M4H.toml) | 退避経路の段数 | Julius の実装は M5 へ送る。M3 の退避は segment.rs 1段にする | superseded |
| [DEC-CYMSR8](DEC-CYMSR8.toml) | F0 推定の同梱 | M2 では Harvest のまま進む。SwiftF0 は実測で差が聞こえてから入れる | accepted |
| [DEC-D5XY1C](DEC-D5XY1C.toml) | 孤児がどの録音か分かる | 録音を始める前に「この行をこの条件で録る」を台帳に1行残す段を足す。テイクの行は今までどおり WAV を確定してから | accepted |
| [DEC-DC5MGR](DEC-DC5MGR.toml) | 完成の関門 | 完成の条件を先に満たさせる。名前は必須にし、あとから変えられるようにする | accepted |
| [DEC-DC70XC](DEC-DC70XC.toml) | 商用購入が前提の基盤 | 商用ライセンス購入が前提の GUI・音声フレームワークは採らない | accepted |
| [DEC-DE1SN0](DEC-DE1SN0.toml) | イメージカラーの持ち方 | イメージカラーは音源の台帳に1つの値で持ち、選んでいなければ空。 選んでいる色をもう一度押すと空へ戻す | accepted |
| [DEC-DEH9HF](DEC-DEH9HF.toml) | 画面の刷新で足す操作の運び方 | 刷新のあいだは、新しい操作を SDL に先に書き、運ぶのは tauri-specta にする。リアーキテクトは T09 以降を止める | superseded |
| [DEC-DYYYE9](DEC-DYYYE9.toml) | 形態 | 実装スタックを Rust + Tauri にする | accepted |
| [DEC-E24D4Q](DEC-E24D4Q.toml) | 学習済みモデルの許諾 | 配布モデルの再配布許諾が確認できない部品は採らない | accepted |
| [DEC-E6HE5K](DEC-E6HE5K.toml) | 予算行の担当 | 予算の空行に担当領域と目標値を入れ、絶対値が置けないものはアクセスパターンで縛る | accepted |
| [DEC-E9JE7J](DEC-E9JE7J.toml) | JavaScript の実行系 | Node を道具に含めない。bun が node を兼ね、bunfig.toml の run.bun で常にそうさせる | accepted |
| [DEC-EKA8R0](DEC-EKA8R0.toml) | 退避経路の段数 | Julius は採らない。退避は segment.rs の1段に確定し、多モーラ方式では MFA を必須にする | accepted |
| [DEC-EP3G20](DEC-EP3G20.toml) | 描画面 | 描画は Canvas 2D と WebGL2 に置く。WebGPU（vgpu）は採らない | accepted |
| [DEC-EPMMM5](DEC-EPMMM5.toml) | 開発環境の調達 | 開発ツールは Nix の devShell で揃える。Nix を第一級の前提開発環境とする | accepted |
| [DEC-EW4BS8](DEC-EW4BS8.toml) | アライナの音響モデル | Julius セグメンテーションキットの .binhmm を、判断で通す | accepted |
| [DEC-F4THVT](DEC-F4THVT.toml) | 失敗の分類と伝え方 | 失敗は「呼び出し側の次の手」と「確定したかどうか」で分類する。予期できる結果は失敗にせず、失敗の記録は持ち主が1回だけ型で出す | accepted |
| [DEC-FBV5BE](DEC-FBV5BE.toml) |  | CI は macOS を1枠に畳み、書いていない OS の席は macOS では組み立てだけを見る。 Rust のキャッシュは main だけが保存し、警告は build.warnings で落とす | accepted |
| [DEC-FDA2XB](DEC-FDA2XB.toml) | legacy の meta を target の意味で読むときに、機械で意味を推測しないこと | Design System の ontology は D00 が登録し、legacy の meta は無損失に target の意味で読む。決まっていなかった写し方 12 件をここで決める | accepted |
| [DEC-FKB574](DEC-FKB574.toml) | 読みの取り回し | Rust からの読みは TanStack Query に載せ、Suspense と ErrorBoundary で受ける | superseded |
| [DEC-FXD3A4](DEC-FXD3A4.toml) | エントリ名の符号化 | エントリ名を ASCII に固定し、EFS フラグを立てない | accepted |
| [DEC-GAY6PX](DEC-GAY6PX.toml) | 文字符号化 | CP932 は encoding_rs を採る。個人アカウントだが実質の保守主体は Mozilla | accepted |
| [DEC-GR0QPN](DEC-GR0QPN.toml) |  | D08 の切り替えは xtask の準備を先に並行で進め、repo 全体の書き換えは止める期間を取って行う。D08 に持ち越していた写し方をここで決める | accepted |
| [DEC-H0JJVA](DEC-H0JJVA.toml) | F0 推定 | SwiftF0 を採用する。重みは MIT で明示されており、著者の表示を額面どおり受け取る | accepted |
| [DEC-H0P98J](DEC-H0P98J.toml) | 完成 | 完成状態と手渡し状態を直交させる | accepted |
| [DEC-H54VHF](DEC-H54VHF.toml) | 到達水準の判定時期 | M3 では評価ハーネスを持たない。到達水準の判定は M6 へ回す | accepted |
| [DEC-HD1KK2](DEC-HD1KK2.toml) | 出力の経路 | 出力は tracing に一本化し、println! / eprintln! / dbg! を使わない | accepted |
| [DEC-HG48ZN](DEC-HG48ZN.toml) | 固定した値と外で直した値の優先 | 固定した値を残す。 外で直した値は、固定していない値にだけ取り込む | accepted |
| [DEC-HJJJT1](DEC-HJJJT1.toml) | クラッシュ復帰 | テイクの永続化を、ファイル確定が DB コミットに先行する順序で行う | accepted |
| [DEC-HSA9RB](DEC-HSA9RB.toml) | 録音品質の判定 | 録音品質の判定は確認時に行い、録り直しの提案までに留める | superseded |
| [DEC-J1C7RV](DEC-J1C7RV.toml) | 方式と収録音高の分け方 | 収録音高をプリセットから外し、本数も音高も本人に選ばせる | accepted |
| [DEC-J1GMM7](DEC-J1GMM7.toml) | 版と投影が構造的にずれないこと | 台帳から導ける投影は読みセッションの中でスナップショットから遅延に組み直す。台帳の単一の書き手は koeru-runtime の ProjectRuntime へ置き、貸与そのものを世代とする | accepted |
| [DEC-J3YHF1](DEC-J3YHF1.toml) | 収録単位の数 | 収録単位の数を presamp からの導出結果に合わせ、141/168 という数字を捨てる | accepted |
| [DEC-J9MZ3Z](DEC-J9MZ3Z.toml) | ローカル完結と単一実装 | ローカル完結・単一実装の方針に反する部品は採らない | accepted |
| [DEC-JMD3DT](DEC-JMD3DT.toml) | 既存ツールの参照方法 | コピーレフトの既存ツールは、公開された機能的事実からのみ互換基準を定める | accepted |
| [DEC-K43D4C](DEC-K43D4C.toml) |  | 強制アライメントは Julius セグメンテーションキットを一次経路にする | accepted |
| [DEC-KQJG7M](DEC-KQJG7M.toml) | 確認の上限 | 確認待ちの上限を件数ではなく合計所要時間で切り、通常モードは合計5分とする | accepted |
| [DEC-KRY7CZ](DEC-KRY7CZ.toml) | OpenUtau との関係 | OpenUtau のコードは取り込まず、仕様として参照し、互換は CI で検証する | accepted |
| [DEC-M2SG2E](DEC-M2SG2E.toml) | 画面の骨格 | 面を工程で切らず、オブジェクトで切る。詳細の主語はテイク、音高は第一級の軸 | accepted |
| [DEC-M49HDJ](DEC-M49HDJ.toml) | モデルの同梱方法 | MFA のモデルを HuggingFace の submodule で同梱し、v3.3.0 へ上げる | superseded |
| [DEC-M4E052](DEC-M4E052.toml) | コピーレフトと代替 | コピーレフトの部品は、同等の代替があるなら代替を採る | accepted |
| [DEC-MDKZM5](DEC-MDKZM5.toml) | 周波数表 | `.frq` は録音時に作る | accepted |
| [DEC-N1VRYK](DEC-N1VRYK.toml) | 版はトリガーが進め、読みは別接続のスナップショットで固定する | project の版は全表への AFTER トリガーが進め、比較は等値だけに限る。coherent read は書き手とは別の読み取り専用接続が WAL の読み取りトランザクションを開いて取る | accepted |
| [DEC-N41WVV](DEC-N41WVV.toml) | 前処理 | 録音直後のオフライン前処理を、試唱と配布に同じく適用する | accepted |
| [DEC-NNB894](DEC-NNB894.toml) | 手渡し | 手渡しは配布パッケージの生成までとし、配布の場や発見機能は持たない | accepted |
| [DEC-NWRM7M](DEC-NWRM7M.toml) | 画面と Rust の契約の正本 | consumer への契約は meta/specs/application/schema/ の SDL（領域ごとのファイル）を正本にし、process 内で実行する。Rust の型から契約を生成しない | accepted |
| [DEC-NZY5W7](DEC-NZY5W7.toml) | C / C++ の調達 | C / C++ は submodule で調達する。WORLD の同梱も submodule へ移す | accepted |
| [DEC-P21MMF](DEC-P21MMF.toml) | 入力レベルの見せ方 | 入力レベルから区分ごと外す。行 ID は画面のどこにも出さない | accepted |
| [DEC-P4KK0K](DEC-P4KK0K.toml) | 原音設定エントリの同一性 | 原音設定エントリの同一性を（収録音高, 綴り）にし、同じ音高の中で綴りの持ち主を1行に決める | superseded |
| [DEC-PCJCM7](DEC-PCJCM7.toml) | スコープ外 | 録音品質のリアルタイム判定・プロトタイプ検証フェーズ・UI の多言語対応をスコープ外にする | accepted |
| [DEC-PN82FW](DEC-PN82FW.toml) | アーキテクチャの境界 | 意味を決める所と確定する所を分け、寿命ごとの実行域に載せる | accepted |
| [DEC-PRV3ME](DEC-PRV3ME.toml) | デザインシステムの規則の検査 | デザインシステムの規則は `@shadcn/lint` を oxlint から呼んで見る。`components.json` を置く | accepted |
| [DEC-PS2W9Z](DEC-PS2W9Z.toml) | アクセシビリティ | アクセシビリティを既定要件とする | accepted |
| [DEC-Q3ZEZM](DEC-Q3ZEZM.toml) | 原音設定の置き場所 | koeru-align を作って原音設定を集約し、アライナは trait で切る | accepted |
| [DEC-Q5WJYJ](DEC-Q5WJYJ.toml) | 音階の範囲 | 音階の範囲は MIDI の標準と同じ 0〜127（C-1〜G9）にし、prefix.map も 128 行で書き出す | accepted |
| [DEC-Q7WQHM](DEC-Q7WQHM.toml) | 方式選択 | 方式は最初に選ばせ、選択肢は「手作業が必要かどうか」を主軸に見せる | accepted |
| [DEC-Q9VX1S](DEC-Q9VX1S.toml) | GitHub の経緯と、意味の記録の分け目 | 経緯は Issue と PR に残して meta へは結果だけを写す。 決まりの値は design/policy.toml に置き、check-meta が当てる | accepted |
| [DEC-QBZSZ2](DEC-QBZSZ2.toml) | 音源の一覧が持つ情報 | 一覧にも到達度を出す。音源ごとに台帳を開いて、環と色と数を作る | accepted |
| [DEC-QM0QGJ](DEC-QM0QGJ.toml) | 配布形態との両立 | 署名配布と両立しない動的リンク前提の部品は、実行時 dlopen 経由でのみ到達する | accepted |
| [DEC-R8YA6P](DEC-R8YA6P.toml) |  | Linux は Flatpak の1形態で配布する | accepted |
| [DEC-R9D5SA](DEC-R9D5SA.toml) | 画面とデータのつなぎと、リアーキテクトの順番 | リアーキテクトとデザインシステムを先に終え、画面とデータのつなぎは後にする | accepted |
| [DEC-RJB979](DEC-RJB979.toml) | 外部エンジン | 既定は同梱コア。本人がローカルに持つ resampler を指して使えるようにする | accepted |
| [DEC-RM0QCP](DEC-RM0QCP.toml) | 画面へ流し続けるものの経路 | 画面へ流し続けるものは GraphQL Subscription にする。用途ごとの Channel を契約にしない | accepted |
| [DEC-RQXXA9](DEC-RQXXA9.toml) | 録り直しで残す固定値 | 録り直したテイクへは、固定した値を発声の始まりに合わせて写す。揃えられないときは絶対位置のまま写して確認へ戻す | accepted |
| [DEC-S4WCKF](DEC-S4WCKF.toml) | 配布名 | 配布名を表示名から分け、書き出しのときに決めさせる | accepted |
| [DEC-SN979J](DEC-SN979J.toml) | 1つの音源の中の録る単位 | 音源はサブバンクの枠（声色・方式・収録音階）を並べて持ち、作ったあとも足し、付け替え、消せる | accepted |
| [DEC-SNH0Q3](DEC-SNH0Q3.toml) | 構造化の基盤 | HigherGraphen は採らない。触るなら上に載る ReviewGraphen の側 | accepted |
| [DEC-SQGG0K](DEC-SQGG0K.toml) | 利用規約 | 利用規約の設問を持たず、自由記述にする | accepted |
| [DEC-SX20K7](DEC-SX20K7.toml) | 利用計測 | 利用計測は既定オフのオプトインとし、SaaS 経由でホワイトリスト送信する | accepted |
| [DEC-SYN7DP](DEC-SYN7DP.toml) | 方式の関係 | 方式の上下関係を宣言せず、エイリアス被覆から導出する | accepted |
| [DEC-T2CSD0](DEC-T2CSD0.toml) | メモリ予算 | メモリ予算を領域ごとの独立キャップから、実行モード別の単一予算の配分に変える | accepted |
| [DEC-T2G8H1](DEC-T2G8H1.toml) | 原音設定 | 原音設定は自動を既定とし、setParam / vLabeler と同等の編集機能を必ず持つ | accepted |
| [DEC-TBV1Q1](DEC-TBV1Q1.toml) | 無声破裂音の分岐の事後検証 | 無声破裂音の閉鎖は直前の母音と比べて検証し、閾値は実測までの仮置きにする | accepted |
| [DEC-TCD2G5](DEC-TCD2G5.toml) | 綴りを改名しても録ったものが外れない | 録る対象の identity は音高・役割・音素の文脈から導く構造の鍵にし、エイリアスはそれを固定した rules で描いた表現にする | accepted |
| [DEC-TE77X0](DEC-TE77X0.toml) | oto の再導出の担当 | アライメント境界を保存し、下位方式の5値の再導出を align に置く | accepted |
| [DEC-TNRJ1G](DEC-TNRJ1G.toml) | 移行の途中でも、契約と実装のずれを落とすこと | 移行のあいだだけ、実行時の SDL は「canonical から未実装の一覧を引いた残り」と一致すればよい | accepted |
| [DEC-TTHX27](DEC-TTHX27.toml) | 指紋の持ち方 | 指紋は内容の SHA-256 で持ち、マスターの内容ハッシュは台帳の列が持つ | accepted |
| [DEC-V1HS9G](DEC-V1HS9G.toml) | 声から色を導く規則 | 音高帯で色相の区画を選び、重心が区画の中の位置と彩度を決める。彩度の上限は色相ごとに sRGB から出す | accepted |
| [DEC-V4M7BS](DEC-V4M7BS.toml) | 一度録った綴りを二度読ませない | 未収録の行を録った綴りに合わせて組み直し、重なった綴りは先に録った行が持つ | accepted |
| [DEC-V4SRN2](DEC-V4SRN2.toml) | フレーズの拍と音符の対応 | 長音と促音も拍として返す。長音は直前母音を伸ばす | accepted |
| [DEC-V5BG41](DEC-V5BG41.toml) | 控えが際限なく増えない | スナップショットは1プロジェクトにつき直近 20 件を残し、移行前の控えは次の移行が成功するまで1つ残す | accepted |
| [DEC-VGD9QK](DEC-VGD9QK.toml) | 契約の上の5値と編集の区間 | 契約の上の5値はテイク先頭からの標本位置で運び、確認と境界の編集には編集の区間を要る | accepted |
| [DEC-W0WJQA](DEC-W0WJQA.toml) | 刷新の表層の色を、ボードの色と同じにする | 暗い面はボードの色そのものを役割のトークンに持つ。 主ボタンは白、イメージカラーはボードの11個の値、声から作る色も同じ強さまで鮮やかにする | accepted |
| [DEC-W5K06V](DEC-W5K06V.toml) | 画面の分け方 | OOUI はカード（面）の単位で採る。ルートはオブジェクトごとに分けない | accepted |
| [DEC-WPP6JQ](DEC-WPP6JQ.toml) | 配布物の方式の名乗り | readme の収録方式と収録音高を別の節に分け、収録音高は単音階でも出す | accepted |
| [DEC-XA52CJ](DEC-XA52CJ.toml) | 同じ音源を、形を変えて何度も配る | 配布は名前を付けた配布物として残し、版は配布物ごとに数える。 担当音域はその配布物の書き出しに限って直せる | accepted |
| [DEC-XDD1RZ](DEC-XDD1RZ.toml) | 契約の語彙の初版 | 識別子は種類ごとの scalar、32 bit を超える量は専用の scalar、ファイルは名前（ディレクトリなし）と base64 の中身で運ぶ。名前と互換の窓は公開の前に見直す | accepted |
| [DEC-XW9FX7](DEC-XW9FX7.toml) | マスターのサンプルレート | キャプチャからマスターへの変換を pump に置く。レートを下流へ持ち回さない | accepted |
| [DEC-Y97RRD](DEC-Y97RRD.toml) | 音源アイコン | 音源アイコンは本人の画像から作る | accepted |
| [DEC-YD2Y99](DEC-YD2Y99.toml) | 配り物への到達 | 配り物の置き場所を、OS のファイルマネージャで見せる | accepted |
| [DEC-YKSF0M](DEC-YKSF0M.toml) | 方式別の規約をいつ書くか | CVVC の VC 規約と多音階の扱いを M5 へ送る | accepted |
| [DEC-YQHP7C](DEC-YQHP7C.toml) | 合成 | 合成は WORLD ベースとし、F0 推定のみ SwiftF0 に差し替える | accepted |
| [DEC-YV1J07](DEC-YV1J07.toml) | 違反と確認済み | 上級モードの自動確認済みに「制約違反が残っていない場合に限る」を課す | accepted |
| [DEC-ZBN070](DEC-ZBN070.toml) | 下位方式の出どころ | 下位方式へ降りるとき、綴りごとに行頭のモーラを持つ素材から採る | accepted |
| [DEC-ZCVA3J](DEC-ZCVA3J.toml) | 歌詞の g2p | 歌詞の g2p を落とす。要件ごと削除し、辞書は同梱しない | accepted |
| [DEC-ZKQGJ0](DEC-ZKQGJ0.toml) | 画面の重心と視覚言語 | 中央に「育っていく声」を置く。声から決定的に形を生成し、ロゴも同じ規則から作る | accepted |
| [DEC-ZQJND7](DEC-ZQJND7.toml) | 下位方式への移行 | 下位方式への書き出しを用意し、声質は検知せず素材の由来を提示する | superseded |

169 件。
