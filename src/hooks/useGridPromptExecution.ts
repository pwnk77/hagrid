/**
 * Orchestrates grid-level prompt flow: planner → schema resolution → batch generate + global prompt history.
 */
import { useCallback, useEffect, useState } from "react";
import {
  cancelGeneration,
  generateCells,
  listPromptHistory,
  recordPrompt,
  resolveSchemaPlan,
  runPlannerDraft,
  type GridState,
  type PromptHistoryRow,
} from "../lib/tauri";
import { useGenUiStore } from "../stores/gen-ui-store";

export type GridPromptExecStatus =
  | "idle"
  | "planning"
  | "resolving"
  | "generating"
  | "done"
  | "error"
  | "canceled";

export interface UseGridPromptExecutionArgs {
  grid: GridState | null;
  gridId: string | null;
  defaultModel: string;
  invalidateCells: () => void;
  resetBatchProgress: () => void;
}

function readTargetColumnNames(plan: unknown): string[] {
  if (!plan || typeof plan !== "object") return [];
  const tc = (plan as { target_columns?: unknown }).target_columns;
  if (!Array.isArray(tc)) return [];
  return tc.filter((x): x is string => typeof x === "string");
}

export function useGridPromptExecution({
  grid,
  gridId,
  defaultModel,
  invalidateCells,
  resetBatchProgress,
}: UseGridPromptExecutionArgs) {
  const [prompt, setPrompt] = useState("");
  const [targetColumnId, setTargetColumnId] = useState<string | null>(null);
  const [rowStart, setRowStart] = useState(0);
  const [rowEnd, setRowEnd] = useState(9);
  const [model, setModel] = useState(defaultModel);
  const [temperature, setTemperature] = useState(0.7);
  const [useContext, setUseContext] = useState(false);
  const [status, setStatus] = useState<GridPromptExecStatus>("idle");
  const [error, setError] = useState<string | null>(null);
  const [resolvedPlan, setResolvedPlan] = useState<unknown>(null);
  const [needsTargetPick, setNeedsTargetPick] = useState(false);
  const [history, setHistory] = useState<PromptHistoryRow[]>([]);
  const [histIdx, setHistIdx] = useState(-1);

  useEffect(() => {
    setModel(defaultModel);
  }, [defaultModel]);

  useEffect(() => {
    if (!grid) {
      setTargetColumnId(null);
      return;
    }
    const max = Math.max(0, grid.rowCount - 1);
    setRowStart((s) => Math.min(s, max));
    setRowEnd((e) => Math.min(Math.max(e, 0), Math.min(9, max)));
    setTargetColumnId((prev) =>
      prev && grid.columns.some((c) => c.id === prev)
        ? prev
        : (grid.columns[0]?.id ?? null),
    );
  }, [grid]);

  useEffect(() => {
    if (!gridId) return;
    void listPromptHistory(gridId, 50).then(setHistory).catch(() => setHistory([]));
  }, [gridId]);

  const cancel = useCallback(async () => {
    try {
      await cancelGeneration();
      setStatus("canceled");
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    }
  }, []);

  const execute = useCallback(async () => {
    const fail = (msg: string) => {
      setError(msg);
      setStatus("error");
      useGenUiStore.getState().setLastRunError(msg);
    };

    if (!grid || !gridId) {
      fail("No grid loaded");
      return;
    }
    const colNames = grid.columns.map((c) => c.name);
    const text = prompt.trim();
    if (!text) {
      fail("Enter a prompt");
      return;
    }
    if (!targetColumnId) {
      fail("Select a target column");
      return;
    }

    const maxRow = Math.max(0, grid.rowCount - 1);
    let rs = Math.min(Math.max(0, rowStart), maxRow);
    let re = Math.min(Math.max(0, rowEnd), maxRow);
    if (re < rs) {
      const t = rs;
      rs = re;
      re = t;
    }

    setError(null);
    useGenUiStore.getState().setLastRunError(null);
    setNeedsTargetPick(false);
    setResolvedPlan(null);
    resetBatchProgress();
    setStatus("planning");
    useGenUiStore.getState().setBatchBusy(true);

    try {
      const plannerJson = await runPlannerDraft(colNames, text);
      setStatus("resolving");
      const plan = await resolveSchemaPlan(colNames, plannerJson);
      setResolvedPlan(plan);

      const targets = readTargetColumnNames(plan);
      let effectiveColumnId = targetColumnId;

      if (targets.length === 1) {
        const col = grid.columns.find((c) => c.name === targets[0]);
        if (col) {
          effectiveColumnId = col.id;
          setTargetColumnId(col.id);
          setNeedsTargetPick(false);
        } else {
          setNeedsTargetPick(true);
        }
      } else if (targets.length === 0) {
        setNeedsTargetPick(true);
      } else {
        setNeedsTargetPick(true);
      }

      if (!grid.columns.some((c) => c.id === effectiveColumnId)) {
        fail("Pick a valid target column for this grid.");
        return;
      }

      setStatus("generating");
      await generateCells({
        gridId,
        columnId: effectiveColumnId,
        rowStart: rs,
        rowEnd: re,
        prompt: text,
        model,
        temperature,
        useContext,
      });
      await recordPrompt(gridId, null, text);
      invalidateCells();
      void listPromptHistory(gridId, 50).then(setHistory).catch(() => {});
      setStatus("done");
      useGenUiStore.getState().setLastRunError(null);
    } catch (e) {
      const msg = e instanceof Error ? e.message : String(e);
      setError(msg);
      setStatus("error");
      useGenUiStore.getState().setLastRunError(msg);
    } finally {
      useGenUiStore.getState().setBatchBusy(false);
    }
  }, [
    grid,
    gridId,
    prompt,
    targetColumnId,
    rowStart,
    rowEnd,
    model,
    temperature,
    useContext,
    invalidateCells,
    resetBatchProgress,
  ]);

  const applyHistoryEntry = useCallback((h: PromptHistoryRow) => {
    setPrompt(h.promptText);
    setHistIdx(-1);
  }, []);

  return {
    prompt,
    setPrompt,
    targetColumnId,
    setTargetColumnId,
    rowStart,
    setRowStart,
    rowEnd,
    setRowEnd,
    model,
    setModel,
    temperature,
    setTemperature,
    useContext,
    setUseContext,
    status,
    error,
    resolvedPlan,
    needsTargetPick,
    execute,
    cancel,
    history,
    histIdx,
    setHistIdx,
    applyHistoryEntry,
  };
}
