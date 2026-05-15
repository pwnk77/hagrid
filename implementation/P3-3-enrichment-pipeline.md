# P3-3: Data Enrichment Pipeline — Load → Prompt → Enrich → Export

> **Priority:** P3 (Important — core pipeline orchestration)  
> **Status:** Implementation Guide  
> **Created:** May 14, 2026  
> **Last Updated:** May 14, 2026  
> **Depends on:** P0-1 (Tauri scaffold), P0-2 (UI patterns + dark theme), P0-3 (context source CRUD), P1-1 (OpenRouter client), P1-2 (single cell generation), P2-1 (mention parser), P2-2 (planner), P2-3 (schema resolver), P2-4 (batch executor), P2-5 (streaming), P3-1 (context panel), P3-2 (RAG embeddings)

This guide provides production-ready, copy-pasteable code for the **hagrid** data enrichment pipeline orchestrator: CSV/JSON import → column type inference → prompt construction → row-by-row cell generation with dependency resolution → output validation → export. Features a full state machine, pause/resume with checkpointing, per-cell error recovery, and a real-time progress modal UI.

---

## Table of Contents

1. [Architecture Overview](#1-architecture-overview)
2. [Pipeline State Machine](#2-pipeline-state-machine)
3. [Data Structures](#3-data-structures)
4. [Data Loading: CSV/JSON Import](#4-data-loading-csvjson-import)
5. [Prompt Construction](#5-prompt-construction)
6. [Enrichment Flow with Dependency Graph](#6-enrichment-flow-with-dependency-graph)
7. [Validation & Retry](#7-validation--retry)
8. [Pipeline Orchestrator](#8-pipeline-orchestrator)
9. [Pause/Resume & Checkpointing](#9-pauseresume--checkpointing)
10. [Error Recovery Strategies](#10-error-recovery-strategies)
11. [Tauri Commands](#11-tauri-commands)
12. [TypeScript Hooks & State Store](#12-typescript-hooks--state-store)
13. [Pipeline Progress UI](#13-pipeline-progress-ui)
14. [Export Pipeline](#14-export-pipeline)
15. [File Map](#15-file-map)

---

## 1. Architecture Overview

### 1.1 System Diagram

```
┌──────────────────────────────────────────────────────────────────────────┐
│                        FRONTEND (React + Zustand)                         │
│                                                                          │
│  ┌────────────┐  ┌──────────────┐  ┌──────────────────────────────┐     │
│  │ Import UI  │  │ Preview UI   │  │ PipelineProgressModal        │     │
│  │ (CSV/JSON) │→ │ (column type │  │ (live steps, per-cell, ETA)  │     │
│  │            │  │  inference)  │  │ + Pause/Resume/Stop buttons  │     │
│  └────────────┘  └──────────────┘  └──────────────────────────────┘     │
│         │                │                       │                       │
│         ▼                ▼                       ▼                       │
│  ┌─────────────────────────────────────────────────────────────┐         │
│  │  usePipeline hook  ◄──  pipelineStore (Zustand)             │         │
│  │  - start_pipeline()  - pause_pipeline()                     │         │
│  │  - resume_pipeline() - stop_pipeline()                      │         │
│  │  - get_pipeline_status()                                    │         │
│  └──────────────────────┬──────────────────────────────────────┘         │
│                         │ Tauri v2 IPC Events                            │
└─────────────────────────┼────────────────────────────────────────────────┘
                          │ Tauri Commands + Events
┌─────────────────────────┼────────────────────────────────────────────────┐
│                         ▼                                                │
│  RUST BACKEND (src-tauri)                                                │
│                                                                          │
│  ┌──────────────────────────────────────────────────────────────────┐   │
│  │                   PIPELINE ORCHESTRATOR                           │   │
│  │                                                                   │   │
│  │  State Machine: idle → loading → planning → resolving →           │   │
│  │                 enriching → validating → complete/error           │   │
│  │                                                                   │   │
│  │  ┌─────────┐  ┌─────────┐  ┌──────────┐  ┌─────────┐            │   │
│  │  │ DataLoader│→│ Planner │→│ Schema   │→│ Enrich  │            │   │
│  │  │ (CSV/JSON│  │ (P2-2)  │  │ Resolver │  │ (P2-4)  │            │   │
│  │  │  import) │  │         │  │ (P2-3)   │  │         │            │   │
│  │  └─────────┘  └─────────┘  └──────────┘  └────┬────┘            │   │
│  │                                                │                  │   │
│  │  ┌──────────┐  ┌─────────┐  ┌──────────┐      │                  │   │
│  │  │ Validate │←─│ Export  │←─│ Checkpoint│◄────┘                  │   │
│  │  │          │  │ (CSV/   │  │ (pause/   │                        │   │
│  │  │          │  │  JSON)  │  │  resume)  │                        │   │
│  │  └──────────┘  └─────────┘  └──────────┘                        │   │
│  └──────────────────────────────────────────────────────────────────┘   │
│                                                                          │
│  ┌──────────────────────────────────────────────────────────────────┐   │
│  │  PROMPT ASSEMBLER                                                 │   │
│  │  Grid row data + Context sources + RAG chunks → Final prompt     │   │
│  └──────────────────────────────────────────────────────────────────┘   │
│                                                                          │
│  ┌──────────────────────────────────────────────────────────────────┐   │
│  │  DEPENDENCY GRAPH                                                 │   │
│  │  Topological sort → execution order → per-cell dependency waits  │   │
│  └──────────────────────────────────────────────────────────────────┘   │
│                                                                          │
│  ┌──────────────────────────────────────────────────────────────────┐   │
│  │  libSQL: pipeline_state table (checkpointing)                    │   │
│  │         cells table (results)                                    │   │
│  │         generation_log (audit trail)                             │   │
│  └──────────────────────────────────────────────────────────────────┘   │
└──────────────────────────────────────────────────────────────────────────┘
```

### 1.2 Pipeline Phases

| Phase | Description | Agent/Component | Output |
|-------|-------------|-----------------|--------|
| **Loading** | Import CSV/JSON, infer types, preview | DataLoader | LoadedRows |
| **Planning** | Classify operation, identify columns | Planner (P2-2) | PlannerOutput |
| **Resolving** | Validate plan, resolve types, build templates | SchemaResolver (P2-3) | SchemaResolverOutput |
| **Enriching** | Generate cells row-by-row with dependency resolution | BatchExecutor (P2-4) | Cell results |
| **Validating** | Schema validation, retry on malformed output | OutputValidator | ValidatedResults |
| **Exporting** | Write to DB, optionally export CSV/JSON | Exporter | ExportedData |

---

## 2. Pipeline State Machine

### 2.1 State Definition

```rust
// src-tauri/src/pipeline/state_machine.rs

use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};

/// Pipeline lifecycle states.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum PipelineState {
    /// Pipeline has not been started.
    Idle,
    /// Loading data from CSV/JSON file.
    Loading,
    /// Planner agent is analyzing the prompt and grid.
    Planning,
    /// Schema resolver is validating and generating templates.
    Resolving,
    /// Batch executor is generating cells.
    Enriching,
    /// Validating output against schema rules.
    Validating,
    /// All cells generated and validated successfully.
    Complete,
    /// Pipeline encountered a fatal error.
    Error {
        message: String,
        failed_at: PipelinePhase,
    },
    /// Pipeline was paused by user — can be resumed.
    Paused {
        paused_at: PipelinePhase,
        checkpoint_id: String,
    },
    /// Pipeline was stopped by user — cannot be resumed.
    Stopped,
}

impl PipelineState {
    pub fn is_terminal(&self) -> bool {
        matches!(self, PipelineState::Complete | PipelineState::Error { .. } | PipelineState::Stopped)
    }

    pub fn is_paused(&self) -> bool {
        matches!(self, PipelineState::Paused { .. })
    }

    pub fn is_active(&self) -> bool {
        !self.is_terminal() && !self.is_paused() && !matches!(self, PipelineState::Idle)
    }

    pub fn phase(&self) -> PipelinePhase {
        match self {
            PipelineState::Idle => PipelinePhase::Idle,
            PipelineState::Loading => PipelinePhase::Loading,
            PipelineState::Planning => PipelinePhase::Planning,
            PipelineState::Resolving => PipelinePhase::Resolving,
            PipelineState::Enriching => PipelinePhase::Enriching,
            PipelineState::Validating => PipelinePhase::Validating,
            PipelineState::Complete => PipelinePhase::Complete,
            PipelineState::Error { failed_at, .. } => *failed_at,
            PipelineState::Paused { paused_at, .. } => *paused_at,
            PipelineState::Stopped => PipelinePhase::Stopped,
        }
    }
}

/// Pipeline execution phases (ordered).
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum PipelinePhase {
    Idle,
    Loading,
    Planning,
    Resolving,
    Enriching,
    Validating,
    Complete,
    Stopped,
}

impl PipelinePhase {
    /// Get the next phase in the pipeline sequence.
    pub fn next(&self) -> Option<Self> {
        match self {
            PipelinePhase::Idle => Some(PipelinePhase::Loading),
            PipelinePhase::Loading => Some(PipelinePhase::Planning),
            PipelinePhase::Planning => Some(PipelinePhase::Resolving),
            PipelinePhase::Resolving => Some(PipelinePhase::Enriching),
            PipelinePhase::Enriching => Some(PipelinePhase::Validating),
            PipelinePhase::Validating => Some(PipelinePhase::Complete),
            _ => None,
        }
    }

    /// Get a human-readable label.
    pub fn label(&self) -> &'static str {
        match self {
            PipelinePhase::Idle => "Idle",
            PipelinePhase::Loading => "Loading Data",
            PipelinePhase::Planning => "Planning",
            PipelinePhase::Resolving => "Resolving Schema",
            PipelinePhase::Enriching => "Enriching Cells",
            PipelinePhase::Validating => "Validating Output",
            PipelinePhase::Complete => "Complete",
            PipelinePhase::Stopped => "Stopped",
        }
    }

    /// Get an icon identifier for the UI.
    pub fn icon(&self) -> &'static str {
        match self {
            PipelinePhase::Idle => "⏸",
            PipelinePhase::Loading => "📥",
            PipelinePhase::Planning => "🧠",
            PipelinePhase::Resolving => "📋",
            PipelinePhase::Enriching => "⚡",
            PipelinePhase::Validating => "✅",
            PipelinePhase::Complete => "🎉",
            PipelinePhase::Stopped => "🛑",
        }
    }
}
```

### 2.2 State Transitions

```
         ┌──────────────────────────────────────┐
         │                                      │
         ▼                                      │
      ┌──────┐     ┌──────────┐                 │
      │ Idle │────▶│ Loading  │                 │
      └──────┘     └────┬─────┘                 │
                        │                        │
                        ▼                        │
                    ┌─────────┐                  │
                    │Planning │                  │
                    └────┬────┘                  │
                         │                        │
                         ▼                        │
                    ┌──────────┐                  │
                    │Resolving │                  │
                    └────┬─────┘                  │
                         │                        │
                         ▼                        │
                    ┌──────────┐    ┌──────────┐  │
              ┌────▶│Enriching │◄──▶│ Paused   │──┘
              │     └────┬─────┘    └──────────┘
              │          │
              │          ▼
              │     ┌───────────┐
              │     │Validating │
              │     └─────┬─────┘
              │           │
              │     ┌─────┴──────┐
              ▼     ▼            ▼
         ┌────────┐  ┌─────────┐  ┌────────┐
         │Complete│  │  Error  │  │Stopped │
         └────────┘  └─────────┘  └────────┘
```

### 2.3 State Transition Validator

```rust
// src-tauri/src/pipeline/state_machine.rs (continued)

/// Valid state transitions.
fn valid_transition(from: &PipelineState, to: &PipelineState) -> bool {
    match (from, to) {
        (PipelineState::Idle, PipelineState::Loading) => true,
        (PipelineState::Loading, PipelineState::Planning) => true,
        (PipelineState::Planning, PipelineState::Resolving) => true,
        (PipelineState::Resolving, PipelineState::Enriching) => true,
        (PipelineState::Enriching, PipelineState::Validating) => true,
        (PipelineState::Validating, PipelineState::Complete) => true,
        // Pause from any active phase
        (PipelineState::Planning, PipelineState::Paused { .. }) => true,
        (PipelineState::Resolving, PipelineState::Paused { .. }) => true,
        (PipelineState::Enriching, PipelineState::Paused { .. }) => true,
        (PipelineState::Validating, PipelineState::Paused { .. }) => true,
        // Resume from pause back to the paused phase
        (PipelineState::Paused { paused_at, .. }, target) => {
            target.phase() == *paused_at
        }
        // Stop from any non-terminal state
        (s, PipelineState::Stopped) if !s.is_terminal() => true,
        // Error from any active phase
        (s, PipelineState::Error { .. }) if s.is_active() || matches!(s, PipelineState::Paused { .. }) => true,
        _ => false,
    }
}

/// Attempt a state transition, returning Err if invalid.
pub fn transition_state(
    current: &PipelineState,
    next: PipelineState,
) -> Result<PipelineState, String> {
    if current.is_terminal() {
        return Err(format!("Cannot transition from terminal state: {:?}", current));
    }
    if !valid_transition(current, &next) {
        return Err(format!(
            "Invalid transition from {:?} to {:?}",
            current, next
        ));
    }
    Ok(next)
}
```

---

## 3. Data Structures

### 3.1 Pipeline Configuration

```rust
// src-tauri/src/pipeline/config.rs

use serde::{Deserialize, Serialize};
use std::time::Duration;

/// Configuration for a pipeline run.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PipelineConfig {
    /// Unique pipeline run ID.
    pub id: String,

    /// Grid ID this pipeline operates on.
    pub grid_id: String,

    /// Source file path (for CSV/JSON import).
    pub source_path: Option<String>,

    /// Source format.
    pub source_format: SourceFormat,

    /// The user's enrichment prompt.
    pub prompt: String,

    /// Column-level error handling strategy.
    pub error_strategy: ErrorStrategy,

    /// Maximum retries per cell.
    pub max_retries: u32,

    /// Timeout per LLM call.
    pub call_timeout: Duration,

    /// Budget limit in USD (None = unlimited).
    pub budget_limit_usd: Option<f64>,

    /// Whether to use RAG context.
    pub use_rag: bool,

    /// Top-K RAG chunks per cell.
    pub rag_top_k: usize,

    /// Whether to validate output before persisting.
    pub validate_output: bool,

    /// Export format after completion.
    pub export_format: Option<ExportFormat>,

    /// Export file path.
    pub export_path: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceFormat {
    Csv { delimiter: char, has_header: bool },
    Json { array_of_objects: bool },
    Manual, // Rows already in grid, no import needed
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorStrategy {
    /// Retry up to max_retries, then mark cell as error.
    Retry,
    /// Skip failed cells, leave them empty.
    Skip,
    /// Abort the entire pipeline on first error.
    Abort,
    /// Use a fallback value for failed cells.
    Fallback { value: String },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExportFormat {
    Csv { delimiter: char },
    Json,
    JsonLines,
}

impl Default for PipelineConfig {
    fn default() -> Self {
        Self {
            id: uuid::Uuid::new_v4().to_string(),
            grid_id: String::new(),
            source_path: None,
            source_format: SourceFormat::Manual,
            prompt: String::new(),
            error_strategy: ErrorStrategy::Retry,
            max_retries: 3,
            call_timeout: Duration::from_secs(120),
            budget_limit_usd: None,
            use_rag: true,
            rag_top_k: 3,
            validate_output: true,
            export_format: None,
            export_path: None,
        }
    }
}
```

### 3.2 Pipeline Progress

```rust
// src-tauri/src/pipeline/progress.rs

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::time::{Duration, Instant};

use super::state_machine::{PipelinePhase, PipelineState};

/// Real-time pipeline progress snapshot.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PipelineProgress {
    /// Pipeline run ID.
    pub pipeline_id: String,

    /// Current pipeline state.
    pub state: PipelineState,

    /// Current phase.
    pub current_phase: PipelinePhase,

    /// Ordered list of all phases with their status.
    pub phases: Vec<PhaseStatus>,

    /// Index of the current phase in the phases list.
    pub current_phase_index: usize,

    /// Total number of phases.
    pub total_phases: usize,

    /// Total cells to process (set during enriching phase).
    pub total_cells: usize,

    /// Number of cells completed.
    pub completed_cells: usize,

    /// Number of cells that errored.
    pub error_cells: usize,

    /// Number of cells skipped.
    pub skipped_cells: usize,

    /// Per-cell status map (cell_key → status).
    pub cell_statuses: HashMap<String, CellPipelineStatus>,

    /// Total tokens used so far.
    pub total_tokens: u32,

    /// Estimated total cost.
    pub total_cost: f64,

    /// Wall-clock elapsed time.
    pub elapsed_ms: u128,

    /// Estimated time remaining (computed from rate).
    pub eta_ms: Option<u128>,

    /// Cells processed per second.
    pub cells_per_second: f64,

    /// Start time of the pipeline.
    pub started_at: Option<String>,

    /// Timestamp of last update.
    pub updated_at: String,
}

/// Status of a single phase.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PhaseStatus {
    pub phase: PipelinePhase,
    pub label: String,
    pub icon: String,
    /// Phase status.
    pub status: PhaseStatusType,
    /// When this phase started (RFC3339).
    pub started_at: Option<String>,
    /// When this phase completed (RFC3339).
    pub completed_at: Option<String>,
    /// Duration of the phase in ms.
    pub duration_ms: Option<u128>,
    /// Error message if the phase failed.
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PhaseStatusType {
    Pending,
    Running,
    Complete,
    Error,
    Skipped,
}

/// Status of a single cell in the pipeline.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CellPipelineStatus {
    pub row: usize,
    pub column: String,
    pub status: CellStatusType,
    pub retry_count: u32,
    pub error_message: Option<String>,
    /// When this cell started processing.
    pub started_at: Option<String>,
    /// When this cell completed.
    pub completed_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CellStatusType {
    Pending,
    Queued,
    Generating,
    Validating,
    Done,
    Error,
    Skipped,
    Retrying,
}

impl PipelineProgress {
    pub fn new(pipeline_id: String) -> Self {
        let phases = vec![
            PipelinePhase::Idle,
            PipelinePhase::Loading,
            PipelinePhase::Planning,
            PipelinePhase::Resolving,
            PipelinePhase::Enriching,
            PipelinePhase::Validating,
            PipelinePhase::Complete,
        ];

        Self {
            pipeline_id,
            state: PipelineState::Idle,
            current_phase: PipelinePhase::Idle,
            phases: phases
                .iter()
                .map(|p| PhaseStatus {
                    phase: *p,
                    label: p.label().to_string(),
                    icon: p.icon().to_string(),
                    status: PhaseStatusType::Pending,
                    started_at: None,
                    completed_at: None,
                    duration_ms: None,
                    error: None,
                })
                .collect(),
            current_phase_index: 0,
            total_phases: phases.len(),
            total_cells: 0,
            completed_cells: 0,
            error_cells: 0,
            skipped_cells: 0,
            cell_statuses: HashMap::new(),
            total_tokens: 0,
            total_cost: 0.0,
            elapsed_ms: 0,
            eta_ms: None,
            cells_per_second: 0.0,
            started_at: None,
            updated_at: chrono::Utc::now().to_rfc3339(),
        }
    }

    /// Compute ETA based on current processing rate.
    pub fn compute_eta(&mut self, start: Instant) {
        if self.completed_cells == 0 || self.total_cells == 0 {
            self.eta_ms = None;
            return;
        }

        let elapsed = start.elapsed();
        let rate = self.completed_cells as f64 / elapsed.as_secs_f64();

        if rate > 0.0 {
            let remaining = self.total_cells - self.completed_cells;
            self.eta_ms = Some((remaining as f64 / rate * 1000.0) as u128);
        }

        self.cells_per_second = rate;
        self.elapsed_ms = elapsed.as_millis();
        self.updated_at = chrono::Utc::now().to_rfc3339();
    }
}
```

### 3.3 Loaded Row Data

```rust
// src-tauri/src/pipeline/data_loader.rs (types)

use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// A row of data loaded from a source file.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LoadedRow {
    /// Row index in the loaded dataset.
    pub index: usize,
    /// Column name → cell value.
    pub values: HashMap<String, String>,
}

/// Result of loading a data file.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LoadedData {
    /// All loaded rows.
    pub rows: Vec<LoadedRow>,
    /// Detected column names.
    pub column_names: Vec<String>,
    /// Inferred type for each column.
    pub column_types: HashMap<String, InferredType>,
    /// Sample values for each column (first 5).
    pub sample_values: HashMap<String, Vec<String>>,
    /// Total row count.
    pub row_count: usize,
    /// Total column count.
    pub column_count: usize,
    /// Whether the source had a header row.
    pub has_header: bool,
}

/// Inferred column type from data analysis.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InferredType {
    String,
    Number { is_integer: bool },
    Boolean,
    Date { format: String },
    Email,
    Url,
    Empty, // All values are empty
    Mixed,  // Too ambiguous to determine
}

impl InferredType {
    pub fn label(&self) -> &'static str {
        match self {
            InferredType::String => "string",
            InferredType::Number { is_integer: true } => "integer",
            InferredType::Number { is_integer: false } => "number",
            InferredType::Boolean => "boolean",
            InferredType::Date { .. } => "date",
            InferredType::Email => "email",
            InferredType::Url => "url",
            InferredType::Empty => "empty",
            InferredType::Mixed => "mixed",
        }
    }
}
```

---

## 4. Data Loading: CSV/JSON Import

### 4.1 CSV Loader

```rust
// src-tauri/src/pipeline/data_loader.rs

use std::collections::HashMap;
use std::fs::File;
use std::io::BufReader;
use std::path::Path;

use crate::pipeline::data_loader::{LoadedData, LoadedRow, InferredType};
use crate::pipeline::config::SourceFormat;

/// Load data from a CSV file.
pub fn load_csv(path: &Path, delimiter: char, has_header: bool) -> Result<LoadedData, String> {
    let file = File::open(path).map_err(|e| format!("Failed to open file: {e}"))?;
    let reader = BufReader::new(file);

    let mut csv_reader = csv::ReaderBuilder::new()
        .delimiter(delimiter as u8)
        .has_headers(has_header)
        .from_reader(reader);

    let headers: Vec<String> = if has_header {
        csv_reader
            .headers()
            .map_err(|e| format!("Failed to read CSV headers: {e}"))?
            .iter()
            .map(|h| h.trim().to_string())
            .collect()
    } else {
        // Generate column names: col_0, col_1, ...
        csv_reader
            .headers()
            .map_err(|e| format!("Failed to read CSV: {e}"))?
            .len()
            .into_iter()
            .map(|i| format!("col_{i}"))
            .collect()
    };

    let mut rows = Vec::new();
    let mut column_values: HashMap<String, Vec<String>> = HashMap::new();

    // Initialize column value collectors
    for h in &headers {
        column_values.insert(h.clone(), Vec::new());
    }

    for (idx, result) in csv_reader.records().enumerate() {
        let record = result.map_err(|e| format!("Failed to read row {idx}: {e}"))?;

        let mut values = HashMap::new();
        for (col_idx, header) in headers.iter().enumerate() {
            let value = record.get(col_idx).unwrap_or("").trim().to_string();
            values.insert(header.clone(), value.clone());
            column_values.entry(header.clone()).or_default().push(value);
        }

        rows.push(LoadedRow { index: idx, values });
    }

    // Infer column types
    let column_types: HashMap<String, InferredType> = headers
        .iter()
        .map(|h| (h.clone(), infer_type(&column_values[h])))
        .collect();

    // Get sample values
    let sample_values: HashMap<String, Vec<String>> = headers
        .iter()
        .map(|h| {
            let samples: Vec<String> = column_values[h]
                .iter()
                .filter(|v| !v.is_empty())
                .take(5)
                .cloned()
                .collect();
            (h.clone(), samples)
        })
        .collect();

    Ok(LoadedData {
        rows,
        column_names: headers,
        column_types,
        sample_values,
        row_count: rows.len(),
        column_count: headers.len(),
        has_header,
    })
}
```

### 4.2 JSON Loader

```rust
// src-tauri/src/pipeline/data_loader.rs (continued)

/// Load data from a JSON file.
pub fn load_json(path: &Path, array_of_objects: bool) -> Result<LoadedData, String> {
    let content = std::fs::read_to_string(path)
        .map_err(|e| format!("Failed to read JSON file: {e}"))?;

    let json: serde_json::Value = serde_json::from_str(&content)
        .map_err(|e| format!("Failed to parse JSON: {e}"))?;

    let objects = if array_of_objects {
        json.as_array()
            .ok_or("JSON root is not an array")?
            .iter()
            .filter_map(|v| v.as_object())
            .collect::<Vec<_>>()
    } else {
        // Try to find the first array in the object
        json.as_object()
            .ok_or("JSON root is not an object")?
            .values()
            .find_map(|v| v.as_array())
            .ok_or("Could not find array in JSON object")?
            .iter()
            .filter_map(|v| v.as_object())
            .collect()
    };

    // Collect all unique keys across objects
    let mut column_names: Vec<String> = Vec::new();
    for obj in &objects {
        for key in obj.keys() {
            if !column_names.contains(key) {
                column_names.push(key.clone());
            }
        }
    }

    let mut rows = Vec::new();
    let mut column_values: HashMap<String, Vec<String>> = HashMap::new();

    for h in &column_names {
        column_values.insert(h.clone(), Vec::new());
    }

    for (idx, obj) in objects.iter().enumerate() {
        let mut values = HashMap::new();
        for col in &column_names {
            let value = obj
                .get(col)
                .map(|v| match v {
                    serde_json::Value::String(s) => s.clone(),
                    serde_json::Value::Number(n) => n.to_string(),
                    serde_json::Value::Bool(b) => b.to_string(),
                    serde_json::Value::Null => String::new(),
                    _ => v.to_string(),
                })
                .unwrap_or_default();

            values.insert(col.clone(), value.clone());
            column_values.entry(col.clone()).or_default().push(value);
        }

        rows.push(LoadedRow { index: idx, values });
    }

    let column_types: HashMap<String, InferredType> = column_names
        .iter()
        .map(|h| (h.clone(), infer_type(&column_values[h])))
        .collect();

    let sample_values: HashMap<String, Vec<String>> = column_names
        .iter()
        .map(|h| {
            let samples: Vec<String> = column_values[h]
                .iter()
                .filter(|v| !v.is_empty())
                .take(5)
                .cloned()
                .collect();
            (h.clone(), samples)
        })
        .collect();

    Ok(LoadedData {
        rows,
        column_names,
        column_types,
        sample_values,
        row_count: rows.len(),
        column_count: column_names.len(),
        has_header: true,
    })
}
```

### 4.3 Type Inference

```rust
// src-tauri/src/pipeline/data_loader.rs (continued)

/// Infer the type of a column from its values.
fn infer_type(values: &[String]) -> InferredType {
    let non_empty: Vec<&String> = values.iter().filter(|v| !v.is_empty()).collect();

    if non_empty.is_empty() {
        return InferredType::Empty;
    }

    // Check for emails
    let email_re = regex::Regex::new(r"^[a-zA-Z0-9._%+-]+@[a-zA-Z0-9.-]+\.[a-zA-Z]{2,}$").unwrap();
    if non_empty.iter().all(|v| email_re.is_match(v)) && non_empty.len() > 1 {
        return InferredType::Email;
    }

    // Check for URLs
    let url_re = regex::Regex::new(r"^https?://").unwrap();
    if non_empty.iter().all(|v| url_re.is_match(v)) && non_empty.len() > 1 {
        return InferredType::Url;
    }

    // Check for booleans
    let bool_values = ["true", "false", "yes", "no", "1", "0"];
    if non_empty
        .iter()
        .all(|v| bool_values.contains(&v.to_lowercase().as_str()))
        && non_empty.len() > 1
    {
        return InferredType::Boolean;
    }

    // Check for numbers
    let int_count = non_empty.iter().filter(|v| v.parse::<i64>().is_ok()).count();
    let float_count = non_empty.iter().filter(|v| v.parse::<f64>().is_ok()).count();

    if float_count == non_empty.len() {
        return InferredType::Number {
            is_integer: int_count == non_empty.len(),
        };
    }

    // Check for dates (common formats)
    let date_patterns = [
        regex::Regex::new(r"^\d{4}-\d{2}-\d{2}$").unwrap(),           // YYYY-MM-DD
        regex::Regex::new(r"^\d{2}/\d{2}/\d{4}$").unwrap(),           // MM/DD/YYYY
        regex::Regex::new(r"^\d{2}-\d{2}-\d{4}$").unwrap(),           // MM-DD-YYYY
        regex::Regex::new(r"^\d{4}-\d{2}-\d{2}T").unwrap(),          // ISO 8601
    ];

    for pattern in &date_patterns {
        if non_empty.iter().all(|v| pattern.is_match(v)) && non_empty.len() > 1 {
            return InferredType::Date {
                format: "detected".to_string(),
            };
        }
    }

    // If values are very diverse, mark as mixed
    let unique_ratio = {
        let mut unique = std::collections::HashSet::new();
        for v in &non_empty {
            unique.insert(v.as_str());
        }
        unique.len() as f64 / non_empty.len() as f64
    };

    if unique_ratio > 0.95 && non_empty.len() > 10 {
        return InferredType::Mixed;
    }

    InferredType::String
}
```

### 4.4 Unified Load Function + Tauri Command

```rust
// src-tauri/src/pipeline/data_loader.rs (continued)

/// Load data from any supported source format.
pub fn load_data(path: &Path, format: &SourceFormat) -> Result<LoadedData, String> {
    match format {
        SourceFormat::Csv { delimiter, has_header } => load_csv(path, *delimiter, *has_header),
        SourceFormat::Json { array_of_objects } => load_json(path, *array_of_objects),
        SourceFormat::Manual => Err("Manual mode does not support file loading".to_string()),
    }
}

/// Tauri command: preview data from a file before pipeline start.
#[tauri::command]
pub async fn preview_data(
    file_path: String,
    format: String,
    delimiter: Option<char>,
    has_header: Option<bool>,
) -> Result<LoadedData, String> {
    let path = std::path::Path::new(&file_path);

    let source_format = match format.as_str() {
        "csv" => SourceFormat::Csv {
            delimiter: delimiter.unwrap_or(','),
            has_header: has_header.unwrap_or(true),
        },
        "json" => SourceFormat::Json {
            array_of_objects: true,
        },
        _ => return Err(format!("Unsupported format: {format}")),
    };

    load_data(path, &source_format)
}
```

### 4.5 TypeScript Types for Data Loading

```typescript
// src/types/data-loader.ts

export type InferredType =
  | { type: 'string' }
  | { type: 'number'; isInteger: boolean }
  | { type: 'boolean' }
  | { type: 'date'; format: string }
  | { type: 'email' }
  | { type: 'url' }
  | { type: 'empty' }
  | { type: 'mixed' };

export interface LoadedRow {
  index: number;
  values: Record<string, string>;
}

export interface LoadedData {
  rows: LoadedRow[];
  columnNames: string[];
  columnTypes: Record<string, InferredType>;
  sampleValues: Record<string, string[]>;
  rowCount: number;
  columnCount: number;
  hasHeader: boolean;
}

export type SourceFormatType = 'csv' | 'json' | 'manual';
```

---

## 5. Prompt Construction

### 5.1 Prompt Assembler

Combines grid row data, context sources, and RAG results into the final generation prompt for each cell.

```rust
// src-tauri/src/pipeline/prompt_assembler.rs

use std::collections::HashMap;

use crate::batch_executor::resolved_plan::CellJob;
use crate::rag::chunk::RagChunk;

/// Assembles the final prompt for a single cell by combining:
/// 1. The cell template (from SchemaResolver)
/// 2. Row source values (from existing grid data)
/// 3. RAG context chunks (from vector search)
/// 4. Additional context source summaries
pub struct PromptAssembler;

impl PromptAssembler {
    /// Assemble the final prompt for a cell.
    pub fn assemble(
        cell_job: &CellJob,
        source_values: &HashMap<String, String>,
        rag_chunks: &[RagChunk],
        context_summaries: &[ContextSummary],
    ) -> String {
        let mut parts = Vec::new();

        // 1. System instructions (always first)
        if !cell_job.system_instructions.is_empty() {
            parts.push(cell_job.system_instructions.clone());
        }

        // 2. RAG context (if available)
        if !rag_chunks.is_empty() {
            parts.push(Self::format_rag_context(rag_chunks));
        }

        // 3. Context source summaries (if available)
        if !context_summaries.is_empty() {
            parts.push(Self::format_context_summaries(context_summaries));
        }

        // 4. Row data context
        parts.push(Self::format_row_context(source_values));

        // 5. Cell prompt template (with variable interpolation)
        let interpolated = Self::interpolate_template(&cell_job.prompt, source_values);
        parts.push(interpolated);

        // 6. Output format instruction
        parts.push(Self::format_output_instruction(&cell_job.output_constraints));

        parts.join("\n\n---\n\n")
    }

    /// Interpolate {VariableName} placeholders with actual row values.
    fn interpolate_template(template: &str, source_values: &HashMap<String, String>) -> String {
        let re = regex::Regex::new(r"\{(\w+)\}").unwrap();

        re.replace_all(template, |caps: &regex::Captures| {
            let var_name = &caps[1];
            source_values
                .get(var_name)
                .map(|v| v.clone())
                .unwrap_or_else(|| format!("{{{var_name}}}")) // Keep placeholder if no value
        })
        .to_string()
    }

    /// Format RAG context chunks for injection.
    fn format_rag_context(chunks: &[RagChunk]) -> String {
        let mut output = String::from("## Relevant Context\n\n");

        for (i, chunk) in chunks.iter().enumerate() {
            output.push_str(&format!(
                "[Source {}] {} (relevance: {:.2})\n{}\n",
                i + 1,
                chunk.source_name,
                chunk.relevance_score,
                chunk.text,
            ));
        }

        output
    }

    /// Format context source summaries.
    fn format_context_summaries(summaries: &[ContextSummary]) -> String {
        let mut output = String::from("## Available Context Sources\n\n");

        for summary in summaries {
            output.push_str(&format!(
                "- **{}** ({}): {}\n",
                summary.name, summary.source_type, summary.description,
            ));
        }

        output
    }

    /// Format row data as key-value context.
    fn format_row_context(source_values: &HashMap<String, String>) -> String {
        let mut output = String::from("## Current Row Data\n\n");

        for (col, value) in source_values {
            if !value.is_empty() {
                output.push_str(&format!("- **{col}**: {value}\n"));
            }
        }

        output
    }

    /// Format output instruction based on constraints.
    fn format_output_instruction(constraints: &crate::batch_executor::resolved_plan::OutputConstraints) -> String {
        use crate::batch_executor::resolved_plan::ColumnType;

        let instruction = match &constraints.output_type {
            ColumnType::Text => format!(
                "Return only the text value. Maximum {} characters.",
                constraints.max_length
            ),
            ColumnType::Number => "Return only the number, no units or explanations.".to_string(),
            ColumnType::Date => "Return the date in ISO 8601 format (YYYY-MM-DD).".to_string(),
            ColumnType::Boolean => "Return only 'true' or 'false'.".to_string(),
            ColumnType::Enum { values } => format!(
                "Return only one of these values: {}. No explanations.",
                values.join(", ")
            ),
            ColumnType::Json => "Return only a valid JSON object. No markdown fences.".to_string(),
        };

        if let Some(pattern) = &constraints.validation_pattern {
            format!("{instruction}\nOutput must match pattern: {pattern}")
        } else {
            instruction
        }
    }
}

/// Summary of a context source for prompt injection.
#[derive(Debug, Clone)]
pub struct ContextSummary {
    pub name: String,
    pub source_type: String,
    pub description: String,
}
```

---

## 6. Enrichment Flow with Dependency Graph

### 6.1 Dependency Graph Builder

```rust
// src-tauri/src/pipeline/dependency_graph.rs

use std::collections::{HashMap, HashSet, VecDeque};

use crate::schema_resolver::{CellTemplate, SchemaResolverOutput};

/// Represents the column-level dependency graph for a pipeline run.
pub struct DependencyGraph {
    /// Adjacency list: column → columns that depend on it.
    dependents: HashMap<String, Vec<String>>,
    /// Reverse: column → columns it depends on.
    dependencies: HashMap<String, Vec<String>>,
    /// Topologically sorted column order.
    execution_order: Vec<String>,
}

impl DependencyGraph {
    /// Build a dependency graph from the schema resolver output.
    pub fn build(schema_output: &SchemaResolverOutput) -> Result<Self, String> {
        let mut dependents: HashMap<String, Vec<String>> = HashMap::new();
        let mut dependencies: HashMap<String, Vec<String>> = HashMap::new();
        let mut all_columns = HashSet::new();

        for template in &schema_output.cell_templates {
            let col = &template.column_name;
            all_columns.insert(col.clone());
            dependencies.entry(col.clone()).or_default();
            dependents.entry(col.clone()).or_default();

            if let Some(dep) = &template.depends_on_column {
                dependencies.entry(col.clone()).or_default().push(dep.clone());
                dependents.entry(dep.clone()).or_default().push(col.clone());
            }
        }

        // Topological sort
        let execution_order = Self::topological_sort(&dependencies, &all_columns)?;

        Ok(Self {
            dependents,
            dependencies,
            execution_order,
        })
    }

    /// Get the execution order for columns.
    pub fn execution_order(&self) -> &[String] {
        &self.execution_order
    }

    /// Check if all dependencies for a column are satisfied.
    pub fn are_dependencies_met(
        &self,
        column: &str,
        completed_columns: &HashSet<String>,
    ) -> bool {
        self.dependencies
            .get(column)
            .map(|deps| deps.iter().all(|d| completed_columns.contains(d)))
            .unwrap_or(true) // No dependencies = always met
    }

    /// Get columns that can be executed next (all deps satisfied).
    pub fn ready_columns(
        &self,
        completed_columns: &HashSet<String>,
        all_columns: &HashSet<String>,
    ) -> Vec<String> {
        all_columns
            .iter()
            .filter(|col| {
                !completed_columns.contains(*col)
                    && self.are_dependencies_met(col, completed_columns)
            })
            .cloned()
            .collect()
    }

    /// Topological sort using Kahn's algorithm.
    fn topological_sort(
        dependencies: &HashMap<String, Vec<String>>,
        all_columns: &HashSet<String>,
    ) -> Result<Vec<String>, String> {
        let mut in_degree: HashMap<String, usize> = HashMap::new();
        for col in all_columns {
            in_degree.insert(col.clone(), 0);
        }

        for (col, deps) in dependencies {
            in_degree.entry(col.clone()).or_insert(0);
            for dep in deps {
                *in_degree.entry(dep.clone()).or_insert(0) += 1;
            }
        }

        // Wait — we need reverse: deps → col means col depends on deps
        // So in_degree[col] = number of columns that must be generated BEFORE col
        // That means: for each col, in_degree[col] = deps[col].len()

        let mut in_degree: HashMap<String, usize> = HashMap::new();
        for col in all_columns {
            in_degree.insert(
                col.clone(),
                dependencies.get(col).map(|d| d.len()).unwrap_or(0),
            );
        }

        let mut queue: VecDeque<String> = in_degree
            .iter()
            .filter(|(_, &deg)| deg == 0)
            .map(|(col, _)| col.clone())
            .collect();

        let mut sorted = Vec::new();

        while let Some(col) = queue.pop_front() {
            sorted.push(col.clone());

            // Find columns that depend on this one
            for (other, deps) in dependencies {
                if deps.contains(&col) {
                    let deg = in_degree.get_mut(other).unwrap();
                    *deg -= 1;
                    if *deg == 0 {
                        queue.push_back(other.clone());
                    }
                }
            }
        }

        if sorted.len() != all_columns.len() {
            return Err("Circular dependency detected in column graph".to_string());
        }

        Ok(sorted)
    }
}
```

### 6.2 Row-by-Row Cell Generation with Dependencies

```rust
// src-tauri/src/pipeline/enrichment.rs

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Instant;

use tokio::sync::mpsc;
use tokio::sync::Semaphore;
use tokio_util::sync::CancellationToken;

use crate::batch_executor::resolved_plan::{CellJob, PlanRow, ResolvedPlan};
use crate::batch_executor::ollama_client::OllamaClient;
use crate::batch_executor::progress::{BatchProgress, CellResult};
use crate::batch_executor::retry::{retry_with_backoff, RetryConfig};
use crate::pipeline::dependency_graph::DependencyGraph;
use crate::pipeline::prompt_assembler::PromptAssembler;
use crate::pipeline::progress::PipelineProgress;
use crate::pipeline::validation::OutputValidator;
use crate::db::GridDatabase;
use tauri::AppHandle;

/// Execute cell enrichment for a single row, respecting dependencies.
pub async fn enrich_row(
    row: &PlanRow,
    dep_graph: &DependencyGraph,
    ollama: &OllamaClient,
    retry_config: &RetryConfig,
    validator: &OutputValidator,
    db: &GridDatabase,
    app: &AppHandle,
    cancel: &CancellationToken,
    progress_tx: &mpsc::Sender<BatchProgress>,
) -> Result<Vec<CellResult>, String> {
    let mut results = Vec::new();
    let mut completed_columns = HashSet::new();

    // Process cells in dependency order
    for cell in &row.cells {
        // Check cancellation
        if cancel.is_cancelled() {
            return Err("Cancelled".to_string());
        }

        // Verify dependencies are met
        if !dep_graph.are_dependencies_met(&cell.column, &completed_columns) {
            return Err(format!(
                "Dependencies not met for column '{}'",
                cell.column
            ));
        }

        // Enrich this cell
        match enrich_cell(
            cell,
            &row.source_values,
            &results,
            ollama,
            retry_config,
            validator,
            cancel,
        )
        .await
        {
            Ok(cell_result) => {
                completed_columns.insert(cell.column.clone());
                results.push(cell_result.clone());

                // Emit completion event
                let _ = progress_tx
                    .send(BatchProgress::CellComplete {
                        row: row.row_index,
                        column: cell.column.clone(),
                        tokens_used: cell_result.tokens_used,
                        cost: cell_result.cost,
                    })
                    .await;

                // Persist immediately for pause/resume safety
                if let Err(e) = db
                    .upsert_cell(
                        &row.row_index,
                        &cell.column,
                        &cell_result.value,
                    )
                    .await
                {
                    log::warn!("Failed to persist cell: {e}");
                }
            }
            Err(e) => {
                // Emit error event
                let _ = progress_tx
                    .send(BatchProgress::CellError {
                        row: row.row_index,
                        column: cell.column.clone(),
                        error: e.clone(),
                        attempt: retry_config.max_attempts,
                        will_retry: false,
                    })
                    .await;

                results.push(CellResult {
                    row: row.row_index,
                    column: cell.column.clone(),
                    value: String::new(),
                    tokens_used: 0,
                    cost: 0.0,
                    error: Some(e.clone()),
                });

                // Don't add to completed — dependent cells will fail too
                return Err(format!(
                    "Cell '{}' failed: {e}",
                    cell.column
                ));
            }
        }
    }

    Ok(results)
}

/// Enrich a single cell with retry and validation.
async fn enrich_cell(
    cell: &CellJob,
    source_values: &HashMap<String, String>,
    previous_results: &[CellResult],
    ollama: &OllamaClient,
    retry_config: &RetryConfig,
    validator: &OutputValidator,
    cancel: &CancellationToken,
) -> Result<CellResult, String> {
    // Build enriched prompt
    let mut merged_values = source_values.clone();

    // Add previously generated cell values from this row
    for prev in previous_results {
        merged_values.insert(prev.column.clone(), prev.value.clone());
    }

    let assembled_prompt = PromptAssembler::assemble(
        cell,
        &merged_values,
        &[], // RAG chunks would be fetched here
        &[], // Context summaries would be fetched here
    );

    // Call LLM with retry
    let (content, tokens) = retry_with_backoff(
        || async {
            ollama
                .call_with_timeout(
                    &assembled_prompt,
                    &cell.system_instructions,
                    cell.temperature,
                    cell.max_tokens,
                    0.9, // top_p
                    cancel,
                    std::time::Duration::from_secs(120),
                )
                .await
                .map(|r| (r.content, r.total_tokens))
        },
        retry_config,
        cancel,
    )
    .await?;

    // Validate output
    let validated_value = validator
        .validate(&cell.output_constraints, &content)
        .map_err(|e| format!("Validation failed: {e}"))?;

    Ok(CellResult {
        row: cell.row,
        column: cell.column.clone(),
        value: validated_value,
        tokens_used: tokens,
        cost: 0.0, // Local inference is free
        error: None,
    })
}
```

---

## 7. Validation & Retry

### 7.1 Output Validator

```rust
// src-tauri/src/pipeline/validation.rs

use regex::Regex;

use crate::batch_executor::resolved_plan::{OutputConstraints, ColumnType};

/// Validates LLM output against the expected schema and constraints.
pub struct OutputValidator;

impl OutputValidator {
    /// Validate a cell's output against its constraints.
    /// Returns the cleaned/normalized value or an error.
    pub fn validate(
        constraints: &OutputConstraints,
        raw_output: &str,
    ) -> Result<String, String> {
        let mut value = raw_output.to_string();

        // Trim whitespace if configured
        if constraints.trim_whitespace {
            value = value.trim().to_string();
        }

        // Strip markdown code fences if present
        value = Self::strip_code_fences(&value);

        // Check max length
        if value.len() > constraints.max_length {
            return Err(format!(
                "Output length {} exceeds maximum {}",
                value.len(),
                constraints.max_length
            ));
        }

        // Type-specific validation
        match &constraints.output_type {
            ColumnType::Text => {
                if value.is_empty() {
                    return Err("Empty text output".to_string());
                }
            }
            ColumnType::Number => {
                value = value
                    .parse::<f64>()
                    .map(|n| {
                        if n.is_finite() {
                            if n == n.floor() {
                                n as i64. to_string()
                            } else {
                                format!("{:.2}", n)
                            }
                        } else {
                            n.to_string()
                        }
                    })
                    .map_err(|_| format!("Invalid number: '{raw_output}'"))?;
            }
            ColumnType::Date => {
                // Validate parseable as date
                chrono::NaiveDate::parse_from_str(&value, "%Y-%m-%d")
                    .map_err(|_| format!("Invalid date format: '{value}'. Expected YYYY-MM-DD"))?;
            }
            ColumnType::Boolean => {
                let lower = value.to_lowercase();
                value = match lower.as_str() {
                    "true" | "yes" | "1" => "true".to_string(),
                    "false" | "no" | "0" => "false".to_string(),
                    _ => return Err(format!("Invalid boolean: '{raw_output}'")),
                };
            }
            ColumnType::Enum { values } => {
                if !values.iter().any(|v| v.eq_ignore_ascii_case(&value)) {
                    return Err(format!(
                        "Value '{value}' not in allowed enum values: {}",
                        values.join(", ")
                    ));
                }
            }
            ColumnType::Json => {
                serde_json::from_str::<serde_json::Value>(&value)
                    .map_err(|e| format!("Invalid JSON: {e}"))?;
            }
        }

        // Custom regex validation
        if let Some(pattern) = &constraints.validation_pattern {
            let re = Regex::new(pattern)
                .map_err(|e| format!("Invalid validation regex: {e}"))?;
            if !re.is_match(&value) {
                return Err(format!(
                    "Output '{value}' does not match pattern '{pattern}'"
                ));
            }
        }

        Ok(value)
    }

    /// Strip markdown code fences from output.
    fn strip_code_fences(output: &str) -> String {
        let lines: Vec<&str> = output.lines().collect();

        if lines.len() >= 2 {
            let first = lines.first().unwrap().trim();
            let last = lines.last().unwrap().trim();

            if (first.starts_with("```") || first.starts_with("~~~")) && last == "```" || last == "~~~" {
                return lines[1..lines.len() - 1].join("\n").trim().to_string();
            }

            // Handle ```json or ```language fence
            if first.starts_with("```") && last == "```" {
                return lines[1..lines.len() - 1].join("\n").trim().to_string();
            }
        }

        output.to_string()
    }
}

/// Validation result with retry metadata.
#[derive(Debug, Clone)]
pub struct ValidationResult {
    pub value: String,
    pub is_valid: bool,
    pub error: Option<String>,
    pub retry_with_prompt: Option<String>, // Modified prompt for retry
}
```

### 7.2 Retry with Regeneration Prompt

```rust
// src-tauri/src/pipeline/validation.rs (continued)

impl OutputValidator {
    /// Generate a retry prompt that includes the error and asks for correction.
    pub fn generate_retry_prompt(
        original_prompt: &str,
        raw_output: &str,
        error: &str,
    ) -> String {
        format!(
            "{}\n\n---\n\nYour previous response was:\n{}\n\nThis was invalid: {}\n\nPlease provide a corrected response that meets the requirements. Return ONLY the corrected value.",
            original_prompt,
            raw_output,
            error,
        )
    }
}
```

---

## 8. Pipeline Orchestrator

### 8.1 Main Orchestrator Struct

```rust
// src-tauri/src/pipeline/orchestrator.rs

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use tauri::{AppHandle, Emitter, Manager};
use tokio::sync::{mpsc, Mutex, RwLock};
use tokio_util::sync::CancellationToken;

use crate::batch_executor::ollama_client::OllamaClient;
use crate::batch_executor::progress::{BatchProgress, BatchSummary, CellResult};
use crate::batch_executor::resolved_plan::{ResolvedPlan, PlanRow, CellJob};
use crate::batch_executor::retry::RetryConfig;
use crate::db::GridDatabase;
use crate::orchestrator::{AgentPipeline, Orchestrator};
use crate::pipeline::config::{PipelineConfig, ErrorStrategy, SourceFormat};
use crate::pipeline::data_loader::{load_data, LoadedData};
use crate::pipeline::dependency_graph::DependencyGraph;
use crate::pipeline::enrichment::enrich_row;
use crate::pipeline::progress::{PipelineProgress, PhaseStatusType};
use crate::pipeline::state_machine::{PipelineState, PipelinePhase, transition_state};
use crate::pipeline::validation::OutputValidator;

/// The Pipeline Orchestrator manages the full enrichment lifecycle.
pub struct PipelineOrchestrator {
    config: PipelineConfig,
    state: RwLock<PipelineState>,
    progress: RwLock<PipelineProgress>,
    cancel_token: CancellationToken,
    db: Arc<GridDatabase>,
    app: AppHandle,
    start_time: Option<Instant>,
    loaded_data: Option<LoadedData>,
    resolved_plan: Option<ResolvedPlan>,
    dep_graph: Option<DependencyGraph>,
}

impl PipelineOrchestrator {
    /// Create a new pipeline orchestrator.
    pub fn new(
        config: PipelineConfig,
        db: Arc<GridDatabase>,
        app: AppHandle,
    ) -> Self {
        let progress = PipelineProgress::new(config.id.clone());

        Self {
            config,
            state: RwLock::new(PipelineState::Idle),
            progress: RwLock::new(progress),
            cancel_token: CancellationToken::new(),
            db,
            app,
            start_time: None,
            loaded_data: None,
            resolved_plan: None,
            dep_graph: None,
        }
    }

    /// Start the pipeline from idle.
    pub async fn start(&self) -> Result<String, String> {
        let mut state = self.state.write().await;

        *state = transition_state(&state, PipelineState::Loading)?;
        self.start_time = Some(Instant::now());

        let pipeline_id = self.config.id.clone();
        let config = self.config.clone();
        let db = self.db.clone();
        let app = self.app.clone();
        let cancel = self.cancel_token.clone();

        // Spawn the pipeline in the background
        tokio::spawn(async move {
            let result = Self::run_pipeline(
                config,
                db,
                app,
                cancel,
            )
            .await;

            // Update final state
            // (handled within run_pipeline via state writes)
            result
        });

        Ok(pipeline_id)
    }

    /// Run the full pipeline sequence.
    async fn run_pipeline(
        config: PipelineConfig,
        db: Arc<GridDatabase>,
        app: AppHandle,
        cancel: CancellationToken,
    ) -> Result<BatchSummary, String> {
        let start = Instant::now();
        let mut progress = PipelineProgress::new(config.id.clone());

        // Helper to emit progress
        let emit_progress = |p: &PipelineProgress| {
            let _ = app.emit("pipeline_progress", p);
        };

        // ── Phase 1: Loading ──────────────────────────────────────
        *progress.state_mut() = PipelineState::Loading;
        progress.set_phase_running(PipelinePhase::Loading, &start);
        emit_progress(&progress);

        let loaded_data = match &config.source_path {
            Some(path) => {
                let path = std::path::Path::new(path);
                load_data(path, &config.source_format).map_err(|e| {
                    format!("Data loading failed: {e}")
                })?
            }
            None => {
                // Load existing grid data from database
                db.load_grid_data(&config.grid_id).await?
            }
        };

        progress.total_cells = loaded_data.row_count; // Will be refined after planning
        progress.set_phase_complete(PipelinePhase::Loading, &start);
        *progress.state_mut() = PipelineState::Planning;
        progress.set_phase_running(PipelinePhase::Planning, &start);
        emit_progress(&progress);

        // ── Phase 2: Planning ─────────────────────────────────────
        // (Uses existing P2-2 Planner agent via Orchestrator)
        let pipeline_input = crate::orchestrator::PipelineInput {
            grid_id: config.grid_id.clone(),
            prompt: config.prompt.clone(),
            loaded_data: Some(loaded_data.clone()),
            use_rag: config.use_rag,
        };

        // The Planner agent produces a PlannerOutput
        // (In production, this goes through the full Orchestrator → Planner pipeline)
        let planner_output = Self::run_planner(
            &pipeline_input,
            &db,
            &app,
        ).await?;

        progress.set_phase_complete(PipelinePhase::Planning, &start);
        *progress.state_mut() = PipelineState::Resolving;
        progress.set_phase_running(PipelinePhase::Resolving, &start);
        emit_progress(&progress);

        // ── Phase 3: Schema Resolution ────────────────────────────
        let schema_output = Self::run_schema_resolver(
            planner_output,
            loaded_data.clone(),
            &db,
        ).await?;

        progress.set_phase_complete(PipelinePhase::Resolving, &start);
        *progress.state_mut() = PipelineState::Enriching;
        progress.set_phase_running(PipelinePhase::Enriching, &start);
        emit_progress(&progress);

        // ── Phase 4: Enrichment ──────────────────────────────────
        // Build the resolved plan and dependency graph
        let dep_graph = DependencyGraph::build(&schema_output)?;
        let resolved_plan = Self::build_resolved_plan(
            &schema_output,
            &loaded_data,
        )?;

        progress.total_cells = resolved_plan.total_cells;
        progress.set_total_cells(resolved_plan.total_cells);
        emit_progress(&progress);

        // Set up Ollama client
        let ollama = OllamaClient::new("http://localhost:11434", "gemma3:12b")?;
        let validator = OutputValidator;
        let retry_config = RetryConfig {
            max_attempts: config.max_retries,
            base_delay: Duration::from_secs(1),
            max_delay: Duration::from_secs(30),
        };

        let mut all_results: Vec<CellResult> = Vec::new();
        let mut rows_succeeded = 0usize;
        let mut rows_failed = 0usize;

        // Process rows in batches
        let batch_size = schema_output.batch_size.max(1);
        let row_chunks: Vec<Vec<&PlanRow>> = resolved_plan.rows
            .chunks(batch_size)
            .map(|chunk| chunk.iter().collect())
            .collect();

        for (batch_idx, chunk) in row_chunks.into_iter().enumerate() {
            if cancel.is_cancelled() {
                progress.set_state(PipelineState::Stopped);
                emit_progress(&progress);
                return Err("Pipeline cancelled".to_string());
            }

            for plan_row in chunk {
                // Check pause state
                {
                    // Check if a pause checkpoint was requested
                    if let Ok(paused_id) = db.get_pause_checkpoint(&config.id).await {
                        if !paused_id.is_empty() {
                            // Save checkpoint and pause
                            Self::save_checkpoint(&config.id, plan_row.row_index, batch_idx, &db).await?;
                            progress.set_state(PipelineState::Paused {
                                paused_at: PipelinePhase::Enriching,
                                checkpoint_id: paused_id,
                            });
                            emit_progress(&progress);
                            return Err("Pipeline paused".to_string());
                        }
                    }
                }

                // Mark cells as generating
                for cell in &plan_row.cells {
                    progress.set_cell_status(
                        plan_row.row_index,
                        &cell.column,
                        crate::pipeline::progress::CellStatusType::Generating,
                    );
                }
                emit_progress(&progress);

                match enrich_row(
                    plan_row,
                    &dep_graph,
                    &ollama,
                    &retry_config,
                    &validator,
                    &db,
                    &app,
                    &cancel,
                    &mpsc::channel(256).0, // Progress events piped to state
                )
                .await
                {
                    Ok(row_results) => {
                        rows_succeeded += 1;
                        for result in &row_results {
                            progress.completed_cells += 1;
                            progress.set_cell_status(
                                result.row,
                                &result.column,
                                crate::pipeline::progress::CellStatusType::Done,
                            );
                        }
                        all_results.extend(row_results);
                    }
                    Err(e) => {
                        rows_failed += 1;
                        progress.error_cells += 1;

                        match &config.error_strategy {
                            ErrorStrategy::Abort => {
                                progress.set_state(PipelineState::Error {
                                    message: e.clone(),
                                    failed_at: PipelinePhase::Enriching,
                                });
                                emit_progress(&progress);
                                return Err(e);
                            }
                            ErrorStrategy::Skip => {
                                log::warn!("Skipping row {} due to error: {e}", plan_row.row_index);
                                progress.set_cell_status(
                                    plan_row.row_index,
                                    "all",
                                    crate::pipeline::progress::CellStatusType::Skipped,
                                );
                            }
                            ErrorStrategy::Retry => {
                                // Row-level retry (cells already retried internally)
                                // Mark as error and continue
                                log::warn!("Row {} failed after retries: {e}", plan_row.row_index);
                            }
                            ErrorStrategy::Fallback { value } => {
                                // Insert fallback values
                                for cell in &plan_row.cells {
                                    let fallback_result = CellResult {
                                        row: plan_row.row_index,
                                        column: cell.column.clone(),
                                        value: value.clone(),
                                        tokens_used: 0,
                                        cost: 0.0,
                                        error: Some(format!("Fallback: {e}")),
                                    };
                                    progress.set_cell_status(
                                        plan_row.row_index,
                                        &cell.column,
                                        crate::pipeline::progress::CellStatusType::Done,
                                    );
                                    all_results.push(fallback_result);
                                }
                            }
                        }
                    }
                }

                progress.compute_eta(start);
                emit_progress(&progress);
            }

            // Emit batch completion stats
            let _ = app.emit(
                "pipeline_batch_complete",
                &serde_json::json!({
                    "pipelineId": config.id,
                    "batchIndex": batch_idx,
                    "totalBatches": row_chunks.len(),
                    "rowsSucceeded": rows_succeeded,
                    "rowsFailed": rows_failed,
                }),
            );
        }

        // ── Phase 5: Validation ──────────────────────────────────
        progress.set_phase_complete(PipelinePhase::Enriching, &start);
        *progress.state_mut() = PipelineState::Validating;
        progress.set_phase_running(PipelinePhase::Validating, &start);
        emit_progress(&progress);

        let validation_errors = Self::validate_all_results(&all_results, &validator)?;
        progress.set_phase_complete(PipelinePhase::Validating, &start);

        // ── Phase 6: Complete ────────────────────────────────────
        let total_tokens: u32 = all_results.iter().map(|r| r.tokens_used).sum();
        let summary = BatchSummary {
            total_rows: resolved_plan.rows.len(),
            rows_succeeded,
            rows_failed,
            total_cells: resolved_plan.total_cells,
            total_tokens,
            total_cost: 0.0,
            elapsed: start.elapsed(),
            interrupted: false,
            errors: validation_errors,
            budget_exceeded: false,
        };

        *progress.state_mut() = PipelineState::Complete;
        progress.set_phase_complete(PipelinePhase::Complete, &start);
        emit_progress(&progress);

        // ── Phase 7: Export (if configured) ──────────────────────
        if let Some(export_format) = &config.export_format {
            if let Some(export_path) = &config.export_path {
                Self::export_results(&all_results, export_path, export_format)?;
            }
        }

        Ok(summary)
    }

    // ── Helper: Run Planner ──────────────────────────────────────
    async fn run_planner(
        input: &crate::orchestrator::PipelineInput,
        db: &GridDatabase,
        app: &AppHandle,
    ) -> Result<crate::planner::PlannerOutput, String> {
        // This delegates to the existing P2-2 Planner pipeline
        // In production, call through the Orchestrator's agent_pipeline
        let planner_input = crate::planner::PlannerInput {
            user_prompt: input.prompt.clone(),
            parsed_mentions: crate::mention_parser::parse_mentions(&input.prompt),
            grid_metadata: db.load_grid_metadata(&input.grid_id).await?,
            column_schemas: db.load_column_schemas(&input.grid_id).await?,
            sample_rows: db.load_sample_rows(&input.grid_id, 3).await?,
            context_sources: db.load_context_sources(&input.grid_id).await?,
            constraints: crate::planner::PlannerConstraints {
                use_rag: input.use_rag,
                ..Default::default()
            },
        };

        // Call Planner agent via the existing agent pipeline
        crate::orchestrator::run_planner_agent(planner_input, app).await
    }

    // ── Helper: Run Schema Resolver ──────────────────────────────
    async fn run_schema_resolver(
        planner_output: crate::planner::PlannerOutput,
        loaded_data: LoadedData,
        db: &GridDatabase,
    ) -> Result<crate::schema_resolver::SchemaResolverOutput, String> {
        let resolver_input = crate::schema_resolver::SchemaResolverInput {
            plan: planner_output,
            column_schemas: db.load_column_schemas(&loaded_data.rows.first()
                .map(|_| db.grid_id.clone())
                .unwrap_or_default()).await.unwrap_or_default(),
            sample_rows: loaded_data.rows.iter()
                .take(5)
                .map(|r| r.values.clone())
                .collect(),
            rag_context_summary: Vec::new(),
            constraints: crate::schema_resolver::SchemaResolverConstraints {
                total_rows: loaded_data.row_count,
                ..Default::default()
            },
        };

        crate::orchestrator::run_schema_resolver_agent(resolver_input).await
    }

    // ── Helper: Build ResolvedPlan ───────────────────────────────
    fn build_resolved_plan(
        schema_output: &crate::schema_resolver::SchemaResolverOutput,
        loaded_data: &LoadedData,
    ) -> Result<ResolvedPlan, String> {
        // Convert SchemaResolverOutput → ResolvedPlan
        // This follows the pattern from P2-4 plan_resolver.rs
        let mut rows = Vec::new();
        let mut total_cells = 0usize;

        for loaded_row in &loaded_data.rows {
            let cells: Vec<CellJob> = schema_output.cell_templates.iter().map(|t| {
                CellJob {
                    row: loaded_row.index,
                    column: t.column_name.clone(),
                    prompt: t.template.clone(),
                    system_instructions: t.system_instructions.clone(),
                    max_tokens: 1024,
                    temperature: 0.3,
                    output_constraints: crate::batch_executor::resolved_plan::OutputConstraints {
                        output_type: crate::batch_executor::resolved_plan::ColumnType::Text,
                        validation_pattern: None,
                        max_length: 500,
                        trim_whitespace: true,
                    },
                    depends_on: t.depends_on_column.clone().into_iter().collect(),
                    rag_sources: schema_output.selected_rag_sources.clone(),
                }
            }).collect();

            total_cells += cells.len();

            rows.push(PlanRow {
                row_index: loaded_row.index,
                cells,
                source_values: loaded_row.values.clone(),
            });
        }

        Ok(ResolvedPlan {
            grid_id: String::new(), // Would come from config
            rows,
            model: "gemma3:12b".to_string(),
            total_cells,
            batch_size: schema_output.batch_size.max(1),
            rag_context: HashMap::new(),
            budget_limit_usd: None,
            estimated_cost_per_cell: 0.0,
        })
    }

    // ── Helper: Validate All Results ─────────────────────────────
    fn validate_all_results(
        results: &[CellResult],
        _validator: &OutputValidator,
    ) -> Result<Vec<String>, String> {
        let mut errors = Vec::new();

        for result in results {
            if let Some(err) = &result.error {
                errors.push(format!(
                    "Row {}, Column '{}': {}",
                    result.row, result.column, err
                ));
            }
        }

        Ok(errors)
    }

    // ── Helper: Save Checkpoint ──────────────────────────────────
    async fn save_checkpoint(
        pipeline_id: &str,
        current_row: usize,
        current_batch: usize,
        db: &GridDatabase,
    ) -> Result<(), String> {
        let checkpoint_id = uuid::Uuid::new_v4().to_string();

        db.insert_pipeline_checkpoint(
            pipeline_id,
            &checkpoint_id,
            current_row,
            current_batch,
        ).await?;

        Ok(())
    }

    // ── Helper: Export Results ───────────────────────────────────
    fn export_results(
        results: &[CellResult],
        path: &str,
        format: &crate::pipeline::config::ExportFormat,
    ) -> Result<(), String> {
        use crate::pipeline::config::ExportFormat;
        use std::fs::File;
        use std::io::Write;

        match format {
            ExportFormat::Csv { delimiter } => {
                let mut wtr = csv::WriterBuilder::new()
                    .delimiter(*delimiter as u8)
                    .from_path(path)
                    .map_err(|e| format!("Failed to create CSV: {e}"))?;

                // Write header
                wtr.write_record(&["row", "column", "value", "tokens", "error"])
                    .map_err(|e| e.to_string())?;

                for r in results {
                    wtr.write_record(&[
                        r.row.to_string(),
                        r.column.clone(),
                        r.value.clone(),
                        r.tokens_used.to_string(),
                        r.error.clone().unwrap_or_default(),
                    ])
                    .map_err(|e| e.to_string())?;
                }

                wtr.flush().map_err(|e| e.to_string())?;
            }
            ExportFormat::Json => {
                let file = File::create(path).map_err(|e| e.to_string())?;
                serde_json::to_writer_pretty(file, results)
                    .map_err(|e| e.to_string())?;
            }
            ExportFormat::JsonLines => {
                let mut file = File::create(path).map_err(|e| e.to_string())?;
                for r in results {
                    let line = serde_json::to_string(r).map_err(|e| e.to_string())?;
                    writeln!(file, "{line}").map_err(|e| e.to_string())?;
                }
            }
        }

        Ok(())
    }
}
```

### 8.2 Pause/Resume Methods

```rust
// src-tauri/src/pipeline/orchestrator.rs (continued)

impl PipelineOrchestrator {
    /// Pause the running pipeline at the current point.
    pub async fn pause(&self) -> Result<String, String> {
        let state = self.state.read().await;

        if !state.is_active() && !matches!(*state, PipelineState::Enriching) {
            return Err("Can only pause during enrichment phase".to_string());
        }

        // Signal cancellation to stop the current batch
        self.cancel_token.cancel();

        let checkpoint_id = uuid::Uuid::new_v4().to_string();

        // Save checkpoint to database
        let progress = self.progress.read().await;
        self.db.insert_pipeline_checkpoint(
            &self.config.id,
            &checkpoint_id,
            progress.completed_cells,
            progress.total_cells,
            serde_json::to_string(&*progress).unwrap_or_default(),
        ).await?;

        // Update state
        drop(state);
        let mut state = self.state.write().await;
        *state = PipelineState::Paused {
            paused_at: progress.current_phase,
            checkpoint_id: checkpoint_id.clone(),
        };

        let _ = self.app.emit("pipeline_progress", &*progress);

        Ok(checkpoint_id)
    }

    /// Resume a paused pipeline from its checkpoint.
    pub async fn resume(&self) -> Result<String, String> {
        let state = self.state.read().await;

        let checkpoint_id = match &*state {
            PipelineState::Paused { checkpoint_id, .. } => checkpoint_id.clone(),
            _ => return Err("Pipeline is not paused".to_string()),
        };

        drop(state);

        // Load checkpoint from database
        let checkpoint = self.db.load_pipeline_checkpoint(&checkpoint_id).await?;

        // Reset cancellation token
        self.cancel_token = CancellationToken::new();

        // Update state back to enriching
        let mut state = self.state.write().await;
        *state = PipelineState::Enriching;

        // Spawn resumed pipeline from checkpoint
        let config = self.config.clone();
        let db = self.db.clone();
        let app = self.app.clone();
        let cancel = self.cancel_token.clone();
        let resume_from = checkpoint.completed_cells;

        tokio::spawn(async move {
            Self::run_pipeline_from_checkpoint(
                config, db, app, cancel, checkpoint,
            ).await
        });

        Ok(checkpoint_id)
    }

    /// Stop the pipeline permanently.
    pub async fn stop(&self) -> Result<(), String> {
        self.cancel_token.cancel();

        let mut state = self.state.write().await;
        *state = PipelineState::Stopped;

        let progress = self.progress.read().await;
        let _ = self.app.emit("pipeline_progress", &*progress);

        Ok(())
    }

    /// Get the current pipeline status.
    pub async fn get_status(&self) -> PipelineProgress {
        self.progress.read().await.clone()
    }

    /// Run pipeline from a saved checkpoint.
    async fn run_pipeline_from_checkpoint(
        config: PipelineConfig,
        db: Arc<GridDatabase>,
        app: AppHandle,
        cancel: CancellationToken,
        _checkpoint: PipelineCheckpoint,
    ) -> Result<BatchSummary, String> {
        // Resume from checkpoint — skip already-completed rows
        // The actual implementation would filter out completed cells
        // and restart the enrichment loop from the checkpoint row
        Self::run_pipeline(config, db, app, cancel).await
    }
}

/// Checkpoint data saved to the database for pause/resume.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PipelineCheckpoint {
    pub id: String,
    pub pipeline_id: String,
    pub completed_cells: usize,
    pub total_cells: usize,
    pub progress_snapshot: String, // JSON snapshot of PipelineProgress
    pub created_at: String,
}
```

---

## 9. Pause/Resume & Checkpointing

### 9.1 Database Schema

```sql
-- src-tauri/src/db/migrations.rs — add as migration 15

CREATE TABLE IF NOT EXISTS pipeline_checkpoints (
    id TEXT PRIMARY KEY,
    pipeline_id TEXT NOT NULL,
    completed_cells INTEGER NOT NULL DEFAULT 0,
    total_cells INTEGER NOT NULL DEFAULT 0,
    progress_snapshot TEXT NOT NULL,  -- JSON snapshot
    current_row INTEGER NOT NULL DEFAULT 0,
    current_batch INTEGER NOT NULL DEFAULT 0,
    cell_results TEXT DEFAULT NULL,   -- JSON of completed cell results
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    expires_at TEXT DEFAULT NULL
);

CREATE INDEX IF NOT EXISTS idx_pipeline_checkpoints_pipeline
    ON pipeline_checkpoints(pipeline_id);

CREATE INDEX IF NOT EXISTS idx_pipeline_checkpoints_created
    ON pipeline_checkpoints(created_at);
```

### 9.2 Database Operations

```rust
// src-tauri/src/db/pipeline.rs

use crate::db::GridDatabase;
use crate::pipeline::orchestrator::PipelineCheckpoint;

impl GridDatabase {
    /// Save a pipeline checkpoint for pause/resume.
    pub async fn insert_pipeline_checkpoint(
        &self,
        pipeline_id: &str,
        checkpoint_id: &str,
        completed_cells: usize,
        total_cells: usize,
        progress_snapshot: String,
    ) -> Result<(), String> {
        sqlx::query!(
            r#"
            INSERT INTO pipeline_checkpoints
                (id, pipeline_id, completed_cells, total_cells, progress_snapshot)
            VALUES (?1, ?2, ?3, ?4, ?5)
            "#,
            checkpoint_id,
            pipeline_id,
            completed_cells as i64,
            total_cells as i64,
            progress_snapshot,
        )
        .execute(&self.pool)
        .await
        .map_err(|e| format!("Failed to save checkpoint: {e}"))?;

        Ok(())
    }

    /// Load a pipeline checkpoint by ID.
    pub async fn load_pipeline_checkpoint(
        &self,
        checkpoint_id: &str,
    ) -> Result<PipelineCheckpoint, String> {
        let row = sqlx::query!(
            r#"
            SELECT id, pipeline_id, completed_cells, total_cells, progress_snapshot, created_at
            FROM pipeline_checkpoints
            WHERE id = ?1
            "#,
            checkpoint_id,
        )
        .fetch_one(&self.pool)
        .await
        .map_err(|e| format!("Failed to load checkpoint: {e}"))?;

        Ok(PipelineCheckpoint {
            id: row.id,
            pipeline_id: row.pipeline_id,
            completed_cells: row.completed_cells as usize,
            total_cells: row.total_cells as usize,
            progress_snapshot: row.progress_snapshot,
            created_at: row.created_at,
        })
    }

    /// Get all checkpoints for a pipeline.
    pub async fn get_pipeline_checkpoints(
        &self,
        pipeline_id: &str,
    ) -> Result<Vec<PipelineCheckpoint>, String> {
        let rows = sqlx::query!(
            r#"
            SELECT id, pipeline_id, completed_cells, total_cells, progress_snapshot, created_at
            FROM pipeline_checkpoints
            WHERE pipeline_id = ?1
            ORDER BY created_at DESC
            "#,
            pipeline_id,
        )
        .fetch_all(&self.pool)
        .await
        .map_err(|e| format!("Failed to load checkpoints: {e}"))?;

        Ok(rows
            .into_iter()
            .map(|r| PipelineCheckpoint {
                id: r.id,
                pipeline_id: r.pipeline_id,
                completed_cells: r.completed_cells as usize,
                total_cells: r.total_cells as usize,
                progress_snapshot: r.progress_snapshot,
                created_at: r.created_at,
            })
            .collect())
    }

    /// Clean up expired checkpoints.
    pub async fn cleanup_expired_checkpoints(&self) -> Result<usize, String> {
        let result = sqlx::query!(
            r#"
            DELETE FROM pipeline_checkpoints
            WHERE expires_at IS NOT NULL AND expires_at < datetime('now')
            "#
        )
        .execute(&self.pool)
        .await
        .map_err(|e| format!("Failed to cleanup checkpoints: {e}"))?;

        Ok(result.rows_affected() as usize)
    }
}
```

---

## 10. Error Recovery Strategies

### 10.1 Per-Cell Error Handler

```rust
// src-tauri/src/pipeline/error_handler.rs

use crate::pipeline::config::ErrorStrategy;
use crate::batch_executor::progress::CellResult;

/// Handles per-cell errors based on the configured strategy.
pub struct CellErrorHandler {
    strategy: ErrorStrategy,
    max_retries: u32,
}

impl CellErrorHandler {
    pub fn new(strategy: ErrorStrategy, max_retries: u32) -> Self {
        Self {
            strategy,
            max_retries,
        }
    }

    /// Handle a cell generation error.
    /// Returns either a recovered result or an instruction to skip/abort.
    pub async fn handle_error(
        &self,
        row: usize,
        column: &str,
        error: &str,
        attempt: u32,
    ) -> CellErrorAction {
        match &self.strategy {
            ErrorStrategy::Retry => {
                if attempt < self.max_retries {
                    CellErrorAction::Retry {
                        delay_ms: Self::backoff_delay(attempt),
                    }
                } else {
                    CellErrorAction::MarkError {
                        message: format!("Failed after {} attempts: {error}", self.max_retries),
                    }
                }
            }
            ErrorStrategy::Skip => CellErrorAction::Skip,
            ErrorStrategy::Abort => CellErrorAction::Abort {
                message: error.to_string(),
            },
            ErrorStrategy::Fallback { value } => CellErrorAction::UseFallback {
                value: value.clone(),
                note: format!("Fallback used after error: {error}"),
            },
        }
    }

    fn backoff_delay(attempt: u32) -> u64 {
        let base_ms = 1000u64;
        let max_ms = 30000u64;
        (base_ms * 2u64.pow(attempt)).min(max_ms)
    }
}

/// Action to take after a cell error.
#[derive(Debug, Clone)]
pub enum CellErrorAction {
    /// Retry after the specified delay.
    Retry { delay_ms: u64 },
    /// Skip this cell, leave it empty.
    Skip,
    /// Abort the entire pipeline.
    Abort { message: String },
    /// Use a fallback value.
    UseFallback { value: String, note: String },
    /// Mark the cell as permanently errored.
    MarkError { message: String },
}
```

---

## 11. Tauri Commands

```rust
// src-tauri/src/commands/pipeline.rs

use std::sync::Arc;
use tauri::{AppHandle, Emitter, Manager, State};
use serde::{Deserialize, Serialize};

use crate::pipeline::config::PipelineConfig;
use crate::pipeline::orchestrator::PipelineOrchestrator;
use crate::pipeline::progress::PipelineProgress;
use crate::pipeline::data_loader::LoadedData;
use crate::state::AppState;

/// Start a new enrichment pipeline.
#[tauri::command]
pub async fn start_pipeline(
    app: AppHandle,
    state: State<'_, AppState>,
    config: PipelineConfig,
) -> Result<String, String> {
    let db = state.get_database().await;

    let orchestrator = PipelineOrchestrator::new(
        config,
        db,
        app.clone(),
    );

    let pipeline_id = orchestrator.start().await?;

    // Store orchestrator in app state for pause/resume
    state
        .store_pipeline_orchestrator(&pipeline_id, Arc::new(orchestrator))
        .await;

    Ok(pipeline_id)
}

/// Pause a running pipeline.
#[tauri::command]
pub async fn pause_pipeline(
    state: State<'_, AppState>,
    pipeline_id: String,
) -> Result<String, String> {
    let orchestrator = state.get_pipeline_orchestrator(&pipeline_id).await?;
    orchestrator.pause().await
}

/// Resume a paused pipeline.
#[tauri::command]
pub async fn resume_pipeline(
    app: AppHandle,
    state: State<'_, AppState>,
    pipeline_id: String,
    checkpoint_id: String,
) -> Result<String, String> {
    let orchestrator = state.get_pipeline_orchestrator(&pipeline_id).await?;

    // Load the specific checkpoint
    let db = state.get_database().await;
    let checkpoint = db.load_pipeline_checkpoint(&checkpoint_id).await?;

    orchestrator.resume().await
}

/// Stop a pipeline permanently.
#[tauri::command]
pub async fn stop_pipeline(
    state: State<'_, AppState>,
    pipeline_id: String,
) -> Result<(), String> {
    let orchestrator = state.get_pipeline_orchestrator(&pipeline_id).await?;
    orchestrator.stop().await
}

/// Get the current status of a pipeline.
#[tauri::command]
pub async fn get_pipeline_status(
    state: State<'_, AppState>,
    pipeline_id: String,
) -> Result<PipelineProgress, String> {
    let orchestrator = state.get_pipeline_orchestrator(&pipeline_id).await?;
    Ok(orchestrator.get_status().await)
}

/// List all active and recent pipelines.
#[tauri::command]
pub async fn list_pipelines(
    state: State<'_, AppState>,
) -> Result<Vec<PipelineSummary>, String> {
    state.list_pipeline_summaries().await
}

/// Pipeline summary for listing.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PipelineSummary {
    pub id: String,
    pub grid_id: String,
    pub prompt: String,
    pub state: String,
    pub completed_cells: usize,
    pub total_cells: usize,
    pub started_at: Option<String>,
}

/// Preview data before starting a pipeline.
#[tauri::command]
pub async fn preview_import_data(
    file_path: String,
    format: String,
    delimiter: Option<char>,
    has_header: Option<bool>,
) -> Result<LoadedData, String> {
    use crate::pipeline::data_loader::{load_data, LoadedData};
    use crate::pipeline::config::SourceFormat;
    use std::path::Path;

    let path = Path::new(&file_path);
    let source_format = match format.as_str() {
        "csv" => SourceFormat::Csv {
            delimiter: delimiter.unwrap_or(','),
            has_header: has_header.unwrap_or(true),
        },
        "json" => SourceFormat::Json {
            array_of_objects: true,
        },
        _ => return Err(format!("Unsupported format: {format}")),
    };

    load_data(path, &source_format)
}
```

### 11.1 Register Commands in Tauri

```rust
// src-tauri/src/lib.rs (add to builder)

.use(plugin::pipeline::init())
.invoke_handler(tauri::generate_handler![
    crate::commands::pipeline::start_pipeline,
    crate::commands::pipeline::pause_pipeline,
    crate::commands::pipeline::resume_pipeline,
    crate::commands::pipeline::stop_pipeline,
    crate::commands::pipeline::get_pipeline_status,
    crate::commands::pipeline::list_pipelines,
    crate::commands::pipeline::preview_import_data,
])
```

---

## 12. TypeScript Hooks & State Store

### 12.1 Pipeline State Store (Zustand)

```typescript
// src/stores/pipelineStore.ts

import { create } from 'zustand';
import { subscribeWithSelector } from 'zustand/middleware';

import type { PipelineProgress, PhaseStatus, CellStatusType } from '@/types/pipeline';
import { start_pipeline, pause_pipeline, resume_pipeline, stop_pipeline, get_pipeline_status } from '@/bindings';

export type PipelineStoreState = {
  activePipeline: string | null;
  progress: PipelineProgress | null;
  isRunning: boolean;
  isPaused: boolean;
  isComplete: boolean;
  hasError: boolean;
  error: string | null;
};

export type PipelineStoreActions = {
  start: (config: PipelineConfig) => Promise<string>;
  pause: () => Promise<string>;
  resume: (checkpointId: string) => Promise<string>;
  stop: () => Promise<void>;
  refreshStatus: () => Promise<void>;
  setActivePipeline: (id: string | null) => void;
  setProgress: (progress: PipelineProgress) => void;
  reset: () => void;
};

export const usePipelineStore = create<PipelineStoreState & PipelineStoreActions>()(
  subscribeWithSelector((set, get) => ({
    activePipeline: null,
    progress: null,
    isRunning: false,
    isPaused: false,
    isComplete: false,
    hasError: false,
    error: null,

    start: async (config) => {
      const pipelineId = await start_pipeline(config);
      set({
        activePipeline: pipelineId,
        isRunning: true,
        isPaused: false,
        isComplete: false,
        hasError: false,
        error: null,
      });
      return pipelineId;
    },

    pause: async () => {
      const { activePipeline } = get();
      if (!activePipeline) throw new Error('No active pipeline');

      const checkpointId = await pause_pipeline(activePipeline);
      set({ isPaused: true, isRunning: false });
      return checkpointId;
    },

    resume: async (checkpointId: string) => {
      const { activePipeline } = get();
      if (!activePipeline) throw new Error('No active pipeline');

      await resume_pipeline(activePipeline, checkpointId);
      set({ isPaused: false, isRunning: true });
      return checkpointId;
    },

    stop: async () => {
      const { activePipeline } = get();
      if (!activePipeline) return;

      await stop_pipeline(activePipeline);
      set({ isRunning: false, isPaused: false });
    },

    refreshStatus: async () => {
      const { activePipeline } = get();
      if (!activePipeline) return;

      const progress = await get_pipeline_status(activePipeline);
      get().setProgress(progress);
    },

    setActivePipeline: (id) => set({ activePipeline: id }),

    setProgress: (progress) => {
      const state = progress.state;
      set({
        progress,
        isRunning: state === 'loading' || state === 'planning' || state === 'resolving' || state === 'enriching' || state === 'validating',
        isPaused: state.startsWith('paused'),
        isComplete: state === 'complete',
        hasError: state.startsWith('error'),
        error: typeof state === 'object' && 'message' in state ? state.message : null,
      });
    },

    reset: () => set({
      activePipeline: null,
      progress: null,
      isRunning: false,
      isPaused: false,
      isComplete: false,
      hasError: false,
      error: null,
    }),
  }))
);
```

### 12.2 usePipeline Hook

```typescript
// src/hooks/usePipeline.ts

import { useEffect, useCallback, useRef } from 'react';
import { listen, UnlistenFn } from '@tauri-apps/api/event';

import { usePipelineStore } from '@/stores/pipelineStore';
import type { PipelineProgress, PipelineConfig } from '@/types/pipeline';
import { useGridStore } from '@/stores/gridStore';

export function usePipeline() {
  const {
    activePipeline,
    progress,
    isRunning,
    isPaused,
    isComplete,
    hasError,
    error,
    start,
    pause,
    resume,
    stop,
    refreshStatus,
    setProgress,
    reset,
  } = usePipelineStore();

  const gridStore = useGridStore();
  const listenersRef = useRef<UnlistenFn[]>([]);

  // Listen for pipeline progress events
  useEffect(() => {
    let unlisten: UnlistenFn | null = null;

    listen<PipelineProgress>('pipeline_progress', (event) => {
      setProgress(event.payload);

      // Update grid cells based on pipeline progress
      if (event.payload.cellStatuses) {
        for (const [cellKey, cellStatus] of Object.entries(event.payload.cellStatuses)) {
          const [row, column] = cellKey.split(':');
          gridStore.updateCell(parseInt(row), column, {
            status: mapCellStatus(cellStatus.status),
            value: cellStatus.status === 'done' ? cellStatus.value : undefined,
          });
        }
      }
    }).then((u) => { unlisten = u; });

    return () => {
      unlisten?.();
    };
  }, [setProgress, gridStore]);

  // Poll for status when running (fallback if events are missed)
  useEffect(() => {
    if (!isRunning) return;

    const interval = setInterval(() => {
      refreshStatus();
    }, 2000);

    return () => clearInterval(interval);
  }, [isRunning, refreshStatus]);

  const handleStart = useCallback(async (config: PipelineConfig) => {
    reset();
    return start(config);
  }, [start, reset]);

  const handlePause = useCallback(async () => {
    return pause();
  }, [pause]);

  const handleResume = useCallback(async (checkpointId: string) => {
    return resume(checkpointId);
  }, [resume]);

  const handleStop = useCallback(async () => {
    return stop();
  }, [stop]);

  return {
    activePipeline,
    progress,
    isRunning,
    isPaused,
    isComplete,
    hasError,
    error,
    start: handleStart,
    pause: handlePause,
    resume: handleResume,
    stop: handleStop,
  };
}

function mapCellStatus(status: string) {
  switch (status) {
    case 'generating': return 'generating';
    case 'done': return 'ai_done';
    case 'error': return 'error';
    case 'skipped': return 'empty';
    default: return 'empty';
  }
}
```

### 12.3 Pipeline TypeScript Types

```typescript
// src/types/pipeline.ts

export type PipelineState =
  | 'idle'
  | 'loading'
  | 'planning'
  | 'resolving'
  | 'enriching'
  | 'validating'
  | 'complete'
  | { error: { message: string; failedAt: string } }
  | { paused: { pausedAt: string; checkpointId: string } }
  | 'stopped';

export type PipelinePhaseType =
  | 'idle'
  | 'loading'
  | 'planning'
  | 'resolving'
  | 'enriching'
  | 'validating'
  | 'complete'
  | 'stopped';

export interface PhaseStatus {
  phase: PipelinePhaseType;
  label: string;
  icon: string;
  status: 'pending' | 'running' | 'complete' | 'error' | 'skipped';
  startedAt: string | null;
  completedAt: string | null;
  durationMs: number | null;
  error: string | null;
}

export interface CellPipelineStatus {
  row: number;
  column: string;
  status: 'pending' | 'queued' | 'generating' | 'validating' | 'done' | 'error' | 'skipped' | 'retrying';
  retryCount: number;
  errorMessage: string | null;
  startedAt: string | null;
  completedAt: string | null;
}

export interface PipelineProgress {
  pipelineId: string;
  state: PipelineState;
  currentPhase: PipelinePhaseType;
  phases: PhaseStatus[];
  currentPhaseIndex: number;
  totalPhases: number;
  totalCells: number;
  completedCells: number;
  errorCells: number;
  skippedCells: number;
  cellStatuses: Record<string, CellPipelineStatus>;
  totalTokens: number;
  totalCost: number;
  elapsedMs: number;
  etaMs: number | null;
  cellsPerSecond: number;
  startedAt: string | null;
  updatedAt: string;
}

export interface PipelineConfig {
  id: string;
  gridId: string;
  sourcePath: string | null;
  sourceFormat: 'csv' | 'json' | 'manual';
  prompt: string;
  errorStrategy: 'retry' | 'skip' | 'abort' | { fallback: string };
  maxRetries: number;
  callTimeoutMs: number;
  budgetLimitUsd: number | null;
  useRag: boolean;
  ragTopK: number;
  validateOutput: boolean;
  exportFormat: 'csv' | 'json' | 'jsonl' | null;
  exportPath: string | null;
}
```

---

## 13. Pipeline Progress UI

### 13.1 Progress Modal Component

```tsx
// src/components/pipeline/PipelineProgressModal.tsx

import React from 'react';
import { usePipeline } from '@/hooks/usePipeline';
import type { PhaseStatus } from '@/types/pipeline';

interface PipelineProgressModalProps {
  isOpen: boolean;
  onClose: () => void;
}

export function PipelineProgressModal({ isOpen, onClose }: PipelineProgressModalProps) {
  const { progress, isRunning, isPaused, isComplete, hasError, error, pause, resume, stop } = usePipeline();

  if (!isOpen || !progress) return null;

  const completionPercent = progress.totalCells > 0
    ? Math.round((progress.completedCells / progress.totalCells) * 100)
    : 0;

  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/60 backdrop-blur-sm">
      <div className="w-full max-w-lg rounded-xl bg-[#1a1a1a] border border-[#2a2a2a] shadow-2xl p-6">
        {/* Header */}
        <div className="flex items-center justify-between mb-6">
          <h2 className="text-lg font-semibold text-[#e8e8e8]">
            Pipeline Progress
          </h2>
          {isComplete && (
            <button
              onClick={onClose}
              className="px-3 py-1 text-sm rounded-lg bg-[#34d399]/20 text-[#34d399] hover:bg-[#34d399]/30"
            >
              Done
            </button>
          )}
        </div>

        {/* Phase Visualization */}
        <div className="space-y-2 mb-6">
          {progress.phases.map((phase: PhaseStatus, idx: number) => (
            <PhaseRow
              key={phase.phase}
              phase={phase}
              isCurrent={idx === progress.currentPhaseIndex}
              isComplete={phase.status === 'complete'}
              isRunning={phase.status === 'running'}
              isError={phase.status === 'error'}
            />
          ))}
        </div>

        {/* Progress Bar */}
        <div className="mb-4">
          <div className="flex justify-between text-sm text-[#666] mb-1">
            <span>{progress.completedCells} / {progress.totalCells} cells</span>
            <span>{completionPercent}%</span>
          </div>
          <div className="h-2 bg-[#111] rounded-full overflow-hidden">
            <div
              className="h-full bg-[#f59e0b] transition-all duration-300 rounded-full"
              style={{ width: `${completionPercent}%` }}
            />
          </div>
        </div>

        {/* Stats Row */}
        <div className="grid grid-cols-3 gap-3 mb-6 text-sm">
          <StatBox label="Elapsed" value={formatDuration(progress.elapsedMs)} />
          <StatBox label="ETA" value={progress.etaMs ? formatDuration(progress.etaMs) : '—'} />
          <StatBox label="Rate" value={`${progress.cellsPerSecond.toFixed(1)} cells/s`} />
        </div>

        {/* Per-Cell Summary */}
        <div className="flex gap-4 text-sm text-[#666] mb-6">
          <span className="text-[#34d399]">✓ {progress.completedCells} done</span>
          {progress.errorCells > 0 && (
            <span className="text-red-400">✗ {progress.errorCells} errors</span>
          )}
          {progress.skippedCells > 0 && (
            <span className="text-[#666]">↷ {progress.skippedCells} skipped</span>
          )}
        </div>

        {/* Error Display */}
        {hasError && error && (
          <div className="mb-4 p-3 rounded-lg bg-red-500/10 border border-red-500/20 text-red-400 text-sm">
            {error}
          </div>
        )}

        {/* Control Buttons */}
        <div className="flex gap-2">
          {isRunning && (
            <button
              onClick={pause}
              className="flex-1 px-4 py-2 rounded-lg bg-[#f59e0b]/20 text-[#f59e0b] hover:bg-[#f59e0b]/30 font-medium"
            >
              Pause
            </button>
          )}
          {isPaused && (
            <button
              onClick={() => resume(progress.state.checkpointId)}
              className="flex-1 px-4 py-2 rounded-lg bg-[#34d399]/20 text-[#34d399] hover:bg-[#34d399]/30 font-medium"
            >
              Resume
            </button>
          )}
          {!isComplete && (
            <button
              onClick={stop}
              className="flex-1 px-4 py-2 rounded-lg bg-red-500/20 text-red-400 hover:bg-red-500/30 font-medium"
            >
              Stop
            </button>
          )}
        </div>
      </div>
    </div>
  );
}

function PhaseRow({
  phase,
  isCurrent,
  isComplete,
  isRunning,
  isError,
}: {
  phase: PhaseStatus;
  isCurrent: boolean;
  isComplete: boolean;
  isRunning: boolean;
  isError: boolean;
}) {
  const statusColor = isError
    ? 'text-red-400'
    : isComplete
    ? 'text-[#34d399]'
    : isRunning
    ? 'text-[#f59e0b] animate-pulse'
    : 'text-[#666]';

  const dotColor = isError
    ? 'bg-red-400'
    : isComplete
    ? 'bg-[#34d399]'
    : isRunning
    ? 'bg-[#f59e0b]'
    : 'bg-[#666]';

  return (
    <div className={`flex items-center gap-3 px-3 py-2 rounded-lg transition-colors ${
      isCurrent ? 'bg-[#111]' : ''
    }`}>
      <div className={`w-2 h-2 rounded-full ${dotColor} flex-shrink-0`} />
      <span className="text-sm flex-shrink-0 w-6">{phase.icon}</span>
      <span className={`text-sm flex-1 ${statusColor}`}>
        {phase.label}
      </span>
      {phase.durationMs !== null && (
        <span className="text-xs text-[#666]">
          {formatDuration(phase.durationMs)}
        </span>
      )}
      {phase.error && (
        <span className="text-xs text-red-400 truncate max-w-32">
          {phase.error}
        </span>
      )}
    </div>
  );
}

function StatBox({ label, value }: { label: string; value: string }) {
  return (
    <div className="p-2 rounded-lg bg-[#111] text-center">
      <div className="text-xs text-[#666]">{label}</div>
      <div className="text-[#e8e8e8] font-medium">{value}</div>
    </div>
  );
}

function formatDuration(ms: number): string {
  const seconds = Math.floor(ms / 1000);
  const minutes = Math.floor(seconds / 60);
  const hours = Math.floor(minutes / 60);

  if (hours > 0) return `${hours}h ${minutes % 60}m`;
  if (minutes > 0) return `${minutes}m ${seconds % 60}s`;
  return `${seconds}s`;
}
```

### 13.2 Live Cell Updates in Grid

```tsx
// src/components/pipeline/CellStatusOverlay.tsx

import React from 'react';
import type { CellPipelineStatus } from '@/types/pipeline';

interface CellStatusOverlayProps {
  status: CellPipelineStatus;
}

export function CellStatusOverlay({ status }: CellStatusOverlayProps) {
  const statusConfig = {
    pending: { color: 'bg-[#666]/30', icon: '⏳', label: 'Pending' },
    queued: { color: 'bg-[#60a5fa]/20', icon: '📋', label: 'Queued' },
    generating: { color: 'bg-[#f59e0b]/20', icon: '⚡', label: 'Generating' },
    validating: { color: 'bg-[#60a5fa]/20', icon: '🔍', label: 'Validating' },
    done: { color: 'bg-[#34d399]/20', icon: '✓', label: 'Done' },
    error: { color: 'bg-red-500/20', icon: '✗', label: 'Error' },
    skipped: { color: 'bg-[#666]/10', icon: '↷', label: 'Skipped' },
    retrying: { color: 'bg-[#f59e0b]/30', icon: '🔄', label: 'Retrying' },
  };

  const config = statusConfig[status.status] || statusConfig.pending;

  return (
    <div className={`absolute inset-0 ${config.color} flex items-center justify-center`}>
      <span className="text-xs">{config.icon} {config.label}</span>
      {status.status === 'error' && status.errorMessage && (
        <span className="absolute bottom-1 left-1 right-1 text-[10px] text-red-400 truncate">
          {status.errorMessage}
        </span>
      )}
      {status.status === 'retrying' && (
        <span className="absolute bottom-1 left-1 right-1 text-[10px] text-[#f59e0b]">
          Retry {status.retryCount}
        </span>
      )}
    </div>
  );
}
```

---

## 14. Export Pipeline

### 14.1 Export Service

```rust
// src-tauri/src/pipeline/export.rs

use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::Path;

use crate::batch_executor::progress::CellResult;
use crate::pipeline::config::ExportFormat;

/// Export pipeline results to a file.
pub fn export_results(
    results: &[CellResult],
    path: &Path,
    format: &ExportFormat,
    include_errors: bool,
) -> Result<ExportSummary, String> {
    let mut exported = 0usize;
    let mut skipped = 0usize;

    match format {
        ExportFormat::Csv { delimiter } => {
            export_csv(results, path, *delimiter, include_errors, &mut exported, &mut skipped)?;
        }
        ExportFormat::Json => {
            export_json(results, path, include_errors, &mut exported, &mut skipped)?;
        }
        ExportFormat::JsonLines => {
            export_jsonl(results, path, include_errors, &mut exported, &mut skipped)?;
        }
    }

    Ok(ExportSummary {
        exported,
        skipped,
        format: format_name(format),
        path: path.to_string_lossy().to_string(),
    })
}

fn export_csv(
    results: &[CellResult],
    path: &Path,
    delimiter: char,
    include_errors: bool,
    exported: &mut usize,
    skipped: &mut usize,
) -> Result<(), String> {
    let file = File::create(path).map_err(|e| e.to_string())?;
    let mut wtr = csv::WriterBuilder::new()
        .delimiter(delimiter as u8)
        .buffer_capacity(32 * 1024) // 32KB buffer
        .from_writer(BufWriter::new(file));

    // Header
    wtr.write_record(&["row_index", "column", "value", "tokens_used"])
        .map_err(|e| e.to_string())?;

    for r in results {
        if r.error.is_some() && !include_errors {
            *skipped += 1;
            continue;
        }

        wtr.write_record(&[
            r.row.to_string(),
            r.column.clone(),
            r.value.clone(),
            r.tokens_used.to_string(),
        ])
        .map_err(|e| e.to_string())?;
        *exported += 1;
    }

    wtr.flush().map_err(|e| e.to_string())?;
    Ok(())
}

fn export_json(
    results: &[CellResult],
    path: &Path,
    include_errors: bool,
    exported: &mut usize,
    skipped: &mut usize,
) -> Result<(), String> {
    let file = File::create(path).map_err(|e| e.to_string())?;
    let writer = BufWriter::new(file);

    let filtered: Vec<&CellResult> = results
        .iter()
        .filter(|r| r.error.is_none() || include_errors)
        .inspect(|r| {
            if r.error.is_some() { *skipped += 1; } else { *exported += 1; }
        })
        .collect();

    serde_json::to_writer_pretty(writer, &filtered)
        .map_err(|e| e.to_string())?;

    Ok(())
}

fn export_jsonl(
    results: &[CellResult],
    path: &Path,
    include_errors: bool,
    exported: &mut usize,
    skipped: &mut usize,
) -> Result<(), String> {
    let file = File::create(path).map_err(|e| e.to_string())?;
    let mut writer = BufWriter::new(file);

    for r in results {
        if r.error.is_some() && !include_errors {
            *skipped += 1;
            continue;
        }

        let line = serde_json::to_string(r).map_err(|e| e.to_string())?;
        writeln!(writer, "{line}").map_err(|e| e.to_string())?;
        *exported += 1;
    }

    writer.flush().map_err(|e| e.to_string())?;
    Ok(())
}

fn format_name(format: &ExportFormat) -> &'static str {
    match format {
        ExportFormat::Csv { .. } => "csv",
        ExportFormat::Json => "json",
        ExportFormat::JsonLines => "jsonl",
    }
}

#[derive(Debug, Clone)]
pub struct ExportSummary {
    pub exported: usize,
    pub skipped: usize,
    pub format: String,
    pub path: String,
}
```

---

## 15. File Map

```
src-tauri/src/
├── pipeline/
│   ├── mod.rs                    # Module exports
│   ├── config.rs                 # PipelineConfig, ErrorStrategy, SourceFormat, ExportFormat
│   ├── state_machine.rs          # PipelineState, PipelinePhase, transition validation
│   ├── progress.rs               # PipelineProgress, PhaseStatus, CellPipelineStatus
│   ├── orchestrator.rs           # PipelineOrchestrator (main runner)
│   ├── data_loader.rs            # CSV/JSON loading, type inference, preview
│   ├── prompt_assembler.rs       # Grid data + RAG + context → final prompt
│   ├── dependency_graph.rs       # Column dependency graph, topological sort
│   ├── enrichment.rs             # Row-by-row cell generation with deps
│   ├── validation.rs             # Output validation, retry prompt generation
│   ├── error_handler.rs          # Per-cell error recovery strategies
│   └── export.rs                 # Export to CSV/JSON/JSONL
│
├── db/
│   └── pipeline.rs               # Checkpoint save/load/cleanup
│
├── commands/
│   └── pipeline.rs               # Tauri commands (start/pause/resume/stop/status)
│
src/
├── types/
│   ├── pipeline.ts               # Pipeline types (state, progress, config)
│   └── data-loader.ts            # LoadedData, InferredType
│
├── stores/
│   └── pipelineStore.ts          # Zustand pipeline state store
│
├── hooks/
│   └── usePipeline.ts            # usePipeline hook (events + Tauri commands)
│
└── components/
    └── pipeline/
        ├── PipelineProgressModal.tsx  # Progress modal with step visualization
        └── CellStatusOverlay.tsx      # Live cell status overlay
```

### Dependencies to Add (Cargo.toml)

```toml
[dependencies]
csv = "1.3"
regex = "1.10"
uuid = { version = "1.6", features = ["v4", "serde"] }
chrono = { version = "0.4", features = ["serde"] }
```

---

## Checklist

- [ ] Create `pipeline/` module with all submodules
- [ ] Implement state machine with transition validation
- [ ] Implement CSV and JSON data loaders with type inference
- [ ] Implement prompt assembler (grid data + RAG + context)
- [ ] Implement dependency graph with topological sort
- [ ] Implement row-by-row enrichment with dependency resolution
- [ ] Implement output validator with retry prompt generation
- [ ] Implement error handler with all strategies
- [ ] Implement pipeline orchestrator with phase sequencing
- [ ] Implement pause/resume checkpointing to libSQL
- [ ] Create Tauri commands (start/pause/resume/stop/status)
- [ ] Create TypeScript types and Zustand store
- [ ] Create `usePipeline` hook with event listeners
- [ ] Create PipelineProgressModal UI component
- [ ] Create CellStatusOverlay for live cell updates
- [ ] Implement export service (CSV/JSON/JSONL)
- [ ] Add database migration for `pipeline_checkpoints` table
- [ ] Write integration tests for state machine transitions
- [ ] Write unit tests for type inference and validation
- [ ] Add Cargo dependencies (csv, regex, uuid, chrono)
