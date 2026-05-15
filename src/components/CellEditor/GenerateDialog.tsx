import { useState } from "react";
import { generateSingleCell } from "../../lib/tauri";
import type { SingleCellGenerationRequest } from "../../lib/tauri";

interface Props {
  open: boolean;
  onClose: () => void;
  gridId: string;
  rowIndex: number;
  columnId: string;
  columnName: string;
  onDone: () => void;
}

export function GenerateDialog({
  open,
  onClose,
  gridId,
  rowIndex,
  columnId,
  columnName,
  onDone,
}: Props) {
  const [prompt, setPrompt] = useState(
    `Fill the "${columnName}" cell for this row in one short phrase.`,
  );
  const [model, setModel] = useState("openai/gpt-4o-mini");
  const [temperature, setTemperature] = useState(0.7);
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState<string | null>(null);

  if (!open) return null;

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
        <label>
          Prompt
          <textarea
            rows={4}
            value={prompt}
            onChange={(e) => setPrompt(e.target.value)}
          />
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
