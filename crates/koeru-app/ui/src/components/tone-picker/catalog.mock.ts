/*
 * story 用の、収録音高の選択肢の答え。
 */
import { ToneCatalogDocument } from "~/gql/graphql";
import { on } from "~/lib/graphql/bridge.mock";

export const 音高の一覧 = (
  options: { midi: number; name: string }[],
  suggestions: { label: string; midi: number[] }[],
) => {
  const nameOf = (midi: number) => options.find((o) => o.midi === midi)?.name ?? "";
  on(ToneCatalogDocument).respond(() => ({
    catalog: {
      toneOptions: options,
      toneSuggestions: suggestions.map((s) => ({
        label: s.label,
        tones: s.midi.map((midi) => ({ midi, name: nameOf(midi) })),
      })),
    },
  }));
};
