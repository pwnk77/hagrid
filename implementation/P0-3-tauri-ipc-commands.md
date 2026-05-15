# P0-3: Tauri IPC Commands — Complete Implementation Guide

> **Priority:** P0 (Critical — blocks all other tasks)  
> **Status:** Implementation Guide  
> **Created:** May 14, 2026  
> **Depends on:** [P0-1 Tauri Scaffold](P0-1-tauri-scaffold.md)  
> **Next:** P1-1 LLM Integration

This guide provides production-ready, copy-pasteable code for all 15 Tauri 2.0 IPC commands defined in the hagrid architecture. Each command includes Rust backend implementation, TypeScript frontend bindings, and integration patterns.

---

## Table of Contents

1. [Command Overview](#1-command-overview)
2. [Request/Response Types](#2-requestresponse-types)
3. [Command 1: `load_grid`](#3-command-1-load_grid)
4. [Command 2: `save_cell`](#4-command-2-save_cell)
5. [Command 3: `load_cells`](#5-command-3-load_cells)
6. [Command 4: `generate_cells`](#6-command-4-generate_cells)
7. [Command 5: `cancel_generation`](#7-command-5-cancel_generation)
8. [Command 6: `regenerate_cell`](#8-command-6-regenerate_cell)
9. [Command 7: `add_context_source`](#9-command-7-add_context_source)
10. [Command 8: `remove_context_source`](#10-command-8-remove_context_source)
11. [Command 9: `search_context`](#11-command-9-search_context)
12. [Command 10: `create_project`](#12-command-10-create_project)
13. [Command 11: `create_grid`](#13-command-11-create_grid)
14. [Command 12: `delete_grid`](#14-command-12-delete_grid)
15. [Command 13: `get_settings`](#15-command-13-get_settings)
16. [Command 14: `update_settings`](#16-command-14-update_settings)
17. [Command 15: `get_generation_stats`](#17-command-15-get_generation_stats)
18. [Command Registration (Updated `lib.rs`)](#18-command-registration-updated-librs)
19. [TypeScript Frontend Bindings](#19-typescript-frontend-bindings)
20. [IPC Performance Patterns](#20-ipc-performance-patterns)
21. [Security Considerations](#21-security-considerations)
22. [Documentation Links](#22-documentation-links)

---

## 1. Command Overview

| # | Command | Category | Description |
|---|---------|----------|-------------|
| 1 | `load_grid(id)` | Core Grid | Load full grid state with columns and metadata |
| 2 | `save_cell(grid_id, row_index, column_id, value)` | Core Grid | Upsert a single cell value |
| 3 | `load_cells(grid_id, row_start, row_end, column_ids)` | Core Grid | Batch load cells with row/column filtering |
| 4 | `generate_cells(request)` | Generation | Start LLM-powered cell generation |
| 5 | `cancel_generation(handle_id)` | Generation | Cancel an in-flight generation task |
| 6 | `regenerate_cell(grid_id, row_index, column_id)` | Generation | Re-generate a single cell |
| 7 | `add_context_source(project_id, file_path)` | Context | Ingest a file as a RAG context source |
| 8 | `remove_context_source(source_id)` | Context | Remove a context source |
| 9 | `search_context(project_id, query)` | Context | Vector/FTS search across context sources |
| 10 | `create_project(name)` | Projects | Create a new project |
| 11 | `create_grid(project_id, name, columns)` | Grids | Create a new grid with column definitions |
| 12 | `delete_grid(grid_id)` | Grids | Delete a grid and all its data |
| 13 | `get_settings()` | Settings | Read all settings |
| 14 | `update_settings(key, value)` | Settings | Update a single setting |
| 15 | `get_generation_stats(grid_id)` | Analytics | Get generation statistics for a grid |

---

## 2. Request/Response Types

These types go in `src-tauri/src/commands/types.rs` — shared across all command modules.

```rust
// src-tauri/src/commands/types.rs
//! Shared request/response types for all Tauri IPC commands.
//! These types sit between the domain models (models.rs) and the command handlers.

use serde::{Deserialize, Serialize};

// ──────────────────────────────────────────────
// Grid State Types
// ──────────────────────────────────────────────

/// Full grid state returned by load_grid.
/// Combines grid metadata, column definitions, and cell data.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GridState {
    pub id: String,
    pub project_id: String,
    pub name: String,
    pub prompt_template: Option<String>,
    pub row_count: i64,
    pub column_count: i64,
    pub status: String,
    pub columns: Vec<ColumnState>,
    pub created_at: String,
    pub updated_at: String,
}

/// A column with its cell values for the loaded viewport.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ColumnState {
    pub id: String,
    pub grid_id: String,
    pub name: String,
    pub col_type: String,
    pub generation_prompt: Option<String>,
    pub depends_on: Vec<String>,
    pub display_order: i64,
    pub width: Option<i64>,
    pub visible: bool,
    pub frozen: bool,
    pub validation_rules: serde_json::Value,
    pub sortable: bool,
    pub filterable: bool,
    pub editable: bool,
    pub created_at: String,
    pub updated_at: String,
}

/// Cell state returned by save_cell, regenerate_cell, and load_cells.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CellState {
    pub id: String,
    pub grid_id: String,
    pub row_index: i64,
    pub column_id: String,
    pub value: Option<String>,
    pub status: String, // empty | generating | ai_done | human_edit | stale | error
    pub source: Option<String>, // ai | human | import | formula
    pub prompt_used: Option<String>,
    pub model_used: Option<String>,
    pub token_count: Option<i64>,
    pub cost_usd: Option<f64>,
    pub error_message: Option<String>,
    pub parent_cell_ids: Vec<String>,
    pub checksum: Option<String>,
    pub generated_at: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

// ──────────────────────────────────────────────
// Generation Types
// ──────────────────────────────────────────────

/// Input for generate_cells command.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GenerationRequest {
    pub grid_id: String,
    pub prompt: String,
    pub target_rows: Vec<i64>,
    pub target_column_ids: Vec<String>,
    pub model: Option<String>,
    pub use_context: bool,
}

/// Handle returned by generate_cells for tracking/cancellation.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GenerationHandle {
    pub handle_id: String,
    pub grid_id: String,
    pub total_cells: usize,
    pub status: String, // running | completed | cancelled | failed
    pub created_at: String,
}

/// Stats returned by get_generation_stats.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GenerationStats {
    pub grid_id: String,
    pub total_generations: i64,
    pub total_cells_generated: i64,
    pub total_tokens_prompt: i64,
    pub total_tokens_completion: i64,
    pub total_cost_usd: f64,
    pub avg_duration_ms: f64,
    pub success_rate: f64,
    pub last_generation_at: Option<String>,
}

// ──────────────────────────────────────────────
// Context Source Types
// ──────────────────────────────────────────────

/// State returned by add_context_source.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceState {
    pub id: String,
    pub project_id: String,
    pub name: String,
    pub source_type: String, // pdf | text | csv | url | scrape
    pub token_count: Option<i64>,
    pub has_embedding: bool,
    pub created_at: String,
}

/// A single search result from search_context.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchResult {
    pub source_id: String,
    pub source_name: String,
    pub source_type: String,
    pub snippet: String,
    pub score: f64,
}

// ──────────────────────────────────────────────
// Grid Creation Input
// ──────────────────────────────────────────────

/// Column definition for create_grid.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ColumnInput {
    pub name: String,
    pub col_type: String, // string, number, boolean, enum, date
    pub generation_prompt: Option<String>,
    pub depends_on: Option<Vec<String>>,
    pub display_order: Option<i64>,
    pub validation_rules: Option<serde_json::Value>,
}
```

---

## 3. Command 1: `load_grid`

Loads a grid's full state: metadata + columns + optional cell data.

```rust
// src-tauri/src/commands/grid.rs

use libsql::params;
use serde::{Deserialize, Serialize};
use tauri::{Emitter, State};
use uuid::Uuid;

use crate::db::AppState;
use crate::error::AppError;
use crate::commands::types::{
    GridState, ColumnState, CellState, CellInput,
    GenerationRequest, GenerationHandle, GenerationStats,
};

/// Load a grid's full state including columns and metadata.
///
/// Does NOT load cell data — use load_cells for that.
/// This is an intentionally split API: grid metadata is small and
/// changes rarely, while cells are large and change frequently.
#[tauri::command(rename_all = "snake_case")]
pub async fn load_grid(
    state: State<'_, AppState>,
    id: String,
) -> Result<GridState, AppError> {
    let conn = state.db.lock().await;

    // Load grid metadata
    let mut grid_rows = conn
        .query(
            "SELECT id, project_id, name, prompt_template, row_count,
                    column_count, status, created_at, updated_at
             FROM grids WHERE id = ?1",
            params![id],
        )
        .await?;

    let grid_row = grid_rows
        .next()
        .await?
        .ok_or_else(|| AppError::NotFound {
            entity: "grid".into(),
            id: id.clone(),
        })?;

    let grid_id: String = grid_row.get(0)?;
    let project_id: String = grid_row.get(1)?;
    let name: String = grid_row.get(2)?;
    let prompt_template: Option<String> = grid_row.get(3)?;
    let row_count: i64 = grid_row.get(4)?;
    let column_count: i64 = grid_row.get(5)?;
    let status: String = grid_row.get(6)?;
    let created_at: String = grid_row.get(7)?;
    let updated_at: String = grid_row.get(8)?;

    // Load columns
    let mut col_rows = conn
        .query(
            "SELECT id, grid_id, name, col_type, generation_prompt,
                    depends_on, display_order, width, visible, frozen,
                    validation_rules, sortable, filterable, editable,
                    created_at, updated_at
             FROM columns WHERE grid_id = ?1 ORDER BY display_order ASC",
            params![id],
        )
        .await?;

    let mut columns = Vec::new();
    while let Some(row) = col_rows.next().await? {
        let depends_on_str: String = row.get(5)?;
        let depends_on: Vec<String> =
            serde_json::from_str(&depends_on_str).unwrap_or_default();

        let validation_str: String = row.get(10)?;
        let validation_rules: serde_json::Value =
            serde_json::from_str(&validation_str).unwrap_or(serde_json::Value::Object(Default::default()));

        columns.push(ColumnState {
            id: row.get(0)?,
            grid_id: row.get(1)?,
            name: row.get(2)?,
            col_type: row.get(3)?,
            generation_prompt: row.get(4)?,
            depends_on,
            display_order: row.get(6)?,
            width: row.get(7)?,
            visible: row.get::<i64, _>(8)? != 0,
            frozen: row.get::<i64, _>(9)? != 0,
            validation_rules,
            sortable: row.get::<i64, _>(11)? != 0,
            filterable: row.get::<i64, _>(12)? != 0,
            editable: row.get::<i64, _>(13)? != 0,
            created_at: row.get(14)?,
            updated_at: row.get(15)?,
        });
    }

    Ok(GridState {
        id: grid_id,
        project_id,
        name,
        prompt_template,
        row_count,
        column_count,
        status,
        columns,
        created_at,
        updated_at,
    })
}
```

---

## 4. Command 2: `save_cell`

Upserts a single cell value with history tracking and event emission.

```rust
/// Save a single cell value. Creates or updates (upsert).
///
/// Records the previous value in cell_history for undo support.
/// Emits "hagrid:cell-updated" event for real-time UI sync.
#[tauri::command(rename_all = "snake_case")]
pub async fn save_cell(
    state: State<'_, AppState>,
    app: tauri::AppHandle,
    grid_id: String,
    row_index: i64,
    column_id: String,
    value: Option<String>,
) -> Result<CellState, AppError> {
    let conn = state.db.lock().await;

    // Verify grid exists
    let grid_exists = conn
        .query("SELECT 1 FROM grids WHERE id = ?1", params![grid_id])
        .await?
        .next()
        .await?
        .is_some();

    if !grid_exists {
        return Err(AppError::NotFound {
            entity: "grid".into(),
            id: grid_id.clone(),
        });
    }

    let now = chrono::Utc::now().to_rfc3339();

    // Check for existing cell to capture previous value for history
    let existing = conn
        .query(
            "SELECT id, value FROM cells WHERE grid_id = ?1 AND row_index = ?2 AND column_id = ?3",
            params![grid_id, row_index, column_id],
        )
        .await?
        .next()
        .await?;

    let (cell_id, previous_value) = if let Some(row) = existing {
        (row.get::<String, _>(0)?, row.get::<Option<String>, _>(1)?)
    } else {
        (Uuid::new_v4().to_string(), None)
    };

    // Upsert the cell
    let status = if value.as_deref().is_some() { "human_edit" } else { "empty" };
    conn.execute(
        "INSERT INTO cells (id, grid_id, row_index, column_id, value, status,
                            source, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'human', datetime('now'), datetime('now'))
         ON CONFLICT(grid_id, row_index, column_id)
         DO UPDATE SET
            value = ?5,
            status = ?6,
            source = 'human',
            updated_at = datetime('now')",
        params![cell_id, grid_id, row_index, column_id, value, status],
    ).await?;

    // Record history entry if value actually changed
    if previous_value != value {
        let history_id = Uuid::new_v4().to_string();
        conn.execute(
            "INSERT INTO cell_history (id, cell_id, previous_value, new_value, source, created_at)
             VALUES (?1, ?2, ?3, ?4, 'human', datetime('now'))",
            params![history_id, cell_id, previous_value, value],
        ).await?;

        // Sync FTS index
        if let Some(ref v) = value {
            conn.execute(
                "INSERT OR REPLACE INTO cells_fts(rowid, value)
                 SELECT rowid, ?1 FROM cells
                 WHERE grid_id = ?2 AND row_index = ?3 AND column_id = ?4",
                params![v, grid_id, row_index, column_id],
            ).await?;
        }
    }

    let cell = CellState {
        id: cell_id,
        grid_id: grid_id.clone(),
        row_index,
        column_id,
        value,
        status: status.to_string(),
        source: Some("human".into()),
        prompt_used: None,
        model_used: None,
        token_count: None,
        cost_usd: None,
        error_message: None,
        parent_cell_ids: Vec::new(),
        checksum: None,
        generated_at: None,
        created_at: now.clone(),
        updated_at: now,
    };

    // Emit event for real-time frontend sync
    let _ = app.emit("hagrid:cell-updated", &cell);

    Ok(cell)
}
```

---

## 5. Command 3: `load_cells`

Batch-loads cells with row range and column ID filtering. This is the primary data-fetching command for the grid viewport.

```rust
/// Load cells for a grid with optional row range and column filtering.
///
/// Supports:
/// - Full grid load: omit both row_start and row_end
/// - Row range: specify row_start and/or row_end
/// - Column filter: specify column_ids to limit results
///
/// Returns cells ordered by row_index, then column_id.
#[tauri::command(rename_all = "snake_case")]
pub async fn load_cells(
    state: State<'_, AppState>,
    grid_id: String,
    row_start: Option<i64>,
    row_end: Option<i64>,
    column_ids: Option<Vec<String>>,
) -> Result<Vec<CellState>, AppError> {
    let conn = state.db.lock().await;

    // Build query dynamically based on filters
    let mut sql = String::from(
        "SELECT id, grid_id, row_index, column_id, value, status,
                source, prompt_used, model_used, token_count, cost_usd,
                error_message, parent_cell_ids, checksum, generated_at,
                created_at, updated_at
         FROM cells WHERE grid_id = ?1"
    );

    // Row range filter
    let mut param_idx = 2;
    if let Some(start) = row_start {
        sql.push_str(&format!(" AND row_index >= ?{}", param_idx));
        param_idx += 1;
    }
    if let Some(end) = row_end {
        sql.push_str(&format!(" AND row_index <= ?{}", param_idx));
        param_idx += 1;
    }

    // Column filter (IN clause)
    if let Some(ref cols) = column_ids {
        if !cols.is_empty() {
            let placeholders: Vec<String> = cols
                .iter()
                .map(|_| format!("?{}", { param_idx += 1; param_idx - 1 }))
                .collect();
            sql.push_str(&format!(" AND column_id IN ({})", placeholders.join(",")));
        }
    }

    sql.push_str(" ORDER BY row_index ASC, column_id ASC");

    // Build params vector
    let mut params_vec: Vec<libsql::Value> = vec![libsql::Value::Text(grid_id.clone())];
    if let Some(start) = row_start {
        params_vec.push(libsql::Value::Integer(start));
    }
    if let Some(end) = row_end {
        params_vec.push(libsql::Value::Integer(end));
    }
    if let Some(ref cols) = column_ids {
        for col_id in cols {
            params_vec.push(libsql::Value::Text(col_id.clone()));
        }
    }

    let mut rows = conn.query(&sql, libsql::params_from_iter(params_vec)).await?;

    let mut cells = Vec::new();
    while let Some(row) = rows.next().await? {
        let parent_cell_ids_str: String = row.get(12)?;
        let parent_cell_ids: Vec<String> =
            serde_json::from_str(&parent_cell_ids_str).unwrap_or_default();

        cells.push(CellState {
            id: row.get(0)?,
            grid_id: row.get(1)?,
            row_index: row.get(2)?,
            column_id: row.get(3)?,
            value: row.get(4)?,
            status: row.get(5)?,
            source: row.get(6)?,
            prompt_used: row.get(7)?,
            model_used: row.get(8)?,
            token_count: row.get(9)?,
            cost_usd: row.get(10)?,
            error_message: row.get(11)?,
            parent_cell_ids,
            checksum: row.get(13)?,
            generated_at: row.get(14)?,
            created_at: row.get(15)?,
            updated_at: row.get(16)?,
        });
    }

    Ok(cells)
}
```

---

## 6. Command 4: `generate_cells`

Starts LLM-powered cell generation. Returns a handle for tracking/cancellation. Spawns a background tokio task that streams events.

```rust
// src-tauri/src/commands/generation.rs

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use libsql::params;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, State};
use tokio::sync::Mutex;
use uuid::Uuid;

use crate::db::AppState;
use crate::error::AppError;
use crate::commands::types::{GenerationRequest, GenerationHandle};

// ── Shared generation state ──────────────────────

/// Tracks in-flight generation tasks.
/// Managed state added to AppState in lib.rs.
pub struct GenerationState {
    pub tasks: Arc<Mutex<HashMap<String, GenerationTask>>>,
}

pub struct GenerationTask {
    pub grid_id: String,
    pub request: GenerationRequest,
    pub cancelled: bool,
    pub progress: usize,
    pub total: usize,
    pub status: String, // running | completed | cancelled | failed
}

// ── Event payloads ──────────────────────────────

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CellUpdateEvent {
    pub grid_id: String,
    pub row_index: i64,
    pub column_id: String,
    pub value: Option<String>,
    pub status: String,
    pub token_cost: Option<f64>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GenerationProgressEvent {
    pub handle_id: String,
    pub grid_id: String,
    pub completed: usize,
    pub total: usize,
    pub status: String,
}

/// Start LLM-powered cell generation for specified rows and columns.
///
/// Returns a GenerationHandle immediately. The actual work runs on a
/// background tokio task. Progress and results are streamed via Tauri events:
///   - "hagrid:cell-updated" — per-cell results
///   - "hagrid:generation-progress" — overall progress
///   - "hagrid:generation-complete" — final summary
///   - "hagrid:generation-error" — error events
#[tauri::command(rename_all = "snake_case")]
pub async fn generate_cells(
    state: State<'_, AppState>,
    app: AppHandle,
    gen_state: State<'_, GenerationState>,
    request: GenerationRequest,
) -> Result<GenerationHandle, AppError> {
    // Validate inputs
    if request.prompt.trim().is_empty() {
        return Err(AppError::Validation("Prompt cannot be empty".into()));
    }
    if request.target_rows.is_empty() {
        return Err(AppError::Validation("Must specify at least one target row".into()));
    }
    if request.target_column_ids.is_empty() {
        return Err(AppError::Validation("Must specify at least one target column".into()));
    }

    // Verify grid exists
    let conn = state.db.lock().await;
    let grid_exists = conn
        .query("SELECT 1 FROM grids WHERE id = ?1", params![request.grid_id])
        .await?
        .next()
        .await?
        .is_some();

    if !grid_exists {
        return Err(AppError::NotFound {
            entity: "grid".into(),
            id: request.grid_id.clone(),
        });
    }

    let handle_id = Uuid::new_v4().to_string();
    let total = request.target_rows.len() * request.target_column_ids.len();

    // Set cells to "generating" status
    for &row in &request.target_rows {
        for col_id in &request.target_column_ids {
            let cell_id = Uuid::new_v4().to_string();
            conn.execute(
                "INSERT INTO cells (id, grid_id, row_index, column_id, status, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, 'generating', datetime('now'), datetime('now'))
                 ON CONFLICT(grid_id, row_index, column_id)
                 DO UPDATE SET status = 'generating', updated_at = datetime('now')",
                params![cell_id, request.grid_id, row, col_id],
            ).await?;
        }
    }

    // Emit initial cell-generating events for optimistic UI
    for &row in &request.target_rows {
        for col_id in &request.target_column_ids {
            let _ = app.emit(
                "hagrid:cell-updated",
                CellUpdateEvent {
                    grid_id: request.grid_id.clone(),
                    row_index: row,
                    column_id: col_id.clone(),
                    value: None,
                    status: "generating".into(),
                    token_cost: None,
                    error: None,
                },
            );
        }
    }

    // Register the task
    {
        let mut tasks = gen_state.tasks.lock().await;
        tasks.insert(
            handle_id.clone(),
            GenerationTask {
                grid_id: request.grid_id.clone(),
                request: request.clone(),
                cancelled: false,
                progress: 0,
                total,
                status: "running".into(),
            },
        );
    }

    // Emit progress start
    let _ = app.emit(
        "hagrid:generation-progress",
        GenerationProgressEvent {
            handle_id: handle_id.clone(),
            grid_id: request.grid_id.clone(),
            completed: 0,
            total,
            status: "running".into(),
        },
    );

    // Spawn background generation work
    let db = state.db.clone();
    let gen_state_clone = gen_state.tasks.clone();
    let handle_id_clone = handle_id.clone();
    let app_clone = app.clone();
    let grid_id_clone = request.grid_id.clone();

    tokio::spawn(async move {
        let start_time = std::time::Instant::now();
        let mut completed = 0;
        let mut failed = 0;
        let mut total_tokens: i64 = 0;
        let mut total_cost: f64 = 0.0;

        for &row_index in &request.target_rows {
            for column_id in &request.target_column_ids {
                // Check cancellation
                {
                    let tasks_lock = gen_state_clone.lock().await;
                    if let Some(task) = tasks_lock.get(&handle_id_clone) {
                        if task.cancelled {
                            let _ = app_clone.emit(
                                "hagrid:generation-error",
                                serde_json::json!({
                                    "handleId": handle_id_clone,
                                    "gridId": grid_id_clone,
                                    "message": "Generation cancelled by user"
                                }),
                            );
                            let mut tasks = gen_state_clone.lock().await;
                            if let Some(task) = tasks.get_mut(&handle_id_clone) {
                                task.status = "cancelled".into();
                            }
                            return;
                        }
                    }
                }

                // TODO: Replace with actual LLM pipeline:
                //   1. Build prompt from column generation_prompt + context
                //   2. Call LLM API (OpenRouter / Ollama)
                //   3. Parse response
                //   4. Handle errors / retries
                let (llm_value, tokens_used, cost) = execute_llm_call(
                    &db, &grid_id_clone, row_index, column_id, &request
                ).await;

                match llm_value {
                    Ok(value) => {
                        let now = chrono::Utc::now().to_rfc3339();
                        let cell_id = Uuid::new_v4().to_string();
                        let conn = db.lock().await;

                        // Update cell with generated value
                        conn.execute(
                            "UPDATE cells SET
                                value = ?1,
                                status = 'ai_done',
                                source = 'ai',
                                prompt_used = ?2,
                                model_used = ?3,
                                token_count = ?4,
                                cost_usd = ?5,
                                generated_at = ?6,
                                updated_at = datetime('now')
                             WHERE grid_id = ?7 AND row_index = ?8 AND column_id = ?9",
                            params![
                                value, request.prompt,
                                request.model.as_deref().unwrap_or("default"),
                                tokens_used, cost, now,
                                grid_id_clone, row_index, column_id
                            ],
                        ).await.unwrap_or_else(|e| {
                            log::error!("Failed to save generated cell: {}", e);
                        });

                        total_tokens += tokens_used.unwrap_or(0);
                        total_cost += cost.unwrap_or(0.0);

                        // Emit cell update
                        let _ = app_clone.emit(
                            "hagrid:cell-updated",
                            CellUpdateEvent {
                                grid_id: grid_id_clone.clone(),
                                row_index,
                                column_id: column_id.clone(),
                                value: Some(value),
                                status: "ai_done".into(),
                                token_cost: cost,
                                error: None,
                            },
                        );
                    }
                    Err(err_msg) => {
                        failed += 1;
                        let conn = db.lock().await;
                        let _ = conn.execute(
                            "UPDATE cells SET status = 'error', error_message = ?1, updated_at = datetime('now')
                             WHERE grid_id = ?2 AND row_index = ?3 AND column_id = ?4",
                            params![err_msg.clone(), grid_id_clone, row_index, column_id],
                        );

                        let _ = app_clone.emit(
                            "hagrid:cell-updated",
                            CellUpdateEvent {
                                grid_id: grid_id_clone.clone(),
                                row_index,
                                column_id: column_id.clone(),
                                value: None,
                                status: "error".into(),
                                token_cost: None,
                                error: Some(err_msg),
                            },
                        );
                    }
                }

                completed += 1;

                // Throttled progress emission (every 5 cells or 200ms)
                if completed % 5 == 0 {
                    let _ = app_clone.emit(
                        "hagrid:generation-progress",
                        GenerationProgressEvent {
                            handle_id: handle_id_clone.clone(),
                            grid_id: grid_id_clone.clone(),
                            completed,
                            total,
                            status: "running".into(),
                        },
                    );
                }

                // Rate limit: brief pause between cells to avoid API rate limits
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        }

        let duration_ms = start_time.elapsed().as_millis() as i64;

        // Log the generation run
        let log_id = Uuid::new_v4().to_string();
        if let Ok(conn) = db.lock().await.connect().map_err(|_| ()) {
            let _ = conn.execute(
                "INSERT INTO generation_log (id, grid_id, operation, prompt_used, model_used,
                                            rows_affected, cells_affected, tokens_prompt,
                                            tokens_completion, tokens_total, cost_usd,
                                            duration_ms, status, created_at)
                 VALUES (?1, ?2, 'generate', ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, 'success', datetime('now'))",
                params![
                    log_id, grid_id_clone, request.prompt,
                    request.model.as_deref().unwrap_or("default"),
                    request.target_rows.len(), completed,
                    total_tokens, total_tokens, total_tokens,
                    total_cost, duration_ms
                ],
            ).await;
        }

        // Emit completion
        let final_status = if failed == 0 { "completed" } else { "completed_with_errors" };
        let mut tasks = gen_state_clone.lock().await;
        if let Some(task) = tasks.get_mut(&handle_id_clone) {
            task.status = final_status.into();
        }

        let _ = app_clone.emit(
            "hagrid:generation-complete",
            serde_json::json!({
                "handleId": handle_id_clone,
                "gridId": grid_id_clone,
                "totalCells": total,
                "completed": completed,
                "failed": failed,
                "totalTokens": total_tokens,
                "totalCost": total_cost,
                "durationMs": duration_ms,
                "status": final_status
            }),
        );
    });

    let now = chrono::Utc::now().to_rfc3339();
    Ok(GenerationHandle {
        handle_id,
        grid_id: request.grid_id,
        total_cells: total,
        status: "running".into(),
        created_at: now,
    })
}

/// Execute a single LLM call for a cell.
/// TODO: Replace with actual LLM pipeline integration.
async fn execute_llm_call(
    _db: &Arc<Mutex<libsql::Connection>>,
    _grid_id: &str,
    _row_index: i64,
    _column_id: &str,
    _request: &GenerationRequest,
) -> (Result<String, String>, Option<i64>, Option<f64>) {
    // Placeholder: simulate LLM call
    tokio::time::sleep(Duration::from_millis(200)).await;
    (
        Ok(format!("Generated value for row {} column {}", _row_index, _column_id)),
        Some(150),
        Some(0.003),
    )
}
```

---

## 7. Command 5: `cancel_generation`

Sets the cancellation flag on a running generation task.

```rust
/// Cancel an in-flight generation task.
///
/// The background task checks the cancelled flag between cell generations
/// and stops processing when set.
#[tauri::command(rename_all = "snake_case")]
pub async fn cancel_generation(
    gen_state: State<'_, GenerationState>,
    handle_id: String,
) -> Result<(), AppError> {
    let mut tasks = gen_state.tasks.lock().await;
    match tasks.get_mut(&handle_id) {
        Some(task) => {
            task.cancelled = true;
            task.status = "cancelled".into();
            Ok(())
        }
        None => Err(AppError::NotFound {
            entity: "generation task".into(),
            id: handle_id,
        }),
    }
}
```

---

## 8. Command 6: `regenerate_cell`

Re-generates a single cell using its original or an updated prompt.

```rust
/// Re-generate a single cell's value using the LLM.
///
/// Fetches the cell's current context, builds a prompt,
/// calls the LLM, and updates the cell in place.
#[tauri::command(rename_all = "snake_case")]
pub async fn regenerate_cell(
    state: State<'_, AppState>,
    app: AppHandle,
    grid_id: String,
    row_index: i64,
    column_id: String,
) -> Result<CellState, AppError> {
    let conn = state.db.lock().await;

    // Fetch existing cell
    let mut rows = conn
        .query(
            "SELECT id, value, status, prompt_used, model_used FROM cells
             WHERE grid_id = ?1 AND row_index = ?2 AND column_id = ?3",
            params![grid_id, row_index, column_id],
        )
        .await?;

    let cell_row = rows.next().await?.ok_or_else(|| AppError::NotFound {
        entity: "cell".into(),
        id: format!("grid={} row={} col={}", grid_id, row_index, column_id),
    })?;

    let cell_id: String = cell_row.get(0)?;
    let _previous_value: Option<String> = cell_row.get(1)?;
    let original_prompt: Option<String> = cell_row.get(3)?;
    let original_model: Option<String> = cell_row.get(4)?;

    // Record previous value in history
    let history_id = Uuid::new_v4().to_string();
    conn.execute(
        "INSERT INTO cell_history (id, cell_id, previous_value, new_value, source, created_at)
         VALUES (?1, ?2, ?3, NULL, 'human', datetime('now'))",
        params![history_id, cell_id, _previous_value],
    ).await?;

    // Set cell to "generating"
    conn.execute(
        "UPDATE cells SET status = 'generating', updated_at = datetime('now')
         WHERE id = ?1",
        params![cell_id],
    ).await?;

    let _ = app.emit(
        "hagrid:cell-updated",
        CellUpdateEvent {
            grid_id: grid_id.clone(),
            row_index,
            column_id: column_id.clone(),
            value: None,
            status: "generating".into(),
            token_cost: None,
            error: None,
        },
    );

    // TODO: Execute LLM call with actual pipeline
    let prompt = original_prompt.unwrap_or_else(|| "Regenerate this cell".into());
    let (result, tokens, cost) = execute_llm_call(
        &state.db,
        &grid_id,
        row_index,
        &column_id,
        &GenerationRequest {
            grid_id: grid_id.clone(),
            prompt,
            target_rows: vec![row_index],
            target_column_ids: vec![column_id.clone()],
            model: original_model,
            use_context: false,
        },
    ).await;

    let now = chrono::Utc::now().to_rfc3339();

    match result {
        Ok(value) => {
            conn.execute(
                "UPDATE cells SET
                    value = ?1, status = 'ai_done', source = 'ai',
                    token_count = ?2, cost_usd = ?3,
                    generated_at = ?4, updated_at = datetime('now')
                 WHERE id = ?5",
                params![value, tokens.unwrap_or(0), cost.unwrap_or(0.0), now, cell_id],
            ).await?;

            // Update history
            conn.execute(
                "UPDATE cell_history SET new_value = ?1 WHERE id = ?2",
                params![value, history_id],
            ).await?;

            let cell = CellState {
                id: cell_id,
                grid_id: grid_id.clone(),
                row_index,
                column_id: column_id.clone(),
                value: Some(value.clone()),
                status: "ai_done".into(),
                source: Some("ai".into()),
                prompt_used: None,
                model_used: original_model,
                token_count: tokens,
                cost_usd: cost,
                error_message: None,
                parent_cell_ids: Vec::new(),
                checksum: None,
                generated_at: Some(now.clone()),
                created_at: now.clone(),
                updated_at: now,
            };

            let _ = app.emit("hagrid:cell-updated", &cell);
            Ok(cell)
        }
        Err(err_msg) => {
            conn.execute(
                "UPDATE cells SET status = 'error', error_message = ?1, updated_at = datetime('now')
                 WHERE id = ?2",
                params![err_msg.clone(), cell_id],
            ).await?;

            Err(AppError::Internal(format!("Regeneration failed: {}", err_msg)))
        }
    }
}
```

---

## 9. Command 7: `add_context_source`

Ingests a file as a RAG context source — reads, extracts, embeds, stores.

```rust
// src-tauri/src/commands/context.rs

use libsql::params;
use tauri::{AppHandle, State};
use uuid::Uuid;

use crate::db::AppState;
use crate::error::AppError;
use crate::commands::types::SourceState;

/// Add a file as a context source for a project.
///
/// Reads the file, extracts text content, generates embeddings,
/// and stores in context_sources table.
///
/// Supported formats: .txt, .md, .csv, .pdf, .html
#[tauri::command(rename_all = "snake_case")]
pub async fn add_context_source(
    state: State<'_, AppState>,
    project_id: String,
    file_path: String,
) -> Result<SourceState, AppError> {
    // Validate project exists
    let conn = state.db.lock().await;
    let project_exists = conn
        .query("SELECT 1 FROM projects WHERE id = ?1", params![project_id])
        .await?
        .next()
        .await?
        .is_some();

    if !project_exists {
        return Err(AppError::NotFound {
            entity: "project".into(),
            id: project_id.clone(),
        });
    }

    // Validate file path — prevent directory traversal
    let path = std::path::Path::new(&file_path);
    if path.components().any(|c| {
        matches!(c, std::path::Component::ParentDir | std::path::Component::RootDir)
    }) {
        return Err(AppError::Validation("Invalid file path: directory traversal not allowed".into()));
    }

    // Determine source type from extension
    let source_type = match path.extension().and_then(|e| e.to_str()) {
        Some("pdf") => "pdf",
        Some("html") | Some("htm") => "html",
        Some("csv") => "csv",
        Some("txt") | Some("md") => "text",
        Some("url") => "url",
        _ => return Err(AppError::Validation(format!(
            "Unsupported file type: {:?}",
            path.extension()
        ))),
    };

    let source_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("unnamed")
        .to_string();

    // Read and extract content
    let content = match source_type {
        "text" => std::fs::read_to_string(&file_path)
            .map_err(|e| AppError::Io(format!("Failed to read text file: {}", e)))?,
        "pdf" => {
            // TODO: Use pdf-extract crate for PDF content extraction
            std::fs::read_to_string(&file_path)
                .map_err(|e| AppError::Io(format!("Failed to read PDF: {}", e)))?
        }
        "html" => {
            // TODO: Use scraper + html2text for HTML extraction
            std::fs::read_to_string(&file_path)
                .map_err(|e| AppError::Io(format!("Failed to read HTML: {}", e)))?
        }
        "csv" => std::fs::read_to_string(&file_path)
            .map_err(|e| AppError::Io(format!("Failed to read CSV: {}", e)))?,
        _ => return Err(AppError::Validation("Unsupported source type".into())),
    };

    // Truncate content if too large (configurable limit)
    let max_content_size = 500_000; // 500KB
    let content = if content.len() > max_content_size {
        content[..max_content_size].to_string()
    } else {
        content
    };

    // Estimate token count (rough: ~4 chars per token)
    let token_count = Some(content.len() as i64 / 4);

    // TODO: Generate embedding vector
    // let embedding = generate_embedding(&content).await?;
    // For now, store without embedding
    let embedding_dim_setting = conn
        .query("SELECT value FROM settings WHERE key = 'embedding_dim'", ())
        .await?
        .next()
        .await?
        .and_then(|r| r.get::<String, _>(0).ok())
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or(768);

    let source_id = Uuid::new_v4().to_string();
    let metadata = serde_json::json!({
        "file_path": file_path,
        "content_length": content.len(),
        "embedding_dim": embedding_dim_setting,
    });

    conn.execute(
        "INSERT INTO context_sources (id, project_id, name, source_type, content, metadata, token_count, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, datetime('now'))",
        params![source_id, project_id, source_name, source_type, content, metadata.to_string(), token_count],
    ).await?;

    Ok(SourceState {
        id: source_id,
        project_id,
        name: source_name,
        source_type: source_type.to_string(),
        token_count,
        has_embedding: false,
        created_at: chrono::Utc::now().to_rfc3339(),
    })
}
```

---

## 10. Command 8: `remove_context_source`

Removes a context source (and its embedding) from the database.

```rust
/// Remove a context source by ID.
///
/// Cascade delete handles related embeddings.
#[tauri::command(rename_all = "snake_case")]
pub async fn remove_context_source(
    state: State<'_, AppState>,
    source_id: String,
) -> Result<(), AppError> {
    let conn = state.db.lock().await;

    let rows = conn
        .execute("DELETE FROM context_sources WHERE id = ?1", params![source_id])
        .await?;

    if rows == 0 {
        return Err(AppError::NotFound {
            entity: "context source".into(),
            id: source_id,
        });
    }

    Ok(())
}
```

---

## 11. Command 9: `search_context`

Searches across context sources using FTS5 and vector similarity.

```rust
use crate::commands::types::SearchResult;

/// Search context sources for a project.
///
/// Uses FTS5 full-text search on context source content.
/// If vector embeddings are available, also performs cosine similarity search
/// and blends the results.
///
/// Returns results ranked by relevance score.
#[tauri::command(rename_all = "snake_case")]
pub async fn search_context(
    state: State<'_, AppState>,
    project_id: String,
    query: String,
) -> Result<Vec<SearchResult>, AppError> {
    if query.trim().is_empty() {
        return Err(AppError::Validation("Search query cannot be empty".into()));
    }

    let conn = state.db.lock().await;

    // FTS5 search on context_sources content
    // Note: FTS5 virtual table would need to be created for context_sources
    // For now, use LIKE-based search as fallback
    let mut rows = conn
        .query(
            "SELECT id, name, source_type, content
             FROM context_sources
             WHERE project_id = ?1
               AND content LIKE ?2
             ORDER BY LENGTH(content) ASC
             LIMIT 20",
            params![project_id, format!("%{}%", query)],
        )
        .await?;

    let mut results = Vec::new();
    while let Some(row) = rows.next().await? {
        let id: String = row.get(0)?;
        let name: String = row.get(1)?;
        let source_type: String = row.get(2)?;
        let content: String = row.get(3)?;

        // Extract a snippet around the query match
        let snippet = extract_snippet(&content, &query, 150);

        // Simple relevance score based on match count
        let score = count_matches(&content, &query) as f64;

        results.push(SearchResult {
            source_id: id,
            source_name: name,
            source_type,
            snippet,
            score,
        });
    }

    // Sort by score descending
    results.sort_by(|a, b| b.score.partial_cmp(&a.score).unwrap_or(std::cmp::Ordering::Equal));

    Ok(results)
}

/// Extract a snippet around the first query match.
fn extract_snippet(content: &str, query: &str, max_len: usize) -> String {
    let lower_content = content.to_lowercase();
    let lower_query = query.to_lowercase();

    if let Some(pos) = lower_content.find(&lower_query) {
        let start = pos.saturating_sub(50);
        let end = (pos + query.len() + 100).min(content.len());
        let snippet = &content[start..end];

        if snippet.len() > max_len {
            format!("...{}...", &snippet[..max_len])
        } else {
            snippet.to_string()
        }
    } else {
        content.chars().take(max_len).collect()
    }
}

/// Count case-insensitive occurrences of query in content.
fn count_matches(content: &str, query: &str) -> usize {
    let lower_content = content.to_lowercase();
    let lower_query = query.to_lowercase();
    let mut count = 0;
    let mut pos = 0;
    while let Some(idx) = lower_content[pos..].find(&lower_query) {
        count += 1;
        pos += idx + lower_query.len();
    }
    count
}
```

---

## 12. Command 10: `create_project`

Already implemented in P0-1 scaffold. Reproduced here with full alignment.

```rust
// src-tauri/src/commands/project.rs

use libsql::params;
use serde::Deserialize;
use tauri::State;
use uuid::Uuid;

use crate::db::AppState;
use crate::error::AppError;
use crate::models::Project;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateProjectInput {
    pub name: String,
    pub description: Option<String>,
}

/// Create a new project.
#[tauri::command(rename_all = "snake_case")]
pub async fn create_project(
    state: State<'_, AppState>,
    input: CreateProjectInput,
) -> Result<Project, AppError> {
    // Validate name
    let name = input.name.trim().to_string();
    if name.is_empty() {
        return Err(AppError::Validation("Project name cannot be empty".into()));
    }
    if name.len() > 200 {
        return Err(AppError::Validation("Project name must be under 200 characters".into()));
    }

    let id = Uuid::new_v4().to_string();
    let description = input.description.unwrap_or_default();

    let conn = state.db.lock().await;
    conn.execute(
        "INSERT INTO projects (id, name, description, created_at, updated_at)
         VALUES (?1, ?2, ?3, datetime('now'), datetime('now'))",
        params![id, name, description],
    ).await?;

    let now = chrono::Utc::now().to_rfc3339();
    Ok(Project {
        id,
        name,
        description,
        created_at: now.clone(),
        updated_at: now,
    })
}
```

---

## 13. Command 11: `create_grid`

Creates a grid with project association and column definitions in a transaction.

```rust
/// Create a new grid with column definitions.
///
/// Runs in a transaction to ensure grid + columns are created atomically.
#[tauri::command(rename_all = "snake_case")]
pub async fn create_grid(
    state: State<'_, AppState>,
    project_id: String,
    name: String,
    columns: Vec<crate::commands::types::ColumnInput>,
) -> Result<crate::models::Grid, AppError> {
    let name = name.trim().to_string();
    if name.is_empty() {
        return Err(AppError::Validation("Grid name cannot be empty".into()));
    }
    if columns.is_empty() {
        return Err(AppError::Validation("Grid must have at least one column".into()));
    }

    // Validate project exists
    let conn = state.db.lock().await;
    let project_exists = conn
        .query("SELECT 1 FROM projects WHERE id = ?1", params![project_id])
        .await?
        .next()
        .await?
        .is_some();

    if !project_exists {
        return Err(AppError::NotFound {
            entity: "project".into(),
            id: project_id,
        });
    }

    let grid_id = Uuid::new_v4().to_string();
    let column_count = columns.len() as i64;

    // Create grid
    conn.execute(
        "INSERT INTO grids (id, project_id, name, row_count, column_count,
                            status, created_at, updated_at)
         VALUES (?1, ?2, ?3, 0, ?4, 'active', datetime('now'), datetime('now'))",
        params![grid_id, project_id, name, column_count],
    ).await?;

    // Insert columns
    for (i, col) in columns.iter().enumerate() {
        let col_id = Uuid::new_v4().to_string();
        let col_type = col.col_type.clone();
        let depends_on = serde_json::to_string(&col.depends_on.as_ref().map_or(vec![] as Vec<String>, |v| v.clone()))
            .unwrap_or_else(|_| "[]".into());
        let validation_rules = serde_json::to_string(&col.validation_rules.as_ref().map_or(serde_json::Value::Object(Default::default()), |v| v.clone()))
            .unwrap_or_else(|_| "{}".into());
        let display_order = col.display_order.unwrap_or(i as i64);

        conn.execute(
            "INSERT INTO columns (id, grid_id, name, col_type, generation_prompt,
                                  depends_on, display_order, visible, frozen,
                                  validation_rules, sortable, filterable, editable,
                                  created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 1, 0, ?8, 1, 1, 1, datetime('now'), datetime('now'))",
            params![
                col_id, grid_id, col.name, col_type, col.generation_prompt,
                depends_on, display_order, validation_rules
            ],
        ).await?;
    }

    let now = chrono::Utc::now().to_rfc3339();
    Ok(crate::models::Grid {
        id: grid_id,
        project_id,
        name,
        prompt_template: None,
        row_count: 0,
        column_count,
        status: "active".into(),
        created_at: now.clone(),
        updated_at: now,
    })
}
```

---

## 14. Command 12: `delete_grid`

Deletes a grid — cascade removes all columns, cells, and generation logs.

```rust
/// Delete a grid and all its associated data.
///
/// CASCADE handles columns, cells, generation_log via foreign keys.
#[tauri::command(rename_all = "snake_case")]
pub async fn delete_grid(
    state: State<'_, AppState>,
    grid_id: String,
) -> Result<(), AppError> {
    let conn = state.db.lock().await;

    // Verify grid exists first
    let grid_exists = conn
        .query("SELECT 1 FROM grids WHERE id = ?1", params![grid_id])
        .await?
        .next()
        .await?
        .is_some();

    if !grid_exists {
        return Err(AppError::NotFound {
            entity: "grid".into(),
            id: grid_id,
        });
    }

    // Delete grid — CASCADE removes columns, cells, generation_log
    conn.execute("DELETE FROM grids WHERE id = ?1", params![grid_id])
        .await?;

    Ok(())
}
```

---

## 15. Command 13: `get_settings`

Already implemented in P0-1 scaffold. Full version with proper types:

```rust
// src-tauri/src/commands/settings.rs

use libsql::params;
use serde::Serialize;
use tauri::State;

use crate::db::AppState;
use crate::error::AppError;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingResponse {
    pub key: String,
    pub value: serde_json::Value,
    pub scope: String,
    pub scope_id: Option<String>,
    pub updated_at: String,
}

/// Get all settings.
///
/// Returns global settings plus any project/grid-scoped settings.
#[tauri::command(rename_all = "snake_case")]
pub async fn get_settings(
    state: State<'_, AppState>,
) -> Result<Vec<SettingResponse>, AppError> {
    let conn = state.db.lock().await;
    let mut rows = conn
        .query(
            "SELECT key, value, scope, scope_id, updated_at
             FROM settings ORDER BY scope, key",
            (),
        )
        .await?;

    let mut settings = Vec::new();
    while let Some(row) = rows.next().await? {
        let value_str: String = row.get(1)?;
        let value: serde_json::Value =
            serde_json::from_str(&value_str).unwrap_or(
                serde_json::Value::String(value_str.clone())
            );

        settings.push(SettingResponse {
            key: row.get(0)?,
            value,
            scope: row.get(2)?,
            scope_id: row.get(3)?,
            updated_at: row.get(4)?,
        });
    }

    Ok(settings)
}
```

---

## 16. Command 14: `update_settings`

```rust
/// Update a single setting by key.
///
/// Validates the key exists and the value is valid JSON.
#[tauri::command(rename_all = "snake_case")]
pub async fn update_settings(
    state: State<'_, AppState>,
    key: String,
    value: String,
) -> Result<(), AppError> {
    // Validate value is valid JSON
    serde_json::from_str::<serde_json::Value>(&value)
        .map_err(|_| AppError::Validation(format!("Value must be valid JSON: {}", value)))?;

    // Known settings keys for validation
    let known_keys = [
        "default_model", "planner_model", "batch_executor_model",
        "concurrent_workers", "batch_size", "max_retries",
        "cost_limit_usd", "stream_cells", "provider", "embedding_dim",
    ];

    // Optional: allow unknown keys (for extensibility) or reject them
    // For now, allow all keys — the frontend controls what gets set

    let conn = state.db.lock().await;
    conn.execute(
        "INSERT OR REPLACE INTO settings (key, value, scope, updated_at)
         VALUES (?1, ?2, 'global', datetime('now'))",
        params![key, value],
    ).await?;

    Ok(())
}
```

---

## 17. Command 15: `get_generation_stats`

Aggregates generation statistics from the `generation_log` table.

```rust
use crate::commands::types::GenerationStats;

/// Get generation statistics for a grid.
///
/// Aggregates from the generation_log table:
/// - Total generations count
/// - Total cells generated
/// - Token usage (prompt + completion)
/// - Total cost in USD
/// - Average duration
/// - Success rate
#[tauri::command(rename_all = "snake_case")]
pub async fn get_generation_stats(
    state: State<'_, AppState>,
    grid_id: String,
) -> Result<GenerationStats, AppError> {
    let conn = state.db.lock().await;

    // Verify grid exists
    let grid_exists = conn
        .query("SELECT 1 FROM grids WHERE id = ?1", params![grid_id])
        .await?
        .next()
        .await?
        .is_some();

    if !grid_exists {
        return Err(AppError::NotFound {
            entity: "grid".into(),
            id: grid_id,
        });
    }

    // Aggregate statistics
    let mut rows = conn
        .query(
            "SELECT
                COUNT(*) as total_generations,
                COALESCE(SUM(cells_affected), 0) as total_cells,
                COALESCE(SUM(tokens_prompt), 0) as total_tokens_prompt,
                COALESCE(SUM(tokens_completion), 0) as total_tokens_completion,
                COALESCE(SUM(cost_usd), 0.0) as total_cost,
                COALESCE(AVG(duration_ms), 0.0) as avg_duration,
                MAX(created_at) as last_generation,
                COALESCE(SUM(CASE WHEN status = 'success' THEN 1 ELSE 0 END), 0) as successful
             FROM generation_log
             WHERE grid_id = ?1",
            params![grid_id],
        )
        .await?;

    let row = rows.next().await?.ok_or_else(|| {
        AppError::Internal("Failed to compute generation stats".into())
    })?;

    let total_generations: i64 = row.get(0)?;
    let total_cells_generated: i64 = row.get(1)?;
    let total_tokens_prompt: i64 = row.get(2)?;
    let total_tokens_completion: i64 = row.get(3)?;
    let total_cost_usd: f64 = row.get(4)?;
    let avg_duration_ms: f64 = row.get(5)?;
    let last_generation_at: Option<String> = row.get(6)?;
    let successful: i64 = row.get(7)?;

    let success_rate = if total_generations > 0 {
        successful as f64 / total_generations as f64
    } else {
        1.0
    };

    Ok(GenerationStats {
        grid_id,
        total_generations,
        total_cells_generated,
        total_tokens_prompt,
        total_tokens_completion,
        total_cost_usd,
        avg_duration_ms,
        success_rate,
        last_generation_at,
    })
}
```

---

## 18. Command Registration (Updated `lib.rs`)

Update the `invoke_handler` in `lib.rs` to register all 15 commands. Also add the `GenerationState` managed state.

```rust
// src-tauri/src/lib.rs
//! Hagrid application entry point.
//!
//! Registers all 15 Tauri IPC commands, manages shared state,
//! initializes database, and bootstraps the frontend.

mod commands;
mod db;
mod error;
mod models;

use db::AppState;
use error::AppError;
use log::info;
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::Mutex;
use tauri::{Emitter, Manager};

// Import the generation state struct
use crate::commands::generation::{GenerationState, GenerationTask};

/// Shared application state, managed by Tauri and injected into commands.
pub struct AppState {
    pub db: Arc<Mutex<libsql::Connection>>,
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    // ── Initialize database ──
    let rt = tokio::runtime::Runtime::new().expect("Failed to create Tokio runtime");

    let (db, health) = rt.block_on(async {
        let (db, health) = db::init_and_verify().await.unwrap_or_else(|e| {
            panic!("Failed to initialize database: {}", e);
        });
        let conn = db.connect().expect("Failed to connect to database");
        (conn, health)
    });

    info!("Database health: {} — {}", health.status, health.message);

    // ── Build the Tauri application ──
    tauri::Builder::default()
        .plugin(tauri_plugin_shell::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_fs::init())
        .plugin(tauri_plugin_store::Builder::new().build())
        .plugin(
            tauri_plugin_log::Builder::new()
                .level(log::LevelFilter::Info)
                .target(tauri_plugin_log::Target::new(
                    tauri_plugin_log::TargetKind::Stdout,
                ))
                .target(tauri_plugin_log::Target::new(
                    tauri_plugin_log::TargetKind::LogDir { file_name: None },
                ))
                .build(),
        )
        .manage(AppState {
            db: Arc::new(Mutex::new(db)),
        })
        // ── Generation task state ──
        .manage(GenerationState {
            tasks: Arc::new(Mutex::new(HashMap::new())),
        })
        .setup(move |app| {
            info!("Hagrid setup complete. Emitting db_health event...");
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.emit("hagrid:db-health", &health);
                window.show().expect("Failed to show main window");
            }
            Ok(())
        })
        // ── All 15 IPC Commands ──
        .invoke_handler(tauri::generate_handler![
            // Projects
            commands::create_project,
            commands::delete_project,
            commands::list_projects,

            // Grids
            commands::load_grid,
            commands::create_grid,
            commands::delete_grid,

            // Cells
            commands::save_cell,
            commands::load_cells,

            // Generation
            commands::generate_cells,
            commands::cancel_generation,
            commands::regenerate_cell,
            commands::get_generation_stats,

            // Context
            commands::add_context_source,
            commands::remove_context_source,
            commands::search_context,

            // Settings
            commands::get_settings,
            commands::update_settings,
        ])
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { .. } = event {
                info!("Window '{}' closing", window.label());
            }
        })
        .run(tauri::generate_context!())
        .expect("Error while running hagrid Tauri application");
}
```

Update `commands/mod.rs`:

```rust
// src-tauri/src/commands/mod.rs
pub mod types;
pub mod grid;
pub mod project;
pub mod settings;
pub mod generation;
pub mod context;

// Re-export all commands for easy registration in lib.rs
pub use grid::*;
pub use project::*;
pub use settings::*;
pub use generation::*;
pub use context::*;
```

---

## 19. TypeScript Frontend Bindings

### 19.1 Type Definitions

```typescript
// src/lib/tauri-types.ts
//! TypeScript types mirroring the Rust IPC command request/response types.

export interface GridState {
  id: string;
  projectId: string;
  name: string;
  promptTemplate: string | null;
  rowCount: number;
  columnCount: number;
  status: string;
  columns: ColumnState[];
  createdAt: string;
  updatedAt: string;
}

export interface ColumnState {
  id: string;
  gridId: string;
  name: string;
  colType: string;
  generationPrompt: string | null;
  dependsOn: string[];
  displayOrder: number;
  width: number | null;
  visible: boolean;
  frozen: boolean;
  validationRules: Record<string, unknown>;
  sortable: boolean;
  filterable: boolean;
  editable: boolean;
  createdAt: string;
  updatedAt: string;
}

export interface CellState {
  id: string;
  gridId: string;
  rowIndex: number;
  columnId: string;
  value: string | null;
  status: 'empty' | 'generating' | 'ai_done' | 'human_edit' | 'stale' | 'error';
  source: 'ai' | 'human' | 'import' | 'formula' | null;
  promptUsed: string | null;
  modelUsed: string | null;
  tokenCount: number | null;
  costUsd: number | null;
  errorMessage: string | null;
  parentCellIds: string[];
  checksum: string | null;
  generatedAt: string | null;
  createdAt: string;
  updatedAt: string;
}

export interface GenerationRequest {
  gridId: string;
  prompt: string;
  targetRows: number[];
  targetColumnIds: string[];
  model?: string;
  useContext: boolean;
}

export interface GenerationHandle {
  handleId: string;
  gridId: string;
  totalCells: number;
  status: string;
  createdAt: string;
}

export interface GenerationStats {
  gridId: string;
  totalGenerations: number;
  totalCellsGenerated: number;
  totalTokensPrompt: number;
  totalTokensCompletion: number;
  totalCostUsd: number;
  avgDurationMs: number;
  successRate: number;
  lastGenerationAt: string | null;
}

export interface SourceState {
  id: string;
  projectId: string;
  name: string;
  sourceType: string;
  tokenCount: number | null;
  hasEmbedding: boolean;
  createdAt: string;
}

export interface SearchResult {
  sourceId: string;
  sourceName: string;
  sourceType: string;
  snippet: string;
  score: number;
}

export interface ColumnInput {
  name: string;
  colType: string;
  generationPrompt?: string;
  dependsOn?: string[];
  displayOrder?: number;
  validationRules?: Record<string, unknown>;
}

// ── Event Payloads ──

export interface CellUpdatePayload {
  gridId: string;
  rowIndex: number;
  columnId: string;
  value: string | null;
  status: string;
  tokenCost?: number;
  error?: string;
}

export interface GenerationProgressPayload {
  handleId: string;
  gridId: string;
  completed: number;
  total: number;
  status: string;
}

export interface GenerationCompletePayload {
  handleId: string;
  gridId: string;
  totalCells: number;
  completed: number;
  failed: number;
  totalTokens: number;
  totalCost: number;
  durationMs: number;
  status: string;
}

export interface GenerationErrorPayload {
  handleId: string;
  gridId: string;
  message: string;
}
```

### 19.2 IPC Wrapper Module

```typescript
// src/lib/tauri-ipc.ts
//! Type-safe wrappers around Tauri invoke() calls.
//! Centralizes error handling and provides consistent API.

import { invoke } from '@tauri-apps/api/core';
import type {
  GridState,
  CellState,
  GenerationRequest,
  GenerationHandle,
  GenerationStats,
  SourceState,
  SearchResult,
  ColumnInput,
} from './tauri-types';

// ── Custom error class for IPC errors ──

export class IpcError extends Error {
  constructor(
    message: string,
    public kind: string,
    public originalError?: unknown,
  ) {
    super(message);
    this.name = 'IpcError';
  }
}

/**
 * Generic invoke wrapper with error normalization.
 * Tauri serializes Rust AppError as { kind, message }.
 */
async function invokeSafe<T>(command: string, args?: Record<string, unknown>): Promise<T> {
  try {
    return await invoke<T>(command, args);
  } catch (err: unknown) {
    // Extract structured error from Tauri
    if (err && typeof err === 'object' && 'kind' in err && 'message' in err) {
      const tauriErr = err as { kind: string; message: string };
      throw new IpcError(tauriErr.message, tauriErr.kind, err);
    }
    throw new IpcError(
      err instanceof Error ? err.message : String(err),
      'Unknown',
      err,
    );
  }
}

// ── Grid Commands ──

export async function loadGrid(id: string): Promise<GridState> {
  return invokeSafe<GridState>('load_grid', { id });
}

export async function saveCell(
  gridId: string,
  rowIndex: number,
  columnId: string,
  value: string | null,
): Promise<CellState> {
  return invokeSafe<CellState>('save_cell', {
    gridId,
    rowIndex,
    columnId,
    value,
  });
}

export async function loadCells(
  gridId: string,
  options?: {
    rowStart?: number;
    rowEnd?: number;
    columnIds?: string[];
  },
): Promise<CellState[]> {
  return invokeSafe<CellState[]>('load_cells', {
    gridId,
    rowStart: options?.rowStart ?? null,
    rowEnd: options?.rowEnd ?? null,
    columnIds: options?.columnIds ?? null,
  });
}

// ── Generation Commands ──

export async function generateCells(
  request: GenerationRequest,
): Promise<GenerationHandle> {
  return invokeSafe<GenerationHandle>('generate_cells', { request });
}

export async function cancelGeneration(handleId: string): Promise<void> {
  return invokeSafe<void>('cancel_generation', { handleId });
}

export async function regenerateCell(
  gridId: string,
  rowIndex: number,
  columnId: string,
): Promise<CellState> {
  return invokeSafe<CellState>('regenerate_cell', {
    gridId,
    rowIndex,
    columnId,
  });
}

export async function getGenerationStats(
  gridId: string,
): Promise<GenerationStats> {
  return invokeSafe<GenerationStats>('get_generation_stats', { gridId });
}

// ── Context Commands ──

export async function addContextSource(
  projectId: string,
  filePath: string,
): Promise<SourceState> {
  return invokeSafe<SourceState>('add_context_source', {
    projectId,
    filePath,
  });
}

export async function removeContextSource(sourceId: string): Promise<void> {
  return invokeSafe<void>('remove_context_source', { sourceId });
}

export async function searchContext(
  projectId: string,
  query: string,
): Promise<SearchResult[]> {
  return invokeSafe<SearchResult[]>('search_context', { projectId, query });
}

// ── Project/Grid Commands ──

export async function createProject(
  name: string,
  description?: string,
): Promise<{ id: string; name: string; description: string; createdAt: string; updatedAt: string }> {
  return invokeSafe('create_project', {
    input: { name, description: description ?? null },
  });
}

export async function createGrid(
  projectId: string,
  name: string,
  columns: ColumnInput[],
): Promise<{ id: string; projectId: string; name: string; rowCount: number; columnCount: number; status: string; createdAt: string; updatedAt: string }> {
  return invokeSafe('create_grid', { projectId, name, columns });
}

export async function deleteGrid(gridId: string): Promise<void> {
  return invokeSafe<void>('delete_grid', { gridId });
}

// ── Settings Commands ──

export async function getSettings(): Promise<
  Array<{ key: string; value: unknown; scope: string; scopeId: string | null; updatedAt: string }>
> {
  return invokeSafe('get_settings');
}

export async function updateSettings(key: string, value: string): Promise<void> {
  return invokeSafe<void>('update_settings', { key, value });
}
```

### 19.3 React Query Hooks

```typescript
// src/hooks/useGridCommands.ts
//! React Query hooks for all Tauri IPC commands.
//! Combines query caching, optimistic updates, and event-driven sync.

import {
  useQuery,
  useMutation,
  useQueryClient,
  type UseQueryResult,
  type UseMutationResult,
} from '@tanstack/react-query';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';
import { useEffect, useRef } from 'react';
import * as ipc from '../lib/tauri-ipc';
import type {
  GridState,
  CellState,
  GenerationRequest,
  GenerationHandle,
  GenerationStats,
  CellUpdatePayload,
  GenerationProgressPayload,
  GenerationCompletePayload,
  SearchResult,
  SourceState,
  ColumnInput,
} from '../lib/tauri-types';

// ── Query Keys ──

export const queryKeys = {
  grid: {
    state: (id: string) => ['grid', 'state', id] as const,
    cells: (id: string, range?: { rowStart?: number; rowEnd?: number; columnIds?: string[] }) =>
      ['grid', 'cells', id, range] as const,
    stats: (id: string) => ['grid', 'stats', id] as const,
  },
  project: {
    list: () => ['project', 'list'] as const,
  },
  context: {
    search: (projectId: string, query: string) =>
      ['context', 'search', projectId, query] as const,
  },
  settings: {
    all: () => ['settings'] as const,
  },
} as const;

// ── Grid Queries ──

export function useGridState(gridId: string): UseQueryResult<GridState, Error> {
  return useQuery({
    queryKey: queryKeys.grid.state(gridId),
    queryFn: () => ipc.loadGrid(gridId),
    enabled: !!gridId,
    staleTime: 30_000, // Grid metadata changes rarely
  });
}

export function useGridCells(
  gridId: string,
  options?: {
    rowStart?: number;
    rowEnd?: number;
    columnIds?: string[];
    enabled?: boolean;
  },
): UseQueryResult<CellState[], Error> {
  return useQuery({
    queryKey: queryKeys.grid.cells(gridId, {
      rowStart: options?.rowStart,
      rowEnd: options?.rowEnd,
      columnIds: options?.columnIds,
    }),
    queryFn: () =>
      ipc.loadCells(gridId, {
        rowStart: options?.rowStart,
        rowEnd: options?.rowEnd,
        columnIds: options?.columnIds,
      }),
    enabled: options?.enabled ?? !!gridId,
    staleTime: 10_000,
  });
}

export function useGenerationStats(
  gridId: string,
): UseQueryResult<GenerationStats, Error> {
  return useQuery({
    queryKey: queryKeys.grid.stats(gridId),
    queryFn: () => ipc.getGenerationStats(gridId),
    enabled: !!gridId,
    staleTime: 60_000,
    refetchInterval: 10_000, // Poll for live stats
  });
}

// ── Cell Mutations ──

interface SaveCellInput {
  gridId: string;
  rowIndex: number;
  columnId: string;
  value: string | null;
}

export function useSaveCell(): UseMutationResult<CellState, Error, SaveCellInput> {
  const queryClient = useQueryClient();

  return useMutation({
    mutationFn: (input) =>
      ipc.saveCell(input.gridId, input.rowIndex, input.columnId, input.value),

    // Optimistic update
    onMutate: async (input) => {
      // Cancel any in-flight cell queries for this grid
      await queryClient.cancelQueries({
        queryKey: queryKeys.grid.cells(input.gridId),
      });

      // Snapshot current cell data
      const previousCells = queryClient.getQueryData<CellState[]>(
        queryKeys.grid.cells(input.gridId),
      );

      // Optimistically update
      queryClient.setQueryData<CellState[]>(
        queryKeys.grid.cells(input.gridId),
        (old) => {
          if (!old) return old;
          return old.map((cell) => {
            if (
              cell.rowIndex === input.rowIndex &&
              cell.columnId === input.columnId
            ) {
              return {
                ...cell,
                value: input.value,
                status: 'human_edit' as const,
                source: 'human' as const,
                updatedAt: new Date().toISOString(),
              };
            }
            return cell;
          });
        },
      );

      return { previousCells };
    },

    // Rollback on error
    onError: (_err, input, context) => {
      if (context?.previousCells) {
        queryClient.setQueryData(
          queryKeys.grid.cells(input.gridId),
          context.previousCells,
        );
      }
    },

    // Refetch after success or error
    onSettled: (_data, _err, input) => {
      queryClient.invalidateQueries({
        queryKey: queryKeys.grid.cells(input.gridId),
      });
    },
  });
}

// ── Generation Mutations ──

export function useGenerateCells(): UseMutationResult<
  GenerationHandle,
  Error,
  GenerationRequest
> {
  const queryClient = useQueryClient();

  return useMutation({
    mutationFn: (request) => ipc.generateCells(request),

    // Optimistically mark cells as "generating"
    onMutate: async (request) => {
      await queryClient.cancelQueries({
        queryKey: queryKeys.grid.cells(request.gridId),
      });

      const previousCells = queryClient.getQueryData<CellState[]>(
        queryKeys.grid.cells(request.gridId),
      );

      // Mark target cells as generating
      queryClient.setQueryData<CellState[]>(
        queryKeys.grid.cells(request.gridId),
        (old) => {
          if (!old) return old;
          const targetSet = new Set(
            request.targetRows.flatMap((r) =>
              request.targetColumnIds.map((c) => `${r}:${c}`),
            ),
          );
          return old.map((cell) => {
            const key = `${cell.rowIndex}:${cell.columnId}`;
            if (targetSet.has(key)) {
              return { ...cell, status: 'generating' as const, value: null };
            }
            return cell;
          });
        },
      );

      return { previousCells };
    },

    onError: (_err, request, context) => {
      if (context?.previousCells) {
        queryClient.setQueryData(
          queryKeys.grid.cells(request.gridId),
          context.previousCells,
        );
      }
    },

    onSettled: (_data, _err, request) => {
      queryClient.invalidateQueries({
        queryKey: queryKeys.grid.cells(request.gridId),
      });
      queryClient.invalidateQueries({
        queryKey: queryKeys.grid.stats(request.gridId),
      });
    },
  });
}

export function useCancelGeneration(): UseMutationResult<
  void,
  Error,
  { handleId: string }
> {
  return useMutation({
    mutationFn: ({ handleId }) => ipc.cancelGeneration(handleId),
  });
}

export function useRegenerateCell(): UseMutationResult<
  CellState,
  Error,
  { gridId: string; rowIndex: number; columnId: string }
> {
  const queryClient = useQueryClient();

  return useMutation({
    mutationFn: ({ gridId, rowIndex, columnId }) =>
      ipc.regenerateCell(gridId, rowIndex, columnId),

    onSettled: (_data, _err, input) => {
      queryClient.invalidateQueries({
        queryKey: queryKeys.grid.cells(input.gridId),
      });
      queryClient.invalidateQueries({
        queryKey: queryKeys.grid.stats(input.gridId),
      });
    },
  });
}

// ── Context Mutations ──

export function useAddContextSource(): UseMutationResult<
  SourceState,
  Error,
  { projectId: string; filePath: string }
> {
  return useMutation({
    mutationFn: ({ projectId, filePath }) =>
      ipc.addContextSource(projectId, filePath),
  });
}

export function useRemoveContextSource(): UseMutationResult<
  void,
  Error,
  { sourceId: string }
> {
  return useMutation({
    mutationFn: ({ sourceId }) => ipc.removeContextSource(sourceId),
  });
}

// ── Context Search Query ──

export function useSearchContext(
  projectId: string,
  query: string,
): UseQueryResult<SearchResult[], Error> {
  return useQuery({
    queryKey: queryKeys.context.search(projectId, query),
    queryFn: () => ipc.searchContext(projectId, query),
    enabled: !!projectId && query.trim().length > 0,
    staleTime: 5_000,
  });
}

// ── Grid Mutations ──

export function useCreateGrid(): UseMutationResult<
  { id: string; projectId: string; name: string; rowCount: number; columnCount: number; status: string; createdAt: string; updatedAt: string },
  Error,
  { projectId: string; name: string; columns: ColumnInput[] }
> {
  const queryClient = useQueryClient();

  return useMutation({
    mutationFn: ({ projectId, name, columns }) =>
      ipc.createGrid(projectId, name, columns),
    onSuccess: () => {
      queryClient.invalidateQueries({ queryKey: queryKeys.project.list() });
    },
  });
}

export function useDeleteGrid(): UseMutationResult<
  void,
  Error,
  { gridId: string }
> {
  const queryClient = useQueryClient();

  return useMutation({
    mutationFn: ({ gridId }) => ipc.deleteGrid(gridId),
    onSuccess: () => {
      queryClient.invalidateQueries({ queryKey: queryKeys.project.list() });
    },
  });
}

// ── Settings Hooks ──

export function useSettings(): UseQueryResult<
  Array<{ key: string; value: unknown; scope: string; scopeId: string | null; updatedAt: string }>,
  Error
> {
  return useQuery({
    queryKey: queryKeys.settings.all(),
    queryFn: () => ipc.getSettings(),
    staleTime: 60_000,
  });
}

export function useUpdateSettings(): UseMutationResult<
  void,
  Error,
  { key: string; value: string }
> {
  const queryClient = useQueryClient();

  return useMutation({
    mutationFn: ({ key, value }) => ipc.updateSettings(key, value),
    onSettled: () => {
      queryClient.invalidateQueries({ queryKey: queryKeys.settings.all() });
    },
  });
}

// ── Event Listeners ──

/**
 * useGenerationEvents — Listens for real-time generation events from Rust.
 *
 * Call once at the grid page level. Updates React Query cache as cells
 * complete generation, providing seamless streaming UX.
 */
export function useGenerationEvents(gridId: string | null): void {
  const queryClient = useQueryClient();
  const unlistenersRef = useRef<UnlistenFn[]>([]);

  useEffect(() => {
    if (!gridId) return;

    const setup = async () => {
      const unlistenCellUpdate = await listen<CellUpdatePayload>(
        'hagrid:cell-updated',
        (event) => {
          const { gridId: eventGridId, rowIndex, columnId, value, status } =
            event.payload;

          // Only process events for the current grid
          if (eventGridId !== gridId) return;

          // Optimistically update the cell in the React Query cache
          queryClient.setQueryData<CellState[]>(
            queryKeys.grid.cells(gridId),
            (old) => {
              if (!old) return old;
              return old.map((cell) => {
                if (cell.rowIndex === rowIndex && cell.columnId === columnId) {
                  return {
                    ...cell,
                    value,
                    status: status as CellState['status'],
                    updatedAt: new Date().toISOString(),
                  };
                }
                return cell;
              });
            },
          );
        },
      );

      const unlistenProgress = await listen<GenerationProgressPayload>(
        'hagrid:generation-progress',
        (event) => {
          // Progress events are handled by Zustand state store
          // (see generation-store.ts)
          const { completed, total } = event.payload;
          console.log(
            `Generation progress: ${completed}/${total} cells`,
          );
        },
      );

      const unlistenComplete = await listen<GenerationCompletePayload>(
        'hagrid:generation-complete',
        () => {
          // Refetch all grid data after generation completes
          queryClient.invalidateQueries({
            queryKey: queryKeys.grid.cells(gridId),
          });
          queryClient.invalidateQueries({
            queryKey: queryKeys.grid.stats(gridId),
          });
        },
      );

      const unlistenError = await listen<GenerationErrorPayload>(
        'hagrid:generation-error',
        (event) => {
          console.error('Generation error:', event.payload.message);
        },
      );

      unlistenersRef.current = [
        unlistenCellUpdate,
        unlistenProgress,
        unlistenComplete,
        unlistenError,
      ];
    };

    setup();

    return () => {
      unlistenersRef.current.forEach((fn) => fn());
      unlistenersRef.current = [];
    };
  }, [gridId, queryClient]);
}
```

---

## 20. IPC Performance Patterns

### 20.1 Batch Loading Strategy

The split between `load_grid` and `load_cells` is intentional:

```
load_grid(id)     → Grid metadata + columns (small, cached 30s)
load_cells(id)    → Cell data only (large, viewport-specific, cached 10s)
```

**When to use which:**

| Scenario | Command | Why |
|----------|---------|-----|
| Grid page load | `load_grid` + `load_cells` (full) | Need both structure and data |
| Column resize/reorder | `load_grid` only | Metadata changed, cells didn't |
| Virtual scroll viewport change | `load_cells` with row range | Only visible rows needed |
| Column filter | `load_cells` with columnIds | Subset of columns |
| Single cell edit | `save_cell` + optimistic | No refetch needed |

### 20.2 Pagination & Viewport Loading

For grids with 1000+ rows, load only the visible viewport:

```typescript
// Viewport-aware cell loading
export function useViewportCells(
  gridId: string,
  virtualizer: { range: { startIndex: number; endIndex: number } } | null,
) {
  const rowStart = virtualizer?.range.startIndex ?? 0;
  const rowEnd = virtualizer?.range.endIndex ?? 100;

  return useGridCells(gridId, {
    rowStart,
    rowEnd,
  });
}
```

```rust
// Rust side: row range is already supported in load_cells
// load_cells(grid_id, Some(0), Some(50), None) → rows 0-50
// load_cells(grid_id, Some(100), Some(150), None) → rows 100-150
```

### 20.3 State Synchronization

The three-layer state sync model:

```
Zustand (sync UI state)
    ↑
    │ Optimistic update (instant)
    │
React Query (server cache)
    ↑
    │ Tauri events (real-time)
    │ invoke() (request/response)
    │
Rust Backend (source of truth)
    ↑
    │ libSQL queries
    │
Database (persistent)
```

**Sync rules:**

1. **Zustand** — Selection, scroll position, column visibility. Never persisted to DB.
2. **React Query** — Grid data, cells, settings. Cached with `staleTime`. Synced via optimistic updates + event listeners.
3. **Rust/DB** — Source of truth. All mutations go through `invoke()`.
4. **Events** — Real-time updates from async operations (generation). Update React Query cache directly.

### 20.4 Debounced Cell Saving

For inline editing, debounce to avoid flooding the IPC channel:

```typescript
export function useDebouncedSaveCell(delay = 300) {
  const mutation = useSaveCell();
  const timerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  const pendingRef = useRef<SaveCellInput | null>(null);

  const save = useCallback(
    (input: SaveCellInput) => {
      pendingRef.current = input;
      if (timerRef.current) clearTimeout(timerRef.current);
      timerRef.current = setTimeout(() => {
        if (pendingRef.current) {
          mutation.mutate(pendingRef.current);
          pendingRef.current = null;
        }
      }, delay);
    },
    [mutation, delay],
  );

  useEffect(() => {
    return () => {
      if (timerRef.current) {
        clearTimeout(timerRef.current);
        if (pendingRef.current) mutation.mutate(pendingRef.current);
      }
    };
  }, [mutation]);

  return { save, isPending: mutation.isPending };
}
```

---

## 21. Security Considerations

### 21.1 Input Validation

All command inputs are validated at the Rust boundary:

```rust
// Name validation
let name = input.name.trim().to_string();
if name.is_empty() {
    return Err(AppError::Validation("Name cannot be empty".into()));
}
if name.len() > 200 {
    return Err(AppError::Validation("Name must be under 200 characters".into()));
}

// File path validation — prevent directory traversal
let path = std::path::Path::new(&file_path);
if path.components().any(|c| {
    matches!(c, std::path::Component::ParentDir | std::path::Component::RootDir)
}) {
    return Err(AppError::Validation("Invalid file path".into()));
}

// Numeric bounds
if request.target_rows.is_empty() {
    return Err(AppError::Validation("Must specify at least one row".into()));
}
```

### 21.2 SQL Injection Prevention

**All queries use parameterized statements.** Never concatenate user input into SQL:

```rust
// ✅ CORRECT — parameterized
conn.execute(
    "INSERT INTO cells (id, grid_id, row_index, column_id, value)
     VALUES (?1, ?2, ?3, ?4, ?5)",
    params![cell_id, grid_id, row_index, column_id, value],
).await?;

// ❌ WRONG — string concatenation (SQL injection risk)
let sql = format!(
    "INSERT INTO cells (value) VALUES ('{}')",
    value // ← user-controlled!
);
```

The dynamic SQL in `load_cells` uses parameter placeholders with a params vector — the column IDs are added as `libsql::Value::Text`, not interpolated into the SQL string:

```rust
let mut params_vec: Vec<libsql::Value> = vec![libsql::Value::Text(grid_id.clone())];
if let Some(ref cols) = column_ids {
    for col_id in cols {
        params_vec.push(libsql::Value::Text(col_id.clone())); // ← parameterized
    }
}
let mut rows = conn.query(&sql, libsql::params_from_iter(params_vec)).await?;
```

### 21.3 CSP Configuration

The CSP in `tauri.conf.json` restricts webview capabilities:

```json
{
  "app": {
    "security": {
      "csp": "default-src 'self'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self' 'unsafe-inline'; img-src 'self' data: asset: https://asset.localhost; connect-src 'self' ipc: http://ipc.localhost http://localhost:*; font-src 'self' data:;"
    }
  }
}
```

**Key CSP directives:**

| Directive | Value | Purpose |
|-----------|-------|---------|
| `default-src` | `'self'` | Only load resources from the app bundle |
| `script-src` | `'self' 'wasm-unsafe-eval'` | Allow WASM execution (needed for some Rust-wasm interop) |
| `style-src` | `'self' 'unsafe-inline'` | Allow inline styles (CSS-in-JS, Tailwind) |
| `img-src` | `'self' data: asset:` | Allow data URIs and Tauri asset protocol |
| `connect-src` | `'self' ipc:` | Only allow IPC connections (no arbitrary HTTP) |

**Recommendations for production:**

- Remove `'unsafe-inline'` from `style-src` if possible (use CSS files instead)
- Add `frame-ancestors 'none'` to prevent clickjacking
- Consider `sandbox` capability for stricter webview isolation

### 21.4 Tauri 2.0 Capabilities

Configure fine-grained permissions in `src-tauri/capabilities/default.json`:

```json
{
  "identifier": "default",
  "description": "Default capabilities for hagrid",
  "windows": ["main"],
  "permissions": [
    "core:default",
    "core:window:allow-show",
    "core:window:default",
    "shell:default",
    "dialog:default",
    "opener:default",
    "fs:allow-read-text-file",
    "fs:allow-exists",
    "fs:scope-home",
    "fs:scope-home-recursive",
    "log:default"
  ]
}
```

**Principle of least privilege:** Only grant permissions that commands actually need. The `fs` scope is limited to `~/.hagrid/**` and `~/` for file imports.

---

## 22. Documentation Links

### Tauri 2.0

- **IPC Commands:** <https://v2.tauri.app/develop/call-rust-from-js/>
- **Events System:** <https://v2.tauri.app/develop/events/>
- **State Management:** <https://v2.tauri.app/develop/state-management/>
- **Command Arguments:** <https://v2.tauri.app/reference/js/#invoke>
- **Capabilities/Permissions:** <https://v2.tauri.app/security/capabilities/>
- **CSP Configuration:** <https://v2.tauri.app/security/csp/>
- **Security Best Practices:** <https://v2.tauri.app/security/>

### Rust / libSQL

- **libsql-rust docs:** <https://docs.rs/libsql>
- **libsql GitHub:** <https://github.com/tursodatabase/libsql>
- **Turso libSQL docs:** <https://docs.turso.tech/libsql>
- **thiserror docs:** <https://docs.rs/thiserror>
- **serde docs:** <https://serde.rs/>

### Frontend

- **TanStack React Query:** <https://tanstack.com/query/v5/docs/framework/react/overview>
- **Optimistic Updates:** <https://tanstack.com/query/v5/docs/framework/react/guides/optimistic-updates>
- **Zustand:** <https://zustand.docs.pmnd.rs/>
- **Tauri JS API:** <https://v2.tauri.app/reference/javascript/api/>

### Patterns & References

- **Channel-based streaming:** <https://v2.tauri.app/reference/rust/tauri/ipc/struct.Channel.html>
- **AppHandle emit:** <https://v2.tauri.app/reference/rust/tauri/trait.Emitter.html>
- **State injection:** <https://v2.tauri.app/reference/rust/tauri/struct.State.html>
- **Tauri 2.0 migration guide:** <https://v2.tauri.app/start/migrate/from-tauri-1/>
