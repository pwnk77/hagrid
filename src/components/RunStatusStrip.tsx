/**
 * Persistent operational strip: batch progress, pipeline, cycle warning, cancel.
 */
import { useQueryClient } from "@tanstack/react-query";
import { useGenUiStore } from "../stores/gen-ui-store";
import {
  cancelGeneration,
  pauseEnrichmentPipeline,
  resumeEnrichmentPipeline,
  startEnrichmentPipeline,
  stopEnrichmentPipeline,
  type GridCycleCheck,
} from "../lib/tauri";

interface Props {
  gridId: string | null;
  batchProgress: { completed: number; total: number } | null;
  pipelinePhase: string | null;
  pipelineDetail: string | null;
  cycle: GridCycleCheck | null;
}

export function RunStatusStrip({
  gridId,
  batchProgress,
  pipelinePhase,
  pipelineDetail,
  cycle,
}: Props) {
  const qc = useQueryClient();
  const batchBusy = useGenUiStore((s) => s.batchBusy);
  const lastRunError = useGenUiStore((s) => s.lastRunError);
  const setLastRunError = useGenUiStore((s) => s.setLastRunError);

  const progressText =
    batchProgress && batchProgress.total > 0
      ? `${batchProgress.completed} / ${batchProgress.total} cells`
      : null;

  const showBatchLine = Boolean(progressText);

  async function refreshPipeline() {
    if (!gridId) return;
    await qc.invalidateQueries({ queryKey: ["enrichmentPipeline", gridId] });
  }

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
            onClick={() => void startEnrichmentPipeline(gridId).then(refreshPipeline)}
          >
            Start
          </button>
          <button
            type="button"
            className="btn-ghost btn-tiny"
            onClick={() => void pauseEnrichmentPipeline(gridId).then(refreshPipeline)}
          >
            Pause
          </button>
          <button
            type="button"
            className="btn-ghost btn-tiny"
            onClick={() => void resumeEnrichmentPipeline(gridId).then(refreshPipeline)}
          >
            Resume
          </button>
          <button
            type="button"
            className="btn-ghost btn-tiny"
            onClick={() => void stopEnrichmentPipeline(gridId).then(refreshPipeline)}
          >
            Stop
          </button>
        </span>
      ) : null}
      {showBatchLine ? (
        <span className="run-status-batch">Batch: {progressText}</span>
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
