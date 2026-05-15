/**
 * tanstack-components.tsx
 * 
 * Working TypeScript React components for the Hagrid Grid project.
 * Integrates TanStack Table v8 + React 19 + TanStack Virtual.
 * 
 * Components:
 *   - HagridTable        — Full-featured virtualized table
 *   - StatusCellRenderer  — Color-coded status cell
 *   - InlineEditableCell  — Double-click to edit, blur to save
 *   - ColumnHeader        — Sort/filter/resize controls
 *   - GenerationProgressBar — Streaming progress indicator
 *   - IndeterminateCheckbox — Tri-state checkbox for row selection
 *   - DebouncedInput      — Debounced filter input
 *   - ColumnFilter        — Per-column filter (text/range/select)
 */

import React from 'react'
import {
  useReactTable,
  getCoreRowModel,
  getSortedRowModel,
  getFilteredRowModel,
  getPaginationRowModel,
  getFacetedRowModel,
  getFacetedUniqueValues,
  getFacetedMinMaxValues,
  flexRender,
  type ColumnDef,
  type ColumnFiltersState,
  type SortingState,
  type RowSelectionState,
  type ColumnSizingState,
  type Table,
  type Row,
  type CellContext,
  type HeaderContext,
  type FilterFn,
  type SortingFn,
  type Column,
  type RowData,
} from '@tanstack/react-table'
import {
  useVirtualizer,
  type VirtualItem,
  type Virtualizer,
} from '@tanstack/react-virtual'

// ============================================================
// Types
// ============================================================

export type CellStatus = 'generating' | 'ai_done' | 'human_edit' | 'error' | 'pending'

export type CellValue = {
  value: string | number | null
  status: CellStatus
  confidence: number // 0–1
}

export type HagridRow = {
  id: string
  columns: Record<string, CellValue>
  status: CellStatus
  progress: number // 0–100
  error?: string
  metadata: {
    generatedAt?: string
    editedAt?: string
    editCount: number
  }
}

export type ColumnSchema = {
  key: string
  label: string
  type: 'text' | 'number' | 'select'
  width?: number
  options?: string[] // for select type
}

// Allow custom meta properties on table and column definitions
declare module '@tanstack/react-table' {
  interface TableMeta<TData extends RowData> {
    updateData: (rowIndex: number, columnId: string, value: unknown) => void
  }
  interface ColumnMeta<TData extends RowData, TValue> {
    filterVariant?: 'text' | 'range' | 'select'
  }
}

// ============================================================
// Module Augmentation — React 19 compatibility helpers
// ============================================================

// TanStack Table v8 uses `React.MutableRefObject` in older typings.
// React 19 changed the signature. This aliases keep TS happy.
// If you see type errors, cast: `ref as React.RefObject<HTMLDivElement>`

// ============================================================
// Status Colors Map
// ============================================================

const STATUS_CONFIG: Record<CellStatus, { bg: string; text: string; border: string; label: string }> = {
  generating: {
    bg: 'var(--cell-bg-generating, rgba(251, 191, 36, 0.08))',
    text: 'var(--cell-text-generating, #fbbf24)',
    border: 'var(--cell-border-generating, #f59e0b)',
    label: 'Generating...',
  },
  ai_done: {
    bg: 'var(--cell-bg-ai-done, rgba(52, 211, 153, 0.08))',
    text: 'var(--cell-text-ai-done, #34d399)',
    border: 'var(--cell-border-ai-done, #10b981)',
    label: 'AI Generated',
  },
  human_edit: {
    bg: 'var(--cell-bg-human-edit, rgba(96, 165, 250, 0.08))',
    text: 'var(--cell-text-human-edit, #60a5fa)',
    border: 'var(--cell-border-human-edit, #3b82f6)',
    label: 'Human Edited',
  },
  error: {
    bg: 'var(--cell-bg-error, rgba(248, 113, 113, 0.1))',
    text: 'var(--cell-text-error, #f87171)',
    border: 'var(--cell-border-error, #ef4444)',
    label: 'Error',
  },
  pending: {
    bg: 'var(--cell-bg-pending, rgba(156, 163, 175, 0.05))',
    text: 'var(--cell-text-pending, #9ca3af)',
    border: 'var(--cell-border-pending, #4b5563)',
    label: 'Pending',
  },
}

// ============================================================
// Custom Sorting Functions
// ============================================================

/** Sort rows by CellStatus in a meaningful order: pending → generating → ai_done → human_edit → error */
export const sortStatusFn: SortingFn<HagridRow> = (rowA, rowB, _columnId) => {
  const order: CellStatus[] = ['pending', 'generating', 'ai_done', 'human_edit', 'error']
  const a = order.indexOf(rowA.original.status)
  const b = order.indexOf(rowB.original.status)
  return a - b
}

// ============================================================
// Custom Filter Functions
// ============================================================

/** Fuzzy text filter using ranking (requires @tanstack/match-sorter-utils) */
export const fuzzyFilter: FilterFn<any> = (row, columnId, value, addMeta) => {
  // Simple fallback if match-sorter-utils is not available
  const cellValue = row.getValue(columnId)
  if (cellValue == null) return false
  const search = String(value).toLowerCase()
  const text = String(cellValue).toLowerCase()
  const passed = text.includes(search)
  addMeta({ itemRank: passed ? text.indexOf(search) : Infinity })
  return passed
}

// ============================================================
// IndeterminateCheckbox
// ============================================================

interface IndeterminateCheckboxProps {
  checked?: boolean
  indeterminate?: boolean
  disabled?: boolean
  onChange?: (e: React.ChangeEvent<HTMLInputElement>) => void
  className?: string
}

export function IndeterminateCheckbox({
  checked,
  indeterminate,
  disabled,
  onChange,
  className = '',
}: IndeterminateCheckboxProps) {
  const ref = React.useRef<HTMLInputElement>(null!)

  React.useEffect(() => {
    if (ref.current) {
      ref.current.indeterminate = !checked && !!indeterminate
    }
  }, [ref, checked, indeterminate])

  return (
    <input
      type="checkbox"
      ref={ref}
      checked={checked}
      disabled={disabled}
      onChange={onChange}
      className={`cursor-pointer ${className}`}
    />
  )
}

// ============================================================
// DebouncedInput
// ============================================================

interface DebouncedInputProps extends Omit<React.InputHTMLAttributes<HTMLInputElement>, 'onChange'> {
  value: string | number
  onChange: (value: string | number) => void
  debounce?: number
}

export function DebouncedInput({
  value: initialValue,
  onChange,
  debounce = 500,
  ...props
}: DebouncedInputProps) {
  const [value, setValue] = React.useState(initialValue)

  React.useEffect(() => {
    setValue(initialValue)
  }, [initialValue])

  React.useEffect(() => {
    const timeout = setTimeout(() => {
      onChange(value)
    }, debounce)
    return () => clearTimeout(timeout)
  }, [value])

  return <input {...props} value={value} onChange={(e) => setValue(e.target.value)} />
}

// ============================================================
// ColumnFilter
// ============================================================

interface ColumnFilterProps {
  column: Column<any, unknown>
}

export function ColumnFilter({ column }: ColumnFilterProps) {
  const columnFilterValue = column.getFilterValue()
  const { filterVariant } = column.columnDef.meta ?? {}

  if (filterVariant === 'select') {
    return (
      <select
        value={(columnFilterValue ?? '') as string}
        onChange={(e) => column.setFilterValue(e.target.value)}
        className="hagrid-filter-select"
        onClick={(e) => e.stopPropagation()}
      >
        <option value="">All</option>
        <option value="generating">Generating</option>
        <option value="ai_done">AI Done</option>
        <option value="human_edit">Human Edit</option>
        <option value="error">Error</option>
        <option value="pending">Pending</option>
      </select>
    )
  }

  if (filterVariant === 'range') {
    const value = columnFilterValue as [number, number] | undefined
    return (
      <div className="hagrid-filter-range" onClick={(e) => e.stopPropagation()}>
        <DebouncedInput
          type="number"
          value={value?.[0] ?? ''}
          onChange={(v) => column.setFilterValue((old: [number, number]) => [v, old?.[1]])}
          placeholder="Min"
          debounce={300}
        />
        <DebouncedInput
          type="number"
          value={value?.[1] ?? ''}
          onChange={(v) => column.setFilterValue((old: [number, number]) => [old?.[0], v])}
          placeholder="Max"
          debounce={300}
        />
      </div>
    )
  }

  return (
    <DebouncedInput
      className="hagrid-filter-text"
      onChange={(value) => column.setFilterValue(value)}
      placeholder="Search..."
      type="text"
      value={(columnFilterValue ?? '') as string}
      debounce={300}
    />
  )
}

// ============================================================
// StatusCellRenderer
// ============================================================

interface StatusCellRendererProps extends CellContext<HagridRow, CellStatus> {}

export function StatusCellRenderer({ getValue }: StatusCellRendererProps) {
  const status = getValue() ?? 'pending'
  const config = STATUS_CONFIG[status] ?? STATUS_CONFIG.pending

  return (
    <div
      className="hagrid-cell-status"
      style={{
        backgroundColor: config.bg,
        color: config.text,
        borderLeftColor: config.border,
      }}
      title={config.label}
    >
      <span
        className="hagrid-status-dot"
        style={{
          backgroundColor: config.border,
          width: 8,
          height: 8,
          borderRadius: '50%',
          display: 'inline-block',
          flexShrink: 0,
        }}
      />
      {status === 'generating' ? (
        <span className="hagrid-skeleton-inline" style={{ width: 60, height: 12, borderRadius: 2 }} />
      ) : (
        config.label
      )}
    </div>
  )
}

// ============================================================
// InlineEditableCell
// ============================================================

interface InlineEditableCellProps extends CellContext<HagridRow, CellValue> {}

export function InlineEditableCell({
  getValue,
  row: { index },
  column: { id },
  table,
}: InlineEditableCellProps) {
  const initialValue = getValue()
  const [isEditing, setIsEditing] = React.useState(false)
  const [value, setValue] = React.useState(initialValue?.value ?? '')
  const inputRef = React.useRef<HTMLInputElement>(null)

  // Sync with external changes (e.g., streaming updates)
  React.useEffect(() => {
    if (!isEditing) {
      setValue(initialValue?.value ?? '')
    }
  }, [initialValue, isEditing])

  const save = React.useCallback(() => {
    setIsEditing(false)
    table.options.meta?.updateData(index, id, value)
  }, [table, index, id, value])

  const handleKeyDown = React.useCallback(
    (e: React.KeyboardEvent<HTMLInputElement>) => {
      if (e.key === 'Enter') {
        e.preventDefault()
        save()
      } else if (e.key === 'Escape') {
        setValue(initialValue?.value ?? '')
        setIsEditing(false)
      } else if (e.key === 'Tab') {
        e.preventDefault()
        save()
        // Focus management for Tab navigation is handled by
        // the parent grid's keyboard navigation system
      }
    },
    [save, initialValue],
  )

  // If the cell is in "generating" status and not being edited, show a skeleton
  if (initialValue?.status === 'generating' && !isEditing) {
    return (
      <div className="hagrid-generating-cell">
        <GenerationProgressBar getValue={() => initialValue} />
      </div>
    )
  }

  if (isEditing) {
    return (
      <input
        ref={inputRef}
        className="hagrid-cell-input"
        value={String(value)}
        onChange={(e) => setValue(e.target.value)}
        onBlur={save}
        onKeyDown={handleKeyDown}
        autoFocus
      />
    )
  }

  return (
    <div
      className="hagrid-cell-display"
      onDoubleClick={() => setIsEditing(true)}
      title="Double-click to edit"
    >
      {initialValue?.value ?? '—'}
    </div>
  )
}

// ============================================================
// GenerationProgressBar
// ============================================================

interface GenerationProgressBarProps {
  getValue: () => CellValue
}

export function GenerationProgressBar({ getValue }: GenerationProgressBarProps) {
  const cellValue = getValue()
  const [animatedProgress, setAnimatedProgress] = React.useState(0)

  React.useEffect(() => {
    if (cellValue?.status !== 'generating') {
      setAnimatedProgress(cellValue?.confidence ?? 0)
      return
    }

    const target = cellValue?.confidence ?? 0
    const start = animatedProgress
    const duration = 300 // ms
    const startTime = performance.now()

    let raf: number
    const animate = (now: number) => {
      const elapsed = now - startTime
      const t = Math.min(elapsed / duration, 1)
      // Ease-out cubic
      const eased = 1 - Math.pow(1 - t, 3)
      setAnimatedProgress(start + (target - start) * eased)
      if (t < 1) {
        raf = requestAnimationFrame(animate)
      }
    }
    raf = requestAnimationFrame(animate)
    return () => cancelAnimationFrame(raf)
  }, [cellValue?.confidence, cellValue?.status])

  const percentage = Math.round(animatedProgress * 100)

  return (
    <div className="hagrid-progress-bar">
      <div className="hagrid-progress-track">
        <div
          className="hagrid-progress-fill"
          style={{ width: `${percentage}%` }}
        />
      </div>
      <span className="hagrid-progress-text">{percentage}%</span>
      <span className="hagrid-progress-ellipsis">...</span>
    </div>
  )
}

// ============================================================
// ColumnHeader
// ============================================================

interface ColumnHeaderProps {
  header: HeaderContext<HagridRow, any>['header'] & {
    id: string
    colSpan: number
    isPlaceholder: boolean
    column: Column<HagridRow, any>
    getContext: () => any
    getResizeHandler: () => (e: React.MouseEvent | React.TouchEvent) => void
    getSize: () => number
  }
}

export function ColumnHeader({ header }: ColumnHeaderProps) {
  if (header.isPlaceholder) {
    return <th key={header.id} colSpan={header.colSpan} style={{ width: header.getSize() }} />
  }

  const column = header.column
  const sortDirection = column.getIsSorted() as string | false

  return (
    <th
      key={header.id}
      colSpan={header.colSpan}
      style={{
        width: header.getSize(),
        position: 'relative',
        userSelect: 'none',
      }}
      className="hagrid-column-header"
    >
      <div
        className={`hagrid-header-content ${column.getCanSort() ? 'sortable' : ''}`}
        onClick={column.getCanSort() ? column.getToggleSortingHandler() : undefined}
        title={
          column.getCanSort()
            ? column.getNextSortingOrder() === 'asc'
              ? 'Sort ascending'
              : column.getNextSortingOrder() === 'desc'
                ? 'Sort descending'
                : 'Clear sort'
            : undefined
        }
      >
        <span className="hagrid-header-label">
          {flexRender(column.columnDef.header, header.getContext())}
        </span>
        {sortDirection && (
          <span className="hagrid-sort-indicator">
            {sortDirection === 'asc' ? ' ▲' : ' ▼'}
          </span>
        )}
      </div>

      {/* Column filter */}
      {column.getCanFilter() && (
        <div className="hagrid-header-filter" onClick={(e) => e.stopPropagation()}>
          <ColumnFilter column={column as any} />
        </div>
      )}

      {/* Column resize handle */}
      <div
        className={`hagrid-resize-handle ${column.getIsResizing() ? 'isResizing' : ''}`}
        onDoubleClick={() => column.resetSize()}
        onMouseDown={header.getResizeHandler()}
        onTouchStart={header.getResizeHandler()}
      />
    </th>
  )
}

// ============================================================
// RowSelectionCell
// ============================================================

interface RowSelectionCellProps {
  row: Row<HagridRow>
  table: Table<HagridRow>
}

export function RowSelectionCell({ row, table }: RowSelectionCellProps) {
  return (
    <td className="hagrid-cell-checkbox" style={{ width: 40, textAlign: 'center' }}>
      <IndeterminateCheckbox
        checked={row.getIsSelected()}
        disabled={!row.getCanSelect()}
        indeterminate={row.getIsSomeSelected()}
        onChange={row.getToggleSelectedHandler()}
      />
    </td>
  )
}

// ============================================================
// TableBodyRow (Virtualized)
// ============================================================

interface TableBodyRowProps {
  row: Row<HagridRow>
  virtualRow: VirtualItem
  rowVirtualizer: Virtualizer<HTMLDivElement, HTMLTableRowElement>
  table: Table<HagridRow>
}

export const TableBodyRow = React.memo(function TableBodyRow({
  row,
  virtualRow,
  rowVirtualizer,
  table,
}: TableBodyRowProps) {
  const isSelected = row.getIsSelected()

  return (
    <tr
      data-index={virtualRow.index}
      ref={(node) => rowVirtualizer.measureElement(node)}
      className={`hagrid-row ${isSelected ? 'selected' : ''}`}
      style={{
        display: 'flex',
        position: 'absolute',
        transform: `translateY(${virtualRow.start}px)`,
        width: '100%',
      }}
    >
      {row.getVisibleCells().map((cell) => (
        <td
          key={cell.id}
          className="hagrid-cell"
          style={{
            display: 'flex',
            alignItems: 'center',
            width: cell.column.getSize(),
            minWidth: cell.column.getSize(),
          }}
        >
          {flexRender(cell.column.columnDef.cell, cell.getContext())}
        </td>
      ))}
    </tr>
  )
})

// ============================================================
// TableBody (Virtualized)
// ============================================================

interface TableBodyProps {
  table: Table<HagridRow>
  tableContainerRef: React.RefObject<HTMLDivElement | null>
}

export function TableBody({ table, tableContainerRef }: TableBodyProps) {
  const { rows } = table.getRowModel()

  const rowVirtualizer = useVirtualizer<HTMLDivElement, HTMLTableRowElement>({
    count: rows.length,
    estimateSize: () => 36,
    getScrollElement: () => tableContainerRef.current,
    overscan: 10,
    measureElement:
      typeof window !== 'undefined' && !navigator.userAgent.includes('Firefox')
        ? (element) => element.getBoundingClientRect().height
        : undefined,
  })

  return (
    <tbody
      className="hagrid-tbody"
      style={{
        display: 'grid',
        height: `${rowVirtualizer.getTotalSize()}px`,
        position: 'relative',
      }}
    >
      {rowVirtualizer.getVirtualItems().map((virtualRow) => {
        const row = rows[virtualRow.index]!
        return (
          <TableBodyRow
            key={row.id}
            row={row}
            virtualRow={virtualRow}
            rowVirtualizer={rowVirtualizer}
            table={table}
          />
        )
      })}
    </tbody>
  )
}

/**
 * Memoized TableBody — use during column resizing to avoid expensive re-renders.
 */
export const MemoizedTableBody = React.memo(
  TableBody,
  (prev, next) => prev.table.options.data === next.table.options.data,
) as typeof TableBody

// ============================================================
// Column Size CSS Variable Helper
// ============================================================

export function useColumnSizeVars(table: Table<HagridRow>) {
  return React.useMemo(() => {
    const headers = table.getFlatHeaders()
    const vars: Record<string, number> = {}
    for (let i = 0; i < headers.length; i++) {
      const header = headers[i]!
      vars[`--header-${header.id}-size`] = header.getSize()
      vars[`--col-${header.column.id}-size`] = header.column.getSize()
    }
    return vars
  }, [table.getState().columnSizingInfo, table.getState().columnSizing])
}

// ============================================================
// Column Definitions Builder
// ============================================================

export function buildHagridColumns(schema: ColumnSchema[]): ColumnDef<HagridRow>[] {
  const columns: ColumnDef<HagridRow>[] = [
    // Row selection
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
          indeterminate={row.getIsSomeSelected()}
          onChange={row.getToggleSelectedHandler()}
        />
      ),
      size: 40,
      enableResizing: false,
      enableSorting: false,
      enableColumnFilter: false,
    },
    // Row status
    {
      accessorKey: 'status',
      header: 'Status',
      cell: StatusCellRenderer as any,
      size: 120,
      sortingFn: sortStatusFn,
      meta: { filterVariant: 'select' } as any,
    },
  ]

  // Dynamic columns from schema
  for (const colSchema of schema) {
    columns.push({
      accessorFn: (row) => row.columns[colSchema.key] ?? { value: null, status: 'pending' as CellStatus, confidence: 0 },
      id: colSchema.key,
      header: colSchema.label,
      size: colSchema.width ?? 180,
      cell: InlineEditableCell as any,
      enableColumnFilter: true,
      meta: { filterVariant: colSchema.type === 'number' ? 'range' : 'text' } as any,
    })
  }

  return columns
}

// ============================================================
// HagridTable — Main Component
// ============================================================

interface HagridTableProps {
  /** Row data */
  data: HagridRow[]
  /** Callback when data changes (inline editing) */
  onDataChange: React.Dispatch<React.SetStateAction<HagridRow[]>>
  /** Column schema for dynamic columns */
  columnSchema: ColumnSchema[]
  /** Optional class name */
  className?: string
  /** Optional row count to display */
  showRowCount?: boolean
  /** Enable column resizing */
  enableColumnResize?: boolean
  /** Enable sorting */
  enableSorting?: boolean
  /** Enable multi-sort */
  enableMultiSort?: boolean
  /** Enable filtering */
  enableFiltering?: boolean
  /** Enable row selection */
  enableRowSelection?: boolean
  /** Enable pagination (default: false — use virtual scrolling) */
  enablePagination?: boolean
  /** Page size for pagination (default: 50) */
  pageSize?: number
}

export function HagridTable({
  data,
  onDataChange,
  columnSchema,
  className = '',
  showRowCount = true,
  enableColumnResize = true,
  enableSorting = true,
  enableMultiSort = true,
  enableFiltering = true,
  enableRowSelection = true,
  enablePagination = false,
  pageSize = 50,
}: HagridTableProps) {
  // Table state
  const [sorting, setSorting] = React.useState<SortingState>([])
  const [columnFilters, setColumnFilters] = React.useState<ColumnFiltersState>([])
  const [rowSelection, setRowSelection] = React.useState<RowSelectionState>({})
  const [columnSizing, setColumnSizing] = React.useState<ColumnSizingState>({})
  const [globalFilter, setGlobalFilter] = React.useState('')

  const containerRef = React.useRef<HTMLDivElement>(null!)

  // Stable columns definition
  const columns = React.useMemo(
    () => buildHagridColumns(columnSchema),
    [columnSchema],
  )

  // Table instance
  const table = useReactTable({
    data,
    columns,
    enableColumnResizing: enableColumnResize,
    columnResizeMode: 'onChange',
    defaultColumn: {
      minSize: 60,
      maxSize: 600,
      size: 150,
    },
    getCoreRowModel: getCoreRowModel(),
    getSortedRowModel: enableSorting ? getSortedRowModel() : undefined,
    getFilteredRowModel: enableFiltering ? getFilteredRowModel() : undefined,
    ...(enablePagination ? { getPaginationRowModel: getPaginationRowModel() } : {}),
    getFacetedRowModel: enableFiltering ? getFacetedRowModel() : undefined,
    getFacetedUniqueValues: enableFiltering ? getFacetedUniqueValues() : undefined,
    getFacetedMinMaxValues: enableFiltering ? getFacetedMinMaxValues() : undefined,
    enableSorting,
    enableMultiSort,
    onSortingChange: setSorting,
    onColumnFiltersChange: setColumnFilters,
    onRowSelectionChange: enableRowSelection ? setRowSelection : undefined,
    onColumnSizingChange: setColumnSizing,
    enableRowSelection,
    enableMultiRowSelection: enableRowSelection,
    globalFilterFn: fuzzyFilter,
    onGlobalFilterChange: setGlobalFilter,
    autoResetPageIndex: false,
    getRowId: (row) => row.id,
    state: {
      sorting: enableSorting ? sorting : undefined,
      columnFilters: enableFiltering ? columnFilters : undefined,
      rowSelection: enableRowSelection ? rowSelection : undefined,
      columnSizing,
      globalFilter: enableFiltering ? globalFilter : undefined,
    },
    meta: {
      updateData: (rowIndex: number, columnId: string, value: unknown) => {
        onDataChange((prev) =>
          prev.map((row, idx) => {
            if (idx !== rowIndex) return row
            return {
              ...row,
              metadata: { ...row.metadata, editedAt: new Date().toISOString(), editCount: row.metadata.editCount + 1 },
              columns: {
                ...row.columns,
                [columnId]: {
                  ...row.columns[columnId],
                  value: value as string | number | null,
                  status: 'human_edit' as CellStatus,
                },
              },
            }
          }),
        )
      },
    },
    debugTable: process.env.NODE_ENV === 'development',
  })

  // Pre-calculate column size CSS variables for performance
  const columnSizeVars = useColumnSizeVars(table)

  const totalRows = data.length
  const isResizing = !!table.getState().columnSizingInfo.isResizingColumn

  return (
    <div className={`hagrid-grid-wrapper ${className}`}>
      {/* Toolbar */}
      <div className="hagrid-toolbar">
        {showRowCount && (
          <span className="hagrid-row-count">{totalRows.toLocaleString()} rows</span>
        )}
        {enableFiltering && (
          <DebouncedInput
            value={globalFilter}
            onChange={(value) => setGlobalFilter(String(value))}
            placeholder="Search all columns..."
            debounce={300}
            className="hagrid-global-filter"
          />
        )}
        {enablePagination && (
          <div className="hagrid-pagination">
            <button onClick={() => table.setPageIndex(0)} disabled={!table.getCanPreviousPage()}>
              {'<<'}
            </button>
            <button onClick={() => table.previousPage()} disabled={!table.getCanPreviousPage()}>
              {'<'}
            </button>
            <span>
              Page {table.getState().pagination.pageIndex + 1} of {table.getPageCount()}
            </span>
            <button onClick={() => table.nextPage()} disabled={!table.getCanNextPage()}>
              {'>'}
            </button>
            <button onClick={() => table.setPageIndex(table.getPageCount() - 1)} disabled={!table.getCanNextPage()}>
              {'>>'}
            </button>
          </div>
        )}
      </div>

      {/* Table Container */}
      <div
        ref={containerRef}
        className="hagrid-grid-container"
        style={{
          overflow: 'auto',
          position: 'relative',
          height: '600px',
          ...(columnSizeVars as React.CSSProperties),
        }}
        tabIndex={0}
      >
        <table className="hagrid-grid" style={{ display: 'grid', width: table.getTotalSize() }}>
          {/* Header */}
          <thead className="hagrid-thead" style={{ display: 'grid', position: 'sticky', top: 0, zIndex: 2 }}>
            {table.getHeaderGroups().map((headerGroup) => (
              <tr key={headerGroup.id} className="hagrid-header-row" style={{ display: 'flex', width: '100%' }}>
                {headerGroup.headers.map((header) => (
                  <ColumnHeader
                    key={header.id}
                    header={
                      {
                        ...header,
                        getContext: () => header.getContext(),
                        getResizeHandler: () => header.getResizeHandler(),
                      } as any
                    }
                  />
                ))}
              </tr>
            ))}
          </thead>

          {/* Body */}
          {isResizing ? (
            <MemoizedTableBody table={table} tableContainerRef={containerRef} />
          ) : (
            <TableBody table={table} tableContainerRef={containerRef} />
          )}
        </table>
      </div>

      {/* Debug info */}
      {process.env.NODE_ENV === 'development' && (
        <details className="hagrid-debug">
          <summary>Table State</summary>
          <pre>{JSON.stringify(table.getState(), null, 2)}</pre>
        </details>
      )}
    </div>
  )
}

// ============================================================
// useGridKeyboardNavigation
// ============================================================

export function useGridKeyboardNavigation(
  table: Table<HagridRow>,
  containerRef: React.RefObject<HTMLDivElement | null>,
) {
  const [focusedCell, setFocusedCell] = React.useState<{ row: number; col: string } | null>(null)

  const focusCell = React.useCallback(
    (rowId: string, colId: string) => {
      if (!containerRef.current) return
      const cell = containerRef.current.querySelector(
        `[data-row-id="${rowId}"][data-col-id="${colId}"]`,
      ) as HTMLElement | null
      cell?.focus()
    },
    [containerRef],
  )

  const handleKeyDown = React.useCallback(
    (e: KeyboardEvent) => {
      if (!focusedCell) return

      const rows = table.getRowModel().rows
      const columns = table.getAllLeafColumns()
      const colIndex = columns.findIndex((c) => c.id === focusedCell.col)
      if (colIndex === -1) return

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
          if (!e.shiftKey) {
            e.preventDefault()
            newCol = Math.min(newCol + 1, columns.length - 1)
          }
          break
        case 'ArrowLeft':
          e.preventDefault()
          newCol = Math.max(newCol - 1, 0)
          break
        case 'Home':
          e.preventDefault()
          newCol = 0
          break
        case 'End':
          e.preventDefault()
          newCol = columns.length - 1
          break
        default:
          return
      }

      const newFocus = { row: newRow, col: columns[newCol]!.id }
      setFocusedCell(newFocus)
      focusCell(rows[newRow]!.id, columns[newCol]!.id)
    },
    [focusedCell, table, focusCell],
  )

  React.useEffect(() => {
    const el = containerRef.current
    if (!el) return
    el.addEventListener('keydown', handleKeyDown)
    return () => el.removeEventListener('keydown', handleKeyDown)
  }, [handleKeyDown, containerRef])

  return { focusedCell, setFocusedCell }
}

// ============================================================
// useStreamingUpdate — Batch streaming cell updates
// ============================================================

export function useStreamingUpdate() {
  const [data, setData] = React.useState<HagridRow[]>([])
  const pendingRef = React.useRef<Map<string, { rowIndex: number; colKey: string; value: string; confidence: number }[]>>(new Map())
  const rafRef = React.useRef<number>()

  const flushUpdates = React.useCallback(() => {
    const updates = pendingRef.current
    if (updates.size === 0) return

    pendingRef.current = new Map()
    setData((prev) => {
      const next = [...prev]
      for (const [, cells] of updates) {
        for (const cell of cells) {
          const row = next[cell.rowIndex]
          if (!row) continue
          next[cell.rowIndex] = {
            ...row,
            columns: {
              ...row.columns,
              [cell.colKey]: {
                value: cell.value,
                status: 'generating' as CellStatus,
                confidence: cell.confidence,
              },
            },
          }
        }
      }
      return next
    })
  }, [])

  const pushUpdate = React.useCallback(
    (rowIndex: number, colKey: string, value: string, confidence: number) => {
      const key = `${rowIndex}:${colKey}`
      if (!pendingRef.current.has(key)) {
        pendingRef.current.set(key, [])
      }
      pendingRef.current.get(key)!.push({ rowIndex, colKey, value, confidence })

      // Schedule flush on next animation frame
      if (!rafRef.current) {
        rafRef.current = requestAnimationFrame(() => {
          rafRef.current = undefined
          flushUpdates()
        })
      }
    },
    [flushUpdates],
  )

  React.useEffect(() => {
    return () => {
      if (rafRef.current) cancelAnimationFrame(rafRef.current)
    }
  }, [])

  return { data, setData, pushUpdate }
}
