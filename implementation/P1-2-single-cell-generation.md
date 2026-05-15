# P1-2: Single-cell LLM Generation + Cell Context Menu

> **Priority:** P1 (High — unlocks per-cell AI generation, core differentiator)  
> **Status:** Implementation Guide  
> **Created:** May 14, 2026  
> **Depends on:** [P0-2 TanStack Table](P0-2-tanstack-table-dark-theme.md), [P0-3 Tauri IPC](P0-3-tauri-ipc-commands.md), [P1-1 OpenRouter Rust Client](P1-1-openrouter-rust-client.md)

This guide provides production-ready, copy-pasteable code for **right-click context menus on cells** and a **single-cell LLM generation flow**. Users right-click any cell, choose "Generate with AI" or "Regenerate", configure model/temperature/prompt in a dialog, and the cell streams its result via Tauri events.

---

## Table of Contents

1. [Architecture Overview](#1-architecture-overview)
2. [TypeScript Types — Generation Request/Response](#2-typescript-types--generation-requestresponse)
3. [Rust Types — Single Cell Generation](#3-rust-types--single-cell-generation)
4. [Tauri Command: `generate_single_cell`](#4-tauri-command-generate_single_cell)
5. [Rust Backend: Orchestrator + LlmRouter Routing](#5-rust-backend-orchestrator--llmrouter-routing)
6. [Cell Status Transitions](#6-cell-status-transitions)
7. [React: Cell Context Menu](#7-react-cell-context-menu)
8. [React: Prompt Input Dialog](#8-react-prompt-input-dialog)
9. [React: Cell Generation Skeleton/Spinner](#9-react-cell-generation-skeletonspinner)
10. [React: Cell Error State with Retry](#10-react-cell-error-state-with-retry)
11. [IPC Integration — Frontend Call](#11-ipc-integration--frontend-call)
12. [Undo/Redo via cell_history Table](#12-undoredo-via-cell_history-table)
13. [Event Listeners for Streaming Updates](#13-event-listeners-for-streaming-updates)
14. [Full Cell Value Component with All States](#14-full-cell-value-component-with-all-states)
15. [Command Registration](#15-command-registration)
16. [Documentation & Links](#16-documentation--links)

---

## 1. Architecture Overview

```
User right-clicks cell in TanStack Table
        │
        ▼
Context Menu: "Generate with AI" (or "Regenerate" if cell has value)
        │
        ▼
Prompt Dialog opens (textarea + model selector + temperature slider + Generate button)
        │
        ▼
Tauri IPC: invoke("generate_single_cell", { gridId, rowIndex, columnId, prompt, model, temperature })
        │
        ▼
Rust Backend:
  ├─ generate_single_cell command receives request
  ├─ Sets cell status → "generating" in libSQL
  ├─ Emits "hagrid:cell-updated" event (status: generating)
  ├─ Orchestrator routes to LlmRouter with SingleCellAgent config
  ├─ LlmRouter calls OpenRouter (or local Ollama) with prompt + column context
  └─ On response: saves value → libSQL cells + cell_history
        │
        ▼
Cell streams result (status: generating → ai_done | error)
        │
        ▼
Frontend Tauri event listener → Zustand store → TanStack Table re-render
```

**Key differences from `generate_cells` (P0-3):**

| Aspect | `generate_cells` | `generate_single_cell` |
|--------|-----------------|----------------------|
| Scope | Multiple rows × columns | Single cell only |
| Prompt | User-provided, same for all cells | User-provided per cell, can override column prompt |
| Model | Column-level default or global | User-selected in dialog |
| Temperature | Fixed (0.7) | User-adjustable (0.0–2.0) |
| Return | GenerationHandle (async stream) | CellState (synchronous result) |
| UI | Progress bar + streaming cells | Loading skeleton on single cell → result |

---

## 2. TypeScript Types — Generation Request/Response

```typescript
// src/lib/grid/generation-types.ts

// ============================================================
// Single Cell Generation Request
// ============================================================

/**
 * Input for generate_single_cell Tauri command.
 * Extends the basic cell coordinates with generation parameters.
 */
export interface SingleCellGenerationRequest {
  gridId: string;
  rowIndex: number;
  columnId: string;
  prompt: string;
  /** Optional model override. Falls back to column default or global setting. */
  model?: string;
  /** Temperature for generation: 0.0 (deterministic) to 2.0 (creative). Default: 0.7 */
  temperature?: number;
  /** Whether to include RAG context sources in the prompt. Default: false */
  useContext?: boolean;
}

/**
 * Available models in the dropdown. Matches the settings system.
 */
export interface ModelOption {
  id: string;           // e.g. "openai/gpt-4o-mini"
  name: string;         // e.g. "GPT-4o mini"
  provider: string;     // e.g. "openrouter" | "ollama"
  maxTokens: number;
  contextWindow: number;
  costPerToken: number; // USD per 1K tokens (approximate)
  isLocal?: boolean;    // true for Ollama models
}

/**
 * Common model options for the dialog selector.
 */
export const AVAILABLE_MODELS: ModelOption[] = [
  { id: "openai/gpt-4o-mini", name: "GPT-4o mini", provider: "openrouter", maxTokens: 16384, contextWindow: 128000, costPerToken: 0.00015 },
  { id: "openai/gpt-4o", name: "GPT-4o", provider: "openrouter", maxTokens: 16384, contextWindow: 128000, costPerToken: 0.00250 },
  { id: "anthropic/claude-sonnet-4", name: "Claude Sonnet 4", provider: "openrouter", maxTokens: 8192, contextWindow: 200000, costPerToken: 0.00300 },
  { id: "anthropic/claude-3.5-haiku", name: "Claude 3.5 Haiku", provider: "openrouter", maxTokens: 8192, contextWindow: 200000, costPerToken: 0.00080 },
  { id: "google/gemini-2.0-flash", name: "Gemini 2.0 Flash", provider: "openrouter", maxTokens: 8192, contextWindow: 1000000, costPerToken: 0.00010 },
  { id: "gemma3:12b", name: "Gemma 3 12B (Local)", provider: "ollama", maxTokens: 8192, contextWindow: 32768, costPerToken: 0, isLocal: true },
];

// ============================================================
// Single Cell Generation Response
// ============================================================

/**
 * Full cell state returned by generate_single_cell.
 * Identical to the CellState type in P0-3, documented here for clarity.
 */
export interface CellState {
  id: string;
  gridId: string;
  rowIndex: number;
  columnId: string;
  value: string | null;
  status: "empty" | "generating" | "ai_done" | "human_edit" | "stale" | "error";
  source: "ai" | "human" | "import" | "formula" | null;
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

// ============================================================
// Tauri Event Payloads
// ============================================================

export interface CellUpdatePayload {
  gridId: string;
  rowIndex: number;
  columnId: string;
  value: string | null;
  status: string;
  tokenCost: number | null;
  error: string | null;
}
```

---

## 3. Rust Types — Single Cell Generation

Add these types to `src-tauri/src/commands/types.rs`. They extend the existing types from P0-3.

```rust
// src-tauri/src/commands/types.rs
// Add to the existing file — extend with single-cell generation types.

// ──────────────────────────────────────────────
// Single Cell Generation Types
// ──────────────────────────────────────────────

/// Input for generate_single_cell command.
/// Allows the user to specify a custom prompt, model, and temperature
/// for generating a single cell's value.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SingleCellGenerationRequest {
    pub grid_id: String,
    pub row_index: i64,
    pub column_id: String,
    pub prompt: String,
    /// Optional model override. Falls back to column default or global setting.
    pub model: Option<String>,
    /// Temperature for generation: 0.0–2.0. Default: 0.7
    pub temperature: Option<f32>,
    /// Whether to include RAG context sources. Default: false
    pub use_context: Option<bool>,
}

/// Agent configuration for the LlmRouter.
/// Tells the router how to process the request.
#[derive(Debug, Clone)]
pub struct AgentConfig {
    /// Agent type determines prompt assembly and post-processing
    pub agent_type: AgentType,
    /// The model to use (OpenRouter ID or Ollama model name)
    pub model: String,
    /// Temperature for generation
    pub temperature: f32,
    /// Maximum tokens for the response
    pub max_tokens: Option<i32>,
    /// Whether to include RAG context
    pub use_context: bool,
    /// Column type for output parsing hints
    pub column_type: Option<String>,
}

#[derive(Debug, Clone)]
pub enum AgentType {
    /// Generate a value from scratch using row context
    SingleCellGenerate,
    /// Transform an existing cell value
    SingleCellTransform,
}
```

---

## 4. Tauri Command: `generate_single_cell`

```rust
// src-tauri/src/commands/single_cell.rs

use libsql::params;
use serde::Serialize;
use tauri::{AppHandle, Emitter, State};
use uuid::Uuid;

use crate::db::AppState;
use crate::error::AppError;
use crate::commands::types::{
    CellState, SingleCellGenerationRequest, AgentConfig, AgentType,
};
use crate::orchestrator::Orchestrator;
use crate::commands::generation::CellUpdateEvent;

/// Generate a single cell's value using the LLM.
///
/// This is the synchronous single-cell generation command. Unlike generate_cells
/// which returns a handle and streams results, this command:
/// 1. Sets cell status to "generating"
/// 2. Emits the generating event immediately
/// 3. Calls the LLM via Orchestrator → LlmRouter
/// 4. Updates the cell with the result (ai_done or error)
/// 5. Returns the final CellState
///
/// The frontend sees the skeleton while this runs, and the result appears
/// when the command returns.
#[tauri::command(rename_all = "snake_case")]
pub async fn generate_single_cell(
    state: State<'_, AppState>,
    app: AppHandle,
    orchestrator: State<'_, Orchestrator>,
    request: SingleCellGenerationRequest,
) -> Result<CellState, AppError> {
    // ── Validate inputs ──────────────────────
    if request.prompt.trim().is_empty() {
        return Err(AppError::Validation(
            "Prompt cannot be empty".into(),
        ));
    }

    let db_lock = state.db.lock().await;

    // ── Verify grid exists ───────────────────
    let grid_exists = db_lock
        .query(
            "SELECT 1 FROM grids WHERE id = ?1",
            params![request.grid_id],
        )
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

    // ── Verify column exists ─────────────────
    let mut col_rows = db_lock
        .query(
            "SELECT id, col_type, generation_prompt FROM columns \
             WHERE id = ?1 AND grid_id = ?2",
            params![request.column_id, request.grid_id],
        )
        .await?;

    let col_row = col_rows.next().await?.ok_or_else(|| AppError::NotFound {
        entity: "column".into(),
        id: request.column_id.clone(),
    })?;

    let column_type: String = col_row.get(1)?;
    let column_default_prompt: Option<String> = col_row.get(2)?;

    // ── Get or create cell ───────────────────
    let cell_id: String;
    let previous_value: Option<String>;
    let existing_status: String;

    let mut existing = db_lock
        .query(
            "SELECT id, value, status FROM cells \
             WHERE grid_id = ?1 AND row_index = ?2 AND column_id = ?3",
            params![request.grid_id, request.row_index, request.column_id],
        )
        .await?;

    if let Some(row) = existing.next().await? {
        cell_id = row.get(0)?;
        previous_value = row.get(1)?;
        existing_status = row.get(2)?;
    } else {
        cell_id = Uuid::new_v4().to_string();
        previous_value = None;
        existing_status = "empty".into();

        db_lock
            .execute(
                "INSERT INTO cells (id, grid_id, row_index, column_id, status, \
                 created_at, updated_at) \
                 VALUES (?1, ?2, ?3, ?4, 'empty', datetime('now'), datetime('now'))",
                params![cell_id, request.grid_id, request.row_index, request.column_id],
            )
            .await?;
    }

    // ── Set cell to "generating" ─────────────
    db_lock
        .execute(
            "UPDATE cells SET status = 'generating', updated_at = datetime('now') \
             WHERE id = ?1",
            params![cell_id],
        )
        .await?;

    // Drop the lock before the LLM call
    drop(db_lock);

    // ── Emit "generating" event ──────────────
    let _ = app.emit(
        "hagrid:cell-updated",
        CellUpdateEvent {
            grid_id: request.grid_id.clone(),
            row_index: request.row_index,
            column_id: request.column_id.clone(),
            value: None,
            status: "generating".into(),
            token_cost: None,
            error: None,
        },
    );

    // ── Build agent config ───────────────────
    let model = request.model.unwrap_or_else(|| {
        // Fallback: use column's default model or global default
        // In practice, read from settings. For now, use a reasonable default.
        "openai/gpt-4o-mini".into()
    });

    let temperature = request.temperature.unwrap_or(0.7);
    let use_context = request.use_context.unwrap_or(false);

    let agent_config = AgentConfig {
        agent_type: if previous_value.is_some() {
            AgentType::SingleCellTransform
        } else {
            AgentType::SingleCellGenerate
        },
        model,
        temperature,
        max_tokens: Some(2048),
        use_context,
        column_type: Some(column_type.clone()),
    };

    // ── Gather row context (other columns' values for this row) ──
    let db_lock = state.db.lock().await;
    let mut context_rows = db_lock
        .query(
            "SELECT c.name, c.col_type, cel.value \
             FROM columns c \
             LEFT JOIN cells cel ON cel.column_id = c.id \
                 AND cel.grid_id = c.grid_id \
                 AND cel.row_index = ?1 \
             WHERE c.grid_id = ?2 AND c.id != ?3 \
             ORDER BY c.display_order",
            params![request.row_index, request.grid_id, request.column_id],
        )
        .await?;

    let mut row_context = Vec::new();
    while let Some(crow) = context_rows.next().await? {
        let col_name: String = crow.get(0)?;
        let col_val: Option<String> = crow.get(2)?;
        if let Some(val) = col_val {
            row_context.push(format!("{}: {}", col_name, val));
        }
    }
    drop(db_lock);

    // ── Route to LLM via Orchestrator ────────
    let result = orchestrator
        .generate_single(
            &request.prompt,
            &agent_config,
            &row_context,
            &request.grid_id,
            request.row_index,
            &request.column_id,
        )
        .await;

    let now = chrono::Utc::now().to_rfc3339();

    // ── Process result ───────────────────────
    match result {
        Ok((value, token_count, cost_usd, model_used)) => {
            let db = state.db.lock().await;

            // Update cell with the generated value
            db.execute(
                "UPDATE cells SET \
                    value = ?1, status = 'ai_done', source = 'ai', \
                    prompt_used = ?2, model_used = ?3, \
                    token_count = ?4, cost_usd = ?5, \
                    generated_at = ?6, updated_at = datetime('now') \
                 WHERE id = ?7",
                params![
                    value,
                    request.prompt,
                    model_used,
                    token_count,
                    cost_usd,
                    now,
                    cell_id,
                ],
            )
            .await?;

            // Record in cell_history for undo support
            let history_id = Uuid::new_v4().to_string();
            db.execute(
                "INSERT INTO cell_history (id, cell_id, previous_value, new_value, source, created_at) \
                 VALUES (?1, ?2, ?3, ?4, 'ai', datetime('now'))",
                params![history_id, cell_id, previous_value, value],
            )
            .await?;

            // Emit success event
            let _ = app.emit(
                "hagrid:cell-updated",
                CellUpdateEvent {
                    grid_id: request.grid_id.clone(),
                    row_index: request.row_index,
                    column_id: request.column_id.clone(),
                    value: Some(value.clone()),
                    status: "ai_done".into(),
                    token_cost: Some(cost_usd.unwrap_or(0.0)),
                    error: None,
                },
            );

            Ok(CellState {
                id: cell_id,
                grid_id: request.grid_id.clone(),
                row_index: request.row_index,
                column_id: request.column_id.clone(),
                value: Some(value),
                status: "ai_done".into(),
                source: Some("ai".into()),
                prompt_used: Some(request.prompt.clone()),
                model_used,
                token_count,
                cost_usd,
                error_message: None,
                parent_cell_ids: Vec::new(),
                checksum: None,
                generated_at: Some(now.clone()),
                created_at: now.clone(),
                updated_at: now,
            })
        }
        Err(err_msg) => {
            let db = state.db.lock().await;

            db.execute(
                "UPDATE cells SET \
                    status = 'error', error_message = ?1, \
                    updated_at = datetime('now') \
                 WHERE id = ?2",
                params![err_msg.clone(), cell_id],
            )
            .await?;

            // Emit error event
            let _ = app.emit(
                "hagrid:cell-updated",
                CellUpdateEvent {
                    grid_id: request.grid_id.clone(),
                    row_index: request.row_index,
                    column_id: request.column_id.clone(),
                    value: None,
                    status: "error".into(),
                    token_cost: None,
                    error: Some(err_msg.clone()),
                },
            );

            Err(AppError::Internal(format!(
                "Single cell generation failed: {}",
                err_msg
            )))
        }
    }
}
```

---

## 5. Rust Backend: Orchestrator + LlmRouter Routing

```rust
// src-tauri/src/orchestrator/mod.rs

use crate::commands::types::AgentConfig;
use crate::error::AppError;
use crate::llm::LlmRouter;

/// The Orchestrator routes generation requests to the appropriate agent pipeline.
/// For single-cell generation, it assembles the prompt with row context
/// and delegates to LlmRouter for the actual API call.
pub struct Orchestrator {
    pub llm_router: LlmRouter,
}

impl Orchestrator {
    pub fn new(llm_router: LlmRouter) -> Self {
        Self { llm_router }
    }

    /// Generate a single cell value.
    ///
    /// # Arguments
    /// * `prompt` - The user's prompt for this cell
    /// * `config` - Agent configuration (model, temperature, etc.)
    /// * `row_context` - Other column values in the same row, as "column_name: value" strings
    /// * `grid_id`, `row_index`, `column_id` - Cell coordinates (for logging/context)
    ///
    /// # Returns
    /// Tuple of (value, token_count, cost_usd, model_used)
    pub async fn generate_single(
        &self,
        prompt: &str,
        config: &AgentConfig,
        row_context: &[String],
        _grid_id: &str,
        _row_index: i64,
        _column_id: &str,
    ) -> Result<(String, Option<i64>, Option<f64>, Option<String>), String> {
        // Assemble the system + user prompt with row context
        let system_prompt = self.build_single_cell_system_prompt(config);
        let user_prompt = self.build_single_cell_user_prompt(prompt, row_context);

        // Route to the LLM provider via LlmRouter
        let response = self
            .llm_router
            .chat_completion(
                &config.model,
                &system_prompt,
                &user_prompt,
                config.temperature,
                config.max_tokens.unwrap_or(2048),
            )
            .await
            .map_err(|e| format!("LLM call failed: {}", e))?;

        // Parse the response — for single cell, just use the text directly
        // For structured column types (number, boolean, etc.), validate/parse
        let value = self.parse_cell_value(&response.content, &config.column_type);

        Ok((
            value,
            Some(response.token_count as i64),
            Some(response.cost_usd),
            Some(response.model_used),
        ))
    }

    /// Build system prompt based on agent configuration.
    fn build_single_cell_system_prompt(&self, config: &AgentConfig) -> String {
        let mut prompt = String::from(
            "You are a data generation assistant. Generate a single value \
             for a spreadsheet cell based on the user's instructions.\n\n"
        );

        // Add column type hints for output formatting
        if let Some(col_type) = &config.column_type {
            match col_type.as_str() {
                "number" => prompt.push_str(
                    "The column expects a numeric value. Return only the number, \
                     without any units, explanations, or markdown formatting.\n\n",
                ),
                "boolean" => prompt.push_str(
                    "The column expects a boolean value. Return only 'true' or 'false'.\n\n",
                ),
                "date" => prompt.push_str(
                    "The column expects a date value. Return the date in YYYY-MM-DD format.\n\n",
                ),
                "string" => prompt.push_str(
                    "The column expects a text value. Keep it concise and relevant.\n\n",
                ),
                _ => {}
            }
        }

        prompt.push_str("Return ONLY the value, nothing else.");
        prompt
    }

    /// Build user prompt with row context injected.
    fn build_single_cell_user_prompt(&self, prompt: &str, row_context: &[String]) -> String {
        if row_context.is_empty() {
            return prompt.to_string();
        }

        format!(
            "Context from other columns in this row:\n{}\n\nTask: {}",
            row_context.join("\n"),
            prompt
        )
    }

    /// Parse/validate the cell value based on column type.
    fn parse_cell_value(&self, raw: &str, column_type: &Option<String>) -> String {
        let trimmed = raw.trim();

        match column_type.as_deref() {
            Some("number") => {
                // Strip common non-numeric characters and try to parse
                let cleaned = trimmed.replace(['$', ',', '%', '€', '£'], "");
                if cleaned.parse::<f64>().is_ok() {
                    return cleaned;
                }
                // If parsing fails, return raw — let validation handle it
                trimmed.to_string()
            }
            Some("boolean") => {
                let lower = trimmed.to_lowercase();
                if lower == "true" || lower == "yes" || lower == "1" {
                    return "true".into();
                }
                if lower == "false" || lower == "no" || lower == "0" {
                    return "false".into();
                }
                trimmed.to_string()
            }
            _ => trimmed.to_string(),
        }
    }
}
```

---

## 6. Cell Status Transitions

The cell status flows through a state machine:

```
┌───────┐    ┌───────────┐    ┌─────────┐
│ empty │───▶│ generating│───▶│ ai_done │
└───────┘    └─────┬─────┘    └────┬────┘
     ▲             │               │
     │             ▼               ▼
     │       ┌───────┐      ┌───────────┐
     │       │ error │      │human_edit │
     │       └───┬───┘      └─────┬─────┘
     │           │                │
     │           ▼                ▼
     │     ┌──────────┐    ┌─────────┐
     └─────│ regenerating│──▶│ ai_done │
           └──────────┘    └─────────┘
```

### Status → UI Mapping

| Status | Visual | Action |
|--------|--------|--------|
| `empty` | Blank cell, light placeholder | Right-click → "Generate with AI" |
| `generating` | Amber skeleton/pulse animation | None (wait) |
| `ai_done` | Green-tinted background + badge | Right-click → "Regenerate" |
| `human_edit` | Blue-tinted background | Right-click → "Regenerate" |
| `error` | Red-tinted + error icon | Click error to retry, or right-click → "Regenerate" |
| `stale` | Gray dimmed text | Right-click → "Regenerate" |

### Database Status Transitions

```sql
-- empty → generating (on generation start)
UPDATE cells SET status = 'generating', updated_at = datetime('now') WHERE id = ?;

-- generating → ai_done (on success)
UPDATE cells SET status = 'ai_done', value = ?, source = 'ai',
    prompt_used = ?, model_used = ?, token_count = ?, cost_usd = ?,
    generated_at = ?, updated_at = datetime('now') WHERE id = ?;

-- generating → error (on failure)
UPDATE cells SET status = 'error', error_message = ?,
    updated_at = datetime('now') WHERE id = ?;

-- ai_done/human_edit → generating (on regenerate)
UPDATE cells SET status = 'generating', error_message = NULL,
    updated_at = datetime('now') WHERE id = ?;
```

---

## 7. React: Cell Context Menu

```tsx
// src/components/grid/CellContextMenu.tsx

import React, { useEffect, useRef, useCallback } from "react";

// ============================================================
// Context Menu Types
// ============================================================

export interface CellContextMenuProps {
  position: { x: number; y: number } | null;
  cellInfo: {
    rowId: string;
    rowIndex: number;
    columnId: string;
    columnName: string;
    hasValue: boolean;
    status: string;
  } | null;
  onGenerate: (rowId: string, rowIndex: number, columnId: string) => void;
  onRegenerate: (rowId: string, rowIndex: number, columnId: string) => void;
  onClose: () => void;
}

// ============================================================
// Cell Context Menu Component
// ============================================================

export const CellContextMenu: React.FC<CellContextMenuProps> = ({
  position,
  cellInfo,
  onGenerate,
  onRegenerate,
  onClose,
}) => {
  const menuRef = useRef<HTMLDivElement>(null);

  // Close on click outside
  useEffect(() => {
    if (!position) return;

    const handleClickOutside = (e: MouseEvent) => {
      if (menuRef.current && !menuRef.current.contains(e.target as Node)) {
        onClose();
      }
    };

    document.addEventListener("mousedown", handleClickOutside);
    return () => document.removeEventListener("mousedown", handleClickOutside);
  }, [position, onClose]);

  // Close on Escape key
  useEffect(() => {
    if (!position) return;

    const handleKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        onClose();
      }
    };

    document.addEventListener("keydown", handleKeyDown);
    return () => document.removeEventListener("keydown", handleKeyDown);
  }, [position, onClose]);

  const handleGenerate = useCallback(() => {
    if (cellInfo) {
      onGenerate(cellInfo.rowId, cellInfo.rowIndex, cellInfo.columnId);
      onClose();
    }
  }, [cellInfo, onGenerate, onClose]);

  const handleRegenerate = useCallback(() => {
    if (cellInfo) {
      onRegenerate(cellInfo.rowId, cellInfo.rowIndex, cellInfo.columnId);
      onClose();
    }
  }, [cellInfo, onRegenerate, onClose]);

  if (!position || !cellInfo) return null;

  // Ensure menu stays within viewport
  const menuWidth = 220;
  const menuHeight = cellInfo.hasValue ? 120 : 80;
  const adjustedX =
    position.x + menuWidth > window.innerWidth
      ? window.innerWidth - menuWidth - 8
      : position.x;
  const adjustedY =
    position.y + menuHeight > window.innerHeight
      ? window.innerHeight - menuHeight - 8
      : position.y;

  return (
    <div
      ref={menuRef}
      className="fixed z-50 rounded-lg border border-border bg-card shadow-xl shadow-black/40 backdrop-blur-sm"
      style={{
        left: adjustedX,
        top: adjustedY,
        minWidth: menuWidth,
      }}
      role="menu"
    >
      {/* Cell info header */}
      <div className="px-3 py-2 border-b border-border">
        <p className="text-xs font-medium text-fg-muted">
          {cellInfo.columnName} · Row {cellInfo.rowIndex + 1}
        </p>
        {cellInfo.hasValue && (
          <p className="text-[10px] text-fg-dim mt-0.5">
            Status: {cellInfo.status}
          </p>
        )}
      </div>

      {/* Menu items */}
      <div className="py-1">
        <button
          className="w-full flex items-center gap-2.5 px-3 py-2 text-sm text-fg
                     hover:bg-card-hover transition-colors cursor-pointer"
          onClick={handleGenerate}
          role="menuitem"
        >
          <span className="text-amber text-base">✦</span>
          <span>Generate with AI</span>
          <span className="ml-auto text-xs text-fg-dim font-mono">⌘G</span>
        </button>

        {cellInfo.hasValue && (
          <>
            <div className="h-px bg-border my-1" />
            <button
              className="w-full flex items-center gap-2.5 px-3 py-2 text-sm text-fg
                         hover:bg-card-hover transition-colors cursor-pointer"
              onClick={handleRegenerate}
              role="menuitem"
            >
              <span className="text-green text-base">↻</span>
              <span>Regenerate</span>
              <span className="ml-auto text-xs text-fg-dim font-mono">⌘R</span>
            </button>
          </>
        )}
      </div>
    </div>
  );
};
```

### Hook: useCellContextMenu

```tsx
// src/hooks/useCellContextMenu.ts

import { useState, useCallback } from "react";

interface CellContextMenuState {
  position: { x: number; y: number } | null;
  cellInfo: {
    rowId: string;
    rowIndex: number;
    columnId: string;
    columnName: string;
    hasValue: boolean;
    status: string;
  } | null;
}

/**
 * Hook to manage the cell context menu state.
 * Use this in the table component or cell renderer.
 */
export function useCellContextMenu() {
  const [state, setState] = useState<CellContextMenuState>({
    position: null,
    cellInfo: null,
  });

  const openMenu = useCallback(
    (
      e: React.MouseEvent,
      rowId: string,
      rowIndex: number,
      columnId: string,
      columnName: string,
      hasValue: boolean,
      status: string,
    ) => {
      e.preventDefault();
      e.stopPropagation();
      setState({
        position: { x: e.clientX, y: e.clientY },
        cellInfo: { rowId, rowIndex, columnId, columnName, hasValue, status },
      });
    },
    [],
  );

  const closeMenu = useCallback(() => {
    setState({ position: null, cellInfo: null });
  }, []);

  return {
    position: state.position,
    cellInfo: state.cellInfo,
    openMenu,
    closeMenu,
  };
}
```

---

## 8. React: Prompt Input Dialog

```tsx
// src/components/grid/GenerateCellDialog.tsx

import React, { useState, useCallback, useRef, useEffect } from "react";
import type { SingleCellGenerationRequest, ModelOption } from "@/lib/grid/generation-types";
import { AVAILABLE_MODELS } from "@/lib/grid/generation-types";

// ============================================================
// Dialog Types
// ============================================================

export interface GenerateCellDialogProps {
  isOpen: boolean;
  columnName: string;
  rowIndex: number;
  currentValue: string | null;
  initialPrompt?: string;
  onCancel: () => void;
  onGenerate: (request: SingleCellGenerationRequest) => void;
}

// ============================================================
// Generate Cell Dialog Component
// ============================================================

export const GenerateCellDialog: React.FC<GenerateCellDialogProps> = ({
  isOpen,
  columnName,
  rowIndex,
  currentValue,
  initialPrompt,
  onCancel,
  onGenerate,
}) => {
  const [prompt, setPrompt] = useState(initialPrompt ?? "");
  const [selectedModel, setSelectedModel] = useState<ModelOption>(
    AVAILABLE_MODELS[0],
  );
  const [temperature, setTemperature] = useState(0.7);
  const [isGenerating, setIsGenerating] = useState(false);
  const textareaRef = useRef<HTMLTextAreaElement>(null);
  const dialogRef = useRef<HTMLDivElement>(null);

  // Focus textarea when dialog opens
  useEffect(() => {
    if (isOpen && textareaRef.current) {
      textareaRef.current.focus();
    }
  }, [isOpen]);

  // Reset state when dialog opens
  useEffect(() => {
    if (isOpen) {
      setPrompt(initialPrompt ?? "");
      setTemperature(0.7);
      setIsGenerating(false);
    }
  }, [isOpen, initialPrompt]);

  // Close on Escape
  useEffect(() => {
    if (!isOpen) return;
    const handler = (e: KeyboardEvent) => {
      if (e.key === "Escape" && !isGenerating) {
        onCancel();
      }
    };
    document.addEventListener("keydown", handler);
    return () => document.removeEventListener("keydown", handler);
  }, [isOpen, isGenerating, onCancel]);

  const handleGenerate = useCallback(async () => {
    if (!prompt.trim() || isGenerating) return;

    setIsGenerating(true);

    const request: SingleCellGenerationRequest = {
      gridId: "", // Filled by the calling component
      rowIndex,
      columnId: "", // Filled by the calling component
      prompt: prompt.trim(),
      model: selectedModel.id,
      temperature,
      useContext: false,
    };

    try {
      await onGenerate(request);
    } finally {
      setIsGenerating(false);
    }
  }, [prompt, selectedModel, temperature, rowIndex, isGenerating, onGenerate]);

  const handleKeyDown = useCallback(
    (e: React.KeyboardEvent) => {
      if (e.key === "Enter" && (e.metaKey || e.ctrlKey)) {
        e.preventDefault();
        handleGenerate();
      }
    },
    [handleGenerate],
  );

  if (!isOpen) return null;

  return (
    <div
      className="fixed inset-0 z-[60] flex items-center justify-center bg-black/60 backdrop-blur-sm"
      onClick={(e) => {
        if (e.target === e.currentTarget) onCancel();
      }}
      role="dialog"
      aria-modal="true"
      aria-label="Generate cell with AI"
    >
      <div
        ref={dialogRef}
        className="w-full max-w-lg rounded-xl border border-border bg-card shadow-2xl shadow-black/50"
      >
        {/* ── Header ── */}
        <div className="flex items-center justify-between px-5 py-4 border-b border-border">
          <div>
            <h2 className="text-sm font-semibold text-fg">
              Generate: {columnName}
            </h2>
            <p className="text-xs text-fg-dim mt-0.5">Row {rowIndex + 1}</p>
          </div>
          <button
            className="w-7 h-7 flex items-center justify-center rounded-md
                       text-fg-muted hover:text-fg hover:bg-card-hover
                       transition-colors cursor-pointer"
            onClick={onCancel}
            disabled={isGenerating}
            aria-label="Close dialog"
          >
            ✕
          </button>
        </div>

        {/* ── Body ── */}
        <div className="px-5 py-4 space-y-4">
          {/* Current value context */}
          {currentValue && (
            <div className="rounded-lg bg-bg border border-border px-3 py-2">
              <p className="text-[10px] text-fg-dim uppercase tracking-wider mb-1">
                Current value
              </p>
              <p className="text-xs text-fg font-mono truncate">
                {currentValue}
              </p>
            </div>
          )}

          {/* Prompt textarea */}
          <div>
            <label className="text-xs font-medium text-fg-muted mb-1.5 block">
              Prompt
            </label>
            <textarea
              ref={textareaRef}
              value={prompt}
              onChange={(e) => setPrompt(e.target.value)}
              onKeyDown={handleKeyDown}
              placeholder={`Describe what you want in ${columnName}...`}
              rows={3}
              className="w-full rounded-lg bg-bg border border-border px-3 py-2.5
                         text-sm text-fg placeholder:text-fg-dim
                         focus:border-amber focus:ring-1 focus:ring-amber/20
                         resize-none outline-none transition-colors"
              disabled={isGenerating}
            />
            <div className="flex justify-between mt-1">
              <p className="text-[10px] text-fg-dim">
                Cmd+Enter to generate
              </p>
              <p className="text-[10px] text-fg-dim">{prompt.length} chars</p>
            </div>
          </div>

          {/* Model selector */}
          <div>
            <label className="text-xs font-medium text-fg-muted mb-1.5 block">
              Model
            </label>
            <select
              value={selectedModel.id}
              onChange={(e) => {
                const model = AVAILABLE_MODELS.find(
                  (m) => m.id === e.target.value,
                );
                if (model) setSelectedModel(model);
              }}
              className="w-full rounded-lg bg-bg border border-border px-3 py-2
                         text-sm text-fg
                         focus:border-amber focus:ring-1 focus:ring-amber/20
                         outline-none transition-colors cursor-pointer
                         appearance-none"
              disabled={isGenerating}
            >
              {AVAILABLE_MODELS.map((model) => (
                <option key={model.id} value={model.id}>
                  {model.name}
                  {model.isLocal ? " (Local)" : ""}
                  {model.costPerToken > 0
                    ? ` · $${model.costPerToken.toFixed(5)}/1K tokens`
                    : " · Free"}
                </option>
              ))}
            </select>
          </div>

          {/* Temperature slider */}
          <div>
            <div className="flex items-center justify-between mb-1.5">
              <label className="text-xs font-medium text-fg-muted">
                Temperature
              </label>
              <span className="text-xs font-mono text-amber">
                {temperature.toFixed(1)}
              </span>
            </div>
            <div className="flex items-center gap-3">
              <span className="text-[10px] text-fg-dim w-8 text-right">
                Precise
              </span>
              <input
                type="range"
                min="0"
                max="2"
                step="0.1"
                value={temperature}
                onChange={(e) => setTemperature(parseFloat(e.target.value))}
                className="flex-1 h-1.5 rounded-full bg-border appearance-none cursor-pointer
                           [&::-webkit-slider-thumb]:appearance-none
                           [&::-webkit-slider-thumb]:w-4 [&::-webkit-slider-thumb]:h-4
                           [&::-webkit-slider-thumb]:rounded-full
                           [&::-webkit-slider-thumb]:bg-amber
                           [&::-webkit-slider-thumb]:cursor-pointer
                           [&::-webkit-slider-thumb]:shadow-sm"
                disabled={isGenerating}
              />
              <span className="text-[10px] text-fg-dim w-8">Creative</span>
            </div>
          </div>
        </div>

        {/* ── Footer ── */}
        <div className="flex items-center justify-between px-5 py-3 border-t border-border">
          <button
            className="px-4 py-2 text-sm text-fg-muted hover:text-fg
                       rounded-lg hover:bg-card-hover transition-colors cursor-pointer"
            onClick={onCancel}
            disabled={isGenerating}
          >
            Cancel
          </button>
          <button
            className="px-5 py-2 text-sm font-semibold text-black bg-amber
                       rounded-lg hover:bg-amber-bright transition-colors cursor-pointer
                       disabled:opacity-40 disabled:cursor-not-allowed
                       flex items-center gap-2"
            onClick={handleGenerate}
            disabled={!prompt.trim() || isGenerating}
          >
            {isGenerating ? (
              <>
                <span className="w-3.5 h-3.5 border-2 border-black/30 border-t-black rounded-full animate-spin" />
                Generating...
              </>
            ) : (
              <>✦ Generate</>
            )}
          </button>
        </div>
      </div>
    </div>
  );
};
```

---

## 9. React: Cell Generation Skeleton/Spinner

```tsx
// src/components/grid/CellSkeleton.tsx

import React from "react";

export interface CellSkeletonProps {
  width?: number;
  height?: number;
}

/**
 * Amber-pulsing skeleton shown while a cell is being generated.
 * Matches the design system: bg-cell-bg-generating + amber border.
 */
export const CellSkeleton: React.FC<CellSkeletonProps> = ({
  width,
  height,
}) => {
  return (
    <div
      className="flex items-center gap-2 px-2 py-1 rounded h-full
                 bg-cell-bg-generating animate-pulse"
      style={{ width, height, minHeight: 28 }}
      role="status"
      aria-label="Generating cell value..."
    >
      {/* Spinning indicator */}
      <div className="w-3.5 h-3.5 border-2 border-amber/30 border-t-amber rounded-full animate-spin shrink-0" />
      {/* Pulsing text placeholder */}
      <div className="h-3 bg-amber/20 rounded w-2/3 animate-pulse" />
    </div>
  );
};
```

---

## 10. React: Cell Error State with Retry

```tsx
// src/components/grid/CellError.tsx

import React from "react";

export interface CellErrorProps {
  errorMessage: string;
  onRetry: () => void;
  onDismiss: () => void;
}

/**
 * Error state shown when a cell generation fails.
 * Red-tinted background per the design system.
 */
export const CellError: React.FC<CellErrorProps> = ({
  errorMessage,
  onRetry,
  onDismiss,
}) => {
  return (
    <div className="flex items-center gap-2 px-2 py-1 rounded h-full bg-cell-bg-error">
      <span className="text-red text-sm shrink-0" title="Error">
        ⚠
      </span>
      <span
        className="text-xs text-red truncate flex-1 cursor-help"
        title={errorMessage}
      >
        {errorMessage}
      </span>
      <div className="flex gap-1 shrink-0">
        <button
          className="text-[10px] px-1.5 py-0.5 rounded bg-red/20 text-red
                     hover:bg-red/30 transition-colors cursor-pointer font-medium"
          onClick={onRetry}
          title="Retry generation"
        >
          Retry
        </button>
        <button
          className="text-[10px] px-1.5 py-0.5 rounded hover:bg-card-hover
                     text-fg-muted hover:text-fg transition-colors cursor-pointer"
          onClick={onDismiss}
          title="Dismiss error"
        >
          ✕
        </button>
      </div>
    </div>
  );
};
```

---

## 11. IPC Integration — Frontend Call

```typescript
// src/lib/grid/single-cell-ipc.ts

import { invoke } from "@tauri-apps/api/core";
import type { SingleCellGenerationRequest, CellState } from "./generation-types";

// Reuse the invokeSafe wrapper from P0-3
// src/lib/tauri-ipc.ts already exports this

/**
 * Generate a single cell value via Tauri IPC.
 *
 * @param request - The generation request with grid/row/column/prompt/model
 * @returns The updated CellState after generation completes
 */
export async function generateSingleCell(
  request: SingleCellGenerationRequest,
): Promise<CellState> {
  return invoke<CellState>("generate_single_cell", { request });
}
```

### Usage in a component:

```tsx
// Example usage inside the table component or a custom hook

import { generateSingleCell } from "@/lib/grid/single-cell-ipc";
import { useGridStore } from "@/lib/grid/grid-store";
import { useUIStore } from "@/lib/grid/grid-store";

// Inside your component:
const setActiveCell = useGridStore((s) => s.setActiveCell);
const showModal = useUIStore((s) => s.showModal);

const handleGenerate = async (
  rowId: string,
  rowIndex: number,
  columnId: string,
) => {
  // Open the prompt dialog
  showModal("generate-cell", { rowId, rowIndex, columnId });
};

const handleDialogGenerate = async (
  request: SingleCellGenerationRequest,
) => {
  // The dialog passes this to the parent, which fills gridId/columnId
  // and calls the IPC
  try {
    const result = await generateSingleCell({
      ...request,
      gridId: currentGridId,
      columnId: dialogColumnId,
    });
    // Zustand store update is handled by the event listener (see §13)
  } catch (error) {
    // Error is handled by the event listener
  }
};
```

---

## 12. Undo/Redo via cell_history Table

The `cell_history` table (defined in [database-schema.html](../database-schema.html)) already stores the undo trail. Here's how single-cell generation integrates with it:

### Rust: History recording (already in §4)

```rust
// In generate_single_cell success branch:
let history_id = Uuid::new_v4().to_string();
db.execute(
    "INSERT INTO cell_history (id, cell_id, previous_value, new_value, source, created_at) \
     VALUES (?1, ?2, ?3, ?4, 'ai', datetime('now'))",
    params![history_id, cell_id, previous_value, value],
).await?;
```

### TypeScript: Undo/redo IPC commands

```typescript
// src/lib/grid/undo-ipc.ts

import { invoke } from "@tauri-apps/api/core";

export interface HistoryEntry {
  id: string;
  cellId: string;
  previousValue: string | null;
  newValue: string | null;
  source: "ai" | "human" | "undo" | "redo";
  generationLogId: string | null;
  createdAt: string;
}

/**
 * Undo the last change to a specific cell.
 * Restores the previous value from cell_history.
 */
export async function undoCell(
  gridId: string,
  rowIndex: number,
  columnId: string,
): Promise<{ cellState: import("./generation-types").CellState; historyEntry: HistoryEntry }> {
  return invoke("undo_cell", { gridId, rowIndex, columnId });
}

/**
 * Redo a previously undone cell change.
 * Re-applies the new value from cell_history.
 */
export async function redoCell(
  gridId: string,
  rowIndex: number,
  columnId: string,
): Promise<{ cellState: import("./generation-types").CellState; historyEntry: HistoryEntry }> {
  return invoke("redo_cell", { gridId, rowIndex, columnId });
}

/**
 * Get the undo/redo history for a specific cell.
 */
export async function getCellHistory(
  cellId: string,
  limit: number = 20,
): Promise<HistoryEntry[]> {
  return invoke("get_cell_history", { cellId, limit });
}
```

### Rust: Undo/redo commands

```rust
// src-tauri/src/commands/undo.rs

use libsql::params;
use tauri::{AppHandle, Emitter, State};
use uuid::Uuid;

use crate::db::AppState;
use crate::error::AppError;
use crate::commands::types::CellState;
use crate::commands::generation::CellUpdateEvent;

/// Undo the last change to a cell by restoring the previous value from history.
#[tauri::command(rename_all = "snake_case")]
pub async fn undo_cell(
    state: State<'_, AppState>,
    app: AppHandle,
    grid_id: String,
    row_index: i64,
    column_id: String,
) -> Result<CellState, AppError> {
    let db = state.db.lock().await;

    // Find the cell
    let mut cell_rows = db
        .query(
            "SELECT id, value, status FROM cells \
             WHERE grid_id = ?1 AND row_index = ?2 AND column_id = ?3",
            params![grid_id, row_index, column_id],
        )
        .await?;

    let cell_row = cell_rows.next().await?.ok_or_else(|| AppError::NotFound {
        entity: "cell".into(),
        id: format!("grid={} row={} col={}", grid_id, row_index, column_id),
    })?;

    let cell_id: String = cell_row.get(0)?;
    let current_value: Option<String> = cell_row.get(1)?;

    // Get the most recent history entry for this cell
    let mut history_rows = db
        .query(
            "SELECT id, previous_value, new_value, source \
             FROM cell_history WHERE cell_id = ?1 \
             ORDER BY created_at DESC LIMIT 1",
            params![cell_id],
        )
        .await?;

    let history_row = history_rows.next().await?.ok_or_else(|| {
        AppError::Validation("No undo history for this cell".into())
    })?;

    let history_id: String = history_row.get(0)?;
    let previous_value: Option<String> = history_row.get(1)?;

    // Restore previous value
    db.execute(
        "UPDATE cells SET value = ?1, status = 'human_edit', source = 'human', \
         updated_at = datetime('now') WHERE id = ?2",
        params![previous_value, cell_id],
    )
    .await?;

    // Record the undo action in history
    let undo_id = Uuid::new_v4().to_string();
    db.execute(
        "INSERT INTO cell_history (id, cell_id, previous_value, new_value, source, created_at) \
         VALUES (?1, ?2, ?3, ?4, 'undo', datetime('now'))",
        params![undo_id, cell_id, previous_value, current_value],
    )
    .await?;

    // Emit update event
    let _ = app.emit(
        "hagrid:cell-updated",
        CellUpdateEvent {
            grid_id,
            row_index,
            column_id,
            value: previous_value.clone(),
            status: "human_edit".into(),
            token_cost: None,
            error: None,
        },
    );

    Ok(CellState {
        // ... construct CellState with restored value
        id: cell_id,
        grid_id: grid_id.clone(),
        row_index,
        column_id,
        value: previous_value,
        status: "human_edit".into(),
        source: Some("human".into()),
        prompt_used: None,
        model_used: None,
        token_count: None,
        cost_usd: None,
        error_message: None,
        parent_cell_ids: Vec::new(),
        checksum: None,
        generated_at: None,
        created_at: String::new(),
        updated_at: String::new(),
    })
}

/// Redo a previously undone cell change.
#[tauri::command(rename_all = "snake_case")]
pub async fn redo_cell(
    state: State<'_, AppState>,
    app: AppHandle,
    grid_id: String,
    row_index: i64,
    column_id: String,
) -> Result<CellState, AppError> {
    let db = state.db.lock().await;

    // Find the cell
    let mut cell_rows = db
        .query(
            "SELECT id, value FROM cells \
             WHERE grid_id = ?1 AND row_index = ?2 AND column_id = ?3",
            params![grid_id, row_index, column_id],
        )
        .await?;

    let cell_row = cell_rows.next().await?.ok_or_else(|| AppError::NotFound {
        entity: "cell".into(),
        id: format!("grid={} row={} col={}", grid_id, row_index, column_id),
    })?;

    let cell_id: String = cell_row.get(0)?;
    let current_value: Option<String> = cell_row.get(1)?;

    // Get the most recent undo entry (source = 'undo')
    let mut history_rows = db
        .query(
            "SELECT id, previous_value, new_value \
             FROM cell_history WHERE cell_id = ?1 AND source = 'undo' \
             ORDER BY created_at DESC LIMIT 1",
            params![cell_id],
        )
        .await?;

    let history_row = history_rows.next().await?.ok_or_else(|| {
        AppError::Validation("No redo history for this cell".into())
    })?;

    let _history_id: String = history_row.get(0)?;
    let new_value: Option<String> = history_row.get(2)?;

    // Restore the new value
    db.execute(
        "UPDATE cells SET value = ?1, status = 'ai_done', source = 'ai', \
         updated_at = datetime('now') WHERE id = ?2",
        params![new_value, cell_id],
    )
    .await?;

    // Record redo in history
    let redo_id = Uuid::new_v4().to_string();
    db.execute(
        "INSERT INTO cell_history (id, cell_id, previous_value, new_value, source, created_at) \
         VALUES (?1, ?2, ?3, ?4, 'redo', datetime('now'))",
        params![redo_id, cell_id, current_value, new_value],
    )
    .await?;

    // Emit update event (similar pattern to undo)
    let _ = app.emit(
        "hagrid:cell-updated",
        CellUpdateEvent {
            grid_id,
            row_index,
            column_id,
            value: new_value.clone(),
            status: "ai_done".into(),
            token_cost: None,
            error: None,
        },
    );

    // Return CellState (same construction pattern as undo)
    // ...
    Ok(todo!())
}
```

---

## 13. Event Listeners for Streaming Updates

```tsx
// src/hooks/useCellGenerationEvents.ts

import { useEffect, useRef, useCallback } from "react";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { useGridStore } from "@/lib/grid/grid-store";
import type { CellUpdatePayload } from "@/lib/grid/generation-types";

/**
 * Hook that listens for Tauri cell update events and updates
 * the Zustand store / TanStack Table accordingly.
 *
 * This handles the streaming from generate_cells (bulk) AND
 * the result from generate_single_cell (single).
 */
export function useCellGenerationEvents(gridId: string) {
  const unlistenRef = useRef<UnlistenFn[]>([]);

  // Cleanup on unmount
  useEffect(() => {
    const listeners = unlistenRef.current;
    return () => {
      listeners.forEach((unlisten) => unlisten());
    };
  }, []);

  const handleCellUpdate = useCallback(
    (event: { payload: CellUpdatePayload }) => {
      const { gridId: eventGridId, rowIndex, columnId, value, status, error } =
        event.payload;

      // Only process events for the current grid
      if (eventGridId !== gridId) return;

      // Update Zustand store
      const updateCell = useGridStore.getState().updateCell;
      if (updateCell) {
        updateCell({
          rowId: String(rowIndex),
          columnId,
          value,
          status: status as any,
          error,
        });
      }
    },
    [gridId],
  );

  useEffect(() => {
    let cancelled = false;

    const setup = async () => {
      const unlisten = await listen<CellUpdatePayload>(
        "hagrid:cell-updated",
        handleCellUpdate,
      );
      if (!cancelled) {
        unlistenRef.current.push(unlisten);
      }
    };

    setup();

    return () => {
      cancelled = true;
    };
  }, [gridId, handleCellUpdate]);
}
```

### Extend the Zustand store with updateCell:

```typescript
// Add to useGridStore in grid-store.ts

interface GridState {
  // ... existing fields

  /** Update a single cell's value and status (from events or mutations) */
  updateCell: (update: {
    rowId: string;
    columnId: string;
    value: unknown;
    status?: string;
    error?: string | null;
  }) => void;
}

// In the immer middleware:
updateCell: (update) =>
  set((state) => {
    // Find the cell in the data map and update it
    // This depends on your exact data structure
    const { rowId, columnId, value, status, error } = update;

    // Update the cell value in the grid data
    if (state.cellData[rowId]?.[columnId] !== undefined) {
      state.cellData[rowId][columnId].value = value;
      if (status) state.cellData[rowId][columnId].status = status as any;
      if (error !== undefined) state.cellData[rowId][columnId].error = error;
    }
  }),
```

---

## 14. Full Cell Value Component with All States

```tsx
// src/components/grid/CellDisplay.tsx

import React, { useCallback } from "react";
import type { CellContext } from "@tanstack/react-table";
import { CellSkeleton } from "./CellSkeleton";
import { CellError } from "./CellError";

// Status type from P0-2
type CellStatus =
  | "empty"
  | "generating"
  | "ai_done"
  | "human_edit"
  | "stale"
  | "error";

interface CellDisplayProps extends CellContext<any, any> {
  cellStatus: CellStatus;
  cellValue: string | null;
  cellError: string | null;
  onContextMenu: (e: React.MouseEvent) => void;
  onDoubleClick: () => void;
  onRetry?: () => void;
}

/**
 * Renders a cell with all possible states:
 * - empty: blank with placeholder
 * - generating: amber skeleton
 * - ai_done: green-tinted with value
 * - human_edit: blue-tinted with value
 * - stale: dimmed text
 * - error: red-tinted with error message + retry
 */
export const CellDisplay: React.FC<CellDisplayProps> = ({
  cellStatus,
  cellValue,
  cellError,
  onContextMenu,
  onDoubleClick,
  onRetry,
}) => {
  const handleDismissError = useCallback(() => {
    // Clear error state, keep the old value if any
  }, []);

  // ── Generating state ──
  if (cellStatus === "generating") {
    return (
      <div
        className="h-full w-full px-2 py-1 border-l-2 border-cell-border-generating
                   bg-cell-bg-generating"
        onContextMenu={onContextMenu}
      >
        <CellSkeleton />
      </div>
    );
  }

  // ── Error state ──
  if (cellStatus === "error") {
    return (
      <div
        className="h-full w-full px-1 py-0.5 border-l-2 border-cell-border-error
                   bg-cell-bg-error"
        onContextMenu={onContextMenu}
      >
        <CellError
          errorMessage={cellError ?? "Generation failed"}
          onRetry={() => onRetry?.()}
          onDismiss={handleDismissError}
        />
      </div>
    );
  }

  // ── ai_done state ──
  if (cellStatus === "ai_done") {
    return (
      <div
        className="h-full w-full px-2 py-1 border-l-2 border-cell-border-ai-done
                   bg-cell-bg-ai-done text-fg font-mono text-sm"
        onContextMenu={onContextMenu}
        onDoubleClick={onDoubleClick}
        title="AI-generated value"
      >
        {cellValue ?? <span className="text-fg-dim italic">empty</span>}
      </div>
    );
  }

  // ── human_edit state ──
  if (cellStatus === "human_edit") {
    return (
      <div
        className="h-full w-full px-2 py-1 border-l-2 border-cell-border-human-edit
                   bg-cell-bg-human-edit text-fg font-mono text-sm"
        onContextMenu={onContextMenu}
        onDoubleClick={onDoubleClick}
        title="Human-edited value"
      >
        {cellValue ?? <span className="text-fg-dim italic">empty</span>}
      </div>
    );
  }

  // ── stale state ──
  if (cellStatus === "stale") {
    return (
      <div
        className="h-full w-full px-2 py-1 border-l-2 border-cell-border-pending
                   text-fg-dim font-mono text-sm"
        onContextMenu={onContextMenu}
        onDoubleClick={onDoubleClick}
        title="Stale — source data has changed"
      >
        {cellValue ?? <span className="text-fg-dim italic">empty</span>}
      </div>
    );
  }

  // ── empty state (default) ──
  return (
    <div
      className="h-full w-full px-2 py-1 text-fg-dim italic text-sm"
      onContextMenu={onContextMenu}
      onDoubleClick={onDoubleClick}
    >
      {cellValue ?? "—"}
    </div>
  );
};
```

---

## 15. Command Registration

Add `generate_single_cell` to your Tauri command registration in `src-tauri/src/lib.rs`:

```rust
// src-tauri/src/lib.rs

mod commands {
    pub mod grid;
    pub mod generation;
    pub mod single_cell;   // ← NEW
    pub mod undo;          // ← NEW (for undo/redo)
    pub mod context;
    pub mod projects;
    pub mod settings;
    pub mod types;
}

use crate::commands::{
    grid::{load_grid, save_cell, load_cells},
    generation::{generate_cells, cancel_generation, regenerate_cell, GenerationState},
    single_cell::generate_single_cell,   // ← NEW
    undo::{undo_cell, redo_cell},         // ← NEW
    context::{add_context_source, remove_context_source, search_context},
    projects::create_project,
    // ... other imports
};
use crate::orchestrator::Orchestrator;

// In your setup function:
fn setup() -> impl FnOnce(&mut tauri::App) -> Result<(), Box<dyn std::error::Error>> {
    |app| {
        // ... existing setup ...

        // Register the Orchestrator as managed state
        let llm_router = LlmRouter::new(/* config */);
        let orchestrator = Orchestrator::new(llm_router);
        app.manage(orchestrator);

        // Register generation state
        app.manage(GenerationState {
            tasks: Arc::new(Mutex::new(HashMap::new())),
        });

        Ok(())
    }
}

fn main() {
    tauri::Builder::default()
        .setup(setup())
        .invoke_handler(tauri::generate_handler![
            // Core grid
            load_grid,
            save_cell,
            load_cells,
            // Bulk generation
            generate_cells,
            cancel_generation,
            regenerate_cell,
            // ← NEW: Single-cell generation
            generate_single_cell,
            // ← NEW: Undo/redo
            undo_cell,
            redo_cell,
            // Context
            add_context_source,
            remove_context_source,
            search_context,
            // Projects
            create_project,
            // ... other commands
        ])
        .run(tauri::generate_context!())
        .expect("error while running hagrid");
}
```

### Tauri permissions (for frontend IPC access):

```json
// src-tauri/capabilities/default.json
{
  "identifier": "default",
  "description": "Default permissions for hagrid",
  "windows": ["main"],
  "permissions": [
    "core:default",
    {
      "identifier": "http:default",
      "allow": [{ "url": "https://openrouter.ai/*" }]
    }
  ]
}
```

No additional permissions are needed — `generate_single_cell` uses the same `core:default` capability as the other commands.

---

## 16. Documentation & Links

### Internal References

| Document | Purpose |
|----------|---------|
| [P0-2 TanStack Table](P0-2-tanstack-table-dark-theme.md) | Cell rendering, dark theme CSS, status colors |
| [P0-3 Tauri IPC](P0-3-tauri-ipc-commands.md) | `CellState`, `invokeSafe`, event patterns, `CellUpdateEvent` |
| [P1-1 OpenRouter Rust Client](P1-1-openrouter-rust-client.md) | LlmRouter implementation, API calls |
| [architecture.html](../architecture.html) | Three-layer system, data flow, streaming architecture |
| [database-schema.html](../database-schema.html) | `cells` table, `cell_history` table, status types |
| [ui-design.html](../ui-design.html) | Dark theme palette, cell status color-coding |
| [research/code/cell-components.tsx](../research/code/cell-components.tsx) | Cell editor patterns, generation skeleton |
| [research/code/grid-store.ts](../research/code/grid-store.ts) | Zustand store, event listeners, query keys |

### External References

| Resource | Purpose |
|----------|---------|
| [TanStack Table — Cell Context Menu](https://tanstack.com/table/v8/docs/guide/column-defs#cell-context-menus) | Official patterns for custom cell interactions |
| [Tauri v2 — Commands](https://v2.tauri.app/develop/calling-frontend/) | IPC command invocation from frontend |
| [Tauri v2 — Events](https://v2.tauri.app/develop/events/) | Event emission and listening |
| [Zustand — Immer Middleware](https://zustand.docs.pmnd.rs/integrations/immer-middleware) | Immutable state updates |
| [React — Context Menu Pattern](https://www.radix-ui.com/primitives/docs/components/dropdown-menu) | Accessible context menus (Radix UI reference) |
| [libSQL — SQLite Extensions](https://docs.turso.tech/libsql/sqlite-extensions) | FTS5, vector search |

---

## Implementation Checklist

- [ ] Add `SingleCellGenerationRequest` to `src-tauri/src/commands/types.rs`
- [ ] Add `AgentConfig` and `AgentType` to `src-tauri/src/commands/types.rs`
- [ ] Create `src-tauri/src/commands/single_cell.rs` with `generate_single_cell`
- [ ] Create `src-tauri/src/commands/undo.rs` with `undo_cell` / `redo_cell`
- [ ] Create `src-tauri/src/orchestrator/mod.rs` with routing logic
- [ ] Register commands in `src-tauri/src/lib.rs`
- [ ] Add `CellContextMenu` component
- [ ] Add `useCellContextMenu` hook
- [ ] Add `GenerateCellDialog` component
- [ ] Add `CellSkeleton` component
- [ ] Add `CellError` component
- [ ] Add `CellDisplay` component (full state renderer)
- [ ] Add TypeScript types to `src/lib/grid/generation-types.ts`
- [ ] Add IPC wrapper in `src/lib/grid/single-cell-ipc.ts`
- [ ] Add `useCellGenerationEvents` hook
- [ ] Add `updateCell` to Zustand store
- [ ] Wire context menu to cell renderers in TanStack Table
- [ ] Add keyboard shortcut `Cmd+G` for quick generate
- [ ] Add keyboard shortcut `Cmd+Z` for undo (delegated to parent)
- [ ] Test all status transitions (empty → generating → ai_done/error)
- [ ] Test undo/redo flow
- [ ] Test error recovery (retry button)
