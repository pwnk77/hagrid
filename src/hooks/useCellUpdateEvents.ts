import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { useQueryClient } from "@tanstack/react-query";
import { useCallback, useEffect, useRef, useState } from "react";
import type { CellUpdateBatch } from "@/lib/tauri";

interface CellUpdatePayload {
  gridId: string;
  rowIndex?: number;
  columnId?: string;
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
  const [lastBatchIndex, setLastBatchIndex] = useState<number>(-1);

  const resetBatchProgress = useCallback(() => {
    setBatchProgress(null);
    setLastBatchIndex(-1);
  }, []);

  useEffect(() => {
    setBatchProgress(null);
    setLastBatchIndex(-1);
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
      const u1 = await listen<CellUpdatePayload>("hagrid:cell-updated", (ev) => {
        const p = ev.payload;
        if (p.gridId !== gridId) return;
        scheduleInvalidate();
      });
      if (!cancelled) unlisten.current.push(u1);
      
      const u2 = await listen<CellUpdateBatch>("hagrid:cell-updates", (ev) => {
        const batch = ev.payload;
        if (batch.gridId !== gridId) return;
        if (batch.updates.length > 0) {
          setLastBatchIndex(batch.batchIndex);
          scheduleInvalidate();
        }
      });
      if (!cancelled) unlisten.current.push(u2);
      
      const u3 = await listen<BatchProgressPayload>("hagrid:batch-progress", (ev) => {
        const p = ev.payload;
        if (p.gridId !== gridId) return;
        setBatchProgress({ completed: p.completed, total: p.total });
        scheduleInvalidate();
      });
      if (!cancelled) unlisten.current.push(u3);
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

  return { batchProgress, resetBatchProgress, lastBatchIndex };
}
