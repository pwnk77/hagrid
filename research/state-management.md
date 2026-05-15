# Hagrid State Management Architecture

**Zustand + React Query (TanStack Query) for Tauri 2.0 Desktop App**

> Date: 2026-05-14
> App: Structured data enrichment via LLM-powered grid interactions
> Stack: Tauri 2.0 (Rust) + React 19 + TanStack Table + libSQL

---

## 1. Philosophy: Hybrid State Management

The hagrid application has two fundamentally different kinds of state, each served by the right tool:

| State Category | Tool | Rationale |
|---|---|---|
| UI / presentation state | **Zustand** | Instant, synchronous, no network dependency. Sidebar open/closed, theme, panel sizes, row selection, scroll position. |
| Server / database state | **React Query** | Async data from libSQL via Tauri commands. Caching, background refetching, optimistic updates, loading/error states. |
| Transient generation state | **Zustand** (generation store) | Real-time progress events from Tauri (`listen` events). Not persisted — ephemeral LLM generation tracking. |

**Cardinal rule:** If the data lives in libSQL (grid cells, column definitions, row metadata, project config) → React Query. If it's ephemeral UI interaction state (which cell is selected, what panel is open, what's the current filter) → Zustand.

---

## 2. Zustand Store Architecture

### 2.1 Store Organization (Three Stores)

```
stores/
  grid-store.ts      # Cell selection, row selection, column visibility, filter state
  ui-store.ts        # Sidebar, theme, panel dimensions, modals
  generation-store.ts # Active generation progress, cost tracking, streaming status
  project-store.ts   # Project metadata (name, description, settings) — maybe RQ though
```

### 2.2 Grid Store (`useGridStore`)

```typescript
// stores/grid-store.ts
import { create } from 'zustand';
import { immer } from 'zustand/middleware/immer';
import { devtools, subscribeWithSelector } from 'zustand/middleware';

interface CellPosition {
  rowId: string;
  columnId: string;
}

interface FilterState {
  columnId: string;
  operator: 'contains' | 'equals' | 'startsWith' | 'gt' | 'lt' | 'isEmpty';
  value: string;
}

interface SortState {
  columnId: string;
  direction: 'asc' | 'desc';
}

interface GridState {
  // Selection
  selectedCells: CellPosition[];
  selectedRowIds: Set<string>;
  activeCell: CellPosition | null;

  // Column management
  columnOrder: string[];
  hiddenColumnIds: Set<string>;
  columnWidths: Record<string, number>;
  pinnedColumns: { left: string[]; right: string[] };

  // View state
  filters: FilterState[];
  sorts: SortState[];
  scrollPosition: { top: number; left: number };

  // Row expansion (for detail panels)
  expandedRowIds: Set<string>;

  // Actions
  setActiveCell: (pos: CellPosition | null) => void;
  toggleCellSelection: (pos: CellPosition) => void;
  selectCellRange: (from: CellPosition, to: CellPosition) => void;
  clearSelection: () => void;
  setColumnWidth: (columnId: string, width: number) => void;
  toggleColumnVisibility: (columnId: string) => void;
  setColumnOrder: (order: string[]) => void;
  addFilter: (filter: FilterState) => void;
  removeFilter: (columnId: string) => void;
  clearFilters: () => void;
  setSort: (sort: SortState) => void;
  clearSorts: () => void;
  toggleRowExpansion: (rowId: string) => void;
  selectRow: (rowId: string, additive?: boolean) => void;
  setScrollPosition: (pos: { top: number; left: number }) => void;
}
```

**Key design decisions:**

- **Immer middleware** for ergonomic immutable updates: `state.selectedCells.push(newCell)` style mutation inside actions.
- **Devtools middleware** for debugging in development — each action gets a named trace.
- **`subscribeWithSelector`** for fine-grained subscriptions (e.g., only re-render sidebar when `selectedRowIds` changes).
- **`Set` for IDs** — efficient for membership checks on row/column selection. Zustand handles `Set` correctly with immer.
- **No grid data here** — actual cell values, column definitions, row metadata live in React Query.

### 2.3 UI Store (`useUIStore`)

```typescript
// stores/ui-store.ts
import { create } from 'zustand';
import { persist, devtools } from 'zustand/middleware';

type Theme = 'light' | 'dark' | 'system';
type PanelId = 'sidebar' | 'generation-panel' | 'cell-editor' | 'history';

interface PanelState {
  isOpen: boolean;
  size: number; // pixels or percentage
  position: 'left' | 'right' | 'bottom';
}

interface UIState {
  theme: Theme;
  panels: Record<PanelId, PanelState>;
  activeModal: string | null;
  toastQueue: Array<{ id: string; message: string; type: 'info' | 'error' | 'success' }>;

  setTheme: (theme: Theme) => void;
  togglePanel: (panelId: PanelId) => void;
  resizePanel: (panelId: PanelId, size: number) => void;
  showModal: (modalId: string) => void;
  closeModal: () => void;
  addToast: (toast: { message: string; type: 'info' | 'error' | 'success' }) => void;
  dismissToast: (id: string) => void;
}
```

**Key decisions:**

- **`persist` middleware** for theme and panel state — survives app restarts.
- **No server data** — pure UI concerns.
- **Panel registry pattern** — all panels tracked by ID, enables generic layout logic.

### 2.4 Generation Store (`useGenerationStore`)

```typescript
// stores/generation-store.ts
import { create } from 'zustand';
import { devtools } from 'zustand/middleware';

interface CellGenerationStatus {
  rowId: string;
  columnId: string;
  status: 'pending' | 'generating' | 'done' | 'error';
  tokenCount?: number;
  costUsd?: number;
  startedAt?: number;
  completedAt?: number;
  error?: string;
}

interface GenerationProgress {
  totalCells: number;
  completedCells: number;
  failedCells: number;
  totalTokensUsed: number;
  totalCostUsd: number;
  estimatedTimeRemainingMs: number;
  startTime: number;
}

interface GenerationState {
  isActive: boolean;
  activePrompt: string | null;
  cellsBeingGenerated: Map<string, CellGenerationStatus>; // key = `${rowId}:${columnId}`
  progress: GenerationProgress | null;
  generationHistory: Array<{
    id: string;
    prompt: string;
    startedAt: number;
    completedAt: number | null;
    cellsAffected: number;
    totalCost: number;
  }>;

  startGeneration: (prompt: string, cells: CellPosition[]) => void;
  updateCellStatus: (rowId: string, columnId: string, status: Partial<CellGenerationStatus>) => void;
  updateProgress: (progress: Partial<GenerationProgress>) => void;
  completeGeneration: () => void;
  cancelGeneration: () => void;
  reset: () => void;
}
```

**Key decisions:**

- **`Map` for `cellsBeingGenerated`** — efficient lookups by compound key `rowId:columnId`.
- **Ephemeral** — no `persist` middleware. Generation state is transient session-only state.
- **Progress tracking** feeds from Tauri event listener (`app.progress` events via `@tauri-apps/api/event`).

### 2.5 Performance Patterns

**Selector-based subscriptions — always select exactly what you need:**

```typescript
// ❌ BAD — subscribes to entire store, re-renders on any change
const state = useGridStore();

// ✅ GOOD — only re-renders when activeCell changes
const activeCell = useGridStore((s) => s.activeCell);

// ✅ For multiple values, use useShallow for object/array pickers
import { useShallow } from 'zustand/react/shallow';
const { selectedCells, activeCell } = useGridStore(
  useShallow((s) => ({ selectedCells: s.selectedCells, activeCell: s.activeCell }))
);
```

**Outside-React subscriptions** for performance-critical paths:

```typescript
// Subscribe to cell status changes without re-rendering the whole grid
useEffect(() => {
  const unsub = useGenerationStore.subscribe(
    (state) => state.cellsBeingGenerated,
    (cellsMap) => {
      // Imperative update: mutate DOM or ref directly
      updateVisibleCells(cellsMap);
    },
  );
  return unsub;
}, []);
```

---

## 3. React Query (TanStack Query) Patterns

### 3.1 Query Client Setup

```typescript
// query-client.ts
import { QueryClient } from '@tanstack/react-query';

export const queryClient = new QueryClient({
  defaultOptions: {
    queries: {
      staleTime: 30_000,        // 30s — grid data is mostly static during a session
      gcTime: 5 * 60_000,       // 5min garbage collection
      retry: 1,                  // Retry once on failure
      refetchOnWindowFocus: true,
      refetchOnReconnect: true,
    },
    mutations: {
      retry: 0,                  // Don't retry mutations — show error immediately
    },
  },
});
```

**Rationale:** Grid data (cell values) changes infrequently but is read often. 30s stale time means fast navigation without flickering loaders. Mutations fail fast so users see errors immediately.

### 3.2 Query Key Convention

```typescript
// Query keys are hierarchical for efficient invalidation
export const queryKeys = {
  grid: {
    all: ['grid'] as const,
    project: (projectId: string) => ['grid', 'project', projectId] as const,
    columns: (projectId: string) => ['grid', 'project', projectId, 'columns'] as const,
    rows: (projectId: string) => ['grid', 'project', projectId, 'rows'] as const,
    cell: (projectId: string, rowId: string, columnId: string) =>
      ['grid', 'project', projectId, 'cell', rowId, columnId] as const,
    cellsBatch: (projectId: string, rows: string[], columns: string[]) =>
      ['grid', 'project', projectId, 'cells', ...rows.sort(), ...columns.sort()] as const,
  },
  project: {
    all: ['project'] as const,
    detail: (id: string) => ['project', id] as const,
    list: () => ['project', 'list'] as const,
  },
  generation: {
    all: ['generation'] as const,
    history: (projectId: string) => ['generation', 'history', projectId] as const,
    cost: (projectId: string) => ['generation', 'cost', projectId] as const,
  },
};
```

### 3.3 Query Hooks

```typescript
// hooks/useGridData.ts
import { useQuery } from '@tanstack/react-query';
import { invoke } from '@tauri-apps/api/core'; // Tauri 2.0 IPC
import { queryKeys } from '../query-client';

interface Column {
  id: string;
  name: string;
  field: string;
  type: 'text' | 'number' | 'select' | 'generated';
  width?: number;
  isGenerated?: boolean;
  prompt?: string;
}

interface Row {
  id: string;
  index: number;
  values: Record<string, unknown>;
  status: 'pending' | 'complete' | 'error';
}

export function useGridColumns(projectId: string) {
  return useQuery({
    queryKey: queryKeys.grid.columns(projectId),
    queryFn: () => invoke<Column[]>('get_grid_columns', { projectId }),
    staleTime: 60_000, // columns change rarely
  });
}

export function useGridRows(projectId: string) {
  return useQuery({
    queryKey: queryKeys.grid.rows(projectId),
    queryFn: () => invoke<Row[]>('get_grid_rows', { projectId }),
  });
}

export function useCellValue(projectId: string, rowId: string, columnId: string) {
  return useQuery({
    queryKey: queryKeys.grid.cell(projectId, rowId, columnId),
    queryFn: () => invoke<unknown>('get_cell_value', { projectId, rowId, columnId }),
    // Individual cell queries — useful for the cell editor panel
    enabled: !!rowId && !!columnId,
  });
}
```

### 3.4 Mutation Hooks (with Optimistic Updates)

```typescript
// hooks/useSaveCell.ts
import { useMutation, useQueryClient } from '@tanstack/react-query';
import { invoke } from '@tauri-apps/api/core';
import { queryKeys } from '../query-client';

export function useSaveCell(projectId: string) {
  const queryClient = useQueryClient();

  return useMutation({
    mutationFn: ({
      rowId,
      columnId,
      value,
    }: {
      rowId: string;
      columnId: string;
      value: unknown;
    }) => invoke('set_cell_value', { projectId, rowId, columnId, value }),

    // Optimistic update — show the new value immediately
    onMutate: async ({ rowId, columnId, value }) => {
      // 1. Cancel any in-flight refetches so they don't overwrite our update
      await queryClient.cancelQueries({
        queryKey: queryKeys.grid.cell(projectId, rowId, columnId),
      });
      await queryClient.cancelQueries({
        queryKey: queryKeys.grid.rows(projectId),
      });

      // 2. Snapshot previous values for rollback
      const previousCell = queryClient.getQueryData(
        queryKeys.grid.cell(projectId, rowId, columnId),
      );
      const previousRows = queryClient.getQueryData(
        queryKeys.grid.rows(projectId),
      );

      // 3. Optimistically update the individual cell cache
      queryClient.setQueryData(
        queryKeys.grid.cell(projectId, rowId, columnId),
        value,
      );

      // 4. Optimistically update the row's value in the rows cache
      queryClient.setQueryData(
        queryKeys.grid.rows(projectId),
        (old: Row[] | undefined) => {
          if (!old) return old;
          return old.map((row) => {
            if (row.id !== rowId) return row;
            return {
              ...row,
              values: { ...row.values, [columnId]: value },
            };
          });
        },
      );

      // Return snapshot for rollback
      return { previousCell, previousRows };
    },

    // On error, roll back to the snapshot
    onError: (_err, { rowId, columnId }, context) => {
      if (context?.previousCell !== undefined) {
        queryClient.setQueryData(
          queryKeys.grid.cell(projectId, rowId, columnId),
          context.previousCell,
        );
      }
      if (context?.previousRows) {
        queryClient.setQueryData(
          queryKeys.grid.rows(projectId),
          context.previousRows,
        );
      }
    },

    // Always refetch after mutation completes to sync with server
    onSettled: () => {
      queryClient.invalidateQueries({
        queryKey: queryKeys.grid.rows(projectId),
      });
    },
  });
}
```

### 3.5 Generation Mutation

```typescript
// hooks/useGenerateCells.ts
import { useMutation, useQueryClient } from '@tanstack/react-query';
import { invoke } from '@tauri-apps/api/core';
import { queryKeys } from '../query-client';

interface GenerateCellsInput {
  projectId: string;
  prompt: string;
  cells: Array<{ rowId: string; columnId: string }>;
  model?: string;
}

export function useGenerateCells() {
  const queryClient = useQueryClient();

  return useMutation({
    mutationFn: (input: GenerateCellsInput) =>
      invoke('generate_cells', {
        projectId: input.projectId,
        prompt: input.prompt,
        cells: input.cells,
        model: input.model ?? 'gpt-4o',
      }),

    onSuccess: (_, { projectId }) => {
      // Invalidate all grid data for this project — generation may have
      // changed many cells across multiple columns and rows
      queryClient.invalidateQueries({
        queryKey: queryKeys.grid.project(projectId),
      });
      // Also update generation history
      queryClient.invalidateQueries({
        queryKey: queryKeys.generation.history(projectId),
      });
      queryClient.invalidateQueries({
        queryKey: queryKeys.generation.cost(projectId),
      });
    },
  });
}
```

### 3.6 Batch Save (for undo/redo support)

```typescript
// hooks/useBatchSaveCells.ts
export function useBatchSaveCells(projectId: string) {
  const queryClient = useQueryClient();

  return useMutation({
    mutationFn: (cells: Array<{ rowId: string; columnId: string; value: unknown }>) =>
      invoke('batch_set_cell_values', { projectId, cells }),

    onMutate: async (cells) => {
      await queryClient.cancelQueries({
        queryKey: queryKeys.grid.rows(projectId),
      });

      const previousRows = queryClient.getQueryData<Row[]>(
        queryKeys.grid.rows(projectId),
      );

      queryClient.setQueryData<Row[]>(
        queryKeys.grid.rows(projectId),
        (old) => {
          if (!old) return old;
          const updateMap = new Map(
            cells.map((c) => [`${c.rowId}:${c.columnId}`, c.value]),
          );
          return old.map((row) => {
            const newValues = { ...row.values };
            let changed = false;
            cells.forEach((c) => {
              if (c.rowId === row.id) {
                newValues[c.columnId] = c.value;
                changed = true;
              }
            });
            return changed ? { ...row, values: newValues } : row;
          });
        },
      );

      return { previousRows };
    },

    onError: (_err, _cells, context) => {
      if (context?.previousRows) {
        queryClient.setQueryData(
          queryKeys.grid.rows(projectId),
          context.previousRows,
        );
      }
    },

    onSettled: () => {
      queryClient.invalidateQueries({
        queryKey: queryKeys.grid.rows(projectId),
      });
    },
  });
}
```

### 3.7 `useIsMutating` for Progress Tracking

```typescript
// In a component tracking overall generation activity:
import { useIsMutating } from '@tanstack/react-query';
import { queryKeys } from '../query-client';

function GenerationProgressIndicator() {
  const isGenerating = useIsMutating({
    mutationKey: ['generate-cells'],
  }) > 0;

  if (!isGenerating) return null;

  return <ProgressBar />;
}
```

---

## 4. Zustand + React Query Integration

### 4.1 Hybrid Data Flow

```
User edits cell
       │
       ▼
useGridStore.setActiveCell({ rowId, columnId })  ← Zustand (UI state)
       │
       ▼
Cell editor shows value from React Query cache
       │
User types new value
       │
       ▼
useSaveCell mutation fires
  ├─ onMutate: Optimistically update React Query cache ← instant UI response
  ├─ Mutation sends Tauri IPC command to Rust backend
  ├─ Rust writes to libSQL
  ├─ onSettled: invalidate queries ← sync with server truth
  └─ Grid re-renders with final data
```

### 4.2 Cache-First Pattern for Cell Edits

The critical user path is inline editing. The pattern:

1. **User types** → Optimistically update React Query cache immediately
2. **Debounce save** (300ms) to avoid IPC flood on rapid typing
3. **Flip cell status** in the cache to show a sync indicator
4. **On backend confirmation** → Status flips to synced
5. **On error** → Roll back + show toast error

```typescript
// hooks/useDebouncedSaveCell.ts
import { useRef, useCallback } from 'react';
import { useSaveCell } from './useSaveCell';

export function useDebouncedSaveCell(projectId: string, delay = 300) {
  const saveMutation = useSaveCell(projectId);
  const timerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  const latestRef = useRef<{ rowId: string; columnId: string; value: unknown } | null>(null);

  const debouncedSave = useCallback(
    (rowId: string, columnId: string, value: unknown) => {
      latestRef.current = { rowId, columnId, value };

      if (timerRef.current) {
        clearTimeout(timerRef.current);
      }

      timerRef.current = setTimeout(() => {
        if (latestRef.current) {
          saveMutation.mutate(latestRef.current);
        }
      }, delay);
    },
    [saveMutation, delay],
  );

  return { debouncedSave, ...saveMutation };
}
```

### 4.3 Background Refetching for Cost Tracking

```typescript
// hooks/useGenerationCost.ts
export function useGenerationCost(projectId: string) {
  return useQuery({
    queryKey: queryKeys.generation.cost(projectId),
    queryFn: () => invoke<{ totalCost: number; totalTokens: number }>(
      'get_generation_cost',
      { projectId },
    ),
    // Poll every 5s during active generation
    refetchInterval: (query) => {
      const data = query.state.data;
      // Continue polling while generation appears active
      return data?.isActive ? 5000 : false;
    },
  });
}
```

### 4.4 Tauri Event Subscriptions for Real-Time Progress

```typescript
// hooks/useGenerationEvents.ts
import { useEffect } from 'react';
import { listen } from '@tauri-apps/api/event';
import { useGenerationStore } from '../stores/generation-store';
import { useQueryClient } from '@tanstack/react-query';
import { queryKeys } from '../query-client';

interface CellUpdateEvent {
  row_id: string;
  column_id: string;
  value: unknown;
  status: 'generating' | 'done' | 'error';
  token_count?: number;
  cost_usd?: number;
}

interface ProgressEvent {
  total_cells: number;
  completed_cells: number;
  failed_cells: number;
  total_tokens: number;
  total_cost: number;
  estimated_time_remaining_ms: number;
}

export function useGenerationEvents(projectId: string) {
  const updateCellStatus = useGenerationStore((s) => s.updateCellStatus);
  const updateProgress = useGenerationStore((s) => s.updateProgress);
  const queryClient = useQueryClient();

  useEffect(() => {
    const unlistenCell = listen<CellUpdateEvent>(
      'generation:cell-update',
      (event) => {
        const { row_id, column_id, value, status, token_count, cost_usd } = event.payload;

        // 1. Update Zustand store for UI indicators
        updateCellStatus(row_id, column_id, {
          status,
          tokenCount: token_count,
          costUsd: cost_usd,
        });

        // 2. Optimistically update React Query cache with generated value
        if (value !== undefined) {
          queryClient.setQueryData(
            queryKeys.grid.cell(projectId, row_id, column_id),
            value,
          );
          queryClient.setQueryData(
            queryKeys.grid.rows(projectId),
            (old: Row[] | undefined) => {
              if (!old) return old;
              return old.map((row) => {
                if (row.id !== row_id) return row;
                return {
                  ...row,
                  values: { ...row.values, [column_id]: value },
                };
              });
            },
          );
        }

        // 3. Invalidate cost tracking
        queryClient.invalidateQueries({
          queryKey: queryKeys.generation.cost(projectId),
        });
      },
    );

    const unlistenProgress = listen<ProgressEvent>(
      'generation:progress',
      (event) => {
        updateProgress({
          totalCells: event.payload.total_cells,
          completedCells: event.payload.completed_cells,
          failedCells: event.payload.failed_cells,
          totalTokensUsed: event.payload.total_tokens,
          totalCostUsd: event.payload.total_cost,
          estimatedTimeRemainingMs: event.payload.estimated_time_remaining_ms,
        });
      },
    );

    const unlistenComplete = listen(
      'generation:complete',
      () => {
        // Final sync — invalidate all grid data
        queryClient.invalidateQueries({
          queryKey: queryKeys.grid.project(projectId),
        });
        queryClient.invalidateQueries({
          queryKey: queryKeys.generation.history(projectId),
        });
        queryClient.invalidateQueries({
          queryKey: queryKeys.generation.cost(projectId),
        });
        useGenerationStore.getState().completeGeneration();
      },
    );

    return () => {
      unlistenCell.then((fn) => fn());
      unlistenProgress.then((fn) => fn());
      unlistenComplete.then((fn) => fn());
    };
  }, [projectId]);
}
```

---

## 5. Cache Invalidation Strategy

| Event | Cache Invalidated |
|---|---|
| Single cell edit (user) | `grid.rows(projectId)` and `grid.cell(projectId, rowId, columnId)` |
| Batch cell edit (paste) | `grid.rows(projectId)` |
| Generation complete | `grid.project(projectId)` — everything |
| Column added/removed | `grid.columns(projectId)` and `grid.rows(projectId)` |
| Row added/removed | `grid.rows(projectId)` |
| Project settings changed | `project.detail(projectId)` |
| Cost data needed | `generation.cost(projectId)` — polled + invalidated on events |

**Invalidation cascade prevention:** Always cancel in-flight queries in `onMutate` before setting cache data, so the optimistic update isn't overwritten by a stale response.

---

## 6. Store Organization Best Practices

1. **Colocation by domain** — Each store file is self-contained with its types, state interface, and actions. Import stores in components, not the other way around.

2. **No server calls in Zustand** — Zustand actions never call `invoke()`. All Tauri IPC goes through React Query mutations/queries.

3. **Zustand actions are thin** — They only update local state. Business logic (saving, validating, transforming) lives in custom hooks that orchestrate both Zustand and React Query.

4. **Custom hooks as orchestration layer**:
   ```typescript
   // hooks/useCellEdit.ts — orchestrates Zustand + React Query
   export function useCellEdit(projectId: string) {
     const setActiveCell = useGridStore((s) => s.setActiveCell);
     const saveCell = useSaveCell(projectId);
     const activeCell = useGridStore((s) => s.activeCell);

     const editCell = useCallback(
       (rowId: string, columnId: string, value: unknown) => {
         saveCell.mutate({ rowId, columnId, value });
         setActiveCell({ rowId, columnId });
       },
       [saveCell, setActiveCell],
     );

     return { editCell, activeCell, isSaving: saveCell.isPending };
   }
   ```

5. **Use vanilla `createStore` for shared non-React contexts** — For Tauri commands running in Rust that need to read state, export a vanilla store with `createStore` from `zustand/vanilla`.

6. **Avoid prop drilling of cell data** — Use React Query's `useQuery` at the component level that needs the data. The query key ensures deduplication at the framework level.

---

## 7. Performance Patterns Summary

| Pattern | Where | Benefit |
|---|---|---|
| Selector subscriptions | Zustand hooks | Component only re-renders on selected slice change |
| `useShallow` | Multi-value selectors | Prevents re-render when object reference changes but values are equal |
| `subscribeWithSelector` | Outside-React subscriptions | Imperative updates without virtual DOM overhead |
| `staleTime: 30_000` | React Query | Avoids redundant fetches on component remount |
| Optimistic updates | Mutations with `onMutate` | Instant UI feedback, no loading spinners |
| Debounced saves | Cell edits | Prevents IPC flood on rapid typing |
| Event-driven invalidation | Tauri `listen` | No polling needed for generation progress |
| `useIsMutating` | Global progress | Tracks active mutations across components |

---

## 8. Data Flow Diagram

```
┌─────────────────────────────────────────────────────────────┐
│                        React Component                       │
│  ┌──────────────────────────────────────────────────────┐   │
│  │  useGridStore(select activeCell)                     │   │
│  │  useGridRows(projectId)                              │   │
│  │  useSaveCell(projectId)                              │   │
│  └──────────┬───────────────────────────────────────────┘   │
└─────────────┼───────────────────────────────────────────────┘
              │
    ┌─────────┴────────────┐
    │                      │
    ▼                      ▼
┌──────────┐      ┌──────────────┐
│ Zustand  │      │  React Query │
│ Stores   │      │  Cache       │
│ (sync)   │      │  (async)     │
└────┬─────┘      └──────┬───────┘
     │                    │
     │                    ▼
     │           ┌────────────────┐
     │           │  Tauri IPC     │
     │           │  (invoke)      │
     │           └────────┬───────┘
     │                    │
     │                    ▼
     │           ┌────────────────┐
     │           │  Rust Backend  │
     │           │  (libSQL)      │
     │           └────────┬───────┘
     │                    │
     │                    ▼
     │           ┌────────────────┐
     │           │  Tauri Events  │
     │           │  (listen)      │
     │           └────────┬───────┘
     │                    │
     └──────────┬─────────┘
                ▼
     ┌─────────────────────┐
     │  Generation Store   │
     │  (real-time status) │
     └─────────────────────┘
```

---

## 9. Testing Strategy

- **Zustand stores:** Unit test actions directly by calling `getState()` / `setState()` — no React needed.
- **React Query hooks:** Test with `QueryClientProvider` wrapping + `msw` for Tauri IPC mocking.
- **Integration:** Test the orchestration hooks (e.g., `useCellEdit`) with both stores and query client in a test wrapper.

---

## 10. References

- [Zustand Docs](https://zustand.docs.pmnd.rs/)
- [Zustand GitHub](https://github.com/pmndrs/zustand) — immer middleware, devtools, slices pattern
- [TanStack Query Docs — Optimistic Updates](https://tanstack.com/query/latest/docs/framework/react/guides/optimistic-updates)
- [TanStack Query Docs — Mutations](https://tanstack.com/query/latest/docs/framework/react/guides/mutations)
- [TanStack Query Docs — Queries](https://tanstack.com/query/latest/docs/framework/react/guides/queries)
- [Tauri 2.0 Events API](https://v2.tauri.app/reference/javascript/api/event/)
- TkDodo's blog: [Concurrent Optimistic Updates in React Query](https://tkdodo.eu/blog/concurrent-optimistic-updates-in-react-query)
