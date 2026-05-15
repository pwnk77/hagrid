# Tauri 2.0 Event System for Hagrid — Streaming Cell Updates

> Research for Task 2 of 11 — Hagrid Project: Cell update streaming from Rust backend to React frontend
> Sources: Official Tauri v2 docs (v2.tauri.app), reference repo patterns, existing research files
> Last updated: 2026-05-14

---

## Table of Contents

1. [Tauri 2.0 Event System Overview](#1-tauri-20-event-system-overview)
2. [Event Types for Hagrid](#2-event-types-for-hagrid)
3. [Payload Struct Designs](#3-payload-struct-designs)
4. [Rust Emit Patterns](#4-rust-emit-patterns)
5. [Frontend Listen Patterns](#5-frontend-listen-patterns)
6. [Tauri Channel API (Preferred for Streaming)](#6-tauri-channel-api-preferred-for-streaming)
7. [Channel vs Global Events Comparison](#7-channel-vs-global-events-comparison)
8. [Performance: Batch vs Per-Cell Strategies](#8-performance-batch-vs-per-cell-strategies)
9. [Best Practices for Hagrid Streaming Architecture](#9-best-practices-for-hagrid-streaming-architecture)
10. [Capabilities & Permissions](#10-capabilities--permissions)

---

## 1. Tauri 2.0 Event System Overview

### Core Concepts

Tauri ships an event system for bi-directional communication between Rust and the frontend. It supports two targeting modes:

| Mode | Rust API | Description |
|------|----------|-------------|
| **Global** | `app_handle.emit("event", payload)` | Delivered to ALL listeners on ALL webview windows |
| **Webview-specific** | `app_handle.emit_to("label", "event", payload)` | Delivered only to a specific window |
| **Filtered** | `app_handle.emit_filter("event", payload, callback)` | Delivered to windows matching a predicate |

### Key Traits

- **`Emitter`** — implemented by `AppHandle`, `WebviewWindow`, `Webview`. Provides `emit()`, `emit_to()`, `emit_filter()`.
- **`Listener`** — implemented by `AppHandle`, `WebviewWindow`, `Webview`. Provides `listen()`, `once()`, `unlisten()`.

### Important Caveat from Tauri Docs

> "The event system is NOT designed for low latency or high throughput situations."
> "Under the hood it directly evaluates JavaScript code so it might not be suitable to sending a large amount of data."

**This means: For per-cell streaming during LLM generation, prefer the Channel API (Section 6). Use events only for broader notifications.**

### Event Naming Conventions

- Official Tauri docs use lowercase hyphenated: `download-started`, `download-progress`
- For hagrid, use **namespaced colon format** for clarity:
  - `hagrid:cell-updated`
  - `hagrid:generation-progress`
  - `hagrid:generation-complete`
  - `hagrid:generation-error`
  - `hagrid:task-cancelled`

The naming pattern is `namespace:event-name` where namespace is the app name and event-name is lowercase with hyphens.

### Payload Requirements

Payloads must implement:
- **`Serialize`** — for JSON serialization across IPC boundary
- **`Clone`** — for ownership in async contexts (needed when emitting from spawned tasks)

---

## 2. Event Types for Hagrid

### Event Categories

| Event | Channel or Event? | When Fired | Frontend Action |
|-------|-------------------|------------|-----------------|
| `cell_update` | Channel | Per cell as LLM returns value | Update single cell in TanStack table, show green flash |
| `generation_progress` | Both | After each cell or batched | Update progress bar `X of Y cells` |
| `generation_complete` | Both | All cells done | Show summary toast, re-enable UI |
| `generation_error` | Both | On LLM error or cancellation | Highlight failed cell, show error toast |
| `task_cancelled` | Global Event | User cancels mid-generation | Update task state, stop progress |
| `cell_edited` | Global Event | User manually edits a cell | Sync state across windows |

### Dual-Path Architecture Recommendation

For LLM generation, use **two parallel communication paths**:

```
┌─────────────┐         Channel<T>         ┌──────────────┐
│             │◄────── per-cell data ──────│              │
│  React UI   │         (ordered, fast)     │  Rust Backend│
│  (frontend) │                             │  (generation)│
│             │◄───── Global events ───────│              │
└─────────────┘     (notifications)         └──────────────┘
```

- **Channel**: Stream cell-generated events in order, fast delivery for UI updates
- **Global Events**: Side-channel notifications (completion, errors, cancellation) that multiple components may need

---

## 3. Payload Struct Designs

### 3.1 CellUpdate (via Channel — primary streaming path)

```rust
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CellUpdate {
    pub grid_id: String,
    pub row: usize,
    pub col_key: String,
    pub value: String,
    pub raw_value: String,
    pub status: CellStatus,
    pub tokens_used: Option<u32>,
    pub duration_ms: Option<u64>,
}
```

- Used for each individual cell completion
- `value` is the extracted/parsed value from LLM output
- `raw_value` is the raw LLM response text
- `tokens_used` for cost tracking
- `duration_ms` for per-cell latency visibility

### 3.2 GenerationProgress (Channel + Global Event)

```rust
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GenerationProgress {
    pub task_id: String,
    pub grid_id: String,
    pub completed: usize,
    pub total: usize,
    pub current_cell: Option<String>,  // e.g. "Row 3, Column 'email'"
    pub total_tokens_used: u64,
    pub estimated_cost: Option<f64>,
}
```

### 3.3 GenerationComplete (Channel + Global Event)

```rust
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GenerationComplete {
    pub task_id: String,
    pub grid_id: String,
    pub total_cells: usize,
    pub successful: usize,
    pub failed: usize,
    pub total_duration_ms: u64,
    pub total_tokens_used: u64,
    pub estimated_cost: Option<f64>,
    pub completed_at: String,  // ISO 8601
}
```

### 3.4 GenerationError (Channel + Global Event)

```rust
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GenerationError {
    pub task_id: String,
    pub grid_id: String,
    pub row: Option<usize>,
    pub col_key: Option<String>,
    pub message: String,
    pub error_kind: ErrorKind,
}
```

### 3.5 Unified Channel Event Enum (Tagged Union)

For the Channel API, use a **tagged union enum** with `#[serde(tag = "event", content = "data")]`:

```rust
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase", tag = "event", content = "data")]
pub enum GenerationStreamEvent {
    CellUpdate(CellUpdateData),
    Progress(ProgressData),
    Complete(CompleteData),
    Error(ErrorData),
}
```

This gives frontend a clean discriminated union to switch on `event`:

```typescript
type GenerationStreamEvent =
  | { event: 'cellUpdate'; data: { row: number; colKey: string; value: string; ... } }
  | { event: 'progress'; data: { completed: number; total: number; ... } }
  | { event: 'complete'; data: { totalCells: number; ... } }
  | { event: 'error'; data: { message: string; ... } };
```

### 3.6 Global Event Payloads (Lightweight)

Global events should be lightweight — notifications, not data carriers:

```rust
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CellUpdatedNotification {
    pub grid_id: String,
    pub row: usize,
    pub col_key: String,
    pub status: String,  // "generated", "edited", "failed"
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GenerationCompleteNotification {
    pub task_id: String,
    pub grid_id: String,
    pub status: String,  // "completed", "cancelled", "failed"
    pub summary: String, // "Generated 45 of 50 cells (5 failed)"
}
```

---

## 4. Rust Emit Patterns

### 4.1 Basic Global Emit

```rust
use tauri::{AppHandle, Emitter};
use serde::Serialize;

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CellUpdatedNotification {
    pub grid_id: String,
    pub row: usize,
    pub col_key: String,
    pub status: String,
}

#[tauri::command]
pub fn save_cell(app: AppHandle, grid_id: String, row: usize, col_key: String) {
    // ... save to DB ...

    let _ = app.emit("hagrid:cell-updated", CellUpdatedNotification {
        grid_id,
        row,
        col_key,
        status: "edited".into(),
    });
}
```

### 4.2 Webview-Specific Emit (emit_to)

```rust
use tauri::Emitter;

#[tauri::command]
pub fn notify_specific_window(app: AppHandle, task_id: String) {
    let _ = app.emit_to("main", "hagrid:task-cancelled", &task_id);
}
```

### 4.3 Emit from a Background Task (tokio::spawn)

This is the critical pattern for LLM generation. Must clone everything needed:

```rust
use tauri::{AppHandle, Emitter};
use tokio::sync::Mutex;
use std::sync::Arc;

#[tauri::command]
pub async fn generate_cells(
    app: AppHandle,
    state: State<'_, AppState>,
    grid_id: String,
    rows: Vec<usize>,
    columns: Vec<String>,
    on_event: Channel<GenerationStreamEvent>,
) -> Result<String, String> {
    let task_id = uuid::Uuid::new_v4().to_string();
    let app_clone = app.clone();
    let grid_id_clone = grid_id.clone();
    let db = state.db.clone();  // Arc<Mutex<...>>
    let tasks = state.generation_tasks.clone();

    tokio::spawn(async move {
        // ... do LLM calls ...

        // PER-CELL: send via Channel (fast, ordered)
        let _ = on_event.send(GenerationStreamEvent::CellUpdate(cell_data));

        // NOTIFICATION: emit global event for other components
        let _ = app_clone.emit("hagrid:cell-updated", notification);

        // PROGRESS: send via Channel
        let _ = on_event.send(GenerationStreamEvent::Progress(progress_data));

        // ON COMPLETE: both channel + global event
        let _ = on_event.send(GenerationStreamEvent::Complete(complete_data));
        let _ = app_clone.emit("hagrid:generation-complete", complete_notification);
    });

    Ok(task_id)
}
```

### 4.4 Thread Safety Considerations

- `AppHandle` implements `Clone + Send + Sync` — safe to pass into `tokio::spawn`
- Payloads must be `Clone` because they may need to be cloned internally by Tauri's event system
- Always use `let _ = emitter.emit(...)` to ignore errors (event system returns `Result`)
- Use `.unwrap()` only in tests or setup code

### 4.5 Cancellation Pattern

For the cancel mechanism, store cancellation state in `Arc<Mutex<HashMap<String, GenerationTask>>>`:

```rust
// Cancel command
#[tauri::command]
pub async fn cancel_generation(
    state: State<'_, AppState>,
    task_id: String,
) -> Result<(), String> {
    let mut tasks = state.generation_tasks.lock().await;
    match tasks.get_mut(&task_id) {
        Some(task) => {
            task.cancelled = true;
            Ok(())
        }
        None => Err("Task not found".into()),
    }
}

// In the generation loop — check between cells
{
    let tasks_lock = tasks.lock().await;
    if let Some(task) = tasks_lock.get(&task_id_clone) {
        if task.cancelled {
            let _ = on_event.send(GenerationStreamEvent::Error(error_data));
            return;
        }
    }
}
```

---

## 5. Frontend Listen Patterns

### 5.1 Global Event Listener (React Hook)

```typescript
// src/hooks/useTauriEvent.ts
import { useEffect } from 'react';
import { listen, UnlistenFn } from '@tauri-apps/api/event';

export function useTauriEvent<T>(
  eventName: string,
  handler: (payload: T) => void,
  deps: any[] = []
) {
  useEffect(() => {
    let unlisten: UnlistenFn;
    const setup = async () => {
      unlisten = await listen<T>(eventName, (event) => {
        handler(event.payload);
      });
    };
    setup();
    return () => {
      unlisten?.();
    };
  }, [eventName, ...deps]);
}
```

### 5.2 Usage in Grid Component

```typescript
// In a TanStack Table component
import { useTauriEvent } from '../hooks/useTauriEvent';

interface CellUpdatedPayload {
  gridId: string;
  row: number;
  colKey: string;
  status: string;
}

function GridTable({ gridId }: { gridId: string }) {
  useTauriEvent<CellUpdatedPayload>(
    'hagrid:cell-updated',
    (payload) => {
      if (payload.gridId === gridId) {
        // Trigger TanStack table re-render for this cell
        queryClient.invalidateQueries({ queryKey: ['grid', gridId] });
      }
    },
    [gridId]
  );

  // ... TanStack Table setup
}
```

### 5.3 Generation Progress Listener

```typescript
interface GenerationProgressPayload {
  taskId: string;
  completed: number;
  total: number;
  currentCell?: string;
  totalTokensUsed: number;
  estimatedCost?: number;
}

function GenerationProgressBar({ taskId }: { taskId: string }) {
  const [progress, setProgress] = useState({ completed: 0, total: 0 });

  useTauriEvent<GenerationProgressPayload>(
    'hagrid:generation-progress',
    (payload) => {
      if (payload.taskId === taskId) {
        setProgress({
          completed: payload.completed,
          total: payload.total,
        });
      }
    },
    [taskId]
  );

  return <ProgressBar value={progress.completed} max={progress.total} />;
}
```

### 5.4 One-Shot Listener with `once()`

```typescript
import { once } from '@tauri-apps/api/event';

// Called once when generation completes
const unlisten = await once<GenerationCompletePayload>(
  'hagrid:generation-complete',
  (event) => {
    showSuccessToast(`Generated ${event.payload.totalCells} cells`);
  }
);
```

### 5.5 Cleanup Best Practices

```typescript
// Always clean up listeners on unmount!
useEffect(() => {
  let unlisten: UnlistenFn | undefined;

  const setup = async () => {
    unlisten = await listen('hagrid:some-event', handler);
  };
  setup();

  return () => {
    if (unlisten) unlisten();
    // ALSO: if using queryClient, don't forget cleanup
  };
}, []);
```

**Important**: SPA routers do NOT auto-unregister listeners on page navigation. Always call `unlisten()` in useEffect cleanup.

### 5.6 Frontend-to-Rust Events

```typescript
import { emit } from '@tauri-apps/api/event';

// Emit from frontend to Rust
await emit('hagrid:user-action', {
  action: 'cancel-generation',
  taskId: 'abc-123',
});
```

---

## 6. Tauri Channel API (Preferred for Streaming)

### 6.1 What is the Channel API?

`Channel<T>` is a Tauri 2.0 IPC primitive designed specifically for **ordered, high-throughput streaming** from Rust commands to the frontend.

**Official Tauri Docs:**
> "Channels are designed to be fast and deliver ordered data. They are used internally for streaming operations such as download progress, child process output and WebSocket messages."

### 6.2 Rust Side: Command with Channel Parameter

```rust
use tauri::ipc::Channel;
use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase", tag = "event", content = "data")]
pub enum GenerationStreamEvent {
    CellUpdate(CellUpdateData),
    Progress(ProgressData),
    Complete(CompleteData),
    Error(ErrorData),
}

#[tauri::command]
pub async fn generate_cells(
    state: State<'_, AppState>,
    app: AppHandle,
    grid_id: String,
    rows: Vec<usize>,
    columns: Vec<String>,
    prompt: String,
    on_event: Channel<GenerationStreamEvent>,  // ← Tauri auto-creates this bridge
) -> Result<String, String> {
    let task_id = uuid::Uuid::new_v4().to_string();
    let total = rows.len() * columns.len();

    // Send initial progress
    let _ = on_event.send(GenerationStreamEvent::Progress(
        ProgressData { completed: 0, total, .. }
    ));

    // Spawn background generation
    let tasks = state.generation_tasks.clone();
    tokio::spawn(async move {
        for &row in &rows {
            for col in &columns {
                // Check cancellation
                if is_cancelled(&tasks, &task_id).await {
                    let _ = on_event.send(GenerationStreamEvent::Error(
                        ErrorData { message: "Cancelled".into(), .. }
                    ));
                    return;
                }

                // Call LLM → get value
                let result = llm_call(&prompt, row, col).await;

                match result {
                    Ok(value) => {
                        // Stream cell update via Channel
                        let _ = on_event.send(GenerationStreamEvent::CellUpdate(
                            CellUpdateData { row, col_key: col, value, .. }
                        ));
                    }
                    Err(e) => {
                        let _ = on_event.send(GenerationStreamEvent::Error(
                            ErrorData { row: Some(row), col_key: Some(col), message: e, .. }
                        ));
                    }
                }

                // Send progress
                completed += 1;
                let _ = on_event.send(GenerationStreamEvent::Progress(
                    ProgressData { completed, total, .. }
                ));
            }
        }

        // Send completion
        let _ = on_event.send(GenerationStreamEvent::Complete(
            CompleteData { total_cells: total, .. }
        ));
    });

    Ok(task_id)
}
```

### 6.3 Frontend Side: Channel Usage

```typescript
import { invoke, Channel } from '@tauri-apps/api/core';

// TypeScript types matching the Rust enum
type GenerationStreamEvent =
  | { event: 'cellUpdate'; data: CellUpdateData }
  | { event: 'progress'; data: ProgressData }
  | { event: 'complete'; data: CompleteData }
  | { event: 'error'; data: ErrorData };

interface CellUpdateData {
  row: number;
  colKey: string;
  value: string;
  rawValue: string;
  status: string;
  tokensUsed?: number;
  durationMs?: number;
}

interface ProgressData {
  completed: number;
  total: number;
  currentCell?: string;
  totalTokensUsed: number;
  estimatedCost?: number;
}

interface CompleteData {
  totalCells: number;
  successful: number;
  failed: number;
  totalDurationMs: number;
  totalTokensUsed: number;
  estimatedCost?: number;
}

interface ErrorData {
  row?: number;
  colKey?: string;
  message: string;
  errorKind: string;
}

// Usage in a React component
async function startGeneration(gridId: string, rows: number[], columns: string[], prompt: string) {
  const onEvent = new Channel<GenerationStreamEvent>();

  onEvent.onmessage = (message: GenerationStreamEvent) => {
    switch (message.event) {
      case 'cellUpdate':
        // Update single cell in TanStack Table
        updateCellInTable(message.data);
        break;
      case 'progress':
        setProgress(message.data.completed, message.data.total);
        break;
      case 'complete':
        showSuccessToast(`Generated ${message.data.totalCells} cells`);
        break;
      case 'error':
        showErrorToast(message.data.message);
        highlightFailedCell(message.data);
        break;
    }
  };

  return await invoke<string>('generate_cells', {
    gridId,
    rows,
    columns,
    prompt,
    onEvent,  // ← Pass the channel as a command argument
  });
}
```

### 6.4 Channel Lifecycle

- Channel is created on the frontend `new Channel<T>()`
- Passed as an argument to a Tauri command
- Tauri bridges it automatically — the Rust side receives a `Channel<T>` that can `.send()` data
- The channel lives until the command completes (or the frontend drops the reference)
- Messages are guaranteed in-order
- No explicit cleanup needed — GC handles it

---

## 7. Channel vs Global Events Comparison

| Aspect | Channel (`Channel<T>`) | Global Events (`emit()`) |
|--------|----------------------|--------------------------|
| **Performance** | Fast, ordered, optimized for streaming | Not for high throughput; uses JS eval under the hood |
| **Delivery** | Single receiver (command caller) | All listeners app-wide |
| **Type Safety** | Full type safety (generic `Channel<T>`) | JSON strings, typed via event generic |
| **Message Order** | Guaranteed order | Not guaranteed (async delivery) |
| **Payload Size** | Works well with large messages | Best for small payloads |
| **Use Case** | Streaming LLM output, file download progress, WebSocket data | App-wide notifications, cross-window sync, state change signals |
| **Lifecycle** | Tied to command invocation | App-wide until explicitly unlistened |
| **Capabilities** | Not capability-gated | Can be controlled via permissions |
| **Frontend API** | `new Channel<T>()` + `onmessage` | `listen<T>()` / `once()` |
| **Rust API** | `on_event.send(payload)` | `app_handle.emit(event, payload)` |

### Decision Matrix for Hagrid

| Scenario | Use | Why |
|----------|-----|-----|
| Per-cell LLM result streaming | **Channel** | Fast, ordered, per-invocation lifecycle |
| Progress tracking (same command) | **Channel** | Tightly coupled to the generation task |
| Completion summary | **Both** | Channel for UI callback, event for global status bar |
| Error notification | **Both** | Channel for in-command error, event for toast system |
| Cell edited by user (manual) | **Global Event** | Cross-window sync, multiple components need it |
| Task cancelled notification | **Global Event** | May come from a different command or window |
| Initial state sync on app load | **Global Event** | Broadcast to all components |

### Architecture Rule of Thumb

> **Use Channel for data that belongs to a specific command invocation. Use Global Events for data that needs to reach components outside that invocation's scope.**

For hagrid's generation flow:

```
User clicks "Generate" → invoke('generate_cells', { onEvent: channel })
  ├── Channel: cellUpdate → TanStack cell update (immediate, in-order)
  ├── Channel: progress → Progress bar component
  ├── Channel: complete → Generation complete handler
  ├── Channel: error → Inline error handling
  │
  └── Global Event: cell-updated → Sidebar summary, other windows
  └── Global Event: generation-complete → Status bar, notification system
```

---

## 8. Performance: Batch vs Per-Cell Strategies

### 8.1 Per-Cell Strategy (Default for Hagrid)

```rust
// Send every individual cell result immediately
for cell_result in cells {
    let _ = on_event.send(GenerationStreamEvent::CellUpdate(cell_result));
}
```

**Pros:**
- Lowest latency — UI updates as each cell completes
- Real-time progress for the user
- Works well for small to medium grids (< 100 cells)

**Cons:**
- Higher message overhead (N messages for N cells)
- UI may thrash with rapid updates on large grids
- Frontend needs efficient diffing (TanStack Table handles this well)

**Recommended for hagrid** with cell counts < 500.

### 8.2 Batch Strategy (Configurable for Large Grids)

```rust
const BATCH_SIZE: usize = 10;
let mut batch: Vec<CellUpdateData> = Vec::with_capacity(BATCH_SIZE);

for (i, cell_result) in cells.iter().enumerate() {
    batch.push(cell_result.clone());
    if batch.len() >= BATCH_SIZE || i == cells.len() - 1 {
        let _ = on_event.send(GenerationStreamEvent::BatchCellUpdate(batch.drain(..).collect()));
    }
}
```

**Pros:**
- Fewer IPC messages (N/BATCH_SIZE vs N)
- Better throughput for large grids
- Frontend can batch-reconcile the table

**Cons:**
- Higher latency per cell (waiting for batch to fill)
- More complex frontend processing
- Batch schema adds complexity

**Recommended** for grids > 500 cells or when LLM per-cell latency is very low (< 100ms).

### 8.3 Time-Based Batching (Adaptive)

```rust
use tokio::time::{interval, Duration};

let mut ticker = interval(Duration::from_millis(100));
let mut batch: Vec<CellUpdateData> = Vec::new();

loop {
    tokio::select! {
        result = llm_receiver.recv() => {
            match result {
                Some(data) => batch.push(data),
                None => break, // stream ended
            }
        }
        _ = ticker.tick() => {
            if !batch.is_empty() {
                let _ = on_event.send(GenerationStreamEvent::BatchCellUpdate(
                    batch.drain(..).collect()
                ));
            }
        }
    }
}
// Flush remaining
if !batch.is_empty() {
    let _ = on_event.send(GenerationStreamEvent::BatchCellUpdate(batch));
}
```

**Pros:**
- Adaptive to LLM response speed
- Consistent UI update cadence (e.g., every 100ms)
- Balances latency vs throughput

**Cons:**
- Most complex implementation
- Needs async select! pattern
- Overkill for hagrid at launch

### 8.4 Performance Recommendations for Hagrid

| Grid Size | Strategy | Rationale |
|-----------|----------|-----------|
| < 50 cells | Per-cell, no batch | Minimal cells, real-time is great UX |
| 50–500 cells | Per-cell with throttled progress | Cell updates per-cell, progress every 5 cells |
| 500–5000 cells | Batch of 10–20 | Reduce IPC overhead, update table in chunks |
| > 5000 cells | Batch of 50 + time flush every 200ms | Balance latency and throughput |

**Default recommendation for v1**: Per-cell with progress sent every cell (or every 5th cell for moderate grids). Add batching as a configurable option.

### 8.5 Frontend Update Strategy

For per-cell updates with TanStack Table, use `queryClient.setQueryData` for optimal performance:

```typescript
// Instead of invalidating (which re-renders entire table):
queryClient.setQueryData(['grid', gridId], (old: GridData | undefined) => {
  if (!old) return old;
  const newRows = old.rows.map(row => {
    if (row.index === data.row) {
      return {
        ...row,
        cells: {
          ...row.cells,
          [data.colKey]: {
            value: data.value,
            rawValue: data.rawValue,
            status: data.status,
          },
        },
      };
    }
    return row;
  });
  return { ...old, rows: newRows };
});
```

This triggers a targeted re-render only for the affected cell.

---

## 9. Best Practices for Hagrid Streaming Architecture

### 9.1 Recommended Architecture

```
┌─────────────────────────────────────────────────────────────────┐
│                        React Frontend                          │
│                                                                 │
│  ┌────────────────────┐    ┌──────────────┐    ┌────────────┐  │
│  │  TanStack Table    │    │ Progress Bar │    │ Toast/     │  │
│  │  (per-cell update) │    │ (channel)    │    │ Notifs     │  │
│  └────────┬───────────┘    └──────┬───────┘    │ (events)   │  │
│           │                       │            └──────┬─────┘  │
│           └───────────┬───────────┘                   │        │
│                       │                               │        │
│              Channel<T> messages               Global events  │
└───────────────────────┼───────────────────────────────┼────────┘
                        │                               │
                        ▼                               ▼
┌─────────────────────────────────────────────────────────────────┐
│                         Rust Backend                           │
│                                                                 │
│  ┌─────────────────────────────────────────────────────────┐   │
│  │              StreamingManager                           │   │
│  │  ┌────────────┐  ┌──────────┐  ┌────────────────────┐  │   │
│  │  │ Batch      │  │ Progress │  │ Event Emitter      │  │   │
│  │  │ Executor   │─►│ Aggreg.  │─►│ (Channel + Events) │  │   │
│  │  │ (semaphore)│  │ (tokens, │  │                    │  │   │
│  │  └────────────┘  │ cost)    │  │ ● channel.send()   │  │   │
│  │                  └──────────┘  │ ● app.emit()       │  │   │
│  │                                └────────────────────┘  │   │
│  └─────────────────────────────────────────────────────────┘   │
│                                                                 │
│  ┌─────────────────────────────────────────────────────────┐   │
│  │              LLM Client (reqwest)                       │   │
│  │  ● Concurrent calls with semaphore (max 5-10)          │   │
│  │  ● Response streaming for token-level progress          │   │
│  │  ● Retry with exponential backoff                      │   │
│  └─────────────────────────────────────────────────────────┘   │
└─────────────────────────────────────────────────────────────────┘
```

### 9.2 Key Principles

1. **Channel for streaming, Events for notifications** — Don't use events for high-frequency cell updates.

2. **Send progress with every cell** — Even on error. The frontend should always know the current state.

3. **Cancel is an error event** — When cancelled, send `GenerationStreamEvent::Error` with a cancellation message, then `Complete` with `successful` count.

4. **Atomic per-cell saves** — Each cell is saved to DB before being emitted. If the process crashes mid-generation, completed cells are preserved.

5. **Global events are lightweight** — Keep payloads small. Use them as signals to re-fetch data from Rust commands.

6. **Return task_id immediately** — The `generate_cells` command returns the task ID right away. The channel handles streaming; the task ID enables cancellation.

7. **Capabilities needed** — Ensure `core:event:default` permissions include allow-listen, allow-unlisten, allow-emit, allow-emit-to in capabilities/default.json.

### 9.3 Error Handling Flow

```
User clicks "Generate"
  → invoke('generate_cells', { ...rows, columns, prompt, onEvent })
  → Rust validates grid exists
  → Rust returns task_id immediately
  → Background task starts LLM calls

For each cell:
  ├── Success → channel.send(CellUpdate) → channel.send(Progress)
  │            → app.emit('hagrid:cell-updated', notification)
  ├── LLM Error → channel.send(Error{ row, col, message })
  │              → app.emit('hagrid:cell-updated', { status: 'failed' })
  │              → Continue to next cell (don't abort entire generation)
  └── Cancelled → channel.send(Error{ message: "Cancelled" })
                 → return (abort loop)

After all cells:
  → channel.send(Complete{ totalCells, successful, failed, tokens, cost })
  → app.emit('hagrid:generation-complete', summary)
  → Clean up task from state
```

### 9.4 Testing Event Flows

```typescript
// Frontend: Mock Channel
import { Channel } from '@tauri-apps/api/core';

// In tests, you can create a Channel and inspect messages
const channel = new Channel<GenerationStreamEvent>();
const messages: GenerationStreamEvent[] = [];
channel.onmessage = (msg) => messages.push(msg);

// Invoke the command with the mock channel
// Assert on messages array
```

```rust
// Rust: Test event emission with mock AppHandle
#[cfg(test)]
mod tests {
    use tauri::test::{mock_app, mock_context, NoopAssets};

    #[tokio::test]
    async fn test_generates_events() {
        let app = mock_app(mock_context(NoopAssets));
        let state = make_test_state();
        let channel = Channel::new();

        let result = generate_cells(
            State::from_ref(&state),
            app.handle().clone(),
            "grid-1".into(),
            vec![0, 1],
            vec!["col".into()],
            "prompt".into(),
            channel,
        ).await;

        assert!(result.is_ok());
        // Channel messages are sent to frontend; in tests we verify
        // the task was created and no errors returned.
    }
}
```

---

## 10. Capabilities & Permissions

Add these to `src-tauri/capabilities/default.json` for event system access:

```json
{
  "$schema": "../gen/schemas/desktop-schema.json",
  "identifier": "default",
  "description": "Capability for the main window",
  "windows": ["main"],
  "permissions": [
    "core:default",
    "core:event:default",
    "core:event:allow-listen",
    "core:event:allow-unlisten",
    "core:event:allow-emit",
    "core:event:allow-emit-to",
    "core:window:allow-close",
    "core:window:allow-minimize"
  ]
}
```

The `core:event:default` permission typically covers the basic listen/emit operations, but explicit allow-listen/allow-unlisten/allow-emit may be needed depending on the Tauri version.

---

## Summary

| Concept | Decision for Hagrid |
|---------|-------------------|
| Primary streaming mechanism | **`Channel<T>`** — fast, ordered, per-command lifecycle |
| Global notification mechanism | **`app.emit()`** — lightweight cross-component signals |
| Per-cell update path | Channel `CellUpdate` → TanStack table `setQueryData` |
| Progress tracking | Both: Channel for caller UI, event for global status bar |
| Default batch strategy | **Per-cell** (no batching) for v1; configurable batch size |
| Error handling | Per-cell errors don't abort; aggregate in completion event |
| Cancellation | Check `cancelled` flag between cells; send error + return |
| Event naming | `hagrid:cell-updated`, `hagrid:generation-complete`, etc. |
| Payload format | `#[serde(rename_all = "camelCase")]` for JS compatibility |
| Frontend cleanup | Always `unlisten()` in useEffect return |
| Task ID pattern | Return `task_id` immediately for cancellation reference |

---

**See also:**
- `/app/data/workspace/hagrid/research/code/tauri-commands.rs` — existing command patterns
- `/app/data/workspace/hagrid/research/code/streaming-events.rs` — Rust streaming module implementation
- `/app/data/workspace/hagrid/research/tauri-scaffold.md` — project scaffold, state management, plugin setup
- Official Tauri 2.0 docs: https://v2.tauri.app/develop/calling-frontend/
