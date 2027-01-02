/*
 * story 用の host の口。 Storybook に Tauri は無いので、`invoke` は必ず失敗する。
 *
 * 既定は呼ばれたら待ち続ける（`~/lib/ipc.mock` と同じ）。 story が
 * `mocked(host.revealRelease)` で答えを決める。
 */
import { fn } from "storybook/test";

import * as actual from "./host";

const pending = () => new Promise<never>(() => {});

export const host = Object.fromEntries(
  Object.keys(actual.host).map((k) => [k, fn(pending).mockName(`host.${k}`)]),
) as unknown as typeof actual.host;
