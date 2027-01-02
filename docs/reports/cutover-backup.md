# 切り替えの前に、音源の複製を取る

アプリの版を切り替える前に、音源一式の複製を取り、新しい版で開けることを複製で試す手順。
`T16`（[03-task-dag.md](architecture/03-task-dag.md)）の「pre-cutover coherent backup」に当たる。

道具は `crates/koeru-app/examples/library_backup.rs`。 中身は `koeru_runtime::backup` が持ち、
取れたと言う条件もそこにある。 利用者に見せる機能ではない。

## 道具が断ること

- アプリが動いていて、写しているあいだに何かが変わった
- 先が既にある。 出来かけ（`.part`）が残っている。 元と先が入れ子になっている
- 台帳が壊れている。 この版より新しい版の台帳がある。 巻き戻しの途中の台帳がある
- symlink など、ファイルでもフォルダでもないものが混ざっている
- 確かめる・戻すときに、受領証が無い。 中身が受領証と1バイトでも違う

断ったときは、先は作られず、元も変わらない。

`missing_takes`（台帳が指す WAV が無い）、`altered_takes`（WAV が台帳の指紋と違う）、
`unfinished_captures`（閉じていない録音の予定）は、断らずに数で知らせる。 元からそうなっていた
ものなので、複製はそのまま写している。

## 手順

本物の音源に対して走らせるのは、音源の持ち主が見ているときだけにする。 上から順に行い、
1つでも合わなければ、そこで止まる。 手順 6 までは、いまの音源を何も変えない。

`KOERU_DATA` はアプリのデータのフォルダ（`DEC-2Q60RX`）。 macOS では
`~/Library/Application Support/app.koeru.studio`。 `KOERU_BACKUP` はまだ無い場所で、できれば
別のディスクに置く。

```bash
KOERU_DATA="$HOME/Library/Application Support/app.koeru.studio"
KOERU_BACKUP="/Volumes/…/koeru-before-cutover"
```

1. **アプリを終了する。** 録音の途中なら、確定するか捨ててから終了する。 動いていないことを見る。

   ```bash
   pgrep -xil 'koeru|koeru-app'      # 何も出ないこと
   ```

2. **空きを見る。** 複製の先と、試しに使う一時フォルダ（`$TMPDIR`）に、それぞれ音源と同じ
   大きさが要る。

   ```bash
   du -sh "$KOERU_DATA/library"
   df -h "$(dirname "$KOERU_BACKUP")" "$TMPDIR"
   ```

3. **切り替える先の版で、道具を組み立てる。** 先に組み立てておくと、あとの手が短い。

   ```bash
   nix develop --command cargo build -p koeru-app --example library_backup
   TOOL=target/debug/examples/library_backup
   ```

4. **複製を取る。** 「人が見て決めることがある」と出たら、数を見て、切り替えを続けるかを
   音源の持ち主が決める。

   ```bash
   "$TOOL" take "$KOERU_DATA/library" "$KOERU_BACKUP"
   ```

5. **同意の記録も写す。** 音源の外にあるので、道具は写さない。 無ければ飛ばす。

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

7. **新しい版を起動する。** 音源を開くと、台帳が新しい形へ移る。 **ここから先、元の音源は
   変わる。**

8. **見て確かめる。** 音源の数、テイクの数、録った音、歌わせた音を、音源の持ち主が確かめる。
   ここでは録らず、直さず、取り込まず、書き出さない。 すると、次の「戻せるところ」を越える。

9. **使い始める。** 複製は、戻さないと決めるまで消さない。

## 戻し方

アプリを終了し、いまの音源を別の名前へ動かしてから、複製を戻す。 道具はいまの音源を消さず、
ある場所へは戻さない。

```bash
pgrep -xil 'koeru|koeru-app'      # 何も出ないこと
mv "$KOERU_DATA/library" "$KOERU_DATA/library.after-cutover"
"$TOOL" restore "$KOERU_BACKUP" "$KOERU_DATA/library"
```

戻したあとは、切り替える前の版のアプリで開く。 新しい版で開くと、また台帳が移る。
`library.after-cutover` は、戻したものを確かめるまで消さない。

## 戻せるところ

| ここまで | 戻すと失うもの |
|---|---|
| 手順 6 まで | 無い。 元の音源は変わっていないので、戻す必要も無い |
| 手順 7・8（新しい版で開いただけ） | 新しい版が直した台帳だけ。 録音は失わない |
| 手順 9 のあと | **切り替えたあとに録ったテイク、直した原音設定、取り込んだ曲、書き出しの記録** |

手順 9 のあとに複製へ戻しても、`library.after-cutover` にある WAV は残る。 ただし、複製の台帳は
それを知らない。 2つの台帳を混ぜる手段は無い。
