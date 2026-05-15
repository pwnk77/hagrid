# TanStack Table Integration Patterns for Hagrid Grid

## Overview

This document compiles research on integrating **TanStack Table v8** (`@tanstack/react-table`) with React 19 for the hagrid project — a Tauri 2.0 desktop app for LLM-powered structured data enrichment. The grid needs virtual scrolling (1M+ rows), inline editing, sorting/filtering, status-colored cells, and live streaming updates.

---

## 1. Package Dependencies

### Latest Compatible Versions (April 2026)

| Package | Version | Purpose |
|---------|---------|---------|
| `@tanstack/react-table` | `^8.21.3` | Headless table core (React adapter) |
| `@tanstack/react-virtual` | `^3.13.24` | Virtual scrolling for rows/columns |
| `@tanstack/match-sorter-utils` | `^8.19.4` | Fuzzy search/filter utility |
| `react` | `^19.2.0` | UI framework |
| `react-dom` | `^19.2.0` | React DOM renderer |

### package.json snippet

```json
{
  "dependencies": {
    "@tanstack/react-table": "^8.21.3",
    "@tanstack/react-virtual": "^3.13.24",
    "@tanstack/match-sorter-utils": "^8.19.4",
    "react": "^19.2.0",
    "react-dom": "^19.2.0"
  }
}
```

---

## 2. Row Data Shape (Hagrid-Specific)

```typescript
export type CellStatus = 'generating' | 'ai_done' | 'human_edit' | 'error' | 'pending'

export type RowData = {
  id: string
  columns: Record<string, CellValue>
  status: CellStatus
  progress: number          // 0–100 for generation streaming
  error?: string
  metadata: {
    generatedAt?: string
    editedAt?: string
    editCount: number
  }
}

export type CellValue = {
  value: string | number | null
  status: CellStatus       // per-cell status (allows granular state)
  confidence: number       // 0–1, how confident the LLM is
}
```

---

## 3. `useReactTable()` Configuration

### Basic Setup with All Hagrid Features

```typescript
import {
  useReactTable,
  getCoreRowModel,
  getSortedRowModel,
  getFilteredRowModel,
  getPaginationRowModel,
  getFacetedRowModel,
  getFacetedUniqueValues,
  getFacetedMinMaxValues,
  ColumnDef,
  ColumnFiltersState,
  SortingState,
  RowSelectionState,
  flexRender,
} from '@tanstack/react-table'

const table = useReactTable({
  // Core data
  data,
  columns,
  
  // Pipeline: core → filter → sort → pagination
  getCoreRowModel: getCoreRowModel(),
  getFilteredRowModel: getFilteredRowModel(),
  getSortedRowModel: getSortedRowModel(),
  getPaginationRowModel: getPaginationRowModel(),
  
  // Faceted filters (for dropdown filter counts)
  getFacetedRowModel: getFacetedRowModel(),
  getFacetedUniqueValues: getFacetedUniqueValues(),
  getFacetedMinMaxValues: getFacetedMinMaxValues(),

  // Column resizing
  enableColumnResizing: true,
  columnResizeMode: 'onChange',    // 'onChange' | 'onEnd'
  defaultColumn: {
    minSize: 80,
    maxSize: 800,
    size: 180,
  },

  // Controlled state
  state: {
    sorting,
    columnFilters,
    columnVisibility,
    rowSelection,
    columnSizing,
  },
  onSortingChange: setSorting,
  onColumnFiltersChange: setColumnFilters,
  onColumnVisibilityChange: setColumnVisibility,
  onRowSelectionChange: setRowSelection,
  onColumnSizingChange: setColumnSizing,

  // Row selection
  enableRowSelection: true,
  enableMultiRowSelection: true,

  // Sorting config
  enableSorting: true,
  enableMultiSort: true,
  enableSortingRemoval: true,

  // Custom meta for inline editing
  meta: {
    updateData: (rowIndex: number, columnId: string, value: unknown) => {
      setData((old) =>
        old.map((row, index) =>
          index === rowIndex
            ? {
                ...old[rowIndex]!,
                columns: {
                  ...old[rowIndex]!.columns,
                  [columnId]: { ...old[rowIndex]!.columns[columnId], value, status: 'human_edit' as CellStatus },
                },
              }
            : row
        )
      )
    },
  },
})
```

### TypeScript Module Augmentation

Add this to a `types.ts` or `global.d.ts` to allow custom `meta` on the table:

```typescript
declare module '@tanstack/react-table' {
  interface TableMeta<TData extends RowData> {
    updateData: (rowIndex: number, columnId: string, value: unknown) => void
  }
  interface ColumnMeta<TData extends RowData, TValue> {
    filterVariant?: 'text' | 'range' | 'select'
  }
}
```

---

## 4. Custom Cell Renderer Components

### StatusCellRenderer — Color-Coded by Cell Status

```typescript
const statusColors: Record<CellStatus, { bg: string; text: string; border: string }> = {
  generating:  { bg: 'var(--cell-bg-generating)',  text: 'var(--cell-text-generating)',  border: 'var(--cell-border-generating)' },
  ai_done:     { bg: 'var(--cell-bg-ai-done)',     text: 'var(--cell-text-ai-done)',     border: 'var(--cell-border-ai-done)' },
  human_edit:  { bg: 'var(--cell-bg-human-edit)',  text: 'var(--cell-text-human-edit)',  border: 'var(--cell-border-human-edit)' },
  error:       { bg: 'var(--cell-bg-error)',        text: 'var(--cell-text-error)',       border: 'var(--cell-border-error)' },
  pending:     { bg: 'var(--cell-bg-pending)',      text: 'var(--cell-text-pending)',     border: 'var(--cell-border-pending)' },
}

function StatusCellRenderer({ getValue, row, column }: CellContext<HagridRow, CellValue>) {
  const cellValue = getValue()
  const colors = statusColors[cellValue?.status ?? 'pending']
  
  return (
    <div
      className="hagrid-cell-status"
      style={{
        backgroundColor: colors.bg,
        color: colors.text,
        borderLeft: `3px solid ${colors.border}`,
      }}
      title={`Confidence: ${(cellValue?.confidence ?? 0) * 100}%`}
    >
      {cellValue?.value ?? '—'}
    </div>
  )
}
```

### InlineEditableCell — Double-Click to Edit, Blur to Save

```typescript
function InlineEditableCell({ getValue, row: { index }, column: { id }, table }: CellContext<HagridRow, CellValue>) {
  const initialValue = getValue()
  const [editing, setEditing] = React.useState(false)
  const [value, setValue] = React.useState(initialValue?.value ?? '')

  const onBlur = () => {
    setEditing(false)
    table.options.meta?.updateData(index, id, value)
  }

  const onKeyDown = (e: React.KeyboardEvent) => {
    if (e.key === 'Enter') onBlur()
    if (e.key === 'Escape') {
      setValue(initialValue?.value ?? '')
      setEditing(false)
    }
    if (e.key === 'Tab') {
      e.preventDefault()
      onBlur()
      // Move to next cell — see keyboard navigation section
    }
  }

  React.useEffect(() => { setValue(initialValue?.value ?? '') }, [initialValue])

  if (editing) {
    return (
      <input
        className="hagrid-cell-input"
        value={value as string}
        onChange={(e) => setValue(e.target.value)}
        onBlur={onBlur}
        onKeyDown={onKeyDown}
        autoFocus
      />
    )
  }

  return (
    <div
      className="hagrid-cell-display"
      onDoubleClick={() => setEditing(true)}
      title="Double-click to edit"
    >
      {initialValue?.value ?? '—'}
    </div>
  )
}
```

### GenerationProgressBar — Streaming Progress Animation

```typescript
function GenerationProgressBar({ getValue }: { getValue: () => CellValue }) {
  const cellValue = getValue()
  const [displayProgress, setDisplayProgress] = React.useState(0)

  // Animate from current to target progress when streaming
  React.useEffect(() => {
    if (cellValue?.status !== 'generating') return
    const target = cellValue?.confidence ?? 0
    const start = displayProgress
    const duration = 300 // ms
    const startTime = performance.now()
    
    const animate = (now: number) => {
      const elapsed = now - startTime
      const t = Math.min(elapsed / duration, 1)
      // Ease out cubic
      const eased = 1 - Math.pow(1 - t, 3)
      setDisplayProgress(start + (target - start) * eased)
      if (t < 1) requestAnimationFrame(animate)
    }
    const raf = requestAnimationFrame(animate)
    return () => cancelAnimationFrame(raf)
  }, [cellValue?.confidence, cellValue?.status])

  if (cellValue?.status === 'generating') {
    return (
      <div className="hagrid-progress-bar">
        <div
          className="hagrid-progress-fill"
          style={{ width: `${displayProgress * 100}%` }}
        />
        <span className="hagrid-progress-text">
          {(displayProgress * 100).toFixed(0)}%
        </span>
      </div>
    )
  }

  return <span>{cellValue?.value ?? '—'}</span>
}
```

---

## 5. Virtual Scrolling Setup

### Pattern: Virtualized Rows with TanStack Virtual

The virtualizer must live in the **lowest possible component** to avoid unnecessary re-renders of the entire table on scroll.

```typescript
import { useVirtualizer } from '@tanstack/react-virtual'

function HagridTable({ table }: { table: Table<HagridRow> }) {
  const tableContainerRef = React.useRef<HTMLDivElement>(null)
  const { rows } = table.getRowModel()

  const rowVirtualizer = useVirtualizer({
    count: rows.length,
    estimateSize: () => 36,           // estimated row height (px)
    getScrollElement: () => tableContainerRef.current,
    overscan: 5,                       // rows to render outside viewport
    // Dynamic measurement (optional, for variable-height rows)
    measureElement:
      typeof window !== 'undefined' &&
      navigator.userAgent.indexOf('Firefox') === -1
        ? (el) => el.getBoundingClientRect().height
        : undefined,
  })

  return (
    <div
      ref={tableContainerRef}
      style={{ overflow: 'auto', position: 'relative', height: '100%' }}
    >
      <table style={{ display: 'grid' }}>
        <thead style={{ display: 'grid', position: 'sticky', top: 0, zIndex: 1 }}>
          {table.getHeaderGroups().map(headerGroup => (
            <tr key={headerGroup.id} style={{ display: 'flex', width: '100%' }}>
              {headerGroup.headers.map(header => (
                <th key={header.id} style={{ display: 'flex', width: header.getSize() }}>
                  <FlexRender header={header} />
                </th>
              ))}
            </tr>
          ))}
        </thead>
        <tbody
          style={{
            display: 'grid',
            height: `${rowVirtualizer.getTotalSize()}px`,
            position: 'relative',
          }}
        >
          {rowVirtualizer.getVirtualItems().map(virtualRow => {
            const row = rows[virtualRow.index]
            return (
              <tr
                key={row.id}
                data-index={virtualRow.index}
                ref={(node) => rowVirtualizer.measureElement(node)}
                style={{
                  display: 'flex',
                  position: 'absolute',
                  transform: `translateY(${virtualRow.start}px)`,
                  width: '100%',
                }}
              >
                {row.getVisibleCells().map(cell => (
                  <td key={cell.id} style={{ display: 'flex', width: cell.column.getSize() }}>
                    <FlexRender cell={cell} />
                  </td>
                ))}
              </tr>
            )
          })}
        </tbody>
      </table>
    </div>
  )
}
```

### Performance Note: CSS Grid + Flexbox Layout

Because virtualized rows use `position: absolute`, traditional `<table>` layout can't be used. Instead, use `display: grid` on `<table>`, `<thead>`, `<tbody>`, and `display: flex` on `<tr>`, `<th>`, `<td>`. This ensures proper column alignment.

### Column Resizing Performance Optimization

For column resizing, memoize the table body to avoid expensive re-renders on every resize pixel change:

```typescript
// Pre-calculate column sizes as CSS variables
const columnSizeVars = React.useMemo(() => {
  const headers = table.getFlatHeaders()
  const sizes: Record<string, number> = {}
  headers.forEach(header => {
    sizes[`--header-${header.id}-size`] = header.getSize()
    sizes[`--col-${header.column.id}-size`] = header.column.getSize()
  })
  return sizes
}, [table.getState().columnSizingInfo, table.getState().columnSizing])

// During resize, render a memoized body
{table.getState().columnSizingInfo.isResizingColumn
  ? <MemoizedTableBody table={table} />
  : <TableBody table={table} />
}

// Memoized wrapper
const MemoizedTableBody = React.memo(
  TableBody,
  (prev, next) => prev.table.options.data === next.table.options.data
)
```

---

## 6. Sorting Patterns

### Client-Side Sorting

```typescript
const [sorting, setSorting] = React.useState<SortingState>([])

const table = useReactTable({
  // ...
  getSortedRowModel: getSortedRowModel(),
  onSortingChange: setSorting,
  state: { sorting },
  // enableMultiSort: false,    // disable multi-column sort
  // enableSortingRemoval: false, // require at least one sorted column
})
```

### Custom Sort Functions

```typescript
// For status enum columns with custom ordering
const sortStatusFn: SortingFn<HagridRow> = (rowA, rowB, _columnId) => {
  const order = ['pending', 'generating', 'ai_done', 'human_edit', 'error']
  const statusA = order.indexOf(rowA.original.status)
  const statusB = order.indexOf(rowB.original.status)
  return statusA - statusB
}

// Column definition
{
  accessorKey: 'status',
  header: 'Status',
  sortingFn: sortStatusFn,
}
```

### Sort Indicators in Headers

```typescript
<th onClick={header.column.getToggleSortingHandler()}>
  <FlexRender header={header} />
  {{ asc: ' ▲', desc: ' ▼' }[header.column.getIsSorted() as string] ?? ''}
</th>
```

---

## 7. Filtering Patterns

### Column Filters (Controlled)

```typescript
const [columnFilters, setColumnFilters] = React.useState<ColumnFiltersState>([])

const table = useReactTable({
  // ...
  getFilteredRowModel: getFilteredRowModel(),
  onColumnFiltersChange: setColumnFilters,
  state: { columnFilters },
  filterFns: {}, // register custom filter functions
})

// Per-column filter UI
function ColumnFilter({ column }: { column: Column<HagridRow, unknown> }) {
  const { filterVariant } = column.columnDef.meta ?? {}

  if (filterVariant === 'select') {
    return (
      <select
        value={(column.getFilterValue() ?? '') as string}
        onChange={e => column.setFilterValue(e.target.value)}
      >
        <option value="">All</option>
        <option value="generating">Generating</option>
        <option value="ai_done">AI Done</option>
        <option value="human_edit">Human Edit</option>
        <option value="error">Error</option>
      </select>
    )
  }

  if (filterVariant === 'range') {
    return (
      <div>
        <input
          type="number"
          value={((column.getFilterValue() as [number, number])?.[0] ?? '')}
          onChange={e => column.setFilterValue((old: [number, number]) => [e.target.value, old?.[1]])}
          placeholder="Min"
        />
        <input
          type="number"
          value={((column.getFilterValue() as [number, number])?.[1] ?? '')}
          onChange={e => column.setFilterValue((old: [number, number]) => [old?.[0], e.target.value])}
          placeholder="Max"
        />
      </div>
    )
  }

  return (
    <DebouncedInput
      value={(column.getFilterValue() ?? '') as string}
      onChange={value => column.setFilterValue(value)}
      placeholder="Search..."
      debounce={300}
    />
  )
}
```

### Fuzzy/Global Filtering

```typescript
import { rankItem } from '@tanstack/match-sorter-utils'

const fuzzyFilter: FilterFn<any> = (row, columnId, value, addMeta) => {
  const itemRank = rankItem(row.getValue(columnId), value)
  addMeta(itemRank)
  return itemRank.passed
}

// In useReactTable:
globalFilterFn: fuzzyFilter,
onGlobalFilterChange: setGlobalFilter,
state: { globalFilter },

// Debounced input
function DebouncedInput({
  value: initialValue,
  onChange,
  debounce = 500,
  ...props
}: {
  value: string | number
  onChange: (value: string | number) => void
  debounce?: number
} & Omit<React.InputHTMLAttributes<HTMLInputElement>, 'onChange'>) {
  const [value, setValue] = React.useState(initialValue)
  React.useEffect(() => { setValue(initialValue) }, [initialValue])
  React.useEffect(() => {
    const timeout = setTimeout(() => onChange(value), debounce)
    return () => clearTimeout(timeout)
  }, [value])
  return <input {...props} value={value} onChange={e => setValue(e.target.value)} />
}
```

---

## 8. Column Resizing

```typescript
const table = useReactTable({
  enableColumnResizing: true,
  columnResizeMode: 'onChange',   // live resize (default: 'onEnd')
  defaultColumn: {
    minSize: 80,
    maxSize: 800,
    size: 180,
  },
})

// In <th> render:
<th style={{ position: 'relative', width: header.getSize() }}>
  {flexRender(header.column.columnDef.header, header.getContext())}
  <div
    onDoubleClick={() => header.column.resetSize()}
    onMouseDown={header.getResizeHandler()}
    onTouchStart={header.getResizeHandler()}
    className={`resizer ${header.column.getIsResizing() ? 'isResizing' : ''}`}
    style={{
      position: 'absolute',
      right: 0,
      top: 0,
      height: '100%',
      width: '4px',
      cursor: 'col-resize',
      userSelect: 'none',
      touchAction: 'none',
    }}
  />
</th>
```

---

## 9. Row Selection

```typescript
const [rowSelection, setRowSelection] = React.useState<RowSelectionState>({})

const table = useReactTable({
  enableRowSelection: true,
  enableMultiRowSelection: true,
  onRowSelectionChange: setRowSelection,
  state: { rowSelection },
})

// Checkbox column
{
  id: 'select',
  header: ({ table }) => (
    <IndeterminateCheckbox
      checked={table.getIsAllRowsSelected()}
      indeterminate={table.getIsSomeRowsSelected()}
      onChange={table.getToggleAllRowsSelectedHandler()}
    />
  ),
  cell: ({ row }) => (
    <IndeterminateCheckbox
      checked={row.getIsSelected()}
      disabled={!row.getCanSelect()}
      onChange={row.getToggleSelectedHandler()}
    />
  ),
}
```

---

## 10. Dark Theme CSS Variables

### CSS Custom Properties for Grid

```css
/* ============================================================
   Hagrid Grid — Dark Theme CSS Variables
   ============================================================ */

:root {
  /* --- Backgrounds --- */
  --grid-bg: #1a1b2e;
  --grid-header-bg: #232540;
  --grid-row-even-bg: #1e2038;
  --grid-row-odd-bg: #1a1b2e;
  --grid-row-hover-bg: #2a2d4a;
  --grid-row-selected-bg: #2e3155;

  /* --- Text --- */
  --grid-text: #e2e4f0;
  --grid-text-muted: #8b8da3;
  --grid-header-text: #c4c6d8;

  /* --- Borders --- */
  --grid-border: #2e3155;
  --grid-border-focus: #6366f1;

  /* --- Cell Status Colors --- */
  /* Generating: pulsing amber glow */
  --cell-bg-generating:  rgba(251, 191, 36, 0.08);
  --cell-text-generating: #fbbf24;
  --cell-border-generating: #f59e0b;

  /* AI Done: cool green */
  --cell-bg-ai-done:     rgba(52, 211, 153, 0.08);
  --cell-text-ai-done:   #34d399;
  --cell-border-ai-done: #10b981;

  /* Human Edit: warm blue */
  --cell-bg-human-edit:  rgba(96, 165, 250, 0.08);
  --cell-text-human-edit: #60a5fa;
  --cell-border-human-edit: #3b82f6;

  /* Error: red */
  --cell-bg-error:       rgba(248, 113, 113, 0.1);
  --cell-text-error:     #f87171;
  --cell-border-error:   #ef4444;

  /* Pending: gray */
  --cell-bg-pending:     rgba(156, 163, 175, 0.05);
  --cell-text-pending:   #9ca3af;
  --cell-border-pending: #4b5563;

  /* --- Column Resize Handle --- */
  --resize-handle-bg: #6366f1;
  --resize-handle-hover-bg: #818cf8;
}

/* --- Grid Element Styles --- */

.hagrid-grid {
  background: var(--grid-bg);
  color: var(--grid-text);
  font-size: 13px;
  font-family: 'Inter', -apple-system, sans-serif;
  border: 1px solid var(--grid-border);
  border-radius: 8px;
  overflow: hidden;
}

.hagrid-grid thead {
  background: var(--grid-header-bg);
  user-select: none;
}

.hagrid-grid th {
  padding: 8px 12px;
  font-weight: 600;
  font-size: 12px;
  text-transform: uppercase;
  letter-spacing: 0.05em;
  color: var(--grid-header-text);
  border-bottom: 1px solid var(--grid-border);
  border-right: 1px solid var(--grid-border);
}

.hagrid-grid td {
  padding: 6px 12px;
  border-bottom: 1px solid var(--grid-border);
  border-right: 1px solid var(--grid-border);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}

/* Row striping */
.hagrid-grid tbody tr:nth-child(even) {
  background: var(--grid-row-even-bg);
}
.hagrid-grid tbody tr:nth-child(odd) {
  background: var(--grid-row-odd-bg);
}

/* Row hover */
.hagrid-grid tbody tr:hover {
  background: var(--grid-row-hover-bg);
}

/* Row selected */
.hagrid-grid tbody tr.selected {
  background: var(--grid-row-selected-bg);
  outline: 1px solid var(--grid-border-focus);
}

/* Status-colored cell accent */
.hagrid-cell-status {
  display: flex;
  align-items: center;
  gap: 6px;
  padding: 2px 4px;
  border-radius: 4px;
  border-left: 3px solid transparent;
  transition: background-color 0.2s, border-color 0.2s;
}

/* Inline editing */
.hagrid-cell-input {
  width: 100%;
  background: #1a1b2e;
  color: #e2e4f0;
  border: 1px solid var(--grid-border-focus);
  border-radius: 4px;
  padding: 2px 6px;
  font-size: 13px;
  outline: none;
}

.hagrid-cell-display {
  cursor: default;
  min-height: 20px;
}

/* Progress bar */
.hagrid-progress-bar {
  display: flex;
  align-items: center;
  gap: 8px;
  width: 100%;
}

.hagrid-progress-fill {
  height: 4px;
  background: linear-gradient(90deg, #6366f1, #818cf8);
  border-radius: 2px;
  transition: width 0.1s ease-out;
}

.hagrid-progress-text {
  font-size: 11px;
  color: var(--grid-text-muted);
  min-width: 32px;
}

/* Column resize handle */
.resizer {
  background: transparent;
  transition: background-color 0.15s;
}
.resizer:hover,
.resizer.isResizing {
  background: var(--resize-handle-bg);
}

/* Sortable header cursor */
.sortable-header {
  cursor: pointer;
  user-select: none;
}

/* Loading skeleton for cells being generated */
@keyframes skeleton-pulse {
  0%, 100% { opacity: 0.4; }
  50% { opacity: 0.8; }
}

.hagrid-skeleton {
  height: 14px;
  width: 80%;
  background: var(--cell-bg-generating);
  border-radius: 4px;
  animation: skeleton-pulse 1.5s ease-in-out infinite;
}

/* Scrollbar styling */
.hagrid-grid-container::-webkit-scrollbar {
  width: 8px;
  height: 8px;
}

.hagrid-grid-container::-webkit-scrollbar-track {
  background: var(--grid-bg);
}

.hagrid-grid-container::-webkit-scrollbar-thumb {
  background: #3b3f5c;
  border-radius: 4px;
}

.hagrid-grid-container::-webkit-scrollbar-thumb:hover {
  background: #4f5380;
}
```

---

## 11. Keyboard Navigation

### Tab / Arrow Key Navigation Between Cells

```typescript
function useGridKeyboardNavigation(table: Table<HagridRow>, containerRef: React.RefObject<HTMLDivElement>) {
  const [focusedCell, setFocusedCell] = React.useState<{ row: number; col: string } | null>(null)

  const handleKeyDown = React.useCallback((e: KeyboardEvent) => {
    if (!focusedCell) return
    const rows = table.getRowModel().rows
    const columns = table.getAllColumns()
    const colIndex = columns.findIndex(c => c.id === focusedCell.col)
    let newRow = focusedCell.row
    let newCol = colIndex

    switch (e.key) {
      case 'ArrowDown':
        e.preventDefault()
        newRow = Math.min(newRow + 1, rows.length - 1)
        break
      case 'ArrowUp':
        e.preventDefault()
        newRow = Math.max(newRow - 1, 0)
        break
      case 'ArrowRight':
      case 'Tab':
        e.preventDefault()
        newCol = Math.min(newCol + 1, columns.length - 1)
        break
      case 'ArrowLeft':
        e.preventDefault()
        newCol = Math.max(newCol - 1, 0)
        break
      case 'Enter':
        e.preventDefault()
        // Trigger edit mode on current cell
        triggerEdit(focusedCell)
        return
      default:
        return
    }

    setFocusedCell({ row: newRow, col: columns[newCol]!.id })
    focusCell(containerRef, rows[newRow]!.id, columns[newCol]!.id)
  }, [focusedCell, table])

  React.useEffect(() => {
    const el = containerRef.current
    el?.addEventListener('keydown', handleKeyDown)
    return () => el?.removeEventListener('keydown', handleKeyDown)
  }, [handleKeyDown])

  return { focusedCell, setFocusedCell }
}
```

---

## 12. Performance Optimization Tips

### For Live Streaming Updates

1. **Immutable data updates**: Always create a new array reference for `data` when updating. TanStack Table uses reference equality to detect changes.

2. **Use `useReactTable`'s `autoResetAll` wisely**: Set `autoResetPageIndex: false` when editing data to avoid resetting pagination.

3. **Virtualize aggressively**: With 1M+ rows, always pair TanStack Table with `@tanstack/react-virtual`. Keep the virtualizer in the lowest possible component (don't put it where it re-renders on every scroll tick).

4. **Memoize columns**: Wrap column definitions in `React.useMemo([], [])` since they rarely change.

5. **CSS variables for column resizing**: Instead of calling `column.getSize()` on every cell render, compute all column sizes once as CSS variables on the `<table>` element and reference them via `calc(var(--col-X-size) * 1px)`. This eliminates per-cell re-renders during resize.

6. **Memoize the table body during resize**: During column resize, render a `React.memo`-wrapped table body to avoid re-rendering all cells on every pixel change.

```typescript
const MemoizedTableBody = React.memo(
  TableBody,
  (prev, next) => prev.table.options.data === next.table.options.data
)
```

7. **Batch streaming updates**: When receiving streaming cell values from the LLM, batch updates using `React.startTransition` or a debounce to avoid React committing too frequently (target: max 30 updates/sec).

```typescript
function streamUpdate(cellId: string, partialValue: string) {
  React.startTransition(() => {
    setData(prev => updateCellValue(prev, cellId, partialValue))
  })
}
```

8. **Use `getRowId` option**: Provide a stable row identity function to avoid unnecessary re-renders:

```typescript
const table = useReactTable({
  // ...
  getRowId: (row) => row.id,  // stable ID from your data
})
```

9. **Column visibility**: Pre-compute which columns are visible and only render visible cells. TanStack Table's `getVisibleCells()` already does this.

10. **Wrap cell renderers in `React.memo`**: For complex cell renderers (like the status cell with inline editing), wrap them:

```typescript
const MemoizedStatusCell = React.memo(StatusCellRenderer)
```

---

## 13. Column Definitions for Hagrid

```typescript
const columnHelper = createColumnHelper<HagridRow>()

const defaultColumns = [
  // Selection checkbox
  columnHelper.display({
    id: 'select',
    header: ({ table }) => (/* IndeterminateCheckbox */),
    cell: ({ row }) => (/* IndeterminateCheckbox */),
    size: 40,
    enableResizing: false,
    enableSorting: false,
  }),

  // ID column (only for the key field)
  columnHelper.accessor('id', {
    header: 'ID',
    size: 80,
    enableSorting: false,
    enableColumnFilter: false,
  }),

  // Status column (overall row status)
  columnHelper.accessor('status', {
    header: 'Status',
    size: 120,
    sortingFn: sortStatusFn,
    meta: { filterVariant: 'select' },
    cell: StatusCellRenderer,
  }),

  // Dynamic columns from data schema...
  // Each 'column' in the RowData.columns record becomes a dynamic column
  // These are built at runtime based on the dataset schema
]

// Dynamic columns builder
function buildDynamicColumns(schema: Record<string, ColumnSchema>): ColumnDef<HagridRow>[] {
  return Object.entries(schema).map(([key, colSchema]) => ({
    accessorFn: (row) => row.columns[key] ?? { value: null, status: 'pending', confidence: 0 },
    id: key,
    header: colSchema.label,
    size: colSchema.width ?? 180,
    cell: InlineEditableCell,  // all data cells are editable
    enableColumnFilter: true,
    meta: { filterVariant: colSchema.type === 'number' ? 'range' : 'text' },
  }))
}
```

---

## Key Takeaways

1. **Use v8 (not v9 alpha)** — v8.21.3 is stable and compatible with React 19.
2. **CSS Grid + Flexbox layout** is required for virtualized tables (absolute positioning of rows).
3. **Keep virtualizer low** in the component tree to avoid re-render overhead on scroll.
4. **CSS variables for column sizes** eliminate per-cell re-renders during resize.
5. **Status colors** are cleanly handled via CSS custom properties with per-status classes.
6. **Inline editing** pattern: render `<input>` or `<div>` based on editing state, use table meta's `updateData` on blur.
7. **Batch streaming updates** with `React.startTransition` to keep UI responsive.
