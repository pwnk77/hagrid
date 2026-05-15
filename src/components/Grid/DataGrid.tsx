import {
  flexRender,
  getCoreRowModel,
  useReactTable,
  type ColumnDef,
} from "@tanstack/react-table";
import { useVirtualizer } from "@tanstack/react-virtual";
import {
  useCallback,
  useMemo,
  useRef,
  useState,
  type KeyboardEvent,
} from "react";
import type { CellState, CellStatus } from "../../lib/grid/cell-status";
import { statusColor } from "../../lib/grid/cell-status";
import type { GridState } from "../../lib/tauri";
import { useGridUiStore } from "../../stores/grid-ui-store";

type RowModel = Record<string, string>;

const ROW_HEIGHT = 34;

interface Props {
  grid: GridState;
  cells: CellState[];
  onSave: (rowIndex: number, columnId: string, value: string | null) => void;
  onRequestGenerate: (rowIndex: number, columnId: string) => void;
  onInspectDependencies?: (columnId: string, columnName: string) => void;
  onRegenerateStale?: (which: "cell" | "column") => void;
  cycleHint?: string | null;
}

export function DataGrid({
  grid,
  cells,
  onSave,
  onRequestGenerate,
  onInspectDependencies,
  onRegenerateStale,
  cycleHint,
}: Props) {
  const setSelection = useGridUiStore((s) => s.setCellSelection);
  const selectedRow = useGridUiStore((s) => s.selectedRow);
  const selectedColumnId = useGridUiStore((s) => s.selectedColumnId);
  const parentRef = useRef<HTMLDivElement>(null);
  const [editing, setEditing] = useState<{
    row: number;
    columnId: string;
  } | null>(null);
  const [editDraft, setEditDraft] = useState("");

  const cellMap = useMemo(() => {
    const m = new Map<string, CellState>();
    for (const c of cells) {
      m.set(`${c.rowIndex}:${c.columnId}`, c);
    }
    return m;
  }, [cells]);

  const data = useMemo<RowModel[]>(() => {
    const rows: RowModel[] = [];
    for (let r = 0; r < grid.rowCount; r++) {
      const row: RowModel = {};
      for (const col of grid.columns) {
        row[col.id] = cellMap.get(`${r}:${col.id}`)?.value ?? "";
      }
      rows.push(row);
    }
    return rows;
  }, [grid, cellMap]);

  const columns = useMemo<ColumnDef<RowModel>[]>(() => {
    return grid.columns.map((col) => ({
      id: col.id,
      accessorKey: col.id,
      header: () => (
        <span className="col-head">
          {col.name}
          {col.dependsOn?.length ? (
            onInspectDependencies ? (
              <button
                type="button"
                className="col-dep"
                title="Inspect column dependencies"
                onClick={(e) => {
                  e.stopPropagation();
                  onInspectDependencies(col.id, col.name);
                }}
              >
                {" "}
                {col.dependsOn.length}↧
              </button>
            ) : (
              <span
                className="col-dep"
                title={`Depends on: ${col.dependsOn.join(", ")}`}
              >
                {" "}
                {col.dependsOn.length}↧
              </span>
            )
          ) : null}
        </span>
      ),
      cell: (info) => {
        const rowIndex = info.row.index;
        const st = (
          cellMap.get(`${rowIndex}:${col.id}`)?.status ?? "empty"
        ) as CellStatus;
        const border = statusColor(st);
        const active =
          editing?.row === rowIndex && editing.columnId === col.id;
        const staleTitle = st === "stale" ? "Stale — upstream changed; regenerate from actions below." : undefined;
        return (
          <div
            className={`cell-wrap${st === "stale" ? " cell-stale" : ""}`}
            style={{ borderLeft: `3px solid ${border}` }}
            title={staleTitle}
            onContextMenu={(e) => {
              e.preventDefault();
              setSelection(rowIndex, col.id);
              onRequestGenerate(rowIndex, col.id);
            }}
            onClick={() => {
              setSelection(rowIndex, col.id);
            }}
            onDoubleClick={() => {
              setEditing({ row: rowIndex, columnId: col.id });
              setEditDraft(String(info.getValue() ?? ""));
            }}
          >
            {active ? (
              <input
                className="cell-input"
                autoFocus
                value={editDraft}
                onChange={(e) => setEditDraft(e.target.value)}
                onBlur={() => {
                  onSave(rowIndex, col.id, editDraft || null);
                  setEditing(null);
                }}
                onKeyDown={(e) => {
                  if (e.key === "Enter") {
                    (e.target as HTMLInputElement).blur();
                  }
                  if (e.key === "Escape") {
                    setEditing(null);
                  }
                }}
              />
            ) : (
              <span className="cell-text">{String(info.getValue() ?? "")}</span>
            )}
          </div>
        );
      },
    }));
  }, [
    grid.columns,
    cellMap,
    editing,
    editDraft,
    onSave,
    onInspectDependencies,
    onRequestGenerate,
    setSelection,
  ]);

  const selStatus =
    selectedRow != null && selectedColumnId
      ? (cellMap.get(`${selectedRow}:${selectedColumnId}`)?.status ?? null)
      : null;

  const table = useReactTable({
    data,
    columns,
    getCoreRowModel: getCoreRowModel(),
  });

  const rows = table.getRowModel().rows;
  const rowVirtualizer = useVirtualizer({
    count: rows.length,
    getScrollElement: () => parentRef.current,
    estimateSize: () => ROW_HEIGHT,
    overscan: 12,
  });

  const onKeyNav = useCallback(
    (e: KeyboardEvent) => {
      if (e.key === "g" && e.metaKey) {
        e.preventDefault();
        const sel = useGridUiStore.getState();
        if (sel.selectedRow != null && sel.selectedColumnId) {
          onRequestGenerate(sel.selectedRow, sel.selectedColumnId);
        }
      }
    },
    [onRequestGenerate],
  );

  const vItems = rowVirtualizer.getVirtualItems();
  const padTop = vItems.length ? vItems[0].start : 0;
  const padBottom =
    vItems.length > 0
      ? rowVirtualizer.getTotalSize() - vItems[vItems.length - 1].end
      : 0;

  return (
    <div className="data-grid" tabIndex={0} onKeyDown={onKeyNav}>
      <div className="data-grid-scroll" ref={parentRef}>
        <table>
          <thead>
            {table.getHeaderGroups().map((hg) => (
              <tr key={hg.id}>
                <th className="row-head">#</th>
                {hg.headers.map((h) => (
                  <th key={h.id}>
                    {flexRender(h.column.columnDef.header, h.getContext())}
                  </th>
                ))}
              </tr>
            ))}
          </thead>
          <tbody>
            {padTop > 0 ? (
              <tr className="v-pad" aria-hidden>
                <td
                  colSpan={grid.columns.length + 1}
                  style={{ height: padTop, padding: 0, border: "none" }}
                />
              </tr>
            ) : null}
            {vItems.map((vr) => {
              const row = rows[vr.index];
              return (
                <tr key={row.id} style={{ height: vr.size }}>
                  <td className="row-head">{row.index + 1}</td>
                  {row.getVisibleCells().map((cell) => (
                    <td key={cell.id}>
                      {flexRender(cell.column.columnDef.cell, cell.getContext())}
                    </td>
                  ))}
                </tr>
              );
            })}
            {padBottom > 0 ? (
              <tr className="v-pad" aria-hidden>
                <td
                  colSpan={grid.columns.length + 1}
                  style={{ height: padBottom, padding: 0, border: "none" }}
                />
              </tr>
            ) : null}
          </tbody>
        </table>
      </div>
      {cycleHint ? <p className="hint err">{cycleHint}</p> : null}
      {onRegenerateStale &&
      selectedRow != null &&
      selectedColumnId &&
      selStatus === "stale" ? (
        <div className="grid-stale-actions">
          <span className="muted">Selected cell is stale.</span>
          <button
            type="button"
            className="btn-ghost btn-tiny"
            onClick={() => onRegenerateStale("cell")}
          >
            Regenerate this cell
          </button>
          <button
            type="button"
            className="btn-ghost btn-tiny"
            onClick={() => onRegenerateStale("column")}
          >
            Regenerate all stale in column
          </button>
        </div>
      ) : null}
      <p className="hint muted">
        Right-click a cell to generate with AI. ⌘G when a cell is selected.
      </p>
    </div>
  );
}
