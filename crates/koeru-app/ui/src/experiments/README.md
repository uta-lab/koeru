# 試作の置き場所

問いを決めるために、枝の中だけで作る story と部品を置く。 出荷するものと、いまの画面を読むための story は、この外（安定）に置く。

## 2つの入口

| 入口           | 読むもの                                      | 立て方                                       |
| -------------- | --------------------------------------------- | -------------------------------------------- |
| 安定（stable） | 試作を除くすべての story。 検査もこれに当たる | `bun run storybook`                          |
| workbench      | 安定と、名指しした問いの試作                  | `KOERU_WORKBENCH=Q-XXXXXX bun run storybook` |

## 決まり

- 置き場所は `src/experiments/<問いの ID>/`。 問いは `meta/knowledge/questions/` にあるもの
- 試作は main へ入れない。 main にあるのは、この文書だけ
- 残す値打ちが出たもの（回帰の fixture、比較の教材、使い回す部品）は、安定の置き場所へ移して story を付ける
- 試作は、安定の部品を引いてよい。 逆は `bun run check:experiments` が落とす
- 各問いのディレクトリに `README.md` を置き、対象の問い、基準にした main の SHA、意図して変えた制約、出荷しないことを書く
- 試作を `design-links.toml` に載せない（`cargo xtask check-design-links` が落とす）

赤い検査があっても、試してよい。 ただし、その失敗を伏せて採用の候補を安全だと言わない。
