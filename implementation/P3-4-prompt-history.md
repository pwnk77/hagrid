# P3-4: Prompt History (Up/Down to cycle, persist last 50)

> **Priority:** P3 (Medium — power-user productivity feature)
> **Status:** Implementation Guide
> **Created:** May 14, 2026
> **Depends on:** [P1-2 Single-cell Generation](P1-2-single-cell-generation.md), [P0-3 Tauri IPC](P0-3-tauri-ipc-commands.md), libSQL patterns from `research/code/libsql-queries.rs`

This guide provides production-ready, copy-pasteable code for **prompt history with Up/Down arrow cycling**, persisted per-grid in libSQL with LRU eviction (max 50 per grid), fuzzy search, and named prompt templates.

---

## Table of Contents

1. [Architecture Overview](#1-architecture-overview)
2. [Database Schema: prompt_history + prompt_templates](#2-database-schema-prompt_history--prompt_templates)
3. [Schema Migration: version 10](#3-schema-migration-version-10)
4. [Rust Types](#4-rust-types)
5. [Tauri Commands: save_prompt, get_recent_prompts, delete_prompt, search_prompts](#5-tauri-commands)
6. [LRU Eviction Logic](#6-lru-eviction-logic)
7. [Duplicate Handling](#7-duplicate-handling)
8. [Zustand Store: promptHistoryStore](#8-zustand-store-prompthistorystore)
9. [TypeScript Hook: usePromptHistory](#9-typescript-hook-useprompthistory)
10. [Prompt Input Component with History Cycling](#10-prompt-input-component-with-history-cycling)
11. [Keyboard Shortcut Tooltip](#11-keyboard-shortcut-tooltip)
12. [Prompt Templates System](#12-prompt-templates-system)
13. [Integration with GenerateCellDialog](#13-integration-with-generatecelldialog)
14. [IPC Layer](#14-ipc-layer)
15. [Command Registration](#15-command-registration)

---

## 1. Architecture Overview

```
User types prompt in GenerateCellDialog textarea
        │
        ├─ On Generate ──────────────────────────────┐
        │                                              │
        │    Tauri IPC: invoke("save_prompt", {        │
        │      gridId, columnId, promptText })         │
        │                                              │
        │    Rust Backend:                             │
        │    ├─ Check for duplicate (same text+grid+col)│
        │    │   ├─ Duplicate → bump usage_count+ts   │
        │    │   └─ New → INSERT, then LRU evict if >50│
        │    └─ Returns new history entry              │
        │
        ├─ On Up Arrow ───────────────────────────────┤
        │    usePromptHistory hook:                    │
        │    ├─ If not cycling → fetch recent from DB │
        │    ├─ index-- (most recent first)            │
        │    └─ Replace textarea value                 │
        │
        ├─ On Down Arrow ─────────────────────────────┤
        │    ├─ index++ toward current input           │
        │    └─ If past current → restore original     │
        │
        ├─ On Escape ─────────────────────────────────┤
        │    └─ Reset to pre-cycling input text        │
        │
        └─ On Cmd+K (search) ─────────────────────────┤
             Tauri IPC: invoke("search_prompts", {     │
               gridId, query })                        │
             └─ Fuzzy match → display results panel    │
```

---

## 2. Database Schema: prompt_history + prompt_templates

Add two new tables to the existing libSQL database schema (see `database-schema.html`).

### prompt_history Table

```sql
CREATE TABLE prompt_history (
    id TEXT PRIMARY KEY,                              -- UUID v4
    grid_id TEXT NOT NULL REFERENCES grids(id) ON DELETE CASCADE,
    prompt_text TEXT NOT NULL,                        -- The exact prompt text
    column_id TEXT DEFAULT NULL,                      -- Optional: which column it was used for
    timestamp TEXT NOT NULL DEFAULT (datetime('now')), -- When used (for LRU ordering)
    usage_count INTEGER NOT NULL DEFAULT 1,            -- How many times this exact prompt was used
    UNIQUE(grid_id, column_id, prompt_text)            -- Prevent exact duplicates
);

CREATE INDEX idx_prompt_history_grid ON prompt_history(grid_id);
CREATE INDEX idx_prompt_history_grid_col ON prompt_history(grid_id, column_id);
CREATE INDEX idx_prompt_history_ts ON prompt_history(grid_id, timestamp DESC);
```

**Design notes:**
- `UNIQUE(grid_id, column_id, prompt_text)` enables upsert semantics for duplicate detection
- `usage_count` tracks frequency — useful for "most used prompts" ranking
- Index on `(grid_id, timestamp DESC)` makes the LRU "get recent 50" query fast
- `column_id` is nullable — prompts can be grid-wide or column-specific

### prompt_templates Table

```sql
CREATE TABLE prompt_templates (
    id TEXT PRIMARY KEY,                              -- UUID v4
    grid_id TEXT NOT NULL REFERENCES grids(id) ON DELETE CASCADE,
    name TEXT NOT NULL,                               -- Human-readable name: "Summarize product"
    prompt_text TEXT NOT NULL,                        -- The template body
    column_id TEXT DEFAULT NULL,                      -- Optional column association
    usage_count INTEGER NOT NULL DEFAULT 0,            -- How often the template has been applied
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    updated_at TEXT NOT NULL DEFAULT (datetime('now')),
    UNIQUE(grid_id, name)                              -- Unique names per grid
);

CREATE INDEX idx_prompt_templates_grid ON prompt_templates(grid_id);
```

---

## 3. Schema Migration: version 10

Add this migration to the existing migration chain in `libsql-queries.rs` (see `run_migrations()` method):

```rust
// In run_migrations(), add to the migrations vec:
(
    10,
    "create_prompt_history_and_templates",
    "CREATE TABLE prompt_history (
        id TEXT PRIMARY KEY,
        grid_id TEXT NOT NULL REFERENCES grids(id) ON DELETE CASCADE,
        prompt_text TEXT NOT NULL,
        column_id TEXT DEFAULT NULL,
        timestamp TEXT NOT NULL DEFAULT (datetime('now')),
        usage_count INTEGER NOT NULL DEFAULT 1,
        UNIQUE(grid_id, column_id, prompt_text)
    );
    CREATE INDEX idx_prompt_history_grid ON prompt_history(grid_id);
    CREATE INDEX idx_prompt_history_grid_col ON prompt_history(grid_id, column_id);
    CREATE INDEX idx_prompt_history_ts ON prompt_history(grid_id, timestamp DESC);

    CREATE TABLE prompt_templates (
        id TEXT PRIMARY KEY,
        grid_id TEXT NOT NULL REFERENCES grids(id) ON DELETE CASCADE,
        name TEXT NOT NULL,
        prompt_text TEXT NOT NULL,
        column_id TEXT DEFAULT NULL,
        usage_count INTEGER NOT NULL DEFAULT 0,
        created_at TEXT NOT NULL DEFAULT (datetime('now')),
        updated_at TEXT NOT NULL DEFAULT (datetime('now')),
        UNIQUE(grid_id, name)
    );
    CREATE INDEX idx_prompt_templates_grid ON prompt_templates(grid_id);",
),
```

---

## 4. Rust Types

```rust
// src-tauri/src/commands/prompt_history_types.rs

use serde::{Deserialize, Serialize};

// ──────────────────────────────────────────────
// Prompt History Types
// ──────────────────────────────────────────────

/// Request to save a prompt to history.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SavePromptRequest {
    pub grid_id: String,
    /// The column this prompt was used for. Optional for grid-wide prompts.
    pub column_id: Option<String>,
    /// The exact prompt text the user typed.
    pub prompt_text: String,
}

/// A single entry in the prompt history.
#[derive(Debug, Clone, Serialize)]
pub struct PromptHistoryEntry {
    pub id: String,
    pub grid_id: String,
    pub prompt_text: String,
    pub column_id: Option<String>,
    pub timestamp: String,
    pub usage_count: i64,
}

/// Request to fetch recent prompts.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GetRecentPromptsRequest {
    pub grid_id: String,
    /// Optional: filter to a specific column. If None, returns all prompts for the grid.
    pub column_id: Option<String>,
    /// Max results to return. Default: 50.
    pub limit: Option<i64>,
}

/// Request to search prompts via fuzzy match.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchPromptsRequest {
    pub grid_id: String,
    /// Fuzzy search query. Matches against prompt_text.
    pub query: String,
    /// Optional column filter.
    pub column_id: Option<String>,
    /// Max results. Default: 20.
    pub limit: Option<i64>,
}

/// A search result with a relevance score.
#[derive(Debug, Clone, Serialize)]
pub struct PromptSearchResult {
    pub id: String,
    pub prompt_text: String,
    pub column_id: Option<String>,
    pub usage_count: i64,
    pub timestamp: String,
    /// Relevance score (higher = better match). Based on substring match position + length ratio.
    pub score: f64,
}

// ──────────────────────────────────────────────
// Prompt Template Types
// ──────────────────────────────────────────────

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveTemplateRequest {
    pub grid_id: String,
    pub name: String,
    pub prompt_text: String,
    pub column_id: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct PromptTemplate {
    pub id: String,
    pub grid_id: String,
    pub name: String,
    pub prompt_text: String,
    pub column_id: Option<String>,
    pub usage_count: i64,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GetTemplatesRequest {
    pub grid_id: String,
    pub column_id: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeletePromptRequest {
    pub id: String,
    pub grid_id: String, // Safety: verify ownership
}
```

---

## 5. Tauri Commands

```rust
// src-tauri/src/commands/prompt_history.rs

use libsql::params;
use uuid::Uuid;

use crate::db::AppState;
use crate::error::AppError;
use crate::commands::prompt_history_types::*;

const MAX_HISTORY_PER_GRID: i64 = 50;

// ──────────────────────────────────────────────
// save_prompt: Insert or upsert prompt into history
// ──────────────────────────────────────────────

/// Save a prompt to the history. If the same prompt_text+grid_id+column_id
/// combination already exists, bump its usage_count and timestamp instead
/// of creating a duplicate entry.
///
/// After insertion, enforces the 50-entry-per-grid LRU limit.
#[tauri::command(rename_all = "snake_case")]
pub async fn save_prompt(
    state: State<'_, AppState>,
    request: SavePromptRequest,
) -> Result<PromptHistoryEntry, AppError> {
    if request.prompt_text.trim().is_empty() {
        return Err(AppError::Validation("Prompt text cannot be empty".into()));
    }

    let db = state.db.lock().await;
    let now = chrono::Utc::now().to_rfc3339();

    // ── Upsert: insert or bump existing ──────────
    let entry_id: String;
    let usage_count: i64;

    // Try to find existing entry
    let col_filter = match &request.column_id {
        Some(col) => " AND column_id = ?3",
        None => " AND column_id IS NULL",
    };

    let mut existing = db
        .query(
            &format!(
                "SELECT id, usage_count FROM prompt_history \
                 WHERE grid_id = ?1 AND prompt_text = ?2{}",
                col_filter
            ),
            params![
                request.grid_id,
                request.prompt_text,
                request.column_id.as_deref().unwrap_or(""),
            ],
        )
        .await?;

    if let Some(row) = existing.next().await? {
        // Duplicate found: bump usage_count and timestamp
        let existing_id: String = row.get(0)?;
        let existing_count: i64 = row.get(1)?;
        let new_count = existing_count + 1;

        db.execute(
            "UPDATE prompt_history SET usage_count = ?1, timestamp = ?2 \
             WHERE id = ?3",
            params![new_count, now, existing_id],
        )
        .await?;

        entry_id = existing_id;
        usage_count = new_count;
    } else {
        // New entry
        entry_id = Uuid::new_v4().to_string();

        db.execute(
            "INSERT INTO prompt_history (id, grid_id, prompt_text, column_id, timestamp, usage_count) \
             VALUES (?1, ?2, ?3, ?4, ?5, 1)",
            params![
                entry_id,
                request.grid_id,
                request.prompt_text,
                request.column_id,
                now,
            ],
        )
        .await?;

        usage_count = 1;

        // ── LRU Eviction: keep only last 50 ─────
        // Delete the oldest entries beyond the 50-entry limit
        db.execute(
            "DELETE FROM prompt_history WHERE id IN (
                SELECT id FROM prompt_history
                WHERE grid_id = ?1
                ORDER BY timestamp DESC
                LIMIT -1 OFFSET ?2
            )",
            params![request.grid_id, MAX_HISTORY_PER_GRID],
        )
        .await?;
    }

    Ok(PromptHistoryEntry {
        id: entry_id,
        grid_id: request.grid_id,
        prompt_text: request.prompt_text,
        column_id: request.column_id,
        timestamp: now,
        usage_count,
    })
}

// ──────────────────────────────────────────────
// get_recent_prompts: Fetch most recent N prompts
// ──────────────────────────────────────────────

/// Get the most recent prompts for a grid, ordered by timestamp (newest first).
/// Optionally filtered to a specific column.
#[tauri::command(rename_all = "snake_case")]
pub async fn get_recent_prompts(
    state: State<'_, AppState>,
    request: GetRecentPromptsRequest,
) -> Result<Vec<PromptHistoryEntry>, AppError> {
    let db = state.db.lock().await;
    let limit = request.limit.unwrap_or(MAX_HISTORY_PER_GRID);

    let (query, params_vec) = match &request.column_id {
        Some(col) => (
            "SELECT id, grid_id, prompt_text, column_id, timestamp, usage_count \
             FROM prompt_history WHERE grid_id = ?1 AND column_id = ?2 \
             ORDER BY timestamp DESC LIMIT ?3",
            vec![
                libsql::Value::Text(request.grid_id.clone()),
                libsql::Value::Text(col.clone()),
                libsql::Value::Integer(limit),
            ],
        ),
        None => (
            "SELECT id, grid_id, prompt_text, column_id, timestamp, usage_count \
             FROM prompt_history WHERE grid_id = ?1 \
             ORDER BY timestamp DESC LIMIT ?2",
            vec![
                libsql::Value::Text(request.grid_id.clone()),
                libsql::Value::Integer(limit),
            ],
        ),
    };

    let mut rows = db.query(query, libsql::params_from_iter(params_vec.iter())).await?;

    let mut entries = Vec::new();
    while let Some(row) = rows.next().await? {
        entries.push(PromptHistoryEntry {
            id: row.get(0)?,
            grid_id: row.get(1)?,
            prompt_text: row.get(2)?,
            column_id: row.get(3)?,
            timestamp: row.get(4)?,
            usage_count: row.get(5)?,
        });
    }

    Ok(entries)
}

// ──────────────────────────────────────────────
// delete_prompt: Remove an entry from history
// ──────────────────────────────────────────────

/// Delete a prompt history entry by ID, with grid ownership check.
#[tauri::command(rename_all = "snake_case")]
pub async fn delete_prompt(
    state: State<'_, AppState>,
    request: DeletePromptRequest,
) -> Result<(), AppError> {
    let db = state.db.lock().await;

    let deleted = db
        .execute(
            "DELETE FROM prompt_history WHERE id = ?1 AND grid_id = ?2",
            params![request.id, request.grid_id],
        )
        .await?;

    if deleted == 0 {
        return Err(AppError::NotFound {
            entity: "prompt history entry".into(),
            id: request.id,
        });
    }

    Ok(())
}

// ──────────────────────────────────────────────
// search_prompts: Fuzzy search through history
// ──────────────────────────────────────────────

/// Search prompt history using fuzzy matching.
/// Uses LIKE with wildcards for substring matching, combined with
/// a scoring function that ranks results by match quality.
///
/// For production, consider integrating libsql's FTS5 by creating a
/// virtual table on prompt_history.prompt_text — this implementation
/// uses LIKE for simplicity and portability.
#[tauri::command(rename_all = "snake_case")]
pub async fn search_prompts(
    state: State<'_, AppState>,
    request: SearchPromptsRequest,
) -> Result<Vec<PromptSearchResult>, AppError> {
    if request.query.trim().is_empty() {
        return Ok(Vec::new());
    }

    let db = state.db.lock().await;
    let limit = request.limit.unwrap_or(20);

    // Sanitize: escape FTS5/LIKE special characters
    let sanitized = request.query.replace('%', "\\%").replace('_', "\\_");
    let like_pattern = format!("%{}%", sanitized);

    let (query, param_values) = match &request.column_id {
        Some(col) => (
            "SELECT id, prompt_text, column_id, usage_count, timestamp \
             FROM prompt_history \
             WHERE grid_id = ?1 AND column_id = ?2 AND prompt_text LIKE ?3 ESCAPE '\\' \
             ORDER BY usage_count DESC, timestamp DESC \
             LIMIT ?4",
            vec![
                libsql::Value::Text(request.grid_id.clone()),
                libsql::Value::Text(col.clone()),
                libsql::Value::Text(like_pattern.clone()),
                libsql::Value::Integer(limit),
            ],
        ),
        None => (
            "SELECT id, prompt_text, column_id, usage_count, timestamp \
             FROM prompt_history \
             WHERE grid_id = ?1 AND prompt_text LIKE ?2 ESCAPE '\\' \
             ORDER BY usage_count DESC, timestamp DESC \
             LIMIT ?3",
            vec![
                libsql::Value::Text(request.grid_id.clone()),
                libsql::Value::Text(like_pattern.clone()),
                libsql::Value::Integer(limit),
            ],
        ),
    };

    let mut rows = db.query(query, libsql::params_from_iter(param_values.iter())).await?;

    let query_lower = request.query.to_lowercase();
    let query_len = query_lower.len() as f64;
    let mut results = Vec::new();

    while let Some(row) = rows.next().await? {
        let prompt_text: String = row.get(1)?;
        let prompt_lower = prompt_text.to_lowercase();

        // Calculate fuzzy score:
        // - Higher if query appears earlier in the text (position-based)
        // - Higher if query is a larger fraction of the text (length ratio)
        let pos = prompt_lower.find(&query_lower).unwrap_or(0) as f64;
        let position_score = 1.0 / (1.0 + pos); // 1.0 if at start, decreases with position
        let length_ratio = query_len / prompt_text.len().max(1) as f64;
        let score = (position_score * 0.6 + length_ratio * 0.4).round_to(4);

        results.push(PromptSearchResult {
            id: row.get(0)?,
            prompt_text,
            column_id: row.get(2)?,
            usage_count: row.get(3)?,
            timestamp: row.get(4)?,
            score,
        });
    }

    // Sort by score descending (refine server-side ordering)
    results.sort_by(|a, b| b.score.partial_cmp(&a.score).unwrap_or(std::cmp::Ordering::Equal));

    Ok(results)
}

// ──────────────────────────────────────────────
// Template Commands
// ──────────────────────────────────────────────

/// Save a named prompt template.
#[tauri::command(rename_all = "snake_case")]
pub async fn save_prompt_template(
    state: State<'_, AppState>,
    request: SaveTemplateRequest,
) -> Result<PromptTemplate, AppError> {
    if request.name.trim().is_empty() {
        return Err(AppError::Validation("Template name cannot be empty".into()));
    }
    if request.prompt_text.trim().is_empty() {
        return Err(AppError::Validation("Template prompt cannot be empty".into()));
    }

    let db = state.db.lock().await;
    let now = chrono::Utc::now().to_rfc3339();
    let id = Uuid::new_v4().to_string();

    db.execute(
        "INSERT INTO prompt_templates (id, grid_id, name, prompt_text, column_id, usage_count, created_at, updated_at) \
         VALUES (?1, ?2, ?3, ?4, ?5, 0, ?6, ?6)
         ON CONFLICT(grid_id, name) DO UPDATE SET
            prompt_text = excluded.prompt_text,
            column_id = excluded.column_id,
            updated_at = ?6",
        params![id, request.grid_id, request.name, request.prompt_text, request.column_id, now],
    )
    .await?;

    Ok(PromptTemplate {
        id,
        grid_id: request.grid_id,
        name: request.name,
        prompt_text: request.prompt_text,
        column_id: request.column_id,
        usage_count: 0,
        created_at: now.clone(),
        updated_at: now,
    })
}

/// Get all templates for a grid, optionally filtered by column.
#[tauri::command(rename_all = "snake_case")]
pub async fn get_prompt_templates(
    state: State<'_, AppState>,
    request: GetTemplatesRequest,
) -> Result<Vec<PromptTemplate>, AppError> {
    let db = state.db.lock().await;

    let (query, param_values) = match &request.column_id {
        Some(col) => (
            "SELECT id, grid_id, name, prompt_text, column_id, usage_count, created_at, updated_at \
             FROM prompt_templates WHERE grid_id = ?1 AND (column_id = ?2 OR column_id IS NULL) \
             ORDER BY usage_count DESC, name ASC",
            vec![
                libsql::Value::Text(request.grid_id.clone()),
                libsql::Value::Text(col.clone()),
            ],
        ),
        None => (
            "SELECT id, grid_id, name, prompt_text, column_id, usage_count, created_at, updated_at \
             FROM prompt_templates WHERE grid_id = ?1 \
             ORDER BY usage_count DESC, name ASC",
            vec![libsql::Value::Text(request.grid_id.clone())],
        ),
    };

    let mut rows = db.query(query, libsql::params_from_iter(param_values.iter())).await?;

    let mut templates = Vec::new();
    while let Some(row) = rows.next().await? {
        templates.push(PromptTemplate {
            id: row.get(0)?,
            grid_id: row.get(1)?,
            name: row.get(2)?,
            prompt_text: row.get(3)?,
            column_id: row.get(4)?,
            usage_count: row.get(5)?,
            created_at: row.get(6)?,
            updated_at: row.get(7)?,
        });
    }

    Ok(templates)
}

/// Apply a template (increment usage count) and return the template text.
#[tauri::command(rename_all = "snake_case")]
pub async fn apply_prompt_template(
    state: State<'_, AppState>,
    template_id: String,
    grid_id: String,
) -> Result<String, AppError> {
    let db = state.db.lock().await;

    // Find the template
    let mut rows = db
        .query(
            "SELECT prompt_text FROM prompt_templates WHERE id = ?1 AND grid_id = ?2",
            params![template_id, grid_id],
        )
        .await?;

    let row = rows.next().await?.ok_or_else(|| AppError::NotFound {
        entity: "prompt template".into(),
        id: template_id.clone(),
    })?;

    let prompt_text: String = row.get(0)?;

    // Bump usage count
    db.execute(
        "UPDATE prompt_templates SET usage_count = usage_count + 1, updated_at = datetime('now') \
         WHERE id = ?1",
        params![template_id],
    )
    .await?;

    Ok(prompt_text)
}

/// Delete a prompt template.
#[tauri::command(rename_all = "snake_case")]
pub async fn delete_prompt_template(
    state: State<'_, AppState>,
    template_id: String,
    grid_id: String,
) -> Result<(), AppError> {
    let db = state.db.lock().await;

    let deleted = db
        .execute(
            "DELETE FROM prompt_templates WHERE id = ?1 AND grid_id = ?2",
            params![template_id, grid_id],
        )
        .await?;

    if deleted == 0 {
        return Err(AppError::NotFound {
            entity: "prompt template".into(),
            id: template_id,
        });
    }

    Ok(())
}
```

---

## 6. LRU Eviction Logic

The LRU eviction is handled inline within `save_prompt` after each insert:

```sql
-- Delete entries beyond the 50-entry limit per grid
DELETE FROM prompt_history WHERE id IN (
    SELECT id FROM prompt_history
    WHERE grid_id = ?1
    ORDER BY timestamp DESC
    LIMIT -1 OFFSET 50
);
```

**How it works:**
1. Orders all prompts for the grid by `timestamp DESC` (newest first)
2. `LIMIT -1 OFFSET 50` skips the first 50 (keep them) and selects all remaining
3. Deletes those remaining entries

**Edge cases:**
- `LIMIT -1` is SQLite's syntax for "no limit" (return all rows after offset)
- This is efficient because it uses the `idx_prompt_history_ts` index
- Eviction only happens on INSERT, not on UPDATE (duplicate bumps don't trigger eviction since they don't add new rows)

**Alternative approach** (if `LIMIT -1` is not supported in your libSQL version):
```sql
DELETE FROM prompt_history
WHERE grid_id = ?1 AND id NOT IN (
    SELECT id FROM prompt_history
    WHERE grid_id = ?1
    ORDER BY timestamp DESC
    LIMIT 50
);
```

---

## 7. Duplicate Handling

Duplicates are handled in the `save_prompt` command:

```rust
// Check for existing entry with same grid_id + prompt_text + column_id
let mut existing = db.query(
    "SELECT id, usage_count FROM prompt_history \
     WHERE grid_id = ?1 AND prompt_text = ?2 AND column_id IS NOT DISTINCT FROM ?3",
    params![grid_id, prompt_text, column_id],
).await?;

if let Some(row) = existing.next().await? {
    // Bump existing: update timestamp and increment usage_count
    db.execute(
        "UPDATE prompt_history SET usage_count = usage_count + 1, timestamp = datetime('now') \
         WHERE id = ?1",
        params![existing_id],
    ).await?;
} else {
    // Insert new entry (triggers LRU eviction)
    db.execute(
        "INSERT INTO prompt_history (id, grid_id, prompt_text, column_id, timestamp, usage_count) \
         VALUES (?1, ?2, ?3, ?4, datetime('now'), 1)",
        params![new_id, grid_id, prompt_text, column_id],
    ).await?;
}
```

**Behavior:**
- Same prompt text used again → `usage_count` increments, `timestamp` updates to now
- This pushes the entry to the "top" of the history (most recent)
- The `UNIQUE` constraint prevents true duplicates at the DB level
- `IS NOT DISTINCT FROM` handles NULL comparison for optional `column_id`

---

## 8. Zustand Store: promptHistoryStore

```typescript
// src/lib/grid/prompt-history-store.ts

import { create } from 'zustand';
import { devtools } from 'zustand/middleware';

// ============================================================
// Types
// ============================================================

export interface PromptHistoryEntry {
  id: string;
  gridId: string;
  promptText: string;
  columnId: string | null;
  timestamp: string;
  usageCount: number;
}

export interface PromptTemplate {
  id: string;
  gridId: string;
  name: string;
  promptText: string;
  columnId: string | null;
  usageCount: number;
  createdAt: string;
  updatedAt: string;
}

export interface PromptSearchResult {
  id: string;
  promptText: string;
  columnId: string | null;
  usageCount: number;
  timestamp: string;
  score: number;
}

interface PromptHistoryState {
  // ── History cache ──
  recentPrompts: PromptHistoryEntry[];
  isHistoryLoaded: boolean;

  // ── Templates cache ──
  templates: PromptTemplate[];
  isTemplatesLoaded: boolean;

  // ── Search state ──
  searchResults: PromptSearchResult[];
  isSearching: boolean;

  // ── Cycling state (managed by hook, exposed for UI) ──
  activeHistoryIndex: number;
  isCycling: boolean;

  // ── Actions ──
  setRecentPrompts: (prompts: PromptHistoryEntry[]) => void;
  prependPrompt: (prompt: PromptHistoryEntry) => void;
  removePrompt: (id: string) => void;
  clearHistory: () => void;

  setTemplates: (templates: PromptTemplate[]) => void;
  setTemplateUsage: (id: string) => void;

  setSearchResults: (results: PromptSearchResult[]) => void;
  setIsSearching: (searching: boolean) => void;

  setActiveHistoryIndex: (index: number) => void;
  setIsCycling: (cycling: boolean) => void;
  resetCycleState: () => void;

  clear: () => void;
}

/**
 * promptHistoryStore — in-memory cache for prompt history and templates.
 *
 * This store caches the recent prompts loaded from the database so that
 * Up/Down cycling is instant (no IPC round-trip per keypress). The cache
 * is refreshed when:
 * - A new prompt is saved (prepended to the list)
 * - The user explicitly reloads history
 * - The grid changes (cleared and re-fetched)
 */
export const usePromptHistoryStore = create<PromptHistoryState>()(
  devtools(
    (set, get) => ({
      recentPrompts: [],
      isHistoryLoaded: false,
      templates: [],
      isTemplatesLoaded: false,
      searchResults: [],
      isSearching: false,
      activeHistoryIndex: -1,
      isCycling: false,

      setRecentPrompts: (prompts) =>
        set({
          recentPrompts: prompts,
          isHistoryLoaded: true,
          // Reset cycling state when new data arrives
          activeHistoryIndex: -1,
          isCycling: false,
        }),

      prependPrompt: (prompt) =>
        set((state) => {
          // Avoid duplicates in the cache (the DB handles this too)
          const exists = state.recentPrompts.some(
            (p) => p.promptText === prompt.promptText && p.columnId === prompt.columnId,
          );
          const newPrompts = exists
            ? state.recentPrompts.map((p) =>
                p.promptText === prompt.promptText && p.columnId === prompt.columnId
                  ? { ...p, usageCount: p.usageCount + 1, timestamp: prompt.timestamp }
                  : p,
              )
            : [prompt, ...state.recentPrompts].slice(0, 50);

          return {
            recentPrompts: newPrompts,
            activeHistoryIndex: state.activeHistoryIndex >= 0 ? state.activeHistoryIndex + 1 : -1,
          };
        }),

      removePrompt: (id) =>
        set((state) => ({
          recentPrompts: state.recentPrompts.filter((p) => p.id !== id),
        })),

      clearHistory: () =>
        set({
          recentPrompts: [],
          isHistoryLoaded: false,
          activeHistoryIndex: -1,
          isCycling: false,
        }),

      setTemplates: (templates) =>
        set({
          templates,
          isTemplatesLoaded: true,
        }),

      setTemplateUsage: (id) =>
        set((state) => ({
          templates: state.templates.map((t) =>
            t.id === id ? { ...t, usageCount: t.usageCount + 1 } : t,
          ),
        })),

      setSearchResults: (results) =>
        set({ searchResults: results }),

      setIsSearching: (isSearching) =>
        set({ isSearching }),

      setActiveHistoryIndex: (index) =>
        set({ activeHistoryIndex: index }),

      setIsCycling: (isCycling) =>
        set({ isCycling }),

      resetCycleState: () =>
        set({ activeHistoryIndex: -1, isCycling: false }),

      clear: () =>
        set({
          recentPrompts: [],
          isHistoryLoaded: false,
          templates: [],
          isTemplatesLoaded: false,
          searchResults: [],
          isSearching: false,
          activeHistoryIndex: -1,
          isCycling: false,
        }),
    }),
    { name: 'prompt-history-store' },
  ),
);
```

---

## 9. TypeScript Hook: usePromptHistory

```typescript
// src/hooks/usePromptHistory.ts

import { useCallback, useRef, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import {
  usePromptHistoryStore,
  type PromptHistoryEntry,
  type PromptSearchResult,
} from '@/lib/grid/prompt-history-store';

interface UsePromptHistoryOptions {
  /** The current grid ID. Required. */
  gridId: string;
  /** Optional column ID to filter history to a specific column. */
  columnId?: string;
  /** Called when a history entry is selected via Up/Down cycling. */
  onSelect?: (promptText: string) => void;
}

interface UsePromptHistoryReturn {
  /** The current text being displayed from history cycling. */
  cycledText: string | null;
  /** Whether we're currently cycling through history. */
  isCycling: boolean;
  /** Current position in the history list (-1 = not cycling). */
  historyIndex: number;
  /** Total number of cached history entries. */
  historyLength: number;

  /** Cycle backward (most recent first). Called on ArrowUp. */
  cycleBackward: () => void;
  /** Cycle forward (toward current input). Called on ArrowDown. */
  cycleForward: () => void;
  /** Reset to pre-cycling state. Called on Escape. */
  resetCycle: () => void;

  /** Save a prompt to history. Called after generation. */
  savePrompt: (promptText: string) => Promise<void>;
  /** Delete a prompt from history. */
  deletePrompt: (id: string) => Promise<void>;
  /** Search prompts with fuzzy matching. */
  searchPrompts: (query: string) => Promise<PromptSearchResult[]>;

  /** Load/reload history from the database. */
  loadHistory: () => Promise<void>;
}

/**
 * Hook for managing prompt history cycling in a textarea.
 *
 * Usage:
 * ```tsx
 * const {
 *   cycledText, isCycling, historyIndex, historyLength,
 *   cycleBackward, cycleForward, resetCycle, savePrompt, loadHistory
 * } = usePromptHistory({ gridId: currentGridId, columnId: activeColumnId });
 * ```
 */
export function usePromptHistory({
  gridId,
  columnId,
  onSelect,
}: UsePromptHistoryOptions): UsePromptHistoryReturn {
  const recentPrompts = usePromptHistoryStore((s) => s.recentPrompts);
  const isCycling = usePromptHistoryStore((s) => s.isCycling);
  const historyIndex = usePromptHistoryStore((s) => s.activeHistoryIndex);

  const setRecentPrompts = usePromptHistoryStore((s) => s.setRecentPrompts);
  const prependPrompt = usePromptHistoryStore((s) => s.prependPrompt);
  const removePrompt = usePromptHistoryStore((s) => s.removePrompt);
  const setActiveHistoryIndex = usePromptHistoryStore((s) => s.setActiveHistoryIndex);
  const setIsCycling = usePromptHistoryStore((s) => s.setIsCycling);
  const resetCycleState = usePromptHistoryStore((s) => s.resetCycleState);
  const setSearchResults = usePromptHistoryStore((s) => s.setSearchResults);
  const setIsSearching = usePromptHistoryStore((s) => s.setIsSearching);

  // Store the original input text before cycling started
  const originalTextRef = useRef<string>('');
  // Track whether we've started cycling
  const cyclingRef = useRef<boolean>(false);

  // ── Load history from DB ──
  const loadHistory = useCallback(async () => {
    try {
      const entries = await invoke<PromptHistoryEntry[]>('get_recent_prompts', {
        request: { gridId, columnId, limit: 50 },
      });
      setRecentPrompts(entries);
    } catch (err) {
      console.error('Failed to load prompt history:', err);
    }
  }, [gridId, columnId, setRecentPrompts]);

  // ── Save prompt ──
  const savePrompt = useCallback(
    async (promptText: string) => {
      if (!promptText.trim()) return;
      try {
        const entry = await invoke<PromptHistoryEntry>('save_prompt', {
          request: { gridId, columnId, promptText: promptText.trim() },
        });
        // Update the in-memory cache immediately
        prependPrompt(entry);
      } catch (err) {
        console.error('Failed to save prompt to history:', err);
      }
    },
    [gridId, columnId, prependPrompt],
  );

  // ── Delete prompt ──
  const deletePrompt = useCallback(
    async (id: string) => {
      try {
        await invoke('delete_prompt', { request: { id, gridId } });
        removePrompt(id);
      } catch (err) {
        console.error('Failed to delete prompt:', err);
      }
    },
    [gridId, removePrompt],
  );

  // ── Search prompts ──
  const searchPrompts = useCallback(
    async (query: string): Promise<PromptSearchResult[]> => {
      if (!query.trim()) {
        setSearchResults([]);
        return [];
      }
      setIsSearching(true);
      try {
        const results = await invoke<PromptSearchResult[]>('search_prompts', {
          request: { gridId, columnId, query: query.trim(), limit: 20 },
        });
        setSearchResults(results);
        return results;
      } catch (err) {
        console.error('Failed to search prompts:', err);
        return [];
      } finally {
        setIsSearching(false);
      }
    },
    [gridId, columnId, setSearchResults, setIsSearching],
  );

  // ── Cycle backward (Up Arrow) ──
  const cycleBackward = useCallback(() => {
    if (recentPrompts.length === 0) return;

    if (!cyclingRef.current) {
      // Starting a new cycle — save the current text
      cyclingRef.current = true;
      setIsCycling(true);
      setActiveHistoryIndex(0);
      const entry = recentPrompts[0];
      onSelect?.(entry.promptText);
      return;
    }

    const newIndex = historyIndex + 1;
    if (newIndex >= recentPrompts.length) return; // Stop at the oldest entry

    setActiveHistoryIndex(newIndex);
    const entry = recentPrompts[newIndex];
    onSelect?.(entry.promptText);
  }, [recentPrompts, historyIndex, onSelect, setActiveHistoryIndex, setIsCycling]);

  // ── Cycle forward (Down Arrow) ──
  const cycleForward = useCallback(() => {
    if (!cyclingRef.current) return;

    if (historyIndex <= 0) {
      // At the newest entry — exit cycling
      resetCycleState();
      cyclingRef.current = false;
      return;
    }

    const newIndex = historyIndex - 1;
    if (newIndex < 0) {
      // Back to current input state
      resetCycleState();
      cyclingRef.current = false;
      onSelect?.(originalTextRef.current);
      return;
    }

    setActiveHistoryIndex(newIndex);
    const entry = recentPrompts[newIndex];
    onSelect?.(entry.promptText);
  }, [historyIndex, recentPrompts, onSelect, setActiveHistoryIndex, resetCycleState]);

  // ── Reset cycle ──
  const resetCycle = useCallback(() => {
    cyclingRef.current = false;
    resetCycleState();
  }, [resetCycleState]);

  return {
    cycledText: isCycling && historyIndex >= 0 ? recentPrompts[historyIndex]?.promptText ?? null : null,
    isCycling,
    historyIndex,
    historyLength: recentPrompts.length,
    cycleBackward,
    cycleForward,
    resetCycle,
    savePrompt,
    deletePrompt,
    searchPrompts,
    loadHistory,
  };
}
```

---

## 10. Prompt Input Component with History Cycling

This component wraps a textarea with Up/Down history cycling, search, and keyboard shortcut hints. It follows the existing P1-2 `GenerateCellDialog` pattern.

```tsx
// src/components/grid/PromptInputWithHistory.tsx

import React, {
  useState,
  useCallback,
  useRef,
  useEffect,
  useMemo,
} from 'react';
import { usePromptHistory } from '@/hooks/usePromptHistory';
import type { PromptHistoryEntry } from '@/lib/grid/prompt-history-store';

// ============================================================
// Component Props
// ============================================================

export interface PromptInputWithHistoryProps {
  gridId: string;
  columnId?: string;
  columnName?: string;
  initialValue?: string;
  placeholder?: string;
  disabled?: boolean;
  rows?: number;
  onSubmit: (promptText: string) => void;
  onCancel?: () => void;
}

// ============================================================
// PromptInputWithHistory
// ============================================================

export const PromptInputWithHistory: React.FC<PromptInputWithHistoryProps> = ({
  gridId,
  columnId,
  columnName,
  initialValue = '',
  placeholder,
  disabled = false,
  rows = 3,
  onSubmit,
  onCancel,
}) => {
  const [inputValue, setInputValue] = useState(initialValue);
  const [showHistoryDropdown, setShowHistoryDropdown] = useState(false);
  const [showTemplatesDropdown, setShowTemplatesDropdown] = useState(false);
  const [showSearchPanel, setShowSearchPanel] = useState(false);
  const [searchQuery, setSearchQuery] = useState('');
  const [dropdownIndex, setDropdownIndex] = useState(0);

  const textareaRef = useRef<HTMLTextAreaElement>(null);
  const containerRef = useRef<HTMLDivElement>(null);
  const originalInputRef = useRef<string>(initialValue);

  const {
    cycledText,
    isCycling,
    historyIndex,
    historyLength,
    cycleBackward,
    cycleForward,
    resetCycle,
    savePrompt,
    deletePrompt,
    searchPrompts,
    loadHistory,
  } = usePromptHistory({
    gridId,
    columnId,
    onSelect: (text) => {
      setInputValue(text);
      // Move cursor to end
      requestAnimationFrame(() => {
        if (textareaRef.current) {
          textareaRef.current.selectionStart = textareaRef.current.value.length;
          textareaRef.current.selectionEnd = textareaRef.current.value.length;
          textareaRef.current.focus();
        }
      });
    },
  });

  // Load history on mount
  useEffect(() => {
    loadHistory();
  }, [loadHistory]);

  // ── Keyboard handler ──
  const handleKeyDown = useCallback(
    (e: React.KeyboardEvent<HTMLTextAreaElement>) => {
      // Don't intercept when search panel is open
      if (showSearchPanel) {
        if (e.key === 'Escape') {
          setShowSearchPanel(false);
          setSearchQuery('');
          e.stopPropagation();
        }
        return;
      }

      // Cmd/Ctrl+Enter: submit
      if (e.key === 'Enter' && (e.metaKey || e.ctrlKey)) {
        e.preventDefault();
        handleSubmit();
        return;
      }

      // Cmd/Ctrl+K: open search
      if ((e.key === 'k' || e.key === 'K') && (e.metaKey || e.ctrlKey)) {
        e.preventDefault();
        setShowSearchPanel(true);
        setSearchQuery('');
        setTimeout(() => {
          const searchInput = document.getElementById('prompt-search-input');
          searchInput?.focus();
        }, 50);
        return;
      }

      // Escape: reset cycling, or close dropdowns
      if (e.key === 'Escape') {
        if (showHistoryDropdown || showTemplatesDropdown) {
          setShowHistoryDropdown(false);
          setShowTemplatesDropdown(false);
          e.stopPropagation();
          return;
        }
        if (isCycling) {
          e.preventDefault();
          resetCycle();
          setInputValue(originalInputRef.current);
          return;
        }
        return;
      }

      // Up Arrow: cycle backward through history
      if (e.key === 'ArrowUp' && !showHistoryDropdown && !showTemplatesDropdown) {
        // Only intercept if cursor is at the start or textarea is empty
        const textarea = e.currentTarget;
        if (textarea.selectionStart === 0 && textarea.selectionEnd === 0) {
          e.preventDefault();
          originalInputRef.current = inputValue;
          cycleBackward();
          return;
        }
      }

      // Down Arrow: cycle forward through history
      if (e.key === 'ArrowDown' && !showHistoryDropdown && !showTemplatesDropdown) {
        if (isCycling) {
          e.preventDefault();
          cycleForward();
          return;
        }
      }

      // Slash: open template picker (when at start)
      if (e.key === '/' && inputValue === '' && !showTemplatesDropdown) {
        e.preventDefault();
        setShowTemplatesDropdown(true);
        setDropdownIndex(0);
        return;
      }
    },
    [
      inputValue,
      isCycling,
      showHistoryDropdown,
      showTemplatesDropdown,
      showSearchPanel,
      cycleBackward,
      cycleForward,
      resetCycle,
      handleSubmit,
    ],
  );

  // ── Submit handler ──
  const handleSubmit = useCallback(() => {
    const text = inputValue.trim();
    if (!text || disabled) return;

    // Save to history before submitting
    savePrompt(text);

    onSubmit(text);

    // Reset cycling state after submit
    resetCycle();
    originalInputRef.current = text;
  }, [inputValue, disabled, savePrompt, onSubmit, resetCycle]);

  // ── Close dropdowns on outside click ──
  useEffect(() => {
    const handleClickOutside = (e: MouseEvent) => {
      if (
        containerRef.current &&
        !containerRef.current.contains(e.target as Node)
      ) {
        setShowHistoryDropdown(false);
        setShowTemplatesDropdown(false);
      }
    };
    document.addEventListener('mousedown', handleClickOutside);
    return () => document.removeEventListener('mousedown', handleClickOutside);
  }, []);

  return (
    <div ref={containerRef} className="relative w-full">
      {/* ── Textarea ── */}
      <textarea
        ref={textareaRef}
        value={inputValue}
        onChange={(e) => {
          setInputValue(e.target.value);
          // Reset cycling when user types
          if (isCycling) {
            resetCycle();
          }
        }}
        onKeyDown={handleKeyDown}
        placeholder={placeholder ?? `Describe what you want${columnName ? ` in ${columnName}` : ''}...`}
        rows={rows}
        className="w-full rounded-lg bg-bg border border-border px-3 py-2.5
                   text-sm text-fg placeholder:text-fg-dim
                   focus:border-amber focus:ring-1 focus:ring-amber/20
                   resize-none outline-none transition-colors
                   pr-16"
        disabled={disabled}
        autoComplete="off"
        spellCheck={false}
      />

      {/* ── Keyboard shortcut hint tooltip ── */}
      <div className="absolute right-2 bottom-2 flex items-center gap-1.5 pointer-events-none">
        <span className="text-[10px] text-fg-dim font-medium">↑↓ history</span>
        <span className="text-[10px] text-fg-dim/50">·</span>
        <span className="text-[10px] text-fg-dim font-medium">⌘K search</span>
      </div>

      {/* ── History position indicator (when cycling) ── */}
      {isCycling && (
        <div className="absolute left-2 bottom-1.5 flex items-center gap-1 pointer-events-none">
          <span className="text-[10px] text-amber font-mono">
            {historyIndex + 1}/{historyLength}
          </span>
          <span className="text-[10px] text-fg-dim">history</span>
        </div>
      )}

      {/* ── History dropdown button ── */}
      <button
        type="button"
        className="absolute right-2 top-2 w-6 h-6 flex items-center justify-center
                   rounded text-fg-muted hover:text-fg hover:bg-card-hover
                   transition-colors cursor-pointer"
        onClick={() => {
          setShowHistoryDropdown(!showHistoryDropdown);
          setShowTemplatesDropdown(false);
        }}
        title="Prompt history"
        aria-label="Show prompt history"
      >
        <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2">
          <circle cx="12" cy="12" r="10" />
          <polyline points="12,6 12,12 16,14" />
        </svg>
      </button>

      {/* ── History dropdown list ── */}
      {showHistoryDropdown && <HistoryDropdown
        entries={[]} // Populated from store — see integration below
        onSelect={(entry) => {
          setInputValue(entry.promptText);
          setShowHistoryDropdown(false);
          textareaRef.current?.focus();
        }}
        onDelete={(id) => {
          deletePrompt(id);
        }}
      />}

      {/* ── Search panel ── */}
      {showSearchPanel && <SearchPanel
        query={searchQuery}
        onChange={setSearchQuery}
        onClose={() => {
          setShowSearchPanel(false);
          setSearchQuery('');
        }}
        onSelect={(text) => {
          setInputValue(text);
          setShowSearchPanel(false);
          setSearchQuery('');
          textareaRef.current?.focus();
        }}
        gridId={gridId}
        columnId={columnId}
      />}
    </div>
  );
};

// ============================================================
// HistoryDropdown Sub-Component
// ============================================================

interface HistoryDropdownProps {
  entries: PromptHistoryEntry[];
  onSelect: (entry: PromptHistoryEntry) => void;
  onDelete: (id: string) => void;
}

const HistoryDropdown: React.FC<HistoryDropdownProps> = ({
  entries,
  onSelect,
  onDelete,
}) => {
  if (entries.length === 0) {
    return (
      <div className="absolute bottom-full left-0 right-0 mb-1 rounded-lg border border-border
                      bg-card shadow-xl shadow-black/40 backdrop-blur-sm p-3">
        <p className="text-xs text-fg-dim text-center">No history yet</p>
      </div>
    );
  }

  return (
    <div className="absolute bottom-full left-0 right-0 mb-1 rounded-lg border border-border
                    bg-card shadow-xl shadow-black/40 backdrop-blur-sm max-h-64 overflow-y-auto">
      {entries.map((entry) => (
        <div
          key={entry.id}
          className="flex items-center gap-2 px-3 py-2 hover:bg-card-hover
                     cursor-pointer transition-colors group border-b border-border last:border-b-0"
          onClick={() => onSelect(entry)}
        >
          {/* Usage count badge */}
          {entry.usageCount > 1 && (
            <span className="text-[10px] font-mono text-amber bg-amber/10 px-1 rounded shrink-0">
              ×{entry.usageCount}
            </span>
          )}

          {/* Prompt text */}
          <p className="text-xs text-fg truncate flex-1">{entry.promptText}</p>

          {/* Delete button (hover) */}
          <button
            className="opacity-0 group-hover:opacity-100 text-fg-dim hover:text-red
                       transition-all text-xs shrink-0"
            onClick={(e) => {
              e.stopPropagation();
              onDelete(entry.id);
            }}
            title="Remove from history"
          >
            ✕
          </button>
        </div>
      ))}
    </div>
  );
};

// ============================================================
// SearchPanel Sub-Component
// ============================================================

interface SearchPanelProps {
  query: string;
  onChange: (q: string) => void;
  onClose: () => void;
  onSelect: (text: string) => void;
  gridId: string;
  columnId?: string;
}

const SearchPanel: React.FC<SearchPanelProps> = ({
  query,
  onChange,
  onClose,
  onSelect,
  gridId,
  columnId,
}) => {
  const [results, setResults] = useState<Array<{ id: string; promptText: string; score: number }>>([]);
  const [loading, setLoading] = useState(false);
  const debounceRef = useRef<ReturnType<typeof setTimeout>>();

  const handleSearch = useCallback((q: string) => {
    onChange(q);
    if (debounceRef.current) clearTimeout(debounceRef.current);

    if (!q.trim()) {
      setResults([]);
      return;
    }

    setLoading(true);
    debounceRef.current = setTimeout(async () => {
      // In practice, call the searchPrompts from the hook
      // For this sub-component, we use a simpler inline invoke
      try {
        const res = await (window as any).__promptSearch?.(gridId, columnId, q);
        if (res) {
          setResults(res.map((r: any) => ({
            id: r.id,
            promptText: r.promptText,
            score: r.score,
          })));
        }
      } catch {
        setResults([]);
      } finally {
        setLoading(false);
      }
    }, 200);
  }, [onChange, gridId, columnId]);

  useEffect(() => {
    return () => {
      if (debounceRef.current) clearTimeout(debounceRef.current);
    };
  }, []);

  return (
    <div className="absolute inset-0 z-30 flex items-start justify-center pt-8 pointer-events-none">
      <div className="w-full max-w-lg rounded-xl border border-border bg-card
                      shadow-2xl shadow-black/50 pointer-events-auto overflow-hidden">
        {/* Search input */}
        <div className="flex items-center gap-2 px-4 py-3 border-b border-border">
          <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor"
               strokeWidth="2" className="text-fg-muted shrink-0">
            <circle cx="11" cy="11" r="8" />
            <line x1="21" y1="21" x2="16.65" y2="16.65" />
          </svg>
          <input
            id="prompt-search-input"
            type="text"
            value={query}
            onChange={(e) => handleSearch(e.target.value)}
            placeholder="Search prompt history..."
            className="flex-1 bg-transparent text-sm text-fg placeholder:text-fg-dim
                       outline-none"
            autoFocus
          />
          <button
            className="text-fg-muted hover:text-fg transition-colors text-xs"
            onClick={onClose}
          >
            Esc
          </button>
        </div>

        {/* Results */}
        <div className="max-h-72 overflow-y-auto">
          {loading && (
            <div className="px-4 py-6 text-center">
              <div className="w-4 h-4 border-2 border-amber/30 border-t-amber rounded-full
                              animate-spin mx-auto" />
            </div>
          )}
          {!loading && results.length === 0 && query.trim() && (
            <p className="px-4 py-6 text-center text-xs text-fg-dim">No matching prompts</p>
          )}
          {!loading && results.map((r) => (
            <div
              key={r.id}
              className="flex items-center gap-3 px-4 py-2.5 hover:bg-card-hover
                         cursor-pointer transition-colors"
              onClick={() => onSelect(r.promptText)}
            >
              <span className="text-[10px] font-mono text-amber/70 w-10 text-right shrink-0">
                {(r.score * 100).toFixed(0)}%
              </span>
              <p className="text-xs text-fg truncate flex-1">{r.promptText}</p>
            </div>
          ))}
          {!loading && !query.trim() && (
            <p className="px-4 py-4 text-center text-[11px] text-fg-dim">
              Type to search through your prompt history
            </p>
          )}
        </div>
      </div>
    </div>
  );
};
```

---

## 11. Keyboard Shortcut Tooltip

The tooltip is integrated directly into the `PromptInputWithHistory` component (see §10). Here's the standalone pattern for reuse in other input components:

```tsx
// src/components/ui/KeyboardHint.tsx

import React from 'react';

interface KeyboardHintProps {
  hints: { keys: string; label: string }[];
  className?: string;
}

/**
 * Small inline keyboard shortcut hint for form inputs.
 * Renders as muted text in the bottom-right corner of an input container.
 */
export const KeyboardHint: React.FC<KeyboardHintProps> = ({ hints, className }) => {
  return (
    <div className={`absolute right-2 bottom-2 flex items-center gap-1.5 pointer-events-none ${className ?? ''}`}>
      {hints.map((hint, i) => (
        <React.Fragment key={hint.keys}>
          {i > 0 && <span className="text-[10px] text-fg-dim/50">·</span>}
          <span className="text-[10px] text-fg-dim font-medium">
            {hint.keys} {hint.label}
          </span>
        </React.Fragment>
      ))}
    </div>
  );
};

// Usage:
// <KeyboardHint hints={[{ keys: '↑↓', label: 'history' }, { keys: '⌘K', label: 'search' }]} />
```

---

## 12. Prompt Templates System

Templates let users save frequently used prompts with human-readable names.

### Template Picker (integrated into dialog)

```tsx
// src/components/grid/TemplatePicker.tsx

import React, { useState, useCallback, useEffect } from 'react';
import { invoke } from '@tauri-apps/api/core';
import type { PromptTemplate } from '@/lib/grid/prompt-history-store';

interface TemplatePickerProps {
  gridId: string;
  columnId?: string;
  onSelect: (templateText: string) => void;
  onClose: () => void;
}

/**
 * Template picker panel. Shows saved templates for the current grid.
 * Users can select a template to fill the prompt textarea, or save
 * the current input as a new template.
 */
export const TemplatePicker: React.FC<TemplatePickerProps> = ({
  gridId,
  columnId,
  onSelect,
  onClose,
}) => {
  const [templates, setTemplates] = useState<PromptTemplate[]>([]);
  const [loading, setLoading] = useState(true);
  const [showSaveForm, setShowSaveForm] = useState(false);
  const [newTemplateName, setNewTemplateName] = useState('');

  useEffect(() => {
    loadTemplates();
  }, [gridId, columnId]);

  const loadTemplates = async () => {
    try {
      const result = await invoke<PromptTemplate[]>('get_prompt_templates', {
        request: { gridId, columnId },
      });
      setTemplates(result);
    } catch (err) {
      console.error('Failed to load templates:', err);
    } finally {
      setLoading(false);
    }
  };

  const handleSelect = useCallback(
    async (template: PromptTemplate) => {
      try {
        const text = await invoke<string>('apply_prompt_template', {
          templateId: template.id,
          gridId,
        });
        onSelect(text);
        onClose();
      } catch (err) {
        console.error('Failed to apply template:', err);
      }
    },
    [gridId, onSelect, onClose],
  );

  const handleSave = async () => {
    if (!newTemplateName.trim()) return;

    try {
      // The prompt text is passed from the parent via a data attribute or context
      const promptText = (document.querySelector('[data-current-prompt]') as HTMLElement)?.dataset.currentPrompt ?? '';

      await invoke('save_prompt_template', {
        request: {
          gridId,
          name: newTemplateName.trim(),
          promptText,
          columnId,
        },
      });

      setNewTemplateName('');
      setShowSaveForm(false);
      loadTemplates();
    } catch (err) {
      console.error('Failed to save template:', err);
    }
  };

  const handleDelete = async (id: string) => {
    try {
      await invoke('delete_prompt_template', { templateId: id, gridId });
      setTemplates((prev) => prev.filter((t) => t.id !== id));
    } catch (err) {
      console.error('Failed to delete template:', err);
    }
  };

  return (
    <div className="absolute bottom-full left-0 right-0 mb-1 rounded-lg border border-border
                    bg-card shadow-xl shadow-black/40 backdrop-blur-sm max-h-80 overflow-y-auto">
      {/* Header */}
      <div className="flex items-center justify-between px-3 py-2 border-b border-border">
        <span className="text-xs font-medium text-fg-muted">Templates</span>
        <div className="flex gap-1">
          <button
            className="text-[10px] px-2 py-0.5 rounded bg-amber/10 text-amber
                       hover:bg-amber/20 transition-colors cursor-pointer"
            onClick={() => setShowSaveForm(!showSaveForm)}
          >
            + Save current
          </button>
          <button
            className="text-fg-muted hover:text-fg transition-colors text-xs cursor-pointer"
            onClick={onClose}
          >
            ✕
          </button>
        </div>
      </div>

      {/* Save form */}
      {showSaveForm && (
        <div className="px-3 py-2 border-b border-border flex gap-2">
          <input
            type="text"
            value={newTemplateName}
            onChange={(e) => setNewTemplateName(e.target.value)}
            placeholder="Template name..."
            className="flex-1 bg-bg border border-border rounded px-2 py-1
                       text-xs text-fg placeholder:text-fg-dim outline-none
                       focus:border-amber"
            autoFocus
            onKeyDown={(e) => {
              if (e.key === 'Enter') handleSave();
              if (e.key === 'Escape') setShowSaveForm(false);
            }}
          />
          <button
            className="text-xs px-2 py-1 rounded bg-amber text-black
                       hover:bg-amber-bright transition-colors cursor-pointer
                       disabled:opacity-40"
            disabled={!newTemplateName.trim()}
            onClick={handleSave}
          >
            Save
          </button>
        </div>
      )}

      {/* Template list */}
      {loading && (
        <div className="px-3 py-4 text-center text-xs text-fg-dim">Loading...</div>
      )}
      {!loading && templates.length === 0 && (
        <div className="px-3 py-4 text-center text-xs text-fg-dim">
          No templates saved yet. Use "+ Save current" to create one.
        </div>
      )}
      {templates.map((template) => (
        <div
          key={template.id}
          className="flex items-center gap-2 px-3 py-2 hover:bg-card-hover
                     cursor-pointer transition-colors group border-b border-border last:border-b-0"
          onClick={() => handleSelect(template)}
        >
          {/* Usage badge */}
          {template.usageCount > 0 && (
            <span className="text-[10px] font-mono text-green bg-green/10 px-1 rounded shrink-0">
              ×{template.usageCount}
            </span>
          )}

          {/* Template name */}
          <span className="text-xs font-medium text-fg shrink-0 w-24 truncate">
            {template.name}
          </span>

          {/* Template text preview */}
          <p className="text-[11px] text-fg-muted truncate flex-1">
            {template.promptText}
          </p>

          {/* Delete button */}
          <button
            className="opacity-0 group-hover:opacity-100 text-fg-dim hover:text-red
                       transition-all text-xs shrink-0"
            onClick={(e) => {
              e.stopPropagation();
              handleDelete(template.id);
            }}
            title="Delete template"
          >
            ✕
          </button>
        </div>
      ))}
    </div>
  );
};
```

---

## 13. Integration with GenerateCellDialog

Integrate the prompt history features into the existing `GenerateCellDialog` from P1-2. Here are the targeted patches:

### 13.1: Add PromptInputWithHistory to the dialog body

```tsx
// Replace the existing textarea section in GenerateCellDialog with:

import { PromptInputWithHistory } from '@/components/grid/PromptInputWithHistory';
import { TemplatePicker } from '@/components/grid/TemplatePicker';

// Inside GenerateCellDialog, replace the textarea block:

{/* ── Prompt textarea with history ── */}
<div>
  <label className="text-xs font-medium text-fg-muted mb-1.5 block">
    Prompt
  </label>
  <PromptInputWithHistory
    gridId={gridId}
    columnId={columnId}
    columnName={columnName}
    initialValue={initialPrompt ?? ''}
    placeholder={`Describe what you want in ${columnName}...`}
    disabled={isGenerating}
    rows={3}
    onSubmit={(text) => {
      setPrompt(text);
      handleGenerate();
    }}
  />
  <div className="flex justify-between mt-1">
    <p className="text-[10px] text-fg-dim">
      Cmd+Enter to generate · Cmd+K to search
    </p>
    <p className="text-[10px] text-fg-dim">{prompt.length} chars</p>
  </div>
</div>

{/* ── Template trigger button ── */}
<div className="flex items-center justify-between">
  <button
    className="text-xs text-fg-muted hover:text-fg transition-colors cursor-pointer
               flex items-center gap-1"
    onClick={() => setShowTemplatePicker(!showTemplatePicker)}
  >
    <svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2">
      <path d="M14 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V8z" />
      <polyline points="14,2 14,8 20,8" />
    </svg>
    Templates
  </button>
  {showTemplatePicker && (
    <TemplatePicker
      gridId={gridId}
      columnId={columnId}
      onSelect={(text) => {
        setPrompt(text);
        setShowTemplatePicker(false);
        textareaRef.current?.focus();
      }}
      onClose={() => setShowTemplatePicker(false)}
    />
  )}
</div>
```

### 13.2: Update the dialog's onKeyDown to handle history cycling

```tsx
// Replace the existing handleKeyDown in GenerateCellDialog:

const handleKeyDown = useCallback(
  (e: React.KeyboardEvent) => {
    // Cmd+Enter: generate
    if (e.key === 'Enter' && (e.metaKey || e.ctrlKey)) {
      e.preventDefault();
      handleGenerate();
      return;
    }

    // The PromptInputWithHistory component handles Up/Down cycling internally,
    // so we don't need to intercept those keys at the dialog level.
  },
  [handleGenerate],
);
```

### 13.3: Save prompt to history on generation

```tsx
// In the handleGenerate function, after successful generation:

const handleGenerate = useCallback(async () => {
  if (!prompt.trim() || isGenerating) return;

  setIsGenerating(true);

  const request: SingleCellGenerationRequest = {
    gridId,
    rowIndex,
    columnId,
    prompt: prompt.trim(),
    model: selectedModel.id,
    temperature,
    useContext: false,
  };

  try {
    await onGenerate(request);

    // Save prompt to history on successful generation
    try {
      await invoke('save_prompt', {
        request: { gridId, columnId, promptText: prompt.trim() },
      });
      // Update Zustand cache
      usePromptHistoryStore.getState().prependPrompt({
        id: '', // Will be set by the actual response
        gridId,
        promptText: prompt.trim(),
        columnId,
        timestamp: new Date().toISOString(),
        usageCount: 1,
      });
    } catch {
      // Non-critical: don't fail generation if history save fails
      console.warn('Failed to save prompt to history');
    }
  } finally {
    setIsGenerating(false);
  }
}, [prompt, selectedModel, temperature, rowIndex, gridId, columnId, isGenerating, onGenerate]);
```

---

## 14. IPC Layer

```typescript
// src/lib/grid/prompt-history-ipc.ts

import { invoke } from '@tauri-apps/api/core';
import type {
  PromptHistoryEntry,
  PromptTemplate,
  PromptSearchResult,
} from '@/lib/grid/prompt-history-store';

// ── Prompt History ──

export async function savePrompt(
  gridId: string,
  promptText: string,
  columnId?: string,
): Promise<PromptHistoryEntry> {
  return invoke<PromptHistoryEntry>('save_prompt', {
    request: { gridId, columnId, promptText },
  });
}

export async function getRecentPrompts(
  gridId: string,
  columnId?: string,
  limit: number = 50,
): Promise<PromptHistoryEntry[]> {
  return invoke<PromptHistoryEntry[]>('get_recent_prompts', {
    request: { gridId, columnId, limit },
  });
}

export async function deletePrompt(
  id: string,
  gridId: string,
): Promise<void> {
  return invoke('delete_prompt', { request: { id, gridId } });
}

export async function searchPrompts(
  gridId: string,
  query: string,
  columnId?: string,
  limit: number = 20,
): Promise<PromptSearchResult[]> {
  return invoke<PromptSearchResult[]>('search_prompts', {
    request: { gridId, columnId, query, limit },
  });
}

// ── Prompt Templates ──

export async function savePromptTemplate(
  gridId: string,
  name: string,
  promptText: string,
  columnId?: string,
): Promise<PromptTemplate> {
  return invoke<PromptTemplate>('save_prompt_template', {
    request: { gridId, name, promptText, columnId },
  });
}

export async function getPromptTemplates(
  gridId: string,
  columnId?: string,
): Promise<PromptTemplate[]> {
  return invoke<PromptTemplate[]>('get_prompt_templates', {
    request: { gridId, columnId },
  });
}

export async function applyPromptTemplate(
  templateId: string,
  gridId: string,
): Promise<string> {
  return invoke<string>('apply_prompt_template', { templateId, gridId });
}

export async function deletePromptTemplate(
  templateId: string,
  gridId: string,
): Promise<void> {
  return invoke('delete_prompt_template', { templateId, gridId });
}
```

### Tauri capabilities configuration

```json
// src-tauri/capabilities/default.json
// Add these commands to the existing capability:

{
  "identifier": "default",
  "permissions": [
    // ... existing permissions ...
  ],
  "windows": ["main"],
  "ipc": {
    "allowed_commands": [
      // ... existing commands ...
      "save_prompt",
      "get_recent_prompts",
      "delete_prompt",
      "search_prompts",
      "save_prompt_template",
      "get_prompt_templates",
      "apply_prompt_template",
      "delete_prompt_template"
    ]
  }
}
```

---

## 15. Command Registration

Register the new commands in the Tauri app builder:

```rust
// src-tauri/src/main.rs (or wherever .invoke_handler is configured)

use crate::commands::prompt_history::{
    save_prompt,
    get_recent_prompts,
    delete_prompt,
    search_prompts,
    save_prompt_template,
    get_prompt_templates,
    apply_prompt_template,
    delete_prompt_template,
};

fn main() {
    tauri::Builder::default()
        // ... existing setup ...
        .invoke_handler(tauri::generate_handler![
            // ... existing commands ...
            save_prompt,
            get_recent_prompts,
            delete_prompt,
            search_prompts,
            save_prompt_template,
            get_prompt_templates,
            apply_prompt_template,
            delete_prompt_template,
        ])
        .run(tauri::generate_context!())
        .expect("error while running hagrid");
}
```

```rust
// src-tauri/src/commands/mod.rs
// Add the module export:

pub mod prompt_history;
pub mod prompt_history_types;
```

---

## Summary

| Component | File Path | Purpose |
|-----------|-----------|---------|
| DB Migration v10 | `libsql-queries.rs` migrations vec | Creates `prompt_history` + `prompt_templates` tables |
| Rust Types | `commands/prompt_history_types.rs` | Request/response structs |
| Rust Commands | `commands/prompt_history.rs` | 8 Tauri commands with LRU + duplicate handling |
| Zustand Store | `lib/grid/prompt-history-store.ts` | In-memory cache for history + templates |
| Hook | `hooks/usePromptHistory.ts` | Cycle state management (Up/Down/Escape) |
| Input Component | `components/grid/PromptInputWithHistory.tsx` | Textarea with history cycling, search, keyboard hints |
| Template Picker | `components/grid/TemplatePicker.tsx` | Save/apply named prompt templates |
| IPC Layer | `lib/grid/prompt-history-ipc.ts` | TypeScript invoke wrappers |
| Keyboard Hint | `components/ui/KeyboardHint.tsx` | Reusable shortcut tooltip |

### Key behaviors

- **Up Arrow**: Cycles backward through history (most recent first). Only activates when cursor is at start of textarea.
- **Down Arrow**: Cycles forward. When past the newest entry, resets to the user's current input.
- **Escape**: Cancels cycling and restores the original input text.
- **Cmd+K**: Opens the fuzzy search panel for long-tail recall.
- **Cmd+Enter**: Submits the prompt (existing behavior, preserved).
- **Duplicate prompts**: Bump `usage_count` and `timestamp` instead of creating new entries.
- **LRU eviction**: Automatically deletes oldest entries when history exceeds 50 per grid.
- **Templates**: Type `/` at start of empty textarea to open the template picker, or click the "Templates" button.
