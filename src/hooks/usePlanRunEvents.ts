import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { useQueryClient } from "@tanstack/react-query";
import { useEffect, useRef } from "react";
import { useGenUiStore } from "../stores/gen-ui-store";

interface PlanRunProgressPayload {
  runId: string;
  gridId: string;
  status: string;
  currentStepIndex?: number;
  completedCells: number;
  failedCells: number;
  canceledCells: number;
  totalCells: number;
}

export function usePlanRunEvents(gridId: string | null) {
  const qc = useQueryClient();
  const unlisten = useRef<UnlistenFn[]>([]);

  useEffect(() => {
    if (!gridId) return;
    let cancelled = false;
    const setActivePlanRun = useGenUiStore.getState().setActivePlanRun;

    const onProgress = (p: PlanRunProgressPayload) => {
      if (p.gridId !== gridId) return;
      setActivePlanRun({
        runId: p.runId,
        status: p.status,
        currentStepIndex: p.currentStepIndex ?? null,
        completedCells: p.completedCells,
        failedCells: p.failedCells,
        canceledCells: p.canceledCells,
        totalCells: p.totalCells,
      });
      void qc.invalidateQueries({ queryKey: ["planRuns", gridId] });
      void qc.invalidateQueries({ queryKey: ["enrichmentPipeline", gridId] });
    };

    const onTerminal = (p: PlanRunProgressPayload) => {
      if (p.gridId !== gridId) return;
      setActivePlanRun({
        runId: p.runId,
        status: p.status,
        currentStepIndex: p.currentStepIndex ?? null,
        completedCells: p.completedCells,
        failedCells: p.failedCells,
        canceledCells: p.canceledCells,
        totalCells: p.totalCells,
      });
      void qc.invalidateQueries({ queryKey: ["cells", gridId] });
      void qc.invalidateQueries({ queryKey: ["costSummary", gridId] });
      void qc.invalidateQueries({ queryKey: ["enrichmentPipeline", gridId] });
      void qc.invalidateQueries({ queryKey: ["planRuns", gridId] });
    };

    void (async () => {
      const listeners = await Promise.all([
        listen<PlanRunProgressPayload>("hagrid:plan-run-started", (ev) =>
          onProgress(ev.payload),
        ),
        listen<PlanRunProgressPayload>("hagrid:plan-run-progress", (ev) =>
          onProgress(ev.payload),
        ),
        listen<PlanRunProgressPayload>("hagrid:plan-run-completed", (ev) =>
          onTerminal(ev.payload),
        ),
        listen<PlanRunProgressPayload>("hagrid:plan-run-failed", (ev) =>
          onTerminal(ev.payload),
        ),
        listen<PlanRunProgressPayload>("hagrid:plan-run-canceled", (ev) =>
          onTerminal(ev.payload),
        ),
      ]);
      if (!cancelled) {
        unlisten.current.push(...listeners);
      } else {
        listeners.forEach((fn) => fn());
      }
    })();

    return () => {
      cancelled = true;
      unlisten.current.forEach((fn) => fn());
      unlisten.current = [];
    };
  }, [gridId, qc]);
}
