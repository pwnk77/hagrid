# P2-2: Planner Agent — Structured Execution Plan Generator

> **Priority:** P2 · **Status:** Ready to Implement · **Date:** 2026-05-14
>
> The Planner agent is the first stage in the 3-agent pipeline. It receives the user
> prompt + grid schema and produces a structured execution plan that drives all
> subsequent agents. Uses **Claude Sonnet 4** via OpenRouter for highest-quality reasoning.

---

## 1. Architecture Overview

```
┌─────────────────────────────────────────────────────────┐
│                     USER PROMPT                          │
│  "Based on @Industry generate a @CompanyName and        │
│   @EstimatedBudget for 50 B2B SaaS companies"           │
└─────────────────────────────────────────────────────────┘
                          │
                          ▼
┌─────────────────────────────────────────────────────────┐
│  ParsedPrompt (@mentions, operation, constraints)       │
│  SchemaMap (columns, types, sample values)              │
│  Context Sources (RAG summaries)                        │
└─────────────────────────────────────────────────────────┘
                          │
                          ▼
┌─────────────────────────────────────────────────────────┐
│           PLANNER AGENT (Claude Sonnet 4)               │
│                                                         │
│  Model: anthropic/claude-sonnet-4                       │
│  Temp: 0.2 | Max tokens: 2048                          │
│  Fallbacks: openai/gpt-4o, google/gemini-2.0-flash     │
│                                                         │
│  Input: PlannerInput (JSON)                             │
│  Output: PlannerOutput (JSON via structured output)     │
└─────────────────────────────────────────────────────────┘
                          │
                          ▼
┌─────────────────────────────────────────────────────────┐
│  PlannerOutput → SchemaResolver → PromptWriter → Batch  │
│  (operation_type, target_columns, execution_steps,      │
│   dependencies, batch_size, cost estimate)              │
└─────────────────────────────────────────────────────────┘
```

**Position in pipeline:**

```
Orchestrator
  └── AgentPipeline
        ├── Planner (P2-2)  ←──────── THIS COMPONENT
        ├── SchemaResolver (P2-3)
        └── BatchExecutor  (P3)
```

---

## 2. PlannerInput — Data Structure

The input to the Planner agent contains everything it needs to understand the
current grid state and the user's intent.

### Rust Definition

```rust
/// Complete input for the Planner agent.
/// Serialized to JSON and sent as the user message to the LLM.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlannerInput {
    /// The raw user prompt with @mentions intact.
    pub user_prompt: String,

    /// Parsed @mentions extracted by the MentionParser (P2-1).
    pub parsed_mentions: Vec<MentionRef>,

    /// Grid metadata — name, row count, total columns, creation date.
    pub grid_metadata: GridMetadata,

    /// Full column schemas with types, sample values, and null counts.
    pub column_schemas: Vec<ColumnSchema>,

    /// Sample existing rows (first 3) for context.
    /// Each entry maps column_name → cell_value.
    pub sample_rows: Vec<HashMap<String, String>>,

    /// Summary of available context sources (RAG, web, documents).
    /// Does NOT include full chunks — only metadata.
    pub context_sources: Vec<ContextSourceSummary>,

    /// User-configurable constraints (optional).
    pub constraints: PlannerConstraints,
}

/// A resolved @mention from the parsed prompt.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MentionRef {
    /// Column name as written in the prompt (e.g., "Industry").
    pub name: String,
    /// Whether this column exists in the current grid schema.
    pub exists_in_schema: bool,
    /// If exists, the resolved column ID.
    pub column_id: Option<String>,
    /// Role in the operation: source (input) or target (output).
    pub role: MentionRole,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MentionRole {
    /// Existing column used as input/reference.
    Source,
    /// Column to be populated (new or existing).
    Target,
    /// Column used both as input and output.
    Both,
}

/// High-level grid metadata.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GridMetadata {
    pub grid_id: String,
    pub grid_name: String,
    pub row_count: usize,
    pub column_count: usize,
}

/// Complete schema for a single column.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ColumnSchema {
    pub id: String,
    pub name: String,
    pub col_type: ColumnType,
    /// Number of unique non-null values.
    pub unique_value_count: usize,
    /// First 3 non-null values for context.
    pub sample_values: Vec<String>,
    /// How many cells are empty/null.
    pub null_count: usize,
    /// Current cell status distribution.
    pub status_distribution: HashMap<String, usize>,
    /// Columns this depends on (from prior generations).
    pub depends_on: Vec<String>,
    /// Existing generation prompt, if any.
    pub generation_prompt: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ColumnType {
    String,
    Number,
    Boolean,
    Enum,
    Date,
    Email,
    Url,
    Json,
}

/// Context source available for RAG injection.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ContextSourceSummary {
    /// Source identifier (e.g., "web:b2b-saas-trends", "doc:industry-report.pdf").
    pub id: String,
    /// Human-readable name.
    pub name: String,
    /// Type of source.
    pub source_type: ContextSourceType,
    /// Number of chunks available.
    pub chunk_count: usize,
    /// Brief description of content.
    pub description: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ContextSourceType {
    WebScrape,
    Document,
    UserNote,
    ApiResponse,
}

/// User-configurable constraints for planning.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlannerConstraints {
    /// Maximum acceptable cost in USD for this generation. None = no limit.
    pub max_cost_usd: Option<f64>,
    /// Maximum number of rows to process. None = use all rows.
    pub max_rows: Option<usize>,
    /// Specific row indices to process. Overrides max_rows.
    pub target_rows: Option<Vec<usize>>,
    /// Force a specific batch strategy.
    pub force_strategy: Option<BatchStrategyType>,
    /// Whether to use RAG context.
    pub use_rag: bool,
}

impl Default for PlannerConstraints {
    fn default() -> Self {
        Self {
            max_cost_usd: Some(1.0),
            max_rows: None,
            target_rows: None,
            force_strategy: None,
            use_rag: true,
        }
    }
}
```

### TypeScript Definition

```typescript
// src/types/planner.ts

export interface MentionRef {
  name: string;
  exists_in_schema: boolean;
  column_id?: string;
  role: 'source' | 'target' | 'both';
}

export interface GridMetadata {
  grid_id: string;
  grid_name: string;
  row_count: number;
  column_count: number;
}

export type ColumnType =
  | 'string'
  | 'number'
  | 'boolean'
  | 'enum'
  | 'date'
  | 'email'
  | 'url'
  | 'json';

export interface ColumnSchema {
  id: string;
  name: string;
  col_type: ColumnType;
  unique_value_count: number;
  sample_values: string[];
  null_count: number;
  status_distribution: Record<string, number>;
  depends_on: string[];
  generation_prompt?: string;
}

export type ContextSourceType =
  | 'web_scrape'
  | 'document'
  | 'user_note'
  | 'api_response';

export interface ContextSourceSummary {
  id: string;
  name: string;
  source_type: ContextSourceType;
  chunk_count: number;
  description: string;
}

export interface PlannerConstraints {
  max_cost_usd?: number;
  max_rows?: number;
  target_rows?: number[];
  force_strategy?: BatchStrategyType;
  use_rag: boolean;
}

export interface PlannerInput {
  user_prompt: string;
  parsed_mentions: MentionRef[];
  grid_metadata: GridMetadata;
  column_schemas: ColumnSchema[];
  sample_rows: Record<string, string>[];
  context_sources: ContextSourceSummary[];
  constraints: PlannerConstraints;
}
```

---

## 3. PlannerOutput — Structured Execution Plan

The output is a structured JSON plan that the SchemaResolver and BatchExecutor consume.

### Rust Definition

```rust
/// The execution plan produced by the Planner agent.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlannerOutput {
    /// High-level operation classification.
    pub operation_type: OperationType,

    /// Columns that will be written to (targets).
    pub target_columns: Vec<ColumnPlan>,

    /// Columns referenced as inputs (sources).
    pub source_columns: Vec<String>,

    /// Column-level dependency graph.
    /// Maps target column name → list of column names it depends on.
    pub dependencies: HashMap<String, Vec<String>>,

    /// Recommended batch strategy and parameters.
    pub batch_strategy: BatchStrategy,

    /// Estimated cost breakdown.
    pub estimated_cost: CostEstimate,

    /// Whether RAG context should be fetched.
    pub needs_rag: bool,

    /// RAG query to use if needs_rag is true.
    pub rag_query: Option<String>,

    /// Whether SQL queries are needed before generation.
    pub needs_sql: bool,

    /// SQL description if needs_sql is true (for SQL Generator).
    pub sql_description: Option<String>,

    /// Ordered list of execution steps.
    pub execution_steps: Vec<ExecutionStep>,

    /// Human-readable explanation of the plan.
    pub explanatory_note: String,

    /// Validation warnings (non-fatal issues the user should know about).
    pub warnings: Vec<String>,
}

/// High-level operation classification.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OperationType {
    /// Generate new data for empty or new columns.
    Generate,
    /// Transform existing column values (rewrite based on rule).
    Transform,
    /// Enrich existing data with additional information.
    Enrich,
    /// Classify/categorize existing values.
    Classify,
    /// Extract specific information from text columns.
    Extract,
    /// Summarize or aggregate data.
    Summarize,
    /// Filter rows based on criteria.
    Filter,
}

/// Plan for a single target column.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ColumnPlan {
    /// Column name.
    pub name: String,
    /// Inferred or existing column type.
    pub col_type: ColumnType,
    /// Whether this column already exists in the schema.
    pub is_new_column: bool,
    /// Per-cell generation prompt template.
    /// Uses {ColumnName} syntax for variable interpolation.
    pub generation_prompt: String,
    /// Whether rows can be generated in parallel for this column.
    pub batchable: bool,
    /// Estimated tokens consumed per cell (input + output).
    pub estimated_tokens_per_cell: usize,
    /// Output format hint for the Batch Executor.
    pub output_format: OutputFormatHint,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OutputFormatHint {
    /// Plain text value.
    PlainText,
    /// Strictly a number.
    Number,
    /// Strictly a boolean (true/false).
    Boolean,
    /// JSON object with specific keys.
    JsonObject,
    /// List of items (comma-separated).
    List,
    /// Date in ISO format.
    Date,
}

/// Batch execution strategy recommendation.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BatchStrategy {
    /// Strategy type.
    pub strategy_type: BatchStrategyType,
    /// Recommended batch size (rows per batch).
    pub batch_size: usize,
    /// Recommended concurrency (parallel workers).
    pub concurrency: usize,
    /// Whether rows are independent (parallel-safe).
    pub rows_independent: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BatchStrategyType {
    /// Rows are independent — parallel dispatch.
    ParallelRows,
    /// Rows build on previous row — sequential.
    Sequential,
    /// Generate entire column at once (single LLM call).
    ColumnWise,
    /// ColumnA must finish before ColumnB (column dependency chain).
    ColumnDependencyChain,
}

/// Estimated cost breakdown.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CostEstimate {
    /// Estimated total input tokens.
    pub total_input_tokens: usize,
    /// Estimated total output tokens.
    pub total_output_tokens: usize,
    /// Estimated total tokens.
    pub total_tokens: usize,
    /// Estimated cost in USD.
    pub estimated_cost_usd: f64,
    /// Cost per cell in USD.
    pub cost_per_cell: f64,
}

/// A single step in the execution plan.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExecutionStep {
    /// Step number (1-indexed).
    pub step_number: usize,
    /// Human-readable description.
    pub description: String,
    /// Step type.
    pub step_type: ExecutionStepType,
    /// Columns involved in this step.
    pub columns: Vec<String>,
    /// Estimated rows affected.
    pub rows_affected: usize,
    /// Whether this step depends on a previous step completing.
    pub depends_on_steps: Vec<usize>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExecutionStepType {
    /// Fetch RAG context from vector store.
    FetchRagContext,
    /// Execute SQL query against libSQL.
    ExecuteSql,
    /// Create new column(s) in schema.
    CreateColumns,
    /// Generate data for target columns.
    GenerateColumns,
    /// Validate generated data.
    ValidateResults,
    /// Persist results to database.
    PersistResults,
}
```

### TypeScript Definition

```typescript
// src/types/planner.ts (continued)

export type OperationType =
  | 'generate'
  | 'transform'
  | 'enrich'
  | 'classify'
  | 'extract'
  | 'summarize'
  | 'filter';

export type OutputFormatHint =
  | 'plain_text'
  | 'number'
  | 'boolean'
  | 'json_object'
  | 'list'
  | 'date';

export interface ColumnPlan {
  name: string;
  col_type: ColumnType;
  is_new_column: boolean;
  generation_prompt: string;
  batchable: boolean;
  estimated_tokens_per_cell: number;
  output_format: OutputFormatHint;
}

export type BatchStrategyType =
  | 'parallel_rows'
  | 'sequential'
  | 'column_wise'
  | 'column_dependency_chain';

export interface BatchStrategy {
  strategy_type: BatchStrategyType;
  batch_size: number;
  concurrency: number;
  rows_independent: boolean;
}

export interface CostEstimate {
  total_input_tokens: number;
  total_output_tokens: number;
  total_tokens: number;
  estimated_cost_usd: number;
  cost_per_cell: number;
}

export type ExecutionStepType =
  | 'fetch_rag_context'
  | 'execute_sql'
  | 'create_columns'
  | 'generate_columns'
  | 'validate_results'
  | 'persist_results';

export interface ExecutionStep {
  step_number: number;
  description: string;
  step_type: ExecutionStepType;
  columns: string[];
  rows_affected: number;
  depends_on_steps: number[];
}

export interface PlannerOutput {
  operation_type: OperationType;
  target_columns: ColumnPlan[];
  source_columns: string[];
  dependencies: Record<string, string[]>;
  batch_strategy: BatchStrategy;
  estimated_cost: CostEstimate;
  needs_rag: boolean;
  rag_query?: string;
  needs_sql: boolean;
  sql_description?: string;
  execution_steps: ExecutionStep[];
  explanatory_note: string;
  warnings: string[];
}
```

---

## 4. System Prompt Template

This is the complete system prompt given to the Planner agent. It is stored as a
constant in Rust and passed as the `system` message.

```rust
/// System prompt for the Planner agent.
pub const PLANNER_SYSTEM_PROMPT: &str = r#"
You are the Planner agent for hagrid, a structured data generation grid application.
Your job is to analyze the user's prompt against the current grid schema and produce
a detailed, actionable execution plan.

## HOW TO READ THE INPUT

The input JSON contains:
- `user_prompt`: The raw prompt the user typed, with @mentions.
- `parsed_mentions`: Already-extracted @mentions with their roles (source/target).
- `grid_metadata`: Name, row count, column count of the current grid.
- `column_schemas`: Full schema for every column, including types and sample values.
- `sample_rows`: The first 3 rows of existing data for context.
- `context_sources`: Available RAG sources (web scrapes, documents, notes).
- `constraints`: User-configurable limits (max cost, max rows, RAG toggle).

## YOUR TASK

Analyze the input and produce a structured JSON plan with these sections:

### 1. Operation Classification
Determine the operation type from the user's intent:
- **generate**: Create new data for empty or new columns (most common)
- **transform**: Rewrite existing column values based on a rule
- **enrich**: Add supplementary information to existing data
- **classify**: Categorize or tag existing values
- **extract**: Pull specific information from text columns
- **summarize**: Aggregate or condense data
- **filter**: Select rows matching criteria

### 2. Column Analysis
For each @mention:
- If the column EXISTS in the schema → it's a source or reference
- If the column DOES NOT exist → it's a new target column; infer its type
- Determine dependencies: which target columns depend on which source columns
  Example: If prompt says "Based on @Industry generate @CompanyName",
  then CompanyName depends on Industry

### 3. Execution Steps
Create an ordered list of steps. Standard sequence:
1. Fetch RAG context (if needs_rag is true)
2. Execute SQL queries (if needs_sql is true)
3. Create new columns (if any target columns are new)
4. Generate data for target columns
5. Validate results
6. Persist results

### 4. Batch Strategy
Choose the optimal batch strategy:
- **parallel_rows**: Rows are independent. Best for most generation tasks.
  Use batch_size=10, concurrency=5 for typical grids.
- **sequential**: Each row builds on the previous row (e.g., numbering, running totals).
  Use batch_size=1, concurrency=1.
- **column_wise**: Generate an entire column in one LLM call. Use for simple
  transformations on small grids (< 20 rows).
- **column_dependency_chain**: ColumnA must be fully generated before ColumnB
  can start (e.g., CompanyName must exist before EstimatedBudget can reference it).
  Process columns in dependency order, with parallel_rows within each column.

### 5. Cost Estimation
Estimate token costs:
- Input tokens: system prompt (~200) + column schemas (~50 per column)
  + sample rows (~100 per row) + per-cell prompt (~100-300)
- Output tokens: per-cell response (~30-100)
- Total = (input + output) × rows_to_process
- Use Claude Sonnet 4 rates: $3/M input, $15/M output tokens

### 6. RAG Decision
Set needs_rag=true if:
- The task requires external knowledge (company info, industry data, web research)
- Context sources are available and relevant to the prompt
- The prompt asks for information not derivable from existing grid data

Set needs_rag=false if:
- The task is purely structural (formatting, type conversion)
- All needed information is in the existing grid columns

## RULES

1. @mentions refer to column names. "Based on @Industry" means use the Industry column.
2. If a target column is NEW, set is_new_column=true and infer its type from context.
3. If a target column EXISTS but is empty/partially filled, set is_new_column=false.
4. Always create generation_prompt as a per-cell template using {ColumnName} placeholders.
5. Be conservative with cost estimates — overestimate rather than underestimate.
6. If the user specifies a quantity (e.g., "50 companies"), use that as rows_to_process.
7. If no quantity is specified, use grid_metadata.row_count.
8. If estimated_cost_usd exceeds constraints.max_cost_usd, note it in warnings
   but still produce the plan — the Orchestrator will decide whether to proceed.
9. Dependencies must form a DAG — no circular dependencies.
10. If the plan is impossible (e.g., references a column that doesn't exist and
    can't be inferred), note it in warnings and do your best.

## OUTPUT FORMAT

Respond with ONLY a valid JSON object matching the PlannerOutput schema.
Do NOT include markdown code fences, explanations, or any text outside the JSON.
"#;
```

---

## 5. JSON Schema for Structured Output

This schema is passed to `LlmRouter.generate_cell()` via `JsonSchemaConfig` to
enforce that the Planner returns valid structured output.

```rust
/// Build the JSON schema config for Planner structured output.
pub fn planner_output_schema() -> JsonSchemaConfig {
    JsonSchemaConfig {
        name: "PlannerOutput".to_string(),
        strict: true,
        schema: serde_json::from_value(serde_json::json!({
            "type": "object",
            "properties": {
                "operation_type": {
                    "type": "string",
                    "enum": [
                        "generate", "transform", "enrich",
                        "classify", "extract", "summarize", "filter"
                    ]
                },
                "target_columns": {
                    "type": "array",
                    "items": {
                        "type": "object",
                        "properties": {
                            "name": { "type": "string" },
                            "col_type": {
                                "type": "string",
                                "enum": [
                                    "string", "number", "boolean",
                                    "enum", "date", "email", "url", "json"
                                ]
                            },
                            "is_new_column": { "type": "boolean" },
                            "generation_prompt": { "type": "string" },
                            "batchable": { "type": "boolean" },
                            "estimated_tokens_per_cell": { "type": "integer" },
                            "output_format": {
                                "type": "string",
                                "enum": [
                                    "plain_text", "number", "boolean",
                                    "json_object", "list", "date"
                                ]
                            }
                        },
                        "required": [
                            "name", "col_type", "is_new_column",
                            "generation_prompt", "batchable",
                            "estimated_tokens_per_cell", "output_format"
                        ],
                        "additionalProperties": false
                    }
                },
                "source_columns": {
                    "type": "array",
                    "items": { "type": "string" }
                },
                "dependencies": {
                    "type": "object",
                    "additionalProperties": {
                        "type": "array",
                        "items": { "type": "string" }
                    }
                },
                "batch_strategy": {
                    "type": "object",
                    "properties": {
                        "strategy_type": {
                            "type": "string",
                            "enum": [
                                "parallel_rows", "sequential",
                                "column_wise", "column_dependency_chain"
                            ]
                        },
                        "batch_size": { "type": "integer", "minimum": 1 },
                        "concurrency": { "type": "integer", "minimum": 1 },
                        "rows_independent": { "type": "boolean" }
                    },
                    "required": [
                        "strategy_type", "batch_size",
                        "concurrency", "rows_independent"
                    ],
                    "additionalProperties": false
                },
                "estimated_cost": {
                    "type": "object",
                    "properties": {
                        "total_input_tokens": { "type": "integer" },
                        "total_output_tokens": { "type": "integer" },
                        "total_tokens": { "type": "integer" },
                        "estimated_cost_usd": { "type": "number" },
                        "cost_per_cell": { "type": "number" }
                    },
                    "required": [
                        "total_input_tokens", "total_output_tokens",
                        "total_tokens", "estimated_cost_usd", "cost_per_cell"
                    ],
                    "additionalProperties": false
                },
                "needs_rag": { "type": "boolean" },
                "rag_query": { "type": ["string", "null"] },
                "needs_sql": { "type": "boolean" },
                "sql_description": { "type": ["string", "null"] },
                "execution_steps": {
                    "type": "array",
                    "items": {
                        "type": "object",
                        "properties": {
                            "step_number": { "type": "integer" },
                            "description": { "type": "string" },
                            "step_type": {
                                "type": "string",
                                "enum": [
                                    "fetch_rag_context", "execute_sql",
                                    "create_columns", "generate_columns",
                                    "validate_results", "persist_results"
                                ]
                            },
                            "columns": {
                                "type": "array",
                                "items": { "type": "string" }
                            },
                            "rows_affected": { "type": "integer" },
                            "depends_on_steps": {
                                "type": "array",
                                "items": { "type": "integer" }
                            }
                        },
                        "required": [
                            "step_number", "description", "step_type",
                            "columns", "rows_affected", "depends_on_steps"
                        ],
                        "additionalProperties": false
                    }
                },
                "explanatory_note": { "type": "string" },
                "warnings": {
                    "type": "array",
                    "items": { "type": "string" }
                }
            },
            "required": [
                "operation_type", "target_columns", "source_columns",
                "dependencies", "batch_strategy", "estimated_cost",
                "needs_rag", "needs_sql", "execution_steps",
                "explanatory_note", "warnings"
            ],
            "additionalProperties": false
        })).expect("planner schema is static and valid"),
    }
}
```

---

## 6. PlannerAgent Struct and run() Method

### Rust Implementation

```rust
use openrouter_api::models::structured::JsonSchemaConfig;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use thiserror::Error;

use crate::llm_router::{AgentKind, LlmRouter, LlmError};

// ─── Planner Errors ──────────────────────────────────────────────────────────

#[derive(Error, Debug)]
pub enum PlannerError {
    #[error("LLM error: {0}")]
    Llm(#[from] LlmError),

    #[error("Invalid plan: {reason}")]
    InvalidPlan { reason: String },

    #[error("Missing columns referenced in plan: {columns:?}")]
    MissingColumns { columns: Vec<String> },

    #[error("Estimated cost ${cost:.4} exceeds budget ${budget:.4}")]
    CostExceeded { cost: f64, budget: f64 },

    #[error("Circular dependency detected among columns: {chain:?}")]
    CircularDependency { chain: Vec<String> },

    #[error("Target column '{name}' has no generation prompt")]
    MissingGenerationPrompt { name: String },

    #[error("Batch strategy incompatible with dependencies: {detail}")]
    StrategyConflict { detail: String },

    #[error("No target columns identified — prompt cannot generate any data")]
    NoTargets,
}

pub type PlannerResult<T> = Result<T, PlannerError>;

// ─── PlannerAgent ────────────────────────────────────────────────────────────

/// The Planner agent — first stage in the agent pipeline.
///
/// Receives user prompt + grid schema → produces structured execution plan.
pub struct PlannerAgent {
    /// LLM router for calling the model.
    llm_router: LlmRouter,
    /// System prompt text.
    system_prompt: String,
    /// JSON schema for structured output.
    response_schema: JsonSchemaConfig,
}

impl PlannerAgent {
    /// Create a new PlannerAgent with the given LLM router.
    pub fn new(llm_router: LlmRouter) -> Self {
        Self {
            llm_router,
            system_prompt: PLANNER_SYSTEM_PROMPT.trim().to_string(),
            response_schema: planner_output_schema(),
        }
    }

    /// Create with a custom system prompt.
    pub fn with_system_prompt(llm_router: LlmRouter, system_prompt: String) -> Self {
        Self {
            llm_router,
            system_prompt,
            response_schema: planner_output_schema(),
        }
    }

    /// Run the Planner agent with the given input.
    ///
    /// This serializes the input to JSON, sends it to Claude Sonnet 4 via
    /// LlmRouter, and deserializes the structured output into PlannerOutput.
    ///
    /// After receiving the response, it runs validation checks before returning.
    pub async fn run(&self, input: &PlannerInput) -> PlannerResult<PlannerOutput> {
        // Serialize input to JSON for the LLM
        let user_message = serde_json::to_string(input)
            .map_err(|e| PlannerError::InvalidPlan {
                reason: format!("Failed to serialize PlannerInput: {e}"),
            })?;

        // Call LLM via LlmRouter.generate_cell with structured output
        let output: PlannerOutput = self
            .llm_router
            .generate_cell::<PlannerOutput>(
                "planner",
                &self.system_prompt,
                &user_message,
                self.response_schema.clone(),
            )
            .await?;

        // Validate the plan before returning
        self.validate_plan(&output, input)?;

        // Check cost constraint
        self.check_cost(&output, input)?;

        // Check for missing columns
        self.check_missing_columns(&output, input)?;

        // Check for circular dependencies
        self.check_circular_deps(&output)?;

        Ok(output)
    }

    /// Validate the overall plan structure.
    fn validate_plan(
        &self,
        plan: &PlannerOutput,
        _input: &PlannerInput,
    ) -> PlannerResult<()> {
        // Must have at least one target column
        if plan.target_columns.is_empty() {
            return Err(PlannerError::NoTargets);
        }

        // Each target column must have a generation prompt
        for col in &plan.target_columns {
            if col.generation_prompt.trim().is_empty() {
                return Err(PlannerError::MissingGenerationPrompt {
                    name: col.name.clone(),
                });
            }
        }

        // Batch strategy must have valid parameters
        if plan.batch_strategy.batch_size < 1 {
            return Err(PlannerError::InvalidPlan {
                reason: "batch_size must be >= 1".to_string(),
            });
        }
        if plan.batch_strategy.concurrency < 1 {
            return Err(PlannerError::InvalidPlan {
                reason: "concurrency must be >= 1".to_string(),
            });
        }

        // Execution steps must be ordered and reference valid step numbers
        let step_count = plan.execution_steps.len();
        for (i, step) in plan.execution_steps.iter().enumerate() {
            if step.step_number != i + 1 {
                return Err(PlannerError::InvalidPlan {
                    reason: format!(
                        "Execution step {} has step_number {} (expected {})",
                        i, step.step_number, i + 1
                    ),
                });
            }
            for dep in &step.depends_on_steps {
                if *dep >= step.step_number {
                    return Err(PlannerError::InvalidPlan {
                        reason: format!(
                            "Step {} depends on step {} (future step)",
                            step.step_number, dep
                        ),
                    });
                }
            }
        }

        // Dependency graph must reference known columns
        let all_target_names: std::collections::HashSet<&str> =
            plan.target_columns.iter().map(|c| c.name.as_str()).collect();
        let all_source_names: std::collections::HashSet<&str> =
            plan.source_columns.iter().map(|s| s.as_str()).collect();
        let all_known: std::collections::HashSet<&str> =
            all_target_names.union(&all_source_names).copied().collect();

        for (target, deps) in &plan.dependencies {
            if !all_known.contains(target.as_str()) {
                return Err(PlannerError::InvalidPlan {
                    reason: format!(
                        "Dependency references unknown target column: {target}"
                    ),
                });
            }
            for dep in deps {
                if !all_known.contains(dep.as_str()) {
                    return Err(PlannerError::InvalidPlan {
                        reason: format!(
                            "Dependency for '{target}' references unknown column: {dep}"
                        ),
                    });
                }
            }
        }

        Ok(())
    }

    /// Check if estimated cost exceeds user budget.
    fn check_cost(
        &self,
        plan: &PlannerOutput,
        input: &PlannerInput,
    ) -> PlannerResult<()> {
        if let Some(max_cost) = input.constraints.max_cost_usd {
            if plan.estimated_cost.estimated_cost_usd > max_cost {
                return Err(PlannerError::CostExceeded {
                    cost: plan.estimated_cost.estimated_cost_usd,
                    budget: max_cost,
                });
            }
        }
        Ok(())
    }

    /// Check that all columns referenced in the plan exist in the input.
    fn check_missing_columns(
        &self,
        plan: &PlannerOutput,
        input: &PlannerInput,
    ) -> PlannerResult<()> {
        let existing_names: std::collections::HashSet<&str> = input
            .column_schemas
            .iter()
            .map(|c| c.name.as_str())
            .collect();

        let mut missing = Vec::new();

        // Check source columns
        for src in &plan.source_columns {
            // Source columns should exist, but new targets are ok
            let is_new_target = plan
                .target_columns
                .iter()
                .any(|tc| tc.name == *src && tc.is_new_column);
            if !existing_names.contains(src.as_str()) && !is_new_target {
                missing.push(src.clone());
            }
        }

        // Check dependency references
        for (_target, deps) in &plan.dependencies {
            for dep in deps {
                let is_new_target = plan
                    .target_columns
                    .iter()
                    .any(|tc| tc.name == *dep && tc.is_new_column);
                if !existing_names.contains(dep.as_str()) && !is_new_target {
                    if !missing.contains(dep) {
                        missing.push(dep.clone());
                    }
                }
            }
        }

        if !missing.is_empty() {
            return Err(PlannerError::MissingColumns { columns: missing });
        }

        Ok(())
    }

    /// Check for circular dependencies in the column dependency graph.
    fn check_circular_deps(&self, plan: &PlannerOutput) -> PlannerResult<()> {
        // Simple DFS cycle detection
        let mut visited = std::collections::HashSet::new();
        let mut rec_stack = std::collections::HashSet::new();

        fn has_cycle<'a>(
            node: &'a str,
            deps: &'a HashMap<String, Vec<String>>,
            visited: &mut std::collections::HashSet<&'a str>,
            rec_stack: &mut std::collections::HashSet<&'a str>,
            chain: &mut Vec<String>,
        ) -> bool {
            visited.insert(node);
            rec_stack.insert(node);
            chain.push(node.to_string());

            if let Some(neighbors) = deps.get(node) {
                for neighbor in neighbors {
                    if !visited.contains(neighbor.as_str()) {
                        if has_cycle(neighbor, deps, visited, rec_stack, chain) {
                            return true;
                        }
                    } else if rec_stack.contains(neighbor.as_str()) {
                        chain.push(neighbor.clone());
                        return true;
                    }
                }
            }

            rec_stack.remove(node);
            chain.pop();
            false
        }

        for col_name in plan.dependencies.keys() {
            if !visited.contains(col_name.as_str()) {
                let mut chain = Vec::new();
                if has_cycle(
                    col_name,
                    &plan.dependencies,
                    &mut visited,
                    &mut rec_stack,
                    &mut chain,
                ) {
                    return Err(PlannerError::CircularDependency { chain });
                }
            }
        }

        Ok(())
    }
}
```

---

## 7. Integration with LlmRouter

The Planner agent calls the LLM through `LlmRouter.generate_cell()` with the
`AgentKind::Planner` configuration. Here is how the full call flow works:

### Call Flow

```
PlannerAgent::run(input)
    │
    ├─ 1. Serialize PlannerInput → JSON string
    │
    ├─ 2. LlmRouter.generate_cell::<PlannerOutput>(
    │       agent: "planner",
    │       system_prompt: PLANNER_SYSTEM_PROMPT,
    │       user_prompt: <serialized input JSON>,
    │       schema: planner_output_schema(),
    │   )
    │
    ├─ 3. LlmRouter.resolve("planner") → AgentKind::Planner
    │   → AgentModelConfig::for_agent(&AgentKind::Planner)
    │   → primary: "anthropic/claude-sonnet-4"
    │   → fallbacks: ["openai/gpt-4o", "google/gemini-2.0-flash"]
    │   → temperature: 0.2, max_tokens: 2048
    │
    ├─ 4. Try primary model first:
    │   └─ structured_api.generate::<PlannerOutput>(model, messages, schema)
    │
    ├─ 5. If primary fails → try fallbacks in order
    │
    ├─ 6. Deserialize response → PlannerOutput
    │
    └─ 7. Validate plan → return or raise PlannerError
```

### Updated AgentModelConfig for Planner

The existing `AgentModelConfig::for_agent` in P1-1 uses `claude-3.5-sonnet`.
Update it to use Claude Sonnet 4:

```rust
// In AgentModelConfig::for_agent(&AgentKind::Planner):
AgentKind::Planner => Self {
    // Updated to Claude Sonnet 4 (model-selection.html spec)
    primary: "anthropic/claude-sonnet-4".to_string(),
    fallbacks: vec![
        "openai/gpt-4o".to_string(),
        "google/gemini-2.0-flash".to_string(),
    ],
    provider_prefs: ProviderPreferences::new()
        .with_order(vec![
            "Anthropic".to_string(),
            "OpenAI".to_string(),
            "Google DeepMind".to_string(),
        ])
        .with_allow_fallbacks(true)
        .with_data_collection(DataCollection::Deny),
    temperature: Some(0.2),    // Low temp for deterministic planning
    max_tokens: Some(4096),    // Enough for complex plans
    stream: false,             // Planner doesn't need streaming
},
```

### Usage Example

```rust
// In the Orchestrator:

let llm_router = LlmRouter::production(api_key, "Hagrid", "https://hagrid.app")?;
let planner = PlannerAgent::new(llm_router);

// Build the input from grid state
let input = PlannerInput {
    user_prompt: "Based on @Industry generate a @CompanyName and @EstimatedBudget for 50 B2B SaaS companies".to_string(),
    parsed_mentions: vec![
        MentionRef { name: "Industry".into(), exists_in_schema: true, column_id: Some("col_1".into()), role: MentionRole::Source },
        MentionRef { name: "CompanyName".into(), exists_in_schema: false, column_id: None, role: MentionRole::Target },
        MentionRef { name: "EstimatedBudget".into(), exists_in_schema: false, column_id: None, role: MentionRole::Target },
    ],
    grid_metadata: GridMetadata {
        grid_id: "grid_abc123".into(),
        grid_name: "SaaS Companies".into(),
        row_count: 50,
        column_count: 3,
    },
    column_schemas: vec![
        ColumnSchema {
            id: "col_1".into(),
            name: "Industry".into(),
            col_type: ColumnType::String,
            unique_value_count: 5,
            sample_values: vec!["Healthcare".into(), "Fintech".into(), "SaaS".into()],
            null_count: 0,
            status_distribution: HashMap::from([("ai_done".into(), 50)]),
            depends_on: vec![],
            generation_prompt: None,
        },
    ],
    sample_rows: vec![
        HashMap::from([("Industry".into(), "Healthcare".into())]),
        HashMap::from([("Industry".into(), "Fintech".into())]),
        HashMap::from([("Industry".into(), "SaaS".into())]),
    ],
    context_sources: vec![
        ContextSourceSummary {
            id: "web:b2b-saas".into(),
            name: "B2B SaaS Market Report".into(),
            source_type: ContextSourceType::WebScrape,
            chunk_count: 12,
            description: "2026 B2B SaaS market analysis with budget data".into(),
        },
    ],
    constraints: PlannerConstraints::default(),
};

// Run the planner
let plan = planner.run(&input).await?;

// Inspect the result
println!("Operation: {:?}", plan.operation_type);
println!("Targets: {} columns", plan.target_columns.len());
println!("Strategy: {:?}", plan.batch_strategy.strategy_type);
println!("Estimated cost: ${:.4}", plan.estimated_cost.estimated_cost_usd);
println!("Steps: {}", plan.execution_steps.len());
```

---

## 8. Error Handling

### Error Classification

| Error Type | Source | Retry? | Action |
|---|---|---|---|
| LLM API failure (429/5xx) | LlmRouter | Yes (built-in) | Retry with exponential backoff → fallback chain |
| Model not available | LlmRouter | No | Try next fallback model immediately |
| Invalid plan structure | PlannerAgent | No | Return error to Orchestrator — user must fix prompt |
| Missing column reference | PlannerAgent | No | Return error — prompt references non-existent column |
| Cost exceeded budget | PlannerAgent | No | Return error with cost details — user must increase budget |
| Circular dependency | PlannerAgent | No | Return error — prompt has conflicting dependencies |
| No target columns | PlannerAgent | No | Return error — prompt doesn't specify what to generate |

### Error Recovery Flow

```
PlannerAgent::run()
    │
    ├── LlmError (API failure)
    │   └─ LlmRouter handles retries + fallbacks automatically
    │   └─ If all fallbacks exhausted → PlannerError::Llm
    │
    ├── PlannerError::InvalidPlan
    │   └─ Orchestrator returns to user with validation message
    │   └─ User revises prompt
    │
    ├── PlannerError::MissingColumns
    │   └─ Orchestrator returns to user: "Column 'X' not found"
    │
    ├── PlannerError::CostExceeded
    │   └─ Orchestrator prompts user: "Estimated cost $X exceeds budget $Y. Proceed?"
    │
    └── PlannerError::CircularDependency
        └─ Orchestrator returns to user with dependency chain
```

### PlannerError Conversion

```rust
impl From<LlmError> for PlannerError {
    fn from(err: LlmError) -> Self {
        PlannerError::Llm(err)
    }
}
```

---

## 9. Unit Tests

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    // ─── Helpers ───

    fn make_sample_input() -> PlannerInput {
        PlannerInput {
            user_prompt: "Based on @Industry generate @CompanyName".to_string(),
            parsed_mentions: vec![
                MentionRef {
                    name: "Industry".into(),
                    exists_in_schema: true,
                    column_id: Some("col_1".into()),
                    role: MentionRole::Source,
                },
                MentionRef {
                    name: "CompanyName".into(),
                    exists_in_schema: false,
                    column_id: None,
                    role: MentionRole::Target,
                },
            ],
            grid_metadata: GridMetadata {
                grid_id: "g1".into(),
                grid_name: "Test".into(),
                row_count: 10,
                column_count: 1,
            },
            column_schemas: vec![ColumnSchema {
                id: "col_1".into(),
                name: "Industry".into(),
                col_type: ColumnType::String,
                unique_value_count: 3,
                sample_values: vec!["Tech".into(), "Health".into(), "Finance".into()],
                null_count: 0,
                status_distribution: HashMap::from([("ai_done".into(), 10)]),
                depends_on: vec![],
                generation_prompt: None,
            }],
            sample_rows: vec![
                HashMap::from([("Industry".into(), "Tech".into())]),
            ],
            context_sources: vec![],
            constraints: PlannerConstraints::default(),
        }
    }

    fn make_valid_plan() -> PlannerOutput {
        PlannerOutput {
            operation_type: OperationType::Generate,
            target_columns: vec![ColumnPlan {
                name: "CompanyName".into(),
                col_type: ColumnType::String,
                is_new_column: true,
                generation_prompt: "Generate a company name in the {Industry} industry".into(),
                batchable: true,
                estimated_tokens_per_cell: 50,
                output_format: OutputFormatHint::PlainText,
            }],
            source_columns: vec!["Industry".into()],
            dependencies: HashMap::from([
                ("CompanyName".into(), vec!["Industry".into()]),
            ]),
            batch_strategy: BatchStrategy {
                strategy_type: BatchStrategyType::ParallelRows,
                batch_size: 10,
                concurrency: 5,
                rows_independent: true,
            },
            estimated_cost: CostEstimate {
                total_input_tokens: 1000,
                total_output_tokens: 500,
                total_tokens: 1500,
                estimated_cost_usd: 0.015,
                cost_per_cell: 0.0015,
            },
            needs_rag: false,
            rag_query: None,
            needs_sql: false,
            sql_description: None,
            execution_steps: vec![
                ExecutionStep {
                    step_number: 1,
                    description: "Create new column CompanyName".into(),
                    step_type: ExecutionStepType::CreateColumns,
                    columns: vec!["CompanyName".into()],
                    rows_affected: 0,
                    depends_on_steps: vec![],
                },
                ExecutionStep {
                    step_number: 2,
                    description: "Generate CompanyName for all rows".into(),
                    step_type: ExecutionStepType::GenerateColumns,
                    columns: vec!["CompanyName".into()],
                    rows_affected: 10,
                    depends_on_steps: vec![1],
                },
            ],
            explanatory_note: "Simple generation plan with one new column.".into(),
            warnings: vec![],
        }
    }

    // ─── Tests ───

    #[test]
    fn test_valid_plan_passes_validation() {
        let agent = PlannerAgent::new(/* mock router */);
        let input = make_sample_input();
        let plan = make_valid_plan();

        // Should not error
        assert!(agent.validate_plan(&plan, &input).is_ok());
    }

    #[test]
    fn test_empty_target_columns_fails() {
        let agent = PlannerAgent::new(/* mock router */);
        let input = make_sample_input();
        let mut plan = make_valid_plan();
        plan.target_columns = vec![];

        let err = agent.validate_plan(&plan, &input).unwrap_err();
        assert!(matches!(err, PlannerError::NoTargets));
    }

    #[test]
    fn test_missing_generation_prompt_fails() {
        let agent = PlannerAgent::new(/* mock router */);
        let input = make_sample_input();
        let mut plan = make_valid_plan();
        plan.target_columns[0].generation_prompt = "".to_string();

        let err = agent.validate_plan(&plan, &input).unwrap_err();
        assert!(matches!(err, PlannerError::MissingGenerationPrompt { .. }));
    }

    #[test]
    fn test_invalid_batch_size_fails() {
        let agent = PlannerAgent::new(/* mock router */);
        let input = make_sample_input();
        let mut plan = make_valid_plan();
        plan.batch_strategy.batch_size = 0;

        let err = agent.validate_plan(&plan, &input).unwrap_err();
        assert!(matches!(err, PlannerError::InvalidPlan { .. }));
    }

    #[test]
    fn test_execution_steps_out_of_order_fails() {
        let agent = PlannerAgent::new(/* mock router */);
        let input = make_sample_input();
        let mut plan = make_valid_plan();
        plan.execution_steps[1].step_number = 1; // Should be 2

        let err = agent.validate_plan(&plan, &input).unwrap_err();
        assert!(matches!(err, PlannerError::InvalidPlan { .. }));
    }

    #[test]
    fn test_step_depends_on_future_fails() {
        let agent = PlannerAgent::new(/* mock router */);
        let input = make_sample_input();
        let mut plan = make_valid_plan();
        plan.execution_steps[0].depends_on_steps = vec![2]; // Depends on step 2

        let err = agent.validate_plan(&plan, &input).unwrap_err();
        assert!(matches!(err, PlannerError::InvalidPlan { .. }));
    }

    #[test]
    fn test_cost_exceeded_fails() {
        let agent = PlannerAgent::new(/* mock router */);
        let mut input = make_sample_input();
        input.constraints.max_cost_usd = Some(0.001); // Very low budget

        let plan = make_valid_plan(); // costs $0.015

        let err = agent.check_cost(&plan, &input).unwrap_err();
        assert!(matches!(err, PlannerError::CostExceeded { .. }));
    }

    #[test]
    fn test_circular_dependency_detected() {
        let agent = PlannerAgent::new(/* mock router */);
        let mut plan = make_valid_plan();
        // A → B → C → A (circular)
        plan.target_columns.push(ColumnPlan {
            name: "ColB".into(),
            col_type: ColumnType::String,
            is_new_column: true,
            generation_prompt: "Generate B".into(),
            batchable: true,
            estimated_tokens_per_cell: 30,
            output_format: OutputFormatHint::PlainText,
        });
        plan.target_columns.push(ColumnPlan {
            name: "ColC".into(),
            col_type: ColumnType::String,
            is_new_column: true,
            generation_prompt: "Generate C".into(),
            batchable: true,
            estimated_tokens_per_cell: 30,
            output_format: OutputFormatHint::PlainText,
        });
        plan.dependencies = HashMap::from([
            ("CompanyName".into(), vec!["ColC".into()]),
            ("ColB".into(), vec!["CompanyName".into()]),
            ("ColC".into(), vec!["ColB".into()]),
        ]);
        plan.source_columns = vec!["Industry".into()];

        let err = agent.check_circular_deps(&plan).unwrap_err();
        assert!(matches!(err, PlannerError::CircularDependency { .. }));
    }

    #[test]
    fn test_no_circular_dependency_in_valid_plan() {
        let agent = PlannerAgent::new(/* mock router */);
        let plan = make_valid_plan();
        // A depends on Industry (source) — no cycle
        assert!(agent.check_circular_deps(&plan).is_ok());
    }

    #[test]
    fn test_missing_column_reference_detected() {
        let agent = PlannerAgent::new(/* mock router */);
        let input = make_sample_input();
        let mut plan = make_valid_plan();
        // Reference a column that doesn't exist and isn't a new target
        plan.source_columns.push("NonExistent".into());
        plan.dependencies.insert(
            "CompanyName".into(),
            vec!["NonExistent".into()],
        );

        let err = agent.check_missing_columns(&plan, &input).unwrap_err();
        assert!(matches!(err, PlannerError::MissingColumns { .. }));
    }

    #[test]
    fn test_planner_output_schema_is_valid() {
        let schema = planner_output_schema();
        assert_eq!(schema.name, "PlannerOutput");
        assert!(schema.strict);
        // Verify the schema JSON is valid
        let schema_json = serde_json::to_string(&schema.schema).unwrap();
        assert!(schema_json.contains("\"operation_type\""));
        assert!(schema_json.contains("\"target_columns\""));
        assert!(schema_json.contains("\"batch_strategy\""));
    }

    #[test]
    fn test_mention_role_serde() {
        let source = MentionRole::Source;
        let json = serde_json::to_string(&source).unwrap();
        assert_eq!(json, "\"source\"");

        let parsed: MentionRole = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed, MentionRole::Source);

        let target = MentionRole::Target;
        let json = serde_json::to_string(&target).unwrap();
        assert_eq!(json, "\"target\"");
    }

    #[test]
    fn test_operation_type_serde() {
        for op in [
            OperationType::Generate,
            OperationType::Transform,
            OperationType::Enrich,
            OperationType::Classify,
            OperationType::Extract,
            OperationType::Summarize,
            OperationType::Filter,
        ] {
            let json = serde_json::to_string(&op).unwrap();
            let parsed: OperationType = serde_json::from_str(&json).unwrap();
            assert_eq!(op, parsed);
        }
    }

    #[test]
    fn test_batch_strategy_type_serde() {
        for strategy in [
            BatchStrategyType::ParallelRows,
            BatchStrategyType::Sequential,
            BatchStrategyType::ColumnWise,
            BatchStrategyType::ColumnDependencyChain,
        ] {
            let json = serde_json::to_string(&strategy).unwrap();
            let parsed: BatchStrategyType = serde_json::from_str(&json).unwrap();
            assert_eq!(strategy, parsed);
        }
    }

    #[test]
    fn test_cost_estimate_serialization() {
        let cost = CostEstimate {
            total_input_tokens: 1500,
            total_output_tokens: 750,
            total_tokens: 2250,
            estimated_cost_usd: 0.0225,
            cost_per_cell: 0.00225,
        };
        let json = serde_json::to_string(&cost).unwrap();
        let parsed: CostEstimate = serde_json::from_str(&json).unwrap();
        assert_eq!(cost.total_tokens, parsed.total_tokens);
        assert!((cost.estimated_cost_usd - parsed.estimated_cost_usd).abs() < 0.0001);
    }

    #[test]
    fn test_planner_constraints_defaults() {
        let constraints = PlannerConstraints::default();
        assert_eq!(constraints.max_cost_usd, Some(1.0));
        assert!(constraints.max_rows.is_none());
        assert!(constraints.force_strategy.is_none());
        assert!(constraints.use_rag);
    }
}
```

---

## 10. Module Layout

```
hagrid-agents/src/
├── lib.rs                  # Re-exports
├── planner/
│   ├── mod.rs              # PlannerAgent struct + run()
│   ├── types.rs            # PlannerInput, PlannerOutput, enums
│   ├── schema.rs           # planner_output_schema()
│   ├── prompt.rs           # PLANNER_SYSTEM_PROMPT constant
│   ├── validation.rs       # validate_plan, check_cost, etc.
│   └── tests.rs            # Unit tests
```

### lib.rs Re-exports

```rust
// hagrid-agents/src/lib.rs

pub mod planner;

pub use planner::{
    PlannerAgent,
    PlannerError,
    PlannerInput,
    PlannerOutput,
    // Input types
    MentionRef,
    MentionRole,
    GridMetadata,
    ColumnSchema,
    ColumnType,
    ContextSourceSummary,
    ContextSourceType,
    PlannerConstraints,
    // Output types
    OperationType,
    ColumnPlan,
    OutputFormatHint,
    BatchStrategy,
    BatchStrategyType,
    CostEstimate,
    ExecutionStep,
    ExecutionStepType,
    // Schema
    planner_output_schema,
};
```

---

## 11. Integration Checklist

- [ ] Create `hagrid-agents` crate with `planner` module
- [ ] Update `AgentModelConfig::for_agent(&AgentKind::Planner)` to use `anthropic/claude-sonnet-4`
- [ ] Add `planner_output_schema()` to schemas module
- [ ] Implement `PlannerAgent` struct with `run()` method
- [ ] Wire `PlannerAgent` into the `AgentPipeline` (Orchestrator)
- [ ] Add unit tests for all validation functions
- [ ] Add TypeScript types to `src/types/planner.ts`
- [ ] Add Tauri IPC command for planner execution
- [ ] Test with sample prompts against OpenRouter API

---

## 12. Quick Start

```rust
use hagrid_agents::planner::*;
use hagrid_llm::LlmRouter;

#[tokio::main]
async fn main() -> Result<(), PlannerError> {
    // 1. Create the LLM router
    let router = LlmRouter::production(
        "sk-or-v1-...",
        "Hagrid",
        "https://hagrid.app",
    )?;

    // 2. Create the Planner agent
    let planner = PlannerAgent::new(router);

    // 3. Build input from grid state
    let input = build_planner_input_from_grid(&grid, &prompt).await?;

    // 4. Run the planner
    let plan = planner.run(&input).await?;

    // 5. Pass plan to SchemaResolver for the next pipeline stage
    println!("Plan: {} steps, ${:.4} estimated",
        plan.execution_steps.len(),
        plan.estimated_cost.estimated_cost_usd,
    );

    Ok(())
}
```
