# P2-4: Batch Executor — Tokio Worker Pool + Local Gemma via Ollama

> **Priority:** P2 · **Status:** Ready to Implement · **Date:** 2026-05-14
>
> The Batch Executor is the workhorse of the 3-agent pipeline. It takes the
> `ResolvedPlan` from the Schema Resolver (P2-3) and executes parallel LLM
> calls for all cells using **Gemma 3 12B** via local Ollama. Features
> semaphore-based concurrency, retry logic, cost tracking, cancellation,
> progress streaming, and libSQL persistence.

---

## 1. Architecture Overview

```
┌────────────────────────────────────────────────────────────┐
│           SCHEMA RESOLVER OUTPUT (P2-3)                     │
│  SchemaResolverOutput(validated_plan, cell_templates,       │
│    batch_size, batch_count, selected_rag_sources)           │
└────────────────────────────────────────────────────────────┘
                          │
                          ▼
┌────────────────────────────────────────────────────────────┐
│                  BATCH EXECUTOR (Gemma 3 12B)               │
│                                                             │
│  Model: gemma3:12b (via Ollama localhost:11434/v1)         │
│  Temp: 0.1–0.7 (per-column) | Max tokens: 1024–4096        │
│  Local inference — zero API cost, GPU-dependent speed       │
│                                                             │
│  Input: ResolvedPlan (from SchemaResolverOutput)            │
│  Output: Cell results → libSQL cells table + progress events│
└────────────────────────────────────────────────────────────┘
                          │
                          ▼
┌────────────────────────────────────────────────────────────┐
│  libSQL: cells table updated + cell_history for undo/redo  │
│  Tauri events: streaming progress to frontend              │
└────────────────────────────────────────────────────────────┘
```

**Position in pipeline:**

```
Orchestrator
  └── AgentPipeline
        ├── Planner         (P2-2)  ← Claude Sonnet 4
        ├── SchemaResolver  (P2-3)  ← GPT-4o mini
        └── BatchExecutor   (P2-4)  ← THIS COMPONENT (Ollama Gemma 3 12B)
```

**Why Gemma 3 12B via Ollama:** Batch execution fires thousands of LLM calls.
Running locally via Ollama means **zero per-call cost** — the only expense is
the Schema Resolver's one-shot plan validation (~$0.002). Gemma 3 12B at Q4_K_M
fits on 8GB GPU memory and provides strong structured output capability at
~15-30 tok/s on consumer hardware.

### Execution Flow

```
BatchExecutor::execute(resolved_plan)
    │
    ├─ Phase 0: Build ResolvedPlan (rows × cells, resolve deps)
    │
    ├─ Phase 1: For each batch chunk (batch_size rows at a time):
    │   │
    │   ├─ For each row in chunk (parallel across rows via JoinSet):
    │   │   │
    │   │   ├─ Acquire semaphore permit (concurrency limit)
    │   │   ├─ Acquire rate limiter slot (RPS control)
    │   │   ├─ Check cancellation token
    │   │   │
    │   │   ├─ For each cell in row (sequential if dependencies exist):
    │   │   │   ├─ Assemble prompt: template + row values + RAG context
    │   │   │   ├─ Call Ollama (3 retries, exponential backoff)
    │   │   │   ├─ Parse & validate output
    │   │   │   ├─ Track tokens + cost
    │   │   │   └─ Emit CellComplete progress event
    │   │   │
    │   │   └─ Emit RowComplete event
    │   │
    │   ├─ Batch save all row results to libSQL
    │   └─ Emit BatchStats progress event
    │
    ├─ Phase 2: Emit Complete event with BatchSummary
    │
    └─ Return: (BatchSummary, cell_results)
```

---

## 2. ResolvedPlan — Input Data Structure

The Batch Executor receives a `ResolvedPlan` derived from `SchemaResolverOutput`.
This plan has been decomposed into concrete work items with dependency ordering.

### Rust Definition

```rust
// src/batch_executor/resolved_plan.rs

use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// A fully resolved execution plan ready for the Batch Executor.
/// Derived from SchemaResolverOutput by expanding templates into concrete cell jobs.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResolvedPlan {
    /// Grid identifier for persistence.
    pub grid_id: String,

    /// All rows to process, decomposed into cell-level work items.
    pub rows: Vec<PlanRow>,

    /// The model to use for all batch calls.
    pub model: String,

    /// Total number of cells across all rows.
    pub total_cells: usize,

    /// Recommended batch size (rows per libSQL flush).
    pub batch_size: usize,

    /// RAG context chunks to inject into prompts.
    /// Keyed by source ID, value is the chunk text.
    pub rag_context: HashMap<String, String>,

    /// Budget limit in USD. Stop execution if exceeded.
    pub budget_limit_usd: Option<f64>,

    /// Estimated cost per cell (for budget tracking).
    pub estimated_cost_per_cell: f64,
}

/// A single row's worth of cell work items.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlanRow {
    /// Row index in the original grid.
    pub row_index: usize,

    /// Cells to generate for this row, in dependency-resolved order.
    pub cells: Vec<CellJob>,

    /// Existing row values (for prompt interpolation).
    /// Maps column_name → cell_value for all source columns.
    pub source_values: HashMap<String, String>,
}

/// A single cell generation job.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CellJob {
    /// Row index this cell belongs to.
    pub row: usize,

    /// Target column name.
    pub column: String,

    /// Fully assembled prompt (after template interpolation).
    pub prompt: String,

    /// System instructions for this cell.
    pub system_instructions: String,

    /// Maximum tokens for the response.
    pub max_tokens: u32,

    /// Temperature for sampling.
    pub temperature: f32,

    /// Output constraints for validation.
    pub output_constraints: OutputConstraints,

    /// Column names this cell depends on (must be generated first).
    pub depends_on: Vec<String>,

    /// RAG context source IDs relevant to this cell.
    pub rag_sources: Vec<String>,
}

/// Output format constraints for validating LLM responses.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OutputConstraints {
    /// Expected output type.
    pub output_type: ColumnType,

    /// Regex pattern for validation.
    pub validation_pattern: Option<String>,

    /// Maximum response length.
    pub max_length: usize,

    /// Trim whitespace from response.
    pub trim_whitespace: bool,
}

/// Column type enum for output validation.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ColumnType {
    Text,
    Number,
    Date,
    Boolean,
    Enum { values: Vec<String> },
    Json,
}
```

### TypeScript Definition

```typescript
// src/types/batch-executor.ts

export type ColumnType =
  | { type: 'text' }
  | { type: 'number' }
  | { type: 'date' }
  | { type: 'boolean' }
  | { type: 'enum'; values: string[] }
  | { type: 'json' };

export interface OutputConstraints {
  output_type: ColumnType;
  validation_pattern?: string;
  max_length: number;
  trim_whitespace: boolean;
}

export interface CellJob {
  row: number;
  column: string;
  prompt: string;
  system_instructions: string;
  max_tokens: number;
  temperature: number;
  output_constraints: OutputConstraints;
  depends_on: string[];
  rag_sources: string[];
}

export interface PlanRow {
  row_index: number;
  cells: CellJob[];
  source_values: Record<string, string>;
}

export interface ResolvedPlan {
  grid_id: string;
  rows: PlanRow[];
  model: string;
  total_cells: number;
  batch_size: number;
  rag_context: Record<string, string>;
  budget_limit_usd?: number;
  estimated_cost_per_cell: number;
}
```

---

## 3. BatchExecutor Struct

The top-level struct that orchestrates the entire batch execution pipeline.

### Rust Implementation

```rust
// src/batch_executor/mod.rs

use std::sync::Arc;
use std::time::{Duration, Instant};

use tokio::sync::{mpsc, Semaphore};
use tokio::task::JoinSet;
use tokio_util::sync::CancellationToken;
use tokio::time::sleep;

use crate::batch_executor::resolved_plan::{ResolvedPlan, CellJob, PlanRow, ColumnType};
use crate::batch_executor::progress::{BatchProgress, BatchSummary};
use crate::batch_executor::cost::CostTracker;
use crate::batch_executor::ollama_client::OllamaClient;
use crate::batch_executor::retry::{RetryConfig, retry_with_backoff, is_retryable};
use crate::batch_executor::rate_limiter::RateLimiter;
use crate::batch_executor::prompt::assemble_cell_prompt;
use crate::db::GridDatabase;

/// Configuration for the Batch Executor.
#[derive(Debug, Clone)]
pub struct BatchExecutorConfig {
    /// Maximum concurrent LLM calls (semaphore permits).
    pub max_concurrency: usize,

    /// Maximum requests per second across all workers. 0 = unlimited.
    pub max_rps: f64,

    /// Retry configuration.
    pub retry: RetryConfig,

    /// Per-request timeout for a single LLM call.
    pub request_timeout: Duration,

    /// Ollama server URL.
    pub ollama_url: String,

    /// Channel buffer size for progress events.
    pub progress_buffer: usize,

    /// Model to use for batch execution.
    pub model: String,
}

impl Default for BatchExecutorConfig {
    fn default() -> Self {
        Self {
            max_concurrency: 4,        // Conservative for local GPU
            max_rps: 2.0,              // ~500ms between calls (Gemma 3 12B is slow)
            retry: RetryConfig::default(),
            request_timeout: Duration::from_secs(120), // Local inference can be slow
            ollama_url: "http://localhost:11434".to_string(),
            progress_buffer: 256,
            model: "gemma3:12b".to_string(),
        }
    }
}

/// The Batch Executor — takes a ResolvedPlan and executes parallel LLM calls.
pub struct BatchExecutor {
    config: BatchExecutorConfig,
    cancel: CancellationToken,
    db: Arc<GridDatabase>,
}

impl BatchExecutor {
    /// Create a new BatchExecutor.
    pub fn new(config: BatchExecutorConfig, db: Arc<GridDatabase>) -> Self {
        Self {
            config,
            cancel: CancellationToken::new(),
            db,
        }
    }

    /// Create with a shared cancellation token.
    pub fn with_cancel(
        config: BatchExecutorConfig,
        cancel: CancellationToken,
        db: Arc<GridDatabase>,
    ) -> Self {
        Self { config, cancel, db }
    }

    /// Get a reference to the cancellation token (for UI binding).
    pub fn cancellation_token(&self) -> &CancellationToken {
        &self.cancel
    }

    /// Cancel the running batch.
    pub fn cancel(&self) {
        self.cancel.cancel();
    }
```

---

## 4. Main Execute Method

The entry point that accepts a `ResolvedPlan` and returns a progress stream.

```rust
    // src/batch_executor/mod.rs (continued)

    /// Execute the batch plan.
    ///
    /// Returns an `mpsc::Receiver` that streams `BatchProgress` events.
    /// The batch runs in the background — drop the receiver to stop listening.
    pub async fn execute(
        &self,
        plan: ResolvedPlan,
    ) -> mpsc::Receiver<BatchProgress> {
        let config = self.config.clone();
        let cancel = self.cancel.clone();
        let db = self.db.clone();
        let (progress_tx, progress_rx) = mpsc::channel(config.progress_buffer);

        let total_rows = plan.rows.len();
        let start = Instant::now();

        tokio::spawn(async move {
            let result = Self::run_execution(
                plan,
                config,
                cancel,
                db,
                progress_tx.clone(),
                start,
            )
            .await;

            match result {
                Ok(summary) => {
                    let _ = progress_tx
                        .send(BatchProgress::Complete { summary })
                        .await;
                }
                Err(BatchError::Cancelled) => {
                    let _ = progress_tx.send(BatchProgress::Cancelled).await;
                }
                Err(e) => {
                    log::error!("Batch execution failed: {e}");
                    let _ = progress_tx
                        .send(BatchProgress::Error {
                            message: e.to_string(),
                            recoverable: true,
                        })
                        .await;
                }
            }
        });

        progress_rx
    }
```

---

## 5. Core Execution Loop

The heart of the executor: processes rows in batches, manages concurrency,
handles dependencies, and persists results.

```rust
    // src/batch_executor/mod.rs (continued)

    /// Run the actual batch execution loop.
    async fn run_execution(
        plan: ResolvedPlan,
        config: BatchExecutorConfig,
        cancel: CancellationToken,
        db: Arc<GridDatabase>,
        progress_tx: mpsc::Sender<BatchProgress>,
        start: Instant,
    ) -> Result<BatchSummary, BatchError> {
        let total_rows = plan.rows.len();
        let semaphore = Arc::new(Semaphore::new(config.max_concurrency));
        let rate_limiter = Arc::new(tokio::sync::Mutex::new(
            RateLimiter::new(config.max_rps)
        ));
        let cost_tracker = Arc::new(tokio::sync::Mutex::new(
            CostTracker::new(plan.budget_limit_usd)
        ));

        let ollama = OllamaClient::new(&config.ollama_url, &config.model)?;

        let mut set = JoinSet::new();
        let mut total_tokens = 0u32;
        let mut total_cost = 0.0f64;
        let mut rows_succeeded = 0usize;
        let mut rows_failed = 0usize;
        let mut errors: Vec<String> = Vec::new();
        let mut cells_per_row: HashMap<usize, Vec<CellResult>> = HashMap::new();

        // Process rows in batches of batch_size
        let batch_size = plan.batch_size.max(1);
        let row_chunks: Vec<Vec<&PlanRow>> = plan.rows
            .chunks(batch_size)
            .map(|chunk| chunk.iter().collect())
            .collect();

        for (batch_idx, chunk) in row_chunks.into_iter().enumerate() {
            // Check cancellation before each batch
            if cancel.is_cancelled() {
                set.abort_all();
                while set.join_next().await.is_some() {}
                return Err(BatchError::Cancelled);
            }

            // Check budget before starting batch
            let budget_exceeded = {
                let tracker = cost_tracker.lock().await;
                tracker.is_budget_exceeded()
            };
            if budget_exceeded {
                log::warn!("Budget exceeded at batch {batch_idx}, stopping execution");
                set.abort_all();
                while set.join_next().await.is_some() {}
                return Ok(BatchSummary {
                    total_rows,
                    rows_succeeded,
                    rows_failed,
                    total_cells: cells_per_row.values().map(|v| v.len()).sum(),
                    total_tokens,
                    total_cost,
                    elapsed: start.elapsed(),
                    interrupted: true,
                    errors,
                    budget_exceeded: true,
                });
            }

            // ── Phase 1: Spawn row tasks for this batch chunk ──────────
            for plan_row in chunk {
                let row = plan_row.row_index;
                let sem = semaphore.clone();
                let rl = rate_limiter.clone();
                let ct = cost_tracker.clone();
                let cancel = cancel.clone();
                let progress = progress_tx.clone();
                let ollama = ollama.clone();
                let retry_cfg = config.retry.clone();
                let timeout = config.request_timeout;
                let model = config.model.clone();
                let rag_context = plan.rag_context.clone();

                // Clone row data for the spawned task
                let row_data = plan_row.clone();

                set.spawn(async move {
                    let _ = progress
                        .send(BatchProgress::RowStarted { row })
                        .await;

                    // Acquire rate limiter slot
                    rl.lock().await.acquire().await;

                    // Acquire semaphore permit
                    let _permit = sem
                        .acquire()
                        .await
                        .map_err(|_| BatchError::PoolShuttingDown)?;

                    if cancel.is_cancelled() {
                        return Err(BatchError::Cancelled);
                    }

                    let mut row_tokens = 0u32;
                    let mut row_cost = 0.0f64;
                    let mut cell_results: Vec<CellResult> = Vec::new();

                    // Process cells in dependency order
                    for cell_job in &row_data.cells {
                        if cancel.is_cancelled() {
                            return Err(BatchError::Cancelled);
                        }

                        // Check that dependencies are satisfied
                        for dep in &cell_job.depends_on {
                            if !cell_results.iter().any(|r| &r.column == dep) {
                                return Err(BatchError::DependencyNotMet {
                                    column: cell_job.column.clone(),
                                    missing: dep.clone(),
                                });
                            }
                        }

                        // Assemble the prompt with row values + RAG context
                        let prompt = assemble_cell_prompt(
                            cell_job,
                            &row_data.source_values,
                            &cell_results,
                            &rag_context,
                        );

                        // Execute cell with retry
                        match retry_with_backoff(
                            || {
                                let job = cell_job.clone();
                                let client = ollama.clone();
                                let cancel = cancel.clone();
                                async move {
                                    client.call_with_timeout(
                                        &prompt,
                                        &job.system_instructions,
                                        job.temperature,
                                        job.max_tokens,
                                        job.temperature,
                                        &cancel,
                                        timeout,
                                    ).await
                                }
                            },
                            &retry_cfg,
                            &cancel,
                            &progress,
                            row,
                            &cell_job.column,
                        ).await {
                            Ok(response) => {
                                // Validate output
                                match validate_output(
                                    &response.content,
                                    &cell_job.output_constraints,
                                ) {
                                    Ok(validated) => {
                                        let tokens = response.total_tokens;
                                        // Gemma 3 12B via Ollama is free
                                        let cost = 0.0;

                                        row_tokens += tokens;
                                        row_cost += cost;

                                        // Update cost tracker (for token counting)
                                        ct.lock().await.record_tokens(tokens, cost);

                                        let result = CellResult {
                                            row,
                                            column: cell_job.column.clone(),
                                            value: validated,
                                            tokens_used: tokens,
                                            cost,
                                        };

                                        let _ = progress
                                            .send(BatchProgress::CellComplete {
                                                row,
                                                column: cell_job.column.clone(),
                                                tokens_used: tokens,
                                                cost,
                                            })
                                            .await;

                                        cell_results.push(result);
                                    }
                                    Err(validation_err) => {
                                        let _ = progress
                                            .send(BatchProgress::CellError {
                                                row,
                                                column: cell_job.column.clone(),
                                                error: validation_err,
                                                attempt: retry_cfg.max_retries,
                                                will_retry: false,
                                            })
                                            .await;

                                        cell_results.push(CellResult {
                                            row,
                                            column: cell_job.column.clone(),
                                            value: String::new(),
                                            tokens_used: 0,
                                            cost: 0.0,
                                            error: Some("Validation failed".to_string()),
                                        });
                                    }
                                }
                            }
                            Err(e) => {
                                let _ = progress
                                    .send(BatchProgress::CellError {
                                        row,
                                        column: cell_job.column.clone(),
                                        error: e.to_string(),
                                        attempt: retry_cfg.max_retries,
                                        will_retry: false,
                                    })
                                    .await;

                                // Continue with other cells — don't fail the row
                                cell_results.push(CellResult {
                                    row,
                                    column: cell_job.column.clone(),
                                    value: String::new(),
                                    tokens_used: 0,
                                    cost: 0.0,
                                    error: Some(e.to_string()),
                                });
                            }
                        }
                    }

                    // Row complete
                    let _ = progress
                        .send(BatchProgress::RowComplete {
                            row,
                            tokens_used: row_tokens,
                            cost: row_cost,
                        })
                        .await;

                    Ok::<_, BatchError>((row, cell_results))
                });
            }

            // ── Phase 2: Collect results for this batch chunk ──────────
            while let Some(join_result) = set.join_next().await {
                match join_result {
                    Ok(Ok((row_idx, results))) => {
                        rows_succeeded += 1;
                        let tokens: u32 = results.iter()
                            .map(|r| r.tokens_used)
                            .sum();
                        let cost: f64 = results.iter()
                            .map(|r| r.cost)
                            .sum();
                        total_tokens += tokens;
                        total_cost += cost;
                        cells_per_row.insert(row_idx, results);
                    }
                    Ok(Err(BatchError::Cancelled)) => {
                        set.abort_all();
                        while set.join_next().await.is_some() {}
                        return Err(BatchError::Cancelled);
                    }
                    Ok(Err(e)) => {
                        rows_failed += 1;
                        errors.push(format!("Row error: {e}"));
                        log::error!("Row execution failed: {e}");
                    }
                    Err(join_err) => {
                        if join_err.is_cancelled() {
                            while set.join_next().await.is_some() {}
                            return Err(BatchError::Cancelled);
                        }
                        if join_err.is_panic() {
                            std::panic::resume_unwind(join_err.into_panic());
                        }
                    }
                }
            }

            // ── Phase 3: Persist batch results to libSQL ───────────────
            if let Err(e) = persist_batch_results(
                &db,
                &plan.grid_id,
                &cells_per_row,
            ).await {
                log::error!("Failed to persist batch {batch_idx}: {e}");
                errors.push(format!("Persistence error: {e}"));
            }

            // Clear persisted rows to free memory
            for (_, results) in &cells_per_row {
                rows_succeeded = rows_succeeded; // already counted
            }

            // Emit batch stats
            let _ = progress_tx
                .send(BatchProgress::BatchStats {
                    rows_completed: rows_succeeded,
                    total_rows,
                    total_tokens,
                    total_cost,
                    elapsed: start.elapsed(),
                    batch_index: batch_idx,
                    total_batches: row_chunks.len(),
                })
                .await;
        }

        Ok(BatchSummary {
            total_rows,
            rows_succeeded,
            rows_failed,
            total_cells: cells_per_row.values().map(|v| v.len()).sum(),
            total_tokens,
            total_cost,
            elapsed: start.elapsed(),
            interrupted: false,
            errors,
            budget_exceeded: false,
        })
    }
}
```

---

## 6. Progress Events

The event types streamed to the frontend via mpsc channel.

### Rust Definition

```rust
// src/batch_executor/progress.rs

use std::time::Duration;

/// Progress events emitted during batch execution.
#[derive(Debug, Clone)]
pub enum BatchProgress {
    /// A row has started processing.
    RowStarted {
        row: usize,
    },

    /// A single cell has completed.
    CellComplete {
        row: usize,
        column: String,
        tokens_used: u32,
        cost: f64,
    },

    /// All cells for a row are done.
    RowComplete {
        row: usize,
        tokens_used: u32,
        cost: f64,
    },

    /// Batch-level progress snapshot.
    BatchStats {
        rows_completed: usize,
        total_rows: usize,
        total_tokens: u32,
        total_cost: f64,
        elapsed: Duration,
        batch_index: usize,
        total_batches: usize,
    },

    /// An error occurred on a specific cell.
    CellError {
        row: usize,
        column: String,
        error: String,
        attempt: u32,
        will_retry: bool,
    },

    /// A cell is receiving streaming content (delta updates).
    CellStreamDelta {
        row: usize,
        column: String,
        delta: String,
        accumulated: String,
    },

    /// The entire batch has completed.
    Complete {
        summary: BatchSummary,
    },

    /// The batch was cancelled by the user.
    Cancelled,

    /// A non-fatal error during batch execution.
    Error {
        message: String,
        recoverable: bool,
    },
}

/// Summary of the entire batch execution.
#[derive(Debug, Clone, Default)]
pub struct BatchSummary {
    pub total_rows: usize,
    pub rows_succeeded: usize,
    pub rows_failed: usize,
    pub total_cells: usize,
    pub total_tokens: u32,
    pub total_cost: f64,
    pub elapsed: Duration,
    pub interrupted: bool,
    pub errors: Vec<String>,
    pub budget_exceeded: bool,
}

/// The result of processing a single cell.
#[derive(Debug, Clone)]
pub struct CellResult {
    pub row: usize,
    pub column: String,
    pub value: String,
    pub tokens_used: u32,
    pub cost: f64,
    pub error: Option<String>,
}
```

### TypeScript Definition

```typescript
// src/types/batch-progress.ts

export interface BatchSummary {
  total_rows: number;
  rows_succeeded: number;
  rows_failed: number;
  total_cells: number;
  total_tokens: number;
  total_cost: number;
  elapsed_ms: number;
  interrupted: boolean;
  errors: string[];
  budget_exceeded: boolean;
}

export type BatchProgressEvent =
  | { event: 'rowStarted'; data: { row: number } }
  | { event: 'cellComplete'; data: { row: number; column: string; tokens_used: number; cost: number } }
  | { event: 'rowComplete'; data: { row: number; tokens_used: number; cost: number } }
  | { event: 'batchStats'; data: {
      rows_completed: number;
      total_rows: number;
      total_tokens: number;
      total_cost: number;
      elapsed_ms: number;
      batch_index: number;
      total_batches: number;
    }}
  | { event: 'cellError'; data: {
      row: number;
      column: string;
      error: string;
      attempt: number;
      will_retry: boolean;
    }}
  | { event: 'cellStreamDelta'; data: {
      row: number;
      column: string;
      delta: string;
      accumulated: string;
    }}
  | { event: 'complete'; data: { summary: BatchSummary } }
  | { event: 'cancelled' }
  | { event: 'error'; data: { message: string; recoverable: boolean } };
```

---

## 7. Ollama Client — Gemma 3 12B Integration

Calls the local Ollama server via the OpenAI-compatible `/v1/chat/completions`
endpoint. Uses `reqwest` for HTTP and handles timeout, cancellation, and
token counting.

### Rust Implementation

```rust
// src/batch_executor/ollama_client.rs

use std::time::Duration;

use reqwest::{Client, ClientBuilder};
use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;

use crate::batch_executor::error::BatchError;

/// OpenAI-compatible chat completion request (Ollama v1 endpoint).
#[derive(Debug, Clone, Serialize)]
struct ChatRequest {
    model: String,
    messages: Vec<ChatMessage>,
    temperature: f32,
    max_tokens: u32,
    stream: bool,
}

#[derive(Debug, Clone, Serialize)]
struct ChatMessage {
    role: String,
    content: String,
}

/// Ollama v1 chat completion response.
#[derive(Debug, Clone, Deserialize)]
struct ChatResponse {
    id: String,
    model: String,
    choices: Vec<Choice>,
    usage: Option<UsageInfo>,
}

#[derive(Debug, Clone, Deserialize)]
struct Choice {
    message: ChoiceMessage,
    finish_reason: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
struct ChoiceMessage {
    content: String,
}

#[derive(Debug, Clone, Deserialize)]
struct UsageInfo {
    prompt_tokens: u32,
    completion_tokens: u32,
    total_tokens: u32,
}

/// Client for calling Ollama's OpenAI-compatible API.
#[derive(Clone)]
pub struct OllamaClient {
    client: Client,
    base_url: String,
    model: String,
}

impl OllamaClient {
    /// Create a new Ollama client.
    pub fn new(base_url: &str, model: &str) -> Result<Self, BatchError> {
        let client = ClientBuilder::new()
            .timeout(Duration::from_secs(180))
            .tcp_keepalive(Duration::from_secs(30))
            .build()
            .map_err(|e| BatchError::OllamaConnection(e.to_string()))?;

        // Ensure base_url doesn't have trailing slash
        let base_url = base_url.trim_end_matches('/').to_string();

        Ok(Self {
            client,
            base_url,
            model: model.to_string(),
        })
    }

    /// Call the Ollama API with timeout and cancellation support.
    pub async fn call_with_timeout(
        &self,
        prompt: &str,
        system_instructions: &str,
        temperature: f32,
        max_tokens: u32,
        _top_p: f32,  // kept for API compatibility
        cancel: &CancellationToken,
        timeout: Duration,
    ) -> Result<ChatCompletionResult, BatchError> {
        let request = ChatRequest {
            model: self.model.clone(),
            messages: vec![
                ChatMessage {
                    role: "system".to_string(),
                    content: system_instructions.to_string(),
                },
                ChatMessage {
                    role: "user".to_string(),
                    content: prompt.to_string(),
                },
            ],
            temperature,
            max_tokens,
            stream: false,
        };

        let url = format!("{}/v1/chat/completions", self.base_url);

        tokio::select! {
            result = self.execute_request(&url, &request) => result,
            _ = tokio::time::sleep(timeout) => {
                Err(BatchError::Timeout(timeout))
            }
            _ = cancel.cancelled() => {
                Err(BatchError::Cancelled)
            }
        }
    }

    async fn execute_request(
        &self,
        url: &str,
        request: &ChatRequest,
    ) -> Result<ChatCompletionResult, BatchError> {
        let response = self.client
            .post(url)
            .json(request)
            .send()
            .await
            .map_err(|e| {
                if e.is_connect() {
                    BatchError::OllamaConnection(
                        "Cannot connect to Ollama. Is it running?".to_string()
                    )
                } else if e.is_timeout() {
                    BatchError::Timeout(Duration::from_secs(180))
                } else {
                    BatchError::OllamaApi(e.to_string())
                }
            })?;

        let status = response.status();
        let body = response.text().await
            .map_err(|e| BatchError::OllamaApi(format!("Failed to read response: {e}")))?;

        if !status.is_success() {
            return Err(BatchError::OllamaApi(
                format!("Ollama returned {status}: {body}")
            ));
        }

        let chat_response: ChatResponse = serde_json::from_str(&body)
            .map_err(|e| BatchError::ParseError(format!(
                "Failed to parse Ollama response: {e}. Body: {body}"
            )))?;

        let choice = chat_response.choices.first()
            .ok_or_else(|| BatchError::EmptyResponse)?;

        let content = choice.message.content.clone();
        let total_tokens = chat_response.usage
            .as_ref()
            .map(|u| u.total_tokens)
            .unwrap_or(0);

        Ok(ChatCompletionResult {
            content,
            total_tokens,
            finish_reason: choice.finish_reason.clone(),
        })
    }
}

/// Result of a chat completion call.
#[derive(Debug, Clone)]
pub struct ChatCompletionResult {
    pub content: String,
    pub total_tokens: u32,
    pub finish_reason: Option<String>,
}
```

---

## 8. Prompt Assembly

Combines the cell template with actual row values and RAG context to produce
the final prompt for each LLM call.

### Rust Implementation

```rust
// src/batch_executor/prompt.rs

use std::collections::HashMap;

use crate::batch_executor::resolved_plan::CellJob;
use crate::batch_executor::progress::CellResult;

/// Assemble a cell prompt by interpolating template variables with
/// actual row values, appending RAG context, and injecting dependent
/// cell outputs.
pub fn assemble_cell_prompt(
    cell_job: &CellJob,
    source_values: &HashMap<String, String>,
    dependent_results: &[CellResult],
    rag_context: &HashMap<String, String>,
) -> String {
    let mut prompt = cell_job.prompt.clone();

    // Interpolate {ColumnName} placeholders with source values
    for (col_name, value) in source_values {
        let placeholder = format!("{{{col_name}}}");
        prompt = prompt.replace(&placeholder, value);
    }

    // Append dependent cell outputs
    if !dependent_results.is_empty() {
        let mut deps_section = String::from("\n\nPreviously generated values for this row:\n");
        for dep in dependent_results {
            if dep.value.is_empty() {
                deps_section.push_str(&format!("- {}: [NOT GENERATED]\n", dep.column));
            } else {
                deps_section.push_str(&format!("- {}: {}\n", dep.column, dep.value));
            }
        }
        prompt.push_str(&deps_section);
    }

    // Append RAG context if relevant sources exist
    if !cell_job.rag_sources.is_empty() {
        let mut rag_section = String::from("\n\nRelevant context:\n");
        for source_id in &cell_job.rag_sources {
            if let Some(chunk) = rag_context.get(source_id) {
                rag_section.push_str(&format!("[{source_id}]\n{chunk}\n\n"));
            }
        }
        prompt.push_str(&rag_section);
    }

    // Add output format instructions based on constraints
    let format_hint = build_format_hint(&cell_job.output_constraints);
    if !format_hint.is_empty() {
        prompt.push_str(&format!("\n\n{format_hint}"));
    }

    prompt
}

/// Build format instructions based on output constraints.
fn build_format_hint(constraints: &crate::batch_executor::resolved_plan::OutputConstraints) -> String {
    use crate::batch_executor::resolved_plan::ColumnType;

    match &constraints.output_type {
        ColumnType::Text => {
            if constraints.max_length > 0 {
                format!("Keep the response under {} characters.", constraints.max_length)
            } else {
                String::new()
            }
        }
        ColumnType::Number => {
            "Respond with only the numeric value, no units or explanation.".to_string()
        }
        ColumnType::Date => {
            "Respond with only the date in ISO 8601 format (YYYY-MM-DD).".to_string()
        }
        ColumnType::Boolean => {
            "Respond with only 'true' or 'false'.".to_string()
        }
        ColumnType::Enum { values } => {
            format!("Respond with exactly one of these values: {}. Do not add any explanation.", values.join(", "))
        }
        ColumnType::Json => {
            "Respond with valid JSON only, no markdown formatting or explanation.".to_string()
        }
    }
}

/// Validate the LLM output against the output constraints.
pub fn validate_output(
    value: &str,
    constraints: &crate::batch_executor::resolved_plan::OutputConstraints,
) -> Result<String, String> {
    use crate::batch_executor::resolved_plan::ColumnType;

    let mut result = if constraints.trim_whitespace {
        value.trim().to_string()
    } else {
        value.to_string()
    };

    // Check max length
    if constraints.max_length > 0 && result.len() > constraints.max_length {
        return Err(format!(
            "Response too long: {} chars (max {})",
            result.len(),
            constraints.max_length
        ));
    }

    // Type-specific validation
    match &constraints.output_type {
        ColumnType::Number => {
            let trimmed = result.replace(',', "").trim().to_string();
            if trimmed.parse::<f64>().is_err() {
                return Err(format!("Expected a number, got: {result}"));
            }
            result = trimmed;
        }
        ColumnType::Boolean => {
            let lower = result.to_lowercase();
            if !["true", "false", "yes", "no", "1", "0"].contains(&lower.as_str()) {
                return Err(format!("Expected boolean, got: {result}"));
            }
            result = if matches!(lower.as_str(), "true" | "yes" | "1") {
                "true".to_string()
            } else {
                "false".to_string()
            };
        }
        ColumnType::Date => {
            // Basic ISO 8601 check
            if !chrono::NaiveDate::parse_from_str(&result, "%Y-%m-%d").is_ok() {
                return Err(format!("Expected YYYY-MM-DD date, got: {result}"));
            }
        }
        ColumnType::Enum { values } => {
            if !values.iter().any(|v| v.eq_ignore_ascii_case(&result)) {
                return Err(format!(
                    "Expected one of [{}], got: {result}",
                    values.join(", ")
                ));
            }
            // Normalize to matching enum value
            if let Some(matching) = values.iter().find(|v| v.eq_ignore_ascii_case(&result)) {
                result = matching.clone();
            }
        }
        ColumnType::Json => {
            if serde_json::from_str::<serde_json::Value>(&result).is_err() {
                return Err(format!("Expected valid JSON, got: {result}"));
            }
        }
        ColumnType::Text => {
            // No additional validation for text
        }
    }

    // Regex validation
    if let Some(pattern) = &constraints.validation_pattern {
        match regex::Regex::new(pattern) {
            Ok(re) => {
                if !re.is_match(&result) {
                    return Err(format!("Response does not match pattern {pattern}"));
                }
            }
            Err(e) => {
                log::warn!("Invalid validation regex: {e}");
            }
        }
    }

    Ok(result)
}
```

---

## 9. Retry Logic

Exponential backoff with jitter, distinguishing retryable from non-retryable errors.

### Rust Implementation

```rust
// src/batch_executor/retry.rs

use std::time::Duration;

use tokio::time::sleep;
use tokio_util::sync::CancellationToken;

use crate::batch_executor::error::BatchError;
use crate::batch_executor::progress::BatchProgress;

/// Retry configuration.
#[derive(Debug, Clone)]
pub struct RetryConfig {
    /// Maximum number of retry attempts.
    pub max_retries: u32,

    /// Base delay in milliseconds (exponential: base * 2^attempt).
    pub base_delay_ms: u64,

    /// Maximum delay cap in milliseconds.
    pub max_delay_ms: u64,
}

impl Default for RetryConfig {
    fn default() -> Self {
        Self {
            max_retries: 3,
            base_delay_ms: 1000,
            max_delay_ms: 30000,
        }
    }
}

/// Determine if an error is retryable.
pub fn is_retryable(err: &BatchError) -> bool {
    matches!(
        err,
        BatchError::Timeout(_)
            | BatchError::OllamaConnection(_)
            | BatchError::OllamaApi(_)
            | BatchError::EmptyResponse
    )
}

/// Calculate exponential backoff with jitter.
///
/// Formula: min(base * 2^attempt, max_delay) ± 25% jitter.
pub fn calculate_backoff(config: &RetryConfig, attempt: u32) -> Duration {
    let base = config.base_delay_ms * 2u64.pow(attempt.min(6));
    let capped = base.min(config.max_delay_ms);

    // ±25% jitter using system time as entropy source
    let jitter_range = capped / 4;
    let jitter = if jitter_range > 0 {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos() as i64;
        let pseudo = (nanos.wrapping_mul(6364136223846793005) >> 33) as i64;
        (pseudo % (jitter_range as i64 * 2 + 1)) - jitter_range as i64
    } else {
        0
    };

    Duration::from_millis((capped as i64 + jitter).max(50) as u64)
}

/// Execute an async operation with retry logic.
pub async fn retry_with_backoff<F, Fut, T>(
    operation: F,
    config: &RetryConfig,
    cancel: &CancellationToken,
    progress: &tokio::sync::mpsc::Sender<BatchProgress>,
    row: usize,
    column: &str,
) -> Result<T, BatchError>
where
    F: Fn() -> Fut,
    Fut: std::future::Future<Output = Result<T, BatchError>>,
{
    let mut last_error = None;

    for attempt in 0..=config.max_retries {
        // Check cancellation before each attempt
        if cancel.is_cancelled() {
            return Err(BatchError::Cancelled);
        }

        match operation().await {
            Ok(value) => return Ok(value),
            Err(e) if !is_retryable(&e) => {
                // Non-retryable: return immediately
                return Err(e);
            }
            Err(e) => {
                last_error = Some(e);
                let will_retry = attempt < config.max_retries;

                // Report error to progress channel
                let _ = progress
                    .send(BatchProgress::CellError {
                        row,
                        column: column.to_string(),
                        error: last_error.as_ref().unwrap().to_string(),
                        attempt: attempt + 1,
                        will_retry,
                    })
                    .await;

                if will_retry {
                    let backoff = calculate_backoff(config, attempt);
                    log::debug!(
                        "Cell ({row}, {column}) attempt {} failed, retrying in {:?}: {}",
                        attempt + 1,
                        backoff,
                        last_error.as_ref().unwrap()
                    );

                    // Wait for backoff with cancellation check
                    tokio::select! {
                        _ = sleep(backoff) => {}
                        _ = cancel.cancelled() => {
                            return Err(BatchError::Cancelled);
                        }
                    }
                }
            }
        }
    }

    Err(last_error.unwrap_or_else(|| BatchError::RetryExhausted {
        attempts: config.max_retries + 1,
        column: column.to_string(),
    }))
}
```

---

## 10. Rate Limiter

Simple token-bucket rate limiter shared across all workers.

```rust
// src/batch_executor/rate_limiter.rs

use std::time::Duration;

/// Simple RPS rate limiter.
pub struct RateLimiter {
    interval: Duration,
    next_allowed: tokio::time::Instant,
}

impl RateLimiter {
    pub fn new(max_rps: f64) -> Self {
        if max_rps <= 0.0 {
            Self {
                interval: Duration::from_nanos(1),
                next_allowed: tokio::time::Instant::now(),
            }
        } else {
            Self {
                interval: Duration::from_secs_f64(1.0 / max_rps),
                next_allowed: tokio::time::Instant::now(),
            }
        }
    }

    /// Wait until a timeslot is available.
    pub async fn acquire(&mut self) {
        if self.interval.as_nanos() < 1000 {
            return;
        }
        let now = tokio::time::Instant::now();
        if now < self.next_allowed {
            tokio::time::sleep_until(self.next_allowed).await;
        }
        self.next_allowed = self.next_allowed + self.interval;

        // Prevent debt accumulation
        if self.next_allowed < tokio::time::Instant::now() {
            self.next_allowed = tokio::time::Instant::now() + self.interval;
        }
    }
}
```

---

## 11. Cost Tracker

Tracks token usage and enforces budget limits.

```rust
// src/batch_executor/cost.rs

/// Tracks cumulative token usage and enforces budget limits.
///
/// For Ollama local inference, cost is $0, but token counting is still
/// useful for performance monitoring and future cost estimation.
pub struct CostTracker {
    budget_limit_usd: Option<f64>,
    total_tokens: u64,
    total_cost: f64,
}

impl CostTracker {
    pub fn new(budget_limit_usd: Option<f64>) -> Self {
        Self {
            budget_limit_usd,
            total_tokens: 0,
            total_cost: 0.0,
        }
    }

    /// Record tokens used for a single cell.
    pub fn record_tokens(&mut self, tokens: u32, cost: f64) {
        self.total_tokens += tokens as u64;
        self.total_cost += cost;
    }

    /// Check if the budget has been exceeded.
    pub fn is_budget_exceeded(&self) -> bool {
        match self.budget_limit_usd {
            Some(limit) => self.total_cost >= limit,
            None => false, // No budget limit = unlimited
        }
    }

    /// Get current totals.
    pub fn totals(&self) -> (u64, f64) {
        (self.total_tokens, self.total_cost)
    }
}
```

---

## 12. Error Types

Comprehensive error enum for the batch executor.

```rust
// src/batch_executor/error.rs

use std::time::Duration;

use thiserror::Error;

/// Errors that can occur during batch execution.
#[derive(Error, Debug)]
pub enum BatchError {
    /// The batch was cancelled by the user.
    #[error("Batch execution was cancelled")]
    Cancelled,

    /// A cell dependency was not met.
    #[error("Cell '{column}' depends on '{missing}' which was not generated")]
    DependencyNotMet { column: String, missing: String },

    /// All retry attempts were exhausted.
    #[error("Cell '{column}' failed after {attempts} attempts")]
    RetryExhausted { attempts: u32, column: String },

    /// Request timed out.
    #[error("Request timed out after {0:?}")]
    Timeout(Duration),

    /// Cannot connect to Ollama.
    #[error("Ollama connection error: {0}")]
    OllamaConnection(String),

    /// Ollama API returned an error.
    #[error("Ollama API error: {0}")]
    OllamaApi(String),

    /// LLM returned an empty response.
    #[error("LLM returned an empty response")]
    EmptyResponse,

    /// Failed to parse LLM response.
    #[error("Parse error: {0}")]
    ParseError(String),

    /// The worker pool semaphore was closed.
    #[error("Worker pool is shutting down")]
    PoolShuttingDown,

    /// Budget was exceeded.
    #[error("Budget of ${0} was exceeded")]
    BudgetExceeded(f64),

    /// Database persistence failed.
    #[error("Database error: {0}")]
    Database(String),
}
```

---

## 13. Database Persistence

Batch save cell results to libSQL after each batch chunk.

```rust
// src/batch_executor/persistence.rs

use std::collections::HashMap;

use crate::batch_executor::progress::CellResult;
use crate::db::GridDatabase;
use crate::batch_executor::error::BatchError;

/// Persist a batch of cell results to the database.
///
/// Uses a single transaction per batch for atomicity.
pub async fn persist_batch_results(
    db: &GridDatabase,
    grid_id: &str,
    cells_per_row: &HashMap<usize, Vec<CellResult>>,
) -> Result<(), BatchError> {
    let mut txn = db.begin().await
        .map_err(|e| BatchError::Database(format!("Failed to begin transaction: {e}")))?;

    for (row_idx, results) in cells_per_row {
        for cell in results {
            if cell.value.is_empty() && cell.error.is_some() {
                // Don't persist failed cells — leave them empty
                continue;
            }

            // Upsert cell value
            sqlx::query!(
                r#"
                INSERT INTO cells (grid_id, row_index, column_name, value, generated_at)
                VALUES (?1, ?2, ?3, ?4, datetime('now'))
                ON CONFLICT(grid_id, row_index, column_name)
                DO UPDATE SET value = ?4, generated_at = datetime('now')
                "#,
                grid_id,
                *row_idx as i64,
                cell.column,
                cell.value,
            )
            .execute(&mut *txn)
            .await
            .map_err(|e| BatchError::Database(format!("Failed to upsert cell: {e}")))?;

            // Record in cell_history for undo/redo
            sqlx::query!(
                r#"
                INSERT INTO cell_history (grid_id, row_index, column_name, new_value, operation, created_at)
                VALUES (?1, ?2, ?3, ?4, 'batch_generate', datetime('now'))
                "#,
                grid_id,
                *row_idx as i64,
                cell.column,
                cell.value,
            )
            .execute(&mut *txn)
            .await
            .map_err(|e| BatchError::Database(format!("Failed to record history: {e}")))?;
        }
    }

    txn.commit().await
        .map_err(|e| BatchError::Database(format!("Failed to commit transaction: {e}")))?;

    Ok(())
}
```

---

## 14. Plan Resolution — Converting SchemaResolverOutput to ResolvedPlan

The bridge between P2-3 Schema Resolver and P2-4 Batch Executor.

```rust
// src/batch_executor/plan_resolver.rs

use std::collections::HashMap;

use crate::batch_executor::resolved_plan::{ResolvedPlan, PlanRow, CellJob, OutputConstraints, ColumnType};
use crate::schema_resolver::{SchemaResolverOutput, CellTemplate, ResolvedColumn};

/// Convert a SchemaResolverOutput into a ResolvedPlan for batch execution.
pub fn resolve_plan(
    schema_output: &SchemaResolverOutput,
    grid_id: &str,
    total_rows: usize,
    row_data: Vec<HashMap<String, String>>,
) -> Result<ResolvedPlan, PlanResolutionError> {
    if !schema_output.ready_for_execution {
        return Err(PlanResolutionError::NotReady(
            schema_output.warnings.join("; "),
        ));
    }

    // Build column metadata map
    let column_map: HashMap<&str, &ResolvedColumn> = schema_output
        .resolved_columns
        .iter()
        .map(|c| (c.name.as_str(), c))
        .collect();

    // Build RAG context map (would be fetched from vector DB in production)
    let rag_context: HashMap<String, String> = HashMap::new(); // TODO: fetch from RAG service

    // Build cell jobs for each column
    let cell_jobs: Vec<CellJob> = schema_output.cell_templates
        .iter()
        .map(|t| {
            let col_meta = column_map.get(t.column_name.as_str());
            let output_type = col_meta
                .map(|c| column_type_from_resolved(c))
                .unwrap_or(ColumnType::Text);

            CellJob {
                row: 0,  // Set per-row during expansion
                column: t.column_name.clone(),
                prompt: t.template.clone(),
                system_instructions: t.system_instructions.clone(),
                max_tokens: 1024,
                temperature: 0.3,
                output_constraints: OutputConstraints {
                    output_type,
                    validation_pattern: None,
                    max_length: 500,
                    trim_whitespace: true,
                },
                depends_on: t.depends_on_column
                    .clone()
                    .into_iter()
                    .collect(),
                rag_sources: schema_output.selected_rag_sources.clone(),
            }
        })
        .collect();

    // Expand into per-row plan with dependency ordering
    let mut rows = Vec::with_capacity(total_rows);
    for row_idx in 0..total_rows {
        let source_values = row_data.get(row_idx).cloned().unwrap_or_default();

        // Topological sort of cell jobs for this row (resolve dependencies)
        let ordered_cells = topological_sort_cells(&cell_jobs, row_idx)?;

        rows.push(PlanRow {
            row_index: row_idx,
            cells: ordered_cells,
            source_values,
        });
    }

    let total_cells = rows.iter().map(|r| r.cells.len()).sum();

    Ok(ResolvedPlan {
        grid_id: grid_id.to_string(),
        rows,
        model: "gemma3:12b".to_string(),
        total_cells,
        batch_size: schema_output.batch_size.max(1),
        rag_context,
        budget_limit_usd: None,
        estimated_cost_per_cell: 0.0, // Ollama is free
    })
}

/// Topological sort of cell jobs to respect dependencies.
fn topological_sort_cells(
    base_jobs: &[CellJob],
    row_index: usize,
) -> Result<Vec<CellJob>, PlanResolutionError> {
    let mut visited = std::collections::HashSet::new();
    let mut sorted = Vec::with_capacity(base_jobs.len());

    // Build adjacency list
    let dep_map: HashMap<&str, Vec<&str>> = base_jobs
        .iter()
        .map(|j| (j.column.as_str(), j.depends_on.iter().map(|s| s.as_str()).collect()))
        .collect();

    fn visit<'a>(
        col: &'a str,
        dep_map: &HashMap<&str, Vec<&str>>,
        base_jobs: &[CellJob],
        visited: &mut std::collections::HashSet<&'a str>,
        sorted: &mut Vec<CellJob>,
        row_index: usize,
        temp: &mut std::collections::HashSet<&'a str>,
    ) -> Result<(), PlanResolutionError> {
        if visited.contains(col) {
            return Ok(());
        }
        if temp.contains(col) {
            return Err(PlanResolutionError::CyclicDependency(col.to_string()));
        }

        temp.insert(col);

        if let Some(deps) = dep_map.get(col) {
            for dep in deps {
                visit(dep, dep_map, base_jobs, visited, sorted, row_index, temp)?;
            }
        }

        temp.remove(col);
        visited.insert(col);

        // Find and clone the base job with this column name
        if let Some(job) = base_jobs.iter().find(|j| j.column == col) {
            let mut job = job.clone();
            job.row = row_index;
            sorted.push(job);
        }

        Ok(())
    }

    let mut temp = std::collections::HashSet::new();
    for job in base_jobs {
        visit(&job.column, &dep_map, base_jobs, &mut visited, &mut sorted, row_index, &mut temp)?;
    }

    Ok(sorted)
}

/// Convert a ResolvedColumn to a ColumnType.
fn column_type_from_resolved(col: &ResolvedColumn) -> ColumnType {
    match &col.col_type {
        crate::schema_resolver::ColumnType::Text => ColumnType::Text,
        crate::schema_resolver::ColumnType::Number => ColumnType::Number,
        crate::schema_resolver::ColumnType::Date => ColumnType::Date,
        crate::schema_resolver::ColumnType::Boolean => ColumnType::Boolean,
        crate::schema_resolver::ColumnType::Enum { values } => ColumnType::Enum { values: values.clone() },
        crate::schema_resolver::ColumnType::Json => ColumnType::Json,
    }
}

#[derive(Debug, thiserror::Error)]
pub enum PlanResolutionError {
    #[error("Schema resolver output is not ready: {0}")]
    NotReady(String),

    #[error("Cyclic dependency detected involving column: {0}")]
    CyclicDependency(String),
}
```

---

## 15. Tauri Command Integration

Exposes the batch executor to the frontend via Tauri IPC.

```rust
// src/commands/batch_generate.rs

use std::sync::Arc;
use tauri::{AppHandle, Manager};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use crate::batch_executor::{BatchExecutor, BatchExecutorConfig, progress::BatchProgress};
use crate::batch_executor::resolved_plan::ResolvedPlan;
use crate::state::AppState;

/// Start batch generation and return a stream of progress events.
#[tauri::command]
pub async fn start_batch_generation(
    app: AppHandle,
    state: tauri::State<'_, AppState>,
    plan: ResolvedPlan,
) -> Result<String, String> {
    let task_id = uuid::Uuid::new_v4().to_string();

    // Create executor with shared cancellation
    let cancel = CancellationToken::new();
    let config = BatchExecutorConfig {
        max_concurrency: state.config.batch_concurrency,
        max_rps: state.config.batch_rps,
        model: state.config.batch_model.clone(),
        ollama_url: state.config.ollama_url.clone(),
        ..Default::default()
    };

    let executor = BatchExecutor::with_cancel(
        config,
        cancel.clone(),
        state.db.clone(),
    );

    // Store cancellation token for later cancel calls
    state.active_tasks.lock().unwrap().insert(
        task_id.clone(),
        Arc::new(tokio::sync::Mutex::new(cancel)),
    );

    // Start execution in background
    let progress_rx = executor.execute(plan).await;

    // Spawn event forwarding to Tauri
    let task_id_clone = task_id.clone();
    let app_clone = app.clone();
    tokio::spawn(forward_progress_to_tauri(
        progress_rx,
        task_id_clone,
        app_clone,
        state.clone(),
    ));

    Ok(task_id)
}

/// Cancel a running batch task.
#[tauri::command]
pub async fn cancel_batch_generation(
    state: tauri::State<'_, AppState>,
    task_id: String,
) -> Result<(), String> {
    let tasks = state.active_tasks.lock().unwrap();
    if let Some(cancel) = tasks.get(&task_id) {
        let cancel = cancel.lock().await;
        cancel.cancel();
        Ok(())
    } else {
        Err(format!("Task {task_id} not found"))
    }
}

/// Forward batch progress events to the Tauri frontend.
async fn forward_progress_to_tauri(
    mut rx: mpsc::Receiver<BatchProgress>,
    task_id: String,
    app: AppHandle,
    state: AppState,
) {
    while let Some(event) = rx.recv().await {
        match event {
            BatchProgress::Complete { summary } => {
                let _ = app.emit(
                    "hagrid:batch-complete",
                    serde_json::json!({
                        "taskId": task_id,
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
                        }
                    }),
                );

                // Clean up task
                state.active_tasks.lock().unwrap().remove(&task_id);
            }
            BatchProgress::Cancelled => {
                let _ = app.emit(
                    "hagrid:batch-cancelled",
                    serde_json::json!({ "taskId": task_id }),
                );
                state.active_tasks.lock().unwrap().remove(&task_id);
            }
            BatchProgress::CellComplete { row, column, tokens_used, cost } => {
                let _ = app.emit(
                    "hagrid:cell-updated",
                    serde_json::json!({
                        "row": row,
                        "column": column,
                        "status": "generated",
                        "tokensUsed": tokens_used,
                    }),
                );
            }
            BatchProgress::CellError { row, column, error, attempt, will_retry } => {
                let _ = app.emit(
                    "hagrid:cell-error",
                    serde_json::json!({
                        "row": row,
                        "column": column,
                        "error": error,
                        "attempt": attempt,
                        "willRetry": will_retry,
                    }),
                );
            }
            BatchProgress::BatchStats { rows_completed, total_rows, total_tokens, total_cost, elapsed, batch_index, total_batches } => {
                let _ = app.emit(
                    "hagrid:batch-progress",
                    serde_json::json!({
                        "taskId": task_id,
                        "rowsCompleted": rows_completed,
                        "totalRows": total_rows,
                        "totalTokens": total_tokens,
                        "totalCost": total_cost,
                        "elapsedMs": elapsed.as_millis(),
                        "batchIndex": batch_index,
                        "totalBatches": total_batches,
                    }),
                );
            }
            _ => {}
        }
    }
}
```

---

## 16. Unit Tests

### Rust Tests

```rust
// src/batch_executor/tests.rs

#[cfg(test)]
mod tests {
    use super::*;
    use crate::batch_executor::resolved_plan::*;
    use crate::batch_executor::prompt::*;
    use crate::batch_executor::retry::*;
    use crate::batch_executor::error::BatchError;
    use crate::batch_executor::rate_limiter::RateLimiter;
    use crate::batch_executor::cost::CostTracker;
    use std::collections::HashMap;
    use std::time::{Duration, Instant};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    // ── Prompt Assembly Tests ────────────────────────────────────────

    #[test]
    fn test_assemble_prompt_basic_interpolation() {
        let cell_job = CellJob {
            row: 0,
            column: "category".to_string(),
            prompt: "Classify this company: {company_name} in {industry}".to_string(),
            system_instructions: "You are a classifier.".to_string(),
            max_tokens: 64,
            temperature: 0.3,
            output_constraints: OutputConstraints {
                output_type: ColumnType::Enum { values: vec!["Tech".into(), "Finance".into()] },
                validation_pattern: None,
                max_length: 50,
                trim_whitespace: true,
            },
            depends_on: vec![],
            rag_sources: vec![],
        };

        let mut source_values = HashMap::new();
        source_values.insert("company_name".to_string(), "Acme Corp".to_string());
        source_values.insert("industry".to_string(), "Software".to_string());

        let prompt = assemble_cell_prompt(&cell_job, &source_values, &[], &HashMap::new());

        assert!(prompt.contains("Acme Corp"));
        assert!(prompt.contains("Software"));
        assert!(!prompt.contains("{company_name}"));
        assert!(!prompt.contains("{industry}"));
    }

    #[test]
    fn test_assemble_prompt_with_dependencies() {
        let cell_job = CellJob {
            row: 0,
            column: "summary".to_string(),
            prompt: "Summarize: {content}".to_string(),
            system_instructions: "".to_string(),
            max_tokens: 128,
            temperature: 0.2,
            output_constraints: OutputConstraints {
                output_type: ColumnType::Text,
                validation_pattern: None,
                max_length: 500,
                trim_whitespace: true,
            },
            depends_on: vec!["category".to_string()],
            rag_sources: vec![],
        };

        let source_values = HashMap::new();
        let dependent_results = vec![CellResult {
            row: 0,
            column: "category".to_string(),
            value: "Technology".to_string(),
            tokens_used: 5,
            cost: 0.0,
            error: None,
        }];

        let prompt = assemble_cell_prompt(&cell_job, &source_values, &dependent_results, &HashMap::new());

        assert!(prompt.contains("Previously generated values"));
        assert!(prompt.contains("category: Technology"));
    }

    #[test]
    fn test_assemble_prompt_with_rag_context() {
        let cell_job = CellJob {
            row: 0,
            column: "analysis".to_string(),
            prompt: "Analyze this company".to_string(),
            system_instructions: "".to_string(),
            max_tokens: 256,
            temperature: 0.3,
            output_constraints: OutputConstraints {
                output_type: ColumnType::Text,
                validation_pattern: None,
                max_length: 1000,
                trim_whitespace: true,
            },
            depends_on: vec![],
            rag_sources: vec!["source-1".to_string()],
        };

        let mut rag_context = HashMap::new();
        rag_context.insert("source-1".to_string(), "Key market trend: AI adoption up 40%".to_string());

        let prompt = assemble_cell_prompt(&cell_job, &HashMap::new(), &[], &rag_context);

        assert!(prompt.contains("Relevant context"));
        assert!(prompt.contains("AI adoption up 40%"));
    }

    // ── Output Validation Tests ──────────────────────────────────────

    #[test]
    fn test_validate_number() {
        let constraints = OutputConstraints {
            output_type: ColumnType::Number,
            validation_pattern: None,
            max_length: 20,
            trim_whitespace: true,
        };

        assert_eq!(validate_output("42", &constraints).unwrap(), "42");
        assert_eq!(validate_output(" 3.14 ", &constraints).unwrap(), "3.14");
        assert_eq!(validate_output("1,234", &constraints).unwrap(), "1234");
        assert!(validate_output("abc", &constraints).is_err());
    }

    #[test]
    fn test_validate_boolean() {
        let constraints = OutputConstraints {
            output_type: ColumnType::Boolean,
            validation_pattern: None,
            max_length: 10,
            trim_whitespace: true,
        };

        assert_eq!(validate_output("true", &constraints).unwrap(), "true");
        assert_eq!(validate_output("YES", &constraints).unwrap(), "true");
        assert_eq!(validate_output("no", &constraints).unwrap(), "false");
        assert!(validate_output("maybe", &constraints).is_err());
    }

    #[test]
    fn test_validate_enum() {
        let constraints = OutputConstraints {
            output_type: ColumnType::Enum {
                values: vec!["Tech".into(), "Finance".into(), "Healthcare".into()],
            },
            validation_pattern: None,
            max_length: 20,
            trim_whitespace: true,
        };

        assert_eq!(validate_output("Tech", &constraints).unwrap(), "Tech");
        assert_eq!(validate_output("finance", &constraints).unwrap(), "Finance");
        assert!(validate_output("Sports", &constraints).is_err());
    }

    #[test]
    fn test_validate_max_length() {
        let constraints = OutputConstraints {
            output_type: ColumnType::Text,
            validation_pattern: None,
            max_length: 10,
            trim_whitespace: true,
        };

        assert!(validate_output("short", &constraints).is_ok());
        assert!(validate_output("this is way too long for the limit", &constraints).is_err());
    }

    #[test]
    fn test_validate_regex() {
        let constraints = OutputConstraints {
            output_type: ColumnType::Text,
            validation_pattern: Some(r"^\d{4}-\d{2}-\d{2}$".to_string()),
            max_length: 20,
            trim_whitespace: true,
        };

        assert!(validate_output("2026-05-14", &constraints).is_ok());
        assert!(validate_output("05/14/2026", &constraints).is_err());
    }

    // ── Retry Logic Tests ────────────────────────────────────────────

    #[test]
    fn test_is_retryable() {
        assert!(is_retryable(&BatchError::Timeout(Duration::from_secs(30))));
        assert!(is_retryable(&BatchError::OllamaConnection("refused".to_string())));
        assert!(is_retryable(&BatchError::OllamaApi("500".to_string())));
        assert!(is_retryable(&BatchError::EmptyResponse));

        assert!(!is_retryable(&BatchError::Cancelled));
        assert!(!is_retryable(&BatchError::ParseError("bad json".to_string())));
        assert!(!is_retryable(&BatchError::DependencyNotMet {
            column: "a".to_string(),
            missing: "b".to_string(),
        }));
    }

    #[test]
    fn test_calculate_backoff_increases() {
        let config = RetryConfig {
            max_retries: 3,
            base_delay_ms: 100,
            max_delay_ms: 10000,
        };

        let b0 = calculate_backoff(&config, 0);
        let b1 = calculate_backoff(&config, 1);
        let b2 = calculate_backoff(&config, 2);

        // With jitter, exact values vary, but trend should increase
        // b1 should be roughly 2x b0, b2 roughly 4x b0
        assert!(b1 > b0 / 2, "Backoff should increase: b0={b0:?}, b1={b1:?}");
        assert!(b2 > b1 / 2, "Backoff should increase: b1={b1:?}, b2={b2:?}");
    }

    #[test]
    fn test_calculate_backoff_caps_at_max() {
        let config = RetryConfig {
            max_retries: 10,
            base_delay_ms: 100,
            max_delay_ms: 5000,
        };

        let b10 = calculate_backoff(&config, 10);
        // 100 * 2^10 = 102400, but capped at 5000 ± jitter
        assert!(b10 <= Duration::from_millis(6250), "Backoff should be capped (with jitter): {b10:?}");
    }

    // ── Rate Limiter Tests ───────────────────────────────────────────

    #[tokio::test]
    async fn test_rate_limiter_unlimited() {
        let mut limiter = RateLimiter::new(0.0);
        let start = Instant::now();
        for _ in 0..10 {
            limiter.acquire().await;
        }
        let elapsed = start.elapsed();
        assert!(elapsed < Duration::from_millis(50), "Unlimited limiter should be fast: {elapsed:?}");
    }

    #[tokio::test]
    async fn test_rate_limiter_paces() {
        // 20 RPS = 50ms intervals
        let mut limiter = RateLimiter::new(20.0);
        let start = Instant::now();
        for _ in 0..5 {
            limiter.acquire().await;
        }
        let elapsed = start.elapsed();
        // 4 intervals × 50ms = 200ms minimum (with some margin)
        assert!(
            elapsed >= Duration::from_millis(150),
            "Rate limiter should pace: elapsed={elapsed:?}"
        );
    }

    // ── Cost Tracker Tests ───────────────────────────────────────────

    #[test]
    fn test_cost_tracker_no_budget() {
        let mut tracker = CostTracker::new(None);
        tracker.record_tokens(100, 0.0);
        tracker.record_tokens(200, 0.0);
        assert!(!tracker.is_budget_exceeded());
        assert_eq!(tracker.totals(), (300, 0.0));
    }

    #[test]
    fn test_cost_tracker_budget_exceeded() {
        let mut tracker = CostTracker::new(Some(1.0));
        tracker.record_tokens(100, 0.6);
        assert!(!tracker.is_budget_exceeded());
        tracker.record_tokens(200, 0.5);
        assert!(tracker.is_budget_exceeded());
    }

    // ── Topological Sort Tests ───────────────────────────────────────

    #[test]
    fn test_topological_sort_no_deps() {
        let jobs = vec![
            CellJob {
                row: 0, column: "a".into(), prompt: "".into(), system_instructions: "".into(),
                max_tokens: 10, temperature: 0.0,
                output_constraints: test_constraints(),
                depends_on: vec![], rag_sources: vec![],
            },
            CellJob {
                row: 0, column: "b".into(), prompt: "".into(), system_instructions: "".into(),
                max_tokens: 10, temperature: 0.0,
                output_constraints: test_constraints(),
                depends_on: vec![], rag_sources: vec![],
            },
        ];

        let sorted = topological_sort_cells(&jobs, 0).unwrap();
        assert_eq!(sorted.len(), 2);
        assert!(sorted.iter().any(|j| j.column == "a"));
        assert!(sorted.iter().any(|j| j.column == "b"));
    }

    #[test]
    fn test_topological_sort_with_deps() {
        let jobs = vec![
            CellJob {
                row: 0, column: "summary".into(), prompt: "".into(), system_instructions: "".into(),
                max_tokens: 10, temperature: 0.0,
                output_constraints: test_constraints(),
                depends_on: vec!["category".into()], rag_sources: vec![],
            },
            CellJob {
                row: 0, column: "category".into(), prompt: "".into(), system_instructions: "".into(),
                max_tokens: 10, temperature: 0.0,
                output_constraints: test_constraints(),
                depends_on: vec![], rag_sources: vec![],
            },
        ];

        let sorted = topological_sort_cells(&jobs, 0).unwrap();
        // category must come before summary
        let cat_idx = sorted.iter().position(|j| j.column == "category").unwrap();
        let sum_idx = sorted.iter().position(|j| j.column == "summary").unwrap();
        assert!(cat_idx < sum_idx, "category must come before summary");
    }

    #[test]
    fn test_topological_sort_cyclic_dep() {
        let jobs = vec![
            CellJob {
                row: 0, column: "a".into(), prompt: "".into(), system_instructions: "".into(),
                max_tokens: 10, temperature: 0.0,
                output_constraints: test_constraints(),
                depends_on: vec!["b".into()], rag_sources: vec![],
            },
            CellJob {
                row: 0, column: "b".into(), prompt: "".into(), system_instructions: "".into(),
                max_tokens: 10, temperature: 0.0,
                output_constraints: test_constraints(),
                depends_on: vec!["a".into()], rag_sources: vec![],
            },
        ];

        let result = topological_sort_cells(&jobs, 0);
        assert!(result.is_err(), "Cyclic dependency should error");
    }

    // ── Helper ───────────────────────────────────────────────────────

    fn test_constraints() -> OutputConstraints {
        OutputConstraints {
            output_type: ColumnType::Text,
            validation_pattern: None,
            max_length: 500,
            trim_whitespace: true,
        }
    }
}
```

---

## 17. Module Organization

File structure for the batch executor module:

```
src/batch_executor/
├── mod.rs              # BatchExecutor struct + execute()
├── resolved_plan.rs    # ResolvedPlan, PlanRow, CellJob, ColumnType
├── progress.rs         # BatchProgress, BatchSummary, CellResult
├── error.rs            # BatchError enum
├── ollama_client.rs    # OllamaClient (v1 API calls)
├── prompt.rs           # assemble_cell_prompt, validate_output
├── retry.rs            # RetryConfig, retry_with_backoff, is_retryable
├── rate_limiter.rs     # RateLimiter
├── cost.rs             # CostTracker
├── persistence.rs      # persist_batch_results
├── plan_resolver.rs    # resolve_plan (SchemaResolverOutput → ResolvedPlan)
└── tests.rs            # Unit tests
```

---

## 18. Cargo.toml Dependencies

```toml
[dependencies]
tokio = { version = "1", features = ["full"] }
tokio-util = { version = "0.7", features = ["codec"] }
reqwest = { version = "0.12", features = ["json", "stream"] }
serde = { version = "1", features = ["derive"] }
serde_json = "1"
thiserror = "2"
chrono = { version = "0.4", features = ["serde"] }
regex = "1"
sqlx = { version = "0.8", features = ["runtime-tokio", "sqlite", "chrono"] }
tauri = "2"
uuid = { version = "1", features = ["v4", "serde"] }
log = "0.4"
futures = "0.3"
```

---

## 19. Frontend Integration — React Hook

```typescript
// src/hooks/useBatchGeneration.ts

import { useState, useCallback, useEffect } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { ResolvedPlan } from '../types/batch-executor';
import { BatchSummary } from '../types/batch-progress';

interface UseBatchGenerationReturn {
  taskId: string | null;
  isRunning: boolean;
  progress: number;
  summary: BatchSummary | null;
  startBatch: (plan: ResolvedPlan) => Promise<void>;
  cancelBatch: () => Promise<void>;
}

export function useBatchGeneration(): UseBatchGenerationReturn {
  const [taskId, setTaskId] = useState<string | null>(null);
  const [isRunning, setIsRunning] = useState(false);
  const [progress, setProgress] = useState(0);
  const [summary, setSummary] = useState<BatchSummary | null>(null);

  const startBatch = useCallback(async (plan: ResolvedPlan) => {
    const id = await invoke<string>('start_batch_generation', { plan });
    setTaskId(id);
    setIsRunning(true);
    setSummary(null);
    setProgress(0);
  }, []);

  const cancelBatch = useCallback(async () => {
    if (!taskId) return;
    await invoke('cancel_batch_generation', { taskId });
  }, [taskId]);

  // Listen for batch progress events
  useEffect(() => {
    if (!taskId) return;

    const unsubs: Array<() => void> = [];

    listen('hagrid:batch-progress', (event) => {
      const payload = event.payload as any;
      if (payload.taskId === taskId) {
        const pct = Math.round((payload.rowsCompleted / payload.totalRows) * 100);
        setProgress(pct);
      }
    }).then((unsub) => unsubs.push(unsub));

    listen('hagrid:cell-updated', (event) => {
      const payload = event.payload as any;
      // Trigger TanStack Table cell re-render via store
      // store.updateCell(payload.row, payload.column, { status: 'generated' });
    }).then((unsub) => unsubs.push(unsub));

    listen('hagrid:cell-error', (event) => {
      const payload = event.payload as any;
      // store.updateCell(payload.row, payload.column, { status: 'error', error: payload.error });
    }).then((unsub) => unsubs.push(unsub));

    listen('hagrid:batch-complete', (event) => {
      const payload = event.payload as any;
      if (payload.taskId === taskId) {
        setSummary(payload.summary);
        setIsRunning(false);
        setProgress(100);
      }
    }).then((unsub) => unsubs.push(unsub));

    listen('hagrid:batch-cancelled', (event) => {
      const payload = event.payload as any;
      if (payload.taskId === taskId) {
        setIsRunning(false);
      }
    }).then((unsub) => unsubs.push(unsub));

    return () => {
      unsubs.forEach((unsub) => unsub());
    };
  }, [taskId]);

  return { taskId, isRunning, progress, summary, startBatch, cancelBatch };
}
```

---

## 20. Key Design Decisions

| Decision | Rationale |
|----------|-----------|
| **Gemma 3 12B via Ollama** | Zero per-call cost, fits on 8GB GPU, good structured output |
| **4 concurrent workers** | Conservative for local GPU — prevents OOM on Gemma 3 12B |
| **2 RPS rate limit** | Gemma 3 12B at Q4_K_M takes ~2-5s per call; pacing prevents queue backup |
| **3 retries with backoff** | Local inference rarely fails, but handles OOM/load spikes |
| **Sequential cells within row** | Required for dependency resolution (e.g., category → summary) |
| **Parallel rows across rows** | Independent rows can process simultaneously |
| **Batch-size libSQL flush** | Transaction-per-batch balances durability with write performance |
| **CancellationToken** | Clean user-initiated cancellation — aborts pending, completes in-flight |
| **Cost = $0 for Ollama** | Local inference has no API cost; tracker counts tokens for monitoring |
| **Budget enforcement** | Still enforced (future: if cloud provider fallback is added) |

---

## 21. Performance Characteristics

```
Single call latency (Gemma 3 12B Q4_K_M):
  CPU (M1/M2):  3-8 seconds per call (256 tokens output)
  GPU (RTX 3060): 1-3 seconds per call (256 tokens output)

Throughput with 4 workers, 2 RPS:
  ~2 cells/second sustained
  100 rows × 3 columns = 300 cells → ~2.5 minutes

Scaling:
  8 workers + faster GPU → ~4 cells/sec → ~1.25 minutes for 300 cells
  Batch size of 25 rows → 25 transactions for 100 rows
```

---

## 22. Checklist

- [ ] Create `src/batch_executor/` module structure
- [ ] Implement `BatchExecutor` struct with `execute()` method
- [ ] Implement `OllamaClient` with OpenAI-compatible v1 endpoint
- [ ] Implement prompt assembly with template interpolation + RAG + deps
- [ ] Implement output validation (type, regex, length)
- [ ] Implement retry logic with exponential backoff + jitter
- [ ] Implement rate limiter (shared across workers)
- [ ] Implement cost tracker with budget enforcement
- [ ] Implement libSQL persistence per batch chunk
- [ ] Implement plan resolver (SchemaResolverOutput → ResolvedPlan)
- [ ] Implement topological sort for dependency ordering
- [ ] Wire up Tauri commands (`start_batch_generation`, `cancel_batch_generation`)
- [ ] Implement frontend React hook `useBatchGeneration`
- [ ] Add TypeScript types for progress events
- [ ] Add unit tests for prompt, validation, retry, rate limiter, topological sort
- [ ] Configure Gemma 3 12B auto-pull in Ollama setup flow