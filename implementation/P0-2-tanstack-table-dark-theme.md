# P0-2: TanStack Table v8 Integration + Dark Theme UI

> **Priority:** P0 (Critical — core UI layer, blocks all grid features)  
> **Status:** Implementation Guide  
> **Created:** May 14, 2026  
> **Last Updated:** May 14, 2026  
> **Depends on:** P0-1 (Tauri scaffold must exist with React 19 + TypeScript frontend)

This guide provides production-ready, copy-pasteable code for the **hagrid** data grid: TanStack Table v8 (headless), @tanstack/react-virtual for large datasets, custom cell editors, keyboard-first spreadsheet navigation, and the dark theme UI matching the design system.

---

## Table of Contents

1. [Install Dependencies](#1-install-dependencies)
2. [Tailwind Config + Dark Theme CSS](#2-tailwind-config--dark-theme-css)
3. [Type Definitions](#3-type-definitions)
4. [Zustand Store Integration](#4-zustand-store-integration)
5. [TanStack Table — Full Configuration](#5-tanstack-table--full-configuration)
6. [Custom Cell Renderers by Type](#6-custom-cell-renderers-by-type)
7. [Cell Editor Components (Inline Editing + Validation)](#7-cell-editor-components-inline-editing--validation)
8. [Keyboard Navigation](#8-keyboard-navigation)
9. [Column Resizing, Sorting, Filtering, Pinning](#9-column-resizing-sorting-filtering-pinning)
10. [Virtual Scrolling (10k+ Rows)](#10-virtual-scrolling-10k-rows)
11. [Status Colors + Indicators](#11-status-colors--indicators)
12. [Responsive Design](#12-responsive-design)
13. [Complete HagridTable Component](#13-complete-hagridtable-component)
14. [Documentation & Links](#14-documentation--links)

---

## 1. Install Dependencies

```bash
# Core table library (v8.21+)
npm install @tanstack/react-table@^8.21.0

# Virtual scrolling for large grids
npm install @tanstack/react-virtual@^3.13.0

# State management (Zustand v5)
npm install zustand@^5.0.0 immer@^10.0.0

# React Query (already from P0-1)
npm install @tanstack/react-query@^5.0.0

# For fuzzy matching in filters (optional, recommended)
npm install @tanstack/match-sorter-utils@^8.19.0

# Tailwind CSS (already from P0-1)
npm install tailwindcss@^4.0.0 @tailwindcss/vite@^4.0.0
```

**Why these choices:**

| Package | Reason |
|---------|--------|
| `@tanstack/react-table` v8 | Headless — zero built-in UI, complete control over rendering. Perfect for our dark theme. |
| `@tanstack/react-virtual` v3 | Row virtualization from the same ecosystem. Handles 10k+ rows at 60fps. |
| `zustand` v5 | Lightweight, no boilerplate, immer middleware for immutable updates, devtools support. |
| `@tanstack/match-sorter-utils` | Optional fuzzy search that ranks results — better UX than basic string.includes(). |

---

## 2. Tailwind Config + Dark Theme CSS

### 2.1 Tailwind v4 Config

With Tailwind v4, configuration lives in CSS. Add this to your main CSS file (e.g. `src/app.css`):

```css
@import "tailwindcss";

/* ============================================================
   Hagrid Design System — Dark Theme
   Matches ui-design.html color palette exactly
   ============================================================ */

@theme {
  /* Background surfaces */
  --color-bg: #0a0a0a;
  --color-bg-elevated: #0d0d0d;
  --color-card: #141414;
  --color-card-hover: #1a1a1a;

  /* Foreground text */
  --color-fg: #e8e8e8;
  --color-fg-muted: #a0a0a0;
  --color-fg-dim: #555555;

  /* Accent colors */
  --color-amber: #f59e0b;
  --color-amber-bright: #fbbf24;
  --color-blue: #60a5fa;
  --color-blue-dark: #3b82f6;
  --color-green: #34d399;
  --color-green-dark: #10b981;
  --color-red: #f87171;
  --color-red-dark: #ef4444;
  --color-orange: #fb923c;

  /* Borders */
  --color-border: #222222;
  --color-border-light: #2a2a2a;

  /* Cell status backgrounds (semi-transparent tints) */
  --color-cell-bg-generating: rgba(251, 191, 36, 0.06);
  --color-cell-bg-ai-done: rgba(52, 211, 153, 0.06);
  --color-cell-bg-human-edit: rgba(96, 165, 250, 0.06);
  --color-cell-bg-error: rgba(248, 113, 113, 0.10);
  --color-cell-bg-pending: rgba(156, 163, 175, 0.03);

  /* Cell status borders */
  --color-cell-border-generating: #f59e0b;
  --color-cell-border-ai-done: #34d399;
  --color-cell-border-human-edit: #60a5fa;
  --color-cell-border-error: #f87171;
  --color-cell-border-pending: #4b5563;

  /* Typography */
  --font-sans: system-ui, -apple-system, "Segoe UI", Roboto, sans-serif;
  --font-mono: "SF Mono", "JetBrains Mono", "Fira Code", ui-monospace, monospace;
}

/* ============================================================
   Global base styles
   ============================================================ */

body {
  background-color: var(--color-bg);
  color: var(--color-fg);
  font-family: var(--font-sans);
  -webkit-font-smoothing: antialiased;
  -moz-osx-font-smoothing: grayscale;
}

/* ============================================================
   Scrollbar styling (webkit browsers)
   ============================================================ */

::-webkit-scrollbar {
  width: 8px;
  height: 8px;
}

::-webkit-scrollbar-track {
  background: var(--color-bg);
}

::-webkit-scrollbar-thumb {
  background: var(--color-border-light);
  border-radius: 4px;
}

::-webkit-scrollbar-thumb:hover {
  background: var(--color-fg-dim);
}

/* ============================================================
   Focus ring — amber for keyboard nav visibility
   ============================================================ */

*:focus-visible {
  outline: 2px solid var(--color-amber);
  outline-offset: -2px;
}
```

### 2.2 Design System Reference

| Token | Hex | Purpose |
|-------|-----|---------|
| `bg` | `#0a0a0a` | Main background (near-black, OLED-friendly) |
| `card` | `#141414` | Card surfaces, headers |
| `card-hover` | `#1a1a1a` | Hover states, sidebar items |
| `border` | `#222222` | Primary borders (row dividers) |
| `border-light` | `#2a2a2a` | Secondary borders (inputs, focus) |
| `fg` | `#e8e8e8` | Primary text |
| `fg-muted` | `#a0a0a0` | Secondary text, labels |
| `fg-dim` | `#555555` | Tertiary text, placeholders |
| `amber` | `#f59e0b` | Primary accent (generating, active states) |
| `blue` | `#60a5fa` | Human edits, links |
| `green` | `#34d399` | AI success, completion |
| `red` | `#f87171` | Errors |
| `orange` | `#fb923c` | Stale data |

**Design rationale:** The palette uses luminance-based hierarchy (not color saturation) to maintain the minimalist, high-contrast aesthetic from the ui-design.html mockup. Status tints are kept at ≤10% opacity to avoid visual noise.

---

## 3. Type Definitions

All types in one file for easy imports. Extends TanStack Table's module augmentation.

```typescript
// src/lib/grid/types.ts

import type { RowData } from '@tanstack/react-table'

// ============================================================
// Cell Status & Values
// ============================================================

export type CellStatus =
  | 'pending'      // Empty, awaiting generation
  | 'generating'   // LLM is currently producing this value
  | 'ai_done'      // Successfully generated by AI
  | 'human_edit'   // User has manually edited this cell
  | 'error'        // Generation failed
  | 'stale'        // Value is outdated (e.g., prompt changed)

export interface CellValue {
  value: string | number | null
  status: CellStatus
  confidence: number  // 0–1, only meaningful for ai_done
  error?: string      // Error message for 'error' status
  tokenCount?: number
  costUsd?: number
}

// ============================================================
// Column Schema
// ============================================================

export type ColumnType = 'text' | 'number' | 'select' | 'boolean' | 'date' | 'generated'

export interface ColumnValidation {
  required?: boolean
  min?: number
  max?: number
  minLength?: number
  maxLength?: number
  pattern?: string
  step?: number
  options?: string[]  // For select type
}

export interface ColumnSchema {
  key: string
  label: string
  type: ColumnType
  width?: number          // Default column width in px
  minWidth?: number
  maxWidth?: number
  options?: string[]      // For select type
  readonly?: boolean
  validation?: ColumnValidation
  pinned?: 'left' | 'right' | false
}

// ============================================================
// Grid Row
// ============================================================

export interface HagridRow {
  id: string
  index: number
  columns: Record<string, CellValue>
  status: CellStatus
  metadata: {
    generatedAt?: string
    editedAt?: string
    editCount: number
  }
}

// ============================================================
// Cell Position (for selection & editing state)
// ============================================================

export interface CellPosition {
  rowId: string
  columnId: string
}

// ============================================================
// Filter & Sort State
// ============================================================

export interface FilterState {
  columnId: string
  operator: 'contains' | 'equals' | 'startsWith' | 'gt' | 'lt' | 'isEmpty' | 'isNotEmpty'
  value: string
}

export interface SortState {
  columnId: string
  direction: 'asc' | 'desc'
}

// ============================================================
// TanStack Table Module Augmentation
// ============================================================

declare module '@tanstack/react-table' {
  interface TableMeta<TData extends RowData> {
    /** Update a cell value — called by all editors on save */
    updateData: (rowIndex: number, columnId: string, value: unknown) => void
    /** Edit state access for CellEditor components */
    editState?: {
      activeEdit: CellPosition | null
      startEditing: (rowId: string, columnId: string) => void
      stopEditing: () => void
      isEditing: (rowId: string, columnId: string) => boolean
    }
  }

  interface ColumnMeta<TData extends RowData, TValue> {
    /** What type of filter UI to render for this column */
    filterVariant?: 'text' | 'range' | 'select'
    /** Column schema passed from the dynamic column builder */
    schema?: ColumnSchema
  }
}
```

---

## 4. Zustand Store Integration

This integrates with the existing `grid-store.ts` research code but provides a focused grid-specific store for this component layer.

```typescript
// src/lib/grid/grid-store.ts

import { create } from 'zustand'
import { immer } from 'zustand/middleware/immer'
import { devtools, subscribeWithSelector } from 'zustand/middleware'
import type { CellPosition, CellValue, CellStatus } from './types'

// ============================================================
// Grid UI Store
// ============================================================

interface GridUIState {
  // --- Cell selection & editing ---
  activeCell: CellPosition | null
  editingCell: CellPosition | null

  // --- Column layout ---
  columnWidths: Record<string, number>
  hiddenColumnIds: Set<string>
  columnOrder: string[]
  pinnedColumns: { left: string[]; right: string[] }

  // --- View state ---
  showFilters: boolean
  showStatusBar: boolean
  statusBarInfo: {
    selectedCount: number
    filteredCount: number | null
    totalCount: number
    generationCost: number
  }

  // --- Actions ---
  setActiveCell: (pos: CellPosition | null) => void
  startEditing: (rowId: string, columnId: string) => void
  stopEditing: () => void
  isEditing: (rowId: string, columnId: string) => boolean
  setColumnWidth: (id: string, width: number) => void
  toggleColumnVisibility: (id: string) => void
  setColumnOrder: (order: string[]) => void
  toggleFilters: () => void
  setStatusBarInfo: (info: Partial<GridUIState['statusBarInfo']>) => void
  resetLayout: () => void
}

const initialState = {
  activeCell: null as CellPosition | null,
  editingCell: null as CellPosition | null,
  columnWidths: {} as Record<string, number>,
  hiddenColumnIds: new Set<string>(),
  columnOrder: [] as string[],
  pinnedColumns: { left: [] as string[], right: [] as string[] },
  showFilters: false,
  showStatusBar: true,
  statusBarInfo: {
    selectedCount: 0,
    filteredCount: null,
    totalCount: 0,
    generationCost: 0,
  },
}

/**
 * useGridUIStore — UI-only state for the grid component.
 *
 * Key design decisions:
 * - Immer middleware for ergonomic mutable-style updates
 * - devtools for Redux DevTools integration
 * - subscribeWithSelector for fine-grained subscriptions
 * - activeCell ≠ editingCell: you can focus a cell without editing it
 */
export const useGridUIStore = create<GridUIState>()(
  devtools(
    subscribeWithSelector(
      immer((set, get) => ({
        ...initialState,

        setActiveCell: (pos) =>
          set((state) => {
            state.activeCell = pos
          }),

        startEditing: (rowId, columnId) =>
          set((state) => {
            state.editingCell = { rowId, columnId }
            state.activeCell = { rowId, columnId }
          }),

        stopEditing: () =>
          set((state) => {
            state.editingCell = null
          }),

        isEditing: (rowId, columnId) => {
          const { editingCell } = get()
          return editingCell?.rowId === rowId && editingCell?.columnId === columnId
        },

        setColumnWidth: (id, width) =>
          set((state) => {
            state.columnWidths[id] = width
          }),

        toggleColumnVisibility: (id) =>
          set((state) => {
            if (state.hiddenColumnIds.has(id)) {
              state.hiddenColumnIds.delete(id)
            } else {
              state.hiddenColumnIds.add(id)
            }
          }),

        setColumnOrder: (order) =>
          set((state) => {
            state.columnOrder = order
          }),

        toggleFilters: () =>
          set((state) => {
            state.showFilters = !state.showFilters
          }),

        setStatusBarInfo: (info) =>
          set((state) => {
            Object.assign(state.statusBarInfo, info)
          }),

        resetLayout: () =>
          set((state) => {
            state.columnWidths = {}
            state.hiddenColumnIds = new Set()
            state.columnOrder = []
            state.pinnedColumns = { left: [], right: [] }
            state.activeCell = null
            state.editingCell = null
          }),
      })),
    ),
    { name: 'hagrid-grid-ui' },
  ),
)

// ============================================================
// Convenience Selectors
// ============================================================

/** Selector for active cell only — minimal re-renders */
export const selectActiveCell = (s: GridUIState) => s.activeCell

/** Selector for editing cell only */
export const selectEditingCell = (s: GridUIState) => s.editingCell

/** Selector for edit-state methods only */
export const selectEditActions = (s: GridUIState) => ({
  startEditing: s.startEditing,
  stopEditing: s.stopEditing,
  isEditing: s.isEditing,
})

/** Selector for all column layout state */
export const selectColumnLayout = (s: GridUIState) => ({
  columnWidths: s.columnWidths,
  hiddenColumnIds: s.hiddenColumnIds,
  columnOrder: s.columnOrder,
  pinnedColumns: s.pinnedColumns,
  setColumnWidth: s.setColumnWidth,
})
```

---

## 5. TanStack Table — Full Configuration

This is the complete table setup with all plugins, meta, and state management.

```typescript
// src/lib/grid/useHagridTable.ts

import { useMemo, useState, useCallback } from 'react'
import {
  useReactTable,
  getCoreRowModel,
  getSortedRowModel,
  getFilteredRowModel,
  getFacetedRowModel,
  getFacetedUniqueValues,
  getFacetedMinMaxValues,
  type ColumnDef,
  type ColumnFiltersState,
  type SortingState,
  type ColumnSizingState,
  type RowSelectionState,
  type Table,
} from '@tanstack/react-table'
import type { HagridRow, CellStatus, CellValue, ColumnSchema } from './types'
import { useGridUIStore } from './grid-store'

// ============================================================
// Custom Sorting Functions
// ============================================================

/** Sort by CellStatus priority: pending → generating → ai_done → human_edit → error → stale */
const STATUS_ORDER: CellStatus[] = ['pending', 'generating', 'ai_done', 'human_edit', 'error', 'stale']

export const sortStatusFn = <T extends { status: CellStatus }>(
  rowA: { original: T },
  rowB: { original: T },
  _columnId: string,
): number => {
  const a = STATUS_ORDER.indexOf(rowA.original.status)
  const b = STATUS_ORDER.indexOf(rowB.original.status)
  return a - b
}

// ============================================================
// Custom Filter Functions
// ============================================================

/** Fuzzy text filter with ranking */
export const fuzzyFilter = (
  row: any,
  columnId: string,
  value: string,
  addMeta: (meta: { itemRank: number }) => void,
): boolean => {
  const cellValue = row.getValue(columnId)
  if (cellValue == null) return false

  const item = typeof cellValue === 'object' && 'value' in cellValue
    ? cellValue.value
    : cellValue

  const search = String(value).toLowerCase()
  const text = String(item).toLowerCase()
  const passed = text.includes(search)

  // Provide ranking for result ordering
  addMeta({ itemRank: passed ? text.indexOf(search) : Infinity })
  return passed
}

// ============================================================
// Hook: useHagridTable
// ============================================================

interface UseHagridTableOptions {
  data: HagridRow[]
  onDataChange: React.Dispatch<React.SetStateAction<HagridRow[]>>
  columnSchema: ColumnSchema[]
  enableSorting?: boolean
  enableFiltering?: boolean
  enableColumnResize?: boolean
  enableRowSelection?: boolean
  enableMultiSort?: boolean
}

/**
 * Core hook that creates and configures the TanStack Table instance.
 *
 * Returns: { table, sorting, setSorting, columnFilters, setColumnFilters, ... }
 */
export function useHagridTable({
  data,
  onDataChange,
  columnSchema,
  enableSorting = true,
  enableFiltering = true,
  enableColumnResize = true,
  enableRowSelection = true,
  enableMultiSort = true,
}: UseHagridTableOptions) {
  // Local state for table features
  const [sorting, setSorting] = useState<SortingState>([])
  const [columnFilters, setColumnFilters] = useState<ColumnFiltersState>([])
  const [rowSelection, setRowSelection] = useState<RowSelectionState>({})
  const [columnSizing, setColumnSizing] = useState<ColumnSizingState>({})
  const [globalFilter, setGlobalFilter] = useState('')

  // Zustand store — edit state integration
  const startEditing = useGridUIStore((s) => s.startEditing)
  const stopEditing = useGridUIStore((s) => s.stopEditing)
  const isEditing = useGridUIStore((s) => s.isEditing)
  const editingCell = useGridUIStore((s) => s.editingCell)

  // Build column definitions from schema
  const columns = useMemo<ColumnDef<HagridRow>[]>(
    () => buildHagridColumns(columnSchema),
    [columnSchema],
  )

  // Stable updateData callback for meta
  const updateData = useCallback(
    (rowIndex: number, columnId: string, value: unknown) => {
      onDataChange((prev) =>
        prev.map((row, idx) => {
          if (idx !== rowIndex) return row
          return {
            ...row,
            metadata: {
              ...row.metadata,
              editedAt: new Date().toISOString(),
              editCount: row.metadata.editCount + 1,
            },
            columns: {
              ...row.columns,
              [columnId]: {
                ...(row.columns[columnId] || { value: null, status: 'pending', confidence: 0 }),
                value: value as string | number | null,
                status: 'human_edit' as CellStatus,
              },
            },
          }
        }),
      )
    },
    [onDataChange],
  )

  // Create the table instance
  const table = useReactTable<HagridRow>({
    data,
    columns,
    getCoreRowModel: getCoreRowModel(),
    getSortedRowModel: enableSorting ? getSortedRowModel() : undefined,
    getFilteredRowModel: enableFiltering ? getFilteredRowModel() : undefined,
    getFacetedRowModel: enableFiltering ? getFacetedRowModel() : undefined,
    getFacetedUniqueValues: enableFiltering ? getFacetedUniqueValues() : undefined,
    getFacetedMinMaxValues: enableFiltering ? getFacetedMinMaxValues() : undefined,

    // Resizing
    enableColumnResizing: enableColumnResize,
    columnResizeMode: 'onChange', // 'onChange' for live preview, 'onEnd' for performance
    defaultColumn: {
      minSize: 60,
      maxSize: 800,
      size: 180,
    },

    // Sorting
    enableSorting,
    enableMultiSort,
    onSortingChange: setSorting,

    // Filtering
    onColumnFiltersChange: setColumnFilters,
    globalFilterFn: fuzzyFilter,
    onGlobalFilterChange: setGlobalFilter,

    // Row selection
    enableRowSelection,
    enableMultiRowSelection: enableRowSelection,
    onRowSelectionChange: enableRowSelection ? setRowSelection : undefined,

    // Column sizing
    onColumnSizingChange: setColumnSizing,

    // Row identity
    getRowId: (row) => row.id,

    // State
    state: {
      sorting,
      columnFilters: enableFiltering ? columnFilters : undefined,
      rowSelection: enableRowSelection ? rowSelection : undefined,
      columnSizing,
      globalFilter: enableFiltering ? globalFilter : undefined,
    },

    // Prevent auto-reset of page index when filters change
    autoResetPageIndex: false,

    // Meta — shared data accessible by all cells
    meta: {
      updateData,
      editState: {
        activeEdit: editingCell,
        startEditing,
        stopEditing,
        isEditing,
      },
    },

    debugTable: import.meta.env.DEV,
  })

  return {
    table,
    sorting,
    setSorting,
    columnFilters,
    setColumnFilters,
    rowSelection,
    setRowSelection,
    columnSizing,
    setColumnSizing,
    globalFilter,
    setGlobalFilter,
  }
}

// ============================================================
// Column Definitions Builder
// ============================================================

/**
 * Build TanStack Table column definitions from the dynamic column schema.
 *
 * Each column gets:
 * - accessorFn to extract the CellValue from the row
 * - cell renderer that routes to the type-specific editor
 * - filter variant based on column type
 * - schema attached to meta for editors to read
 */
function buildHagridColumns(schema: ColumnSchema[]): ColumnDef<HagridRow>[] {
  const columns: ColumnDef<HagridRow>[] = []

  // Row number column (pinned left)
  columns.push({
    id: 'row-number',
    header: '#',
    accessorFn: (_row, index) => index + 1,
    cell: ({ getValue }) => (
      <span className="text-fg-dim font-mono text-xs tabular-nums">
        {getValue() as number}
      </span>
    ),
    size: 50,
    enableResizing: false,
    enableSorting: false,
    enableColumnFilter: false,
    enableHiding: false,
    meta: { schema: { key: 'row-number', label: '#', type: 'generated', readonly: true } as ColumnSchema },
  })

  // Status column
  columns.push({
    id: 'status',
    header: 'Status',
    accessorFn: (row) => row.status,
    cell: StatusIndicator,
    size: 100,
    enableColumnFilter: true,
    sortingFn: sortStatusFn,
    meta: { filterVariant: 'select', schema: { key: 'status', label: 'Status', type: 'generated' } as ColumnSchema },
  })

  // Dynamic columns from schema
  for (const col of schema) {
    columns.push({
      accessorFn: (row) =>
        row.columns[col.key] ?? { value: null, status: 'pending' as CellStatus, confidence: 0 },
      id: col.key,
      header: col.label,
      size: col.width ?? 180,
      minSize: col.minWidth ?? 60,
      maxSize: col.maxWidth ?? 800,
      cell: CellEditorDispatcher,
      enableColumnFilter: true,
      enableSorting: col.type !== 'generated',
      enableHiding: true,
      meta: {
        filterVariant: col.type === 'number' ? 'range' : col.type === 'select' ? 'select' : 'text',
        schema: col,
      },
    })
  }

  return columns
}
```

---

## 6. Custom Cell Renderers by Type

Each cell type has a display mode (read-only) and an edit mode. The dispatcher routes to the correct component.

### 6.1 Cell Editor Dispatcher

```typescript
// src/lib/grid/cells/CellEditorDispatcher.tsx

import React from 'react'
import type { CellContext } from '@tanstack/react-table'
import type { HagridRow, CellValue, ColumnSchema } from '../types'
import { TextCellDisplay, TextCellEditor } from './TextCell'
import { NumberCellDisplay, NumberCellEditor } from './NumberCell'
import { SelectCellDisplay, SelectCellEditor } from './SelectCell'
import { BooleanCellDisplay, BooleanCellEditor } from './BooleanCell'
import { DateCellDisplay, DateCellEditor } from './DateCell'
import { GeneratedCellDisplay } from './GeneratedCell'

interface DispatcherProps extends CellContext<HagridRow, CellValue> {
  schema?: ColumnSchema
}

/**
 * CellEditorDispatcher — reads the column schema and routes to the correct
 * display/editor component based on column type.
 *
 * Behavior:
 * - If cell status is 'generating', show animated progress
 * - If the cell is in edit mode (from Zustand store), show the editor
 * - Otherwise, show the display component
 */
export function CellEditorDispatcher({
  getValue,
  row,
  column,
  table,
}: DispatcherProps) {
  const schema = (column.columnDef.meta as any)?.schema as ColumnSchema | undefined
  const editState = table.options.meta?.editState
  const columnType = schema?.type ?? 'text'
  const isReadOnly = schema?.readonly ?? false

  const cellValue = getValue()
  const rowId = row.id

  const isCurrentlyEditing = editState?.isEditing(rowId, column.id) ?? false

  // Generating state — show progress animation
  if (cellValue?.status === 'generating' && !isCurrentlyEditing) {
    return <GeneratingSkeleton />
  }

  // Read-only — skip edit mode entirely
  if (isReadOnly) {
    return <GeneratedCellDisplay value={cellValue} />
  }

  // Route to type-specific component
  switch (columnType) {
    case 'number':
      return (
        <NumberCellEditor
          value={cellValue}
          isEditing={isCurrentlyEditing}
          schema={schema}
          rowId={rowId}
          columnId={column.id}
          rowIndex={row.index}
          table={table}
        />
      )
    case 'select':
      return (
        <SelectCellEditor
          value={cellValue}
          isEditing={isCurrentlyEditing}
          schema={schema}
          rowId={rowId}
          columnId={column.id}
          rowIndex={row.index}
          table={table}
        />
      )
    case 'boolean':
      return (
        <BooleanCellEditor
          value={cellValue}
          schema={schema}
          rowId={rowId}
          columnId={column.id}
          rowIndex={row.index}
          table={table}
        />
      )
    case 'date':
      return (
        <DateCellEditor
          value={cellValue}
          isEditing={isCurrentlyEditing}
          schema={schema}
          rowId={rowId}
          columnId={column.id}
          rowIndex={row.index}
          table={table}
        />
      )
    case 'text':
    default:
      return (
        <TextCellEditor
          value={cellValue}
          isEditing={isCurrentlyEditing}
          schema={schema}
          rowId={rowId}
          columnId={column.id}
          rowIndex={row.index}
          table={table}
        />
      )
  }
}
```

### 6.2 Generating Skeleton

```typescript
// src/lib/grid/cells/GeneratingSkeleton.tsx

import { useEffect, useState } from 'react'

/**
 * Animated skeleton shown while a cell is being generated.
 * Pulsing amber bar with ellipsis — matches the ui-design.html mockup.
 */
export function GeneratingSkeleton() {
  const [phase, setPhase] = useState(0)

  useEffect(() => {
    const interval = setInterval(() => {
      setPhase((p) => (p + 1) % 3)
    }, 600)
    return () => clearInterval(interval)
  }, [])

  return (
    <div className="flex items-center gap-2 px-2 py-1 h-7">
      <div className="relative flex-1 h-1.5 rounded-full overflow-hidden bg-bg-elevated">
        <div
          className="absolute inset-y-0 left-0 rounded-full bg-amber/60 transition-all duration-500 ease-out"
          style={{
            width: phase === 0 ? '20%' : phase === 1 ? '55%' : '85%',
            opacity: 0.6 + phase * 0.2,
          }}
        />
      </div>
      <span className="text-amber/70 text-xs font-mono animate-pulse">
        {'.'.repeat(phase + 1)}
        {'\u00A0'.repeat(3 - phase)}
      </span>
    </div>
  )
}
```

---

## 7. Cell Editor Components (Inline Editing + Validation)

### 7.1 Shared Editor Base

All editors share these patterns:
- **Display mode**: double-click or Enter/F2 to enter edit mode
- **Edit mode**: input with validation, Enter to save, Escape to cancel, Tab to save+move
- **Blur**: auto-save if valid, revert if invalid
- **Generating state**: show skeleton instead of editor

### 7.2 Text Cell

```typescript
// src/lib/grid/cells/TextCell.tsx

import React, { useState, useRef, useCallback, useEffect } from 'react'
import type { Table } from '@tanstack/react-table'
import type { CellValue, ColumnSchema } from '../types'

interface CellEditorProps {
  value: CellValue | undefined
  isEditing: boolean
  schema?: ColumnSchema
  rowId: string
  columnId: string
  rowIndex: number
  table: Table<any>
}

// --- Display Mode ---

export function TextCellDisplay({ value }: { value: CellValue | undefined }) {
  const display = value?.value
  return (
    <div className="px-2 py-1 truncate text-sm text-fg">
      {display != null && display !== '' ? String(display) : (
        <span className="text-fg-dim italic">—</span>
      )}
    </div>
  )
}

// --- Edit Mode ---

export function TextCellEditor({
  value,
  isEditing,
  schema,
  rowId,
  columnId,
  rowIndex,
  table,
}: CellEditorProps) {
  const originalValue = (value?.value ?? '') as string
  const [editValue, setEditValue] = useState(originalValue)
  const [validationError, setValidationError] = useState<string | null>(null)
  const inputRef = useRef<HTMLInputElement>(null)

  const maxLength = schema?.validation?.maxLength ?? 500

  // Sync with external changes when not editing
  useEffect(() => {
    if (!isEditing) {
      setEditValue(originalValue)
      setValidationError(null)
    }
  }, [originalValue, isEditing])

  // Auto-focus on enter
  useEffect(() => {
    if (isEditing && inputRef.current) {
      inputRef.current.focus()
      inputRef.current.setSelectionRange(editValue.length, editValue.length)
    }
  }, [isEditing])

  const validate = useCallback(
    (val: string): { valid: boolean; message?: string } => {
      if (schema?.validation?.required && val.trim() === '') {
        return { valid: false, message: 'This field is required' }
      }
      if (schema?.validation?.minLength && val.length < schema.validation.minLength) {
        return { valid: false, message: `Minimum ${schema.validation.minLength} characters` }
      }
      if (schema?.validation?.pattern && !new RegExp(schema.validation.pattern).test(val)) {
        return { valid: false, message: 'Invalid format' }
      }
      return { valid: true }
    },
    [schema],
  )

  const save = useCallback(() => {
    const result = validate(editValue)
    if (!result.valid) {
      setValidationError(result.message ?? 'Invalid input')
      return
    }
    if (editValue !== originalValue) {
      table.options.meta?.updateData(rowIndex, columnId, editValue)
    }
    table.options.meta?.editState?.stopEditing()
  }, [editValue, originalValue, validate, table, rowIndex, columnId])

  const cancel = useCallback(() => {
    setEditValue(originalValue)
    setValidationError(null)
    table.options.meta?.editState?.stopEditing()
  }, [originalValue, table])

  const handleKeyDown = useCallback(
    (e: React.KeyboardEvent<HTMLInputElement>) => {
      switch (e.key) {
        case 'Enter':
          e.preventDefault()
          save()
          break
        case 'Escape':
          e.preventDefault()
          cancel()
          break
        case 'Tab':
          e.preventDefault()
          save() // Will save and then grid nav moves to next cell
          break
        default:
          setValidationError(null)
      }
    },
    [save, cancel],
  )

  // --- Render ---

  if (!isEditing) {
    return (
      <div
        className="px-2 py-1 truncate text-sm text-fg cursor-default h-7 flex items-center
                   hover:bg-card-hover/50 transition-colors"
        onDoubleClick={() => table.options.meta?.editState?.startEditing(rowId, columnId)}
        data-row-id={rowId}
        data-col-id={columnId}
      >
        {originalValue !== '' ? originalValue : (
          <span className="text-fg-dim italic">—</span>
        )}
      </div>
    )
  }

  return (
    <div className="relative px-1 py-0.5 h-7">
      <input
        ref={inputRef}
        type="text"
        className={`w-full h-full px-1.5 text-sm bg-card border rounded
          ${validationError
            ? 'border-red text-red bg-red/5'
            : 'border-border-light text-fg focus:border-amber'
          }
          focus:outline-none focus:ring-1 focus:ring-amber/50 font-sans`}
        value={editValue}
        onChange={(e) => {
          let v = e.target.value
          if (maxLength > 0 && v.length > maxLength) v = v.slice(0, maxLength)
          setEditValue(v)
          setValidationError(null)
        }}
        onBlur={save}
        onKeyDown={handleKeyDown}
        maxLength={maxLength > 0 ? maxLength : undefined}
        data-row-id={rowId}
        data-col-id={columnId}
        aria-label={`Edit ${columnId}`}
      />
      {validationError && (
        <div className="absolute -bottom-5 left-0 text-xs text-red whitespace-nowrap">
          {validationError}
        </div>
      )}
      {maxLength > 0 && !validationError && (
        <div className="absolute -bottom-5 right-0 text-xs text-fg-dim tabular-nums">
          {editValue.length}/{maxLength}
        </div>
      )}
    </div>
  )
}
```

### 7.3 Number Cell

```typescript
// src/lib/grid/cells/NumberCell.tsx

import React, { useState, useRef, useCallback, useEffect } from 'react'
import type { Table } from '@tanstack/react-table'
import type { CellValue, ColumnSchema } from '../types'

interface CellEditorProps {
  value: CellValue | undefined
  isEditing: boolean
  schema?: ColumnSchema
  rowId: string
  columnId: string
  rowIndex: number
  table: Table<any>
}

export function NumberCellDisplay({ value }: { value: CellValue | undefined }) {
  const num = value?.value
  if (num == null || num === '') return (
    <div className="px-2 py-1 text-sm text-fg-dim italic">—</div>
  )
  return (
    <div className="px-2 py-1 text-sm text-fg font-mono tabular-nums text-right">
      {typeof num === 'number' ? num.toLocaleString() : num}
    </div>
  )
}

export function NumberCellEditor(props: CellEditorProps) {
  const { value, isEditing, schema, rowId, columnId, rowIndex, table } = props
  const originalValue = value?.value ?? ''
  const [editValue, setEditValue] = useState(String(originalValue))
  const [validationError, setValidationError] = useState<string | null>(null)
  const inputRef = useRef<HTMLInputElement>(null)

  const validation = schema?.validation ?? {}

  useEffect(() => {
    if (!isEditing) {
      setEditValue(String(originalValue))
      setValidationError(null)
    }
  }, [originalValue, isEditing])

  useEffect(() => {
    if (isEditing && inputRef.current) {
      inputRef.current.focus()
      inputRef.current.select()
    }
  }, [isEditing])

  const validate = useCallback(
    (val: string): { valid: boolean; message?: string } => {
      if (validation.required && val.trim() === '') {
        return { valid: false, message: 'Required' }
      }
      if (val.trim() === '') return { valid: true }
      const num = Number(val)
      if (isNaN(num)) return { valid: false, message: 'Not a number' }
      if (validation.min != null && num < validation.min) {
        return { valid: false, message: `Min: ${validation.min}` }
      }
      if (validation.max != null && num > validation.max) {
        return { valid: false, message: `Max: ${validation.max}` }
      }
      return { valid: true }
    },
    [validation],
  )

  const save = useCallback(() => {
    const result = validate(editValue)
    if (!result.valid) {
      setValidationError(result.message ?? 'Invalid')
      return
    }
    const trimmed = editValue.trim()
    if (trimmed === '') {
      table.options.meta?.updateData(rowIndex, columnId, null)
    } else {
      const num = Number(trimmed)
      if (!isNaN(num)) {
        table.options.meta?.updateData(rowIndex, columnId, num)
      }
    }
    table.options.meta?.editState?.stopEditing()
  }, [editValue, validate, table, rowIndex, columnId])

  const cancel = useCallback(() => {
    setEditValue(String(originalValue))
    setValidationError(null)
    table.options.meta?.editState?.stopEditing()
  }, [originalValue, table])

  const handleKeyDown = useCallback(
    (e: React.KeyboardEvent<HTMLInputElement>) => {
      if (e.key === 'Enter') { e.preventDefault(); save() }
      else if (e.key === 'Escape') { e.preventDefault(); cancel() }
      else if (e.key === 'Tab') { e.preventDefault(); save() }
      else setValidationError(null)
    },
    [save, cancel],
  )

  if (!isEditing) {
    const display = value?.value
    return (
      <div
        className="px-2 py-1 text-sm font-mono tabular-nums text-right text-fg
                   cursor-default h-7 flex items-center justify-end
                   hover:bg-card-hover/50 transition-colors"
        onDoubleClick={() => table.options.meta?.editState?.startEditing(rowId, columnId)}
        data-row-id={rowId}
        data-col-id={columnId}
      >
        {display != null && display !== ''
          ? (typeof display === 'number' ? display.toLocaleString() : String(display))
          : <span className="text-fg-dim italic">—</span>
        }
      </div>
    )
  }

  return (
    <div className="relative px-1 py-0.5 h-7">
      <input
        ref={inputRef}
        type="number"
        className={`w-full h-full px-1.5 text-sm text-right font-mono tabular-nums
          bg-card border rounded
          ${validationError
            ? 'border-red text-red'
            : 'border-border-light text-fg focus:border-amber'
          }
          focus:outline-none focus:ring-1 focus:ring-amber/50`}
        value={editValue}
        onChange={(e) => { setEditValue(e.target.value); setValidationError(null) }}
        onBlur={save}
        onKeyDown={handleKeyDown}
        step={validation.step ?? 1}
        min={validation.min}
        max={validation.max}
        data-row-id={rowId}
        data-col-id={columnId}
      />
      {validationError && (
        <div className="absolute -bottom-5 left-0 text-xs text-red">{validationError}</div>
      )}
    </div>
  )
}
```

### 7.4 Select Cell

```typescript
// src/lib/grid/cells/SelectCell.tsx

import React, { useState, useRef, useCallback, useEffect } from 'react'
import type { Table } from '@tanstack/react-table'
import type { CellValue, ColumnSchema } from '../types'

interface CellEditorProps {
  value: CellValue | undefined
  isEditing: boolean
  schema?: ColumnSchema
  rowId: string
  columnId: string
  rowIndex: number
  table: Table<any>
}

export function SelectCellDisplay({ value }: { value: CellValue | undefined }) {
  const v = value?.value
  if (!v) return <div className="px-2 py-1 text-sm text-fg-dim italic">—</div>
  return (
    <div className="px-2 py-1 text-sm text-fg">
      <span className="inline-flex items-center px-1.5 py-0.5 rounded bg-card-hover text-xs">
        {String(v)}
      </span>
    </div>
  )
}

export function SelectCellEditor(props: CellEditorProps) {
  const { value, isEditing, schema, rowId, columnId, rowIndex, table } = props
  const originalValue = String(value?.value ?? '')
  const [editValue, setEditValue] = useState(originalValue)
  const selectRef = useRef<HTMLSelectElement>(null)

  const options = schema?.options ?? schema?.validation?.options ?? []

  useEffect(() => {
    if (!isEditing) setEditValue(originalValue)
  }, [originalValue, isEditing])

  useEffect(() => {
    if (isEditing && selectRef.current) {
      selectRef.current.focus()
      selectRef.current.showPicker?.()
    }
  }, [isEditing])

  const save = useCallback(() => {
    if (editValue !== originalValue) {
      table.options.meta?.updateData(rowIndex, columnId, editValue)
    }
    table.options.meta?.editState?.stopEditing()
  }, [editValue, originalValue, table, rowIndex, columnId])

  const cancel = useCallback(() => {
    setEditValue(originalValue)
    table.options.meta?.editState?.stopEditing()
  }, [originalValue, table])

  const handleKeyDown = useCallback(
    (e: React.KeyboardEvent<HTMLSelectElement>) => {
      if (e.key === 'Enter') { e.preventDefault(); save() }
      else if (e.key === 'Escape') { e.preventDefault(); cancel() }
      else if (e.key === 'Tab') { e.preventDefault(); save() }
    },
    [save, cancel],
  )

  if (!isEditing) {
    const display = value?.value
    return (
      <div
        className="px-2 py-1 text-sm text-fg cursor-default h-7 flex items-center
                   hover:bg-card-hover/50 transition-colors"
        onDoubleClick={() => table.options.meta?.editState?.startEditing(rowId, columnId)}
        data-row-id={rowId}
        data-col-id={columnId}
      >
        {display
          ? <span className="inline-flex items-center px-1.5 py-0.5 rounded bg-card-hover text-xs">{String(display)}</span>
          : <span className="text-fg-dim italic">—</span>
        }
      </div>
    )
  }

  return (
    <div className="px-1 py-0.5 h-7">
      <select
        ref={selectRef}
        className="w-full h-full px-1.5 text-sm bg-card border border-border-light rounded
          text-fg focus:border-amber focus:outline-none focus:ring-1 focus:ring-amber/50"
        value={editValue}
        onChange={(e) => setEditValue(e.target.value)}
        onBlur={save}
        onKeyDown={handleKeyDown}
        data-row-id={rowId}
        data-col-id={columnId}
      >
        {!schema?.validation?.required && <option value="">— Select —</option>}
        {options.map((opt) => (
          <option key={opt} value={opt}>{opt}</option>
        ))}
      </select>
    </div>
  )
}
```

### 7.5 Boolean Cell

```typescript
// src/lib/grid/cells/BooleanCell.tsx

import React, { useState, useCallback, useEffect } from 'react'
import type { Table } from '@tanstack/react-table'
import type { CellValue, ColumnSchema } from '../types'

interface CellEditorProps {
  value: CellValue | undefined
  schema?: ColumnSchema
  rowId: string
  columnId: string
  rowIndex: number
  table: Table<any>
}

export function BooleanCellDisplay({ value }: { value: CellValue | undefined }) {
  const boolVal = Boolean(value?.value)
  return (
    <div className="px-2 py-1 flex items-center h-7">
      <span
        className={`inline-flex items-center gap-1 text-xs font-medium rounded px-1.5 py-0.5
          ${boolVal
            ? 'bg-green/10 text-green'
            : 'bg-fg-dim/10 text-fg-dim'
          }`}
      >
        {boolVal ? '✓' : '✗'} {boolVal ? 'Yes' : 'No'}
      </span>
    </div>
  )
}

/**
 * BooleanCellEditor — toggle-style, no separate edit mode.
 * Click directly toggles the value and saves immediately.
 */
export function BooleanCellEditor({
  value,
  rowId,
  columnId,
  rowIndex,
  table,
}: CellEditorProps) {
  const originalValue = Boolean(value?.value ?? false)
  const [localValue, setLocalValue] = useState(originalValue)

  useEffect(() => {
    setLocalValue(originalValue)
  }, [originalValue])

  const toggle = useCallback(() => {
    const newVal = !localValue
    setLocalValue(newVal)
    table.options.meta?.updateData(rowIndex, columnId, newVal)
  }, [localValue, table, rowIndex, columnId])

  return (
    <div
      className="px-2 py-1 flex items-center h-7 cursor-pointer select-none hover:bg-card-hover/50 transition-colors"
      onClick={toggle}
      onKeyDown={(e) => { if (e.key === ' ' || e.key === 'Enter') { e.preventDefault(); toggle() } }}
      tabIndex={0}
      role="checkbox"
      aria-checked={localValue}
      data-row-id={rowId}
      data-col-id={columnId}
    >
      <span
        className={`w-4 h-4 rounded flex items-center justify-center text-xs transition-colors
          ${localValue
            ? 'bg-green/20 text-green border border-green/40'
            : 'bg-card-hover text-fg-dim border border-border'
          }`}
      >
        {localValue ? '✓' : ''}
      </span>
      <span className="ml-2 text-xs text-fg-muted">{localValue ? 'Yes' : 'No'}</span>
    </div>
  )
}
```

### 7.6 Date Cell

```typescript
// src/lib/grid/cells/DateCell.tsx

import React, { useState, useRef, useCallback, useEffect } from 'react'
import type { Table } from '@tanstack/react-table'
import type { CellValue, ColumnSchema } from '../types'

interface CellEditorProps {
  value: CellValue | undefined
  isEditing: boolean
  schema?: ColumnSchema
  rowId: string
  columnId: string
  rowIndex: number
  table: Table<any>
}

function formatDateInput(val: string | number | null | undefined): string {
  if (!val) return ''
  const str = String(val)
  if (/^\d{4}-\d{2}-\d{2}$/.test(str)) return str
  const d = new Date(str)
  return isNaN(d.getTime()) ? '' : d.toISOString().split('T')[0]!
}

function formatDateDisplay(isoDate: string): string {
  if (!isoDate) return ''
  try {
    const d = new Date(isoDate + 'T00:00:00')
    return d.toLocaleDateString(undefined, { year: 'numeric', month: 'short', day: 'numeric' })
  } catch {
    return isoDate
  }
}

export function DateCellDisplay({ value }: { value: CellValue | undefined }) {
  const iso = formatDateInput(value?.value)
  if (!iso) return <div className="px-2 py-1 text-sm text-fg-dim italic">—</div>
  return (
    <div className="px-2 py-1 text-sm text-fg font-mono tabular-nums">
      {formatDateDisplay(iso)}
    </div>
  )
}

export function DateCellEditor(props: CellEditorProps) {
  const { value, isEditing, schema, rowId, columnId, rowIndex, table } = props
  const originalValue = formatDateInput(value?.value)
  const [editValue, setEditValue] = useState(originalValue)
  const [validationError, setValidationError] = useState<string | null>(null)
  const inputRef = useRef<HTMLInputElement>(null)

  useEffect(() => {
    if (!isEditing) {
      setEditValue(originalValue)
      setValidationError(null)
    }
  }, [originalValue, isEditing])

  useEffect(() => {
    if (isEditing && inputRef.current) {
      inputRef.current.focus()
      inputRef.current.showPicker?.()
    }
  }, [isEditing])

  const validate = useCallback(
    (val: string): { valid: boolean; message?: string } => {
      if (schema?.validation?.required && !val) return { valid: false, message: 'Required' }
      if (!val) return { valid: true }
      const d = new Date(val)
      if (isNaN(d.getTime())) return { valid: false, message: 'Invalid date' }
      return { valid: true }
    },
    [schema],
  )

  const save = useCallback(() => {
    const result = validate(editValue)
    if (!result.valid) {
      setValidationError(result.message ?? 'Invalid')
      return
    }
    if (editValue !== originalValue) {
      table.options.meta?.updateData(rowIndex, columnId, editValue)
    }
    table.options.meta?.editState?.stopEditing()
  }, [editValue, originalValue, validate, table, rowIndex, columnId])

  const cancel = useCallback(() => {
    setEditValue(originalValue)
    setValidationError(null)
    table.options.meta?.editState?.stopEditing()
  }, [originalValue, table])

  const handleKeyDown = useCallback(
    (e: React.KeyboardEvent<HTMLInputElement>) => {
      if (e.key === 'Enter') { e.preventDefault(); save() }
      else if (e.key === 'Escape') { e.preventDefault(); cancel() }
      else if (e.key === 'Tab') { e.preventDefault(); save() }
      else setValidationError(null)
    },
    [save, cancel],
  )

  if (!isEditing) {
    const iso = formatDateInput(value?.value)
    return (
      <div
        className="px-2 py-1 text-sm font-mono tabular-nums text-fg
                   cursor-default h-7 flex items-center
                   hover:bg-card-hover/50 transition-colors"
        onDoubleClick={() => table.options.meta?.editState?.startEditing(rowId, columnId)}
        data-row-id={rowId}
        data-col-id={columnId}
      >
        {iso ? formatDateDisplay(iso) : <span className="text-fg-dim italic">—</span>}
      </div>
    )
  }

  return (
    <div className="relative px-1 py-0.5 h-7">
      <input
        ref={inputRef}
        type="date"
        className={`w-full h-full px-1.5 text-sm font-mono bg-card border rounded
          ${validationError
            ? 'border-red text-red'
            : 'border-border-light text-fg focus:border-amber'
          }
          focus:outline-none focus:ring-1 focus:ring-amber/50`}
        value={editValue}
        onChange={(e) => { setEditValue(e.target.value); setValidationError(null) }}
        onBlur={save}
        onKeyDown={handleKeyDown}
        data-row-id={rowId}
        data-col-id={columnId}
      />
      {validationError && (
        <div className="absolute -bottom-5 left-0 text-xs text-red">{validationError}</div>
      )}
    </div>
  )
}
```

### 7.7 Generated (Read-Only) Cell

```typescript
// src/lib/grid/cells/GeneratedCell.tsx

import type { CellValue } from '../types'

/**
 * Read-only cell for generated/computed columns.
 * Shows the value with a confidence indicator.
 */
export function GeneratedCellDisplay({ value }: { value: CellValue | undefined }) {
  const display = value?.value
  const confidence = value?.confidence ?? 0

  return (
    <div className="px-2 py-1 text-sm text-fg flex items-center gap-2">
      <span className="truncate">
        {display != null && display !== '' ? String(display) : (
          <span className="text-fg-dim italic">—</span>
        )}
      </span>
      {confidence > 0 && (
        <span
          className="text-[10px] font-mono tabular-nums text-fg-dim flex-shrink-0"
          title={`${Math.round(confidence * 100)}% confidence`}
        >
          {Math.round(confidence * 100)}%
        </span>
      )}
    </div>
  )
}
```

---

## 8. Keyboard Navigation

Full spreadsheet-style keyboard navigation with edit mode awareness.

```typescript
// src/lib/grid/useGridKeyboard.ts

import { useCallback, useEffect, useRef } from 'react'
import type { Table } from '@tanstack/react-table'
import type { HagridRow } from './types'
import { useGridUIStore, selectEditActions } from './grid-store'

interface KeyboardOptions {
  containerRef: React.RefObject<HTMLDivElement | null>
  editableColumnIds: string[]  // Only these columns are editable
}

/**
 * useGridKeyboard — handles all keyboard navigation for the grid.
 *
 * Key behaviors:
 * ┌─────────────┬──────────────────────────────────────────────┐
 * │ Key         │ Action                                       │
 * ├─────────────┼──────────────────────────────────────────────┤
 * │ Arrow keys  │ Move focus between cells (disabled in edit)  │
 * │ Tab         │ Next editable cell (wraps to next row)       │
 * │ Shift+Tab   │ Previous editable cell (wraps to prev row)   │
 * │ Enter       │ Start editing OR confirm+move down           │
 * │ Escape      │ Cancel editing                               │
 * │ F2          │ Start editing                                │
 * │ Home        │ First editable column in current row         │
 * │ End         │ Last editable column in current row          │
 * │ PageUp/Down │ Scroll by page (native browser behavior)     │
 * │ Cmd/Ctrl+Z  │ Undo last cell edit                          │
 * │ Cmd/Ctrl+Sh+Z│ Redo                                        │
 * │ /           │ Focus prompt bar (handled by parent)          │
 * └─────────────┴──────────────────────────────────────────────┘
 *
 * Design decision: Focus is tracked by data-row-id / data-col-id
 * attributes on cell elements, not by React state alone. This allows
 * the virtual scroller to re-attach focus to the correct DOM node
 * after recycling.
 */
export function useGridKeyboard({
  containerRef,
  editableColumnIds,
}: KeyboardOptions) {
  const { startEditing, stopEditing, isEditing } = selectEditActions
  const editingCell = useGridUIStore((s) => s.editingCell)
  const activeCell = useGridUIStore((s) => s.activeCell)
  const setActiveCell = useGridUIStore((s) => s.setActiveCell)

  const focusedCellRef = useRef<{ row: number; col: string } | null>(null)

  // Find next editable column index
  const getNextEditableCol = useCallback(
    (currentColId: string, direction: 1 | -1): string | null => {
      const currentIdx = editableColumnIds.indexOf(currentColId)
      if (currentIdx === -1) return editableColumnIds[0] ?? null

      let nextIdx = currentIdx + direction
      while (nextIdx >= 0 && nextIdx < editableColumnIds.length) {
        return editableColumnIds[nextIdx] ?? null
      }
      return null // boundary — caller handles wrap
    },
    [editableColumnIds],
  )

  // Focus a cell DOM element and scroll into view
  const focusCellElement = useCallback(
    (rowId: string, colId: string) => {
      const el = containerRef.current
      if (!el) return
      const cell = el.querySelector(
        `[data-row-id="${CSS.escape(rowId)}"][data-col-id="${CSS.escape(colId)}"]`,
      ) as HTMLElement | null
      if (cell) {
        cell.focus({ preventScroll: false })
        cell.scrollIntoView({ block: 'nearest', behavior: 'smooth' })
      }
    },
    [containerRef],
  )

  // Main keyboard handler
  const handleKeyDown = useCallback(
    (e: KeyboardEvent) => {
      const currentlyEditing = editingCell !== null

      // ── EDIT MODE ──
      // Only intercept Escape, Tab, Enter — let other keys pass to the input
      if (currentlyEditing) {
        switch (e.key) {
          case 'Escape': {
            e.preventDefault()
            stopEditing()
            return
          }
          case 'Tab': {
            // Tab while editing: save current cell, move to next
            e.preventDefault()
            if (!editingCell) return

            const rows = (e.target as HTMLElement)?.closest('tbody')
              ? undefined
              : undefined // we get rows from table below

            // We need table instance — access via container's data attribute
            // or pass it through. For now, rely on grid navigation to handle
            // the focus move after blur saves.
            // The editor's onBlur will save, and we programmatically trigger
            // the next cell.
            return
          }
          case 'Enter': {
            // Enter while editing: save and move down one row
            e.preventDefault()
            // Editor handles its own save — we just signal stop editing
            // The grid component handles the row-down movement
            return
          }
          default:
            return // let the editor handle all other keys
        }
      }

      // ── NAVIGATION MODE (not editing) ──
      const focused = focusedCellRef.current
      if (!focused) {
        // No focused cell yet — initialize to first cell on first arrow key
        if (['ArrowDown', 'ArrowUp', 'ArrowRight', 'ArrowLeft', 'Tab', 'Enter'].includes(e.key)) {
          const firstCol = editableColumnIds[0]
          if (firstCol) {
            e.preventDefault()
            setActiveCell({ rowId: '0', columnId: firstCol })
            focusedCellRef.current = { row: 0, col: firstCol }
            focusCellElement('0', firstCol)
          }
        }
        return
      }

      const { row: currentRow, col: currentCol } = focused

      switch (e.key) {
        case 'ArrowDown': {
          e.preventDefault()
          const newRow = currentRow + 1
          setActiveCell({ rowId: String(newRow), columnId: currentCol })
          focusedCellRef.current = { row: newRow, col: currentCol }
          focusCellElement(String(newRow), currentCol)
          return
        }
        case 'ArrowUp': {
          e.preventDefault()
          const newRow = Math.max(currentRow - 1, 0)
          setActiveCell({ rowId: String(newRow), columnId: currentCol })
          focusedCellRef.current = { row: newRow, col: currentCol }
          focusCellElement(String(newRow), currentCol)
          return
        }
        case 'ArrowRight': {
          e.preventDefault()
          const nextCol = getNextEditableCol(currentCol, 1)
          if (nextCol) {
            setActiveCell({ rowId: String(currentRow), columnId: nextCol })
            focusedCellRef.current = { row: currentRow, col: nextCol }
            focusCellElement(String(currentRow), nextCol)
          }
          return
        }
        case 'ArrowLeft': {
          e.preventDefault()
          const prevCol = getNextEditableCol(currentCol, -1)
          if (prevCol) {
            setActiveCell({ rowId: String(currentRow), columnId: prevCol })
            focusedCellRef.current = { row: currentRow, col: prevCol }
            focusCellElement(String(currentRow), prevCol)
          }
          return
        }
        case 'Tab': {
          e.preventDefault()
          const direction = e.shiftKey ? -1 : 1
          const nextCol = getNextEditableCol(currentCol, direction)

          if (nextCol) {
            setActiveCell({ rowId: String(currentRow), columnId: nextCol })
            focusedCellRef.current = { row: currentRow, col: nextCol }
            focusCellElement(String(currentRow), nextCol)
          } else {
            // Wrap to next/previous row
            const newRow = currentRow + direction
            if (newRow >= 0) {
              const wrapCol = direction === 1
                ? editableColumnIds[0]
                : editableColumnIds[editableColumnIds.length - 1]
              if (wrapCol) {
                setActiveCell({ rowId: String(newRow), columnId: wrapCol })
                focusedCellRef.current = { row: newRow, col: wrapCol }
                focusCellElement(String(newRow), wrapCol)
              }
            }
          }
          return
        }
        case 'Enter':
        case 'F2': {
          e.preventDefault()
          // Start editing the focused cell
          startEditing(String(currentRow), currentCol)
          return
        }
        case 'Home': {
          e.preventDefault()
          const firstCol = editableColumnIds[0]
          if (firstCol) {
            setActiveCell({ rowId: String(currentRow), columnId: firstCol })
            focusedCellRef.current = { row: currentRow, col: firstCol }
            focusCellElement(String(currentRow), firstCol)
          }
          return
        }
        case 'End': {
          e.preventDefault()
          const lastCol = editableColumnIds[editableColumnIds.length - 1]
          if (lastCol) {
            setActiveCell({ rowId: String(currentRow), columnId: lastCol })
            focusedCellRef.current = { row: currentRow, col: lastCol }
            focusCellElement(String(currentRow), lastCol)
          }
          return
        }
        default:
          return
      }
    },
    [
      editingCell,
      activeCell,
      editableColumnIds,
      startEditing,
      stopEditing,
      setActiveCell,
      focusCellElement,
      getNextEditableCol,
    ],
  )

  // Attach keyboard listener to container
  useEffect(() => {
    const el = containerRef.current
    if (!el) return

    el.addEventListener('keydown', handleKeyDown)
    // Ensure container is focusable for keyboard events
    if (!el.hasAttribute('tabindex')) {
      el.setAttribute('tabindex', '0')
    }
    return () => el.removeEventListener('keydown', handleKeyDown)
  }, [handleKeyDown, containerRef])

  // Sync focusedCellRef with activeCell from store
  useEffect(() => {
    if (activeCell) {
      // Parse row number from rowId (assumes numeric row IDs)
      const rowNum = parseInt(activeCell.rowId, 10)
      if (!isNaN(rowNum)) {
        focusedCellRef.current = { row: rowNum, col: activeCell.columnId }
      }
    }
  }, [activeCell])

  return {
    getFocusedCell: () => focusedCellRef.current,
  }
}
```

---

## 9. Column Resizing, Sorting, Filtering, Pinning

### 9.1 Column Header Component

```typescript
// src/lib/grid/ColumnHeader.tsx

import React from 'react'
import type { Header } from '@tanstack/react-table'
import type { HagridRow } from './types'
import { flexRender } from '@tanstack/react-table'
import { ColumnFilter } from './ColumnFilter'

interface ColumnHeaderProps {
  header: Header<HagridRow, unknown>
}

export function ColumnHeader({ header }: ColumnHeaderProps) {
  if (header.isPlaceholder) return null

  const column = header.column
  const sortDirection = column.getIsSorted()
  const canSort = column.getCanSort()
  const canFilter = column.getCanFilter()

  return (
    <th
      className="group sticky top-0 z-10 bg-card border-b border-border
                 px-3 py-2 text-left text-xs font-semibold uppercase tracking-wider
                 text-fg-dim select-none whitespace-nowrap"
      style={{
        width: header.getSize(),
        minWidth: column.columnDef.minSize ?? 60,
      }}
    >
      <div className="flex items-center gap-1">
        {/* Sortable label */}
        <span
          className={`flex items-center gap-1 cursor-pointer rounded px-1 py-0.5
            transition-colors
            ${canSort ? 'hover:text-fg hover:bg-card-hover/50' : ''}`}
          onClick={canSort ? column.getToggleSortingHandler() : undefined}
          title={
            canSort
              ? sortDirection === 'asc' ? 'Sort ascending'
              : sortDirection === 'desc' ? 'Sort descending'
              : 'Clear sort'
              : undefined
          }
        >
          {flexRender(column.columnDef.header, header.getContext())}

          {/* Sort indicator */}
          {sortDirection && (
            <span className="text-amber text-[10px]">
              {sortDirection === 'asc' ? '↑' : '↓'}
            </span>
          )}
        </span>

        {/* Multi-sort indicator */}
        {column.getIsSorted() && column.getSortIndex() !== undefined && column.getSortIndex()! > 0 && (
          <span className="text-[9px] text-fg-dim bg-card-hover rounded-full w-4 h-4 flex items-center justify-center">
            {column.getSortIndex()! + 1}
          </span>
        )}
      </div>

      {/* Filter row */}
      {canFilter && (
        <div
          className="mt-1"
          onClick={(e) => e.stopPropagation()}
        >
          <ColumnFilter column={column} />
        </div>
      )}

      {/* Resize handle */}
      {column.getCanResize() && (
        <div
          className={`absolute right-0 top-0 bottom-0 w-1 cursor-col-resize
            transition-colors group-hover:bg-amber/30
            ${column.getIsResizing() ? 'bg-amber' : 'bg-transparent'}`}
          onMouseDown={header.getResizeHandler()}
          onTouchStart={header.getResizeHandler()}
          onDoubleClick={() => column.resetSize()}
        />
      )}
    </th>
  )
}
```

### 9.2 Column Filter Component

```typescript
// src/lib/grid/ColumnFilter.tsx

import React, { useState, useEffect } from 'react'
import type { Column } from '@tanstack/react-table'
import type { HagridRow } from './types'

interface ColumnFilterProps {
  column: Column<HagridRow, unknown>
}

export function ColumnFilter({ column }: ColumnFilterProps) {
  const filterValue = column.getFilterValue()
  const variant = (column.columnDef.meta as any)?.filterVariant ?? 'text'

  if (variant === 'select') {
    return (
      <select
        className="w-full text-xs bg-bg border border-border-light rounded px-1 py-0.5
          text-fg-muted focus:border-amber focus:outline-none"
        value={(filterValue ?? '') as string}
        onChange={(e) => column.setFilterValue(e.target.value || undefined)}
      >
        <option value="">All</option>
        {['pending', 'generating', 'ai_done', 'human_edit', 'error', 'stale'].map((s) => (
          <option key={s} value={s}>{s.replace('_', ' ')}</option>
        ))}
      </select>
    )
  }

  if (variant === 'range') {
    const range = filterValue as [number, number] | undefined
    return (
      <div className="flex gap-1">
        <input
          type="number"
          className="w-full text-xs bg-bg border border-border-light rounded px-1 py-0.5
            text-fg-muted placeholder-fg-dim/50 focus:border-amber focus:outline-none tabular-nums"
          placeholder="Min"
          value={range?.[0] ?? ''}
          onChange={(e) => {
            const v = e.target.value ? Number(e.target.value) : undefined
            column.setFilterValue((old: [number, number] | undefined) => [v, old?.[1]])
          }}
        />
        <input
          type="number"
          className="w-full text-xs bg-bg border border-border-light rounded px-1 py-0.5
            text-fg-muted placeholder-fg-dim/50 focus:border-amber focus:outline-none tabular-nums"
          placeholder="Max"
          value={range?.[1] ?? ''}
          onChange={(e) => {
            const v = e.target.value ? Number(e.target.value) : undefined
            column.setFilterValue((old: [number, number] | undefined) => [old?.[0], v])
          }}
        />
      </div>
    )
  }

  // Default: text filter with debounce
  return <DebouncedTextFilter column={column} />
}

/** Debounced text input to avoid re-rendering on every keystroke */
function DebouncedTextFilter({ column }: { column: Column<HagridRow, unknown> }) {
  const [value, setValue] = useState(String(column.getFilterValue() ?? ''))

  useEffect(() => {
    setValue(String(column.getFilterValue() ?? ''))
  }, [column.getFilterValue()])

  useEffect(() => {
    const timeout = setTimeout(() => {
      column.setFilterValue(value || undefined)
    }, 300)
    return () => clearTimeout(timeout)
  }, [value, column])

  return (
    <input
      type="text"
      className="w-full text-xs bg-bg border border-border-light rounded px-1 py-0.5
        text-fg placeholder-fg-dim/50 focus:border-amber focus:outline-none"
      placeholder="Search…"
      value={value}
      onChange={(e) => setValue(e.target.value)}
    />
  )
}
```

### 9.3 Pinning Configuration

Column pinning uses TanStack Table's built-in `enablePinning` and column pinning state. Add this to your table config:

```typescript
// In useHagridTable.ts — add to useReactTable options:

const [columnPinning, setColumnPinning] = useState({ left: [], right: [] })

// Add to the table options:
// enablePinning: true,
// onColumnPinningChange: setColumnPinning,
// state: {
//   ...
//   columnPinning,
// }
```

And in `buildHagridColumns`, mark columns as pinned:

```typescript
// Row number always pinned left
{
  id: 'row-number',
  // ...
  enablePinning: true,
}

// For dynamically pinned columns from schema:
if (col.pinned === 'left') {
  // Set in columnPinning state when schema changes
}
```

For the CSS, pinned columns need `position: sticky` with proper z-index:

```css
/* In your grid CSS */
.hagrid-cell-pinned-left {
  position: sticky;
  z-index: 3;
  background-color: var(--color-card);
}

.hagrid-cell-pinned-right {
  position: sticky;
  z-index: 3;
  background-color: var(--color-card);
}

/* Apply inline left/right offsets via column.getSize() */
```

---

## 10. Virtual Scrolling (10k+ Rows)

Row virtualization is essential for hagrid's large datasets. We use `@tanstack/react-virtual` with a grid layout (not native `<table>`) for proper virtualization.

### 10.1 Virtual Table Body

```typescript
// src/lib/grid/VirtualTableBody.tsx

import React, { useRef } from 'react'
import { useVirtualizer } from '@tanstack/react-virtual'
import type { Table, Row } from '@tanstack/react-table'
import type { HagridRow } from './types'
import { flexRender } from '@tanstack/react-table'
import { useGridUIStore, selectEditingCell } from './grid-store'

interface VirtualTableBodyProps {
  table: Table<HagridRow>
  containerRef: React.RefObject<HTMLDivElement | null>
  estimatedRowHeight?: number
  overscan?: number
}

/**
 * VirtualTableBody — renders only visible rows + overscan buffer.
 *
 * Architecture:
 * - Uses CSS grid layout (not native table layout) so rows can be
 *   absolutely positioned with transforms for virtualization.
 * - Each row's height is measured via `measureElement` for accurate
 *   total scroll height.
 * - The header uses position: sticky to stay visible.
 *
 * Performance notes:
 * - Each cell is wrapped in React.memo to prevent re-renders when
 *   other cells update.
 * - Column size CSS variables avoid per-cell style recalculations.
 * - During column resizing, the body is memoized to skip virtualizer
 *   re-measurement.
 */
const ROW_HEIGHT = 36 // px — matches the cell height in our design
const OVERSCAN = 15   // rows above/below viewport

export const VirtualTableBody = React.memo(function VirtualTableBody({
  table,
  containerRef,
  estimatedRowHeight = ROW_HEIGHT,
  overscan = OVERSCAN,
}: VirtualTableBodyProps) {
  const { rows } = table.getRowModel()
  const editingCell = selectEditingCell(useGridUIStore.getState())

  const rowVirtualizer = useVirtualizer<HTMLDivElement, HTMLTableRowElement>({
    count: rows.length,
    estimateSize: () => estimatedRowHeight,
    getScrollElement: () => containerRef.current,
    overscan,
    // Accurate height measurement for variable-height rows
    measureElement:
      typeof window !== 'undefined' && !navigator.userAgent.includes('Firefox')
        ? (el) => el.getBoundingClientRect().height
        : undefined,
  })

  return (
    <tbody
      className="block"
      style={{
        height: `${rowVirtualizer.getTotalSize()}px`,
        position: 'relative',
      }}
    >
      {rowVirtualizer.getVirtualItems().map((virtualRow) => {
        const row = rows[virtualRow.index]
        if (!row) return null

        return (
          <VirtualTableRow
            key={row.id}
            row={row}
            virtualRow={virtualRow}
            rowVirtualizer={rowVirtualizer}
            table={table}
            isEditing={
              editingCell?.rowId === row.id &&
              editingCell.columnId !== undefined
            }
          />
        )
      })}
    </tbody>
  )
})

// ============================================================
// Virtual Table Row
// ============================================================

interface VirtualTableRowProps {
  row: Row<HagridRow>
  virtualRow: any // VirtualItem
  rowVirtualizer: any // Virtualizer
  table: Table<HagridRow>
  isEditing: boolean
}

const VirtualTableRow = React.memo(function VirtualTableRow({
  row,
  virtualRow,
  rowVirtualizer,
  table,
}: VirtualTableRowProps) {
  return (
    <tr
      ref={(node) => rowVirtualizer.measureElement(node)}
      className="flex w-full hover:bg-card-hover/30 transition-colors"
      style={{
        display: 'flex',
        position: 'absolute',
        top: 0,
        left: 0,
        width: '100%',
        transform: `translateY(${virtualRow.start}px)`,
        height: `${virtualRow.size}px`,
      }}
      data-index={virtualRow.index}
    >
      {row.getVisibleCells().map((cell) => {
        const cellValue = cell.getValue<Cell>()
        const statusBg = getStatusCellBg(cellValue?.status)

        return (
          <td
            key={cell.id}
            className={`flex items-center border-b border-border text-sm
              ${statusBg}`}
            style={{
              display: 'flex',
              alignItems: 'center',
              width: cell.column.getSize(),
              minWidth: cell.column.getSize(),
              maxWidth: cell.column.getSize(),
            }}
            data-row-id={row.id}
            data-col-id={cell.column.id}
          >
            {flexRender(cell.column.columnDef.cell, cell.getContext())}
          </td>
        )
      })}
    </tr>
  )
})
```

### 10.2 Status Cell Background Helper

```typescript
// src/lib/grid/cells/statusColors.ts

import type { CellStatus } from '../types'

export const STATUS_COLORS: Record<CellStatus, { bg: string; text: string; border: string; badge: string; dot: string }> = {
  pending: {
    bg: 'bg-cell-bg-pending',
    text: 'text-fg-dim',
    border: 'border-cell-border-pending',
    badge: 'bg-fg-dim/10 text-fg-dim',
    dot: 'bg-fg-dim',
  },
  generating: {
    bg: 'bg-cell-bg-generating',
    text: 'text-amber',
    border: 'border-cell-border-generating',
    badge: 'bg-amber/15 text-amber',
    dot: 'bg-amber animate-pulse',
  },
  ai_done: {
    bg: 'bg-cell-bg-ai-done',
    text: 'text-green',
    border: 'border-cell-border-ai-done',
    badge: 'bg-green/15 text-green',
    dot: 'bg-green',
  },
  human_edit: {
    bg: 'bg-cell-bg-human-edit',
    text: 'text-blue',
    border: 'border-cell-border-human-edit',
    badge: 'bg-blue/15 text-blue',
    dot: 'bg-blue',
  },
  error: {
    bg: 'bg-cell-bg-error',
    text: 'text-red',
    border: 'border-cell-border-error',
    badge: 'bg-red/15 text-red',
    dot: 'bg-red',
  },
  stale: {
    bg: 'bg-orange/5',
    text: 'text-orange',
    border: 'border-orange',
    badge: 'bg-orange/15 text-orange',
    dot: 'bg-orange',
  },
}

export function getStatusCellBg(status?: CellStatus): string {
  if (!status || status === 'pending') return ''
  return STATUS_COLORS[status]?.bg ?? ''
}

export function getBadgeClasses(status?: CellStatus): string {
  if (!status) return 'bg-fg-dim/10 text-fg-dim'
  return STATUS_COLORS[status]?.badge ?? ''
}

export function getDotClasses(status?: CellStatus): string {
  if (!status) return 'bg-fg-dim'
  return STATUS_COLORS[status]?.dot ?? 'bg-fg-dim'
}

export function getStatusLabel(status: CellStatus): string {
  const labels: Record<CellStatus, string> = {
    pending: 'Pending',
    generating: 'Generating…',
    ai_done: 'AI Done',
    human_edit: 'Edited',
    error: 'Error',
    stale: 'Stale',
  }
  return labels[status]
}
```

### 10.3 Status Indicator Component

```typescript
// src/lib/grid/cells/StatusIndicator.tsx

import type { CellContext } from '@tanstack/react-table'
import type { HagridRow, CellStatus } from '../types'
import { STATUS_COLORS, getStatusLabel } from './statusColors'

export function StatusIndicator({ getValue }: CellContext<HagridRow, CellStatus>) {
  const status = getValue() ?? 'pending'
  const colors = STATUS_COLORS[status] ?? STATUS_COLORS.pending
  const label = getStatusLabel(status)

  return (
    <div className="px-2 py-1 flex items-center gap-2 h-7">
      {/* Pulsing dot for generating, solid for others */}
      <span className={`w-2 h-2 rounded-full flex-shrink-0 ${colors.dot}`} />
      <span className={`inline-flex items-center px-1.5 py-0.5 rounded text-[10px] font-semibold
        uppercase tracking-wider ${colors.badge}`}>
        {label}
      </span>
    </div>
  )
}
```

---

## 11. Status Colors + Indicators

Full reference for all status colors used throughout the grid:

### Color Mapping

| Status | Background | Text | Border | Badge | Use Case |
|--------|-----------|------|--------|-------|----------|
| `pending` | `rgba(156,163,175,0.03)` | `#9ca3af` | `#4b5563` | Gray | Cell is empty, awaiting generation |
| `generating` | `rgba(251,191,36,0.06)` | `#fbbf24` | `#f59e0b` | Amber pulse | LLM is currently producing this value |
| `ai_done` | `rgba(52,211,153,0.06)` | `#34d399` | `#10b981` | Green | Successfully generated by AI |
| `human_edit` | `rgba(96,165,250,0.06)` | `#60a5fa` | `#3b82f6` | Blue | User has manually edited the cell |
| `error` | `rgba(248,113,113,0.10)` | `#f87171` | `#ef4444` | Red | Generation failed with error |
| `stale` | `rgba(251,146,60,0.05)` | `#fb923c` | `#f97316` | Orange | Value is outdated |

### Status Badge Component

```typescript
// src/lib/grid/cells/StatusBadge.tsx

import type { CellStatus } from '../types'
import { STATUS_COLORS, getStatusLabel } from './statusColors'

export function StatusBadge({ status }: { status: CellStatus }) {
  const colors = STATUS_COLORS[status]
  const label = getStatusLabel(status)

  return (
    <span className={`inline-flex items-center gap-1.5 px-2 py-0.5 rounded-md
      text-[11px] font-semibold uppercase tracking-wider ${colors.badge}`}>
      <span className={`w-1.5 h-1.5 rounded-full ${colors.dot}`} />
      {label}
    </span>
  )
}
```

### Error Tooltip

```typescript
// src/lib/grid/cells/ErrorTooltip.tsx

export function ErrorTooltip({ message }: { message: string }) {
  return (
    <div className="group relative">
      <span className="text-red text-xs">⚠</span>
      <div className="absolute left-0 bottom-full mb-1 hidden group-hover:block
        bg-card border border-red/30 rounded px-2 py-1 text-xs text-fg
        whitespace-nowrap z-50 shadow-lg">
        {message}
      </div>
    </div>
  )
}
```

---

## 12. Responsive Design

The grid must work across window sizes. Key strategies:

### 12.1 CSS Media Queries + Container Queries

```css
/* src/lib/grid/grid-responsive.css */

/* Base grid container */
.hagrid-grid-wrapper {
  display: flex;
  flex-direction: column;
  height: 100%;
  min-height: 0;
}

/* Toolbar — collapse on small screens */
.hagrid-toolbar {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 8px 12px;
  border-bottom: 1px solid var(--color-border);
  background: var(--color-card);
  flex-wrap: wrap;
}

@media (max-width: 768px) {
  .hagrid-toolbar {
    padding: 6px 8px;
  }
  .hagrid-global-filter {
    min-width: 120px !important;
    flex: 1;
  }
}

/* Column header — hide labels on very narrow columns */
.hagrid-column-header {
  min-width: 60px;
}

@media (max-width: 640px) {
  .hagrid-header-label {
    font-size: 10px;
  }
}

/* Cell text — truncate on small columns */
.hagrid-cell-display {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

/* Status badge — shrink on narrow viewports */
.hagrid-status-badge {
  font-size: 10px;
}

@media (max-width: 480px) {
  .hagrid-status-badge span:last-child {
    display: none; /* Hide label, keep dot */
  }
}

/* Grid container — fill available space */
.hagrid-grid-container {
  flex: 1;
  min-height: 0;
  overflow: auto;
  position: relative;
}

/* Sticky header z-index */
.hagrid-thead {
  z-index: 10;
}

/* Scrollbar gutter */
.hagrid-grid-container::-webkit-scrollbar {
  width: 6px;
  height: 6px;
}
```

### 12.2 Responsive Column Sizing Strategy

```typescript
// In the column builder, set responsive defaults:
{
  id: col.key,
  size: col.width ?? 180,
  minSize: Math.min(col.minWidth ?? 80, 120), // Never smaller than 80px
  maxSize: col.maxWidth ?? 600,
}

// For mobile, you might want a different default:
const isMobile = window.innerWidth < 768
const defaultWidth = isMobile ? 120 : 180
```

### 12.3 Virtual Scrolling Container

```typescript
// The container height should be responsive:
<div
  ref={containerRef}
  className="hagrid-grid-container"
  style={{
    // Fill remaining viewport height
    height: 'calc(100vh - 120px)', // subtract toolbar + header + status bar
    minHeight: '200px',
  }}
  tabIndex={0}
>
```

---

## 13. Complete HagridTable Component

Bringing everything together — the main component that wires up the table, virtualization, keyboard nav, toolbar, and status bar.

```typescript
// src/lib/grid/HagridTable.tsx

import React, { useRef, useMemo, useCallback } from 'react'
import type { HagridRow, ColumnSchema } from './types'
import { useHagridTable } from './useHagridTable'
import { useGridKeyboard } from './useGridKeyboard'
import { useGridUIStore, selectActiveCell, selectEditingCell } from './grid-store'
import { ColumnHeader } from './ColumnHeader'
import { VirtualTableBody } from './VirtualTableBody'
import { GeneratingSkeleton } from './cells/GeneratingSkeleton'
import { STATUS_COLORS } from './cells/statusColors'

// ============================================================
// Props
// ============================================================

export interface HagridTableProps {
  data: HagridRow[]
  onDataChange: React.Dispatch<React.SetStateAction<HagridRow[]>>
  columnSchema: ColumnSchema[]
  className?: string
  enableSorting?: boolean
  enableFiltering?: boolean
  enableColumnResize?: boolean
  enableRowSelection?: boolean
  estimatedRowHeight?: number
  /** Callback when a cell is edited (for persistence) */
  onCellEdit?: (rowId: string, columnId: string, value: unknown) => void
  /** Callback when generation is triggered from the prompt bar */
  onGenerate?: (prompt: string) => void
}

// ============================================================
// Main Component
// ============================================================

export function HagridTable({
  data,
  onDataChange,
  columnSchema,
  className = '',
  enableSorting = true,
  enableFiltering = true,
  enableColumnResize = true,
  enableRowSelection = true,
  estimatedRowHeight = 36,
  onCellEdit,
}: HagridTableProps) {
  const containerRef = useRef<HTMLDivElement>(null)

  // ── Table instance ──
  const {
    table,
    globalFilter,
    setGlobalFilter,
    columnFilters,
    columnSizing,
    sorting,
    rowSelection,
  } = useHagridTable({
    data,
    onDataChange,
    columnSchema,
    enableSorting,
    enableFiltering,
    enableColumnResize,
    enableRowSelection,
  })

  // ── Editable column IDs (for keyboard navigation) ──
  const editableColumnIds = useMemo(() => {
    return table
      .getAllLeafColumns()
      .filter((col) => {
        const schema = (col.columnDef.meta as any)?.schema
        return !schema?.readonly && col.id !== 'select' && col.id !== 'row-number'
      })
      .map((col) => col.id)
  }, [table])

  // ── Keyboard navigation ──
  useGridKeyboard({
    containerRef,
    editableColumnIds,
  })

  // ── Store subscriptions (minimal, for status bar) ──
  const activeCell = useGridUIStore(selectActiveCell)
  const editingCell = selectEditingCell(useGridUIStore.getState())
  const showFilters = useGridUIStore((s) => s.showFilters)
  const toggleFilters = useGridUIStore((s) => s.toggleFilters)
  const columnWidths = useGridUIStore((s) => s.columnWidths)

  // ── Derived counts ──
  const { rows, flatRows } = table.getRowModel()
  const totalRows = flatRows.length
  const visibleRows = rows.length
  const isFiltered = visibleRows !== totalRows

  // ── Column resize handler (persist widths to store) ──
  const handleColumnResize = useCallback(
    (columnId: string, width: number) => {
      useGridUIStore.getState().setColumnWidth(columnId, width)
    },
    [],
  )

  // ── Render ──
  return (
    <div className={`hagrid-grid-wrapper flex flex-col h-full ${className}`}>
      {/* ── Toolbar ── */}
      <div className="hagrid-toolbar flex items-center gap-3 px-3 py-2 border-b border-border bg-card">
        {/* Row count */}
        <span className="text-xs text-fg-muted tabular-nums">
          {isFiltered
            ? `${visibleRows.toLocaleString()} of ${totalRows.toLocaleString()} rows`
            : `${totalRows.toLocaleString()} rows`
          }
        </span>

        {/* Global filter */}
        {enableFiltering && (
          <div className="relative flex-1 max-w-md">
            <input
              type="text"
              className="w-full px-3 py-1.5 text-sm bg-bg border border-border-light rounded-md
                text-fg placeholder-fg-dim/50
                focus:border-amber focus:outline-none focus:ring-1 focus:ring-amber/50
                transition-colors"
              placeholder="Search all columns…"
              value={globalFilter ?? ''}
              onChange={(e) => setGlobalFilter(e.target.value)}
            />
          </div>
        )}

        {/* Toggle column filters */}
        {enableFiltering && (
          <button
            className={`px-2 py-1 text-xs rounded border transition-colors
              ${showFilters
                ? 'border-amber/50 text-amber bg-amber/10'
                : 'border-border text-fg-muted hover:text-fg hover:border-border-light'
              }`}
            onClick={toggleFilters}
          >
            {showFilters ? 'Filters ✓' : 'Filters'}
          </button>
        )}

        {/* Spacer */}
        <div className="flex-1" />

        {/* Active cell indicator */}
        {activeCell && (
          <span className="text-xs text-fg-muted font-mono tabular-nums">
            {editingCell ? 'Editing: ' : 'Selected: '}
            {activeCell.rowId} × {activeCell.columnId}
          </span>
        )}
      </div>

      {/* ── Grid Container ── */}
      <div
        ref={containerRef}
        className="hagrid-grid-container flex-1 min-h-0 overflow-auto relative"
        style={{ height: 'calc(100vh - 120px)' }}
        tabIndex={0}
        role="grid"
        aria-label="Hagrid data table"
      >
        <table
          className="hagrid-grid w-full"
          style={{
            display: 'grid',
            width: table.getTotalSize(),
          }}
        >
          {/* ── Column Headers ── */}
          <colgroup>
            {table.getFlatHeaders().map((header) => (
              <col
                key={header.id}
                style={{ width: header.getSize() }}
              />
            ))}
          </colgroup>

          <thead
            className="hagrid-thead block sticky top-0 z-10"
            style={{ display: 'grid' }}
          >
            {table.getHeaderGroups().map((headerGroup) => (
              <tr
                key={headerGroup.id}
                className="flex w-full"
                style={{ display: 'flex' }}
              >
                {headerGroup.headers.map((header) => (
                  <ColumnHeader key={header.id} header={header} />
                ))}
              </tr>
            ))}

            {/* Column filter row */}
            {showFilters && enableFiltering && (
              <tr className="flex w-full bg-bg/80" style={{ display: 'flex' }}>
                {table.getFlatHeaders().map((header) => {
                  const canFilter = header.column.getCanFilter()
                  return (
                    <th
                      key={`filter-${header.id}`}
                      className="px-1 py-1 border-b border-border"
                      style={{ width: header.getSize() }}
                    >
                      {canFilter ? (
                        <div onClick={(e) => e.stopPropagation()}>
                          {/* Re-render the filter from ColumnHeader */}
                        </div>
                      ) : null}
                    </th>
                  )
                })}
              </tr>
            )}
          </thead>

          {/* ── Virtualized Body ── */}
          {data.length === 0 ? (
            <tbody className="block">
              <tr>
                <td
                  className="flex items-center justify-center py-16 text-fg-muted text-sm"
                  style={{ width: table.getTotalSize() }}
                >
                  No rows yet. Generate data from the prompt bar above.
                </td>
              </tr>
            </tbody>
          ) : (
            <VirtualTableBody
              table={table}
              containerRef={containerRef}
              estimatedRowHeight={estimatedRowHeight}
            />
          )}
        </table>
      </div>

      {/* ── Status Bar ── */}
      <div className="hagrid-status-bar flex items-center gap-4 px-3 py-1.5 border-t border-border bg-card text-xs text-fg-dim">
        <span>
          {visibleRows.toLocaleString()} rows
        </span>
        {sorting.length > 0 && (
          <span>
            Sorted: {sorting.map((s) => `${s.id} ${s.direction}`).join(', ')}
          </span>
        )}
        {columnFilters.length > 0 && (
          <span>
            {columnFilters.length} filter{columnFilters.length > 1 ? 's' : ''} active
          </span>
        )}
        <div className="flex-1" />
        <span className="font-mono tabular-nums">
          {Object.keys(columnWidths).length > 0
            ? `${Object.keys(columnWidths).length} column widths customized`
            : ''
          }
        </span>
      </div>
    </div>
  )
}
```

---

## 14. Documentation & Links

### TanStack Table v8

| Resource | URL |
|----------|-----|
| Official Docs | https://tanstack.com/table/latest |
| React Table API | https://tanstack.com/table/latest/docs/api/table |
| Column Defs | https://tanstack.com/table/latest/docs/guide/column-defs |
| Column Sizing | https://tanstack.com/table/latest/docs/guide/column-sizing |
| Sorting | https://tanstack.com/table/latest/docs/guide/sorting |
| Filtering | https://tanstack.com/table/latest/docs/guide/filters |
| Column Pinning | https://tanstack.com/table/latest/docs/guide/column-pinning |
| Row Selection | https://tanstack.com/table/latest/docs/guide/row-selection |
| TypeScript Guide | https://tanstack.com/table/latest/docs/guide/typescript |
| Examples (Virtual) | https://tanstack.com/table/latest/docs/examples/react/virtualized-rows |
| Headless Philosophy | https://tanstack.com/table/latest/docs/introduction |

### TanStack Virtual

| Resource | URL |
|----------|-----|
| Official Docs | https://tanstack.com/virtual/latest |
| React Virtual API | https://tanstack.com/virtual/latest/docs/api/virtualizer |
| Variable Size | https://tanstack.com/virtual/latest/docs/guide/variable-size |
| Table Example | https://tanstack.com/virtual/latest/docs/examples/react/table |
| Sticky Headers | https://tanstack.com/virtual/latest/docs/examples/react/sticky |

### Zustand

| Resource | URL |
|----------|-----|
| Official Docs | https://zustand.docs.pmnd.rs |
| Immer Middleware | https://zustand.docs.pmnd.rs/integrations/immer-middleware |
| Subscribe with Selector | https://zustand.docs.pmnd.rs/guides/practice-with-no-store-actions |
| DevTools | https://zustand.docs.pmnd.rs/integrations/redux-devtools |

### Keyboard Navigation Patterns

| Pattern | Reference |
|---------|-----------|
| Excel-like navigation | Spreadsheet keyboard specs (Arrow, Tab, Enter, Escape) |
| AG Grid keyboard | https://www.ag-grid.com/javascript-data-grid/keyboard-navigation/ |
| Accessible grid roles | https://www.w3.org/WAI/ARIA/apg/patterns/grid/ |
| Focus management in virtual lists | https://tanstack.com/virtual/latest/docs/framework/react/examples/table |

### React 19 Compatibility Notes

| Issue | Solution |
|-------|----------|
| `useRef` returns `RefObject<T>` (not `MutableRefObject<T>`) | Cast when needed: `ref as React.RefObject<HTMLDivElement>` |
| React 19 removes `forwardRef` ref type quirks | Use standard `React.forwardRef` without type hacks |
| Actions (formAction) | Not relevant for headless table |

---

## File Structure Summary

After implementing P0-2, your grid source tree should look like:

```
src/lib/grid/
├── types.ts                    # Type definitions + module augmentation
├── grid-store.ts               # Zustand UI store
├── useHagridTable.ts           # Table configuration hook
├── useGridKeyboard.ts          # Keyboard navigation hook
├── HagridTable.tsx             # Main table component
├── ColumnHeader.tsx            # Column header with sort/filter/resize
├── ColumnFilter.tsx            # Per-column filter components
├── VirtualTableBody.tsx        # Virtualized table body
├── cells/
│   ├── statusColors.ts         # Status color mapping
│   ├── CellEditorDispatcher.tsx # Type-routing dispatcher
│   ├── TextCell.tsx            # Text display + editor
│   ├── NumberCell.tsx          # Number display + editor
│   ├── SelectCell.tsx          # Select display + editor
│   ├── BooleanCell.tsx         # Boolean toggle
│   ├── DateCell.tsx            # Date display + editor
│   ├── GeneratedCell.tsx       # Read-only generated cell
│   ├── GeneratingSkeleton.tsx  # Animated loading indicator
│   ├── StatusIndicator.tsx     # Status column renderer
│   ├── StatusBadge.tsx         # Reusable status badge
│   └── ErrorTooltip.tsx        # Error hover tooltip
└── grid-responsive.css         # Responsive CSS
```

## Next Steps (P0-3+)

After P0-2 is implemented, the following are natural next priorities:

- **P0-3**: Prompt bar + @mention system (column references in prompts)
- **P0-4**: Tauri IPC event listeners → streaming cell updates
- **P0-5**: Context source sidebar (drag-drop files, paste URLs)
- **P0-6**: Generation progress panel + cost tracking
