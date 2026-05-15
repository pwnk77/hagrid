# P4-2: Cost Tracking Dashboard (Real-Time Token/$ Counter)

> **Priority:** P4 (High — cost visibility and budget control)  
> **Status:** Implementation Guide  
> **Created:** May 14, 2026  
> **Depends on:** [P0-3 Tauri IPC Commands](P0-3-tauri-ipc-commands.md), [P1-1 OpenRouter Rust Client](P1-1-openrouter-rust-client.md), [P1-3 Cell Status Tracking](P1-3-cell-status-tracking.md)  
> **Next:** P4-3 Sharing, P5-1 Team Collaboration

This guide provides production-ready, copy-pasteable code for the **cost tracking and budget management subsystem** in hagrid. Users can monitor real-time spending, see per-model and per-grid breakdowns, set monthly budgets with automatic alerts, estimate costs before running pipelines, and export cost reports as CSV.

---

## Table of Contents

1. [Architecture Overview](#1-architecture-overview)
2. [Cost Tracking Database](#2-cost-tracking-database)
3. [SQL Aggregation Queries](#3-sql-aggregation-queries)
4. [Provider Cost Rates](#4-provider-cost-rates)
5. [Rust Cost Module](#5-rust-cost-module)
6. [Tauri Commands](#6-tauri-commands)
7. [Real-Time Cost Events](#7-real-time-cost-events)
8. [TypeScript Cost Store & Hooks](#8-typescript-cost-store--hooks)
9. [Cost Per Cell (Tooltip & Row Summary)](#9-cost-per-cell-tooltip--row-summary)
10. [CostDashboard Component](#10-costdashboard-component)
11. [Budget Alerts & Hard Stop](#11-budget-alerts--hard-stop)
12. [Cost Estimation (Pre-Flight)](#12-cost-estimation-pre-flight)
13. [CSV Export Cost Report](#13-csv-export-cost-report)
14. [Testing Strategy](#14-testing-strategy)

---

## 1. Architecture Overview

```
┌─────────────────────────────────────────────────────────────────────┐
│                         Hagrid Grid UI                               │
│                                                                      │
│  ┌────────────────────┐      ┌───────────────────────────────────┐  │
│  │  CostDashboard      │      │  Cell Tooltip / Row Summary       │  │
│  │  ┌───────────────┐  │      │  $0.003 · 142 tokens             │  │
│  │  │ Overview      │  │      │  gpt-4o-mini · 12ms              │  │
│  │  │ By Model      │  │      └───────────────────────────────────┘  │
│  │  │ By Grid       │  │                                             │
│  │  │ Budget        │  │      ┌───────────────────────────────────┐  │
│  │  └───────────────┘  │      │  Pre-Flight Cost Estimator        │  │
│  │                      │      │  "100 rows × $0.003/cell = $0.30" │  │
│  │  Today: $1.23       │      │  [ Run ]   [ Cancel ]             │  │
│  │  This Month: $8.47  │      └───────────────────────────────────┘  │
│  │  Budget: $10/10     │                                             │
│  │  ████████░░ 80%     │                                             │
│  │  ⚠️  Approaching    │                                             │
│  │  limit!             │                                             │
│  └──────────┬───────────┘                                             │
└─────────────┼─────────────────────────────────────────────────────────┘
              │ useCostTracking()
              │ invoke('get_cost_summary', ...)
              │ invoke('set_budget', ...)
              │
┌─────────────▼─────────────────────────────────────────────────────────┐
│                         Tauri IPC Layer                                │
│                                                                       │
│  get_cost_summary()   → CostSummary (today, week, month, all-time)    │
│  get_cost_breakdown() → Vec<CostBreakdown> (per-model, per-grid)      │
│  set_budget()         → update settings.cost_limit_usd                │
│  get_budget()         → read current budget + spend                   │
│  get_cost_estimate()  → rows × avg_cost_per_cell                      │
│  export_cost_report() → CSV export of generation_log                  │
│                                                                       │
│  Events:                                                              │
│    hagrid:cost-update     → cumulative totals after each cell          │
│    hagrid:budget-warning  → 80% threshold reached                     │
│    hagrid:budget-exceeded → 100% hard stop triggered                  │
│                                                                       │
└─────────────┬─────────────────────────────────────────────────────────┘
              │
┌─────────────▼─────────────────────────────────────────────────────────┐
│                          Rust Backend                                  │
│                                                                       │
│  ┌─────────────────┐  ┌──────────────────┐  ┌──────────────────────┐  │
│  │ CostService      │  │ ModelPricing     │  │ BudgetManager        │  │
│  │ (queries +       │  │ (per-model       │  │ (set/check budget,   │  │
│  │  aggregation)    │  │  rate lookup)    │  │  emit warnings)      │  │
│  └────────┬────────┘  └────────┬─────────┘  └──────────┬───────────┘  │
│           │                    │                        │              │
│  ┌────────▼────────────────────▼────────────────────────▼──────────┐  │
│  │  libSQL — generation_log table                                    │  │
│  │  (grid_id, model_used, cost_usd, tokens_prompt,                   │  │
│  │   tokens_completion, cells_affected, created_at)                  │  │
│  └─────────────────────────────────────────────────────────────────┘  │
│                                                                       │
│  ┌─────────────────────────────────────────────────────────────────┐  │
│  │  settings table — cost_limit_usd, model_pricing_config (JSON)    │  │
│  └─────────────────────────────────────────────────────────────────┘  │
└───────────────────────────────────────────────────────────────────────┘
```

---

## 2. Cost Tracking Database

The `generation_log` table already exists in the schema (see [database-schema.html](../database-schema.html)). It serves as the economic ledger for all LLM operations.

### Existing Schema

```sql
CREATE TABLE generation_log (
    id TEXT PRIMARY KEY,
    grid_id TEXT NOT NULL REFERENCES grids(id) ON DELETE CASCADE,
    operation TEXT NOT NULL,                       -- generate | transform | enrich | classify | analyze
    prompt_used TEXT NOT NULL,
    model_used TEXT NOT NULL,
    provider TEXT DEFAULT NULL,                    -- 'openrouter' | 'ollama' | 'openai'
    rows_affected INTEGER NOT NULL DEFAULT 0,
    cells_affected INTEGER NOT NULL DEFAULT 0,
    tokens_prompt INTEGER DEFAULT NULL,            -- input_tokens
    tokens_completion INTEGER DEFAULT NULL,        -- output_tokens
    tokens_total INTEGER DEFAULT NULL,
    cost_usd REAL DEFAULT NULL,
    duration_ms INTEGER DEFAULT NULL,
    status TEXT NOT NULL DEFAULT 'success',
    error_message TEXT DEFAULT NULL,
    metadata TEXT DEFAULT '{}',                    -- { "batch_size":10, "concurrency":5 }
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    FOREIGN KEY (grid_id) REFERENCES grids(id) ON DELETE CASCADE
);
```

### Required Schema Additions

```sql
-- Budget settings stored in the existing settings table (no new table needed)
-- Key: 'cost_limit_usd' → JSON number (e.g. "10.0")
-- Key: 'model_pricing_config' → JSON object with per-model rates

-- Add indexes for cost queries (migration)
CREATE INDEX IF NOT EXISTS idx_gen_log_cost_created 
    ON generation_log(created_at);
CREATE INDEX IF NOT EXISTS idx_gen_log_cost_model 
    ON generation_log(model_used);
CREATE INDEX IF NOT EXISTS idx_gen_log_cost_grid 
    ON generation_log(grid_id, created_at);

-- For cost estimation: average cost per cell per model
CREATE VIEW IF NOT EXISTS avg_cost_per_model AS
SELECT 
    model_used,
    AVG(CAST(cost_usd AS REAL) / NULLIF(cells_affected, 0)) AS avg_cost_per_cell,
    AVG(tokens_prompt) AS avg_prompt_tokens,
    AVG(tokens_completion) AS avg_completion_tokens,
    COUNT(*) AS total_operations
FROM generation_log
WHERE status = 'success' 
  AND cost_usd IS NOT NULL 
  AND cells_affected > 0
GROUP BY model_used;
```

### Settings Entries

```sql
-- Default monthly budget
INSERT OR IGNORE INTO settings (key, value, scope) 
VALUES ('cost_limit_usd', '10.0', 'global');

-- Model pricing config (JSON — used when cost_usd is NULL, e.g. Ollama)
INSERT OR IGNORE INTO settings (key, value, scope) 
VALUES ('model_pricing_config', '{
  "openrouter": {
    "openai/gpt-4o-mini": {"input_per_1m": 0.15, "output_per_1m": 0.60},
    "openai/gpt-4o": {"input_per_1m": 2.50, "output_per_1m": 10.00},
    "openai/o1-mini": {"input_per_1m": 1.10, "output_per_1m": 4.40},
    "anthropic/claude-3.5-sonnet": {"input_per_1m": 3.00, "output_per_1m": 15.00},
    "anthropic/claude-sonnet-4": {"input_per_1m": 3.00, "output_per_1m": 15.00},
    "anthropic/claude-opus": {"input_per_1m": 15.00, "output_per_1m": 75.00},
    "google/gemini-1.5-pro": {"input_per_1m": 1.25, "output_per_1m": 5.00},
    "google/gemini-2.0-flash": {"input_per_1m": 0.10, "output_per_1m": 0.40},
    "mistralai/mistral-small": {"input_per_1m": 0.20, "output_per_1m": 0.60},
    "mistralai/mistral-large": {"input_per_1m": 2.00, "output_per_1m": 6.00},
    "meta-llama/llama-3.1-70b-instruct": {"input_per_1m": 0.20, "output_per_1m": 0.60},
    "deepseek/deepseek-chat": {"input_per_1m": 0.14, "output_per_1m": 0.28}
  },
  "ollama": {
    "default": {"input_per_1m": 0.0, "output_per_1m": 0.0}
  }
}', 'global');
```

---

## 3. SQL Aggregation Queries

All queries use parameterized values via libSQL. The pattern follows `research/code/libsql-queries.rs`.

### 3.1 Cost Summary (Today / Week / Month / All-Time)

```sql
-- Cost summary with time windows
SELECT 
    -- Today (UTC date)
    COALESCE(SUM(CASE WHEN date(created_at) = date('now') THEN cost_usd ELSE 0 END), 0) AS cost_today,
    COALESCE(SUM(CASE WHEN date(created_at) = date('now') THEN tokens_total ELSE 0 END), 0) AS tokens_today,
    COALESCE(SUM(CASE WHEN date(created_at) = date('now') THEN cells_affected ELSE 0 END), 0) AS cells_today,
    
    -- This week (last 7 days)
    COALESCE(SUM(CASE WHEN created_at >= datetime('now', '-7 days') THEN cost_usd ELSE 0 END), 0) AS cost_week,
    COALESCE(SUM(CASE WHEN created_at >= datetime('now', '-7 days') THEN tokens_total ELSE 0 END), 0) AS tokens_week,
    COALESCE(SUM(CASE WHEN created_at >= datetime('now', '-7 days') THEN cells_affected ELSE 0 END), 0) AS cells_week,
    
    -- This month (last 30 days)
    COALESCE(SUM(CASE WHEN created_at >= datetime('now', '-30 days') THEN cost_usd ELSE 0 END), 0) AS cost_month,
    COALESCE(SUM(CASE WHEN created_at >= datetime('now', '-30 days') THEN tokens_total ELSE 0 END), 0) AS tokens_month,
    COALESCE(SUM(CASE WHEN created_at >= datetime('now', '-30 days') THEN cells_affected ELSE 0 END), 0) AS cells_month,
    
    -- All time
    COALESCE(SUM(cost_usd), 0) AS cost_all_time,
    COALESCE(SUM(tokens_total), 0) AS tokens_all_time,
    COALESCE(SUM(cells_affected), 0) AS cells_all_time,
    COUNT(*) AS total_operations
FROM generation_log
WHERE status = 'success' AND cost_usd IS NOT NULL;
```

### 3.2 Per-Model Breakdown

```sql
-- Per-model cost breakdown (all time, can add WHERE for time window)
SELECT 
    model_used,
    provider,
    COUNT(*) AS operation_count,
    SUM(cells_affected) AS total_cells,
    COALESCE(SUM(tokens_prompt), 0) AS total_prompt_tokens,
    COALESCE(SUM(tokens_completion), 0) AS total_completion_tokens,
    COALESCE(SUM(tokens_total), 0) AS total_tokens,
    COALESCE(SUM(cost_usd), 0) AS total_cost,
    COALESCE(AVG(cost_usd), 0) AS avg_cost_per_operation,
    COALESCE(AVG(duration_ms), 0) AS avg_duration_ms,
    MIN(created_at) AS first_used,
    MAX(created_at) AS last_used
FROM generation_log
WHERE status = 'success' AND cost_usd IS NOT NULL
GROUP BY model_used, provider
ORDER BY total_cost DESC;
```

### 3.3 Per-Grid Breakdown

```sql
-- Per-grid cost breakdown
SELECT 
    g.id AS grid_id,
    g.name AS grid_name,
    COUNT(gl.id) AS operation_count,
    SUM(gl.cells_affected) AS total_cells,
    COALESCE(SUM(gl.cost_usd), 0) AS total_cost,
    COALESCE(SUM(gl.tokens_total), 0) AS total_tokens,
    COALESCE(AVG(gl.cost_usd), 0) AS avg_cost_per_operation,
    COUNT(DISTINCT gl.model_used) AS models_used
FROM generation_log gl
JOIN grids g ON g.id = gl.grid_id
WHERE gl.status = 'success' AND gl.cost_usd IS NOT NULL
GROUP BY gl.grid_id, g.name
ORDER BY total_cost DESC;
```

### 3.4 Daily Spend (Bar Chart Data)

```sql
-- Daily spend for the last N days
SELECT 
    date(created_at) AS day,
    COUNT(*) AS operations,
    SUM(cells_affected) AS cells_generated,
    COALESCE(SUM(cost_usd), 0) AS total_cost,
    COALESCE(SUM(tokens_total), 0) AS total_tokens
FROM generation_log
WHERE status = 'success' 
  AND cost_usd IS NOT NULL
  AND created_at >= datetime('now', '-30 days')
GROUP BY date(created_at)
ORDER BY day ASC;
```

### 3.5 Budget Status

```sql
-- Current month spend vs budget
SELECT 
    COALESCE(SUM(cost_usd), 0) AS spent_this_month,
    ?1 AS budget,  -- bound parameter: budget value
    CASE 
        WHEN COALESCE(SUM(cost_usd), 0) >= ?1 THEN 'exceeded'
        WHEN COALESCE(SUM(cost_usd), 0) >= ?1 * 0.8 THEN 'warning'
        ELSE 'ok'
    END AS budget_status,
    ROUND((COALESCE(SUM(cost_usd), 0) / ?1) * 100, 1) AS budget_percent
FROM generation_log
WHERE status = 'success'
  AND cost_usd IS NOT NULL
  AND created_at >= datetime('now', '-30 days');
```

### 3.6 Cost Per Cell (Tooltip Data)

```sql
-- Cost for a specific cell (by cell_id stored in metadata or via grid_id + row_index)
SELECT 
    id,
    model_used,
    provider,
    tokens_prompt,
    tokens_completion,
    tokens_total,
    cost_usd,
    duration_ms,
    created_at
FROM generation_log
WHERE grid_id = ?1
  AND status = 'success'
  AND json_extract(metadata, '$.cell_id') = ?2  -- or use cells_affected = 1
ORDER BY created_at DESC
LIMIT 1;
```

---

## 4. Provider Cost Rates

### 4.1 Model Pricing Configuration

Pricing is stored in `settings` table as JSON. The system uses OpenRouter's reported `cost` field first, falling back to the pricing table for estimation or when cost is NULL (e.g., Ollama).

```rust
/// Per-model pricing rate (per 1M tokens).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModelRate {
    pub input_per_1m: f64,
    pub output_per_1m: f64,
}

/// Pricing configuration keyed by provider → model_id.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModelPricingConfig {
    pub openrouter: HashMap<String, ModelRate>,
    pub ollama: HashMap<String, ModelRate>,  // All free (0.0)
}

impl ModelPricingConfig {
    /// Calculate cost for a given model and token counts.
    pub fn calculate_cost(&self, model: &str, provider: &str, input_tokens: u32, output_tokens: u32) -> f64 {
        let rate = self.get_rate(model, provider);
        (input_tokens as f64 / 1_000_000.0) * rate.input_per_1m
            + (output_tokens as f64 / 1_000_000.0) * rate.output_per_1m
    }

    /// Look up rate for a model, falling back to default.
    pub fn get_rate(&self, model: &str, provider: &str) -> ModelRate {
        match provider {
            "ollama" => ModelRate { input_per_1m: 0.0, output_per_1m: 0.0 },
            "openrouter" => self.openrouter.get(model)
                .or_else(|| self.openrouter.values().next())
                .cloned()
                .unwrap_or(ModelRate { input_per_1m: 0.0, output_per_1m: 0.0 }),
            _ => ModelRate { input_per_1m: 0.0, output_per_1m: 0.0 },
        }
    }

    /// Load from settings JSON.
    pub fn from_settings(json: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(json)
    }

    /// Serialize to settings JSON.
    pub fn to_settings(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string(self)
    }
}
```

### 4.2 Default Pricing Table

| Model | Input ($/1M) | Output ($/1M) | Provider |
|-------|-------------|---------------|----------|
| `openai/gpt-4o-mini` | 0.15 | 0.60 | OpenRouter |
| `openai/gpt-4o` | 2.50 | 10.00 | OpenRouter |
| `openai/o1-mini` | 1.10 | 4.40 | OpenRouter |
| `anthropic/claude-3.5-sonnet` | 3.00 | 15.00 | OpenRouter |
| `anthropic/claude-sonnet-4` | 3.00 | 15.00 | OpenRouter |
| `anthropic/claude-opus` | 15.00 | 75.00 | OpenRouter |
| `google/gemini-1.5-pro` | 1.25 | 5.00 | OpenRouter |
| `google/gemini-2.0-flash` | 0.10 | 0.40 | OpenRouter |
| `mistralai/mistral-small` | 0.20 | 0.60 | OpenRouter |
| `mistralai/mistral-large` | 2.00 | 6.00 | OpenRouter |
| `meta-llama/llama-3.1-70b-instruct` | 0.20 | 0.60 | OpenRouter |
| `deepseek/deepseek-chat` | 0.14 | 0.28 | OpenRouter |
| *All Ollama models* | **0.00** | **0.00** | Ollama |

---

## 5. Rust Cost Module

```rust
// src-tauri/src/cost/mod.rs

mod types;
mod service;
mod pricing;

pub use types::*;
pub use service::CostService;
pub use pricing::ModelPricingConfig;
```

### 5.1 Types

```rust
// src-tauri/src/cost/types.rs

use serde::{Deserialize, Serialize};

/// Aggregate cost summary across time windows.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CostSummary {
    pub today: CostPeriod,
    pub this_week: CostPeriod,
    pub this_month: CostPeriod,
    pub all_time: CostPeriod,
}

/// Cost data for a single time period.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CostPeriod {
    pub cost_usd: f64,
    pub total_tokens: i64,
    pub cells_generated: i64,
    pub operation_count: i64,
}

/// Per-entity cost breakdown row.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CostBreakdown {
    pub entity_id: String,
    pub entity_name: String,
    pub operation_count: i64,
    pub total_cells: i64,
    pub prompt_tokens: i64,
    pub completion_tokens: i64,
    pub total_tokens: i64,
    pub total_cost: f64,
    pub avg_cost: f64,
    pub avg_duration_ms: f64,
    pub first_used: Option<String>,
    pub last_used: Option<String>,
}

/// Daily spend data point (for bar chart).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DailySpend {
    pub day: String,  // YYYY-MM-DD
    pub operations: i64,
    pub cells_generated: i64,
    pub total_cost: f64,
    pub total_tokens: i64,
}

/// Budget status.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BudgetStatus {
    pub budget_usd: f64,
    pub spent_usd: f64,
    pub remaining_usd: f64,
    pub percent_used: f64,
    pub status: BudgetLevel,  // ok | warning | exceeded
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BudgetLevel {
    Ok,
    Warning,
    Exceeded,
}

/// Cost estimate before running a pipeline.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CostEstimate {
    pub model: String,
    pub estimated_rows: i64,
    pub estimated_cells: i64,
    pub avg_cost_per_cell: f64,
    pub estimated_total_cost: f64,
    pub low_estimate: f64,
    pub high_estimate: f64,
    pub confidence: String,  // "low" | "medium" | "high"
}

/// Budget alert payload (emitted as Tauri event).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BudgetAlert {
    pub level: BudgetLevel,
    pub budget_usd: f64,
    pub spent_usd: f64,
    pub percent: f64,
    pub message: String,
}

/// Real-time cost update (emitted after each cell generation).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CostUpdate {
    pub grid_id: String,
    pub cell_id: Option<String>,
    pub cost_usd: f64,
    pub tokens_used: i64,
    pub cumulative_today: f64,
    pub cumulative_month: f64,
    pub budget_status: BudgetStatus,
}
```

### 5.2 CostService

```rust
// src-tauri/src/cost/service.rs

use libsql::Connection;
use serde_json;
use std::sync::Arc;
use tauri::{AppHandle, Emitter};
use anyhow::{Context, Result};

use super::types::*;
use super::pricing::ModelPricingConfig;

/// Service for all cost tracking, aggregation, and budget operations.
#[derive(Clone)]
pub struct CostService {
    conn: Arc<Connection>,
}

impl CostService {
    pub fn new(conn: Arc<Connection>) -> Self {
        Self { conn }
    }

    // ── Cost Summary ─────────────────────────────────────────────

    /// Get aggregated cost summary across all time windows.
    pub async fn get_cost_summary(&self) -> Result<CostSummary> {
        let mut row = self.conn
            .query(
                r#"
                SELECT 
                    COALESCE(SUM(CASE WHEN date(created_at) = date('now') THEN cost_usd ELSE 0 END), 0),
                    COALESCE(SUM(CASE WHEN date(created_at) = date('now') THEN tokens_total ELSE 0 END), 0),
                    COALESCE(SUM(CASE WHEN date(created_at) = date('now') THEN cells_affected ELSE 0 END), 0),
                    COUNT(CASE WHEN date(created_at) = date('now') THEN 1 END),
                    
                    COALESCE(SUM(CASE WHEN created_at >= datetime('now', '-7 days') THEN cost_usd ELSE 0 END), 0),
                    COALESCE(SUM(CASE WHEN created_at >= datetime('now', '-7 days') THEN tokens_total ELSE 0 END), 0),
                    COALESCE(SUM(CASE WHEN created_at >= datetime('now', '-7 days') THEN cells_affected ELSE 0 END), 0),
                    COUNT(CASE WHEN created_at >= datetime('now', '-7 days') THEN 1 END),
                    
                    COALESCE(SUM(CASE WHEN created_at >= datetime('now', '-30 days') THEN cost_usd ELSE 0 END), 0),
                    COALESCE(SUM(CASE WHEN created_at >= datetime('now', '-30 days') THEN tokens_total ELSE 0 END), 0),
                    COALESCE(SUM(CASE WHEN created_at >= datetime('now', '-30 days') THEN cells_affected ELSE 0 END), 0),
                    COUNT(CASE WHEN created_at >= datetime('now', '-30 days') THEN 1 END),
                    
                    COALESCE(SUM(cost_usd), 0),
                    COALESCE(SUM(tokens_total), 0),
                    COALESCE(SUM(cells_affected), 0),
                    COUNT(*)
                FROM generation_log
                WHERE status = 'success' AND cost_usd IS NOT NULL
                "#,
                (),
            )
            .await?
            .next()
            .await?
            .context("No cost summary row returned")?;

        Ok(CostSummary {
            today: CostPeriod {
                cost_usd: row.get(0)?,
                total_tokens: row.get(1)?,
                cells_generated: row.get(2)?,
                operation_count: row.get(3)?,
            },
            this_week: CostPeriod {
                cost_usd: row.get(4)?,
                total_tokens: row.get(5)?,
                cells_generated: row.get(6)?,
                operation_count: row.get(7)?,
            },
            this_month: CostPeriod {
                cost_usd: row.get(8)?,
                total_tokens: row.get(9)?,
                cells_generated: row.get(10)?,
                operation_count: row.get(11)?,
            },
            all_time: CostPeriod {
                cost_usd: row.get(12)?,
                total_tokens: row.get(13)?,
                cells_generated: row.get(14)?,
                operation_count: row.get(15)?,
            },
        })
    }

    // ── Per-Model Breakdown ──────────────────────────────────────

    /// Get cost breakdown grouped by model.
    pub async fn get_model_breakdown(&self) -> Result<Vec<CostBreakdown>> {
        let mut rows = self.conn
            .query(
                r#"
                SELECT 
                    model_used,
                    model_used,
                    COUNT(*),
                    SUM(cells_affected),
                    COALESCE(SUM(tokens_prompt), 0),
                    COALESCE(SUM(tokens_completion), 0),
                    COALESCE(SUM(tokens_total), 0),
                    COALESCE(SUM(cost_usd), 0),
                    COALESCE(AVG(cost_usd), 0),
                    COALESCE(AVG(duration_ms), 0),
                    MIN(created_at),
                    MAX(created_at)
                FROM generation_log
                WHERE status = 'success' AND cost_usd IS NOT NULL
                GROUP BY model_used
                ORDER BY total_cost DESC
                "#,
                (),
            )
            .await?;

        let mut breakdowns = Vec::new();
        while let Some(row) = rows.next().await? {
            breakdowns.push(CostBreakdown {
                entity_id: row.get(0)?,
                entity_name: row.get(1)?,
                operation_count: row.get(2)?,
                total_cells: row.get(3)?,
                prompt_tokens: row.get(4)?,
                completion_tokens: row.get(5)?,
                total_tokens: row.get(6)?,
                total_cost: row.get(7)?,
                avg_cost: row.get(8)?,
                avg_duration_ms: row.get(9)?,
                first_used: row.get(10)?,
                last_used: row.get(11)?,
            });
        }
        Ok(breakdowns)
    }

    // ── Per-Grid Breakdown ───────────────────────────────────────

    /// Get cost breakdown grouped by grid.
    pub async fn get_grid_breakdown(&self) -> Result<Vec<CostBreakdown>> {
        let mut rows = self.conn
            .query(
                r#"
                SELECT 
                    g.id,
                    g.name,
                    COUNT(gl.id),
                    SUM(gl.cells_affected),
                    COALESCE(SUM(gl.tokens_prompt), 0),
                    COALESCE(SUM(gl.tokens_completion), 0),
                    COALESCE(SUM(gl.tokens_total), 0),
                    COALESCE(SUM(gl.cost_usd), 0),
                    COALESCE(AVG(gl.cost_usd), 0),
                    COALESCE(AVG(gl.duration_ms), 0),
                    MIN(gl.created_at),
                    MAX(gl.created_at)
                FROM generation_log gl
                JOIN grids g ON g.id = gl.grid_id
                WHERE gl.status = 'success' AND gl.cost_usd IS NOT NULL
                GROUP BY gl.grid_id, g.name
                ORDER BY total_cost DESC
                "#,
                (),
            )
            .await?;

        let mut breakdowns = Vec::new();
        while let Some(row) = rows.next().await? {
            breakdowns.push(CostBreakdown {
                entity_id: row.get(0)?,
                entity_name: row.get(1)?,
                operation_count: row.get(2)?,
                total_cells: row.get(3)?,
                prompt_tokens: row.get(4)?,
                completion_tokens: row.get(5)?,
                total_tokens: row.get(6)?,
                total_cost: row.get(7)?,
                avg_cost: row.get(8)?,
                avg_duration_ms: row.get(9)?,
                first_used: row.get(10)?,
                last_used: row.get(11)?,
            });
        }
        Ok(breakdowns)
    }

    // ── Daily Spend ──────────────────────────────────────────────

    /// Get daily spend for the last N days.
    pub async fn get_daily_spend(&self, days: i64) -> Result<Vec<DailySpend>> {
        let mut rows = self.conn
            .query(
                r#"
                SELECT 
                    date(created_at),
                    COUNT(*),
                    SUM(cells_affected),
                    COALESCE(SUM(cost_usd), 0),
                    COALESCE(SUM(tokens_total), 0)
                FROM generation_log
                WHERE status = 'success' AND cost_usd IS NOT NULL
                  AND created_at >= datetime('now', ?1 || ' days')
                GROUP BY date(created_at)
                ORDER BY day ASC
                "#,
                libsql::params![format!("-{}", days)],
            )
            .await?;

        let mut days = Vec::new();
        while let Some(row) = rows.next().await? {
            days.push(DailySpend {
                day: row.get(0)?,
                operations: row.get(1)?,
                cells_generated: row.get(2)?,
                total_cost: row.get(3)?,
                total_tokens: row.get(4)?,
            });
        }
        Ok(days)
    }

    // ── Budget ───────────────────────────────────────────────────

    /// Get current budget and spend status.
    pub async fn get_budget(&self) -> Result<BudgetStatus> {
        let budget = self.get_budget_value().await?;

        let mut row = self.conn
            .query(
                r#"
                SELECT COALESCE(SUM(cost_usd), 0)
                FROM generation_log
                WHERE status = 'success'
                  AND cost_usd IS NOT NULL
                  AND created_at >= datetime('now', '-30 days')
                "#,
                (),
            )
            .await?
            .next()
            .await?
            .context("Budget query returned no rows")?;

        let spent: f64 = row.get(0)?;
        let remaining = (budget - spent).max(0.0);
        let percent = if budget > 0.0 { (spent / budget) * 100.0 } else { 0.0 };

        let level = if percent >= 100.0 {
            BudgetLevel::Exceeded
        } else if percent >= 80.0 {
            BudgetLevel::Warning
        } else {
            BudgetLevel::Ok
        };

        Ok(BudgetStatus {
            budget_usd: budget,
            spent_usd: spent,
            remaining_usd: remaining,
            percent_used: percent,
            status: level,
        })
    }

    /// Set the monthly budget.
    pub async fn set_budget(&self, budget_usd: f64) -> Result<()> {
        let value = serde_json::to_string(&budget_usd)?;
        self.conn
            .execute(
                r#"
                INSERT INTO settings (key, value, scope) 
                VALUES ('cost_limit_usd', ?1, 'global')
                ON CONFLICT(key) DO UPDATE SET value = ?1, updated_at = datetime('now')
                "#,
                libsql::params![value],
            )
            .await?;
        Ok(())
    }

    /// Read budget value from settings.
    async fn get_budget_value(&self) -> Result<f64> {
        let mut row = self.conn
            .query(
                "SELECT value FROM settings WHERE key = 'cost_limit_usd'",
                (),
            )
            .await?
            .next()
            .await?;

        match row {
            Some(r) => {
                let json: String = r.get(0)?;
                Ok(serde_json::from_str(&json).unwrap_or(10.0))
            }
            None => Ok(10.0), // Default budget
        }
    }

    // ── Budget Check & Alert ─────────────────────────────────────

    /// Check budget and emit alert event if threshold crossed.
    /// Returns true if generation should be blocked (budget exceeded).
    pub async fn check_budget_and_alert(&self, app: &AppHandle) -> Result<bool> {
        let status = self.get_budget().await?;

        match status.status {
            BudgetLevel::Exceeded => {
                let _ = app.emit("hagrid:budget-exceeded", BudgetAlert {
                    level: BudgetLevel::Exceeded,
                    budget_usd: status.budget_usd,
                    spent_usd: status.spent_usd,
                    percent: status.percent_used,
                    message: format!(
                        "Budget exceeded! Spent ${:.2} of ${:.2} monthly budget.",
                        status.spent_usd, status.budget_usd
                    ),
                });
                Ok(true) // Block generation
            }
            BudgetLevel::Warning => {
                let _ = app.emit("hagrid:budget-warning", BudgetAlert {
                    level: BudgetLevel::Warning,
                    budget_usd: status.budget_usd,
                    spent_usd: status.spent_usd,
                    percent: status.percent_used,
                    message: format!(
                        "⚠️ Budget warning: ${:.2} of ${:.2} used ({:.0}%).",
                        status.spent_usd, status.budget_usd, status.percent_used
                    ),
                });
                Ok(false) // Allow but warn
            }
            BudgetLevel::Ok => Ok(false),
        }
    }

    // ── Cost Estimation ──────────────────────────────────────────

    /// Estimate cost before running a pipeline.
    pub async fn get_cost_estimate(
        &self,
        model: &str,
        provider: &str,
        row_count: i64,
        column_count: i64,
    ) -> Result<CostEstimate> {
        let estimated_cells = row_count * column_count;

        // Try to get avg cost from historical data
        let mut rows = self.conn
            .query(
                r#"
                SELECT 
                    AVG(CAST(cost_usd AS REAL) / NULLIF(cells_affected, 0)),
                    MIN(CAST(cost_usd AS REAL) / NULLIF(cells_affected, 0)),
                    MAX(CAST(cost_usd AS REAL) / NULLIF(cells_affected, 0)),
                    COUNT(*)
                FROM generation_log
                WHERE status = 'success' 
                  AND cost_usd IS NOT NULL 
                  AND cells_affected > 0
                  AND model_used = ?1
                "#,
                libsql::params![model],
            )
            .await?;

        if let Some(row) = rows.next().await? {
            let avg: Option<f64> = row.get(0)?;
            if let Some(avg_cost) = avg {
                let low: Option<f64> = row.get(1)?;
                let high: Option<f64> = row.get(2)?;
                let count: i64 = row.get(3)?;

                let confidence = if count >= 100 {
                    "high"
                } else if count >= 10 {
                    "medium"
                } else {
                    "low"
                }.to_string();

                return Ok(CostEstimate {
                    model: model.to_string(),
                    estimated_rows: row_count,
                    estimated_cells,
                    avg_cost_per_cell: avg_cost,
                    estimated_total_cost: avg_cost * estimated_cells as f64,
                    low_estimate: low.unwrap_or(avg_cost * 0.5) * estimated_cells as f64,
                    high_estimate: high.unwrap_or(avg_cost * 2.0) * estimated_cells as f64,
                    confidence,
                });
            }
        }

        // Fall back to pricing table
        let pricing = self.load_pricing_config().await?;
        // Estimate: ~500 input + ~200 output tokens per cell
        let est_cost = pricing.calculate_cost(model, provider, 500, 200);

        Ok(CostEstimate {
            model: model.to_string(),
            estimated_rows: row_count,
            estimated_cells,
            avg_cost_per_cell: est_cost,
            estimated_total_cost: est_cost * estimated_cells as f64,
            low_estimate: est_cost * 0.5 * estimated_cells as f64,
            high_estimate: est_cost * 2.0 * estimated_cells as f64,
            confidence: "low".to_string(),
        })
    }

    // ── Real-Time Cost Update ────────────────────────────────────

    /// Emit cost update event after a cell generation completes.
    pub async fn emit_cost_update(
        &self,
        app: &AppHandle,
        grid_id: &str,
        cell_id: Option<&str>,
        cost_usd: f64,
        tokens_used: i64,
    ) -> Result<()> {
        let summary = self.get_cost_summary().await?;
        let budget_status = self.get_budget().await?;

        let update = CostUpdate {
            grid_id: grid_id.to_string(),
            cell_id: cell_id.map(|s| s.to_string()),
            cost_usd,
            tokens_used,
            cumulative_today: summary.today.cost_usd,
            cumulative_month: summary.this_month.cost_usd,
            budget_status,
        };

        let _ = app.emit("hagrid:cost-update", &update);
        Ok(())
    }

    // ── Pricing Config ───────────────────────────────────────────

    async fn load_pricing_config(&self) -> Result<ModelPricingConfig> {
        let mut row = self.conn
            .query(
                "SELECT value FROM settings WHERE key = 'model_pricing_config'",
                (),
            )
            .await?
            .next()
            .await?;

        match row {
            Some(r) => {
                let json: String = r.get(0)?;
                ModelPricingConfig::from_settings(&json)
                    .context("Failed to parse model pricing config")
            }
            None => Ok(ModelPricingConfig::default()),
        }
    }
}
```

---

## 6. Tauri Commands

```rust
// src-tauri/src/cost/commands.rs

use tauri::{State, AppHandle};
use serde::{Deserialize, Serialize};
use crate::database::Database;  // Your libSQL wrapper
use crate::cost::{CostService, CostSummary, CostBreakdown, DailySpend, BudgetStatus, BudgetAlert, CostEstimate};

#[derive(Debug, Deserialize)]
pub struct CostEstimateArgs {
    pub model: String,
    pub provider: String,
    pub row_count: i64,
    pub column_count: i64,
}

#[derive(Debug, Deserialize)]
pub struct SetBudgetArgs {
    pub budget_usd: f64,
}

#[derive(Debug, Deserialize)]
pub struct DailySpendArgs {
    #[serde(default = "default_days")]
    pub days: i64,
}

fn default_days() -> i64 { 30 }

#[tauri::command]
pub async fn get_cost_summary(db: State<'_, Database>) -> Result<CostSummary, String> {
    let service = CostService::new(db.connection_arc());
    service.get_cost_summary()
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn get_cost_breakdown(
    db: State<'_, Database>,
    breakdown_type: String,  // "model" | "grid"
) -> Result<Vec<CostBreakdown>, String> {
    let service = CostService::new(db.connection_arc());
    match breakdown_type.as_str() {
        "model" => service.get_model_breakdown().await.map_err(|e| e.to_string()),
        "grid" => service.get_grid_breakdown().await.map_err(|e| e.to_string()),
        _ => Err(format!("Unknown breakdown type: {}", breakdown_type)),
    }
}

#[tauri::command]
pub async fn get_daily_spend(
    db: State<'_, Database>,
    args: DailySpendArgs,
) -> Result<Vec<DailySpend>, String> {
    let service = CostService::new(db.connection_arc());
    service.get_daily_spend(args.days)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn get_budget(db: State<'_, Database>) -> Result<BudgetStatus, String> {
    let service = CostService::new(db.connection_arc());
    service.get_budget()
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn set_budget(
    app: AppHandle,
    db: State<'_, Database>,
    args: SetBudgetArgs,
) -> Result<BudgetStatus, String> {
    let service = CostService::new(db.connection_arc());
    service.set_budget(args.budget_usd)
        .await
        .map_err(|e| e.to_string())?;
    service.get_budget()
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn get_cost_estimate(
    db: State<'_, Database>,
    args: CostEstimateArgs,
) -> Result<CostEstimate, String> {
    let service = CostService::new(db.connection_arc());
    service.get_cost_estimate(&args.model, &args.provider, args.row_count, args.column_count)
        .await
        .map_err(|e| e.to_string())
}

/// Check budget before starting generation. Returns true if should proceed.
#[tauri::command]
pub async fn check_budget(
    app: AppHandle,
    db: State<'_, Database>,
) -> Result<BudgetStatus, String> {
    let service = CostService::new(db.connection_arc());
    // Emit alert if needed, but don't block — let caller decide
    let _ = service.check_budget_and_alert(&app).await;
    service.get_budget()
        .await
        .map_err(|e| e.to_string())
}

/// Export cost report as CSV. Returns file path.
#[tauri::command]
pub async fn export_cost_report(
    db: State<'_, Database>,
    output_path: String,
) -> Result<String, String> {
    let service = CostService::new(db.connection_arc());
    export_cost_report_csv(&service, &output_path)
        .await
        .map_err(|e| e.to_string())
}

async fn export_cost_report_csv(service: &CostService, path: &str) -> Result<String, anyhow::Error> {
    use std::io::Write;
    
    let file = std::fs::File::create(path)?;
    let mut writer = csv::Writer::from_writer(file);

    // Write header
    writer.write_record(&[
        "timestamp", "grid_id", "operation", "model", "provider",
        "rows_affected", "cells_affected", "input_tokens", "output_tokens",
        "total_tokens", "cost_usd", "duration_ms", "status",
    ])?;

    // Stream all generation_log entries
    let mut rows = service.conn
        .query(
            r#"
            SELECT created_at, grid_id, operation, model_used, provider,
                   rows_affected, cells_affected, tokens_prompt, tokens_completion,
                   tokens_total, cost_usd, duration_ms, status
            FROM generation_log
            ORDER BY created_at DESC
            "#,
            (),
        )
        .await?;

    while let Some(row) = rows.next().await? {
        let created_at: String = row.get(0)?;
        let grid_id: String = row.get(1)?;
        let operation: String = row.get(2)?;
        let model_used: String = row.get(3)?;
        let provider: Option<String> = row.get(4)?;
        let rows_affected: i64 = row.get(5)?;
        let cells_affected: i64 = row.get(6)?;
        let tokens_prompt: Option<i64> = row.get(7)?;
        let tokens_completion: Option<i64> = row.get(8)?;
        let tokens_total: Option<i64> = row.get(9)?;
        let cost_usd: Option<f64> = row.get(10)?;
        let duration_ms: Option<i64> = row.get(11)?;
        let status: String = row.get(12)?;

        writer.write_record(&[
            created_at,
            grid_id,
            operation,
            model_used,
            provider.unwrap_or_default(),
            rows_affected.to_string(),
            cells_affected.to_string(),
            tokens_prompt.map(|v| v.to_string()).unwrap_or_default(),
            tokens_completion.map(|v| v.to_string()).unwrap_or_default(),
            tokens_total.map(|v| v.to_string()).unwrap_or_default(),
            cost_usd.map(|v| format!("{:.6}", v)).unwrap_or_default(),
            duration_ms.map(|v| v.to_string()).unwrap_or_default(),
            status,
        ])?;
    }

    writer.flush()?;

    // Append summary
    use std::io::Write as _;
    let mut file = std::fs::OpenOptions::new().append(true).open(path)?;
    let summary = service.get_cost_summary().await?;
    writeln!(file, "\n--- Cost Summary ---")?;
    writeln!(file, "Today: ${:.4}", summary.today.cost_usd)?;
    writeln!(file, "This Week: ${:.4}", summary.this_week.cost_usd)?;
    writeln!(file, "This Month: ${:.4}", summary.this_month.cost_usd)?;
    writeln!(file, "All Time: ${:.4}", summary.all_time.cost_usd)?;

    Ok(path.to_string())
}
```

### Register Commands in `main.rs`

```rust
// src-tauri/src/main.rs

.use_plugin(tauri_plugin_dialog::init());

fn main() {
    tauri::Builder::default()
        .setup(|app| {
            // Register cost commands
            // ...
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            // ... existing commands
            cost::commands::get_cost_summary,
            cost::commands::get_cost_breakdown,
            cost::commands::get_daily_spend,
            cost::commands::get_budget,
            cost::commands::set_budget,
            cost::commands::get_cost_estimate,
            cost::commands::check_budget,
            cost::commands::export_cost_report,
        ])
        .run(tauri::generate_context!())
        .expect("error while running hagrid");
}
```

---

## 7. Real-Time Cost Events

### 7.1 Event Names

| Event | When Fired | Payload |
|-------|-----------|---------|
| `hagrid:cost-update` | After each cell generation completes | `CostUpdate` |
| `hagrid:budget-warning` | When spend reaches 80% of budget | `BudgetAlert` |
| `hagrid:budget-exceeded` | When spend reaches 100% of budget | `BudgetAlert` |

### 7.2 Emit from Generation Pipeline

Integrate into the cell generation flow (adapted from P2-5 streaming updates):

```rust
// In the generation loop, after each cell completes successfully:

// Log to generation_log (existing code)
log_generation(&db, grid_id, &cell_result).await?;

// ── NEW: Emit cost update ──
let cost_service = CostService::new(db.connection_arc());
let _ = cost_service.emit_cost_update(
    &app,
    grid_id,
    Some(&cell_id),
    cell_result.cost_usd.unwrap_or(0.0),
    cell_result.tokens_total.unwrap_or(0) as i64,
).await;

// ── NEW: Check budget ──
let should_block = cost_service.check_budget_and_alert(&app).await?;
if should_block {
    // Emit error to channel
    let _ = on_event.send(GenerationStreamEvent::Error(ErrorData {
        message: "Monthly budget exceeded. Generation stopped.".to_string(),
    }));
    return Err("Budget exceeded".into());
}
```

---

## 8. TypeScript Cost Store & Hooks

### 8.1 Cost Store (Zustand)

```typescript
// src/stores/costStore.ts

import { create } from 'zustand';
import { invoke } from '@tauri-apps/api/core';
import { listen, UnlistenFn } from '@tauri-apps/api/event';

// ── Types ──────────────────────────────────────────────────────

export interface CostPeriod {
  costUsd: number;
  totalTokens: number;
  cellsGenerated: number;
  operationCount: number;
}

export interface CostSummary {
  today: CostPeriod;
  thisWeek: CostPeriod;
  thisMonth: CostPeriod;
  allTime: CostPeriod;
}

export interface CostBreakdown {
  entityId: string;
  entityName: string;
  operationCount: number;
  totalCells: number;
  promptTokens: number;
  completionTokens: number;
  totalTokens: number;
  totalCost: number;
  avgCost: number;
  avgDurationMs: number;
  firstUsed: string | null;
  lastUsed: string | null;
}

export interface DailySpend {
  day: string;
  operations: number;
  cellsGenerated: number;
  totalCost: number;
  totalTokens: number;
}

export interface BudgetStatus {
  budgetUsd: number;
  spentUsd: number;
  remainingUsd: number;
  percentUsed: number;
  status: 'ok' | 'warning' | 'exceeded';
}

export interface CostEstimate {
  model: string;
  estimatedRows: number;
  estimatedCells: number;
  avgCostPerCell: number;
  estimatedTotalCost: number;
  lowEstimate: number;
  highEstimate: number;
  confidence: 'low' | 'medium' | 'high';
}

export interface CostUpdate {
  gridId: string;
  cellId: string | null;
  costUsd: number;
  tokensUsed: number;
  cumulativeToday: number;
  cumulativeMonth: number;
  budgetStatus: BudgetStatus;
}

// ── Store ──────────────────────────────────────────────────────

interface CostState {
  summary: CostSummary | null;
  modelBreakdown: CostBreakdown[];
  gridBreakdown: CostBreakdown[];
  dailySpend: DailySpend[];
  budget: BudgetStatus | null;
  loading: boolean;
  error: string | null;

  // Actions
  fetchSummary: () => Promise<void>;
  fetchModelBreakdown: () => Promise<void>;
  fetchGridBreakdown: () => Promise<void>;
  fetchDailySpend: (days?: number) => Promise<void>;
  fetchBudget: () => Promise<void>;
  setBudget: (budgetUsd: number) => Promise<BudgetStatus>;
  getEstimate: (model: string, provider: string, rows: number, columns: number) => Promise<CostEstimate>;
  exportReport: (path: string) => Promise<string>;
  refreshAll: () => Promise<void>;
  handleCostUpdate: (update: CostUpdate) => void;
  reset: () => void;
}

export const useCostStore = create<CostState>((set, get) => ({
  summary: null,
  modelBreakdown: [],
  gridBreakdown: [],
  dailySpend: [],
  budget: null,
  loading: false,
  error: null,

  fetchSummary: async () => {
    try {
      const summary = await invoke<CostSummary>('get_cost_summary');
      set({ summary, error: null });
    } catch (e) {
      set({ error: `Failed to fetch cost summary: ${e}` });
    }
  },

  fetchModelBreakdown: async () => {
    try {
      const breakdown = await invoke<CostBreakdown[]>('get_cost_breakdown', { breakdownType: 'model' });
      set({ modelBreakdown: breakdown, error: null });
    } catch (e) {
      set({ error: `Failed to fetch model breakdown: ${e}` });
    }
  },

  fetchGridBreakdown: async () => {
    try {
      const breakdown = await invoke<CostBreakdown[]>('get_cost_breakdown', { breakdownType: 'grid' });
      set({ gridBreakdown: breakdown, error: null });
    } catch (e) {
      set({ error: `Failed to fetch grid breakdown: ${e}` });
    }
  },

  fetchDailySpend: async (days = 30) => {
    try {
      const spend = await invoke<DailySpend[]>('get_daily_spend', { args: { days } });
      set({ dailySpend: spend, error: null });
    } catch (e) {
      set({ error: `Failed to fetch daily spend: ${e}` });
    }
  },

  fetchBudget: async () => {
    try {
      const budget = await invoke<BudgetStatus>('get_budget');
      set({ budget, error: null });
    } catch (e) {
      set({ error: `Failed to fetch budget: ${e}` });
    }
  },

  setBudget: async (budgetUsd: number) => {
    try {
      const updated = await invoke<BudgetStatus>('set_budget', { args: { budgetUsd } });
      set({ budget: updated, error: null });
      return updated;
    } catch (e) {
      set({ error: `Failed to set budget: ${e}` });
      throw e;
    }
  },

  getEstimate: async (model: string, provider: string, rows: number, columns: number) => {
    return invoke<CostEstimate>('get_cost_estimate', {
      args: { model, provider, rowCount: rows, columnCount: columns },
    });
  },

  exportReport: async (path: string) => {
    return invoke<string>('export_cost_report', { outputPath: path });
  },

  refreshAll: async () => {
    set({ loading: true });
    await Promise.allSettled([
      get().fetchSummary(),
      get().fetchModelBreakdown(),
      get().fetchGridBreakdown(),
      get().fetchDailySpend(),
      get().fetchBudget(),
    ]);
    set({ loading: false });
  },

  handleCostUpdate: (update: CostUpdate) => {
    // Optimistically update summary with real-time data
    set((state) => {
      if (!state.summary) return state;
      return {
        summary: {
          ...state.summary,
          today: {
            ...state.summary.today,
            costUsd: update.cumulativeToday,
          },
          thisMonth: {
            ...state.summary.thisMonth,
            costUsd: update.cumulativeMonth,
          },
        },
        budget: update.budgetStatus,
      };
    });
  },

  reset: () => {
    set({
      summary: null,
      modelBreakdown: [],
      gridBreakdown: [],
      dailySpend: [],
      budget: null,
      loading: false,
      error: null,
    });
  },
}));
```

### 8.2 useCostTracking Hook

```typescript
// src/hooks/useCostTracking.ts

import { useEffect, useCallback } from 'react';
import { listen, UnlistenFn } from '@tauri-apps/api/event';
import { useCostStore, type CostUpdate, type BudgetStatus } from '../stores/costStore';

interface UseCostTrackingOptions {
  autoRefresh?: boolean;
  refreshIntervalMs?: number;
  onBudgetWarning?: (status: BudgetStatus) => void;
  onBudgetExceeded?: (status: BudgetStatus) => void;
}

export function useCostTracking(options: UseCostTrackingOptions = {}) {
  const {
    autoRefresh = true,
    refreshIntervalMs = 30000,
    onBudgetWarning,
    onBudgetExceeded,
  } = options;

  const {
    fetchSummary,
    fetchModelBreakdown,
    fetchGridBreakdown,
    fetchDailySpend,
    fetchBudget,
    handleCostUpdate,
    refreshAll,
    summary,
    budget,
    modelBreakdown,
    gridBreakdown,
    dailySpend,
    loading,
    error,
  } = useCostStore();

  // Initial data load
  useEffect(() => {
    refreshAll();
  }, []);

  // Auto-refresh interval
  useEffect(() => {
    if (!autoRefresh) return;
    const interval = setInterval(refreshAll, refreshIntervalMs);
    return () => clearInterval(interval);
  }, [autoRefresh, refreshIntervalMs, refreshAll]);

  // Listen for real-time cost updates
  useEffect(() => {
    let unlisteners: UnlistenFn[] = [];

    const setup = async () => {
      // Real-time cost update
      const costUnlisten = await listen<CostUpdate>(
        'hagrid:cost-update',
        (event) => {
          handleCostUpdate(event.payload);
        }
      );
      unlisteners.push(costUnlisten);

      // Budget warning
      const warnUnlisten = await listen<BudgetStatus>(
        'hagrid:budget-warning',
        (event) => {
          onBudgetWarning?.(event.payload);
        }
      );
      unlisteners.push(warnUnlisten);

      // Budget exceeded
      const exceededUnlisten = await listen<BudgetStatus>(
        'hagrid:budget-exceeded',
        (event) => {
          onBudgetExceeded?.(event.payload);
        }
      );
      unlisteners.push(exceededUnlisten);
    };

    setup();

    return () => {
      unlisteners.forEach((unlisten) => unlisten());
    };
  }, [handleCostUpdate, onBudgetWarning, onBudgetExceeded]);

  // Memoized helpers
  const formatCost = useCallback((usd: number) => {
    if (usd >= 1) return `$${usd.toFixed(2)}`;
    if (usd >= 0.01) return `$${usd.toFixed(4)}`;
    return `$${usd.toFixed(6)}`;
  }, []);

  const formatTokens = useCallback((tokens: number) => {
    if (tokens >= 1_000_000) return `${(tokens / 1_000_000).toFixed(1)}M`;
    if (tokens >= 1_000) return `${(tokens / 1_000).toFixed(1)}K`;
    return tokens.toString();
  }, []);

  return {
    summary,
    budget,
    modelBreakdown,
    gridBreakdown,
    dailySpend,
    loading,
    error,
    refreshAll,
    formatCost,
    formatTokens,
    setBudget: useCostStore.getState().setBudget,
    getEstimate: useCostStore.getState().getEstimate,
    exportReport: useCostStore.getState().exportReport,
  };
}
```

---

## 9. Cost Per Cell (Tooltip & Row Summary)

### 9.1 Cell Cost Tooltip

```tsx
// src/components/cost/CellCostTooltip.tsx

import React from 'react';

interface CellCostData {
  modelUsed: string;
  costUsd: number | null;
  tokensPrompt: number | null;
  tokensCompletion: number | null;
  tokensTotal: number | null;
  durationMs: number | null;
  provider: string | null;
}

interface CellCostTooltipProps {
  data: CellCostData | null;
  visible: boolean;
}

function formatCost(usd: number | null): string {
  if (usd === null || usd === 0) return 'Free';
  if (usd >= 1) return `$${usd.toFixed(2)}`;
  if (usd >= 0.01) return `$${usd.toFixed(4)}`;
  return `$${usd.toFixed(6)}`;
}

function formatTokens(n: number | null): string {
  if (n === null) return '—';
  return n.toLocaleString();
}

export const CellCostTooltip: React.FC<CellCostTooltipProps> = ({ data, visible }) => {
  if (!visible || !data) return null;

  return (
    <div className="absolute z-50 bg-zinc-900 border border-zinc-700 rounded-lg shadow-xl 
                    px-3 py-2 text-xs text-zinc-200 min-w-[180px] pointer-events-none">
      <div className="font-semibold text-amber-400 mb-1">
        Cost: {formatCost(data.costUsd)}
      </div>
      <div className="space-y-0.5 text-zinc-400">
        <div className="flex justify-between">
          <span>Model:</span>
          <span className="text-zinc-300">{data.modelUsed}</span>
        </div>
        <div className="flex justify-between">
          <span>Provider:</span>
          <span className="text-zinc-300">{data.provider || '—'}</span>
        </div>
        <div className="flex justify-between">
          <span>Input tokens:</span>
          <span className="text-zinc-300">{formatTokens(data.tokensPrompt)}</span>
        </div>
        <div className="flex justify-between">
          <span>Output tokens:</span>
          <span className="text-zinc-300">{formatTokens(data.tokensCompletion)}</span>
        </div>
        <div className="flex justify-between">
          <span>Total tokens:</span>
          <span className="text-zinc-300">{formatTokens(data.tokensTotal)}</span>
        </div>
        {data.durationMs !== null && (
          <div className="flex justify-between">
            <span>Duration:</span>
            <span className="text-zinc-300">{data.durationMs}ms</span>
          </div>
        )}
      </div>
    </div>
  );
};
```

### 9.2 Row Cost Summary

```tsx
// src/components/cost/RowCostSummary.tsx

import React from 'react';

interface RowCostSummaryProps {
  totalCost: number;
  totalTokens: number;
  cellCount: number;
  models: string[];  // unique models used in this row
}

function formatCost(usd: number): string {
  if (usd >= 1) return `$${usd.toFixed(2)}`;
  if (usd >= 0.01) return `$${usd.toFixed(4)}`;
  return `$${usd.toFixed(6)}`;
}

export const RowCostSummary: React.FC<RowCostSummaryProps> = ({
  totalCost,
  totalTokens,
  cellCount,
  models,
}) => {
  return (
    <div className="flex items-center gap-3 text-xs text-zinc-500 px-2 py-1">
      <span className="font-medium text-amber-500/80">
        {formatCost(totalCost)}
      </span>
      <span className="text-zinc-600">·</span>
      <span>{totalTokens.toLocaleString()} tokens</span>
      <span className="text-zinc-600">·</span>
      <span>{cellCount} cells</span>
      {models.length > 0 && (
        <>
          <span className="text-zinc-600">·</span>
          <span className="truncate max-w-[150px]" title={models.join(', ')}>
            {models.join(', ')}
          </span>
        </>
      )}
    </div>
  );
};
```

### 9.3 Integration in Grid Row

```tsx
// In your TanStack Table row render:

import { CellCostTooltip } from './cost/CellCostTooltip';
import { RowCostSummary } from './cost/RowCostSummary';

function GridRow({ row, cells }: { row: Row; cells: Cell[] }) {
  const [hoveredCell, setHoveredCell] = useState<string | null>(null);

  // Compute row-level cost
  const rowCost = useMemo(() => {
    let totalCost = 0;
    let totalTokens = 0;
    const models = new Set<string>();
    let cellCount = 0;

    cells.forEach((cell) => {
      if (cell.costUsd) {
        totalCost += cell.costUsd;
        cellCount++;
      }
      if (cell.tokensTotal) totalTokens += cell.tokensTotal;
      if (cell.modelUsed) models.add(cell.modelUsed);
    });

    return { totalCost, totalTokens, cellCount, models: Array.from(models) };
  }, [cells]);

  return (
    <tr>
      {cells.map((cell) => (
        <td
          key={cell.id}
          className="relative"
          onMouseEnter={() => setHoveredCell(cell.id)}
          onMouseLeave={() => setHoveredCell(null)}
        >
          <CellContent cell={cell} />
          <CellCostTooltip
            data={cell.costData ?? null}
            visible={hoveredCell === cell.id}
          />
        </td>
      ))}
    </tr>
  );
}
```

---

## 10. CostDashboard Component

```tsx
// src/components/cost/CostDashboard.tsx

import React, { useState, useCallback } from 'react';
import { useCostTracking } from '../../hooks/useCostTracking';
import { BudgetGauge } from './BudgetGauge';
import { DailySpendChart } from './charts/DailySpendChart';
import { ModelDistributionChart } from './charts/ModelDistributionChart';
import { toast } from 'sonner';  // or your toast library

type DashboardTab = 'overview' | 'byModel' | 'byGrid' | 'budget';

export const CostDashboard: React.FC = () => {
  const [activeTab, setActiveTab] = useState<DashboardTab>('overview');
  const [budgetInput, setBudgetInput] = useState<string>('');

  const {
    summary,
    budget,
    modelBreakdown,
    gridBreakdown,
    dailySpend,
    loading,
    error,
    refreshAll,
    formatCost,
    formatTokens,
    setBudget,
    exportReport,
  } = useCostTracking({
    autoRefresh: true,
    refreshIntervalMs: 15000,
    onBudgetWarning: (status) => {
      toast.warning(status.message ?? `Budget warning: ${status.percentUsed.toFixed(0)}% used`);
    },
    onBudgetExceeded: (status) => {
      toast.error(status.message ?? 'Budget exceeded!');
    },
  });

  const handleSetBudget = useCallback(async () => {
    const value = parseFloat(budgetInput);
    if (isNaN(value) || value <= 0) {
      toast.error('Please enter a valid budget amount');
      return;
    }
    try {
      await setBudget(value);
      toast.success(`Budget set to ${formatCost(value)}/month`);
      setBudgetInput('');
    } catch (e) {
      toast.error('Failed to set budget');
    }
  }, [budgetInput, setBudget, formatCost]);

  const handleExport = useCallback(async () => {
    try {
      const { open } = await import('@tauri-apps/plugin-dialog');
      const path = await open({
        title: 'Export Cost Report',
        filters: [{ name: 'CSV', extensions: ['csv'] }],
      });
      if (path) {
        await exportReport(path as string);
        toast.success('Cost report exported');
      }
    } catch (e) {
      toast.error('Failed to export cost report');
    }
  }, [exportReport]);

  if (loading && !summary) {
    return <div className="p-4 text-zinc-500">Loading cost data...</div>;
  }

  if (error) {
    return <div className="p-4 text-red-400">Error: {error}</div>;
  }

  return (
    <div className="flex flex-col h-full bg-zinc-950 text-zinc-200">
      {/* ── Header ── */}
      <div className="flex items-center justify-between px-4 py-3 border-b border-zinc-800">
        <h2 className="text-lg font-semibold">Cost Dashboard</h2>
        <div className="flex gap-2">
          <button
            onClick={refreshAll}
            className="px-2 py-1 text-xs bg-zinc-800 hover:bg-zinc-700 rounded"
          >
            ↻ Refresh
          </button>
          <button
            onClick={handleExport}
            className="px-2 py-1 text-xs bg-zinc-800 hover:bg-zinc-700 rounded"
          >
            ↓ Export CSV
          </button>
        </div>
      </div>

      {/* ── Tab Navigation ── */}
      <div className="flex border-b border-zinc-800">
        {(['overview', 'byModel', 'byGrid', 'budget'] as DashboardTab[]).map((tab) => (
          <button
            key={tab}
            onClick={() => setActiveTab(tab)}
            className={`px-4 py-2 text-sm font-medium border-b-2 transition-colors ${
              activeTab === tab
                ? 'border-amber-500 text-amber-400'
                : 'border-transparent text-zinc-500 hover:text-zinc-300'
            }`}
          >
            {tab === 'overview' && 'Overview'}
            {tab === 'byModel' && 'By Model'}
            {tab === 'byGrid' && 'By Grid'}
            {tab === 'budget' && 'Budget'}
          </button>
        ))}
      </div>

      {/* ── Tab Content ── */}
      <div className="flex-1 overflow-y-auto p-4">
        {activeTab === 'overview' && (
          <OverviewTab
            summary={summary}
            budget={budget}
            dailySpend={dailySpend}
            formatCost={formatCost}
            formatTokens={formatTokens}
          />
        )}
        {activeTab === 'byModel' && (
          <ByModelTab breakdown={modelBreakdown} formatCost={formatCost} formatTokens={formatTokens} />
        )}
        {activeTab === 'byGrid' && (
          <ByGridTab breakdown={gridBreakdown} formatCost={formatCost} formatTokens={formatTokens} />
        )}
        {activeTab === 'budget' && (
          <BudgetTab
            budget={budget}
            budgetInput={budgetInput}
            setBudgetInput={setBudgetInput}
            onSetBudget={handleSetBudget}
            formatCost={formatCost}
          />
        )}
      </div>
    </div>
  );
};

// ── Overview Tab ────────────────────────────────────────────────

interface OverviewTabProps {
  summary: import('../../stores/costStore').CostSummary | null;
  budget: import('../../stores/costStore').BudgetStatus | null;
  dailySpend: import('../../stores/costStore').DailySpend[];
  formatCost: (usd: number) => string;
  formatTokens: (tokens: number) => string;
}

const OverviewTab: React.FC<OverviewTabProps> = ({ summary, budget, dailySpend, formatCost, formatTokens }) => {
  if (!summary) return null;

  const periods: { label: string; data: import('../../stores/costStore').CostPeriod }[] = [
    { label: 'Today', data: summary.today },
    { label: 'This Week', data: summary.thisWeek },
    { label: 'This Month', data: summary.thisMonth },
    { label: 'All Time', data: summary.allTime },
  ];

  return (
    <div className="space-y-6">
      {/* Period Cards */}
      <div className="grid grid-cols-2 gap-3">
        {periods.map(({ label, data }) => (
          <div
            key={label}
            className="bg-zinc-900 border border-zinc-800 rounded-lg p-4"
          >
            <div className="text-xs text-zinc-500 uppercase tracking-wider mb-1">{label}</div>
            <div className="text-2xl font-bold text-amber-400">{formatCost(data.costUsd)}</div>
            <div className="text-xs text-zinc-500 mt-1">
              {formatTokens(data.totalTokens)} tokens · {data.cellsGenerated} cells
            </div>
          </div>
        ))}
      </div>

      {/* Budget Gauge */}
      {budget && <BudgetGauge budget={budget} formatCost={formatCost} />}

      {/* Daily Spend Chart */}
      {dailySpend.length > 0 && (
        <div>
          <h3 className="text-sm font-medium text-zinc-400 mb-2">Daily Spend (30 days)</h3>
          <DailySpendChart data={dailySpend} />
        </div>
      )}
    </div>
  );
};

// ── By Model Tab ────────────────────────────────────────────────

interface ByModelTabProps {
  breakdown: import('../../stores/costStore').CostBreakdown[];
  formatCost: (usd: number) => string;
  formatTokens: (tokens: number) => string;
}

const ByModelTab: React.FC<ByModelTabProps> = ({ breakdown, formatCost, formatTokens }) => {
  return (
    <div className="space-y-4">
      {/* Pie Chart */}
      <ModelDistributionChart breakdown={breakdown} />

      {/* Table */}
      <div className="overflow-x-auto">
        <table className="w-full text-sm">
          <thead>
            <tr className="border-b border-zinc-800 text-zinc-500">
              <th className="text-left py-2 px-3 font-medium">Model</th>
              <th className="text-right py-2 px-3 font-medium">Cost</th>
              <th className="text-right py-2 px-3 font-medium">Tokens</th>
              <th className="text-right py-2 px-3 font-medium">Cells</th>
              <th className="text-right py-2 px-3 font-medium">Avg Cost</th>
              <th className="text-right py-2 px-3 font-medium">Ops</th>
            </tr>
          </thead>
          <tbody>
            {breakdown.map((item) => (
              <tr key={item.entityId} className="border-b border-zinc-800/50 hover:bg-zinc-900/50">
                <td className="py-2 px-3 font-mono text-xs text-zinc-300 truncate max-w-[200px]">
                  {item.entityName}
                </td>
                <td className="py-2 px-3 text-right text-amber-400">{formatCost(item.totalCost)}</td>
                <td className="py-2 px-3 text-right text-zinc-400">{formatTokens(item.totalTokens)}</td>
                <td className="py-2 px-3 text-right text-zinc-400">{item.totalCells}</td>
                <td className="py-2 px-3 text-right text-zinc-400">{formatCost(item.avgCost)}</td>
                <td className="py-2 px-3 text-right text-zinc-400">{item.operationCount}</td>
              </tr>
            ))}
          </tbody>
        </table>
      </div>
    </div>
  );
};

// ── By Grid Tab ─────────────────────────────────────────────────

interface ByGridTabProps {
  breakdown: import('../../stores/costStore').CostBreakdown[];
  formatCost: (usd: number) => string;
  formatTokens: (tokens: number) => string;
}

const ByGridTab: React.FC<ByGridTabProps> = ({ breakdown, formatCost, formatTokens }) => {
  return (
    <div className="space-y-3">
      {breakdown.map((item) => (
        <div
          key={item.entityId}
          className="bg-zinc-900 border border-zinc-800 rounded-lg p-4"
        >
          <div className="flex justify-between items-start">
            <div>
              <h4 className="font-medium text-zinc-200">{item.entityName}</h4>
              <p className="text-xs text-zinc-500 mt-1">
                {item.operationCount} operations · {item.totalCells} cells
              </p>
            </div>
            <div className="text-right">
              <div className="text-lg font-bold text-amber-400">{formatCost(item.totalCost)}</div>
              <div className="text-xs text-zinc-500">{formatTokens(item.totalTokens)} tokens</div>
            </div>
          </div>
          <div className="flex gap-4 mt-2 text-xs text-zinc-500">
            <span>Avg: {formatCost(item.avgCost)}/op</span>
            <span>First: {item.firstUsed ? new Date(item.firstUsed).toLocaleDateString() : '—'}</span>
            <span>Last: {item.lastUsed ? new Date(item.lastUsed).toLocaleDateString() : '—'}</span>
          </div>
        </div>
      ))}
      {breakdown.length === 0 && (
        <div className="text-center text-zinc-500 py-8">No cost data for any grids yet.</div>
      )}
    </div>
  );
};

// ── Budget Tab ──────────────────────────────────────────────────

interface BudgetTabProps {
  budget: import('../../stores/costStore').BudgetStatus | null;
  budgetInput: string;
  setBudgetInput: (val: string) => void;
  onSetBudget: () => void;
  formatCost: (usd: number) => string;
}

const BudgetTab: React.FC<BudgetTabProps> = ({ budget, budgetInput, setBudgetInput, onSetBudget, formatCost }) => {
  return (
    <div className="space-y-6">
      {budget && (
        <>
          <BudgetGauge budget={budget} formatCost={formatCost} />

          <div className="grid grid-cols-3 gap-3">
            <div className="bg-zinc-900 border border-zinc-800 rounded-lg p-4 text-center">
              <div className="text-xs text-zinc-500">Budget</div>
              <div className="text-xl font-bold text-zinc-200">{formatCost(budget.budgetUsd)}</div>
            </div>
            <div className="bg-zinc-900 border border-zinc-800 rounded-lg p-4 text-center">
              <div className="text-xs text-zinc-500">Spent</div>
              <div className="text-xl font-bold text-amber-400">{formatCost(budget.spentUsd)}</div>
            </div>
            <div className="bg-zinc-900 border border-zinc-800 rounded-lg p-4 text-center">
              <div className="text-xs text-zinc-500">Remaining</div>
              <div className={`text-xl font-bold ${budget.remainingUsd > 0 ? 'text-green-400' : 'text-red-400'}`}>
                {formatCost(budget.remainingUsd)}
              </div>
            </div>
          </div>

          {/* Threshold indicators */}
          <div className="space-y-2">
            <div className="flex items-center gap-2 text-sm">
              <div className={`w-3 h-3 rounded-full ${budget.percentUsed < 80 ? 'bg-green-500' : 'bg-zinc-700'}`} />
              <span className={budget.percentUsed < 80 ? 'text-green-400' : 'text-zinc-600'}>
                Under 80% — OK
              </span>
            </div>
            <div className="flex items-center gap-2 text-sm">
              <div className={`w-3 h-3 rounded-full ${budget.percentUsed >= 80 && budget.percentUsed < 100 ? 'bg-amber-500' : 'bg-zinc-700'}`} />
              <span className={budget.percentUsed >= 80 && budget.percentUsed < 100 ? 'text-amber-400' : 'text-zinc-600'}>
                80% — Warning (generation continues)
              </span>
            </div>
            <div className="flex items-center gap-2 text-sm">
              <div className={`w-3 h-3 rounded-full ${budget.percentUsed >= 100 ? 'bg-red-500' : 'bg-zinc-700'}`} />
              <span className={budget.percentUsed >= 100 ? 'text-red-400' : 'text-zinc-600'}>
                100% — Hard Stop (generation blocked)
              </span>
            </div>
          </div>
        </>
      )}

      {/* Set Budget Form */}
      <div className="bg-zinc-900 border border-zinc-800 rounded-lg p-4">
        <h3 className="text-sm font-medium text-zinc-300 mb-3">Set Monthly Budget</h3>
        <div className="flex gap-2">
          <input
            type="number"
            step="0.01"
            min="0"
            value={budgetInput}
            onChange={(e) => setBudgetInput(e.target.value)}
            placeholder="e.g. 10.00"
            className="flex-1 bg-zinc-800 border border-zinc-700 rounded px-3 py-2 text-sm 
                       text-zinc-200 placeholder-zinc-600 focus:outline-none focus:border-amber-500"
          />
          <button
            onClick={onSetBudget}
            className="px-4 py-2 bg-amber-600 hover:bg-amber-500 rounded text-sm font-medium text-zinc-900"
          >
            Set Budget
          </button>
        </div>
        <div className="flex gap-2 mt-2">
          {[5, 10, 25, 50, 100].map((amount) => (
            <button
              key={amount}
              onClick={() => setBudgetInput(amount.toString())}
              className="px-2 py-1 text-xs bg-zinc-800 hover:bg-zinc-700 rounded text-zinc-400"
            >
              ${amount}
            </button>
          ))}
        </div>
      </div>
    </div>
  );
};
```

---

## 11. Budget Alerts & Hard Stop

### 11.1 Budget Logic Flow

```
┌───────────────────────────────────────────────┐
│           Budget Check (before generation)     │
│                                               │
│  1. Read budget from settings                  │
│  2. Query spend for last 30 days               │
│  3. Calculate percent = (spent / budget) * 100│
│                                               │
│  IF percent >= 100%:                           │
│    → Emit 'hagrid:budget-exceeded' event       │
│    → Return true (BLOCK generation)            │
│                                               │
│  IF percent >= 80%:                            │
│    → Emit 'hagrid:budget-warning' event        │
│    → Return false (allow, but warn)            │
│                                               │
│  IF percent < 80%:                             │
│    → No event                                  │
│    → Return false (allow)                      │
└───────────────────────────────────────────────┘
```

### 11.2 Budget Gauge Component

```tsx
// src/components/cost/BudgetGauge.tsx

import React from 'react';
import type { BudgetStatus } from '../../stores/costStore';

interface BudgetGaugeProps {
  budget: BudgetStatus;
  formatCost: (usd: number) => string;
}

export const BudgetGauge: React.FC<BudgetGaugeProps> = ({ budget, formatCost }) => {
  const pct = Math.min(budget.percentUsed, 100);
  const color =
    budget.status === 'exceeded' ? 'bg-red-500' :
    budget.status === 'warning' ? 'bg-amber-500' :
    'bg-green-500';

  const textColor =
    budget.status === 'exceeded' ? 'text-red-400' :
    budget.status === 'warning' ? 'text-amber-400' :
    'text-green-400';

  return (
    <div className="bg-zinc-900 border border-zinc-800 rounded-lg p-4">
      <div className="flex justify-between items-center mb-2">
        <span className="text-sm font-medium text-zinc-300">Monthly Budget</span>
        <span className={`text-sm font-bold ${textColor}`}>
          {formatCost(budget.spentUsd)} / {formatCost(budget.budgetUsd)}
        </span>
      </div>
      
      <div className="w-full h-3 bg-zinc-800 rounded-full overflow-hidden">
        <div
          className={`h-full ${color} rounded-full transition-all duration-500`}
          style={{ width: `${pct}%` }}
        />
      </div>

      <div className="flex justify-between mt-1">
        <span className="text-xs text-zinc-500">
          {budget.percentUsed.toFixed(1)}% used
        </span>
        <span className="text-xs text-zinc-500">
          {formatCost(budget.remainingUsd)} remaining
        </span>
      </div>

      {budget.status !== 'ok' && (
        <div className={`mt-2 text-xs font-medium ${textColor}`}>
          {budget.status === 'warning' && '⚠️ Approaching budget limit — generation continues'}
          {budget.status === 'exceeded' && '🛑 Budget exceeded — generation blocked'}
        </div>
      )}
    </div>
  );
};
```

### 11.3 Integration in Generation Pipeline

Before starting any batch generation:

```typescript
// In the generation trigger handler:

import { useCostStore } from '../../stores/costStore';
import { toast } from 'sonner';

async function handleGenerate(gridId: string, rows: number, columns: number) {
  // 1. Pre-flight budget check
  const budgetStatus = await invoke<BudgetStatus>('check_budget');
  
  if (budgetStatus.status === 'exceeded') {
    toast.error(`Budget exceeded! Spent ${budgetStatus.percentUsed.toFixed(0)}% of monthly budget.`);
    return; // Abort
  }

  if (budgetStatus.status === 'warning') {
    const confirmed = window.confirm(
      `⚠️ Budget warning: ${budgetStatus.percentUsed.toFixed(0)}% of monthly budget used.\n\nContinue generation?`
    );
    if (!confirmed) return; // User chose to abort
  }

  // 2. Cost estimate
  const estimate = await useCostStore.getState().getEstimate(
    'openai/gpt-4o-mini',
    'openrouter',
    rows,
    columns
  );

  const proceed = window.confirm(
    `Estimated cost: ${estimate.estimatedTotalCost.toFixed(4)}\n` +
    `(${estimate.estimatedCells} cells × ${estimate.avgCostPerCell.toFixed(6)}/cell)\n\n` +
    `Confidence: ${estimate.confidence}\nRange: ${estimate.lowEstimate.toFixed(4)} – ${estimate.highEstimate.toFixed(4)}\n\nProceed?`
  );

  if (!proceed) return;

  // 3. Start generation
  await invoke('generate_grid', { gridId, rows, columns });
}
```

---

## 12. Cost Estimation (Pre-Flight)

### 12.1 Estimator Component

```tsx
// src/components/cost/CostEstimator.tsx

import React, { useState, useEffect } from 'react';
import { useCostStore, type CostEstimate } from '../../stores/costStore';

interface CostEstimatorProps {
  rowCount: number;
  columnCount: number;
  selectedModel: string;
  selectedProvider: string;
  onEstimateReady: (estimate: CostEstimate) => void;
}

export const CostEstimator: React.FC<CostEstimatorProps> = ({
  rowCount,
  columnCount,
  selectedModel,
  selectedProvider,
  onEstimateReady,
}) => {
  const [estimate, setEstimate] = useState<CostEstimate | null>(null);
  const [loading, setLoading] = useState(false);

  const getEstimate = useCostStore((s) => s.getEstimate);

  useEffect(() => {
    if (rowCount === 0 || columnCount === 0) {
      setEstimate(null);
      return;
    }

    setLoading(true);
    getEstimate(selectedModel, selectedProvider, rowCount, columnCount)
      .then((est) => {
        setEstimate(est);
        onEstimateReady(est);
      })
      .catch(() => setEstimate(null))
      .finally(() => setLoading(false));
  }, [rowCount, columnCount, selectedModel, selectedProvider]);

  if (loading) return <div className="text-xs text-zinc-500">Estimating cost...</div>;
  if (!estimate) return null;

  const formatCost = (usd: number) => {
    if (usd >= 1) return `$${usd.toFixed(2)}`;
    if (usd >= 0.01) return `$${usd.toFixed(4)}`;
    return `$${usd.toFixed(6)}`;
  };

  return (
    <div className="bg-zinc-900 border border-zinc-800 rounded-lg p-3 text-xs">
      <div className="flex justify-between mb-1">
        <span className="text-zinc-500">Est. Cost:</span>
        <span className="text-amber-400 font-bold">{formatCost(estimate.estimatedTotalCost)}</span>
      </div>
      <div className="flex justify-between mb-1">
        <span className="text-zinc-500">Per Cell:</span>
        <span className="text-zinc-300">{formatCost(estimate.avgCostPerCell)}</span>
      </div>
      <div className="flex justify-between mb-1">
        <span className="text-zinc-500">Range:</span>
        <span className="text-zinc-300">
          {formatCost(estimate.lowEstimate)} – {formatCost(estimate.highEstimate)}
        </span>
      </div>
      <div className="flex justify-between">
        <span className="text-zinc-500">Confidence:</span>
        <span className={
          estimate.confidence === 'high' ? 'text-green-400' :
          estimate.confidence === 'medium' ? 'text-amber-400' :
          'text-zinc-400'
        }>
          {estimate.confidence} ({estimate.estimatedCells} historical data points)
        </span>
      </div>
    </div>
  );
};
```

### 12.2 Estimation Flow

```
User triggers "Generate" pipeline
         │
         ▼
┌──────────────────────────┐
│  1. Budget Check          │  → Blocked if >= 100%
│  2. Cost Estimate         │  → Show estimate dialog
│  3. User Confirm          │  → Proceed or cancel
│  4. Execute Generation    │  → Real-time cost tracking
│  5. Post-gen Summary      │  → Actual vs estimated
└──────────────────────────┘
```

---

## 13. CSV Export Cost Report

The `export_cost_report` Tauri command (defined in Section 6) handles CSV export. The CSV structure:

```csv
timestamp,grid_id,operation,model,provider,rows_affected,cells_affected,input_tokens,output_tokens,total_tokens,cost_usd,duration_ms,status
2026-05-14 10:30:00,grid-abc-123,enrich,openai/gpt-4o-mini,openrouter,1,1,450,120,570,0.000095,1234,success
2026-05-14 10:30:01,grid-abc-123,enrich,openai/gpt-4o-mini,openrouter,1,1,480,95,575,0.000087,1156,success
...

--- Cost Summary ---
Today: $1.2345
This Week: $5.6789
This Month: $8.4700
All Time: $23.1200
```

### Frontend Export Dialog Integration

```tsx
// In CostDashboard.tsx (already shown in Section 10)
// Uses @tauri-apps/plugin-dialog for save file picker

const handleExport = useCallback(async () => {
  const { open } = await import('@tauri-apps/plugin-dialog');
  const path = await open({
    title: 'Export Cost Report',
    filters: [{ name: 'CSV', extensions: ['csv'] }],
  });
  if (path) {
    await invoke('export_cost_report', { outputPath: path });
    toast.success('Cost report exported successfully');
  }
}, []);
```

---

## 14. Testing Strategy

### 14.1 Rust Unit Tests

```rust
// src-tauri/src/cost/pricing.rs (continued)

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_calculate_cost_openrouter() {
        let config = ModelPricingConfig::default();
        // gpt-4o-mini: $0.15/1M input, $0.60/1M output
        let cost = config.calculate_cost("openai/gpt-4o-mini", "openrouter", 1000, 500);
        // (1000/1M * 0.15) + (500/1M * 0.60) = 0.00015 + 0.00030 = 0.00045
        assert!((cost - 0.00045).abs() < 0.00001);
    }

    #[test]
    fn test_calculate_cost_ollama_free() {
        let config = ModelPricingConfig::default();
        let cost = config.calculate_cost("llama3.2", "ollama", 10000, 5000);
        assert_eq!(cost, 0.0);
    }

    #[test]
    fn test_calculate_cost_unknown_model() {
        let config = ModelPricingConfig::default();
        let cost = config.calculate_cost("unknown/model", "openrouter", 1000, 500);
        // Falls back to first available rate or zero
        assert!(cost >= 0.0);
    }
}
```

### 14.2 TypeScript Test Helpers

```typescript
// src/__tests__/costStore.test.ts

import { describe, it, expect, vi } from 'vitest';
import { useCostStore } from '../stores/costStore';

// Mock Tauri invoke
vi.mock('@tauri-apps/api/core', () => ({
  invoke: vi.fn(),
}));

describe('useCostStore', () => {
  it('handles cost update optimistically', () => {
    const { handleCostUpdate } = useCostStore.getState();
    
    handleCostUpdate({
      gridId: 'test-grid',
      cellId: 'test-cell',
      costUsd: 0.001,
      tokensUsed: 500,
      cumulativeToday: 1.5,
      cumulativeMonth: 8.5,
      budgetStatus: {
        budgetUsd: 10,
        spentUsd: 8.5,
        remainingUsd: 1.5,
        percentUsed: 85,
        status: 'warning',
      },
    });

    const state = useCostStore.getState();
    expect(state.summary?.today.costUsd).toBe(1.5);
    expect(state.budget?.status).toBe('warning');
  });

  it('formatCost handles micro-costs', () => {
    const { formatCost } = useCostTracking();
    expect(formatCost(0.000095)).toBe('$0.000095');
    expect(formatCost(0.0123)).toBe('$0.0123');
    expect(formatCost(1.5)).toBe('$1.50');
  });
});
```

---

## Summary of Files to Create/Modify

| File | Action | Purpose |
|------|--------|---------|
| `src-tauri/src/cost/mod.rs` | **Create** | Module root |
| `src-tauri/src/cost/types.rs` | **Create** | All cost-related types |
| `src-tauri/src/cost/pricing.rs` | **Create** | ModelPricingConfig + rate calculation |
| `src-tauri/src/cost/service.rs` | **Create** | CostService with all queries |
| `src-tauri/src/cost/commands.rs` | **Create** | Tauri command handlers |
| `src-tauri/src/main.rs` | **Modify** | Register cost commands |
| `src-tauri/migrations/XXX_cost_indexes.sql` | **Create** | Add indexes for cost queries |
| `src-tauri/migrations/XXX_cost_view.sql` | **Create** | avg_cost_per_model view |
| `src/stores/costStore.ts` | **Create** | Zustand cost store |
| `src/hooks/useCostTracking.ts` | **Create** | Cost tracking React hook |
| `src/components/cost/CostDashboard.tsx` | **Create** | Main dashboard with tabs |
| `src/components/cost/BudgetGauge.tsx` | **Create** | Budget progress bar |
| `src/components/cost/CellCostTooltip.tsx` | **Create** | Cell hover tooltip |
| `src/components/cost/RowCostSummary.tsx` | **Create** | Row-level cost summary |
| `src/components/cost/CostEstimator.tsx` | **Create** | Pre-flight cost estimator |
| `src/components/cost/charts/DailySpendChart.tsx` | **Create** | Bar chart (recharts) |
| `src/components/cost/charts/ModelDistributionChart.tsx` | **Create** | Pie chart (recharts) |

### Cargo.toml Dependencies

```toml
[dependencies]
csv = "1.3"   # For CSV export
```

### Frontend Dependencies

```bash
npm install recharts   # For bar chart + pie chart
```

---

## Dependencies & Integration Points

- **P1-1 OpenRouter Rust Client**: Cost data comes from `Usage.cost` field in OpenRouter responses
- **P1-3 Cell Status Tracking**: `generation_log` entries link to cell lifecycle states
- **P2-5 Streaming Updates**: Cost update events integrate with the existing Channel-based streaming architecture
- **P4-1 Export Formats**: CSV export pattern reused for cost report export
- **P0-3 Tauri IPC Commands**: Command registration follows existing patterns
