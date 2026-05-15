import {
  flexRender,
  getCoreRowModel,
  useReactTable,
  type ColumnDef,
} from "@tanstack/react-table";
import {
  useCallback,
  useMemo,
  useState,
  type KeyboardEvent,
} from "react";
import type { CellState, CellStatus } from "../../lib/grid/cell-status";
import { statusColor } from "../../lib/grid/cell-status";
import type { GridState } from "../../lib/tauri";
import { useGridUiStore } from "../../stores/grid-ui-store";

type RowModel = Record<string, string>;

interface Props {
  grid: GridState;
  cells: CellState[];
  onSave: (rowIndex: number, columnId: string, value: string | null) => void;
  onRequestGenerate: (rowIndex: number, columnId: string) => void;
}

export function DataGrid({ grid, cells, onSave, onRequestGenerate }: Props) {
  const setSelection = useGridUiStore((s) => s.setCellSelection);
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
            <span
              className="col-dep"
              title={`Depends on: ${col.dependsOn.join(", ")}`}
            >
              {" "}
              {col.dependsOn.length}↧
            </span>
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
        return (
          <div
            className="cell-wrap"
            style={{ borderLeft: `3px solid ${border}` }}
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
    onRequestGenerate,
    setSelection,
  ]);

  const table = useReactTable({
    data,
    columns,
    getCoreRowModel: getCoreRowModel(),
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

  return (
    <div className="data-grid" tabIndex={0} onKeyDown={onKeyNav}>
      <table>
        <thead>
          {table.getHeaderGroups().map((hg) => (
            <tr key={hg.id}>
              <th className="row-head">#</th>
              {hg.headers.map((h) => (
                <th key={h.id}>{flexRender(h.column.columnDef.header, h.getContext())}</th>
              ))}
            </tr>
          ))}
        </thead>
        <tbody>
          {table.getRowModel().rows.map((row) => (
            <tr key={row.id}>
              <td className="row-head">{row.index + 1}</td>
              {row.getVisibleCells().map((cell) => (
                <td key={cell.id}>
                  {flexRender(cell.column.columnDef.cell, cell.getContext())}
                </td>
              ))}
            </tr>
          ))}
        </tbody>
      </table>
      <p className="hint muted">
        Right-click a cell to generate with AI. ⌘G when a cell is selected.
      </p>
    </div>
  );
}
