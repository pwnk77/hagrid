import { type KeyboardEvent } from "react";
import { useColumnMentionMenu } from "../../hooks/useColumnMentionMenu";
import { useGridPromptExecution } from "../../hooks/useGridPromptExecution";
import type { GridState } from "../../lib/tauri";

interface Props {
  grid: GridState;
  gridId: string;
  defaultModel: string;
  invalidateCells: () => void;
  resetBatchProgress: () => void;
  batchProgress: { completed: number; total: number } | null;
}

export function GridPromptBar({
  grid,
  gridId,
  defaultModel,
  invalidateCells,
  resetBatchProgress,
  batchProgress,
}: Props) {
  const columnNames = grid.columns.map((c) => c.name);
  const {
    mentionOpen,
    mentionChoices,
    onPromptChange: onPromptChangeMention,
    insertMention,
  } = useColumnMentionMenu(columnNames);

  const exec = useGridPromptExecution({
    grid,
    gridId,
    defaultModel,
    invalidateCells,
    resetBatchProgress,
  });

  const busy =
    exec.status === "planning" ||
    exec.status === "resolving" ||
    exec.status === "generating";

  function onPromptChange(text: string, caret: number) {
    exec.setHistIdx(-1);
    onPromptChangeMention(text, caret, exec.setPrompt);
  }

  function onPromptKeyDown(e: KeyboardEvent<HTMLTextAreaElement>) {
    if (e.key === "ArrowUp" && exec.history.length > 0) {
      e.preventDefault();
      const next = Math.min(exec.histIdx + 1, exec.history.length - 1);
      exec.setHistIdx(next);
      exec.applyHistoryEntry(exec.history[next]!);
    }
    if (e.key === "ArrowDown" && exec.history.length > 0 && exec.histIdx >= 0) {
      e.preventDefault();
      const next = exec.histIdx - 1;
      if (next < 0) {
        exec.setHistIdx(-1);
        exec.setPrompt("");
      } else {
        exec.setHistIdx(next);
        exec.applyHistoryEntry(exec.history[next]!);
      }
    }
  }

  const progressLabel =
    batchProgress && batchProgress.total > 0
      ? `${batchProgress.completed} / ${batchProgress.total} cells`
      : null;

  return (
    <section className="grid-prompt-bar" aria-label="Grid prompt">
      <div className="grid-prompt-bar-main">
        <label className="grid-prompt-mention-wrap mention-wrap">
          <span className="grid-prompt-label">Grid prompt (@ columns · ↑↓ history)</span>
          <textarea
            className="grid-prompt-input"
            rows={2}
            placeholder='e.g. Based on @Topic, fill @Notes'
            value={exec.prompt}
            disabled={busy}
            onChange={(e) =>
              onPromptChange(e.target.value, e.target.selectionStart ?? 0)
            }
            onSelect={(e) =>
              onPromptChange(
                (e.target as HTMLTextAreaElement).value,
                (e.target as HTMLTextAreaElement).selectionStart ?? 0,
              )
            }
            onKeyUp={(e) =>
              onPromptChange(
                (e.target as HTMLTextAreaElement).value,
                (e.target as HTMLTextAreaElement).selectionStart ?? 0,
              )
            }
            onKeyDown={onPromptKeyDown}
          />
          {mentionOpen && mentionChoices.length > 0 ? (
            <ul className="mention-menu" role="listbox">
              {mentionChoices.map((n) => (
                <li key={n}>
                  <button
                    type="button"
                    onClick={() => insertMention(exec.prompt, exec.setPrompt, n)}
                  >
                    @{n}
                  </button>
                </li>
              ))}
            </ul>
          ) : null}
        </label>
        <div className="grid-prompt-controls">
          <label>
            Target column
            <select
              value={exec.targetColumnId ?? ""}
              disabled={busy}
              onChange={(e) => exec.setTargetColumnId(e.target.value || null)}
            >
              {grid.columns.map((c) => (
                <option key={c.id} value={c.id}>
                  {c.name}
                </option>
              ))}
            </select>
          </label>
          <label>
            Row start
            <input
              type="number"
              min={0}
              max={Math.max(0, grid.rowCount - 1)}
              value={exec.rowStart}
              disabled={busy}
              onChange={(e) => exec.setRowStart(Number(e.target.value))}
            />
          </label>
          <label>
            Row end
            <input
              type="number"
              min={0}
              max={Math.max(0, grid.rowCount - 1)}
              value={exec.rowEnd}
              disabled={busy}
              onChange={(e) => exec.setRowEnd(Number(e.target.value))}
            />
          </label>
          <label>
            Model
            <input
              value={exec.model}
              disabled={busy}
              onChange={(e) => exec.setModel(e.target.value)}
            />
          </label>
          <label className="grid-prompt-temp">
            Temp ({exec.temperature.toFixed(2)})
            <input
              type="range"
              min={0}
              max={1.5}
              step={0.05}
              value={exec.temperature}
              disabled={busy}
              onChange={(e) => exec.setTemperature(Number(e.target.value))}
            />
          </label>
          <label className="check-row grid-prompt-ctx">
            <input
              type="checkbox"
              checked={exec.useContext}
              disabled={busy}
              onChange={(e) => exec.setUseContext(e.target.checked)}
            />
            Context
          </label>
          <div className="grid-prompt-actions">
            <button
              type="button"
              className="btn-primary"
              disabled={busy || grid.rowCount === 0}
              onClick={() => void exec.execute()}
            >
              {busy ? `${exec.status}…` : "Run plan"}
            </button>
            <button
              type="button"
              disabled={!busy}
              onClick={() => void exec.cancel()}
            >
              Cancel batch
            </button>
            {exec.needsTargetPick ? (
              <button
                type="button"
                disabled={busy || grid.rowCount === 0}
                onClick={() => void exec.execute(true)}
              >
                Use selected target
              </button>
            ) : null}
            {exec.needsColumnCreation ? (
              <button
                type="button"
                disabled={busy}
                onClick={() => void exec.createProposedColumn()}
              >
                Create proposed column
              </button>
            ) : null}
          </div>
        </div>
      </div>
      {exec.resolvedPlan ? (
        <div className="grid-prompt-preview muted" role="status">
          <span>
            {exec.resolvedPlan.operation} · rows {exec.resolvedPlan.rowStart}-
            {exec.resolvedPlan.rowEnd} · calls {exec.resolvedPlan.estimatedCalls}
          </span>
          <span>
            target:{" "}
            {exec.resolvedPlan.targetColumns.map((t) => t.name).join(", ") ||
              "(none selected)"}
          </span>
          {exec.resolvedPlan.proposedColumns.length > 0 ? (
            <span>
              proposed:{" "}
              {exec.resolvedPlan.proposedColumns.map((p) => p.name).join(", ")}
            </span>
          ) : null}
          {exec.resolvedPlan.sourceColumns.length > 0 ? (
            <span>
              sources: {exec.resolvedPlan.sourceColumns.map((s) => s.name).join(", ")}
            </span>
          ) : null}
          <span>
            preflight: {exec.resolvedPlan.preflight.model} via{" "}
            {exec.resolvedPlan.preflight.provider}
          </span>
          {exec.resolvedPlan.warnings.length > 0 ? (
            <span>
              warnings:{" "}
              {exec.resolvedPlan.warnings.map((w) => w.message).join(" | ")}
            </span>
          ) : null}
        </div>
      ) : null}
      {exec.useContext && exec.contextPreview ? (
        <div className="grid-prompt-preview muted" role="status">
          <span>retrieval mode: {exec.contextPreview.mode}</span>
          {exec.contextPreview.chunks.length === 0 ? (
            <span>no chunks matched current prompt</span>
          ) : (
            exec.contextPreview.chunks.map((c) => (
              <span key={c.chunkId}>
                {c.sourceName} ({c.score.toFixed(3)}): {c.text.slice(0, 120)}
              </span>
            ))
          )}
        </div>
      ) : null}
      {exec.needsTargetPick ? (
        <p className="grid-prompt-hint muted">
          Planner could not resolve a single target. Pick the target above, then use selected target.
        </p>
      ) : null}
      {exec.needsColumnCreation ? (
        <p className="grid-prompt-hint muted">
          This plan proposes a new column. Create it explicitly before running.
        </p>
      ) : null}
      <div className="grid-prompt-status">
        {exec.error ? <span className="err">{exec.error}</span> : null}
        {!exec.error && exec.status === "done" ? (
          <span className="muted">Last run finished.</span>
        ) : null}
        {!exec.error && exec.status === "canceled" ? (
          <span className="muted">Canceled.</span>
        ) : null}
        {progressLabel ? (
          <span className="muted">Progress: {progressLabel}</span>
        ) : null}
      </div>
    </section>
  );
}
