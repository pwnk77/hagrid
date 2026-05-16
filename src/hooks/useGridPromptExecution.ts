/**
 * Orchestrates grid-level prompt flow: preview plan -> optional column confirmation -> batch generate.
 */
import { useCallback, useEffect, useState } from "react";
import {
  cancelGeneration,
  cancelPlanRun,
  confirmPlanColumn,
  executeGridPromptPlan,
  listPromptHistory,
  previewRetrievedContext,
  previewGridPromptPlan,
  recordPrompt,
  type ExecutablePlan,
  type GridState,
  type PromptHistoryRow,
  type RetrievedContextPreview,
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
  const [resolvedPlan, setResolvedPlan] = useState<ExecutablePlan | null>(null);
  const [needsTargetPick, setNeedsTargetPick] = useState(false);
  const [needsColumnCreation, setNeedsColumnCreation] = useState(false);
  const [activeRunId, setActiveRunId] = useState<string | null>(null);
  const [contextPreview, setContextPreview] =
    useState<RetrievedContextPreview | null>(null);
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

  useEffect(() => {
    if (!gridId || !useContext || !prompt.trim()) {
      setContextPreview(null);
      return;
    }
    const timer = setTimeout(() => {
      void previewRetrievedContext({
        gridId,
        prompt: prompt.trim(),
        rowIndex: rowStart,
        limit: 4,
      })
        .then(setContextPreview)
        .catch(() => setContextPreview(null));
    }, 250);
    return () => clearTimeout(timer);
  }, [gridId, useContext, prompt, rowStart]);

  const cancel = useCallback(async () => {
    try {
      if (activeRunId) {
        await cancelPlanRun(activeRunId);
      } else {
        await cancelGeneration();
      }
      setStatus("canceled");
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    }
  }, [activeRunId]);

  const execute = useCallback(async (confirmedTarget = false, overrideTargetId?: string) => {
    const fail = (msg: string) => {
      setError(msg);
      setStatus("error");
      useGenUiStore.getState().setLastRunError(msg);
    };

    if (!grid || !gridId) {
      fail("No grid loaded");
      return;
    }
    const text = prompt.trim();
    if (!text) {
      fail("Enter a prompt");
      return;
    }

    setError(null);
    useGenUiStore.getState().setLastRunError(null);
    if (!confirmedTarget) {
      setNeedsTargetPick(false);
      setNeedsColumnCreation(false);
    }
    setResolvedPlan(null);
    resetBatchProgress();
    setStatus("planning");
    useGenUiStore.getState().setBatchBusy(true);

    const effectiveTargetId = overrideTargetId ?? (confirmedTarget ? targetColumnId : null);

    try {
      setStatus("resolving");
      const plan = await previewGridPromptPlan({
        gridId,
        prompt: text,
        rowStart,
        rowEnd,
        targetColumnId: effectiveTargetId,
        allowNewColumns: false,
        useContext,
      });
      setResolvedPlan(plan);
      setNeedsTargetPick(
        plan.warnings.some(
          (w) =>
            w.code === "ambiguous_targets" ||
            w.code === "multiple_unresolved_targets" ||
            w.code === "no_target_resolved",
        ),
      );
      const columnCreationNeeded =
        plan.proposedColumns.length > 0 &&
        !plan.targetColumns.length &&
        !confirmedTarget;
      setNeedsColumnCreation(columnCreationNeeded);

      // Filter out confirmation_required_new_column if we're handling it via needsColumnCreation
      const blockersToCheck = plan.warnings.filter(
        (w) =>
          w.blocking &&
          !(columnCreationNeeded && w.code === "confirmation_required_new_column"),
      );
      if (blockersToCheck.length > 0) {
        const msg = blockersToCheck.map((w) => w.message).join(" ");
        fail(msg);
        return;
      }

      // If column creation is needed, pause here and let user confirm
      if (columnCreationNeeded) {
        setStatus("idle");
        useGenUiStore.getState().setBatchBusy(false);
        return;
      }

      let effectiveColumnId = plan.targetColumns[0]?.id ?? targetColumnId;
      if (!effectiveColumnId && plan.proposedColumns.length > 0) {
        fail("Create the proposed column before running this plan.");
        return;
      }
      if (!effectiveColumnId) {
        fail("Pick a valid target column for this grid.");
        return;
      }

      setStatus("generating");
      const run = await executeGridPromptPlan(plan);
      setActiveRunId(run.run.id);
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
      setActiveRunId(null);
    }
  }, [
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
    grid,
  ]);

  const createProposedColumn = useCallback(async (): Promise<string | null> => {
    if (!grid || !gridId || !resolvedPlan || resolvedPlan.proposedColumns.length === 0) {
      return null;
    }
    const proposed = resolvedPlan.proposedColumns[0]!;
    try {
      const created = await confirmPlanColumn({
        gridId,
        name: proposed.name,
        colType: proposed.colType,
        dependsOn: resolvedPlan.sourceColumns
          .map((s) => s.id)
          .filter((id): id is string => Boolean(id)),
      });
      setTargetColumnId(created.column.id);
      setNeedsColumnCreation(false);
      setError(null);
      return created.column.id;
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
      setStatus("error");
      return null;
    }
  }, [grid, gridId, resolvedPlan]);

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
    needsColumnCreation,
    execute,
    cancel,
    createProposedColumn,
    activeRunId,
    contextPreview,
    history,
    histIdx,
    setHistIdx,
    applyHistoryEntry,
  };
}
