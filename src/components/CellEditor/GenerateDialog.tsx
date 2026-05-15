import { useEffect, useState } from "react";
import { generateSingleCell, recordPrompt } from "../../lib/tauri";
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
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState<string | null>(null);
  const [mentionOpen, setMentionOpen] = useState(false);
  const [mentionFilter, setMentionFilter] = useState("");
  const [mentionAnchor, setMentionAnchor] = useState(0);

  useEffect(() => {
    if (!open) return;
    setPrompt(`Fill the "${columnName}" cell for this row in one short phrase.`);
    setModel(defaultModel);
    setErr(null);
    setMentionOpen(false);
  }, [open, columnName, defaultModel]);

  function onPromptChange(text: string, caret: number) {
    setPrompt(text);
    const before = text.slice(0, caret);
    const at = before.lastIndexOf("@");
    if (at === -1) {
      setMentionOpen(false);
      return;
    }
    const frag = before.slice(at + 1);
    if (frag.includes(" ") || frag.includes("\n")) {
      setMentionOpen(false);
      return;
    }
    if (at > 0 && before[at - 1] === "\\") {
      setMentionOpen(false);
      return;
    }
    setMentionAnchor(at);
    setMentionFilter(frag.toLowerCase());
    setMentionOpen(true);
  }

  function insertMention(name: string) {
    const at = mentionAnchor;
    const before = prompt.slice(0, at);
    const after = prompt.slice(at).replace(/^@[^\s]*/, "");
    const next = `${before}@${name}${after}`;
    setPrompt(next);
    setMentionOpen(false);
  }

  const mentionChoices = columnNames.filter((n) =>
    n.toLowerCase().includes(mentionFilter),
  );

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
      useContext: false,
    };
    try {
      await generateSingleCell(req);
      void recordPrompt(gridId, columnId, prompt);
      onDone();
      onClose();
    } catch (e) {
      setErr(e instanceof Error ? e.message : String(e));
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
        <label className="mention-wrap">
          Prompt (@ for columns)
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
          />
          {mentionOpen && mentionChoices.length > 0 ? (
            <ul className="mention-menu" role="listbox">
              {mentionChoices.map((n) => (
                <li key={n}>
                  <button type="button" onClick={() => insertMention(n)}>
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
          <button type="button" onClick={onClose} disabled={busy}>
            Cancel
          </button>
          <button type="button" onClick={() => void submit()} disabled={busy}>
            {busy ? "Generating…" : "Generate"}
          </button>
        </div>
      </div>
    </div>
  );
}
