/**
 * 台帳から読むものの鍵。 テイクを確定したり確認を進めたりしたら、まとめて無効にして
 * 取り直させる。
 *
 * 台帳を読むものは、必ず貸与を鍵に持つ（`~/lib/graphql/client` の `graphqlQuery`）。 混ぜないと、
 * 別の音源を開いても前の音源の答えがそのまま出る。 取り直しは無効化でだけ起こる
 * （`~/lib/query-client`）。
 */
export const ledgerKey = ["ledger"] as const;
