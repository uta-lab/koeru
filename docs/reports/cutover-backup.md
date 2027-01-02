# 切り替えの前に、音源の複製を取る

アプリの版を切り替える前に、音源一式の複製を取り、新しい版で開けることを複製で試す手順。
`T16`（[03-task-dag.md](architecture/03-task-dag.md)）の「pre-cutover coherent backup」に当たる。

道具は `crates/koeru-app/examples/library_backup/`。 中身は `koeru_runtime::backup` が持ち、
取れたと言う条件もそこにある。 利用者に見せる機能ではない。

## 戻すかどうかを決める時期

**新しい版で最初に何かを書き込む前に決める。** 書き込みは、録る、直す、取り込む、名前や色を変える、
音源を作る、書き出す、のどれか。 それより後は、複製へ戻さずに、新しい版のほうを直す。 戻すと、
切り替えたあとに作ったものを失うため。

| ここまで | 戻すと失うもの |
|---|---|
| 手順 7 まで（新しい版を起動する前） | 無い。 元の音源は変わっていないので、戻す必要も無い |
| 手順 8・9（新しい版で開いて、見ただけ） | 新しい版が直した台帳だけ。 録音は失わない。 **戻すなら、ここまで** |
| 手順 10 のあと（使い始めた） | 新しく録ったテイク、新しく作った音源、直した原音設定、取り込んだ曲、変えた名前と色、書き出しの記録 |

手順 10 のあとに複製へ戻しても、`library.after-cutover` にある WAV は残る。 ただし、複製の台帳は
それを知らない。 2つの台帳を混ぜる手段は無い。

## 道具が断ること

- アプリが動いていて、写しているあいだに何かが変わった
- 先が既にある。 出来かけ（`.part`）が残っている。 先が元の中にある
- 台帳が壊れている。 この版より新しい版の台帳がある。 巻き戻しか移行の途中の台帳がある
- symlink など、ファイルでもフォルダでもないものが混ざっている
- 確かめる・戻すときに、受領証が無い。 中身が受領証と1バイトでも違う

断ったときは、先は作られず、元も変わらない。 例外は `backup.not_durable` だけで、先はできていて中身も
確かめてあるが、ディスクに書き切れたかを確かめられなかったことを言う。

次は、断らずに数で知らせる。 元からそうなっていたもので、複製にはそのまま写っている。

| 数 | 何か |
|---|---|
| `missing_ledgers` | 台帳の無い音源 |
| `missing_takes` | 台帳が指す WAV が無いテイク |
| `altered_takes` | WAV が台帳の指紋と違うテイク |
| `unfinished_captures` | 閉じていない録音の予定 |

## 写さないもの

- `-shm`。 `-wal` から作り直せる索引で、次に開いたときにできる
- ファイルの権限、更新時刻、拡張属性（Finder のタグなど）
- `library` の外にあるもの。 同意の記録（`privacy.json`）は手順 5 で別に写す

## 手順

本物の音源に対して走らせるのは、音源の持ち主が見ているときだけにする。 上から順に行い、
1つでも合わなければ、そこで止まる。 手順 7 までは、いまの音源の中身を道具が変えることは無い。

複製の先は **APFS のディスク**にする。 できれば、音源があるのとは別のディスク。 exFAT や FAT の
ディスクでは、macOS が `._` で始まるファイルを作り足すので、道具が断る
（`backup.foreign_sidecars`）。 ディスクの形は `diskutil info /Volumes/… | grep Personality` で見る。

どの手順も、次の変数を入れたシェルで行う。 **シェルを開き直したら、入れ直す。** 戻すときも同じ。
`…` は自分の環境に合わせて書き換え、あとで同じ値を入れられるように控えておく。

```bash
cd …                                                  # このリポジトリ
KOERU_DATA="$HOME/Library/Application Support/app.koeru.studio"   # DEC-2Q60RX
KOERU_BACKUP="/Volumes/…/koeru-before-cutover"        # まだ無い場所
KOERU_OLD_APP="$HOME/Applications/KOERU-before-cutover.app"       # まだ無い場所
TOOL="$HOME/Applications/koeru-library-backup"        # まだ無い場所。 手順 3 で道具を写す
```

1. **いまの版のアプリを、別の名前で残す。** 複製だけがあっても、それを開ける版が無ければ戻せない。
   アプリを終了してから写す。

   ```bash
   pgrep -xil 'koeru|koeru-app'      # 何も出ないこと
   mkdir -p "$(dirname "$KOERU_OLD_APP")"
   if [ -e "$KOERU_OLD_APP" ]; then
     echo "既にある。 前に残した別の版かもしれない。 KOERU_OLD_APP を別の名前に変える"
   else
     ditto /Applications/KOERU.app "$KOERU_OLD_APP" && open "$KOERU_OLD_APP"
   fi
   ```

   残したほうが起動し、音源の一覧が出ることを見る。 リポジトリから組み立てて使っているなら、
   アプリの代わりに、いまの commit の番号を控え、そこから組み立てて起動できることを見る。
   戻すときは、その commit から組み立てて起動する。

2. **アプリを終了する。** 録音の途中なら、確定するか捨ててから終了する。 動いていないことを見る。
   ここから手順 8 まで、どちらの版も起動しない。

   ```bash
   pgrep -xil 'koeru|koeru-app'      # 何も出ないこと
   ```

3. **空きを見る。** 複製の先と、試しに使う一時フォルダ（`$TMPDIR`）に、それぞれ音源と同じ
   大きさが要る。

   ```bash
   du -sh "$KOERU_DATA/library"
   df -h "$(dirname "$KOERU_BACKUP")" "$TMPDIR"
   ```

   そのあと、リポジトリを切り替える先の commit へ移し、そこで道具を組み立てる。

   組み立てたものは `target` の外へ写し、そちらを使う。 `cargo test --workspace` なども同じ場所に
   道具を組み立てるので、`target` の中のものは知らないうちに別の版に置き換わる。

   ```bash
   git status --short                # 何も出ないこと
   git rev-parse HEAD                # 出た番号を控える。 道具を組み立てた commit
   nix develop --command cargo build -p koeru-app --example library_backup
   mkdir -p "$(dirname "$TOOL")"
   if [ -e "$TOOL" ]; then
     echo "既にある。 前に写した別の版かもしれない。 TOOL を別の名前に変える"
   else
     cp target/debug/examples/library_backup "$TOOL"
   fi
   ```

   **戻さないと決めるまで、写した道具を消さない。** 受領証の形が変わった版は、
   無事な複製も「取り終えた複製ではない」（`backup.not_a_backup`）と断る。

4. **複製を取る。** 「人が見て決めることがある」と出たら、数を見て、切り替えを続けるかを
   音源の持ち主が決める。

   ```bash
   "$TOOL" take "$KOERU_DATA/library" "$KOERU_BACKUP"
   ```

5. **同意の記録も写す。** 無ければ飛ばす。

   ```bash
   cp -n "$KOERU_DATA/privacy.json" "$KOERU_BACKUP.privacy.json"
   cmp "$KOERU_DATA/privacy.json" "$KOERU_BACKUP.privacy.json"
   ```

6. **複製を確かめ、新しい版で開けるかを試す。** `rehearse` は複製を捨ててよい場所へ戻し、
   台帳の移行も含めて全部の音源を開く。 いまの音源にも複製にも書かない。

   ```bash
   "$TOOL" check "$KOERU_BACKUP"
   "$TOOL" rehearse "$KOERU_BACKUP"
   ```

   どちらかが失敗したら、切り替えない。 いまの版をそのまま使い続けられる。

   複製のフォルダを Finder で開かない。 開くと `.DS_Store` ができ、次から断られる
   （[断られたとき](#断られたとき)）。 あとから別の形のディスク（exFAT など）へ移すのも、同じ理由で
   断られる。

7. **もう一度、動いていないことを見る。** 複製を取ったあとに古い版を一度でも開いていたら、複製は
   いまの音源と同じではない。 `KOERU_BACKUP` を別の名前に変え、手順 4 から取り直す。

   ```bash
   pgrep -xil 'koeru|koeru-app'      # 何も出ないこと
   ```

8. **新しい版を入れて起動する。** 音源を開くと、台帳が新しい形へ移る。 **ここから先、元の音源は
   変わる。**

9. **見て確かめる。** 音源の数、テイクの数、録った音、歌わせた音を、音源の持ち主が確かめる。
   何も書き込まない。 おかしければ、ここで戻す。

10. **使い始める。** ここから先は戻さず、前へ直す。 複製と残した版は、要らないと音源の持ち主が
    決めるまで消さない。

## 戻し方

変数を入れ直してから始める。 終わるまで、どちらの版のアプリも起動しない。

1. **戻せる状態かを見る。** 下の3つがどれも満たされるまで、次へ進まない。

   ```bash
   pgrep -xil 'koeru|koeru-app'                  # 何も出ないこと
   "$TOOL" check "$KOERU_BACKUP"                 # 「できた」と出ること
   ls -d "$KOERU_DATA/library.after-cutover"     # No such file と出ること
   ```

   `library.after-cutover` が既にあるなら、前に戻したときのもの。 そのまま `mv` すると、その中へ
   入ってしまう。 中を見て、別の名前へ動かしてから進む。

2. **いまの音源を別の名前へ動かし、複製を戻す。** 道具はいまの音源を消さず、ある場所へは戻さない。

   ```bash
   [ ! -e "$KOERU_DATA/library.after-cutover" ] &&
     mv "$KOERU_DATA/library" "$KOERU_DATA/library.after-cutover" &&
     "$TOOL" restore "$KOERU_BACKUP" "$KOERU_DATA/library"
   ```

   「できた」と出たら 4 へ進む。 失敗の文が出たら 3 へ進む。 何も出なければ、
   `library.after-cutover` が既にあって、どこも変わっていない。 1 へ戻る。

3. **`restore` が失敗したら、動かしたものを元へ返す。** `library` が無いままアプリを起動すると、
   空の音源の置き場所が新しく作られる。

   **`backup.not_durable` と出たときは、失敗ではない。** 戻し終えていて、ディスクに書き切れたかを
   確かめられなかっただけ。 下は走らせず、`sync` を走らせてから次へ進む。

   ```bash
   [ ! -e "$KOERU_DATA/library" ] &&
     mv "$KOERU_DATA/library.after-cutover" "$KOERU_DATA/library"
   ```

   これで戻す前と同じになる。 失敗した理由を直してから、1 からやり直す。 `library` が既にあれば、
   この行は何もしない。

4. **残しておいた版で開く。** 新しい版で開くと、また台帳が移る。

   ```bash
   open "$KOERU_OLD_APP"
   ```

   リポジトリから組み立てて使っているなら、手順 1 で控えた commit から組み立てて起動する。

   音源の数、テイクの数、録った音を確かめるまで、`library.after-cutover` を消さない。

`privacy.json` は、ふだん戻さない。 新しい版で同意を撤回していると、古いものを戻したときに、撤回した
同意が生き返る。 戻すのは、ファイルが壊れて読めず、複製を取ったあとに同意を変えていないと音源の
持ち主が言えるときだけ。

## 断られたとき

**`.part` が残っている（`backup.staging_exists`）。** 前の回が途中で落ちたか、いま別の回が動いている。

```bash
pgrep -fl library_backup                  # 何も出ないこと
ls "$KOERU_BACKUP.part/receipt.json"      # No such file と出ること
```

どちらも満たせば出来かけなので、その `.part` だけを人が消す。 受領証があるなら、消さずに
`"$TOOL" check "$KOERU_BACKUP.part"` を走らせる。 通れば中身は取り終えている。 別の `KOERU_BACKUP` を
決めて取り直し、そちらが `check` を通るまで、残しておく。

戻す途中で落ちたときの `.part` は `$KOERU_DATA/library.part` にできる。 受領証はもともと無い。
道具が動いていないことと、複製が `check` を通ることを見てから、その `.part` だけを消す。

**複製の中身が違う（`backup.altered`）。** 違うものの名前が、`$KOERU_BACKUP/library/` からの場所で
画面に出る。 いまの音源の側のファイルではない。

- 増えたものが `.DS_Store` か `._` で始まるものだけなら、Finder か macOS が作ったもの。
  複製の側の、その名前のファイルだけを消し、もう一度 `check` する
- それ以外が1つでも出たか、名前が1つも出ないなら、その複製は使わない。 名前が出ないのは、受領証の
  件数だけが違うとき。 切り替える前なら、別の場所へ取り直す。 切り替えたあとなら、何も消さずに止まる

名前には、音源の中のフォルダとファイルの名前が入る。 人に見せたり、貼り付けたりする前に読む。

**書いたものが元と違う（`backup.copy_differs`）。** 先のディスクを疑う。 別のディスクへ取り直す。

**移行か巻き戻しの途中の台帳がある（`backup.interrupted_migration`、`backup.rollback_pending`）。**
いまの版のアプリで音源を全部一度開き、終了してから取り直す。 新しい版では開かない。
