import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { useQueryClient } from "@tanstack/react-query";
import { useEffect, useRef } from "react";

interface CellUpdatePayload {
  gridId: string;
}

export function useCellUpdateEvents(gridId: string | null) {
  const qc = useQueryClient();
  const unlisten = useRef<UnlistenFn[]>([]);

  useEffect(() => {
    if (!gridId) return;

    let cancelled = false;

    void (async () => {
      const u = await listen<CellUpdatePayload>("hagrid:cell-updated", (ev) => {
        const p = ev.payload;
        if (p.gridId !== gridId) return;
        void qc.invalidateQueries({ queryKey: ["cells", gridId] });
      });
      if (!cancelled) unlisten.current.push(u);
    })();

    return () => {
      cancelled = true;
      unlisten.current.forEach((fn: UnlistenFn) => fn());
      unlisten.current = [];
    };
  }, [gridId, qc]);
}
