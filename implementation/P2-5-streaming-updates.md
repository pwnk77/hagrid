# P2-5: Streaming Cell Updates — Tauri Events → React setState → TanStack Re-render

> **Priority:** P2 · **Status:** Ready to Implement · **Date:** 2026-05-14
>
> Streaming cell updates deliver real-time LLM generation results to the grid UI as each cell completes. This guide covers the full pipeline: Rust-side event emission via `app_handle.emit()`, `CellUpdatePayload` struct definition, three emission strategies (PerCell/Batch/Adaptive), progress throttling, Tauri v2 event listening in TypeScript, Zustand store integration, TanStack Table targeted re-renders, streaming progress bars, and error handling with retry UI.

---

## Table of Contents

1. [Architecture Overview](#1-architecture-overview)
2. [CellUpdatePayload Struct](#2-cellupdatepayload-struct)
3. [Rust Side: Emission from BatchExecutor](#3-rust-side-emission-from-batchexecutor)
4. [Emission Strategies](#4-emission-strategies)
5. [Progress Throttling (150ms)](#5-progress-throttling-150ms)
6. [TypeScript Side: Tauri v2 Event Listener](#6-typescript-side-tauri-v2-event-listener)
7. [React Integration: Zustand Store](#7-react-integration-zustand-store)
8. [TanStack Table Targeted Re-render](#8-tanstack-table-targeted-re-render)
9. [Streaming Progress Bar Component](#9-streaming-progress-bar-component)
10. [Error Event Handling & Retry UI](#10-error-event-handling--retry-ui)
11. [End-to-End Flow](#11-end-to-end-flow)
12. [Performance: 1000+ Cell Updates](#12-performance-1000-cell-updates)
13. [Complete Code Summary](#13-complete-code-summary)
14. [Checklist](#14-checklist)

---

## 1. Architecture Overview

```
┌─────────────────────────────────────────────────────────────────────┐
│                        RUST (src-tauri)                              │
│                                                                      │
│  BatchExecutor                                                       │
│    └── run_execution()                                               │
│         ├── CellComplete → progress_tx.send(CellComplete)            │
│         └── forward_progress_to_tauri()                              │
│               └── app_handle.emit("cell_update", CellUpdatePayload)  │
│                                                                      │
│  EmissionStrategy                                                    │
│    ├── PerCell (immediate emit)                                      │
│    ├── Batch<N> (accumulate N, then emit)                            │
│    └── Adaptive (size + time threshold)                              │
│                                                                      │
│  ProgressThrottle (150ms minimum between progress events)            │
└──────────────────────────────┬──────────────────────────────────────┘
                               │ Tauri v2 IPC Event
                               ▼
┌─────────────────────────────────────────────────────────────────────┐
│                     TYPESCRIPT (src/)                                │
│                                                                      │
│  listen("cell_update", handler)  ── Tauri v2 Event API              │
│         │                                                            │
│         ▼                                                            │
│  useCellStreaming.ts (React hook)                                    │
│    ├── Zustand: gridStore.updateCell(payload)                        │
│    ├── Zustand: gridStore.updateProgress(progress)                   │
│    └── React Query: queryClient.invalidateQueries(["grid", id])      │
│                                                                      │
│  Zustand Store (gridStore)                                           │
│    ├── updateCell(rowIndex, columnId, partial)                       │
│    ├── streamingProgress: { taskId, completed, total, rate }         │
│    └── cellErrors: Map<key, { error, retryCount }>                   │
│                                                                      │
│  TanStack Table                                                      │
│    ├── table.options.meta?.updateData(rowIndex, columnId, value)     │
│    └── Virtual scrolling: only visible rows re-render                │
│                                                                      │
│  UI Components                                                       │
│    ├── StreamingProgressBar                                          │
│    ├── CellErrorIndicator + RetryButton                              │
│    └── GridTable (react-window virtualized)                          │
└─────────────────────────────────────────────────────────────────────┘
```

### Key Design Principles

- **Push, not pull**: Rust pushes updates via events; frontend never polls
- **Targeted re-renders**: Only the cell row that changed re-renders
- **Backpressure via throttling**: Progress updates capped at 150ms intervals
- **Resilient**: Error events include retry metadata; disconnected cells recover
- **Scalable**: Handles 1000+ cell updates without UI freeze via virtual scrolling

---

## 2. CellUpdatePayload Struct

The single source of truth for cell update data flowing from Rust to TypeScript.

### Rust Definition

```rust
// src-tauri/src/streaming/payloads.rs

use serde::{Deserialize, Serialize};

/// The cell status enum — mirrors the domain model.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum CellStatus {
    /// Cell is empty, no generation attempted.
    Empty,
    /// Generation is in progress for this cell.
    Generating,
    /// AI generation completed successfully.
    AiDone,
    /// Human has edited this cell.
    HumanEdit,
    /// Cell data is stale (depends on changed upstream cell).
    Stale,
    /// Generation failed — includes error_message.
    Error,
}

/// A single cell update pushed from Rust to the frontend.
///
/// Emitted via `app_handle.emit("cell_update", payload)` from the
/// BatchExecutor's progress forwarding loop.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CellUpdatePayload {
    /// The grid this cell belongs to.
    pub grid_id: String,

    /// Zero-indexed row position in the grid.
    pub row_index: usize,

    /// The column identifier (column ID, not name).
    pub column_id: String,

    /// The new cell value. None for status-only updates (e.g., "generating").
    pub value: Option<String>,

    /// Current status of the cell.
    pub status: CellStatus,

    /// Token cost for this cell's generation (input + output).
    pub token_cost: u32,

    /// Optional error message when status is Error.
    pub error_message: Option<String>,

    /// The task/batch ID this update belongs to (for filtering).
    pub task_id: Option<String>,

    /// Timestamp of when this update was generated (RFC3339).
    pub timestamp: String,
}

impl CellUpdatePayload {
    /// Create a "generating" status payload.
    pub fn generating(grid_id: String, row_index: usize, column_id: String, task_id: String) -> Self {
        Self {
            grid_id,
            row_index,
            column_id,
            value: None,
            status: CellStatus::Generating,
            token_cost: 0,
            error_message: None,
            task_id: Some(task_id),
            timestamp: chrono::Utc::now().to_rfc3339(),
        }
    }

    /// Create a "done" status payload.
    pub fn done(
        grid_id: String,
        row_index: usize,
        column_id: String,
        value: String,
        token_cost: u32,
        task_id: String,
    ) -> Self {
        Self {
            grid_id,
            row_index,
            column_id,
            value: Some(value),
            status: CellStatus::AiDone,
            token_cost,
            error_message: None,
            task_id: Some(task_id),
            timestamp: chrono::Utc::now().to_rfc3339(),
        }
    }

    /// Create an "error" status payload.
    pub fn error(
        grid_id: String,
        row_index: usize,
        column_id: String,
        error_message: String,
        task_id: String,
    ) -> Self {
        Self {
            grid_id,
            row_index,
            column_id,
            value: None,
            status: CellStatus::Error,
            token_cost: 0,
            error_message: Some(error_message),
            task_id: Some(task_id),
            timestamp: chrono::Utc::now().to_rfc3339(),
        }
    }
}

/// Batch progress snapshot — emitted separately from individual cell updates.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProgressPayload {
    pub task_id: String,
    pub grid_id: String,
    pub cells_completed: usize,
    pub cells_total: usize,
    pub rows_completed: usize,
    pub rows_total: usize,
    pub tokens_total: u32,
    pub cost_total: f64,
    pub elapsed_ms: u128,
    pub cells_per_second: f64,
    pub batch_index: usize,
    pub total_batches: usize,
}
```

### TypeScript Definition

```typescript
// src/types/streaming.ts

export type CellStatus =
  | 'empty'
  | 'generating'
  | 'ai_done'
  | 'human_edit'
  | 'stale'
  | 'error';

export interface CellUpdatePayload {
  gridId: string;
  rowIndex: number;
  columnId: string;
  value: string | null;
  status: CellStatus;
  tokenCost: number;
  errorMessage: string | null;
  taskId: string | null;
  timestamp: string;
}

export interface ProgressPayload {
  taskId: string;
  gridId: string;
  cellsCompleted: number;
  cellsTotal: number;
  rowsCompleted: number;
  rowsTotal: number;
  tokensTotal: number;
  costTotal: number;
  elapsedMs: number;
  cellsPerSecond: number;
  batchIndex: number;
  totalBatches: number;
}

// Discriminated union for type-safe event handling
export type StreamingEvent =
  | { type: 'cell_update'; payload: CellUpdatePayload }
  | { type: 'progress_update'; payload: ProgressPayload }
  | { type: 'batch_complete'; payload: { taskId: string; summary: BatchSummary } }
  | { type: 'batch_cancelled'; payload: { taskId: string } }
  | { type: 'batch_error'; payload: { taskId: string; message: string; recoverable: boolean } };

export interface BatchSummary {
  totalRows: number;
  rowsSucceeded: number;
  rowsFailed: number;
  totalCells: number;
  totalTokens: number;
  totalCost: number;
  elapsedMs: number;
  interrupted: boolean;
  errors: string[];
  budgetExceeded: boolean;
}
```

---

## 3. Rust Side: Emission from BatchExecutor

The `forward_progress_to_tauri` function converts internal `BatchProgress` enum variants into Tauri events using `app_handle.emit()`.

```rust
// src-tauri/src/commands/batch_generate.rs (updated)

use tauri::{AppHandle, Emitter, Manager};
use tokio::sync::mpsc;

use crate::batch_executor::progress::BatchProgress;
use crate::streaming::payloads::{CellUpdatePayload, CellStatus, ProgressPayload};
use crate::streaming::throttle::ProgressThrottle;
use crate::state::AppState;

/// Forward batch progress events to the Tauri frontend.
///
/// This function reads from the internal mpsc channel and emits
/// Tauri events to the frontend. It applies:
/// - Progress throttling (150ms minimum between progress updates)
/// - Per-cell event emission for targeted re-renders
/// - Task-scoped events (frontend filters by taskId)
async fn forward_progress_to_tauri(
    mut rx: mpsc::Receiver<BatchProgress>,
    task_id: String,
    app: AppHandle,
    state: AppState,
) {
    let grid_id = {
        // Get grid_id from task metadata if available
        // In production, this comes from the ResolvedPlan
        state.get_grid_id_for_task(&task_id).await.unwrap_or_default()
    };

    // Throttle for progress events (not cell events)
    let mut throttle = ProgressThrottle::new(std::time::Duration::from_millis(150));

    // Track cumulative stats for progress payloads
    let mut cells_completed = 0usize;
    let mut cells_total = 0usize;
    let mut rows_completed = 0usize;
    let mut rows_total = 0usize;
    let mut tokens_total = 0u32;
    let mut cost_total = 0.0f64;
    let start_time = std::time::Instant::now();

    while let Some(event) = rx.recv().await {
        match event {
            // ── Cell-level events: emit immediately ─────────────────
            BatchProgress::CellComplete { row, column, tokens_used, cost } => {
                cells_completed += 1;
                tokens_total += tokens_used;
                cost_total += cost;

                let payload = CellUpdatePayload::done(
                    grid_id.clone(),
                    row,
                    column.clone(),
                    String::new(), // Value comes from DB; frontend reloads or uses streaming delta
                    tokens_used,
                    task_id.clone(),
                );

                // Emit immediately — targeted, low-overhead event
                let _ = app.emit("cell_update", &payload);
            }

            BatchProgress::CellError { row, column, error, attempt, will_retry } => {
                let payload = CellUpdatePayload::error(
                    grid_id.clone(),
                    row,
                    column.clone(),
                    format!("{} (attempt {}){}", error, attempt,
                        if will_retry { ", retrying..." } else { "" }),
                    task_id.clone(),
                );

                let _ = app.emit("cell_update", &payload);
            }

            BatchProgress::CellStreamDelta { row, column, delta: _, accumulated } => {
                // Streaming delta: partial content as LLM streams
                let payload = CellUpdatePayload {
                    grid_id: grid_id.clone(),
                    row_index: row,
                    column_id: column,
                    value: Some(accumulated),
                    status: CellStatus::Generating,
                    token_cost: 0,
                    error_message: None,
                    task_id: Some(task_id.clone()),
                    timestamp: chrono::Utc::now().to_rfc3339(),
                };

                let _ = app.emit("cell_update", &payload);
            }

            BatchProgress::RowStarted { row: _ } => {
                // Optional: emit generating status for all cells in this row
                // Handled by emission strategy
            }

            // ── Progress events: throttled ──────────────────────────
            BatchProgress::BatchStats {
                rows_completed: rc,
                total_rows: tr,
                total_tokens: tt,
                total_cost: tc,
                elapsed,
                batch_index: bi,
                total_batches: tb,
            } => {
                rows_completed = rc;
                rows_total = tr;
                tokens_total = tt;
                cost_total = tc;

                let elapsed_ms = elapsed.as_millis();
                let cps = if elapsed_ms > 0 {
                    (cells_completed as f64) / (elapsed_ms as f64 / 1000.0)
                } else {
                    0.0
                };

                let progress_payload = ProgressPayload {
                    task_id: task_id.clone(),
                    grid_id: grid_id.clone(),
                    cells_completed,
                    cells_total,
                    rows_completed,
                    rows_total,
                    tokens_total,
                    cost_total,
                    elapsed_ms,
                    cells_per_second: cps,
                    batch_index: bi,
                    total_batches: tb,
                };

                // Throttle: only emit if 150ms has passed since last progress
                if throttle.should_emit() {
                    let _ = app.emit("progress_update", &progress_payload);
                }
            }

            // ── Terminal events ─────────────────────────────────────
            BatchProgress::Complete { summary } => {
                let _ = app.emit(
                    "batch_complete",
                    serde_json::json!({
                        "taskId": &task_id,
                        "summary": {
                            "totalRows": summary.total_rows,
                            "rowsSucceeded": summary.rows_succeeded,
                            "rowsFailed": summary.rows_failed,
                            "totalCells": summary.total_cells,
                            "totalTokens": summary.total_tokens,
                            "totalCost": summary.total_cost,
                            "elapsedMs": summary.elapsed.as_millis(),
                            "interrupted": summary.interrupted,
                            "errors": summary.errors,
                            "budgetExceeded": summary.budget_exceeded,
                        }
                    }),
                );

                state.active_tasks.lock().unwrap().remove(&task_id);
            }

            BatchProgress::Cancelled => {
                let _ = app.emit(
                    "batch_cancelled",
                    serde_json::json!({ "taskId": &task_id }),
                );
                state.active_tasks.lock().unwrap().remove(&task_id);
            }

            BatchProgress::Error { message, recoverable } => {
                let _ = app.emit(
                    "batch_error",
                    serde_json::json!({
                        "taskId": &task_id,
                        "message": message,
                        "recoverable": recoverable,
                    }),
                );
                state.active_tasks.lock().unwrap().remove(&task_id);
            }
        }
    }
}
```

---

## 4. Emission Strategies

Three strategies control how frequently cell updates are emitted to the frontend. The strategy is configurable per-generation run.

```rust
// src-tauri/src/streaming/emission_strategy.rs

use std::time::{Duration, Instant};

use crate::streaming::payloads::CellUpdatePayload;

/// Emission strategy controls the frequency of Tauri event emissions.
#[derive(Debug, Clone)]
pub enum EmissionStrategy {
    /// Emit every cell update immediately.
    /// Best for: small grids (< 100 cells), real-time streaming feel.
    PerCell,

    /// Accumulate N cell updates, then emit as a batch.
    /// Best for: medium grids (100-500 cells), balanced performance.
    Batch(usize),

    /// Adaptive: emit based on both accumulated count AND elapsed time.
    /// Emits when EITHER threshold is hit.
    /// Best for: large grids (500+ cells), prevents UI lag.
    Adaptive {
        /// Emit after this many cells accumulate.
        count_threshold: usize,
        /// Emit after this much time passes (even if count not reached).
        time_threshold: Duration,
    },
}

impl Default for EmissionStrategy {
    fn default() -> Self {
        EmissionStrategy::Adaptive {
            count_threshold: 25,
            time_threshold: Duration::from_millis(200),
        }
    }
}

/// Accumulator that buffers cell updates and decides when to emit.
pub struct EmissionAccumulator {
    strategy: EmissionStrategy,
    buffer: Vec<CellUpdatePayload>,
    batch_count: usize,
    last_emit: Instant,
}

impl EmissionAccumulator {
    pub fn new(strategy: EmissionStrategy) -> Self {
        Self {
            strategy,
            buffer: Vec::with_capacity(64),
            batch_count: 0,
            last_emit: Instant::now(),
        }
    }

    /// Add a cell update to the accumulator.
    /// Returns `Some(Vec)` if the strategy says it's time to emit.
    pub fn push(&mut self, update: CellUpdatePayload) -> Option<Vec<CellUpdatePayload>> {
        match &self.strategy {
            EmissionStrategy::PerCell => {
                // Immediate: return the single update
                Some(vec![update])
            }

            EmissionStrategy::Batch(size) => {
                self.buffer.push(update);
                self.batch_count += 1;

                if self.batch_count >= *size {
                    let drained = std::mem::replace(&mut self.buffer, Vec::with_capacity(*size));
                    self.batch_count = 0;
                    self.last_emit = Instant::now();
                    Some(drained)
                } else {
                    None
                }
            }

            EmissionStrategy::Adaptive { count_threshold, time_threshold } => {
                self.buffer.push(update);
                self.batch_count += 1;

                let should_emit = self.batch_count >= *count_threshold
                    || self.last_emit.elapsed() >= *time_threshold;

                if should_emit && !self.buffer.is_empty() {
                    let drained = std::mem::replace(&mut self.buffer, Vec::with_capacity(*count_threshold));
                    self.batch_count = 0;
                    self.last_emit = Instant::now();
                    Some(drained)
                } else {
                    None
                }
            }
        }
    }

    /// Force-flush any remaining buffered updates.
    /// Call this when the batch completes or is cancelled.
    pub fn flush(&mut self) -> Vec<CellUpdatePayload> {
        let drained = std::mem::take(&mut self.buffer);
        self.batch_count = 0;
        self.last_emit = Instant::now();
        drained
    }
}

/// Emit a batch of cell updates as individual Tauri events.
/// Even with batched strategies, we emit individual cell events
/// so the frontend can do targeted re-renders. The batching
/// just controls the *timing* of when events are pushed.
pub fn emit_batch(app: &tauri::AppHandle, updates: Vec<CellUpdatePayload>) {
    for update in updates {
        let _ = app.emit("cell_update", &update);
    }
}

/// Emit a batch as a single aggregated event (for very large grids).
/// Frontend must handle batched updates differently.
pub fn emit_batch_aggregated(
    app: &tauri::AppHandle,
    task_id: &str,
    updates: Vec<CellUpdatePayload>,
) {
    if updates.is_empty() {
        return;
    }

    let _ = app.emit(
        "cell_update_batch",
        serde_json::json!({
            "taskId": task_id,
            "updates": updates,
            "count": updates.len(),
        }),
    );
}
```

### Strategy Selection Guide

| Grid Size | Recommended Strategy | Rationale |
|-----------|---------------------|-----------|
| < 50 cells | `PerCell` | Immediate feedback, no overhead concern |
| 50-500 cells | `Batch(10)` | Smooth updates, minimal IPC pressure |
| 500-2000 cells | `Adaptive { count: 25, time: 200ms }` | Prevents event queue backup |
| 2000+ cells | `Adaptive { count: 50, time: 100ms }` + virtual scrolling | High throughput, only visible rows render |

---

## 5. Progress Throttling (150ms)

Progress updates (`ProgressPayload`) are separate from cell updates and must be throttled to prevent overwhelming the UI with rapid-fire progress bar animations.

```rust
// src-tauri/src/streaming/throttle.rs

use std::time::{Duration, Instant};

/// Throttles event emissions to a minimum interval.
///
/// Used for progress updates (separate from cell updates) to ensure
/// the UI isn't flooded with 100+ progress events per second.
/// The default 150ms interval matches the human perception threshold
/// for smooth progress bar animation (~6.6 updates/sec max).
pub struct ProgressThrottle {
    min_interval: Duration,
    last_emit: Option<Instant>,
}

impl ProgressThrottle {
    /// Create a new throttle with the given minimum interval.
    pub fn new(min_interval: Duration) -> Self {
        Self {
            min_interval,
            last_emit: None,
        }
    }

    /// Returns true if enough time has passed since the last emit.
    /// This does NOT advance the timer — call `record_emit()` separately.
    pub fn should_emit(&self) -> bool {
        match self.last_emit {
            Some(last) => last.elapsed() >= self.min_interval,
            None => true, // First emit is always allowed
        }
    }

    /// Record that an emit happened. Call this after actually emitting.
    pub fn record_emit(&mut self) {
        self.last_emit = Some(Instant::now());
    }

    /// Combined check-and-record: returns true and records if allowed.
    pub fn try_emit(&mut self) -> bool {
        if self.should_emit() {
            self.record_emit();
            true
        } else {
            false
        }
    }

    /// Get time remaining until next emit is allowed.
    pub fn remaining(&self) -> Duration {
        match self.last_emit {
            Some(last) => {
                let elapsed = last.elapsed();
                if elapsed >= self.min_interval {
                    Duration::ZERO
                } else {
                    self.min_interval - elapsed
                }
            }
            None => Duration::ZERO,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_first_emit_allowed() {
        let throttle = ProgressThrottle::new(Duration::from_millis(150));
        assert!(throttle.should_emit());
    }

    #[test]
    fn test_throttle_blocks_rapid_emits() {
        let mut throttle = ProgressThrottle::new(Duration::from_millis(150));
        assert!(throttle.try_emit()); // First: allowed
        assert!(!throttle.try_emit()); // Immediate second: blocked
    }

    #[test]
    fn test_remaining_time() {
        let mut throttle = ProgressThrottle::new(Duration::from_millis(150));
        throttle.record_emit();
        let remaining = throttle.remaining();
        assert!(remaining <= Duration::from_millis(150));
        assert!(remaining > Duration::from_millis(0));
    }
}
```

### Usage in forward_progress_to_tauri

```rust
// Inside forward_progress_to_tauri():
let mut throttle = ProgressThrottle::new(Duration::from_millis(150));

// When a BatchStats event arrives:
if throttle.try_emit() {
    let _ = app.emit("progress_update", &progress_payload);
}
// If throttle says no: the next BatchStats will carry more recent stats,
// so we don't lose information — just skip intermediate updates.
```

---

## 6. TypeScript Side: Tauri v2 Event Listener

Using Tauri v2's `listen` API from `@tauri-apps/api/event` to subscribe to cell update events.

```typescript
// src/hooks/useCellStreaming.ts

import { useEffect, useRef, useCallback } from 'react';
import { listen, UnlistenFn } from '@tauri-apps/api/event';
import { useGridStore } from '@/store/gridStore';
import { useQueryClient } from '@tanstack/react-query';
import type { CellUpdatePayload, ProgressPayload } from '@/types/streaming';

interface UseCellStreamingOptions {
  /** The grid ID to listen for updates on. */
  gridId: string;

  /** The task ID to filter updates by (optional — if null, listens to all). */
  taskId?: string | null;

  /** Called when the batch completes. */
  onComplete?: (summary: any) => void;

  /** Called when an error occurs. */
  onError?: (message: string) => void;
}

/**
 * Hook that listens for streaming cell updates from Tauri and
 * dispatches them to the Zustand store and React Query cache.
 *
 * Automatically cleans up listeners on unmount or dependency change.
 */
export function useCellStreaming({
  gridId,
  taskId,
  onComplete,
  onError,
}: UseCellStreamingOptions) {
  const updateCell = useGridStore((s) => s.updateCell);
  const updateProgress = useGridStore((s) => s.updateProgress);
  const addCellError = useGridStore((s) => s.addCellError);
  const queryClient = useQueryClient();

  const gridIdRef = useRef(gridId);
  const taskIdRef = useRef(taskId);
  gridIdRef.current = gridId;
  taskIdRef.current = taskId;

  // Stable callback for cell update handling
  const handleCellUpdate = useCallback(
    (payload: CellUpdatePayload) => {
      // Filter by grid and task
      if (payload.gridId !== gridIdRef.current) return;
      if (taskIdRef.current && payload.taskId !== taskIdRef.current) return;

      if (payload.status === 'error') {
        addCellError({
          key: `${payload.rowIndex}-${payload.columnId}`,
          rowIndex: payload.rowIndex,
          columnId: payload.columnId,
          errorMessage: payload.errorMessage ?? 'Unknown error',
          taskId: payload.taskId ?? undefined,
        });
      }

      // Update Zustand store — triggers targeted re-render
      updateCell({
        rowIndex: payload.rowIndex,
        columnId: payload.columnId,
        value: payload.value ?? undefined,
        status: payload.status,
        tokenCost: payload.tokenCost,
      });
    },
    [updateCell, addCellError],
  );

  // Stable callback for progress handling
  const handleProgressUpdate = useCallback(
    (payload: ProgressPayload) => {
      if (payload.gridId !== gridIdRef.current) return;

      updateProgress({
        taskId: payload.taskId,
        cellsCompleted: payload.cellsCompleted,
        cellsTotal: payload.cellsTotal,
        rowsCompleted: payload.rowsCompleted,
        rowsTotal: payload.rowsTotal,
        cellsPerSecond: payload.cellsPerSecond,
        elapsedMs: payload.elapsedMs,
      });
    },
    [updateProgress],
  );

  useEffect(() => {
    const unsubs: UnlistenFn[] = [];

    // Listen for individual cell updates
    listen<CellUpdatePayload>('cell_update', (event) => {
      handleCellUpdate(event.payload);
    }).then((unsub) => unsubs.push(unsub));

    // Listen for progress snapshots (throttled server-side)
    listen<ProgressPayload>('progress_update', (event) => {
      handleProgressUpdate(event.payload);
    }).then((unsub) => unsubs.push(unsub));

    // Listen for batch completion
    listen<any>('batch_complete', (event) => {
      if (event.payload.taskId === taskIdRef.current) {
        // Invalidate the grid query to refresh from fresh DB state
        queryClient.invalidateQueries({ queryKey: ['grid', gridIdRef.current] });
        onComplete?.(event.payload.summary);
      }
    }).then((unsub) => unsubs.push(unsub));

    // Listen for batch cancellation
    listen<any>('batch_cancelled', (event) => {
      if (event.payload.taskId === taskIdRef.current) {
        updateProgress({ isCancelled: true });
      }
    }).then((unsub) => unsubs.push(unsub));

    // Listen for batch errors
    listen<any>('batch_error', (event) => {
      if (event.payload.taskId === taskIdRef.current) {
        onError?.(event.payload.message);
      }
    }).then((unsub) => unsubs.push(unsub));

    // Cleanup: remove all listeners
    return () => {
      unsubs.forEach((unsub) => unsub());
    };
  }, [gridId, taskId, handleCellUpdate, handleProgressUpdate, queryClient, onComplete, onError]);
}
```

---

## 7. React Integration: Zustand Store

The Zustand store holds the grid state, streaming progress, and cell errors. Updates are granular to avoid full-store re-renders.

```typescript
// src/store/gridStore.ts

import { create } from 'zustand';
import { immer } from 'zustand/middleware/immer';
import type { CellStatus } from '@/types/streaming';

// ── Cell State ────────────────────────────────────────────────────

export interface CellData {
  id: string;
  rowIndex: number;
  columnId: string;
  value: string | null;
  status: CellStatus;
  tokenCost?: number;
  errorMessage?: string;
  updatedAt: string;
}

// ── Streaming Progress ────────────────────────────────────────────

export interface StreamingProgress {
  taskId: string | null;
  cellsCompleted: number;
  cellsTotal: number;
  rowsCompleted: number;
  rowsTotal: number;
  cellsPerSecond: number;
  elapsedMs: number;
  isRunning: boolean;
  isCancelled: boolean;
}

// ── Cell Error Tracking ───────────────────────────────────────────

export interface CellErrorEntry {
  key: string;
  rowIndex: number;
  columnId: string;
  errorMessage: string;
  taskId?: string;
  retryCount: number;
}

// ── Store Definition ──────────────────────────────────────────────

interface GridState {
  // Cell data: keyed by "rowIndex-columnId"
  cells: Record<string, CellData>;

  // Streaming progress for active batch
  streamingProgress: StreamingProgress;

  // Cell errors with retry counts
  cellErrors: Record<string, CellErrorEntry>;

  // Actions
  updateCell: (update: {
    rowIndex: number;
    columnId: string;
    value?: string;
    status?: CellStatus;
    tokenCost?: number;
    errorMessage?: string;
  }) => void;

  updateProgress: (update: Partial<StreamingProgress>) => void;

  addCellError: (entry: {
    key: string;
    rowIndex: number;
    columnId: string;
    errorMessage: string;
    taskId?: string;
  }) => void;

  clearCellError: (key: string) => void;

  resetStreaming: () => void;

  resetAll: () => void;
}

const defaultProgress: StreamingProgress = {
  taskId: null,
  cellsCompleted: 0,
  cellsTotal: 0,
  rowsCompleted: 0,
  rowsTotal: 0,
  cellsPerSecond: 0,
  elapsedMs: 0,
  isRunning: false,
  isCancelled: false,
};

export const useGridStore = create<GridState>()(
  immer((set) => ({
    cells: {},
    streamingProgress: defaultProgress,
    cellErrors: {},

    updateCell: ({ rowIndex, columnId, value, status, tokenCost, errorMessage }) =>
      set((state) => {
        const key = `${rowIndex}-${columnId}`;
        const existing = state.cells[key];

        state.cells[key] = {
          id: existing?.id ?? `${key}`,
          rowIndex,
          columnId,
          value: value ?? existing?.value ?? null,
          status: status ?? existing?.status ?? 'empty',
          tokenCost: tokenCost ?? existing?.tokenCost,
          errorMessage: errorMessage ?? existing?.errorMessage,
          updatedAt: new Date().toISOString(),
        };
      }),

    updateProgress: (update) =>
      set((state) => {
        Object.assign(state.streamingProgress, update);
        if (update.cellsCompleted !== undefined || update.cellsTotal !== undefined) {
          state.streamingProgress.isRunning = true;
        }
        if (update.isCancelled) {
          state.streamingProgress.isRunning = false;
        }
      }),

    addCellError: ({ key, rowIndex, columnId, errorMessage, taskId }) =>
      set((state) => {
        const existing = state.cellErrors[key];
        state.cellErrors[key] = {
          key,
          rowIndex,
          columnId,
          errorMessage,
          taskId,
          retryCount: (existing?.retryCount ?? 0) + 1,
        };
      }),

    clearCellError: (key) =>
      set((state) => {
        delete state.cellErrors[key];
      }),

    resetStreaming: () =>
      set((state) => {
        state.streamingProgress = { ...defaultProgress };
      }),

    resetAll: () =>
      set({
        cells: {},
        streamingProgress: defaultProgress,
        cellErrors: {},
      }),
  })),
);

// ── Selectors (for memoized subscriptions) ────────────────────────

export const selectStreamingProgress = (s: GridState) => s.streamingProgress;
export const selectIsStreaming = (s: GridState) => s.streamingProgress.isRunning;
export const selectCellErrors = (s: GridState) => s.cellErrors;
export const selectCellProgress = (s: GridState) => ({
  completed: s.streamingProgress.cellsCompleted,
  total: s.streamingProgress.cellsTotal,
  percentage:
    s.streamingProgress.cellsTotal > 0
      ? Math.round(
          (s.streamingProgress.cellsCompleted / s.streamingProgress.cellsTotal) * 100,
        )
      : 0,
  rate: s.streamingProgress.cellsPerSecond,
});
```

### Selective Subscription Pattern

To prevent unnecessary re-renders, components subscribe only to the slice they need:

```typescript
// Only re-renders when progress changes, not when individual cells update
const progress = useGridStore(selectCellProgress);

// Only re-renders when a specific cell changes
const cellValue = useGridStore((s) => s.cells[`${rowIndex}-${columnId}`]?.value);
```

---

## 8. TanStack Table Targeted Re-render

Using TanStack Table's `meta.updateData` pattern to trigger targeted row re-renders without invalidating the entire table.

```typescript
// src/components/GridTable.tsx

import { useMemo, useCallback, useEffect } from 'react';
import {
  useReactTable,
  getCoreRowModel,
  flexRender,
  createColumnHelper,
  type ColumnDef,
  type TableMeta,
} from '@tanstack/react-table';
import { useVirtualizer } from '@tanstack/react-virtual';
import { useGridStore, selectCellProgress } from '@/store/gridStore';
import { useCellStreaming } from '@/hooks/useCellStreaming';
import { CellRenderer } from './CellRenderer';
import { StreamingProgressBar } from './StreamingProgressBar';
import type { CellData, CellStatus } from '@/store/gridStore';

// ── Extended Table Meta ───────────────────────────────────────────

interface GridTableMeta extends TableMeta<RowData> {
  /** Update a specific cell in the table data. */
  updateData: (rowIndex: number, columnId: string, value: string, status?: CellStatus) => void;
  /** Mark a cell as generating. */
  setCellStatus: (rowIndex: number, columnId: string, status: CellStatus) => void;
  /** Get current streaming progress. */
  getProgress: () => { completed: number; total: number; percentage: number };
}

interface RowData {
  rowIndex: number;
  [columnId: string]: CellData | number;
}

interface GridTableProps {
  gridId: string;
  taskId?: string | null;
  columns: ColumnDef<RowData>[];
  data: RowData[];
}

export function GridTable({ gridId, taskId, columns, data }: GridTableProps) {
  const updateCell = useGridStore((s) => s.updateCell);
  const progress = useGridStore(selectCellProgress);

  // Streaming hook — listens for Tauri events and updates store
  useCellStreaming({
    gridId,
    taskId,
    onComplete: (summary) => {
      console.log('Batch complete:', summary);
    },
    onError: (message) => {
      console.error('Batch error:', message);
    },
  });

  // Targeted update function — called by TanStack Table meta
  const updateData = useCallback(
    (rowIndex: number, columnId: string, value: string, status?: CellStatus) => {
      // Update TanStack Table's internal data (triggers row re-render)
      setTableData((old) =>
        old.map((row, index) => {
          if (index !== rowIndex) return row;
          return {
            ...row,
            [columnId]: {
              ...(row[columnId] as CellData),
              value,
              status: status ?? 'ai_done',
              updatedAt: new Date().toISOString(),
            },
          };
        }),
      );

      // Sync to Zustand
      updateCell({ rowIndex, columnId, value, status });
    },
    [updateCell],
  );

  const setCellStatus = useCallback(
    (rowIndex: number, columnId: string, status: CellStatus) => {
      setTableData((old) =>
        old.map((row, index) => {
          if (index !== rowIndex) return row;
          return {
            ...row,
            [columnId]: {
              ...(row[columnId] as CellData),
              status,
              updatedAt: new Date().toISOString(),
            },
          };
        }),
      );

      updateCell({ rowIndex, columnId, status });
    },
    [updateCell],
  );

  // Table data state
  const [tableData, setTableData] = useState<RowData[]>(data);

  // Sync initial data
  useEffect(() => {
    setTableData(data);
  }, [data]);

  // Memoized table meta with update functions
  const tableMeta = useMemo<GridTableMeta>(
    () => ({
      updateData,
      setCellStatus,
      getProgress: () => progress,
    }),
    [updateData, setCellStatus, progress],
  );

  const table = useReactTable({
    data: tableData,
    columns,
    getCoreRowModel: getCoreRowModel(),
    meta: tableMeta,
    // Key: only re-render when data reference changes (targeted updates)
    autoResetAll: false,
  });

  // Virtual scrolling for performance
  const { rows } = table.getRowModel();
  const virtualizer = useVirtualizer({
    count: rows.length,
    getScrollElement: () => tableContainerRef.current,
    estimateSize: () => 36, // Fixed row height
    overscan: 10, // Render 10 extra rows above/below viewport
  });

  return (
    <div className="grid-container">
      {/* Streaming progress bar (only shown when active) */}
      {progress.isRunning && (
        <StreamingProgressBar
          completed={progress.completed}
          total={progress.total}
          percentage={progress.percentage}
          rate={progress.rate}
        />
      )}

      <div ref={tableContainerRef} className="table-viewport">
        <table>
          <thead>
            {table.getHeaderGroups().map((headerGroup) => (
              <tr key={headerGroup.id}>
                {headerGroup.headers.map((header) => (
                  <th key={header.id}>
                    {flexRender(header.column.columnDef.header, header.getContext())}
                  </th>
                ))}
              </tr>
            ))}
          </thead>
          <tbody>
            {virtualizer.getVirtualItems().map((virtualRow) => {
              const row = rows[virtualRow.index];
              return (
                <tr
                  key={row.id}
                  data-index={virtualRow.index}
                  ref={(node) => virtualizer.measureElement(node)}
                  style={{
                    transform: `translateY(${virtualRow.start}px)`,
                    position: 'absolute',
                    width: '100%',
                  }}
                >
                  {row.getVisibleCells().map((cell) => (
                    <td key={cell.id}>
                      <CellRenderer
                        cell={cell.getValue<CellData>()}
                        columnId={cell.column.id}
                        rowIndex={virtualRow.index}
                        onRetry={() =>
                          table.options.meta?.updateData(
                            virtualRow.index,
                            cell.column.id,
                            '',
                            'generating',
                          )
                        }
                      />
                    </td>
                  ))}
                </tr>
              );
            })}
          </tbody>
        </table>
      </div>
    </div>
  );
}
```

### CellRenderer — Handles Status Display

```typescript
// src/components/CellRenderer.tsx

import { memo } from 'react';
import type { CellData } from '@/store/gridStore';
import { CellErrorIndicator } from './CellErrorIndicator';
import { StreamingCell } from './StreamingCell';

interface CellRendererProps {
  cell: CellData | undefined;
  columnId: string;
  rowIndex: number;
  onRetry: () => void;
}

export const CellRenderer = memo(function CellRenderer({
  cell,
  columnId,
  rowIndex,
  onRetry,
}: CellRendererProps) {
  if (!cell) {
    return <div className="cell-empty" />;
  }

  // Error state: show error indicator with retry
  if (cell.status === 'error') {
    return (
      <CellErrorIndicator
        rowIndex={rowIndex}
        columnId={columnId}
        errorMessage={cell.errorMessage ?? 'Generation failed'}
        retryCount={cell.retryCount ?? 0}
        onRetry={onRetry}
      />
    );
  }

  // Generating state: show streaming animation
  if (cell.status === 'generating') {
    return <StreamingCell value={cell.value ?? ''} />;
  }

  // Done state: show cell value
  return (
    <div className="cell-value" title={cell.value ?? ''}>
      {cell.value || <span className="cell-placeholder">—</span>}
    </div>
  );
});
```

---

## 9. Streaming Progress Bar Component

A smooth, animated progress bar that shows batch generation progress with rate information.

```typescript
// src/components/StreamingProgressBar.tsx

import { memo } from 'react';

interface StreamingProgressBarProps {
  completed: number;
  total: number;
  percentage: number;
  rate: number; // cells per second
}

export const StreamingProgressBar = memo(function StreamingProgressBar({
  completed,
  total,
  percentage,
  rate,
}: StreamingProgressBarProps) {
  const estimatedRemaining =
    rate > 0 ? Math.ceil((total - completed) / rate) : null;

  return (
    <div className="streaming-progress" role="progressbar" aria-valuenow={percentage}>
      {/* Progress bar track */}
      <div className="progress-track">
        <div
          className="progress-fill"
          style={{ width: `${percentage}%` }}
        />
        {/* Animated shimmer effect while active */}
        <div className="progress-shimmer" />
      </div>

      {/* Stats row */}
      <div className="progress-stats">
        <span className="progress-count">
          {completed} / {total} cells
        </span>
        <span className="progress-percentage">{percentage}%</span>
        <span className="progress-rate">
          {rate.toFixed(1)} cells/s
        </span>
        {estimatedRemaining !== null && (
          <span className="progress-eta">
            ~{formatDuration(estimatedRemaining)} remaining
          </span>
        )}
      </div>
    </div>
  );
});

function formatDuration(seconds: number): string {
  if (seconds < 60) return `${seconds}s`;
  const mins = Math.floor(seconds / 60);
  const secs = seconds % 60;
  return `${mins}m ${secs}s`;
}
```

```css
/* src/components/StreamingProgressBar.css */

.streaming-progress {
  padding: 8px 16px;
  background: var(--bg-secondary);
  border-bottom: 1px solid var(--border);
}

.progress-track {
  position: relative;
  height: 4px;
  background: var(--bg-tertiary);
  border-radius: 2px;
  overflow: hidden;
}

.progress-fill {
  height: 100%;
  background: linear-gradient(90deg, var(--accent), var(--accent-light));
  border-radius: 2px;
  transition: width 0.15s ease-out; /* Matches 150ms throttle */
}

.progress-shimmer {
  position: absolute;
  top: 0;
  left: 0;
  right: 0;
  bottom: 0;
  background: linear-gradient(
    90deg,
    transparent 0%,
    rgba(255, 255, 255, 0.15) 50%,
    transparent 100%
  );
  animation: shimmer 1.5s infinite;
}

@keyframes shimmer {
  0% { transform: translateX(-100%); }
  100% { transform: translateX(100%); }
}

.progress-stats {
  display: flex;
  gap: 16px;
  margin-top: 4px;
  font-size: 12px;
  color: var(--text-muted);
}

.progress-rate {
  color: var(--accent);
  font-weight: 500;
}
```

---

## 10. Error Event Handling & Retry UI

When a cell update arrives with `status: "error"`, the UI shows an error indicator with retry capability.

```typescript
// src/components/CellErrorIndicator.tsx

import { memo, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';

interface CellErrorIndicatorProps {
  rowIndex: number;
  columnId: string;
  errorMessage: string;
  retryCount: number;
  onRetry: () => void;
}

export const CellErrorIndicator = memo(function CellErrorIndicator({
  rowIndex,
  columnId,
  errorMessage,
  retryCount,
  onRetry,
}: CellErrorIndicatorProps) {
  const [isRetrying, setIsRetrying] = useState(false);

  const handleRetry = async () => {
    setIsRetrying(true);
    onRetry(); // Set cell to "generating" state

    try {
      await invoke('regenerate_cell', {
        gridId: '', // Passed from parent context
        rowIndex,
        columnId,
      });
    } catch (err) {
      console.error('Retry failed:', err);
    } finally {
      setIsRetrying(false);
    }
  };

  return (
    <div className="cell-error">
      <div className="cell-error-icon" title="Generation failed">
        ⚠
      </div>
      <div className="cell-error-content">
        <span className="cell-error-message" title={errorMessage}>
          {truncate(errorMessage, 60)}
        </span>
        {retryCount > 0 && (
          <span className="cell-error-retries">
            Failed {retryCount} time{retryCount > 1 ? 's' : ''}
          </span>
        )}
      </div>
      <button
        className="cell-error-retry"
        onClick={handleRetry}
        disabled={isRetrying}
        title="Retry generation"
      >
        {isRetrying ? '↻' : '⟳'}
      </button>
    </div>
  );
});

function truncate(str: string, maxLen: number): string {
  return str.length > maxLen ? str.slice(0, maxLen) + '…' : str;
}
```

```css
/* src/components/CellErrorIndicator.css */

.cell-error {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 4px 8px;
  background: var(--error-bg);
  border-radius: 4px;
  font-size: 12px;
}

.cell-error-icon {
  color: var(--error);
  font-size: 14px;
}

.cell-error-content {
  flex: 1;
  min-width: 0;
}

.cell-error-message {
  display: block;
  color: var(--error-text);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.cell-error-retries {
  display: block;
  color: var(--text-muted);
  font-size: 10px;
}

.cell-error-retry {
  background: none;
  border: 1px solid var(--error);
  color: var(--error);
  border-radius: 4px;
  padding: 2px 6px;
  cursor: pointer;
  font-size: 14px;
  transition: background 0.15s;
}

.cell-error-retry:hover {
  background: var(--error);
  color: white;
}

.cell-error-retry:disabled {
  opacity: 0.5;
  cursor: not-allowed;
}
```

### Streaming Cell — Shows partial content during generation

```typescript
// src/components/StreamingCell.tsx

import { memo, useEffect, useRef } from 'react';

interface StreamingCellProps {
  value: string;
}

export const StreamingCell = memo(function StreamingCell({ value }: StreamingCellProps) {
  const textRef = useRef<HTMLDivElement>(null);

  // Auto-scroll to bottom as content streams in
  useEffect(() => {
    if (textRef.current) {
      textRef.current.scrollTop = textRef.current.scrollHeight;
    }
  }, [value]);

  if (!value) {
    return (
      <div className="cell-streaming">
        <div className="cell-streaming-dots">
          <span />
          <span />
          <span />
        </div>
      </div>
    );
  }

  return (
    <div className="cell-streaming cell-streaming-active">
      <div ref={textRef} className="cell-streaming-content">
        {value}
      </div>
      <div className="cell-streaming-cursor" />
    </div>
  );
});
```

```css
/* src/components/StreamingCell.css */

.cell-streaming {
  padding: 4px 8px;
  min-height: 24px;
}

.cell-streaming-dots {
  display: flex;
  gap: 4px;
  align-items: center;
}

.cell-streaming-dots span {
  width: 4px;
  height: 4px;
  background: var(--accent);
  border-radius: 50%;
  animation: pulse 1.2s ease-in-out infinite;
}

.cell-streaming-dots span:nth-child(2) { animation-delay: 0.2s; }
.cell-streaming-dots span:nth-child(3) { animation-delay: 0.4s; }

@keyframes pulse {
  0%, 80%, 100% { opacity: 0.3; transform: scale(0.8); }
  40% { opacity: 1; transform: scale(1.2); }
}

.cell-streaming-active {
  background: var(--generating-bg);
  border-radius: 4px;
}

.cell-streaming-content {
  font-size: 13px;
  line-height: 1.4;
  max-height: 200px;
  overflow-y: auto;
  white-space: pre-wrap;
  word-break: break-word;
}

.cell-streaming-cursor {
  display: inline-block;
  width: 2px;
  height: 1em;
  background: var(--accent);
  animation: blink 1s step-end infinite;
  vertical-align: text-bottom;
}

@keyframes blink {
  50% { opacity: 0; }
}
```

---

## 11. End-to-End Flow

Complete trace of a single cell update from Rust LLM completion to React DOM paint.

```
┌──────────────────────────────────────────────────────────────────────┐
│ STEP 1: LLM completes a cell generation                              │
│                                                                      │
│  BatchExecutor.run_execution()                                       │
│    │                                                                 │
│    ├─ OllamaClient returns ChatCompletionResult                      │
│    ├─ validate_output() confirms structured format                   │
│    └─ CellResult { row: 5, column: "summary", value: "..." }        │
│                                                                      │
│    progress_tx.send(BatchProgress::CellComplete {                     │
│        row: 5, column: "summary", tokens_used: 128, cost: 0.0       │
│    })                                                                │
└──────────────────────────────┬───────────────────────────────────────┘
                               │
                               ▼
┌──────────────────────────────────────────────────────────────────────┐
│ STEP 2: Progress forwarded to Tauri events                           │
│                                                                      │
│  forward_progress_to_tauri() receives BatchProgress::CellComplete    │
│    │                                                                 │
│    ├─ Increments cells_completed counter                             │
│    ├─ Creates CellUpdatePayload::done(...)                            │
│    │   { gridId, rowIndex: 5, columnId: "summary",                   │
│    │     value: "...", status: "ai_done", tokenCost: 128 }          │
│    │                                                                 │
│    └─ app_handle.emit("cell_update", payload)                        │
│         │                                                            │
│         │ Tauri IPC (Rust → WebView)                                 │
│         ▼                                                            │
│         window.__TAURI__.event.emit("cell_update", payload)          │
└──────────────────────────────┬───────────────────────────────────────┘
                               │
                               ▼
┌──────────────────────────────────────────────────────────────────────┐
│ STEP 3: TypeScript listener receives the event                       │
│                                                                      │
│  listen("cell_update", (event) => {                                   │
│    handleCellUpdate(event.payload)                                    │
│  })                                                                   │
│    │                                                                 │
│    ├─ Filters by gridId and taskId                                   │
│    └─ Calls Zustand store: updateCell({                               │
│         rowIndex: 5, columnId: "summary",                             │
│         value: "...", status: "ai_done", tokenCost: 128              │
│       })                                                              │
└──────────────────────────────┬───────────────────────────────────────┘
                               │
                               ▼
┌──────────────────────────────────────────────────────────────────────┐
│ STEP 4: Zustand store updates (immer)                                │
│                                                                      │
│  set((state) => {                                                     │
│    const key = "5-summary";                                           │
│    state.cells[key] = {                                               │
│      id: "5-summary",                                                 │
│      rowIndex: 5,                                                     │
│      columnId: "summary",                                             │
│      value: "...",                                                    │
│      status: "ai_done",                                               │
│      tokenCost: 128,                                                  │
│      updatedAt: "2026-05-14T21:00:00Z"                               │
│    };                                                                 │
│  })                                                                   │
│    │                                                                 │
│    ├─ Immer creates a new proxy draft                                  │
│    ├─ Only state.cells["5-summary"] changes                           │
│    └─ Zustand notifies only subscribers to this key                   │
└──────────────────────────────┬───────────────────────────────────────┘
                               │
                               ▼
┌──────────────────────────────────────────────────────────────────────┐
│ STEP 5: React re-renders only the affected row                       │
│                                                                      │
│  GridTable component:                                                │
│    │                                                                 │
│    ├─ table.options.meta?.updateData(5, "summary", "...")           │
│    │   └─ TanStack Table: updates internal row data reference        │
│    │                                                                 │
│    ├─ Virtualizer: checks if row 5 is in viewport                    │
│    │   ├─ If visible → re-renders only that <tr>                     │
│    │   └─ If not visible → no DOM update, data updated in memory     │
│    │                                                                 │
│    └─ CellRenderer memo:                                             │
│        ├─ Previous: { status: "generating", value: null }           │
│        ├─ Next:     { status: "ai_done", value: "..." }             │
│        └─ Props changed → re-renders with new value                  │
│                                                                      │
│  DOM: <td> now shows "..." instead of loading animation              │
└──────────────────────────────────────────────────────────────────────┘
```

### Timeline

| Step | Component | Duration | Notes |
|------|-----------|----------|-------|
| 1 | Rust LLM completion | — | This is the slow step (1-5s for local Gemma) |
| 2 | Rust → Tauri IPC | < 1ms | Serialized JSON over IPC channel |
| 3 | TypeScript listener | < 1ms | Event callback dispatch |
| 4 | Zustand update | < 1ms | Immer proxy, single key mutation |
| 5 | React re-render | < 5ms | Virtualized: only visible row paints |
| **Total** | **End-to-end** | **< 10ms** | After LLM completes |

---

## 12. Performance: 1000+ Cell Updates

Strategies to handle large-scale streaming without UI freezing.

### 12.1 Virtual Scrolling (Critical)

Without virtualization, rendering 1000 rows × 5 columns = 5000 cells will freeze the UI. With `@tanstack/react-virtual`:

```typescript
// Only renders visible rows + overscan buffer
const virtualizer = useVirtualizer({
  count: rows.length,
  getScrollElement: () => containerRef.current,
  estimateSize: () => 36,    // Fixed height enables O(1) calculation
  overscan: 10,               // 10 rows above + below = ~720px buffer
});

// Only these rows are in the DOM:
const virtualItems = virtualizer.getVirtualItems();
// For a 600px viewport with 36px rows: ~17 visible + 20 overscan = 37 DOM nodes
// vs 1000+ without virtualization
```

### 12.2 Zustand Selector Memoization

Prevent store-wide re-renders by subscribing to specific keys:

```typescript
// ❌ BAD: Re-renders on ANY store change
const store = useGridStore();

// ✅ GOOD: Only re-renders when this cell changes
const cell = useGridStore((s) => s.cells[`${rowIndex}-${columnId}`]);

// ✅ GOOD: Only re-renders when progress changes
const progress = useGridStore(selectCellProgress);
```

### 12.3 React.memo on CellRenderer

```typescript
// CellRenderer is memo'd — only re-renders when its props change
export const CellRenderer = memo(function CellRenderer(props) { ... });

// Combined with virtual scrolling: only the changed cell's row re-renders
```

### 12.4 Adaptive Emission Strategy

For large grids, batch cell updates to reduce IPC overhead:

```rust
// For 1000+ cells:
EmissionStrategy::Adaptive {
    count_threshold: 50,   // Emit every 50 cells
    time_threshold: Duration::from_millis(100), // Or every 100ms
}
```

This caps IPC messages at ~10/second (100ms) or 50 cells/message, whichever comes first.

### 12.5 React Query Cache Invalidation

Only invalidate on batch completion, not per-cell:

```typescript
// In useCellStreaming hook:
listen('batch_complete', (event) => {
  // Single invalidation after ALL cells are done
  queryClient.invalidateQueries({ queryKey: ['grid', gridId] });
});

// Do NOT invalidate per cell — that would trigger 1000+ refetches
```

### 12.6 Throttle Progress to 150ms

Progress bar animation at 60fps needs ~16.6ms per frame, but 150ms is the sweet spot:
- Smooth enough for human perception
- Low enough to not overwhelm React scheduler
- Each progress event carries cumulative stats (no data loss from skipping)

### 12.7 Performance Budget

| Metric | Target | Measurement |
|--------|--------|-------------|
| FPS during streaming | ≥ 55 | React DevTools Profiler |
| Time per cell update | < 10ms | Event → DOM paint |
| DOM nodes in viewport | < 100 | DevTools Elements |
| Zustand subscribers per cell | 1 | `useGridStore` selector |
| IPC events/second | < 50 | Throttle + Adaptive strategy |
| Memory growth (1000 cells) | < 50MB | Chrome Task Manager |

---

## 13. Complete Code Summary

### File Structure

```
src-tauri/
├── src/
│   ├── streaming/
│   │   ├── mod.rs                  # Module declaration
│   │   ├── payloads.rs             # CellUpdatePayload, ProgressPayload
│   │   ├── emission_strategy.rs    # PerCell, Batch, Adaptive
│   │   └── throttle.rs             # ProgressThrottle (150ms)
│   └── commands/
│       └── batch_generate.rs       # forward_progress_to_tauri (updated)
│
src/
├── types/
│   └── streaming.ts                # TypeScript type definitions
├── store/
│   └── gridStore.ts                # Zustand store with immer
├── hooks/
│   └── useCellStreaming.ts         # Tauri event listener hook
└── components/
    ├── GridTable.tsx               # TanStack Table + virtual scrolling
    ├── CellRenderer.tsx            # memo'd cell component
    ├── StreamingProgressBar.tsx    # Progress bar with shimmer
    ├── CellErrorIndicator.tsx      # Error + retry UI
    ├── StreamingCell.tsx           # Streaming delta display
    ├── StreamingProgressBar.css    # Progress bar styles
    ├── CellErrorIndicator.css      # Error indicator styles
    └── StreamingCell.css           # Streaming cell styles
```

### Event Name Registry

| Event Name | Direction | Payload Type | Frequency |
|------------|-----------|--------------|-----------|
| `cell_update` | Rust → TS | `CellUpdatePayload` | Per cell or batched |
| `cell_update_batch` | Rust → TS | `{ taskId, updates[], count }` | Only with aggregated strategy |
| `progress_update` | Rust → TS | `ProgressPayload` | Throttled to 150ms |
| `batch_complete` | Rust → TS | `{ taskId, summary }` | Once per batch |
| `batch_cancelled` | Rust → TS | `{ taskId }` | Once per cancellation |
| `batch_error` | Rust → TS | `{ taskId, message, recoverable }` | Once per error |

---

## 14. Checklist

- [ ] Create `src-tauri/src/streaming/` module directory
- [ ] Implement `CellUpdatePayload` struct with helper constructors
- [ ] Implement `ProgressPayload` struct
- [ ] Implement `EmissionStrategy` enum (PerCell, Batch, Adaptive)
- [ ] Implement `EmissionAccumulator` with push/flush
- [ ] Implement `ProgressThrottle` with 150ms minimum interval
- [ ] Update `forward_progress_to_tauri()` in `batch_generate.rs`
- [ ] Add throttle instance to progress forwarding loop
- [ ] Create TypeScript types in `src/types/streaming.ts`
- [ ] Create Zustand store in `src/store/gridStore.ts` with immer
- [ ] Create `useCellStreaming` hook with Tauri v2 `listen()`
- [ ] Implement `GridTable` with TanStack Table + `@tanstack/react-virtual`
- [ ] Implement `CellRenderer` with `React.memo`
- [ ] Implement `StreamingProgressBar` component
- [ ] Implement `CellErrorIndicator` with retry button
- [ ] Implement `StreamingCell` for delta content display
- [ ] Add CSS styles for all components
- [ ] Wire `table.options.meta?.updateData` for targeted re-renders
- [ ] Test with 100-cell grid (PerCell strategy)
- [ ] Test with 1000-cell grid (Adaptive strategy + virtual scrolling)
- [ ] Verify progress bar smoothness at 150ms throttle
- [ ] Verify error → retry flow works end-to-end
- [ ] Profile FPS during streaming (target ≥ 55fps)
- [ ] Verify no memory leak after batch completion
