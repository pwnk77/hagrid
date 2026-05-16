/**
 * Minimalist grid prompt bar with action buttons on the right.
 * AI config lives in Settings; this handles prompt input and grid actions.
 */
import { useRef, useState, type KeyboardEvent } from "react";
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
  onRefresh?: () => void;
  onToggleContext?: () => void;
  onImport?: () => void;
  onExport?: () => void;
}

export function GridPromptBar({
  grid,
  gridId,
  defaultModel,
  invalidateCells,
  resetBatchProgress,
  batchProgress,
  onRefresh,
  onToggleContext,
  onImport,
  onExport,
}: Props) {
  const [showTargetMenu, setShowTargetMenu] = useState(false);
  const [showRowMenu, setShowRowMenu] = useState(false);
  const targetRef = useRef<HTMLDivElement>(null);
  const rowRef = useRef<HTMLDivElement>(null);
  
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
    if (e.key === "Enter" && (e.metaKey || e.ctrlKey)) {
      e.preventDefault();
      if (!busy && grid.rowCount > 0) {
        void exec.execute();
      }
      return;
    }
    if (e.key === "ArrowUp" && exec.history.length > 0 && !mentionOpen) {
      e.preventDefault();
      const next = Math.min(exec.histIdx + 1, exec.history.length - 1);
      exec.setHistIdx(next);
      exec.applyHistoryEntry(exec.history[next]!);
    }
    if (e.key === "ArrowDown" && exec.history.length > 0 && exec.histIdx >= 0 && !mentionOpen) {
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

  const progressPct = batchProgress && batchProgress.total > 0
    ? Math.round((batchProgress.completed / batchProgress.total) * 100)
    : null;

  const targetCol = grid.columns.find((c) => c.id === exec.targetColumnId);

  return (
    <section className="prompt-bar" aria-label="Grid prompt">
      {/* Main Prompt Area */}
      <div className="prompt-container">
        <div className="prompt-input-wrap">
          <textarea
            className="prompt-input"
            rows={1}
            placeholder="Describe what to generate... Use @ColumnName to reference columns"
            value={exec.prompt}
            disabled={busy}
            onChange={(e) => {
              onPromptChange(e.target.value, e.target.selectionStart ?? 0);
              e.target.style.height = "auto";
              e.target.style.height = Math.min(e.target.scrollHeight, 100) + "px";
            }}
            onSelect={(e) =>
              onPromptChange(
                (e.target as HTMLTextAreaElement).value,
                (e.target as HTMLTextAreaElement).selectionStart ?? 0,
              )
            }
            onKeyDown={onPromptKeyDown}
            onFocus={(e) => {
              e.target.style.height = "auto";
              e.target.style.height = Math.min(e.target.scrollHeight, 100) + "px";
            }}
          />
          
          {/* @ Mention Menu */}
          {mentionOpen && mentionChoices.length > 0 && (
            <div className="prompt-mention-menu">
              <div className="prompt-mention-header">
                <ColumnIcon />
                <span>Columns</span>
              </div>
              <ul className="prompt-mention-list">
                {mentionChoices.map((name) => {
                  const col = grid.columns.find(c => c.name === name);
                  return (
                    <li key={name}>
                      <button
                        type="button"
                        onClick={() => insertMention(exec.prompt, exec.setPrompt, name)}
                      >
                        <span className="prompt-mention-name">@{name}</span>
                        <span className="prompt-mention-type">{col?.colType || "string"}</span>
                      </button>
                    </li>
                  );
                })}
              </ul>
            </div>
          )}
        </div>

        {/* Bottom Action Bar */}
        <div className="prompt-actions">
          <div className="prompt-actions-left">
            {/* Target Column Selector */}
            <div className="prompt-selector" ref={targetRef}>
              <button
                type="button"
                className="prompt-selector-btn"
                onClick={() => { setShowTargetMenu(!showTargetMenu); setShowRowMenu(false); }}
                disabled={busy}
              >
                <span className="prompt-selector-label">→</span>
                <span className="prompt-selector-value">{targetCol?.name || "Target"}</span>
                <ChevronIcon />
              </button>
              {showTargetMenu && (
                <div className="prompt-selector-menu">
                  {grid.columns.map((c) => (
                    <button
                      key={c.id}
                      className={c.id === exec.targetColumnId ? "active" : ""}
                      onClick={() => {
                        exec.setTargetColumnId(c.id);
                        setShowTargetMenu(false);
                      }}
                    >
                      {c.name}
                    </button>
                  ))}
                </div>
              )}
            </div>

            {/* Row Range Selector */}
            <div className="prompt-selector" ref={rowRef}>
              <button
                type="button"
                className="prompt-selector-btn"
                onClick={() => { setShowRowMenu(!showRowMenu); setShowTargetMenu(false); }}
                disabled={busy}
              >
                <span className="prompt-selector-label">#</span>
                <span className="prompt-selector-value">{exec.rowStart}–{exec.rowEnd}</span>
                <ChevronIcon />
              </button>
              {showRowMenu && (
                <div className="prompt-selector-menu prompt-row-menu">
                  <div className="prompt-row-inputs">
                    <label>
                      <span>From</span>
                      <input
                        type="number"
                        min={0}
                        max={grid.rowCount - 1}
                        value={exec.rowStart}
                        onChange={(e) => exec.setRowStart(Number(e.target.value))}
                      />
                    </label>
                    <label>
                      <span>To</span>
                      <input
                        type="number"
                        min={0}
                        max={grid.rowCount - 1}
                        value={exec.rowEnd}
                        onChange={(e) => exec.setRowEnd(Number(e.target.value))}
                      />
                    </label>
                  </div>
                  <div className="prompt-row-presets">
                    <button onClick={() => { exec.setRowStart(0); exec.setRowEnd(grid.rowCount - 1); }}>
                      All rows
                    </button>
                    <button onClick={() => { exec.setRowStart(0); exec.setRowEnd(Math.min(9, grid.rowCount - 1)); }}>
                      First 10
                    </button>
                    <button onClick={() => setShowRowMenu(false)}>
                      Done
                    </button>
                  </div>
                </div>
              )}
            </div>

            {/* Status */}
            {exec.status !== "idle" && exec.status !== "done" && (
              <div className="prompt-status">
                <span className="prompt-status-dot" />
                <span>{exec.status}</span>
              </div>
            )}
            {progressPct !== null && (
              <div className="prompt-progress">
                <div className="prompt-progress-bar">
                  <div className="prompt-progress-fill" style={{ width: `${progressPct}%` }} />
                </div>
                <span>{progressPct}%</span>
              </div>
            )}
          </div>

          <div className="prompt-actions-right">
            {/* Grid Actions */}
            {onToggleContext && (
              <button
                type="button"
                className="prompt-action-btn"
                onClick={onToggleContext}
                title="Context"
              >
                <ContextIcon />
              </button>
            )}
            {onImport && (
              <button
                type="button"
                className="prompt-action-btn"
                onClick={onImport}
                title="Import CSV"
              >
                <ImportIcon />
              </button>
            )}
            {onExport && (
              <button
                type="button"
                className="prompt-action-btn"
                onClick={onExport}
                title="Export"
              >
                <ExportIcon />
              </button>
            )}
            {onRefresh && (
              <button
                type="button"
                className="prompt-action-btn"
                onClick={onRefresh}
                title="Refresh"
              >
                <RefreshIcon />
              </button>
            )}

            <div className="prompt-action-divider" />

            {/* Run/Cancel */}
            {busy ? (
              <button
                type="button"
                className="prompt-run-btn prompt-cancel-btn"
                onClick={() => void exec.cancel()}
              >
                <StopIcon />
                <span>Stop</span>
              </button>
            ) : (
              <button
                type="button"
                className="prompt-run-btn"
                disabled={grid.rowCount === 0 || !exec.prompt.trim()}
                onClick={() => void exec.execute()}
                title="⌘↵"
              >
                <PlayIcon />
                <span>Run</span>
              </button>
            )}
          </div>
        </div>
      </div>

      {/* Plan Preview */}
      {exec.resolvedPlan && (
        <div className="prompt-preview">
          <span className="prompt-preview-badge">{exec.resolvedPlan.operation}</span>
          <span>{exec.resolvedPlan.rowEnd - exec.resolvedPlan.rowStart + 1} rows</span>
          <span>·</span>
          <span>{exec.resolvedPlan.estimatedCalls} calls</span>
          {exec.resolvedPlan.warnings.length > 0 && (
            <span className="prompt-preview-warning">
              <WarningIcon />
              {exec.resolvedPlan.warnings.length}
            </span>
          )}
        </div>
      )}

      {/* Action Hints */}
      {exec.needsTargetPick && (
        <div className="prompt-hint">
          <span>Multiple targets.</span>
          <button type="button" onClick={() => void exec.execute(true)}>Use selected</button>
        </div>
      )}
      {exec.needsColumnCreation && (
        <div className="prompt-hint">
          <span>New column proposed.</span>
          <button
            type="button"
            onClick={async () => {
              const createdId = await exec.createProposedColumn();
              if (createdId) {
                void exec.execute(true, createdId);
              }
            }}
          >
            Create
          </button>
        </div>
      )}
      {exec.error && (
        <div className="prompt-error">
          <WarningIcon />
          <span>{exec.error}</span>
        </div>
      )}
    </section>
  );
}

/* === Icons === */
function ColumnIcon() {
  return (
    <svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2">
      <path d="M12 3v18M3 3h18v18H3z" />
    </svg>
  );
}

function ChevronIcon() {
  return (
    <svg width="10" height="10" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2">
      <path d="M6 9l6 6 6-6" />
    </svg>
  );
}

function ContextIcon() {
  return (
    <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2">
      <path d="M14 2H6a2 2 0 00-2 2v16a2 2 0 002 2h12a2 2 0 002-2V8z" />
      <path d="M14 2v6h6M16 13H8M16 17H8M10 9H8" />
    </svg>
  );
}

function ImportIcon() {
  return (
    <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2">
      <path d="M21 15v4a2 2 0 01-2 2H5a2 2 0 01-2-2v-4M17 8l-5-5-5 5M12 3v12" />
    </svg>
  );
}

function ExportIcon() {
  return (
    <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2">
      <path d="M21 15v4a2 2 0 01-2 2H5a2 2 0 01-2-2v-4M7 10l5 5 5-5M12 15V3" />
    </svg>
  );
}

function RefreshIcon() {
  return (
    <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2">
      <path d="M23 4v6h-6M1 20v-6h6" />
      <path d="M3.51 9a9 9 0 0114.85-3.36L23 10M1 14l4.64 4.36A9 9 0 0020.49 15" />
    </svg>
  );
}

function PlayIcon() {
  return (
    <svg width="12" height="12" viewBox="0 0 24 24" fill="currentColor">
      <polygon points="5 3 19 12 5 21 5 3" />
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

function WarningIcon() {
  return (
    <svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2">
      <path d="M10.29 3.86L1.82 18a2 2 0 001.71 3h16.94a2 2 0 001.71-3L13.71 3.86a2 2 0 00-3.42 0z" />
      <line x1="12" y1="9" x2="12" y2="13" />
      <line x1="12" y1="17" x2="12.01" y2="17" />
    </svg>
  );
}
