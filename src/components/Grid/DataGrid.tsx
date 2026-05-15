/**
 * Modern data grid with sort, filter, and subtle controls.
 * Notion + Supabase inspired — powerful yet minimalist.
 */
import {
  flexRender,
  getCoreRowModel,
  getSortedRowModel,
  getFilteredRowModel,
  useReactTable,
  type ColumnDef,
  type SortingState,
  type ColumnFiltersState,
} from "@tanstack/react-table";
import { useVirtualizer } from "@tanstack/react-virtual";
import {
  useCallback,
  useMemo,
  useRef,
  useState,
  type KeyboardEvent,
} from "react";
import type { CellState, CellStatus, ValidationStatus } from "../../lib/grid/cell-status";
import { statusColor, validationStatusColor, isLowConfidence } from "../../lib/grid/cell-status";
import type { GridState } from "../../lib/tauri";
import { useGridUiStore } from "../../stores/grid-ui-store";

type RowModel = Record<string, string>;

const ROW_HEIGHT = 36;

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
  
  const [editing, setEditing] = useState<{ row: number; columnId: string } | null>(null);
  const [editDraft, setEditDraft] = useState("");
  const [sorting, setSorting] = useState<SortingState>([]);
  const [columnFilters, setColumnFilters] = useState<ColumnFiltersState>([]);
  const [activeFilter, setActiveFilter] = useState<string | null>(null);
  const [filterValue, setFilterValue] = useState("");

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
      const row: RowModel = { _rowIndex: String(r) };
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
      header: ({ column }) => {
        const isSorted = column.getIsSorted();
        const isFiltered = columnFilters.some((f) => f.id === col.id);
        
        return (
          <div className="col-header">
            <div className="col-header-content">
              <span className="col-header-name">{col.name}</span>
              {col.dependsOn?.length ? (
                <button
                  type="button"
                  className="col-header-dep"
                  title={`Depends on: ${col.dependsOn.join(", ")}`}
                  onClick={(e) => {
                    e.stopPropagation();
                    onInspectDependencies?.(col.id, col.name);
                  }}
                >
                  <DepIcon />
                  <span>{col.dependsOn.length}</span>
                </button>
              ) : null}
            </div>
            <div className="col-header-actions">
              <button
                type="button"
                className={`col-action-btn ${isSorted ? "active" : ""}`}
                onClick={() => column.toggleSorting()}
                title="Sort"
              >
                {isSorted === "asc" ? <SortAscIcon /> : isSorted === "desc" ? <SortDescIcon /> : <SortIcon />}
              </button>
              <button
                type="button"
                className={`col-action-btn ${isFiltered ? "active" : ""}`}
                onClick={(e) => {
                  e.stopPropagation();
                  setActiveFilter(activeFilter === col.id ? null : col.id);
                  setFilterValue(columnFilters.find((f) => f.id === col.id)?.value as string || "");
                }}
                title="Filter"
              >
                <FilterIcon />
              </button>
              <button
                type="button"
                className="col-action-btn"
                onClick={(e) => {
                  e.stopPropagation();
                  const rowIdx = selectedRow ?? 0;
                  setSelection(rowIdx, col.id);
                  onRequestGenerate(rowIdx, col.id);
                }}
                title="Generate with AI"
              >
                <SparkleIcon />
              </button>
            </div>
            {activeFilter === col.id && (
              <div className="col-filter-dropdown" onClick={(e) => e.stopPropagation()}>
                <input
                  type="text"
                  placeholder="Filter..."
                  value={filterValue}
                  autoFocus
                  onChange={(e) => setFilterValue(e.target.value)}
                  onKeyDown={(e) => {
                    if (e.key === "Enter") {
                      if (filterValue.trim()) {
                        setColumnFilters((prev) => [
                          ...prev.filter((f) => f.id !== col.id),
                          { id: col.id, value: filterValue },
                        ]);
                      } else {
                        setColumnFilters((prev) => prev.filter((f) => f.id !== col.id));
                      }
                      setActiveFilter(null);
                    }
                    if (e.key === "Escape") {
                      setActiveFilter(null);
                    }
                  }}
                />
                <div className="col-filter-actions">
                  <button
                    type="button"
                    onClick={() => {
                      if (filterValue.trim()) {
                        setColumnFilters((prev) => [
                          ...prev.filter((f) => f.id !== col.id),
                          { id: col.id, value: filterValue },
                        ]);
                      }
                      setActiveFilter(null);
                    }}
                  >
                    Apply
                  </button>
                  <button
                    type="button"
                    onClick={() => {
                      setColumnFilters((prev) => prev.filter((f) => f.id !== col.id));
                      setActiveFilter(null);
                    }}
                  >
                    Clear
                  </button>
                </div>
              </div>
            )}
          </div>
        );
      },
      cell: (info) => {
        const rowIndex = parseInt(info.row.original._rowIndex ?? String(info.row.index), 10);
        const cellData = cellMap.get(`${rowIndex}:${col.id}`);
        const st = (cellData?.status ?? "empty") as CellStatus;
        const validationStatus = cellData?.validationStatus as ValidationStatus;
        const confidence = cellData?.confidence;
        const border = statusColor(st);
        const active = editing?.row === rowIndex && editing.columnId === col.id;
        const isSelected = selectedRow === rowIndex && selectedColumnId === col.id;
        const hasValidationIssue = validationStatus === "coerced" || validationStatus === "invalid";
        const hasLowConfidence = isLowConfidence(confidence);
        
        const cellTitle = (() => {
          if (st === "stale") return "Stale — upstream changed";
          if (validationStatus === "coerced") return "Value was coerced to match column type";
          if (validationStatus === "invalid") return "Invalid structured output";
          if (hasLowConfidence) return `Low confidence: ${(confidence! * 100).toFixed(0)}%`;
          return undefined;
        })();
        
        return (
          <div
            className={`cell ${st !== "empty" ? `cell-${st}` : ""} ${isSelected ? "cell-selected" : ""} ${hasValidationIssue ? "cell-validation-issue" : ""} ${hasLowConfidence ? "cell-low-confidence" : ""}`}
            style={{ borderLeftColor: border }}
            title={cellTitle}
            onContextMenu={(e) => {
              e.preventDefault();
              setSelection(rowIndex, col.id);
              onRequestGenerate(rowIndex, col.id);
            }}
            onClick={() => setSelection(rowIndex, col.id)}
            onDoubleClick={() => {
              setEditing({ row: rowIndex, columnId: col.id });
              setEditDraft(String(info.getValue() ?? ""));
            }}
          >
            {active ? (
              <input
                className="cell-editor"
                autoFocus
                value={editDraft}
                onChange={(e) => setEditDraft(e.target.value)}
                onBlur={() => {
                  onSave(rowIndex, col.id, editDraft || null);
                  setEditing(null);
                }}
                onKeyDown={(e) => {
                  if (e.key === "Enter" && !e.shiftKey) {
                    (e.target as HTMLInputElement).blur();
                  }
                  if (e.key === "Escape") {
                    setEditing(null);
                  }
                }}
              />
            ) : (
              <>
                <span className="cell-value">{String(info.getValue() ?? "")}</span>
                {hasValidationIssue && (
                  <span className="cell-validation-badge" style={{ color: validationStatusColor(validationStatus) }}>
                    <ValidationIcon />
                  </span>
                )}
              </>
            )}
          </div>
        );
      },
      filterFn: "includesString",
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
    selectedRow,
    selectedColumnId,
    activeFilter,
    filterValue,
    columnFilters,
  ]);

  const selStatus =
    selectedRow != null && selectedColumnId
      ? (cellMap.get(`${selectedRow}:${selectedColumnId}`)?.status ?? null)
      : null;

  const table = useReactTable({
    data,
    columns,
    state: { sorting, columnFilters },
    onSortingChange: setSorting,
    onColumnFiltersChange: setColumnFilters,
    getCoreRowModel: getCoreRowModel(),
    getSortedRowModel: getSortedRowModel(),
    getFilteredRowModel: getFilteredRowModel(),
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
  const padBottom = vItems.length > 0
    ? rowVirtualizer.getTotalSize() - vItems[vItems.length - 1].end
    : 0;

  const hasActiveFilters = columnFilters.length > 0;

  return (
    <div className="grid-container" tabIndex={0} onKeyDown={onKeyNav}>
      {/* Active Filters Bar */}
      {hasActiveFilters && (
        <div className="grid-filters-bar">
          <span className="grid-filters-label">Filters:</span>
          {columnFilters.map((f) => {
            const col = grid.columns.find((c) => c.id === f.id);
            return (
              <div key={f.id} className="grid-filter-chip">
                <span>{col?.name}: {String(f.value)}</span>
                <button
                  type="button"
                  onClick={() => setColumnFilters((prev) => prev.filter((pf) => pf.id !== f.id))}
                >
                  <CloseIcon />
                </button>
              </div>
            );
          })}
          <button
            type="button"
            className="grid-filters-clear"
            onClick={() => setColumnFilters([])}
          >
            Clear all
          </button>
        </div>
      )}

      {/* Table */}
      <div className="grid-scroll" ref={parentRef}>
        <table className="grid-table">
          <thead>
            {table.getHeaderGroups().map((hg) => (
              <tr key={hg.id}>
                <th className="grid-row-num">#</th>
                {hg.headers.map((h) => (
                  <th key={h.id} style={{ width: h.getSize() }}>
                    {flexRender(h.column.columnDef.header, h.getContext())}
                  </th>
                ))}
              </tr>
            ))}
          </thead>
          <tbody>
            {padTop > 0 && (
              <tr aria-hidden>
                <td colSpan={grid.columns.length + 1} style={{ height: padTop, padding: 0 }} />
              </tr>
            )}
            {vItems.map((vr) => {
              const row = rows[vr.index];
              const rowIndex = parseInt(row.original._rowIndex ?? String(row.index), 10);
              const isRowSelected = selectedRow === rowIndex;
              
              return (
                <tr key={row.id} className={isRowSelected ? "row-selected" : ""}>
                  <td className="grid-row-num">{rowIndex + 1}</td>
                  {row.getVisibleCells().map((cell) => (
                    <td key={cell.id}>
                      {flexRender(cell.column.columnDef.cell, cell.getContext())}
                    </td>
                  ))}
                </tr>
              );
            })}
            {padBottom > 0 && (
              <tr aria-hidden>
                <td colSpan={grid.columns.length + 1} style={{ height: padBottom, padding: 0 }} />
              </tr>
            )}
          </tbody>
        </table>
      </div>

      {/* Footer Actions */}
      <div className="grid-footer">
        {cycleHint && (
          <div className="grid-footer-warning">
            <WarningIcon />
            <span>{cycleHint}</span>
          </div>
        )}
        {onRegenerateStale && selectedRow != null && selectedColumnId && selStatus === "stale" && (
          <div className="grid-footer-actions">
            <span className="muted">Cell is stale</span>
            <button type="button" onClick={() => onRegenerateStale("cell")}>
              Regenerate cell
            </button>
            <button type="button" onClick={() => onRegenerateStale("column")}>
              Regenerate column
            </button>
          </div>
        )}
        <div className="grid-footer-info">
          <span>{rows.length} of {grid.rowCount} rows</span>
          <span className="grid-footer-hint">Right-click or ⌘G to generate</span>
        </div>
      </div>
    </div>
  );
}

/* === Icons === */
function SortIcon() {
  return (
    <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2">
      <path d="M7 15l5 5 5-5M7 9l5-5 5 5" />
    </svg>
  );
}

function SortAscIcon() {
  return (
    <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2">
      <path d="M12 5v14M5 12l7-7 7 7" />
    </svg>
  );
}

function SortDescIcon() {
  return (
    <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2">
      <path d="M12 5v14M19 12l-7 7-7-7" />
    </svg>
  );
}

function FilterIcon() {
  return (
    <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2">
      <polygon points="22 3 2 3 10 12.46 10 19 14 21 14 12.46 22 3" />
    </svg>
  );
}

function SparkleIcon() {
  return (
    <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2">
      <path d="M12 3v3m0 12v3M3 12h3m12 0h3M5.64 5.64l2.12 2.12m8.48 8.48l2.12 2.12M5.64 18.36l2.12-2.12m8.48-8.48l2.12-2.12" />
    </svg>
  );
}

function DepIcon() {
  return (
    <svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2">
      <path d="M12 5v14M5 12h14" />
    </svg>
  );
}

function CloseIcon() {
  return (
    <svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2">
      <line x1="18" y1="6" x2="6" y2="18" />
      <line x1="6" y1="6" x2="18" y2="18" />
    </svg>
  );
}

function WarningIcon() {
  return (
    <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2">
      <path d="M10.29 3.86L1.82 18a2 2 0 001.71 3h16.94a2 2 0 001.71-3L13.71 3.86a2 2 0 00-3.42 0z" />
      <line x1="12" y1="9" x2="12" y2="13" />
      <line x1="12" y1="17" x2="12.01" y2="17" />
    </svg>
  );
}

function ValidationIcon() {
  return (
    <svg width="10" height="10" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2">
      <circle cx="12" cy="12" r="10" />
      <line x1="12" y1="8" x2="12" y2="12" />
      <line x1="12" y1="16" x2="12.01" y2="16" />
    </svg>
  );
}
