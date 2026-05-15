import { useEffect, useState, type KeyboardEvent } from "react";
import { useColumnMentionMenu } from "../../hooks/useColumnMentionMenu";
import {
  generateSingleCell,
  listPromptHistory,
  recordPrompt,
  type PromptHistoryRow,
} from "../../lib/tauri";
import type { SingleCellGenerationRequest } from "../../lib/tauri";

interface Props {
  open: boolean;
  onClose: () => void;
  gridId: string;
  rowIndex: number;
  columnId: string;
  columnName: string;
  /** Column names for @ autocomplete */
  columnNames: string[];
  defaultModel?: string;
  onDone: () => void;
}

export function GenerateDialog({
  open,
  onClose,
  gridId,
  rowIndex,
  columnId,
  columnName,
  columnNames,
  defaultModel = "openai/gpt-4o-mini",
  onDone,
}: Props) {
  const [prompt, setPrompt] = useState(
    `Fill the "${columnName}" cell for this row in one short phrase.`,
  );
  const [model, setModel] = useState(defaultModel);
  const [temperature, setTemperature] = useState(0.7);
  const [useCtx, setUseCtx] = useState(false);
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState<string | null>(null);
  const {
    mentionOpen,
    mentionChoices,
    onPromptChange: onPromptChangeMention,
    insertMention,
  } = useColumnMentionMenu(columnNames);
  const [history, setHistory] = useState<PromptHistoryRow[]>([]);
  const [histIdx, setHistIdx] = useState(-1);

  useEffect(() => {
    if (!open) return;
    setPrompt(`Fill the "${columnName}" cell for this row in one short phrase.`);
    setModel(defaultModel);
    setErr(null);
    setHistIdx(-1);
    void listPromptHistory(gridId, 50).then(setHistory).catch(() => setHistory([]));
  }, [open, columnName, defaultModel, gridId]);

  function onPromptChange(text: string, caret: number) {
    setHistIdx(-1);
    onPromptChangeMention(text, caret, setPrompt);
  }

  function applyHistoryEntry(h: PromptHistoryRow) {
    setPrompt(h.promptText);
    setHistIdx(-1);
  }

  function onPromptKeyDown(e: KeyboardEvent<HTMLTextAreaElement>) {
    if (e.key === "ArrowUp" && history.length > 0) {
      e.preventDefault();
      const next = Math.min(histIdx + 1, history.length - 1);
      setHistIdx(next);
      applyHistoryEntry(history[next]!);
    }
    if (e.key === "ArrowDown" && history.length > 0 && histIdx >= 0) {
      e.preventDefault();
      const next = histIdx - 1;
      if (next < 0) {
        setHistIdx(-1);
        setPrompt(
          `Fill the "${columnName}" cell for this row in one short phrase.`,
        );
      } else {
        setHistIdx(next);
        applyHistoryEntry(history[next]!);
      }
    }
  }

  async function submit() {
    setBusy(true);
    setErr(null);
    const req: SingleCellGenerationRequest = {
      gridId,
      rowIndex,
      columnId,
      prompt,
      model,
      temperature,
      useContext: useCtx,
    };
    try {
      await generateSingleCell(req);
      void recordPrompt(gridId, columnId, prompt);
      onDone();
      onClose();
    } catch (errSubmit) {
      setErr(errSubmit instanceof Error ? errSubmit.message : String(errSubmit));
    } finally {
      setBusy(false);
    }
  }

  return (
    <div className="modal-backdrop" role="presentation" onClick={onClose}>
      <div
        className="modal"
        role="dialog"
        aria-modal="true"
        onClick={(e) => e.stopPropagation()}
      >
        <h2>Generate cell</h2>
        <p className="muted">
          Row {rowIndex + 1} · {columnName}
        </p>
        <label className="check-row">
          <input
            type="checkbox"
            checked={useCtx}
            onChange={(e) => setUseCtx(e.target.checked)}
          />
          Include project context (RAG digest)
        </label>
        <label className="mention-wrap">
          Prompt (@ columns · ↑↓ history)
          <textarea
            rows={4}
            value={prompt}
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
                  <button type="button" onClick={() => insertMention(prompt, setPrompt, n)}>
                    @{n}
                  </button>
                </li>
              ))}
            </ul>
          ) : null}
        </label>
        <label>
          Model
          <input value={model} onChange={(e) => setModel(e.target.value)} />
        </label>
        <label>
          Temperature ({temperature})
          <input
            type="range"
            min={0}
            max={1.5}
            step={0.05}
            value={temperature}
            onChange={(e) => setTemperature(Number(e.target.value))}
          />
        </label>
        {err ? <p className="err">{err}</p> : null}
        <div className="modal-actions">
          <button type="button" className="btn btn-ghost" onClick={onClose} disabled={busy}>
            Cancel
          </button>
          <button type="button" className="btn btn-primary" onClick={() => void submit()} disabled={busy}>
            {busy ? "Generating…" : "Generate"}
          </button>
        </div>
      </div>
    </div>
  );
}
