/**
 * Run status strip: shows tool phases (planning → retrieval → generating → validating → writing),
 * progress, and cancel controls.
 */
import { useQueryClient } from "@tanstack/react-query";
import { useGenUiStore } from "../stores/gen-ui-store";
import {
  cancelGeneration,
  cancelPlanRun,
  cancelHagridRun,
  type GridCycleCheck,
  type PlanRunRow,
  type HagridRunProgress,
} from "../lib/tauri";

interface Props {
  gridId: string | null;
  batchProgress: { completed: number; total: number } | null;
  pipelinePhase: string | null;
  pipelineDetail: string | null;
  cycle: GridCycleCheck | null;
  latestPlanRun: PlanRunRow | null;
  hagridRunProgress?: HagridRunProgress | null;
}

const PHASE_LABELS: Record<string, { label: string; icon: string }> = {
  planning: { label: "Planning", icon: "📋" },
  retrieving: { label: "Retrieving context", icon: "🔍" },
  generating: { label: "Generating cells", icon: "⚡" },
  validating: { label: "Validating output", icon: "✓" },
  writing: { label: "Writing cells", icon: "💾" },
  completed: { label: "Completed", icon: "✅" },
  failed: { label: "Failed", icon: "❌" },
  canceled: { label: "Canceled", icon: "⏹" },
};

export function RunStatusStrip({
  gridId,
  batchProgress,
  pipelinePhase,
  pipelineDetail,
  cycle,
  latestPlanRun,
  hagridRunProgress,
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

  const hagridRun = hagridRunProgress;
  const activePhase = hagridRun?.phase ?? hagridRun?.status ?? runInFocus?.status;
  const phaseInfo = activePhase ? PHASE_LABELS[activePhase] : null;

  const isRunning = hagridRun 
    ? ["planning", "retrieving", "generating", "validating", "writing"].includes(hagridRun.status)
    : (runInFocus?.status === "running" || runInFocus?.status === "queued");

  const showBatchLine = Boolean(progressText);
  const canCancelPlanRun =
    runInFocus != null &&
    (runInFocus.status === "running" || runInFocus.status === "queued");
  const canCancelHagridRun =
    hagridRun != null && isRunning;

  const handleCancel = async () => {
    try {
      if (hagridRun) {
        await cancelHagridRun(hagridRun.runId);
      } else if (runInFocus) {
        await cancelPlanRun(runInFocus.runId);
      } else {
        await cancelGeneration();
      }
    } catch (e) {
      console.error("Cancel failed:", e);
    }
  };

  const cellProgress = hagridRun
    ? `${hagridRun.completedCells} / ${hagridRun.totalCells}`
    : runInFocus
      ? `${runInFocus.completedCells} / ${runInFocus.totalCells}`
      : null;

  const failedCount = hagridRun?.failedCells ?? runInFocus?.failedCells ?? 0;
  const canceledCount = hagridRun?.canceledCells ?? runInFocus?.canceledCells ?? 0;

  return (
    <div className="run-status-strip" role="status">
      {/* Dependency cycle warning */}
      {cycle?.cyclic ? (
        <span className="run-status-cycle err" title={cycle.message}>
          <CycleIcon />
          Dependency cycle — generation blocked.
        </span>
      ) : null}

      {/* Hagrid run status with tool phases */}
      {hagridRun || runInFocus ? (
        <div className="run-status-hagrid">
          {/* Phase indicator */}
          {phaseInfo && (
            <span className={`run-status-phase ${isRunning ? "active" : ""}`}>
              <span className="run-phase-icon">{phaseInfo.icon}</span>
              <span className="run-phase-label">{phaseInfo.label}</span>
            </span>
          )}

          {/* Progress */}
          {cellProgress && (
            <span className="run-status-progress">
              {cellProgress} cells
            </span>
          )}

          {/* Failures */}
          {failedCount > 0 && (
            <span className="run-status-failed">
              {failedCount} failed
            </span>
          )}
          {canceledCount > 0 && (
            <span className="run-status-canceled">
              {canceledCount} canceled
            </span>
          )}

          {/* Cancel button */}
          {(canCancelHagridRun || canCancelPlanRun) && (
            <button
              type="button"
              className="btn-ghost btn-tiny btn-cancel"
              onClick={() => void handleCancel()}
            >
              <StopIcon />
              Cancel
            </button>
          )}
        </div>
      ) : null}

      {/* Legacy pipeline phase */}
      {pipelinePhase && pipelinePhase !== "idle" && !hagridRun && !runInFocus ? (
        <span className="run-status-pipe muted">
          Pipeline: <strong>{pipelinePhase}</strong>
          {pipelineDetail ? ` — ${pipelineDetail}` : null}
        </span>
      ) : null}

      {/* Refresh button */}
      {gridId && !isRunning ? (
        <span className="run-status-pipe-actions">
          <button
            type="button"
            className="btn-ghost btn-tiny"
            onClick={() => void qc.invalidateQueries({ queryKey: ["enrichmentPipeline", gridId] })}
          >
            <RefreshIcon />
          </button>
        </span>
      ) : null}

      {/* Legacy batch progress */}
      {showBatchLine && !hagridRun && !runInFocus ? (
        <span className="run-status-batch">Batch: {progressText}</span>
      ) : null}

      {/* Legacy cancel buttons */}
      {(batchBusy || showBatchLine) && gridId && !hagridRun && !runInFocus ? (
        <button
          type="button"
          className="btn-ghost btn-tiny"
          onClick={() => void cancelGeneration()}
        >
          Cancel batch
        </button>
      ) : null}

      {/* Error display */}
      {lastRunError ? (
        <span className="run-status-err">
          <ErrorIcon />
          <span className="err">{lastRunError}</span>
          <button type="button" className="btn-ghost btn-tiny" onClick={() => setLastRunError(null)}>
            Dismiss
          </button>
        </span>
      ) : null}
    </div>
  );
}

/* === Icons === */
function CycleIcon() {
  return (
    <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2">
      <path d="M12 2v4M12 18v4M4.93 4.93l2.83 2.83M16.24 16.24l2.83 2.83M2 12h4M18 12h4M4.93 19.07l2.83-2.83M16.24 7.76l2.83-2.83" />
    </svg>
  );
}

function StopIcon() {
  return (
    <svg width="12" height="12" viewBox="0 0 24 24" fill="currentColor">
      <rect x="4" y="4" width="16" height="16" rx="2" />
    </svg>
  );
}

function RefreshIcon() {
  return (
    <svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2">
      <path d="M23 4v6h-6M1 20v-6h6" />
      <path d="M3.51 9a9 9 0 0114.85-3.36L23 10M1 14l4.64 4.36A9 9 0 0020.49 15" />
    </svg>
  );
}

function ErrorIcon() {
  return (
    <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2">
      <circle cx="12" cy="12" r="10" />
      <line x1="12" y1="8" x2="12" y2="12" />
      <line x1="12" y1="16" x2="12.01" y2="16" />
    </svg>
  );
}
