# Cell Editor Components & Keyboard Navigation for Hagrid Grid

## Overview

This document details the architecture for cell editor components and keyboard navigation in the Hagrid grid — a desktop app for LLM-powered structured data enrichment built with Tauri 2.0 + React 19 + TanStack Table v8 + TanStack Virtual.

The system extends the existing `InlineEditableCell` pattern (double-click to edit, blur to save) into a family of type-specific cell editors with full keyboard navigation support.

---

## 1. Architecture Overview

### 1.1 Component Hierarchy

```
HagridTable
└── TableBody
    └── TableBodyRow (virtualized)
        └── CellEditor (dispatcher) ← NEW
            ├── TextCellEditor        (string columns)
            ├── NumberCellEditor      (number columns)
            ├── SelectCellEditor      (enum/select columns)
            ├── BooleanCellEditor     (boolean/toggle columns)
            ├── DateCellEditor        (date columns)
            └── ReadOnlyCellRenderer  (ai_generated without edit permission)
```

### 1.2 State Ownership

| State | Owner | Notes |
|-------|-------|-------|
| `isEditing` (which cell) | `useCellEditState` hook (per-table) | Tracks `{ rowId, columnId } \| null` |
| Current edit value | Each `*CellEditor` component | Local React state, synced on mount |
| Dirty flag | Each `*CellEditor` component | `true` when value differs from original |
| Focused cell | `useGridKeyboardNavigation` hook | Tracks `{ row, col }` for arrow nav |
| Row data | Zustand `useGridStore` / React Query | Persisted via `table.options.meta.updateData` |

### 1.3 Event Flow

```
User double-clicks cell
  → CellEditor sets isEditing = true
  → Editor component mounts with autoFocus
  → User types / changes value
  → User blurs or presses Enter
    → CellEditor calls save()
    → table.options.meta.updateData(rowIndex, columnId, value)
    → Zustand store updates → React re-render
  → User presses Escape
    → CellEditor reverts to original value, exits edit mode

User presses Tab while editing
  → CellEditor saves current cell
  → useGridKeyboardNavigation moves focus to next editable cell
  → New cell enters edit mode automatically

User presses Arrow keys (not editing)
  → useGridKeyboardNavigation moves focus
User presses Enter on focused cell (not editing)
  → Cell enters edit mode
```

---

## 2. Cell Editor Component Architecture

### 2.1 CellEditor Dispatcher

The dispatcher component receives the cell context and column schema type, then routes to the appropriate editor component.

**Pattern:**

```typescript
function CellEditor(props: CellContext<HagridRow, CellValue>) {
  const { getValue, column, row, table } = props
  const cellValue = getValue()
  const columnSchema = column.columnDef.meta?.schema as ColumnSchema | undefined
  const columnType = columnSchema?.type ?? 'text'
  const isReadOnly = columnSchema?.readonly ?? false

  // Show generating skeleton
  if (cellValue?.status === 'generating') {
    return <GenerationProgressBar getValue={() => cellValue} />
  }

  // Read-only display
  if (isReadOnly) {
    return <ReadOnlyCellRenderer value={cellValue} />
  }

  // Route to type-specific editor
  switch (columnType) {
    case 'number':
      return <NumberCellEditor {...props} />
    case 'select':
      return <SelectCellEditor {...props} options={columnSchema?.options ?? []} />
    case 'boolean':
      return <BooleanCellEditor {...props} />
    case 'date':
      return <DateCellEditor {...props} />
    case 'text':
    default:
      return <TextCellEditor {...props} maxLength={columnSchema?.maxLength} />
  }
}
```

### 2.2 Editor Commonalities

All cell editors share these behaviors:

1. **Local value state** — `React.useState(initialValue)` on mount
2. **Sync with external changes** — `useEffect` updates local value when `getValue()` changes (but only if not currently editing — prevents cursor jump during streaming)
3. **Double-click to edit** — display div has `onDoubleClick` handler
4. **Blur to save** — onBlur commits via `table.options.meta.updateData`
5. **Enter to confirm** — save and exit edit mode
6. **Escape to cancel** — revert to original value, exit edit mode
7. **Tab to next** — save and move focus to next editable cell
8. **Auto-focus** — `autoFocus` or `useEffect` ref focus on mount
9. **Character/validation feedback** — inline validation messages below input
10. **Dirty state indicator** — visual cue (asterisk or color) when value differs from original

### 2.3 TextCellEditor

```
┌──────────────────────────────┐
│  Double-click → edit mode:   │
│  ┌────────────────────────┐  │
│  │ World's best coffee ☕  │  │  ← autoFocus
│  └────────────────────────┘  │
│  │ 21/100 chars             │  ← character count
│  └──────────────────────────┘│
│  (no display mode shown)     │
└──────────────────────────────┘
```

- **Input type:** `<input type="text">`
- **Validation:** Character count with configurable `maxLength`
- **Character count:** Shows `{len}/{maxLength}` below input, turns red when over limit
- **Enter behavior:** Saves and exits edit mode
- **Special keys:** ArrowLeft/Right within input (normal cursor movement), Tab saves and moves

### 2.4 NumberCellEditor

```
┌──────────────────────────────┐
│  ┌────────────────────────┐  │
│  │ 42                     │  │  ← type="number", step, min, max
│  └────────────────────────┘  │
│  ⚠ Must be between 0-100    │  ← validation error
└──────────────────────────────┘
```

- **Input type:** `<input type="number" step={step} min={min} max={max}>`
- **Validation:**
  - Range check: `min` and `max` from column schema
  - Required check: empty value when `required: true`
  - NaN prevention: invalid input reverts to last valid value on blur
- **Enter behavior:** Validates, then saves (or shows error and stays in edit)
- **Formatting:** Optional decimal places, locale-aware display on blur

### 2.5 SelectCellEditor

```
┌──────────────────────────────┐
│  ┌────────────────────────┐  │
│  │ Open...      ▼         │  │
│  │ ┌──────────────────────┐│  │
│  │ │ Open                 ││  │
│  │ │ Closed               ││  │  ← dropdown options
│  │ │ Pending              ││  │
│  │ │ Cancelled            ││  │
│  │ └──────────────────────┘│  │
│  └────────────────────────┘  │
└──────────────────────────────┘
```

- **Control:** Native `<select>` or custom dropdown with search
- **Options:** From `ColumnSchema.options[]`
- **Display mode:** Shows current value as text
- **Edit mode:** Shows dropdown, auto-opens
- **Enter/Space:** Selects highlighted option
- **Escape:** Closes dropdown, reverts
- **Tab:** Selects current option and moves to next cell
- **Keyboard navigation within dropdown:** Arrow up/down, type-ahead

### 2.6 BooleanCellEditor

```
┌──────────────────────────────┐
│  Click to toggle:            │
│  ┌────┐                      │
│  │ ON │  ← styled toggle     │
│  └────┘                      │
│  (or checkbox style)         │
└──────────────────────────────┘
```

- **Control:** Checkbox or toggle switch
- **Display mode:** Shows "Yes"/"No" or checkmark/X icon
- **Edit mode:** Clicking the toggle immediately saves (no "confirm" step)
- **Keyboard:** Space toggles when focused

### 2.7 DateCellEditor

```
┌──────────────────────────────┐
│  ┌────────────────────────┐  │
│  │ 2026-05-14    📅       │  │  ← type="date"
│  └────────────────────────┘  │
└──────────────────────────────┘
```

- **Input type:** `<input type="date">`
- **Format:** ISO 8601 (YYYY-MM-DD) internally, locale-formatted on display
- **Validation:** Valid date check, future/past range constraints
- **Enter:** Saves and exits
- **Escape:** Reverts to original

### 2.8 ReadOnlyCellRenderer

```
┌──────────────────────────────┐
│  [AI] World's best coffee   │  ← status-colored, no edit interaction
│       └─ confidence badge   │
└──────────────────────────────┘
```

- **Display only:** No edit mode, no double-click handler
- **Status coloring:** Background color from `STATUS_CONFIG`
- **Confidence badge:** Small percentage indicator for AI-generated values
- **Read-only reason tooltip:** "AI generated — edit permission required"

---

## 3. Editor State Management

### 3.1 `useCellEditState` Hook

Centralized hook that tracks which cell is currently being edited across the grid. Lives at the `HagridTable` level and is passed down via context or props.

```typescript
interface EditState {
  /** Currently editing cell position, or null */
  activeEdit: { rowId: string; columnId: string } | null
  /** Enter edit mode for a specific cell */
  startEditing: (rowId: string, columnId: string) => void
  /** Exit edit mode */
  stopEditing: () => void
  /** Is a specific cell currently being edited? */
  isEditing: (rowId: string, columnId: string) => boolean
}
```

**Behavior:**
- Only one cell can be edited at a time
- Starting edit on cell B while cell A is editing → saves cell A first (auto-save)
- `stopEditing` does NOT trigger save (caller handles save/commit)
- Exposed via `React.createContext` or passed as `table.options.meta.editingState`

**Integration with TanStack Table meta:**

```typescript
// Extend TableMeta
interface TableMeta<TData> {
  updateData: (rowIndex: number, columnId: string, value: unknown) => void
  editState: EditState
  columnSchemas: Record<string, ColumnSchema>
}
```

### 3.2 Per-Editor State Shape

```typescript
interface EditorState<T> {
  /** Current value in the editor */
  value: T
  /** Original value when editing started */
  originalValue: T
  /** Has the value changed from original? */
  isDirty: boolean
  /** Validation error message, or null */
  validationError: string | null
  /** Is the editor currently visible? */
  isEditing: boolean
}
```

### 3.3 Undo Support

For `Cmd/Ctrl+Z`:
- Each edit committed via `updateData` writes to an undo stack (store in Zustand)
- Stack depth: 50 operations
- Undo restores previous `CellValue` (value + status reverts to prior state)
- Redo optionally supported (stack of undone operations)

---

## 4. Keyboard Navigation Hook Design

### 4.1 `useGridKeyboardNavigation` Hook

Central keyboard handler at the table container level. Manages focus movement between cells and delegates to cell editors when appropriate.

```typescript
function useGridKeyboardNavigation(
  table: Table<HagridRow>,
  containerRef: React.RefObject<HTMLDivElement | null>,
  editState: EditState,       // from useCellEditState
  editableColumnIds: string[], // which columns are editable
) {
  // Returns navigation controls
}
```

### 4.2 Key Binding Table

| Key | When Not Editing | When Editing (in cell editor) |
|-----|-----------------|-------------------------------|
| **ArrowUp** | Move focus up 1 row | Cursor to start of input (or no-op for select) |
| **ArrowDown** | Move focus down 1 row | Cursor to end of input (or open dropdown for select) |
| **ArrowLeft** | Move focus left 1 column | Move cursor left in input |
| **ArrowRight** | Move focus right 1 column | Move cursor right in input |
| **Tab** | Move focus to next editable cell (→) | Save + move to next editable cell |
| **Shift+Tab** | Move focus to previous editable cell (←) | Save + move to previous editable cell |
| **Enter** | Start editing on focused cell | Save + exit edit mode, move down 1 row |
| **Escape** | (no-op) | Cancel edit + exit edit mode |
| **F2** | Start editing on focused cell | (no-op, already editing) |
| **Home** | Move to first column | Move to start of input |
| **End** | Move to last column | Move to end of input |
| **PageUp** | Scroll up one page | (no-op) |
| **PageDown** | Scroll down one page | (no-op) |
| **Cmd/Ctrl+Z** | Undo last edit | Undo within editor (if supported) |
| **Delete** | Clear cell value (if editable) | Delete next character |
| **Backspace** | (no-op) | Delete previous character |
| **Any printable** | Start editing with that character entered | Type character |

### 4.3 Navigation Logic

**Cell-to-cell movement algorithm:**

```
function moveToNextEditableCell(direction: 'forward' | 'backward' | 'up' | 'down'):
  currentRow = focusedCell.row
  currentCol = focusedCell.col (column id)
  
  if direction == 'forward':
    // Tab → right, wrapping to next row at end of row
    nextCol = nextEditableColumn(currentCol, +1)
    if no nextCol on current row:
      nextRow = currentRow + 1
      nextCol = first editable column on nextRow
    else:
      nextRow = currentRow
  
  if direction == 'backward':
    // Shift+Tab → left, wrapping to previous row at start of row
    nextCol = nextEditableColumn(currentCol, -1)
    if no nextCol on current row:
      nextRow = currentRow - 1
      nextCol = last editable column on previousRow
  
  if direction == 'down':
    nextRow = currentRow + 1
    nextCol = currentCol (stay in same column)
  
  if direction == 'up':
    nextRow = currentRow - 1
    nextCol = currentCol (stay in same column)
  
  skip non-editable cells (readonly, generating)
  skip hidden columns
  scroll into view if needed
  set focusedCell = { row: nextRow, col: nextCol }
  focusCellElement(nextRow, nextCol)
```

### 4.4 Focus Management

- **data attributes** on `<td>` elements: `data-row-id` and `data-col-id`
- **tabIndex={0}** on the container for focus capture
- **tabIndex={-1}** on individual cells for programmatic focus
- **`element.focus()`** via `querySelector` for moving focus
- **ScrollIntoView** with `{ block: 'nearest', behavior: 'smooth' }` during navigation

---

## 5. Cell Type → Editor Component Mapping

### 5.1 Column Schema Extension

```typescript
// Current ColumnSchema needs extension
export type ColumnSchema = {
  key: string
  label: string
  type: 'text' | 'number' | 'select' | 'boolean' | 'date' | 'generated'
  width?: number
  options?: string[]            // for select type
  readonly?: boolean            // for generated/readonly columns
  validation?: {
    required?: boolean
    min?: number                // for number type
    max?: number                // for number type
    minLength?: number          // for text type
    maxLength?: number          // for text type
    pattern?: string            // regex validation for text type
    options?: string[]          // allowed values for select type
  }
  editorProps?: Record<string, unknown>  // extra props for the editor
}
```

### 5.2 Mapping Table

| Column `type` | Editor Component | Filter Variant | Sort Behavior |
|---------------|-----------------|----------------|---------------|
| `text` | `TextCellEditor` | `text` | Lexicographic |
| `number` | `NumberCellEditor` | `range` | Numeric |
| `select` | `SelectCellEditor` | `select` | Custom order |
| `boolean` | `BooleanCellEditor` | `select` (true/false/all) | Boolean |
| `date` | `DateCellEditor` | `range` (date min/max) | Chronological |
| `generated` | `ReadOnlyCellRenderer` | `text` (if editable) | Lexicographic |

---

## 6. Validation Patterns

### 6.1 Per-Column Validation

| Column Type | Validation Rules | Error Display |
|-------------|-----------------|---------------|
| text | `required`, `minLength`, `maxLength`, `pattern` | Inline below input, red text |
| number | `required`, `min`, `max`, step precision | Inline below input, boundary indicator |
| select | `required` (cannot clear selection) | Subtle border highlight |
| boolean | No validation needed | — |
| date | `required`, `min` (earliest), `max` (latest) | Inline below input |

### 6.2 Validation Timing

- **On keystroke:** Character count updates, `maxLength` enforcement (truncate input)
- **On blur:** Full validation runs; if invalid, prevent save and show error
- **On Enter:** Same as blur — validate, save only if valid
- **On Tab:** Same as Enter — validated save, then move

### 6.3 Error States

```typescript
type ValidationResult =
  | { valid: true }
  | { valid: false; message: string }
```

Error messages are stored per-editor in local state. The editor displays them inline and does NOT commit to `updateData` until valid.

---

## 7. Performance Considerations

### 7.1 Memoization Strategy

| Component | Memoization | Comparison |
|-----------|-------------|------------|
| `CellEditor` dispatcher | `React.memo` | Shallow props compare |
| `TextCellEditor` | `React.memo` | Value + isEditing |
| `NumberCellEditor` | `React.memo` | Value + isEditing |
| `SelectCellEditor` | `React.memo` | Value + isEditing |
| `BooleanCellEditor` | `React.memo` | Value + isEditing |
| `ReadOnlyCellRenderer` | `React.memo` | Value only (no interaction) |

### 7.2 Virtualization Impact

- Only visible rows (overscan + viewport) have mounted cell editor components
- When a cell is scrolled out of view while being edited, it unmounts → edit is LOST
- **Mitigation:** Commit edit on scroll (listen to virtualizer's `onScroll` or save on unmount via cleanup in `useEffect`)
- Better approach: commit edit whenever the editor unmounts:
  ```typescript
  React.useEffect(() => {
    return () => {
      // Auto-save on unmount (scroll away)
      if (value !== originalValue) {
        save()
      }
    }
  }, [])
  ```

### 7.3 Render Optimization

- **Editor components should not re-render the entire table** — use `React.memo` with custom comparator
- **Column schema** stored in `column.columnDef.meta.schema` — not in cell renderer closure
- **Character count** should use `useDeferredValue` for high-frequency updates
- **Max text length validation** should truncate on paste (use `onPaste` handler)

### 7.4 Batch Editing Performance

When processing large batch edits (e.g., "apply to all selected cells"):
- Use `React.startTransition` for bulk updates
- Batch multiple `updateData` calls into a single state update
- Show progress indicator for bulk operations

---

## 8. Integration with Existing Code

### 8.1 Changes to `buildHagridColumns`

```typescript
export function buildHagridColumns(schema: ColumnSchema[]): ColumnDef<HagridRow>[] {
  // ... existing select + status columns ...

  for (const colSchema of schema) {
    columns.push({
      accessorFn: (row) => row.columns[colSchema.key] ?? { value: null, status: 'pending', confidence: 0 },
      id: colSchema.key,
      header: colSchema.label,
      size: colSchema.width ?? 180,
      cell: CellEditor as any,         // ← CHANGE from InlineEditableCell
      enableColumnFilter: true,
      meta: {
        filterVariant: getFilterVariant(colSchema.type),
        schema: colSchema,              // ← NEW: pass schema in meta
      } as any,
    })
  }
  return columns
}

function getFilterVariant(type: ColumnSchema['type']): 'text' | 'range' | 'select' {
  switch (type) {
    case 'number': return 'range'
    case 'date': return 'range'
    case 'select': return 'select'
    case 'boolean': return 'select'
    default: return 'text'
  }
}
```

### 8.2 Integration with `useGridStore`

The `useGridStore` already has:
- `activeCell: CellPosition | null` — matches our focused cell concept
- `selectedCells: CellPosition[]` — for multi-cell selection

The `useCellEditState` hook should use `useGridStore`'s `activeCell` as the single source of truth:

```typescript
function useCellEditState() {
  const activeCell = useGridStore((s) => s.activeCell)
  const setActiveCell = useGridStore((s) => s.setActiveCell)

  const startEditing = useCallback((rowId: string, columnId: string) => {
    setActiveCell({ rowId, columnId })
  }, [setActiveCell])

  const stopEditing = useCallback(() => {
    setActiveCell(null)
  }, [setActiveCell])

  const isEditing = useCallback((rowId: string, columnId: string) => {
    return activeCell?.rowId === rowId && activeCell?.columnId === columnId
  }, [activeCell])

  return { activeEdit: activeCell, startEditing, stopEditing, isEditing }
}
```

### 8.3 Enhanced `useGridKeyboardNavigation`

The existing hook needs enhancement to:
1. Track both focused cell AND editing state
2. Skip non-editable columns during Tab navigation
3. Handle Enter to enter edit mode
4. Disable arrow key navigation when editing (so cursor moves within input)
5. Handle Tab from within an editor (save + move + optionally start editing)

---

## 9. Accessibility Considerations

- **ARIA roles:** `grid` role on table, `gridcell` on cells
- **aria-readonly:** Set on read-only cells
- **aria-label:** Column name + row index for screen readers
- **Focus indicator:** Visible outline on focused cell
- **Edit mode announcement:** live region announces "Editing [column] for row [n]"
- **Keyboard shortcuts:** Provide discoverability via tooltip ("F2 to edit, Escape to cancel")

---

## 10. Future Considerations

1. **Rich text editor** for markdown/HTML cells (future)
2. **Multi-cell paste** from clipboard
3. **Auto-complete** for select fields from existing values
4. **Formula cells** (computed values like spreadsheet)
5. **Cell comments/annotations**
6. **Drag-to-fill** (like spreadsheet fill handle)
7. **Conditional editors** (different editor based on value)

---

## References

- TanStack Table v8 Editable Data Example: https://tanstack.com/table/v8/docs/framework/react/examples/editable-data
- TanStack Table Custom Features Guide: https://tanstack.com/table/v8/docs/guide/custom-features
- AG Grid Keyboard Navigation: https://www.ag-grid.com/react-data-grid/keyboard-navigation/
- AG Grid Cell Editing: https://www.ag-grid.com/react-data-grid/cell-editing-start-stop/
- DevExtreme Grid Keyboard Nav: https://devexpress.github.io/devextreme-reactive/react/grid/docs/guides/keyboard-navigation/
- Material React Table Accessibility: https://www.material-react-table.com/docs/guides/accessibility
