/**
 * cell-components.tsx
 *
 * Cell editor components and keyboard navigation hooks for the Hagrid Grid.
 * Plugs into the existing TanStack Table infrastructure in tanstack-components.tsx.
 *
 * Architecture:
 *   CellEditor (dispatcher) → routes to type-specific editor based on column schema
 *   TextCellEditor          → <input type="text"> with char count, Enter to confirm
 *   NumberCellEditor        → <input type="number"> with min/max validation
 *   SelectCellEditor        → <select> dropdown for enum columns
 *   BooleanCellEditor       → checkbox/toggle switch
 *   DateCellEditor          → <input type="date">
 *   ReadOnlyCellRenderer    → display only, status-colored
 *
 * Keyboard navigation:
 *   useGridKeyboardNavigation  → Tab/Arrow/Enter/Escape at grid level
 *   useCellEditState           → track which cell is currently being edited
 *
 * Dependencies:
 *   @tanstack/react-table ^8.21.x
 *   react ^19.x
 *   ../code/grid-store       (Zustand store for active cell state)
 *   ../code/tanstack-components (existing CellValue, CellStatus, HagridRow types)
 */

import React from 'react'
import type { CellContext, Table, Row } from '@tanstack/react-table'
import { useGridStore } from './grid-store'

// ============================================================
// Re-exported Types (from tanstack-components)
// ============================================================

export type CellStatus = 'generating' | 'ai_done' | 'human_edit' | 'error' | 'pending'

export type CellValue = {
  value: string | number | null
  status: CellStatus
  confidence: number
}

export type ColumnType = 'text' | 'number' | 'select' | 'boolean' | 'date' | 'generated'

export type ColumnSchema = {
  key: string
  label: string
  type: ColumnType
  width?: number
  options?: string[]
  readonly?: boolean
  validation?: {
    required?: boolean
    min?: number
    max?: number
    minLength?: number
    maxLength?: number
    pattern?: string
    step?: number
    options?: string[]
  }
  editorProps?: Record<string, unknown>
}

// ============================================================
// Validation Types
// ============================================================

type ValidationResult =
  | { valid: true }
  | { valid: false; message: string }

// ============================================================
// useCellEditState — Tracks current editing cell
// ============================================================

export interface EditState {
  activeEdit: { rowId: string; columnId: string } | null
  startEditing: (rowId: string, columnId: string) => void
  stopEditing: () => void
  isEditing: (rowId: string, columnId: string) => boolean
}

/**
 * Hook that tracks which cell is currently being edited across the grid.
 * Integrates with useGridStore.activeCell as the single source of truth.
 *
 * Only one cell can be edited at a time. Starting edit on a new cell
 * while another is editing triggers auto-save on the previous cell
 * (handled by calling component, not this hook).
 */
export function useCellEditState(): EditState {
  const activeCell = useGridStore((s) => s.activeCell)
  const setActiveCell = useGridStore((s) => s.setActiveCell)

  const startEditing = React.useCallback(
    (rowId: string, columnId: string) => {
      setActiveCell({ rowId, columnId })
    },
    [setActiveCell],
  )

  const stopEditing = React.useCallback(() => {
    setActiveCell(null)
  }, [setActiveCell])

  const isEditing = React.useCallback(
    (rowId: string, columnId: string) => {
      return activeCell?.rowId === rowId && activeCell?.columnId === columnId
    },
    [activeCell],
  )

  return { activeEdit: activeCell, startEditing, stopEditing, isEditing }
}

// ============================================================
// useGridKeyboardNavigation
// ============================================================

export interface NavigationState {
  focusedCell: { row: number; col: string } | null
  setFocusedCell: React.Dispatch<
    React.SetStateAction<{ row: number; col: string } | null>
  >
}

/**
 * Hook that handles keyboard navigation at the grid container level.
 *
 * Key behaviors:
 *   - Arrow keys: move focus between cells (disabled when editing)
 *   - Tab/Shift+Tab: move to next/previous editable cell
 *   - Enter: start editing on focused cell (or confirm edit + move down)
 *   - Escape: cancel editing
 *   - F2: start editing on focused cell
 *   - Home/End: first/last column
 *   - PageUp/PageDown: scroll by page (native)
 *   - Cmd/Ctrl+Z: undo (delegated to parent)
 *
 * @param table - TanStack Table instance
 * @param containerRef - Ref to the scrollable grid container
 * @param editState - Current edit state
 * @param editableColumnIds - List of column IDs that are editable (skip others)
 * @param onEnterEdit - Callback when Enter triggers edit mode on a cell
 */
export function useGridKeyboardNavigation(
  table: Table<any>,
  containerRef: React.RefObject<HTMLDivElement | null>,
  editState: EditState,
  editableColumnIds: string[],
  onEnterEdit?: (rowId: string, columnId: string) => void,
): NavigationState {
  const [focusedCell, setFocusedCell] = React.useState<{
    row: number
    col: string
  } | null>(null)

  // Find the next editable column index
  const getNextEditableCol = React.useCallback(
    (currentColId: string, direction: 1 | -1): string | null => {
      const currentIdx = editableColumnIds.indexOf(currentColId)
      if (currentIdx === -1) return null

      let nextIdx = currentIdx + direction
      while (nextIdx >= 0 && nextIdx < editableColumnIds.length) {
        return editableColumnIds[nextIdx]!
      }
      return null // wrap-around handled by caller
    },
    [editableColumnIds],
  )

  const focusCellElement = React.useCallback(
    (rowId: string, colId: string) => {
      if (!containerRef.current) return
      const cell = containerRef.current.querySelector(
        `[data-row-id="${rowId}"][data-col-id="${colId}"]`,
      ) as HTMLElement | null
      if (cell) {
        cell.focus({ preventScroll: false })
        cell.scrollIntoView({ block: 'nearest', behavior: 'smooth' })
      }
    },
    [containerRef],
  )

  const handleKeyDown = React.useCallback(
    (e: KeyboardEvent) => {
      const isEditing = editState.activeEdit !== null

      // When editing, only handle Tab/Enter/Escape — let other keys
      // pass through to the editor (arrow keys for cursor movement, etc.)
      if (isEditing) {
        switch (e.key) {
          case 'Escape': {
            e.preventDefault()
            editState.stopEditing()
            return
          }
          case 'Tab': {
            // Tab during editing: save handled by editor on blur,
            // but we need to prevent default and move focus
            // The editor's onBlur saves. We move focus to next cell
            // which triggers the new cell's edit mode.
            e.preventDefault()
            const rows = table.getRowModel().rows
            if (!focusedCell || !editState.activeEdit) return

            const currentRowIdx = rows.findIndex(
              (r) => r.id === editState.activeEdit!.rowId,
            )
            if (currentRowIdx === -1) return

            if (!e.shiftKey) {
              // Tab → next editable column or next row
              const nextCol = getNextEditableCol(editState.activeEdit.columnId, 1)
              if (nextCol) {
                setFocusedCell({ row: currentRowIdx, col: nextCol })
                focusCellElement(rows[currentRowIdx]!.id, nextCol)
                onEnterEdit?.(rows[currentRowIdx]!.id, nextCol)
              } else if (currentRowIdx + 1 < rows.length) {
                const firstCol = editableColumnIds[0]
                if (firstCol) {
                  setFocusedCell({ row: currentRowIdx + 1, col: firstCol })
                  focusCellElement(rows[currentRowIdx + 1]!.id, firstCol)
                  onEnterEdit?.(rows[currentRowIdx + 1]!.id, firstCol)
                }
              }
            } else {
              // Shift+Tab → previous editable column or previous row
              const prevCol = getNextEditableCol(editState.activeEdit.columnId, -1)
              if (prevCol) {
                setFocusedCell({ row: currentRowIdx, col: prevCol })
                focusCellElement(rows[currentRowIdx]!.id, prevCol)
                onEnterEdit?.(rows[currentRowIdx]!.id, prevCol)
              } else if (currentRowIdx - 1 >= 0) {
                const lastCol = editableColumnIds[editableColumnIds.length - 1]
                if (lastCol) {
                  setFocusedCell({ row: currentRowIdx - 1, col: lastCol })
                  focusCellElement(rows[currentRowIdx - 1]!.id, lastCol)
                  onEnterEdit?.(rows[currentRowIdx - 1]!.id, lastCol)
                }
              }
            }
            return
          }
          case 'Enter': {
            // Enter during editing: editor handles save on its own keydown
            // We just move focus down one row after a brief delay
            e.preventDefault()
            const rows = table.getRowModel().rows
            if (!editState.activeEdit) return
            const currentRowIdx = rows.findIndex(
              (r) => r.id === editState.activeEdit!.rowId,
            )
            if (currentRowIdx === -1 || currentRowIdx + 1 >= rows.length) return

            const nextRow = rows[currentRowIdx + 1]!
            // Stay in same column
            setFocusedCell({ row: currentRowIdx + 1, col: editState.activeEdit.columnId })
            focusCellElement(nextRow.id, editState.activeEdit.columnId)
            onEnterEdit?.(nextRow.id, editState.activeEdit.columnId)
            return
          }
          default:
            return // let editor handle all other keys
        }
      }

      // Not editing — grid-level navigation
      if (!focusedCell) return

      const rows = table.getRowModel().rows
      if (rows.length === 0) return

      const currentRowIdx = focusedCell.row
      const currentColId = focusedCell.col

      switch (e.key) {
        case 'ArrowDown': {
          e.preventDefault()
          const newRow = Math.min(currentRowIdx + 1, rows.length - 1)
          setFocusedCell({ row: newRow, col: currentColId })
          focusCellElement(rows[newRow]!.id, currentColId)
          return
        }
        case 'ArrowUp': {
          e.preventDefault()
          const newRow = Math.max(currentRowIdx - 1, 0)
          setFocusedCell({ row: newRow, col: currentColId })
          focusCellElement(rows[newRow]!.id, currentColId)
          return
        }
        case 'ArrowRight': {
          e.preventDefault()
          const nextCol = getNextEditableCol(currentColId, 1)
          if (nextCol) {
            setFocusedCell({ row: currentRowIdx, col: nextCol })
            focusCellElement(rows[currentRowIdx]!.id, nextCol)
          }
          return
        }
        case 'ArrowLeft': {
          e.preventDefault()
          const prevCol = getNextEditableCol(currentColId, -1)
          if (prevCol) {
            setFocusedCell({ row: currentRowIdx, col: prevCol })
            focusCellElement(rows[currentRowIdx]!.id, prevCol)
          }
          return
        }
        case 'Tab': {
          e.preventDefault()
          const direction = e.shiftKey ? -1 : 1

          if (direction === 1) {
            // Tab → next editable col or next row
            const nextCol = getNextEditableCol(currentColId, 1)
            if (nextCol) {
              setFocusedCell({ row: currentRowIdx, col: nextCol })
              focusCellElement(rows[currentRowIdx]!.id, nextCol)
            } else if (currentRowIdx + 1 < rows.length) {
              const firstCol = editableColumnIds[0]
              if (firstCol) {
                setFocusedCell({ row: currentRowIdx + 1, col: firstCol })
                focusCellElement(rows[currentRowIdx + 1]!.id, firstCol)
              }
            }
          } else {
            // Shift+Tab → previous editable col or previous row
            const prevCol = getNextEditableCol(currentColId, -1)
            if (prevCol) {
              setFocusedCell({ row: currentRowIdx, col: prevCol })
              focusCellElement(rows[currentRowIdx]!.id, prevCol)
            } else if (currentRowIdx - 1 >= 0) {
              const lastCol = editableColumnIds[editableColumnIds.length - 1]
              if (lastCol) {
                setFocusedCell({ row: currentRowIdx - 1, col: lastCol })
                focusCellElement(rows[currentRowIdx - 1]!.id, lastCol)
              }
            }
          }
          return
        }
        case 'Enter':
        case 'F2': {
          e.preventDefault()
          const row = rows[currentRowIdx]
          if (row && editableColumnIds.includes(currentColId)) {
            onEnterEdit?.(row.id, currentColId)
          }
          return
        }
        case 'Home': {
          e.preventDefault()
          const firstEditable = editableColumnIds[0]
          if (firstEditable) {
            setFocusedCell({ row: currentRowIdx, col: firstEditable })
            focusCellElement(rows[currentRowIdx]!.id, firstEditable)
          }
          return
        }
        case 'End': {
          e.preventDefault()
          const lastEditable = editableColumnIds[editableColumnIds.length - 1]
          if (lastEditable) {
            setFocusedCell({ row: currentRowIdx, col: lastEditable })
            focusCellElement(rows[currentRowIdx]!.id, lastEditable)
          }
          return
        }
        default:
          return
      }
    },
    [
      table,
      containerRef,
      focusedCell,
      editState,
      editableColumnIds,
      getNextEditableCol,
      focusCellElement,
      onEnterEdit,
    ],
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
// CellEditor — Dispatcher Component
// ============================================================

export interface CellEditorProps extends CellContext<any, CellValue> {
  /** Column schema passed via column.columnDef.meta.schema */
  schema?: ColumnSchema
  /** Current edit state from useCellEditState */
  editState?: EditState
}

/**
 * CellEditor dispatcher — routes to the appropriate type-specific editor
 * based on the column schema's type field.
 *
 * This component replaces the old InlineEditableCell in tanstack-components.tsx.
 */
export const CellEditor = React.memo(function CellEditor({
  getValue,
  row: { index },
  column: { id },
  table,
  schema,
  editState,
}: CellEditorProps) {
  const cellValue = getValue()
  const columnType = schema?.type ?? 'text'
  const isReadOnly = schema?.readonly ?? false

  // Determine if this cell should be in edit mode
  const isCurrentlyEditing = editState?.isEditing(
    table.options.getRowId?.(table.getRowModel().rows[index]!) ?? String(index),
    id,
  )

  // Show generating skeleton
  if (cellValue?.status === 'generating' && !isCurrentlyEditing) {
    return (
      <div className="hagrid-generating-cell">
        <GenerationProgressBar value={cellValue} />
      </div>
    )
  }

  // Read-only display
  if (isReadOnly) {
    return <ReadOnlyCellRenderer value={cellValue} />
  }

  // Route to type-specific editor
  switch (columnType) {
    case 'number':
      return (
        <NumberCellEditor
          getValue={getValue}
          row={{ index } as any}
          column={{ id } as any}
          table={table as any}
          schema={schema}
          initialEditing={isCurrentlyEditing}
          editState={editState}
        />
      )
    case 'select':
      return (
        <SelectCellEditor
          getValue={getValue}
          row={{ index } as any}
          column={{ id } as any}
          table={table as any}
          schema={schema}
          initialEditing={isCurrentlyEditing}
          editState={editState}
        />
      )
    case 'boolean':
      return (
        <BooleanCellEditor
          getValue={getValue}
          row={{ index } as any}
          column={{ id } as any}
          table={table as any}
          schema={schema}
          initialEditing={isCurrentlyEditing}
          editState={editState}
        />
      )
    case 'date':
      return (
        <DateCellEditor
          getValue={getValue}
          row={{ index } as any}
          column={{ id } as any}
          table={table as any}
          schema={schema}
          initialEditing={isCurrentlyEditing}
          editState={editState}
        />
      )
    case 'text':
    default:
      return (
        <TextCellEditor
          getValue={getValue}
          row={{ index } as any}
          column={{ id } as any}
          table={table as any}
          schema={schema}
          initialEditing={isCurrentlyEditing}
          editState={editState}
        />
      )
  }
})

// ============================================================
// Shared Editor Base Props
// ============================================================

interface EditorBaseProps {
  getValue: () => CellValue | undefined
  row: { index: number }
  column: { id: string }
  table: Table<any>
  schema?: ColumnSchema
  initialEditing?: boolean
  editState?: EditState
}

// ============================================================
// GenerationProgressBar (adapted from tanstack-components)
// ============================================================

interface GenerationProgressBarProps {
  value: CellValue
}

function GenerationProgressBar({ value }: GenerationProgressBarProps) {
  const [animatedProgress, setAnimatedProgress] = React.useState(0)

  React.useEffect(() => {
    if (value?.status !== 'generating') {
      setAnimatedProgress(value?.confidence ?? 0)
      return
    }

    const target = value?.confidence ?? 0
    const start = animatedProgress
    const duration = 300
    const startTime = performance.now()

    let raf: number
    const animate = (now: number) => {
      const elapsed = now - startTime
      const t = Math.min(elapsed / duration, 1)
      const eased = 1 - Math.pow(1 - t, 3)
      setAnimatedProgress(start + (target - start) * eased)
      if (t < 1) {
        raf = requestAnimationFrame(animate)
      }
    }
    raf = requestAnimationFrame(animate)
    return () => cancelAnimationFrame(raf)
  }, [value?.confidence, value?.status])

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
// ReadOnlyCellRenderer
// ============================================================

interface ReadOnlyCellRendererProps {
  value: CellValue | undefined
}

/**
 * Read-only cell display with status coloring and confidence badge.
 * Used for ai_generated columns without edit permission.
 */
export const ReadOnlyCellRenderer = React.memo(function ReadOnlyCellRenderer({
  value,
}: ReadOnlyCellRendererProps) {
  const status = value?.status ?? 'pending'
  const displayValue = value?.value ?? '—'
  const confidence = value?.confidence ?? 0

  const statusClass = `hagrid-cell-status-${status}`

  return (
    <div
      className={`hagrid-cell-readonly ${statusClass}`}
      title={`${status === 'ai_done' ? 'AI Generated' : status} — read-only`}
    >
      <span className="hagrid-cell-readonly-value">{displayValue}</span>
      {confidence > 0 && (
        <span
          className="hagrid-confidence-badge"
          title={`${Math.round(confidence * 100)}% confidence`}
          style={{ opacity: confidence }}
        >
          {Math.round(confidence * 100)}%
        </span>
      )}
    </div>
  )
})

// ============================================================
// TextCellEditor
// ============================================================

interface TextCellEditorProps extends EditorBaseProps {}

/**
 * Text cell editor — <input type="text"> with character count.
 *
 * Behaviors:
 *   - Double-click to enter edit mode
 *   - Blur to save
 *   - Enter to confirm and exit
 *   - Escape to cancel and revert
 *   - Tab to save and move to next cell
 *   - Character count with maxLength enforcement
 */
export const TextCellEditor = React.memo(function TextCellEditor({
  getValue,
  row,
  column,
  table,
  schema,
  initialEditing,
  editState,
}: TextCellEditorProps) {
  const cellValue = getValue()
  const originalValue = (cellValue?.value ?? '') as string
  const [isEditing, setIsEditing] = React.useState(initialEditing ?? false)
  const [value, setValue] = React.useState(originalValue)
  const inputRef = React.useRef<HTMLInputElement>(null)

  const maxLength = schema?.validation?.maxLength ?? 500
  const charCount = value.length
  const isOverLimit = maxLength > 0 && charCount > maxLength

  // Sync with external changes when not editing
  React.useEffect(() => {
    if (!isEditing) {
      setValue(originalValue)
    }
  }, [originalValue, isEditing])

  // Auto-focus when entering edit mode
  React.useEffect(() => {
    if (isEditing && inputRef.current) {
      inputRef.current.focus()
      // Place cursor at end
      inputRef.current.setSelectionRange(value.length, value.length)
    }
  }, [isEditing])

  // Notify edit state
  React.useEffect(() => {
    if (isEditing && editState) {
      const rowId = table.options.getRowId?.(table.getRowModel().rows[row.index]!) ?? String(row.index)
      editState.startEditing(rowId, column.id)
    }
  }, [isEditing])

  const save = React.useCallback(() => {
    setIsEditing(false)
    if (editState) editState.stopEditing()
    if (value !== originalValue) {
      table.options.meta?.updateData(row.index, column.id, value)
    }
  }, [table, row.index, column.id, value, originalValue, editState])

  const cancel = React.useCallback(() => {
    setValue(originalValue)
    setIsEditing(false)
    if (editState) editState.stopEditing()
  }, [originalValue, editState])

  const validate = React.useCallback(
    (val: string): ValidationResult => {
      if (schema?.validation?.required && val.trim() === '') {
        return { valid: false, message: 'This field is required' }
      }
      if (
        schema?.validation?.minLength != null &&
        val.length < schema.validation.minLength
      ) {
        return {
          valid: false,
          message: `Minimum ${schema.validation.minLength} characters`,
        }
      }
      if (
        schema?.validation?.pattern &&
        !new RegExp(schema.validation.pattern).test(val)
      ) {
        return { valid: false, message: 'Invalid format' }
      }
      return { valid: true }
    },
    [schema],
  )

  const [validationError, setValidationError] = React.useState<string | null>(
    null,
  )

  const handleKeyDown = React.useCallback(
    (e: React.KeyboardEvent<HTMLInputElement>) => {
      if (e.key === 'Enter') {
        e.preventDefault()
        const result = validate(value)
        if (result.valid) {
          save()
        } else {
          setValidationError(result.message)
        }
      } else if (e.key === 'Escape') {
        e.preventDefault()
        cancel()
      } else if (e.key === 'Tab') {
        // Tab: let grid navigation handle focus — save on blur
        // But prevent default to avoid browser tabbing out
        e.preventDefault()
        // The save will happen via onBlur when focus leaves this input
        inputRef.current?.blur()
      } else if (e.key === 'ArrowUp' || e.key === 'ArrowDown') {
        // In text inputs, Up/Down move cursor to start/end of input
        // This is the default browser behavior — let it pass through
      } else {
        // Clear validation on any keystroke
        setValidationError(null)
      }
    },
    [value, validate, save, cancel],
  )

  const handleChange = React.useCallback(
    (e: React.ChangeEvent<HTMLInputElement>) => {
      let newValue = e.target.value
      if (maxLength > 0 && newValue.length > maxLength) {
        newValue = newValue.slice(0, maxLength)
      }
      setValue(newValue)
      setValidationError(null)
    },
    [maxLength],
  )

  // If cell is in generating status and not being edited, show progress
  if (cellValue?.status === 'generating' && !isEditing) {
    return <GenerationProgressBar value={cellValue} />
  }

  if (isEditing) {
    return (
      <div className="hagrid-cell-editor hagrid-text-editor">
        <input
          ref={inputRef}
          type="text"
          className={`hagrid-cell-input ${isOverLimit ? 'over-limit' : ''} ${validationError ? 'has-error' : ''}`}
          value={value}
          onChange={handleChange}
          onBlur={() => {
            const result = validate(value)
            if (result.valid) {
              save()
            } else {
              setValidationError(result.message)
            }
          }}
          onKeyDown={handleKeyDown}
          maxLength={maxLength > 0 ? maxLength : undefined}
          data-row-id={
            table.options.getRowId?.(table.getRowModel().rows[row.index]!) ??
            String(row.index)
          }
          data-col-id={column.id}
          aria-label={`Editing ${column.id}`}
        />
        <div className="hagrid-editor-footer">
          {validationError ? (
            <span className="hagrid-validation-error">{validationError}</span>
          ) : null}
          <span
            className={`hagrid-char-count ${isOverLimit ? 'over-limit' : ''}`}
          >
            {charCount}{maxLength > 0 ? `/${maxLength}` : ''}
          </span>
        </div>
      </div>
    )
  }

  return (
    <div
      className="hagrid-cell-display"
      onDoubleClick={() => setIsEditing(true)}
      title="Double-click to edit"
      data-row-id={
        table.options.getRowId?.(table.getRowModel().rows[row.index]!) ??
        String(row.index)
      }
      data-col-id={column.id}
      tabIndex={-1}
    >
      {originalValue || '—'}
    </div>
  )
})

// ============================================================
// NumberCellEditor
// ============================================================

interface NumberCellEditorProps extends EditorBaseProps {}

/**
 * Number cell editor — <input type="number"> with min/max validation.
 *
 * Behaviors:
 *   - Double-click to enter edit mode
 *   - Blur to save (with validation)
 *   - Enter to confirm (validates first)
 *   - Escape to cancel and revert
 *   - Tab to save and move to next cell
 *   - Shows validation errors for out-of-range values
 *   - Automatically formats decimal precision on blur
 */
export const NumberCellEditor = React.memo(function NumberCellEditor({
  getValue,
  row,
  column,
  table,
  schema,
  initialEditing,
  editState,
}: NumberCellEditorProps) {
  const cellValue = getValue()
  const originalValue = (cellValue?.value ?? '') as string | number
  const [isEditing, setIsEditing] = React.useState(initialEditing ?? false)
  const [value, setValue] = React.useState(String(originalValue))
  const [validationError, setValidationError] = React.useState<string | null>(
    null,
  )
  const [lastValidValue, setLastValidValue] = React.useState(String(originalValue))
  const inputRef = React.useRef<HTMLInputElement>(null)

  const validation = schema?.validation ?? {}
  const min = validation.min
  const max = validation.max
  const step = validation.step ?? 1

  // Sync with external changes
  React.useEffect(() => {
    if (!isEditing) {
      setValue(String(originalValue))
      setLastValidValue(String(originalValue))
    }
  }, [originalValue, isEditing])

  // Auto-focus
  React.useEffect(() => {
    if (isEditing && inputRef.current) {
      inputRef.current.focus()
      inputRef.current.select()
    }
  }, [isEditing])

  // Notify edit state
  React.useEffect(() => {
    if (isEditing && editState) {
      const rowId = table.options.getRowId?.(table.getRowModel().rows[row.index]!) ?? String(row.index)
      editState.startEditing(rowId, column.id)
    }
  }, [isEditing])

  const validateNumber = React.useCallback(
    (val: string): ValidationResult => {
      if (schema?.validation?.required && val.trim() === '') {
        return { valid: false, message: 'This field is required' }
      }
      if (val.trim() === '') return { valid: true } // optional field

      const num = Number(val)
      if (isNaN(num)) {
        return { valid: false, message: 'Must be a valid number' }
      }
      if (min != null && num < min) {
        return { valid: false, message: `Minimum value is ${min}` }
      }
      if (max != null && num > max) {
        return { valid: false, message: `Maximum value is ${max}` }
      }
      return { valid: true }
    },
    [schema, min, max],
  )

  const save = React.useCallback(() => {
    setIsEditing(false)
    if (editState) editState.stopEditing()

    const trimmed = value.trim()
    if (trimmed === '' && !schema?.validation?.required) {
      table.options.meta?.updateData(row.index, column.id, null)
      return
    }

    const num = Number(trimmed)
    if (!isNaN(num) && num !== Number(originalValue)) {
      table.options.meta?.updateData(row.index, column.id, num)
    }
  }, [table, row.index, column.id, value, originalValue, schema, editState])

  const cancel = React.useCallback(() => {
    setValue(lastValidValue)
    setIsEditing(false)
    if (editState) editState.stopEditing()
  }, [lastValidValue, editState])

  const handleKeyDown = React.useCallback(
    (e: React.KeyboardEvent<HTMLInputElement>) => {
      if (e.key === 'Enter') {
        e.preventDefault()
        const result = validateNumber(value)
        if (result.valid) {
          setLastValidValue(value)
          save()
        } else {
          setValidationError(result.message)
        }
      } else if (e.key === 'Escape') {
        e.preventDefault()
        cancel()
      } else if (e.key === 'Tab') {
        e.preventDefault()
        inputRef.current?.blur()
      } else {
        setValidationError(null)
      }
    },
    [value, validateNumber, save, cancel],
  )

  // If cell is generating
  if (cellValue?.status === 'generating' && !isEditing) {
    return <GenerationProgressBar value={cellValue} />
  }

  if (isEditing) {
    return (
      <div className="hagrid-cell-editor hagrid-number-editor">
        <input
          ref={inputRef}
          type="number"
          className={`hagrid-cell-input ${validationError ? 'has-error' : ''}`}
          value={value}
          onChange={(e) => setValue(e.target.value)}
          onBlur={() => {
            const result = validateNumber(value)
            if (result.valid) {
              setLastValidValue(value)
              save()
            } else {
              setValidationError(result.message)
            }
          }}
          onKeyDown={handleKeyDown}
          step={step}
          min={min}
          max={max}
          data-row-id={
            table.options.getRowId?.(table.getRowModel().rows[row.index]!) ??
            String(row.index)
          }
          data-col-id={column.id}
          aria-label={`Editing ${column.id}`}
        />
        {validationError && (
          <span className="hagrid-validation-error">{validationError}</span>
        )}
      </div>
    )
  }

  return (
    <div
      className="hagrid-cell-display"
      onDoubleClick={() => setIsEditing(true)}
      title="Double-click to edit"
      data-row-id={
        table.options.getRowId?.(table.getRowModel().rows[row.index]!) ??
        String(row.index)
      }
      data-col-id={column.id}
      tabIndex={-1}
    >
      {originalValue !== '' ? originalValue : '—'}
    </div>
  )
})

// ============================================================
// SelectCellEditor
// ============================================================

interface SelectCellEditorProps extends EditorBaseProps {}

/**
 * Select cell editor — <select> dropdown for enum columns.
 *
 * Behaviors:
 *   - Double-click to enter edit mode (dropdown automatically opens)
 *   - Blur to save
 *   - Enter/Space to confirm selection and exit
 *   - Escape to cancel and revert
 *   - Tab to save and move to next cell
 *   - Arrow up/down to navigate options
 *   - Type-ahead search (native browser behavior)
 */
export const SelectCellEditor = React.memo(function SelectCellEditor({
  getValue,
  row,
  column,
  table,
  schema,
  initialEditing,
  editState,
}: SelectCellEditorProps) {
  const cellValue = getValue()
  const originalValue = String(cellValue?.value ?? '')
  const [isEditing, setIsEditing] = React.useState(initialEditing ?? false)
  const [value, setValue] = React.useState(originalValue)
  const selectRef = React.useRef<HTMLSelectElement>(null)

  const options = schema?.options ?? schema?.validation?.options ?? []

  // Sync with external changes
  React.useEffect(() => {
    if (!isEditing) {
      setValue(originalValue)
    }
  }, [originalValue, isEditing])

  // Auto-focus
  React.useEffect(() => {
    if (isEditing && selectRef.current) {
      selectRef.current.focus()
    }
  }, [isEditing])

  // Notify edit state
  React.useEffect(() => {
    if (isEditing && editState) {
      const rowId = table.options.getRowId?.(table.getRowModel().rows[row.index]!) ?? String(row.index)
      editState.startEditing(rowId, column.id)
    }
  }, [isEditing])

  const save = React.useCallback(() => {
    setIsEditing(false)
    if (editState) editState.stopEditing()
    if (value !== originalValue) {
      table.options.meta?.updateData(row.index, column.id, value)
    }
  }, [table, row.index, column.id, value, originalValue, editState])

  const cancel = React.useCallback(() => {
    setValue(originalValue)
    setIsEditing(false)
    if (editState) editState.stopEditing()
  }, [originalValue, editState])

  const handleKeyDown = React.useCallback(
    (e: React.KeyboardEvent<HTMLSelectElement>) => {
      if (e.key === 'Enter') {
        e.preventDefault()
        save()
      } else if (e.key === 'Escape') {
        e.preventDefault()
        cancel()
      } else if (e.key === 'Tab') {
        e.preventDefault()
        selectRef.current?.blur()
      }
    },
    [save, cancel],
  )

  // If cell is generating
  if (cellValue?.status === 'generating' && !isEditing) {
    return <GenerationProgressBar value={cellValue} />
  }

  if (isEditing) {
    return (
      <div className="hagrid-cell-editor hagrid-select-editor">
        <select
          ref={selectRef}
          className="hagrid-cell-select"
          value={value}
          onChange={(e) => setValue(e.target.value)}
          onBlur={save}
          onKeyDown={handleKeyDown}
          autoFocus
          data-row-id={
            table.options.getRowId?.(table.getRowModel().rows[row.index]!) ??
            String(row.index)
          }
          data-col-id={column.id}
          aria-label={`Editing ${column.id}`}
        >
          {!schema?.validation?.required && (
            <option value="">— Select —</option>
          )}
          {options.map((opt) => (
            <option key={opt} value={opt}>
              {opt}
            </option>
          ))}
        </select>
      </div>
    )
  }

  const displayValue =
    options.find((o) => o === originalValue) ?? originalValue || '—'

  return (
    <div
      className="hagrid-cell-display hagrid-select-display"
      onDoubleClick={() => setIsEditing(true)}
      title="Double-click to edit"
      data-row-id={
        table.options.getRowId?.(table.getRowModel().rows[row.index]!) ??
        String(row.index)
      }
      data-col-id={column.id}
      tabIndex={-1}
    >
      {displayValue}
    </div>
  )
})

// ============================================================
// BooleanCellEditor
// ============================================================

interface BooleanCellEditorProps extends EditorBaseProps {}

/**
 * Boolean cell editor — checkbox/toggle switch.
 *
 * Behaviors:
 *   - Click to toggle (immediately saves — no double-click needed)
 *   - Space key to toggle when focused
 *   - Auto-saves on change (no "confirm" step)
 *   - Display shows Yes/No or checkmark/X
 */
export const BooleanCellEditor = React.memo(function BooleanCellEditor({
  getValue,
  row,
  column,
  table,
  initialEditing,
  editState,
}: BooleanCellEditorProps) {
  const cellValue = getValue()
  const originalValue = Boolean(cellValue?.value ?? false)
  const [value, setValue] = React.useState(originalValue)
  const [justToggled, setJustToggled] = React.useState(false)

  // Sync with external changes
  React.useEffect(() => {
    if (!justToggled) {
      setValue(originalValue)
    }
  }, [originalValue, justToggled])

  const handleChange = React.useCallback(
    (e: React.ChangeEvent<HTMLInputElement>) => {
      const newValue = e.target.checked
      setValue(newValue)
      setJustToggled(true)
      // Save immediately — boolean edits are one-click
      table.options.meta?.updateData(row.index, column.id, newValue)
    },
    [table, row.index, column.id],
  )

  // If cell is generating
  if (cellValue?.status === 'generating') {
    return <GenerationProgressBar value={cellValue} />
  }

  return (
    <div
      className="hagrid-cell-editor hagrid-boolean-editor"
      data-row-id={
        table.options.getRowId?.(table.getRowModel().rows[row.index]!) ??
        String(row.index)
      }
      data-col-id={column.id}
    >
      <label className="hagrid-boolean-label">
        <input
          type="checkbox"
          className="hagrid-cell-checkbox"
          checked={value}
          onChange={handleChange}
          aria-label={`${column.id}: ${value ? 'Yes' : 'No'}`}
        />
        <span className="hagrid-boolean-text">
          {value ? 'Yes' : 'No'}
        </span>
      </label>
    </div>
  )
})

// ============================================================
// DateCellEditor
// ============================================================

interface DateCellEditorProps extends EditorBaseProps {}

/**
 * Date cell editor — <input type="date">.
 *
 * Behaviors:
 *   - Double-click to enter edit mode
 *   - Blur to save
 *   - Enter to confirm and exit
 *   - Escape to cancel and revert
 *   - Tab to save and move to next cell
 *   - Date picker calendar (native browser behavior)
 *   - Validation for required and date range
 */
export const DateCellEditor = React.memo(function DateCellEditor({
  getValue,
  row,
  column,
  table,
  schema,
  initialEditing,
  editState,
}: DateCellEditorProps) {
  const cellValue = getValue()
  const originalValue = formatDateForInput(cellValue?.value)
  const [isEditing, setIsEditing] = React.useState(initialEditing ?? false)
  const [value, setValue] = React.useState(originalValue)
  const [validationError, setValidationError] = React.useState<string | null>(
    null,
  )
  const inputRef = React.useRef<HTMLInputElement>(null)

  // Sync with external changes
  React.useEffect(() => {
    if (!isEditing) {
      setValue(originalValue)
    }
  }, [originalValue, isEditing])

  // Auto-focus
  React.useEffect(() => {
    if (isEditing && inputRef.current) {
      inputRef.current.focus()
      if (typeof inputRef.current.showPicker === 'function') {
        inputRef.current.showPicker()
      }
    }
  }, [isEditing])

  // Notify edit state
  React.useEffect(() => {
    if (isEditing && editState) {
      const rowId = table.options.getRowId?.(table.getRowModel().rows[row.index]!) ?? String(row.index)
      editState.startEditing(rowId, column.id)
    }
  }, [isEditing])

  const validateDate = React.useCallback(
    (val: string): ValidationResult => {
      if (schema?.validation?.required && !val) {
        return { valid: false, message: 'This field is required' }
      }
      if (!val) return { valid: true }

      const date = new Date(val)
      if (isNaN(date.getTime())) {
        return { valid: false, message: 'Invalid date' }
      }
      if (schema?.validation?.min) {
        const minDate = new Date(schema.validation.min)
        if (date < minDate) {
          return { valid: false, message: `Earliest date is ${schema.validation.min}` }
        }
      }
      if (schema?.validation?.max) {
        const maxDate = new Date(schema.validation.max)
        if (date > maxDate) {
          return { valid: false, message: `Latest date is ${schema.validation.max}` }
        }
      }
      return { valid: true }
    },
    [schema],
  )

  const save = React.useCallback(() => {
    setIsEditing(false)
    if (editState) editState.stopEditing()
    if (value !== originalValue) {
      table.options.meta?.updateData(row.index, column.id, value)
    }
  }, [table, row.index, column.id, value, originalValue, editState])

  const cancel = React.useCallback(() => {
    setValue(originalValue)
    setIsEditing(false)
    if (editState) editState.stopEditing()
  }, [originalValue, editState])

  const handleKeyDown = React.useCallback(
    (e: React.KeyboardEvent<HTMLInputElement>) => {
      if (e.key === 'Enter') {
        e.preventDefault()
        const result = validateDate(value)
        if (result.valid) {
          save()
        } else {
          setValidationError(result.message)
        }
      } else if (e.key === 'Escape') {
        e.preventDefault()
        cancel()
      } else if (e.key === 'Tab') {
        e.preventDefault()
        inputRef.current?.blur()
      } else {
        setValidationError(null)
      }
    },
    [value, validateDate, save, cancel],
  )

  // If cell is generating
  if (cellValue?.status === 'generating' && !isEditing) {
    return <GenerationProgressBar value={cellValue} />
  }

  if (isEditing) {
    return (
      <div className="hagrid-cell-editor hagrid-date-editor">
        <input
          ref={inputRef}
          type="date"
          className={`hagrid-cell-input ${validationError ? 'has-error' : ''}`}
          value={value}
          onChange={(e) => {
            setValue(e.target.value)
            setValidationError(null)
          }}
          onBlur={() => {
            const result = validateDate(value)
            if (result.valid) {
              save()
            } else {
              setValidationError(result.message)
            }
          }}
          onKeyDown={handleKeyDown}
          data-row-id={
            table.options.getRowId?.(table.getRowModel().rows[row.index]!) ??
            String(row.index)
          }
          data-col-id={column.id}
          aria-label={`Editing ${column.id}`}
        />
        {validationError && (
          <span className="hagrid-validation-error">{validationError}</span>
        )}
      </div>
    )
  }

  const displayValue = originalValue
    ? formatDateForDisplay(originalValue)
    : '—'

  return (
    <div
      className="hagrid-cell-display"
      onDoubleClick={() => setIsEditing(true)}
      title="Double-click to edit"
      data-row-id={
        table.options.getRowId?.(table.getRowModel().rows[row.index]!) ??
        String(row.index)
      }
      data-col-id={column.id}
      tabIndex={-1}
    >
      {displayValue}
    </div>
  )
})

// ============================================================
// Date Helpers
// ============================================================

/**
 * Format a cell value to YYYY-MM-DD for the date input.
 */
function formatDateForInput(value: string | number | null | undefined): string {
  if (!value) return ''
  // If it's already in YYYY-MM-DD format, return as-is
  const str = String(value)
  if (/^\d{4}-\d{2}-\d{2}$/.test(str)) return str

  // Try to parse as Date
  const date = new Date(str)
  if (isNaN(date.getTime())) return ''

  return date.toISOString().split('T')[0]!
}

/**
 * Format a YYYY-MM-DD string for display (locale-aware).
 */
function formatDateForDisplay(isoDate: string): string {
  if (!isoDate) return ''
  try {
    const date = new Date(isoDate + 'T00:00:00')
    return date.toLocaleDateString(undefined, {
      year: 'numeric',
      month: 'short',
      day: 'numeric',
    })
  } catch {
    return isoDate
  }
}

// ============================================================
// CellEditorWrapper — Hook-compatible wrapper for TanStack cell
// ============================================================

/**
 * Wrapper component that bridges CellEditor (which needs schema + editState)
 * with TanStack Table's CellContext.
 *
 * Usage in column definition:
 * ```
 * {
 *   accessorFn: ...,
 *   id: 'myColumn',
 *   cell: (info) => <CellEditorWrapper info={info} />,
 * }
 * ```
 *
 * The schema is read from column.columnDef.meta.schema.
 * The editState is read from a React context set up by the table.
 */
export function CellEditorWrapper({
  info,
}: {
  info: CellContext<any, CellValue>
}) {
  const schema = (info.column.columnDef.meta as any)?.schema as
    | ColumnSchema
    | undefined
  // editState should be provided via React context or table.options.meta
  const editState = (info.table.options.meta as any)?.editState as
    | EditState
    | undefined

  return (
    <CellEditor
      {...info}
      schema={schema}
      editState={editState}
    />
  )
}

// ============================================================
// useUndoStack — Undo/Redo for cell edits
// ============================================================

interface UndoEntry {
  rowIndex: number
  columnId: string
  previousValue: CellValue
  timestamp: number
}

interface UndoStack {
  undo: () => void
  redo: () => void
  pushEdit: (entry: UndoEntry) => void
  canUndo: boolean
  canRedo: boolean
}

/**
 * Hook providing undo/redo for cell edits.
 * Binds to Cmd/Ctrl+Z and Cmd/Ctrl+Shift+Z.
 *
 * Usage: call pushEdit() after each table.options.meta.updateData() call.
 */
export function useUndoStack(
  table: Table<any>,
  containerRef: React.RefObject<HTMLDivElement | null>,
  maxDepth = 50,
): UndoStack {
  const undoStackRef = React.useRef<UndoEntry[]>([])
  const redoStackRef = React.useRef<UndoEntry[]>([])
  const [canUndo, setCanUndo] = React.useState(false)
  const [canRedo, setCanRedo] = React.useState(false)

  const pushEdit = React.useCallback(
    (entry: UndoEntry) => {
      undoStackRef.current.push(entry)
      if (undoStackRef.current.length > maxDepth) {
        undoStackRef.current.shift()
      }
      redoStackRef.current = [] // clear redo on new edit
      setCanUndo(true)
      setCanRedo(false)
    },
    [maxDepth],
  )

  const undo = React.useCallback(() => {
    const entry = undoStackRef.current.pop()
    if (!entry) return

    redoStackRef.current.push(entry)
    setCanUndo(undoStackRef.current.length > 0)
    setCanRedo(true)

    table.options.meta?.updateData(entry.rowIndex, entry.columnId, entry.previousValue.value)
  }, [table])

  const redo = React.useCallback(() => {
    const entry = redoStackRef.current.pop()
    if (!entry) return

    undoStackRef.current.push(entry)
    setCanUndo(true)
    setCanRedo(redoStackRef.current.length > 0)

    table.options.meta?.updateData(entry.rowIndex, entry.columnId, entry.previousValue.value)
  }, [table])

  // Bind Cmd/Ctrl+Z and Cmd/Ctrl+Shift+Z
  React.useEffect(() => {
    const el = containerRef.current
    if (!el) return

    const handler = (e: KeyboardEvent) => {
      if ((e.metaKey || e.ctrlKey) && e.key === 'z') {
        e.preventDefault()
        if (e.shiftKey) {
          redo()
        } else {
          undo()
        }
      }
      if ((e.metaKey || e.ctrlKey) && e.key === 'Z') {
        // Some keyboards generate 'Z' with Shift held
        e.preventDefault()
        redo()
      }
    }

    el.addEventListener('keydown', handler)
    return () => el.removeEventListener('keydown', handler)
  }, [containerRef, undo, redo])

  return { undo, redo, pushEdit, canUndo, canRedo }
}
