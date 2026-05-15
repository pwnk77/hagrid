/**
 * Single dialog: export grid as CSV, JSON, or XLSX with row/column filters.
 */
import { save } from "@tauri-apps/plugin-dialog";
import { writeTextFile } from "@tauri-apps/plugin-fs";
import { useEffect, useState } from "react";
import {
  exportGridCsv,
  exportGridJson,
  exportGridXlsx,
  type GridExportOptions,
  type GridState,
} from "../lib/tauri";

type ExportFormat = "csv" | "json" | "xlsx";

interface Props {
  open: boolean;
  gridId: string;
  grid: GridState;
  onClose: () => void;
}

export function ExportDialog({ open, gridId, grid, onClose }: Props) {
  const [format, setFormat] = useState<ExportFormat>("csv");
  const [includeStatus, setIncludeStatus] = useState(false);
  const [includeMetadata, setIncludeMetadata] = useState(false);
  const [rowStart, setRowStart] = useState(0);
  const [rowEnd, setRowEnd] = useState(0);
  const [colSel, setColSel] = useState<Record<string, boolean>>({});
  const [err, setErr] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const maxRow = Math.max(0, grid.rowCount - 1);

  useEffect(() => {
    if (!open) return;
    setRowEnd(maxRow);
    setRowStart(0);
    setColSel(Object.fromEntries(grid.columns.map((c) => [c.id, true])));
  }, [open, grid.id, grid.rowCount, grid.columns, maxRow]);

  if (!open) return null;

  function buildOptions(): GridExportOptions {
    const columnIds = grid.columns.filter((c) => colSel[c.id]).map((c) => c.id);
    return {
      includeStatus: includeStatus || undefined,
      includeMetadata: includeMetadata || undefined,
      rowStart,
      rowEnd,
      columnIds: columnIds.length === grid.columns.length ? null : columnIds,
    };
  }

  async function runExport() {
    setErr(null);
    const picked = grid.columns.filter((c) => colSel[c.id]);
    if (picked.length === 0) {
      setErr("Select at least one column.");
      return;
    }
    setBusy(true);
    try {
      const opts = buildOptions();
      if (format === "xlsx") {
        const path = await save({
          defaultPath: "grid-export.xlsx",
          filters: [{ name: "Excel", extensions: ["xlsx"] }],
        });
        if (!path) return;
        await exportGridXlsx(gridId, path, opts);
      } else {
        const ext = format === "csv" ? "csv" : "json";
        const path = await save({
          defaultPath: `grid-export.${ext}`,
          filters: [
            format === "csv"
              ? { name: "CSV", extensions: ["csv"] }
              : { name: "JSON", extensions: ["json"] },
          ],
        });
        if (!path) return;
        const body =
          format === "csv"
            ? await exportGridCsv(gridId, opts)
            : await exportGridJson(gridId, opts);
        await writeTextFile(path, body);
      }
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
        <h2>Export grid</h2>
        <fieldset className="export-format-row">
          <legend className="muted">Format</legend>
          {(["csv", "json", "xlsx"] as const).map((f) => (
            <label key={f} className="check-row">
              <input
                type="radio"
                name="exfmt"
                checked={format === f}
                onChange={() => setFormat(f)}
              />
              {f.toUpperCase()}
            </label>
          ))}
        </fieldset>
        <label className="check-row">
          <input
            type="checkbox"
            checked={includeStatus}
            onChange={(e) => setIncludeStatus(e.target.checked)}
          />
          Include cell status columns
        </label>
        <label className="check-row">
          <input
            type="checkbox"
            checked={includeMetadata}
            onChange={(e) => setIncludeMetadata(e.target.checked)}
          />
          Include per-cell metadata (JSON)
        </label>
        <div className="export-row-range">
          <label>
            Row start (0-based)
            <input
              type="number"
              min={0}
              max={maxRow}
              value={rowStart}
              onChange={(e) => setRowStart(Number(e.target.value))}
            />
          </label>
          <label>
            Row end (0-based)
            <input
              type="number"
              min={0}
              max={maxRow}
              value={rowEnd}
              onChange={(e) => setRowEnd(Number(e.target.value))}
            />
          </label>
        </div>
        <fieldset className="export-cols">
          <legend className="muted">Columns</legend>
          <div className="export-cols-list">
            {grid.columns.map((c) => (
              <label key={c.id} className="check-row">
                <input
                  type="checkbox"
                  checked={!!colSel[c.id]}
                  onChange={(e) =>
                    setColSel((s) => ({ ...s, [c.id]: e.target.checked }))
                  }
                />
                {c.name}
              </label>
            ))}
          </div>
        </fieldset>
        {err ? <p className="err">{err}</p> : null}
        <div className="modal-actions">
          <button type="button" className="btn btn-ghost" onClick={onClose} disabled={busy}>
            Cancel
          </button>
          <button type="button" className="btn btn-primary" onClick={() => void runExport()} disabled={busy}>
            {busy ? "Exporting…" : "Export"}
          </button>
        </div>
      </div>
    </div>
  );
}
