// ============================================================================
// Hagrid Grid — Zustand + React Query State Management
// ============================================================================
// This module provides the complete state management layer for the Hagrid
// grid application. It implements a hybrid approach:
//   - Zustand stores for UI/presentation state (sync, instant)
//   - React Query for server/database state (async, cached)
//
// Architecture:
//   useGridStore         → cell selection, column visibility, filter/sort state
//   useUIStore           → sidebar, theme, panels, modals
//   useGenerationStore   → LLM generation progress, cost tracking, cell statuses
//   React Query hooks    → grid data fetching, mutations, optimistic updates
//   Generation events    → Tauri event listeners → Zustand + RQ cache updates
//
// Dependencies:
//   zustand ^5.x
//   @tanstack/react-query ^5.x
//   @tauri-apps/api ^2.x
//   immer ^10.x
// ============================================================================

import { create } from 'zustand';
import { immer } from 'zustand/middleware/immer';
import { devtools, subscribeWithSelector, persist } from 'zustand/middleware';
import { useShallow } from 'zustand/react/shallow';
import {
  useQuery,
  useMutation,
  useQueryClient,
  useIsMutating,
  type UseQueryResult,
  type UseMutationResult,
} from '@tanstack/react-query';
import { invoke } from '@tauri-apps/api/core';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';
import { useEffect, useRef, useCallback } from 'react';

// ============================================================================
// SECTION 1: Types
// ============================================================================

// --- Grid Types ---

export interface CellPosition {
  rowId: string;
  columnId: string;
}

export interface Column {
  id: string;
  name: string;
  field: string;
  type: 'text' | 'number' | 'select' | 'generated';
  width?: number;
  isGenerated?: boolean;
  prompt?: string;
  validation?: {
    required?: boolean;
    min?: number;
    max?: number;
    pattern?: string;
    options?: string[];
  };
}

export interface Row {
  id: string;
  index: number;
  values: Record<string, unknown>;
  status: 'pending' | 'complete' | 'error';
  createdAt?: number;
  updatedAt?: number;
}

export interface CellValue {
  value: unknown;
  status: 'empty' | 'synced' | 'dirty' | 'generating' | 'error';
  syncedAt?: number;
  error?: string;
  tokenCount?: number;
  costUsd?: number;
}

export interface FilterState {
  columnId: string;
  operator: 'contains' | 'equals' | 'startsWith' | 'gt' | 'lt' | 'isEmpty' | 'isNotEmpty';
  value: string;
}

export interface SortState {
  columnId: string;
  direction: 'asc' | 'desc';
}

// --- Generation Types ---

export interface CellGenerationStatus {
  status: 'pending' | 'generating' | 'done' | 'error';
  tokenCount?: number;
  costUsd?: number;
  startedAt?: number;
  completedAt?: number;
  error?: string;
}

export interface GenerationProgress {
  totalCells: number;
  completedCells: number;
  failedCells: number;
  totalTokensUsed: number;
  totalCostUsd: number;
  estimatedTimeRemainingMs: number;
  startTime: number;
}

export interface GenerationHistoryEntry {
  id: string;
  prompt: string;
  model: string;
  startedAt: number;
  completedAt: number | null;
  cellsAffected: number;
  totalTokens: number;
  totalCost: number;
  status: 'running' | 'completed' | 'failed' | 'cancelled';
}

// --- UI Types ---

export type Theme = 'light' | 'dark' | 'system';

export type PanelId = 'sidebar' | 'generation-panel' | 'cell-editor' | 'history-panel' | 'project-settings';

export interface PanelState {
  isOpen: boolean;
  size: number;
  position: 'left' | 'right' | 'bottom';
}

export interface Toast {
  id: string;
  message: string;
  type: 'info' | 'error' | 'success' | 'warning';
  duration?: number;
}

// --- Tauri Event Payloads ---

interface CellUpdateEvent {
  row_id: string;
  column_id: string;
  value: unknown;
  status: 'generating' | 'done' | 'error';
  token_count?: number;
  cost_usd?: number;
  error?: string;
}

interface ProgressEvent {
  total_cells: number;
  completed_cells: number;
  failed_cells: number;
  total_tokens: number;
  total_cost: number;
  estimated_time_remaining_ms: number;
}

interface GenerationCompleteEvent {
  generation_id: string;
  total_cells: number;
  total_tokens: number;
  total_cost: number;
  duration_ms: number;
}

// ============================================================================
// SECTION 2: React Query Client Setup & Query Keys
// ============================================================================

// Query keys follow a hierarchical structure for precise invalidation.
// Pattern: ['domain', 'entity', id, 'subresource', ...]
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

// ============================================================================
// SECTION 3: Zustand Stores
// ============================================================================

// --------------------------------------------------------------------------
// 3A. Grid Store — Selection, visibility, filters, sorts, layout
// --------------------------------------------------------------------------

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

  // Row expansion
  expandedRowIds: Set<string>;

  // Actions
  setActiveCell: (pos: CellPosition | null) => void;
  toggleCellSelection: (pos: CellPosition) => void;
  selectCellRange: (from: CellPosition, to: CellPosition) => void;
  clearSelection: () => void;
  isCellSelected: (rowId: string, columnId: string) => boolean;
  setColumnWidth: (columnId: string, width: number) => void;
  toggleColumnVisibility: (columnId: string) => void;
  setColumnOrder: (order: string[]) => void;
  addFilter: (filter: FilterState) => void;
  removeFilter: (columnId: string) => void;
  updateFilter: (columnId: string, filter: Partial<FilterState>) => void;
  clearFilters: () => void;
  setSort: (sort: SortState) => void;
  clearSorts: () => void;
  toggleRowExpansion: (rowId: string) => void;
  selectRow: (rowId: string, additive?: boolean) => void;
  setScrollPosition: (pos: { top: number; left: number }) => void;
  resetGridState: () => void;
}

const initialGridState = {
  selectedCells: [],
  selectedRowIds: new Set<string>(),
  activeCell: null,
  columnOrder: [],
  hiddenColumnIds: new Set<string>(),
  columnWidths: {} as Record<string, number>,
  pinnedColumns: { left: [] as string[], right: [] as string[] },
  filters: [] as FilterState[],
  sorts: [] as SortState[],
  scrollPosition: { top: 0, left: 0 },
  expandedRowIds: new Set<string>(),
};

/**
 * useGridStore — manages UI-only grid state.
 *
 * Performance notes:
 * - Always use selectors to subscribe only to the slice you need.
 * - For multiple values, use `useShallow` to prevent unnecessary re-renders.
 * - `Set` is used for selection IDs for O(1) membership checks.
 */
export const useGridStore = create<GridState>()(
  devtools(
    subscribeWithSelector(
      immer((set) => ({
        ...initialGridState,

        setActiveCell: (pos) =>
          set((state) => {
            state.activeCell = pos;
            if (pos) {
              // When setting active cell, also ensure it's in selection
              const exists = state.selectedCells.some(
                (c) => c.rowId === pos.rowId && c.columnId === pos.columnId,
              );
              if (!exists) {
                state.selectedCells = [pos];
              }
            }
          }),

        toggleCellSelection: (pos) =>
          set((state) => {
            const idx = state.selectedCells.findIndex(
              (c) => c.rowId === pos.rowId && c.columnId === pos.columnId,
            );
            if (idx >= 0) {
              state.selectedCells.splice(idx, 1);
            } else {
              state.selectedCells.push(pos);
            }
          }),

        selectCellRange: (from, to) =>
          set((state) => {
            // For simplicity, select all cells between from and to
            // In practice, this would depend on the grid layout (row-major)
            state.selectedCells = [from, to];
            // A more complete implementation would calculate the rectangular
            // range between the two positions
          }),

        clearSelection: () =>
          set((state) => {
            state.selectedCells = [];
            state.activeCell = null;
          }),

        isCellSelected: (rowId, columnId) => {
          // This is a read-only computed value — used via getState()
          return useGridStore
            .getState()
            .selectedCells.some(
              (c) => c.rowId === rowId && c.columnId === columnId,
            );
        },

        setColumnWidth: (columnId, width) =>
          set((state) => {
            state.columnWidths[columnId] = width;
          }),

        toggleColumnVisibility: (columnId) =>
          set((state) => {
            if (state.hiddenColumnIds.has(columnId)) {
              state.hiddenColumnIds.delete(columnId);
            } else {
              state.hiddenColumnIds.add(columnId);
            }
          }),

        setColumnOrder: (order) =>
          set((state) => {
            state.columnOrder = order;
          }),

        addFilter: (filter) =>
          set((state) => {
            // Replace existing filter for same column
            const idx = state.filters.findIndex(
              (f) => f.columnId === filter.columnId,
            );
            if (idx >= 0) {
              state.filters[idx] = filter;
            } else {
              state.filters.push(filter);
            }
          }),

        removeFilter: (columnId) =>
          set((state) => {
            state.filters = state.filters.filter(
              (f) => f.columnId !== columnId,
            );
          }),

        updateFilter: (columnId, updates) =>
          set((state) => {
            const filter = state.filters.find(
              (f) => f.columnId === columnId,
            );
            if (filter) {
              Object.assign(filter, updates);
            }
          }),

        clearFilters: () =>
          set((state) => {
            state.filters = [];
          }),

        setSort: (sort) =>
          set((state) => {
            // Replace existing sort for same column
            const idx = state.sorts.findIndex(
              (s) => s.columnId === sort.columnId,
            );
            if (idx >= 0) {
              state.sorts[idx] = sort;
            } else {
              // Add sort, keep only one active sort by default
              state.sorts = [sort];
            }
          }),

        clearSorts: () =>
          set((state) => {
            state.sorts = [];
          }),

        toggleRowExpansion: (rowId) =>
          set((state) => {
            if (state.expandedRowIds.has(rowId)) {
              state.expandedRowIds.delete(rowId);
            } else {
              state.expandedRowIds.add(rowId);
            }
          }),

        selectRow: (rowId, additive = false) =>
          set((state) => {
            if (additive) {
              if (state.selectedRowIds.has(rowId)) {
                state.selectedRowIds.delete(rowId);
              } else {
                state.selectedRowIds.add(rowId);
              }
            } else {
              state.selectedRowIds = new Set([rowId]);
            }
          }),

        setScrollPosition: (pos) =>
          set((state) => {
            state.scrollPosition = pos;
          }),

        resetGridState: () =>
          set((state) => {
            Object.assign(state, initialGridState);
          }),
      })),
    ),
    { name: 'grid-store' },
  ),
);

// --------------------------------------------------------------------------
// 3B. UI Store — Theme, panels, modals, toasts
// --------------------------------------------------------------------------

interface UIState {
  theme: Theme;
  panels: Record<PanelId, PanelState>;
  activeModal: string | null;
  modalData: unknown;
  toasts: Toast[];
  sidebarView: 'columns' | 'data' | 'settings';

  // Actions
  setTheme: (theme: Theme) => void;
  togglePanel: (panelId: PanelId) => void;
  openPanel: (panelId: PanelId) => void;
  closePanel: (panelId: PanelId) => void;
  resizePanel: (panelId: PanelId, size: number) => void;
  showModal: (modalId: string, data?: unknown) => void;
  closeModal: () => void;
  addToast: (toast: Omit<Toast, 'id'>) => void;
  dismissToast: (id: string) => void;
  setSidebarView: (view: 'columns' | 'data' | 'settings') => void;
}

const defaultPanels: Record<PanelId, PanelState> = {
  sidebar: { isOpen: true, size: 280, position: 'left' },
  'generation-panel': { isOpen: false, size: 400, position: 'right' },
  'cell-editor': { isOpen: false, size: 350, position: 'right' },
  'history-panel': { isOpen: false, size: 300, position: 'bottom' },
  'project-settings': { isOpen: false, size: 500, position: 'right' },
};

let toastCounter = 0;

/**
 * useUIStore — manages presentation and UI layout state.
 * Persisted across sessions using localStorage.
 */
export const useUIStore = create<UIState>()(
  devtools(
    persist(
      immer((set) => ({
        theme: 'system' as Theme,
        panels: { ...defaultPanels },
        activeModal: null,
        modalData: null,
        toasts: [],
        sidebarView: 'columns' as const,

        setTheme: (theme) =>
          set((state) => {
            state.theme = theme;
          }),

        togglePanel: (panelId) =>
          set((state) => {
            const panel = state.panels[panelId];
            if (panel) {
              panel.isOpen = !panel.isOpen;
            }
          }),

        openPanel: (panelId) =>
          set((state) => {
            const panel = state.panels[panelId];
            if (panel) {
              panel.isOpen = true;
            }
          }),

        closePanel: (panelId) =>
          set((state) => {
            const panel = state.panels[panelId];
            if (panel) {
              panel.isOpen = false;
            }
          }),

        resizePanel: (panelId, size) =>
          set((state) => {
            const panel = state.panels[panelId];
            if (panel) {
              panel.size = Math.max(100, Math.min(1200, size));
            }
          }),

        showModal: (modalId, data = null) =>
          set((state) => {
            state.activeModal = modalId;
            state.modalData = data;
          }),

        closeModal: () =>
          set((state) => {
            state.activeModal = null;
            state.modalData = null;
          }),

        addToast: (toast) =>
          set((state) => {
            const id = `toast-${++toastCounter}`;
            state.toasts.push({ ...toast, id });
            // Auto-dismiss after 5s by default
            setTimeout(() => {
              useUIStore.getState().dismissToast(id);
            }, toast.duration ?? 5000);
          }),

        dismissToast: (id) =>
          set((state) => {
            state.toasts = state.toasts.filter((t) => t.id !== id);
          }),

        setSidebarView: (view) =>
          set((state) => {
            state.sidebarView = view;
          }),
      })),
      {
        name: 'hagrid-ui-store',
        // Only persist theme and panel state — not transient toast/modal
        partialize: (state) => ({
          theme: state.theme,
          panels: state.panels,
          sidebarView: state.sidebarView,
        }),
      },
    ),
    { name: 'ui-store' },
  ),
);

// --------------------------------------------------------------------------
// 3C. Generation Store — Real-time generation progress & cell statuses
// --------------------------------------------------------------------------

interface GenerationState {
  isActive: boolean;
  activeGenerationId: string | null;
  activePrompt: string | null;
  activeModel: string | null;
  cellsBeingGenerated: Map<string, CellGenerationStatus>; // key = `${rowId}:${columnId}`
  progress: GenerationProgress | null;
  history: GenerationHistoryEntry[];

  // Actions
  startGeneration: (
    generationId: string,
    prompt: string,
    model: string,
    cells: CellPosition[],
  ) => void;
  updateCellStatus: (
    rowId: string,
    columnId: string,
    update: Partial<CellGenerationStatus>,
  ) => void;
  updateProgress: (update: Partial<GenerationProgress>) => void;
  completeGeneration: (result?: {
    totalTokens: number;
    totalCost: number;
    durationMs: number;
  }) => void;
  failGeneration: (error: string) => void;
  cancelGeneration: () => void;
  addHistoryEntry: (entry: GenerationHistoryEntry) => void;
  reset: () => void;
}

const initialGenerationState = {
  isActive: false,
  activeGenerationId: null,
  activePrompt: null,
  activeModel: null,
  cellsBeingGenerated: new Map<string, CellGenerationStatus>(),
  progress: null,
  history: [] as GenerationHistoryEntry[],
};

/**
 * useGenerationStore — tracks LLM generation progress in real-time.
 * Updated by Tauri events (not by React Query mutations).
 * This is ephemeral state — not persisted across sessions.
 */
export const useGenerationStore = create<GenerationState>()(
  devtools(
    immer((set, get) => ({
      ...initialGenerationState,

      startGeneration: (generationId, prompt, model, cells) =>
        set((state) => {
          state.isActive = true;
          state.activeGenerationId = generationId;
          state.activePrompt = prompt;
          state.activeModel = model;
          state.cellsBeingGenerated = new Map(
            cells.map((c) => [
              `${c.rowId}:${c.columnId}`,
              {
                status: 'pending',
                startedAt: Date.now(),
              },
            ]),
          );
          state.progress = {
            totalCells: cells.length,
            completedCells: 0,
            failedCells: 0,
            totalTokensUsed: 0,
            totalCostUsd: 0,
            estimatedTimeRemainingMs: 0,
            startTime: Date.now(),
          };
        }),

      updateCellStatus: (rowId, columnId, update) =>
        set((state) => {
          const key = `${rowId}:${columnId}`;
          const existing = state.cellsBeingGenerated.get(key);
          if (existing) {
            Object.assign(existing, update, {
              completedAt:
                update.status === 'done' || update.status === 'error'
                  ? Date.now()
                  : existing.completedAt,
            });
          } else {
            state.cellsBeingGenerated.set(key, {
              status: update.status ?? 'generating',
              ...update,
              startedAt: update.startedAt ?? Date.now(),
            });
          }
        }),

      updateProgress: (update) =>
        set((state) => {
          if (state.progress) {
            Object.assign(state.progress, update);
          }
        }),

      completeGeneration: (result) =>
        set((state) => {
          state.isActive = false;
          // Add to history
          if (state.activeGenerationId && state.activePrompt) {
            const entry: GenerationHistoryEntry = {
              id: state.activeGenerationId,
              prompt: state.activePrompt,
              model: state.activeModel ?? 'unknown',
              startedAt: state.progress?.startTime ?? Date.now(),
              completedAt: Date.now(),
              cellsAffected: state.progress?.totalCells ?? 0,
              totalTokens: result?.totalTokens ?? state.progress?.totalTokensUsed ?? 0,
              totalCost: result?.totalCost ?? state.progress?.totalCostUsd ?? 0,
              status: 'completed',
            };
            state.history.push(entry);
          }
          // Keep cellsBeingGenerated for visual feedback, but mark all as inactive
          state.cellsBeingGenerated.forEach((cell, key) => {
            if (cell.status === 'generating' || cell.status === 'pending') {
              state.cellsBeingGenerated.set(key, {
                ...cell,
                status: 'done',
                completedAt: Date.now(),
              });
            }
          });
        }),

      failGeneration: (error) =>
        set((state) => {
          state.isActive = false;
          // Mark all pending/generating cells as error
          state.cellsBeingGenerated.forEach((cell, key) => {
            if (cell.status === 'generating' || cell.status === 'pending') {
              state.cellsBeingGenerated.set(key, {
                ...cell,
                status: 'error',
                error,
                completedAt: Date.now(),
              });
            }
          });
          if (state.activeGenerationId && state.activePrompt) {
            state.history.push({
              id: state.activeGenerationId,
              prompt: state.activePrompt,
              model: state.activeModel ?? 'unknown',
              startedAt: state.progress?.startTime ?? Date.now(),
              completedAt: Date.now(),
              cellsAffected: state.progress?.totalCells ?? 0,
              totalTokens: state.progress?.totalTokensUsed ?? 0,
              totalCost: state.progress?.totalCostUsd ?? 0,
              status: 'failed',
            });
          }
        }),

      cancelGeneration: () =>
        set((state) => {
          state.isActive = false;
          if (state.activeGenerationId && state.activePrompt) {
            state.history.push({
              id: state.activeGenerationId,
              prompt: state.activePrompt,
              model: state.activeModel ?? 'unknown',
              startedAt: state.progress?.startTime ?? Date.now(),
              completedAt: Date.now(),
              cellsAffected: state.cellsBeingGenerated.size,
              totalTokens: state.progress?.totalTokensUsed ?? 0,
              totalCost: state.progress?.totalCostUsd ?? 0,
              status: 'cancelled',
            });
          }
        }),

      addHistoryEntry: (entry) =>
        set((state) => {
          state.history.push(entry);
        }),

      reset: () =>
        set((state) => {
          Object.assign(state, initialGenerationState);
        }),
    })),
    { name: 'generation-store' },
  ),
);

// ============================================================================
// SECTION 4: React Query Hooks
// ============================================================================

// --------------------------------------------------------------------------
// 4A. useGridData — Fetch columns for a project
// --------------------------------------------------------------------------

/**
 * Fetches column definitions for a project's grid.
 * Columns change infrequently, so staleTime is set to 60s.
 */
export function useGridColumns(
  projectId: string,
): UseQueryResult<Column[], Error> {
  return useQuery({
    queryKey: queryKeys.grid.columns(projectId),
    queryFn: () => invoke<Column[]>('get_grid_columns', { projectId }),
    staleTime: 60_000,
    enabled: !!projectId,
  });
}

// --------------------------------------------------------------------------
// 4B. useGridRows — Fetch all rows for a project
// --------------------------------------------------------------------------

/**
 * Fetches all rows for a project's grid.
 * This is the primary data source for the grid body.
 * Rows contain their cell values in the `values` map.
 */
export function useGridRows(
  projectId: string,
  options?: { enabled?: boolean },
): UseQueryResult<Row[], Error> {
  return useQuery({
    queryKey: queryKeys.grid.rows(projectId),
    queryFn: () => invoke<Row[]>('get_grid_rows', { projectId }),
    staleTime: 30_000,
    enabled: options?.enabled ?? !!projectId,
  });
}

// --------------------------------------------------------------------------
// 4C. useCellValue — Fetch a single cell's value
// --------------------------------------------------------------------------

/**
 * Fetches an individual cell value.
 * Useful for the cell editor / detail view when a cell is selected.
 * Only enabled when both rowId and columnId are provided.
 */
export function useCellValue(
  projectId: string,
  rowId: string | null,
  columnId: string | null,
): UseQueryResult<CellValue, Error> {
  return useQuery({
    queryKey: queryKeys.grid.cell(projectId, rowId ?? '', columnId ?? ''),
    queryFn: () =>
      invoke<CellValue>('get_cell_value', {
        projectId,
        rowId,
        columnId,
      }),
    enabled: !!projectId && !!rowId && !!columnId,
  });
}

// --------------------------------------------------------------------------
// 4D. useSaveCell — Mutation for saving a single cell value
// --------------------------------------------------------------------------

interface SaveCellInput {
  rowId: string;
  columnId: string;
  value: unknown;
}

/**
 * Saves a single cell value to the database.
 * Features:
 *   - Optimistic update: the cache is updated immediately
 *   - Rollback on error: previous value is restored
 *   - Debounce-friendly: call this hook's mutate from a debounced handler
 */
export function useSaveCell(
  projectId: string,
): UseMutationResult<unknown, Error, SaveCellInput> & { save: (input: SaveCellInput) => void } {
  const queryClient = useQueryClient();

  const mutation = useMutation({
    mutationFn: (input: SaveCellInput) =>
      invoke('set_cell_value', {
        projectId,
        rowId: input.rowId,
        columnId: input.columnId,
        value: input.value,
      }),

    // Optimistic update
    onMutate: async (input) => {
      // Cancel any in-flight refetches for the affected data
      await queryClient.cancelQueries({
        queryKey: queryKeys.grid.cell(projectId, input.rowId, input.columnId),
      });
      await queryClient.cancelQueries({
        queryKey: queryKeys.grid.rows(projectId),
      });

      // Snapshot previous values for rollback
      const previousCell = queryClient.getQueryData(
        queryKeys.grid.cell(projectId, input.rowId, input.columnId),
      );
      const previousRows = queryClient.getQueryData<Row[]>(
        queryKeys.grid.rows(projectId),
      );

      // Optimistically update the cell cache
      queryClient.setQueryData<CellValue>(
        queryKeys.grid.cell(projectId, input.rowId, input.columnId),
        (old) => ({
          value: input.value,
          status: 'dirty',
          syncedAt: Date.now(),
          ...(old ? { tokenCount: old.tokenCount, costUsd: old.costUsd } : {}),
        }),
      );

      // Optimistically update the row in the rows cache
      queryClient.setQueryData<Row[]>(
        queryKeys.grid.rows(projectId),
        (old) => {
          if (!old) return old;
          return old.map((row) => {
            if (row.id !== input.rowId) return row;
            return {
              ...row,
              values: { ...row.values, [input.columnId]: input.value },
              updatedAt: Date.now(),
            };
          });
        },
      );

      return { previousCell, previousRows };
    },

    // On error, roll back to the snapshot
    onError: (_err, input, context) => {
      if (context?.previousCell !== undefined) {
        queryClient.setQueryData(
          queryKeys.grid.cell(projectId, input.rowId, input.columnId),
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

    // Always refetch to sync with server truth
    onSettled: (_data, _error, input) => {
      queryClient.invalidateQueries({
        queryKey: queryKeys.grid.cell(projectId, input.rowId, input.columnId),
      });
      queryClient.invalidateQueries({
        queryKey: queryKeys.grid.rows(projectId),
      });
    },
  });

  return {
    ...mutation,
    save: mutation.mutate,
  };
}

// --------------------------------------------------------------------------
// 4E. useDebouncedSaveCell — Debounced version for inline editing
// --------------------------------------------------------------------------

/**
 * Debounced save mutation for inline cell editing.
 * Accumulates rapid edits and sends the latest value after `delay` ms.
 * Prevents flooding the Tauri IPC channel during fast typing.
 */
export function useDebouncedSaveCell(projectId: string, delay = 300) {
  const saveMutation = useSaveCell(projectId);
  const timerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  const latestRef = useRef<SaveCellInput | null>(null);

  const debouncedSave = useCallback(
    (input: SaveCellInput) => {
      latestRef.current = input;

      if (timerRef.current) {
        clearTimeout(timerRef.current);
      }

      timerRef.current = setTimeout(() => {
        if (latestRef.current) {
          saveMutation.mutate(latestRef.current);
          latestRef.current = null;
        }
      }, delay);
    },
    [saveMutation, delay],
  );

  // Cleanup on unmount
  useEffect(() => {
    return () => {
      if (timerRef.current) {
        clearTimeout(timerRef.current);
        // Flush the last pending save
        if (latestRef.current) {
          saveMutation.mutate(latestRef.current);
        }
      }
    };
  }, [saveMutation]);

  return { ...saveMutation, debouncedSave };
}

// --------------------------------------------------------------------------
// 4F. useBatchSaveCells — Mutation for batch saving multiple cells
// --------------------------------------------------------------------------

interface BatchSaveCellInput {
  rowId: string;
  columnId: string;
  value: unknown;
}

/**
 * Batch saves multiple cells at once.
 * Used for paste operations, undo/redo, and bulk edits.
 */
export function useBatchSaveCells(
  projectId: string,
): UseMutationResult<unknown, Error, BatchSaveCellInput[]> {
  const queryClient = useQueryClient();

  return useMutation({
    mutationFn: (cells: BatchSaveCellInput[]) =>
      invoke('batch_set_cell_values', { projectId, cells }),

    onMutate: async (cells) => {
      await queryClient.cancelQueries({
        queryKey: queryKeys.grid.rows(projectId),
      });

      const previousRows = queryClient.getQueryData<Row[]>(
        queryKeys.grid.rows(projectId),
      );

      // Build update map for O(1) lookups
      const updateMap = new Map<string, unknown>();
      cells.forEach((c) => updateMap.set(`${c.rowId}:${c.columnId}`, c.value));

      queryClient.setQueryData<Row[]>(
        queryKeys.grid.rows(projectId),
        (old) => {
          if (!old) return old;
          return old.map((row) => {
            const newValues = { ...row.values };
            let changed = false;
            cells.forEach((c) => {
              if (c.rowId === row.id) {
                newValues[c.columnId] = c.value;
                changed = true;
              }
            });
            return changed ? { ...row, values: newValues, updatedAt: Date.now() } : row;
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

// --------------------------------------------------------------------------
// 4G. useGenerateCells — Mutation to trigger LLM generation
// --------------------------------------------------------------------------

interface GenerateCellsInput {
  projectId: string;
  prompt: string;
  cells: Array<{ rowId: string; columnId: string }>;
  model?: string;
}

/**
 * Triggers an LLM generation for selected cells.
 * The mutation only starts the generation — progress is tracked
 * via Tauri events (see useGenerationEvents).
 *
 * On success, all grid data for the project is invalidated.
 */
export function useGenerateCells() {
  const queryClient = useQueryClient();

  return useMutation({
    mutationKey: ['generate-cells'],
    mutationFn: (input: GenerateCellsInput) =>
      invoke('generate_cells', {
        projectId: input.projectId,
        prompt: input.prompt,
        cells: input.cells,
        model: input.model ?? 'gpt-4o',
      }),

    onSuccess: (_data, input) => {
      // Invalidate everything for this project — many cells may have changed
      queryClient.invalidateQueries({
        queryKey: queryKeys.grid.project(input.projectId),
      });
      queryClient.invalidateQueries({
        queryKey: queryKeys.generation.history(input.projectId),
      });
      queryClient.invalidateQueries({
        queryKey: queryKeys.generation.cost(input.projectId),
      });
    },

    onError: (_err, input) => {
      // On error, still invalidate to ensure UI is consistent
      queryClient.invalidateQueries({
        queryKey: queryKeys.grid.project(input.projectId),
      });
    },
  });
}

// --------------------------------------------------------------------------
// 4H. useGenerationCost — Polling-based cost tracking
// --------------------------------------------------------------------------

interface CostData {
  totalCost: number;
  totalTokens: number;
  isActive: boolean;
}

/**
 * Tracks generation cost via polling.
 * Polls every 5 seconds while generation is active, stops polling when idle.
 * Also invalidated on generation:complete events.
 */
export function useGenerationCost(
  projectId: string,
): UseQueryResult<CostData, Error> {
  const isActive = useGenerationStore((s) => s.isActive);

  return useQuery({
    queryKey: queryKeys.generation.cost(projectId),
    queryFn: () => invoke<CostData>('get_generation_cost', { projectId }),
    refetchInterval: isActive ? 5000 : false,
    enabled: !!projectId,
  });
}

// --------------------------------------------------------------------------
// 4I. useIsGenerating — Global generation activity indicator
// --------------------------------------------------------------------------

/**
 * Returns true if any generation mutation is currently in flight.
 * Useful for showing a global progress indicator.
 */
export function useIsGenerating(): boolean {
  const count = useIsMutating({ mutationKey: ['generate-cells'] });
  return count > 0;
}

// ============================================================================
// SECTION 5: Generation Event Integration
// ============================================================================

/**
 * useGenerationEvents — Sets up Tauri event listeners for generation progress.
 *
 * This hook bridges the gap between:
 *   1. Tauri IPC events (real-time updates from Rust backend)
 *   2. Zustand generation store (progress indicators, cell statuses)
 *   3. React Query cache (optimistic value updates during generation)
 *
 * Call this once at the app root or grid page level.
 */
export function useGenerationEvents(projectId: string): void {
  const updateCellStatus = useGenerationStore((s) => s.updateCellStatus);
  const updateProgress = useGenerationStore((s) => s.updateProgress);
  const queryClient = useQueryClient();

  useEffect(() => {
    if (!projectId) return;

    const unlisteners: Promise<UnlistenFn>[] = [];

    // Listen for individual cell updates
    unlisteners.push(
      listen<CellUpdateEvent>('generation:cell-update', (event) => {
        const { row_id, column_id, value, status, token_count, cost_usd, error } =
          event.payload;

        // Update Zustand for UI cell status indicators
        updateCellStatus(row_id, column_id, {
          status,
          tokenCount: token_count,
          costUsd: cost_usd,
          error,
        });

        // If the cell has a new value, optimistically update React Query cache
        if (value !== undefined) {
          queryClient.setQueryData<CellValue>(
            queryKeys.grid.cell(projectId, row_id, column_id),
            {
              value,
              status: status === 'done' ? 'synced' : 'generating',
              syncedAt: Date.now(),
              tokenCount: token_count,
              costUsd: cost_usd,
            },
          );

          // Also update the value in the rows cache
          queryClient.setQueryData<Row[]>(
            queryKeys.grid.rows(projectId),
            (old) => {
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

        // Invalidate cost tracking
        queryClient.invalidateQueries({
          queryKey: queryKeys.generation.cost(projectId),
        });
      }),
    );

    // Listen for overall progress updates
    unlisteners.push(
      listen<ProgressEvent>('generation:progress', (event) => {
        updateProgress({
          totalCells: event.payload.total_cells,
          completedCells: event.payload.completed_cells,
          failedCells: event.payload.failed_cells,
          totalTokensUsed: event.payload.total_tokens,
          totalCostUsd: event.payload.total_cost,
          estimatedTimeRemainingMs: event.payload.estimated_time_remaining_ms,
        });
      }),
    );

    // Listen for generation completion
    unlisteners.push(
      listen<GenerationCompleteEvent>('generation:complete', (event) => {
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

        // Mark generation as complete in the store
        useGenerationStore.getState().completeGeneration({
          totalTokens: event.payload.total_tokens,
          totalCost: event.payload.total_cost,
          durationMs: event.payload.duration_ms,
        });
      }),
    );

    return () => {
      unlisteners.forEach(async (p) => {
        const unlisten = await p;
        unlisten();
      });
    };
  }, [projectId, updateCellStatus, updateProgress, queryClient]);
}

// ============================================================================
// SECTION 6: Orchestration Hook — Cell Editing
// ============================================================================

/**
 * useCellEdit — Orchestrates Zustand + React Query for cell editing.
 *
 * This is the primary hook used by cell editors in the grid.
 * It combines:
 *   - Selection state from Zustand (useGridStore)
 *   - Save mutation from React Query (useSaveCell)
 *   - Debounced saving for inline edits
 *
 * Usage:
 *   const { editCell, activeCell, isSaving } = useCellEdit(projectId);
 *   editCell('row-1', 'col-name', 'new value');
 */
export function useCellEdit(projectId: string) {
  const setActiveCell = useGridStore((s) => s.setActiveCell);
  const activeCell = useGridStore((s) => s.activeCell);
  const { debouncedSave, ...saveMutation } = useDebouncedSaveCell(projectId);

  const editCell = useCallback(
    (rowId: string, columnId: string, value: unknown) => {
      setActiveCell({ rowId, columnId });
      debouncedSave({ rowId, columnId, value });
    },
    [setActiveCell, debouncedSave],
  );

  const saveImmediately = useCallback(
    (rowId: string, columnId: string, value: unknown) => {
      setActiveCell({ rowId, columnId });
      saveMutation.mutate({ rowId, columnId, value });
    },
    [setActiveCell, saveMutation],
  );

  return {
    editCell,
    saveImmediately,
    activeCell,
    isSaving: saveMutation.isPending,
    lastError: saveMutation.error,
  };
}

// ============================================================================
// SECTION 7: Selector Helpers (for convenient component usage)
// ============================================================================

/**
 * Pre-built selectors for common grid store slices.
 * Use these to avoid inline selector creation and ensure consistent
 * shallow comparison behavior.
 */

/** Returns the set of selected cell positions */
export const useSelectedCells = () =>
  useGridStore(useShallow((s) => ({
    cells: s.selectedCells,
    count: s.selectedCells.length,
  })));

/** Returns the currently active cell position */
export const useActiveCell = () => useGridStore((s) => s.activeCell);

/** Returns all filter state */
export const useFilters = () =>
  useGridStore(useShallow((s) => ({
    filters: s.filters,
    hasFilters: s.filters.length > 0,
  })));

/** Returns all sort state */
export const useSorts = () =>
  useGridStore(useShallow((s) => ({
    sorts: s.sorts,
    hasSorts: s.sorts.length > 0,
  })));

/** Returns column layout state (order, widths, visibility) */
export const useColumnLayout = () =>
  useGridStore(
    useShallow((s) => ({
      order: s.columnOrder,
      widths: s.columnWidths,
      hidden: s.hiddenColumnIds,
      pinned: s.pinnedColumns,
    })),
  );

/** Returns sidebar state from UI store */
export const useSidebar = () =>
  useUIStore(
    useShallow((s) => ({
      isOpen: s.panels.sidebar.isOpen,
      size: s.panels.sidebar.size,
      view: s.sidebarView,
    })),
  );

// ============================================================================
// SECTION 8: Default Export — Convenience aggregate
// ============================================================================

const Store = {
  // Zustand stores
  useGridStore,
  useUIStore,
  useGenerationStore,

  // React Query hooks
  useGridColumns,
  useGridRows,
  useCellValue,
  useSaveCell,
  useDebouncedSaveCell,
  useBatchSaveCells,
  useGenerateCells,
  useGenerationCost,
  useIsGenerating,

  // Events & orchestration
  useGenerationEvents,
  useCellEdit,

  // Utilities
  queryKeys,
  useShallow,

  // Selector helpers
  useSelectedCells,
  useActiveCell,
  useFilters,
  useSorts,
  useColumnLayout,
  useSidebar,
};

export default Store;
