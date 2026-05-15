import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { useQueryClient } from "@tanstack/react-query";
import { useCallback, useEffect, useRef, useState } from "react";

interface CellUpdatePayload {
  gridId: string;
}

export interface BatchProgressPayload {
  gridId: string;
  completed: number;
  total: number;
}

export function useCellUpdateEvents(gridId: string | null) {
  const qc = useQueryClient();
  const unlisten = useRef<UnlistenFn[]>([]);
  const flushTimer = useRef<ReturnType<typeof setTimeout> | null>(null);
  const [batchProgress, setBatchProgress] = useState<{
    completed: number;
    total: number;
  } | null>(null);

  const resetBatchProgress = useCallback(() => {
    setBatchProgress(null);
  }, []);

  useEffect(() => {
    setBatchProgress(null);
  }, [gridId]);

  useEffect(() => {
    if (!gridId) return;

    let cancelled = false;

    const scheduleInvalidate = () => {
      if (flushTimer.current) return;
      flushTimer.current = setTimeout(() => {
        flushTimer.current = null;
        void qc.invalidateQueries({ queryKey: ["cells", gridId] });
      }, 150);
    };

    void (async () => {
      const u = await listen<CellUpdatePayload>("hagrid:cell-updated", (ev) => {
        const p = ev.payload;
        if (p.gridId !== gridId) return;
        scheduleInvalidate();
      });
      if (!cancelled) unlisten.current.push(u);
      const u2 = await listen<BatchProgressPayload>("hagrid:batch-progress", (ev) => {
        const p = ev.payload;
        if (p.gridId !== gridId) return;
        setBatchProgress({ completed: p.completed, total: p.total });
        scheduleInvalidate();
      });
      if (!cancelled) unlisten.current.push(u2);
    })();

    return () => {
      cancelled = true;
      if (flushTimer.current) {
        clearTimeout(flushTimer.current);
        flushTimer.current = null;
      }
      unlisten.current.forEach((fn: UnlistenFn) => fn());
      unlisten.current = [];
    };
  }, [gridId, qc]);

  return { batchProgress, resetBatchProgress };
}
