/**
 * Persistent operational strip: batch progress, pipeline, cycle warning, cancel.
 */
import { useQueryClient } from "@tanstack/react-query";
import { useGenUiStore } from "../stores/gen-ui-store";
import {
  cancelGeneration,
  cancelPlanRun,
  type GridCycleCheck,
  type PlanRunRow,
} from "../lib/tauri";

interface Props {
  gridId: string | null;
  batchProgress: { completed: number; total: number } | null;
  pipelinePhase: string | null;
  pipelineDetail: string | null;
  cycle: GridCycleCheck | null;
  latestPlanRun: PlanRunRow | null;
}

export function RunStatusStrip({
  gridId,
  batchProgress,
  pipelinePhase,
  pipelineDetail,
  cycle,
  latestPlanRun,
}: Props) {
  const qc = useQueryClient();
  const batchBusy = useGenUiStore((s) => s.batchBusy);
  const lastRunError = useGenUiStore((s) => s.lastRunError);
  const setLastRunError = useGenUiStore((s) => s.setLastRunError);
  const activePlanRun = useGenUiStore((s) => s.activePlanRun);

  const progressText =
    batchProgress && batchProgress.total > 0
      ? `${batchProgress.completed} / ${batchProgress.total} cells`
      : null;
  const runInFocus =
    activePlanRun ??
    (latestPlanRun
      ? {
          runId: latestPlanRun.id,
          status: latestPlanRun.status,
          currentStepIndex: null,
          completedCells: latestPlanRun.completedCells,
          failedCells: latestPlanRun.failedCells,
          canceledCells: latestPlanRun.canceledCells,
          totalCells: latestPlanRun.totalCells,
        }
      : null);
  const runProgressText = runInFocus
    ? `${runInFocus.completedCells} / ${runInFocus.totalCells} cells`
    : null;
  const runStatusText = runInFocus
    ? `Run ${runInFocus.runId.slice(0, 8)} (${runInFocus.status})`
    : null;

  const showBatchLine = Boolean(progressText);
  const canCancelPlanRun =
    runInFocus != null &&
    (runInFocus.status === "running" || runInFocus.status === "queued");

  return (
    <div className="run-status-strip" role="status">
      {cycle?.cyclic ? (
        <span className="run-status-cycle err" title={cycle.message}>
          Dependency cycle — generation blocked.
        </span>
      ) : null}
      {pipelinePhase && pipelinePhase !== "idle" ? (
        <span className="run-status-pipe muted">
          Pipeline: <strong>{pipelinePhase}</strong>
          {pipelineDetail ? ` — ${pipelineDetail}` : null}
        </span>
      ) : null}
      {gridId ? (
        <span className="run-status-pipe-actions">
          <button
            type="button"
            className="btn-ghost btn-tiny"
            onClick={() => void qc.invalidateQueries({ queryKey: ["enrichmentPipeline", gridId] })}
          >
            Refresh
          </button>
        </span>
      ) : null}
      {showBatchLine ? (
        <span className="run-status-batch">Batch: {progressText}</span>
      ) : null}
      {runInFocus ? (
        <span className="run-status-batch">
          {runStatusText}
          {runInFocus.currentStepIndex != null
            ? ` · step ${runInFocus.currentStepIndex + 1}`
            : ""}
          {runProgressText ? ` · ${runProgressText}` : ""}
          {runInFocus.failedCells > 0 ? ` · failed ${runInFocus.failedCells}` : ""}
          {runInFocus.canceledCells > 0
            ? ` · canceled ${runInFocus.canceledCells}`
            : ""}
        </span>
      ) : null}
      {(batchBusy || showBatchLine) && gridId ? (
        <button
          type="button"
          className="btn-ghost btn-tiny"
          onClick={() => void cancelGeneration()}
        >
          Cancel batch
        </button>
      ) : null}
      {canCancelPlanRun ? (
        <button
          type="button"
          className="btn-ghost btn-tiny"
          onClick={() => void cancelPlanRun(runInFocus.runId)}
        >
          Cancel run
        </button>
      ) : null}
      {lastRunError ? (
        <span className="run-status-err">
          <span className="err">{lastRunError}</span>
          <button type="button" className="btn-ghost btn-tiny" onClick={() => setLastRunError(null)}>
            Dismiss
          </button>
        </span>
      ) : null}
    </div>
  );
}
