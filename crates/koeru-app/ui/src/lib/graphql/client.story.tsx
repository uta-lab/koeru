import type { Meta, StoryObj } from "@storybook/react-vite";
import { useMutation, useQueries, useQueryClient } from "@tanstack/react-query";
import { expect, userEvent, waitFor, within } from "storybook/test";

import { Button } from "~/components/button";
import { TypedDocumentString } from "~/gql/graphql";
import { on } from "~/lib/graphql/bridge.mock";
import { GraphqlFailure, execute, graphqlQuery } from "~/lib/graphql/client";
import { ledgerKey } from "~/lib/queries";

/*
 * 画面に出ない運び方の約束を、実ブラウザで見る。 部品ではないので `components/` に置かない。
 *
 * 文書はここだけのもの。 一覧に入らないので、アプリからは実行できない。
 */
const meta = { title: "運び口/GraphQL" } satisfies Meta;
export default meta;
type Story = StoryObj<typeof meta>;

const OpenDocument = new TypedDocumentString<{ open: { lease: string } }, Record<string, never>>(
  "mutation Open { open { lease project { name } } }",
  { hash: "story:open" },
);

const Open = () => {
  const open = useMutation({ mutationFn: () => execute(OpenDocument, {}) });
  const { error } = open;
  return (
    <div className="flex flex-col gap-3 p-4 text-slate-12">
      <Button onClick={() => open.mutate()}>開く</Button>
      <p role="status">
        {error instanceof GraphqlFailure
          ? `${error.outcome} ${JSON.stringify(error.data)}`
          : "失敗していない"}
      </p>
    </div>
  );
};

/** 結果の一部だけ読めなかったら投げる。 読めた欄は、投げたものから拾える。 */
export const 失敗から読めた欄を拾う: Story = {
  render: () => <Open />,
  beforeEach: () => {
    on(OpenDocument).fail(
      {
        message:
          "想定していない失敗が起きました。もう一度やっても直らないときは、報告してください。",
        extensions: {
          code: "repertoire.unreadable",
          class: "storage",
          outcome: "unknown",
          action: "report",
        },
      },
      { open: { lease: "貸与" } },
    );
  },
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    await userEvent.click(canvas.getByRole("button", { name: "開く" }));
    await waitFor(() =>
      expect(canvas.getByRole("status")).toHaveTextContent('unknown {"open":{"lease":"貸与"}}'),
    );
  },
};

const readDocument = (name: string) =>
  new TypedDocumentString<{ read: string }, Record<string, unknown>>(`query ${name} { read }`, {
    hash: `story:${name}`,
  });

/** 貸与を持つ場所の違う読み。 */
const READS = [
  { document: readDocument("Direct"), variables: { lease: "貸与" }, rereads: true },
  {
    document: readDocument("InInput"),
    variables: { input: { lease: "貸与", window: { start: 0 } } },
    rereads: true,
  },
  {
    document: readDocument("InList"),
    variables: { windows: [{ start: 0 }, { lease: "貸与" }] },
    rereads: true,
  },
  { document: readDocument("None"), variables: { input: { start: 0 } }, rereads: false },
];

const Reads = () => {
  const queryClient = useQueryClient();
  useQueries({ queries: READS.map((read) => graphqlQuery(read.document, read.variables)) });
  return (
    <div className="p-4">
      <Button onClick={() => queryClient.invalidateQueries({ queryKey: ledgerKey })}>
        台帳を変える
      </Button>
    </div>
  );
};

/** 貸与がどこにあっても、台帳が変われば読み直す。 貸与の無い読みは動かさない。 */
export const 台帳が変わったら読み直す: Story = {
  render: () => <Reads />,
  beforeEach: () => {
    for (const { document } of READS) on(document).respond(() => ({ read: "読んだ" }));
  },
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    const counts = () => READS.map(({ document }) => on(document).sent().length);
    await waitFor(() => expect(counts()).toEqual([1, 1, 1, 1]));
    await userEvent.click(canvas.getByRole("button", { name: "台帳を変える" }));
    await waitFor(() => expect(counts()).toEqual(READS.map((read) => (read.rereads ? 2 : 1))));
  },
};
