import { useQuery } from "@tanstack/react-query";
import type { ReactNode } from "react";

import { AppShell } from "~/components/app-shell";
import { useProjectLease } from "~/components/project-gate";
import { projectsQuery, subbanksQuery } from "~/lib/queries";
import { imageColorFromWire } from "~/lib/voice-color";

/**
 * 外枠に音源の棚と枠の木を渡す。
 *
 * どちらも `useQuery` で読む。 棚と木が読めなくても、中身の画面は成り立つ
 * ——`useSuspenseQuery` にすると、棚を待つあいだ外枠ごと消えて、
 * 場の画面も出られなくなる。 待ちと失敗は外枠が自分で描く。
 *
 * **枠は音源を開いたあとでなければ読めない**（`REQ-RJ3JMN`）。 開くのは
 * 上の `ProjectSession` だけで、ここでは開かない。 貸与が届いたら読む。
 */
export const StudioShell = ({ id, children }: { id: string | undefined; children: ReactNode }) => {
  const projects = useQuery(projectsQuery());
  const opened = useProjectLease() !== null;
  const subbanks = useQuery({ ...subbanksQuery(id ?? ""), enabled: opened });

  return (
    <AppShell
      voices={
        projects.data?.map((p) => ({
          id: p.id,
          name: p.display_name ?? "",
          color: p.state?.color ?? null,
          imageColor: imageColorFromWire(p.state?.image_color ?? null),
        })) ?? null
      }
      voicesFailed={projects.isError}
      selectedId={id}
      subbanks={
        subbanks.data?.map((s) => ({
          id: s.id,
          voiceColor: s.voiceColor,
          method: s.method,
          tone: s.tone.name,
        })) ?? null
      }
      subbanksFailed={subbanks.isError}
    >
      {children}
    </AppShell>
  );
};
