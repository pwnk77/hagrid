/**
 * Import CSV from disk or pasted text; preview then create a new grid.
 */
import { open as openPathDialog } from "@tauri-apps/plugin-dialog";
import { readTextFile } from "@tauri-apps/plugin-fs";
import { useState } from "react";
import {
  importCsvGrid,
  previewCsv,
  type CsvPreview,
} from "../lib/tauri";

type Mode = "paste" | "file";

interface Props {
  open: boolean;
  projectId: string;
  onClose: () => void;
  /** Called with new grid id after successful import */
  onImported: (gridId: string) => void;
}

export function ImportDialog({
  open,
  projectId,
  onClose,
  onImported,
}: Props) {
  const [mode, setMode] = useState<Mode>("paste");
  const [name, setName] = useState("Imported grid");
  const [csvText, setCsvText] = useState("");
  const [hasHeaders, setHasHeaders] = useState(true);
  const [preview, setPreview] = useState<CsvPreview | null>(null);
  const [err, setErr] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  if (!open) return null;

  async function pickFile() {
    setErr(null);
    const path = await openPathDialog({
      multiple: false,
      filters: [{ name: "CSV / text", extensions: ["csv", "txt", "tsv"] }],
    });
    if (path === null) return;
    if (Array.isArray(path)) return;
    try {
      const text = await readTextFile(path);
      setCsvText(text);
      const base = path.split(/[/\\]/).pop()?.replace(/\.[^.]+$/, "") ?? "Imported grid";
      setName(base);
      setPreview(null);
    } catch (e) {
      setErr(e instanceof Error ? e.message : String(e));
    }
  }

  async function runPreview() {
    setErr(null);
    setPreview(null);
    if (!csvText.trim()) {
      setErr("Add CSV text or pick a file.");
      return;
    }
    try {
      const p = await previewCsv(csvText, hasHeaders, 20);
      setPreview(p);
    } catch (e) {
      setErr(e instanceof Error ? e.message : String(e));
    }
  }

  async function runImport() {
    setErr(null);
    if (!csvText.trim()) {
      setErr("Nothing to import.");
      return;
    }
    setBusy(true);
    try {
      const grid = await importCsvGrid(
        projectId,
        name.trim() || "Imported grid",
        csvText,
        hasHeaders,
      );
      onImported(grid.id);
      setCsvText("");
      setPreview(null);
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
        className="modal modal-wide"
        role="dialog"
        aria-modal="true"
        onClick={(e) => e.stopPropagation()}
      >
        <h2>Import CSV</h2>
        <p className="muted">
          Creates a new grid from headers and rows (up to server limits).
        </p>
        <div className="segmented">
          <button
            type="button"
            className={mode === "paste" ? "seg-active" : ""}
            onClick={() => setMode("paste")}
          >
            Paste
          </button>
          <button
            type="button"
            className={mode === "file" ? "seg-active" : ""}
            onClick={() => setMode("file")}
          >
            File
          </button>
        </div>
        {mode === "file" ? (
          <p>
            <button type="button" className="btn-ghost" onClick={() => void pickFile()}>
              Choose CSV file…
            </button>
          </p>
        ) : null}
        <label>
          Grid name
          <input
            type="text"
            value={name}
            onChange={(e) => setName(e.target.value)}
          />
        </label>
        <label className="check-row">
          <input
            type="checkbox"
            checked={hasHeaders}
            onChange={(e) => {
              setHasHeaders(e.target.checked);
              setPreview(null);
            }}
          />
          First row is column headers
        </label>
        <label>
          CSV text
          <textarea
            rows={8}
            value={csvText}
            onChange={(e) => {
              setCsvText(e.target.value);
              setPreview(null);
            }}
            placeholder="Name,Score&#10;Ada,99"
          />
        </label>
        {err ? <p className="err">{err}</p> : null}
        {preview ? (
          <div className="import-preview">
            <p className="muted">
              Preview ({preview.rows.length} of {preview.totalDataRows} rows)
            </p>
            <div className="import-preview-table-wrap">
              <table className="import-preview-table">
                <thead>
                  <tr>
                    {preview.headers.map((h) => (
                      <th key={h}>{h}</th>
                    ))}
                  </tr>
                </thead>
                <tbody>
                  {preview.rows.map((row, ri) => (
                    <tr key={ri}>
                      {row.map((c, ci) => (
                        <td key={ci}>{c}</td>
                      ))}
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          </div>
        ) : null}
        <div className="modal-actions">
          <button type="button" className="btn btn-ghost" onClick={onClose} disabled={busy}>
            Cancel
          </button>
          <button type="button" className="btn btn-secondary" onClick={() => void runPreview()} disabled={busy}>
            Preview
          </button>
          <button type="button" className="btn btn-primary" onClick={() => void runImport()} disabled={busy}>
            {busy ? "Importing…" : "Import as new grid"}
          </button>
        </div>
      </div>
    </div>
  );
}
