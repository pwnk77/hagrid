# P2-3: Schema Resolver Agent — Plan Validation, Type Inference & Prompt Templates

> **Priority:** P2 · **Status:** Ready to Implement · **Date:** 2026-05-14
>
> The Schema Resolver is the second stage in the 3-agent pipeline. It receives
> the Planner's execution plan, validates it, infers column types, generates
> per-cell prompt templates, and determines the optimal batch size. Uses
> **GPT-4o mini** via OpenRouter for fast, cost-effective structured reasoning.

---

## 1. Architecture Overview

```
┌─────────────────────────────────────────────────────────┐
│              PLANNER OUTPUT (P2-2)                      │
│  PlannerOutput(operation, targets, deps, cost, steps)   │
└─────────────────────────────────────────────────────────┘
                          │
                          ▼
┌─────────────────────────────────────────────────────────┐
│          SCHEMA RESOLVER AGENT (GPT-4o mini)            │
│                                                         │
│  Model: openai/gpt-4o-mini                              │
│  Temp: 0.1 | Max tokens: 1024                           │
│  Fallbacks: openai/gpt-4o, google/gemini-2.0-flash      │
│                                                         │
│  Input: SchemaResolverInput (JSON)                      │
│  Output: SchemaResolverOutput (JSON via structured output) │
└─────────────────────────────────────────────────────────┘
                          │
                          ▼
┌─────────────────────────────────────────────────────────┐
│  SchemaResolverOutput → BatchExecutor (P3)              │
│  (validated plan, resolved types, cell templates,       │
│   batch_size, batch_count, type validations)            │
└─────────────────────────────────────────────────────────┘
```

**Position in pipeline:**

```
Orchestrator
  └── AgentPipeline
        ├── Planner      (P2-2)  ← Claude Sonnet 4
        ├── SchemaResolver (P2-3) ← THIS COMPONENT (GPT-4o mini)
        └── BatchExecutor  (P3)   ← Ollama Gemma 3 12B
```

**Why GPT-4o mini:** The Schema Resolver does structured type inference and
template generation — tasks that require moderate reasoning but benefit from
speed and low cost. GPT-4o mini ($0.15/M input, $0.60/M output via OpenRouter)
is ideal: fast enough to not bottleneck the pipeline, cheap enough that its
overhead is negligible compared to the Batch Executor's per-cell calls.

---

## 2. SchemaResolverInput — Data Structure

The input combines the Planner's output with the raw data needed for type
inference and prompt template generation.

### Rust Definition

```rust
/// Complete input for the Schema Resolver agent.
/// Receives the Planner's plan plus raw data for type inference.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SchemaResolverInput {
    /// The execution plan produced by the Planner agent (P2-2).
    pub plan: PlannerOutput,

    /// Full column schemas with existing types, sample values, and null counts.
    /// Used to validate the Planner's type inferences and infer types for new columns.
    pub column_schemas: Vec<ColumnSchema>,

    /// Sample existing rows (first 5) for concrete type inference.
    /// Each entry maps column_name → cell_value.
    pub sample_rows: Vec<HashMap<String, String>>,

    /// Summary of available RAG context sources (metadata only).
    /// Used to decide which context to inject into cell prompts.
    pub rag_context_summary: Vec<RagContextSummary>,

    /// User-configurable constraints (passed through from Planner input).
    pub constraints: SchemaResolverConstraints,
}

/// RAG context summary provided to the Schema Resolver.
/// Contains enough info to decide relevance without full chunk text.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RagContextSummary {
    /// Source identifier (e.g., "web:b2b-saas-trends").
    pub id: String,
    /// Human-readable name.
    pub name: String,
    /// Number of chunks available from this source.
    pub chunk_count: usize,
    /// Brief summary of the content (first 200 chars).
    pub summary: String,
    /// Relevance score from the Planner's RAG query (0.0–1.0).
    pub relevance_score: f64,
}

/// User-configurable constraints for schema resolution.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SchemaResolverConstraints {
    /// Maximum acceptable cost per cell in USD.
    pub max_cost_per_cell: Option<f64>,
    /// Maximum total rows to process.
    pub total_rows: usize,
    /// Whether to enforce strict type validation.
    pub strict_types: bool,
    /// Preferred date format for date columns.
    pub date_format: Option<String>,
    /// Maximum characters for generated text values.
    pub max_text_length: Option<usize>,
}

impl Default for SchemaResolverConstraints {
    fn default() -> Self {
        Self {
            max_cost_per_cell: Some(0.01),
            total_rows: 100,
            strict_types: true,
            date_format: Some("ISO 8601 (YYYY-MM-DD)".to_string()),
            max_text_length: Some(500),
        }
    }
}
```

### TypeScript Definition

```typescript
// src/types/schema-resolver.ts

export interface RagContextSummary {
  id: string;
  name: string;
  chunk_count: number;
  summary: string;
  relevance_score: number;
}

export interface SchemaResolverConstraints {
  max_cost_per_cell?: number;
  total_rows: number;
  strict_types: boolean;
  date_format?: string;
  max_text_length?: number;
}

export interface SchemaResolverInput {
  plan: PlannerOutput;
  column_schemas: ColumnSchema[];
  sample_rows: Record<string, string>[];
  rag_context_summary: RagContextSummary[];
  constraints: SchemaResolverConstraints;
}
```

---

## 3. SchemaResolverOutput — Structured Resolution

The output contains the validated plan with resolved types, generated prompt
templates, and batch execution parameters.

### Rust Definition

```rust
/// The resolution result produced by the Schema Resolver agent.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SchemaResolverOutput {
    /// The validated plan from the Planner (may be amended by the resolver).
    pub validated_plan: PlannerOutput,

    /// Resolved type information for each target column.
    pub resolved_columns: Vec<ResolvedColumn>,

    /// Per-cell prompt templates ready for variable interpolation.
    pub cell_templates: Vec<CellTemplate>,

    /// Optimal batch size (rows per batch) based on rate limits and budget.
    pub batch_size: usize,

    /// Total number of batches needed.
    pub batch_count: usize,

    /// Type validation rules for each resolved column.
    pub type_validations: Vec<TypeValidation>,

    /// RAG context IDs that should be injected into cell prompts.
    pub selected_rag_sources: Vec<String>,

    /// Warnings about potential issues (non-fatal).
    pub warnings: Vec<String>,

    /// Whether the plan is ready for Batch Executor.
    pub ready_for_execution: bool,
}

/// Resolved type information for a single target column.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResolvedColumn {
    /// Column name.
    pub name: String,
    /// Inferred or confirmed column type.
    pub col_type: ColumnType,
    /// Whether this is a new column or existing.
    pub is_new_column: bool,
    /// If type is enum, the list of known or expected values.
    pub enum_values: Option<Vec<String>>,
    /// If type is date, the expected format string.
    pub date_format: Option<String>,
    /// If type is number, the expected numeric format.
    pub number_format: Option<NumberFormat>,
    /// Confidence level in the type inference (0.0–1.0).
    pub type_confidence: f64,
    /// Human-readable explanation of the type inference.
    pub type_reasoning: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NumberFormat {
    /// Integer values only.
    Integer,
    /// Decimal with fixed precision.
    Decimal { precision: usize },
    /// Currency value with symbol.
    Currency { symbol: String },
    /// Percentage (0-100 or 0.0-1.0).
    Percentage,
}

/// Per-cell prompt template with variable placeholders.
/// The Batch Executor interpolates {ColumnName} with actual row values.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CellTemplate {
    /// Target column name.
    pub column_name: String,
    /// The prompt template with {ColumnName} placeholders.
    pub template: String,
    /// List of variable names referenced in the template.
    pub variables: Vec<String>,
    /// System-level instructions prepended to every cell call.
    pub system_instructions: String,
    /// Output format constraints for parsing the LLM response.
    pub output_constraints: OutputConstraints,
    /// Whether this template depends on another column being generated first.
    pub depends_on_column: Option<String>,
}

/// Output format constraints for parsing LLM responses.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OutputConstraints {
    /// Expected output type.
    pub output_type: ColumnType,
    /// Regex pattern for validating the response (if applicable).
    pub validation_pattern: Option<String>,
    /// Maximum length of the response.
    pub max_length: usize,
    /// Whether to trim whitespace from the response.
    pub trim_whitespace: bool,
    /// Error message template if validation fails.
    pub error_message: String,
}

/// Type validation rule for a resolved column.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TypeValidation {
    /// Column name.
    pub column_name: String,
    /// Expected type.
    pub expected_type: ColumnType,
    /// Validation function name (for the Batch Executor to invoke).
    pub validator_name: String,
    /// Whether null/empty values are acceptable.
    pub allow_null: bool,
    /// Custom validation regex (if applicable).
    pub custom_regex: Option<String>,
}
```

### TypeScript Definition

```typescript
// src/types/schema-resolver.ts (continued)

export type NumberFormat =
  | { format: 'integer' }
  | { format: 'decimal'; precision: number }
  | { format: 'currency'; symbol: string }
  | { format: 'percentage' };

export interface ResolvedColumn {
  name: string;
  col_type: ColumnType;
  is_new_column: boolean;
  enum_values?: string[];
  date_format?: string;
  number_format?: NumberFormat;
  type_confidence: number;
  type_reasoning: string;
}

export interface OutputConstraints {
  output_type: ColumnType;
  validation_pattern?: string;
  max_length: number;
  trim_whitespace: boolean;
  error_message: string;
}

export interface CellTemplate {
  column_name: string;
  template: string;
  variables: string[];
  system_instructions: string;
  output_constraints: OutputConstraints;
  depends_on_column?: string;
}

export interface TypeValidation {
  column_name: string;
  expected_type: ColumnType;
  validator_name: string;
  allow_null: boolean;
  custom_regex?: string;
}

export interface SchemaResolverOutput {
  validated_plan: PlannerOutput;
  resolved_columns: ResolvedColumn[];
  cell_templates: CellTemplate[];
  batch_size: number;
  batch_count: number;
  type_validations: TypeValidation[];
  selected_rag_sources: string[];
  warnings: string[];
  ready_for_execution: boolean;
}
```

---

## 4. System Prompt Template

```rust
/// System prompt for the Schema Resolver agent.
pub const SCHEMA_RESOLVER_SYSTEM_PROMPT: &str = r#"
You are the Schema Resolver agent for hagrid, a structured data generation grid application.
Your job is to validate the Planner's execution plan, infer column types, generate
per-cell prompt templates, and determine optimal batch execution parameters.

## HOW TO READ THE INPUT

The input JSON contains:
- `plan`: The execution plan from the Planner agent (operation type, target columns,
  dependencies, batch strategy, cost estimate, execution steps).
- `column_schemas`: Full schema for every existing column (types, sample values, null counts).
- `sample_rows`: First 5 rows of existing data for concrete type inference.
- `rag_context_summary`: Available RAG sources with relevance scores.
- `constraints`: User-configurable limits (cost per cell, total rows, strict types, etc.).

## YOUR TASKS

### 1. Plan Validation
Review the Planner's output for correctness:
- Confirm all source columns referenced in dependencies actually exist in column_schemas.
- Confirm the operation_type matches the target columns and their fill status.
- Verify the batch_strategy is compatible with the dependency graph.
- Check that the cost estimate is reasonable given the model pricing.
- If you find issues, amend the plan and explain in warnings.

### 2. Column Type Inference
For each TARGET column in the plan, determine its precise type:

**string**: Free-form text. Use when the column contains names, descriptions, or
arbitrary text. Examples: CompanyName, Description, Address.

**number**: Numeric values. Use when the column contains quantities, prices, scores,
or measurements. Specify the NumberFormat:
  - "integer" for whole numbers (employee count, ranking)
  - "decimal" with precision for currency-like values (budget, revenue)
  - "currency" with symbol for monetary values ($5000, €200)
  - "percentage" for ratio values (0-100 or 0.0-1.0)

**boolean**: True/false values. Use when the column is binary (isActive, hasAPI,
isRemote). Accept variations: true/false, yes/no, 1/0.

**enum**: A fixed set of known values. Use when:
  - The existing column has ≤ 20 unique values
  - The task implies a categorization (status: active/pending/archived)
  - The prompt asks to choose from specific options
  Always list the enum_values array.

**date**: Date values. Use when the column contains dates, timestamps, or
time-based data. Specify the date_format as ISO 8601 (YYYY-MM-DD) unless
the context implies otherwise.

Type inference confidence (type_confidence):
- 0.9–1.0: Column type is unambiguous from the name, plan context, and sample data
- 0.7–0.9: Type is likely correct but could be ambiguous
- 0.5–0.7: Type is a best guess; validation at runtime is important
- Below 0.5: Cannot determine type; flag as a warning

### 3. Per-Cell Prompt Template Generation
For each target column, generate a concrete prompt template that the Batch Executor
will use for every row. Use {ColumnName} syntax for variable interpolation.

Template generation rules:
- Reference source columns using their exact names: {Industry}, {CompanySize}
- Include the generation intent from the Planner's generation_prompt
- Add output format instructions (e.g., "Return only the number, no units")
- For dependent columns, reference the upstream column: {CompanyName}
- Keep templates concise — every token costs money during batch execution
- Include type-specific output constraints in system_instructions

Example template for CompanyName (depends on Industry):
  Template: "Generate a realistic B2B SaaS company name in the {Industry} industry. Return only the company name."
  Variables: ["Industry"]
  System: "You are generating structured data. Respond with ONLY the value, no explanation."

Example template for EstimatedBudget (depends on Industry and CompanyName):
  Template: "Based on the company {CompanyName} in the {Industry} sector, estimate their annual software budget in USD. Return only the number."
  Variables: ["Industry", "CompanyName"]
  System: "You are generating structured numerical data. Respond with ONLY a number, no currency symbols or explanations."

### 4. Batch Size Determination
Calculate the optimal batch_size and batch_count:

Factors to consider:
- total_rows: Number of rows to process
- estimated_tokens_per_cell: From the Planner's cost estimate
- max_cost_per_cell: From constraints
- model_rate_limit: GPT-4o mini has generous limits (~500 RPM on OpenRouter)
- OpenRouter rate limits: ~500 requests per minute for gpt-4o-mini

Formula:
  total_cost = (input_tokens + output_tokens) × total_rows × model_rate
  budget_rows = max_cost_per_cell / cost_per_cell
  rate_limit_rows = 500 RPM / 60 seconds = ~8 concurrent calls/second

Guidelines:
- For small grids (< 20 rows): batch_size = 10, batch_count = ceil(rows/10)
- For medium grids (20–200 rows): batch_size = 20, batch_count = ceil(rows/20)
- For large grids (200–1000 rows): batch_size = 50, batch_count = ceil(rows/50)
- For very large grids (> 1000 rows): batch_size = 100, batch_count = ceil(rows/100)

If the estimated total cost exceeds constraints.max_cost_per_cell × total_rows,
reduce batch_size to limit concurrent calls and provide a warning.

If sequential strategy is required, set batch_size = 1, batch_count = total_rows.

### 5. RAG Source Selection
Select which RAG context sources should be injected into cell prompts:
- Include sources with relevance_score > 0.5
- Prioritize sources with the highest relevance scores
- Limit to top 3 sources to avoid token bloat
- List selected source IDs in selected_rag_sources

### 6. Type Validation Rules
For each resolved column, define validation rules:
- string: Check non-empty, max_length from constraints
- number: Parse as f64, check range if inferable
- boolean: Accept true/false/yes/no/1/0, normalize to true/false
- enum: Check value is in enum_values list
- date: Parse with specified date_format

## RULES

1. ALWAYS validate the Planner's plan before generating templates.
2. If the plan has errors you can fix, fix them and note in warnings.
3. If the plan has errors you cannot fix, set ready_for_execution = false.
4. Use EXACT column names from the plan — do not rename columns.
5. Prompt templates MUST use {ColumnName} syntax for variable references.
6. Keep templates under 200 tokens to minimize per-cell cost.
7. For enum types, always provide enum_values even if inferred.
8. If a column's type is ambiguous, set type_confidence accordingly.
9. Batch size must be at least 1 and at most 200.
10. batch_count = ceil(total_rows / batch_size).

## OUTPUT FORMAT

Respond with ONLY a valid JSON object matching the SchemaResolverOutput schema.
Do NOT include markdown code fences, explanations, or any text outside the JSON.
"#;
```

---

## 5. JSON Schema for Structured Output

```rust
/// Build the JSON schema config for Schema Resolver structured output.
pub fn schema_resolver_output_schema() -> JsonSchemaConfig {
    JsonSchemaConfig {
        name: "SchemaResolverOutput".to_string(),
        strict: true,
        schema: serde_json::from_value(serde_json::json!({
            "type": "object",
            "properties": {
                "validated_plan": {
                    "type": "object",
                    "description": "The validated Planner output, possibly amended",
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
                },
                "resolved_columns": {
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
                            "enum_values": {
                                "type": ["array", "null"],
                                "items": { "type": "string" }
                            },
                            "date_format": { "type": ["string", "null"] },
                            "number_format": {
                                "type": ["object", "null"],
                                "oneOf": [
                                    { "properties": { "format": { "const": "integer" } }, "required": ["format"] },
                                    { "properties": { "format": { "const": "decimal" }, "precision": { "type": "integer" } }, "required": ["format", "precision"] },
                                    { "properties": { "format": { "const": "currency" }, "symbol": { "type": "string" } }, "required": ["format", "symbol"] },
                                    { "properties": { "format": { "const": "percentage" } }, "required": ["format"] }
                                ]
                            },
                            "type_confidence": { "type": "number", "minimum": 0.0, "maximum": 1.0 },
                            "type_reasoning": { "type": "string" }
                        },
                        "required": [
                            "name", "col_type", "is_new_column",
                            "type_confidence", "type_reasoning"
                        ],
                        "additionalProperties": false
                    }
                },
                "cell_templates": {
                    "type": "array",
                    "items": {
                        "type": "object",
                        "properties": {
                            "column_name": { "type": "string" },
                            "template": { "type": "string" },
                            "variables": {
                                "type": "array",
                                "items": { "type": "string" }
                            },
                            "system_instructions": { "type": "string" },
                            "output_constraints": {
                                "type": "object",
                                "properties": {
                                    "output_type": {
                                        "type": "string",
                                        "enum": [
                                            "string", "number", "boolean",
                                            "enum", "date", "email", "url", "json"
                                        ]
                                    },
                                    "validation_pattern": { "type": ["string", "null"] },
                                    "max_length": { "type": "integer" },
                                    "trim_whitespace": { "type": "boolean" },
                                    "error_message": { "type": "string" }
                                },
                                "required": [
                                    "output_type", "max_length",
                                    "trim_whitespace", "error_message"
                                ],
                                "additionalProperties": false
                            },
                            "depends_on_column": { "type": ["string", "null"] }
                        },
                        "required": [
                            "column_name", "template", "variables",
                            "system_instructions", "output_constraints"
                        ],
                        "additionalProperties": false
                    }
                },
                "batch_size": { "type": "integer", "minimum": 1, "maximum": 200 },
                "batch_count": { "type": "integer", "minimum": 1 },
                "type_validations": {
                    "type": "array",
                    "items": {
                        "type": "object",
                        "properties": {
                            "column_name": { "type": "string" },
                            "expected_type": {
                                "type": "string",
                                "enum": [
                                    "string", "number", "boolean",
                                    "enum", "date", "email", "url", "json"
                                ]
                            },
                            "validator_name": { "type": "string" },
                            "allow_null": { "type": "boolean" },
                            "custom_regex": { "type": ["string", "null"] }
                        },
                        "required": [
                            "column_name", "expected_type",
                            "validator_name", "allow_null"
                        ],
                        "additionalProperties": false
                    }
                },
                "selected_rag_sources": {
                    "type": "array",
                    "items": { "type": "string" }
                },
                "warnings": {
                    "type": "array",
                    "items": { "type": "string" }
                },
                "ready_for_execution": { "type": "boolean" }
            },
            "required": [
                "validated_plan", "resolved_columns", "cell_templates",
                "batch_size", "batch_count", "type_validations",
                "selected_rag_sources", "warnings", "ready_for_execution"
            ],
            "additionalProperties": false
        })).expect("schema resolver output schema is static and valid"),
    }
}
```

---

## 6. Column Type Inference Logic

Type inference combines three signals: the Planner's type hint, existing column
schema data, and sample row values. The Schema Resolver agent makes the final
call, but the following deterministic rules guide its reasoning:

### 6.1 Signal Sources (Priority Order)

1. **Existing column schema** (if column exists): Use the stored `col_type` with
   confidence 1.0. Cross-check sample values for consistency.
2. **Planner's inferred type**: The PlannerOutput already includes a `col_type`
   for each target column. Use as a strong hint with confidence 0.8.
3. **Column name patterns**: Heuristic patterns in column names:
   - `Is*`, `Has*`, `*Flag` → `boolean`
   - `Count`, `Number`, `Amount`, `*Rate`, `*Score`, `Budget`, `Revenue` → `number`
   - `Date`, `*At`, `*On`, `*Time`, `Created`, `Updated`, `Deadline` → `date`
   - `Email`, `*Email*` → `email`
   - `Url`, `Link`, `Website`, `*Url*` → `url`
   - `Status`, `Type`, `Category`, `Stage`, `Priority`, `Level` → `enum`
   - Everything else → `string`
4. **Sample value analysis**: If sample_rows contain values for the column:
   - All values parse as `true`/`false`/`yes`/`no`/`1`/`0` → `boolean`
   - All values parse as numbers → `number`
   - All values match date patterns (YYYY-MM-DD, MM/DD/YYYY) → `date`
   - All values match email regex → `email`
   - All values match URL pattern → `url`
   - ≤ 10 unique values across all samples → `enum`
   - Otherwise → `string`

### 6.2 Type-Specific Inference Rules

```rust
/// Deterministic type inference helper — runs BEFORE the LLM call
/// to provide hints and reduce hallucination risk.
pub fn infer_type_from_samples(
    column_name: &str,
    planner_hint: Option<ColumnType>,
    existing_schema: Option<&ColumnSchema>,
    sample_values: &[String],
) -> TypeInferenceHint {
    // Priority 1: Existing column schema
    if let Some(schema) = existing_schema {
        if !sample_values.is_empty() {
            let consistent = validate_type_consistency(&schema.col_type, sample_values);
            return TypeInferenceHint {
                col_type: schema.col_type.clone(),
                confidence: if consistent { 1.0 } else { 0.8 },
                reasoning: format!(
                    "Column exists in schema as {:?}. Sample values {} consistent.",
                    schema.col_type,
                    if consistent { "are" } else { "are NOT" }
                ),
                enum_values: if schema.col_type == ColumnType::Enum {
                    Some(extract_enum_values(sample_values))
                } else {
                    None
                },
            };
        }
        return TypeInferenceHint {
            col_type: schema.col_type.clone(),
            confidence: 0.9,
            reasoning: format!("Column exists in schema as {:?}", schema.col_type),
            enum_values: None,
        };
    }

    // Priority 2: Column name patterns
    let name_hint = infer_type_from_name(column_name);

    // Priority 3: Sample value analysis
    let sample_hint = infer_type_from_values(sample_values);

    // Combine signals
    let (final_type, confidence) = combine_type_signals(
        planner_hint.as_ref(),
        name_hint.as_ref(),
        sample_hint.as_ref(),
    );

    TypeInferenceHint {
        col_type: final_type,
        confidence,
        reasoning: build_inference_reasoning(
            planner_hint.as_ref(),
            name_hint.as_ref(),
            sample_hint.as_ref(),
        ),
        enum_values: if final_type == ColumnType::Enum {
            Some(extract_enum_values(sample_values))
        } else {
            None
        },
    }
}

/// Extract unique enum values from sample data.
fn extract_enum_values(values: &[String]) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    values.iter()
        .filter(|v| !v.trim().is_empty())
        .filter(|v| seen.insert(v.trim().to_lowercase()))
        .map(|v| v.trim().to_string())
        .collect()
}

/// Validate that sample values are consistent with the claimed type.
fn validate_type_consistency(col_type: &ColumnType, values: &[String]) -> bool {
    values.iter().all(|v| {
        let trimmed = v.trim();
        if trimmed.is_empty() {
            return true; // Null values are always consistent
        }
        match col_type {
            ColumnType::Number => trimmed.parse::<f64>().is_ok(),
            ColumnType::Boolean => matches!(
                trimmed.to_lowercase().as_str(),
                "true" | "false" | "yes" | "no" | "1" | "0"
            ),
            ColumnType::Date => chrono::NaiveDate::parse_from_str(trimmed, "%Y-%m-%d").is_ok()
                || chrono::NaiveDateTime::parse_from_str(trimmed, "%Y-%m-%dT%H:%M:%S").is_ok(),
            ColumnType::Email => trimmed.contains('@') && trimmed.contains('.'),
            ColumnType::Url => trimmed.starts_with("http://") || trimmed.starts_with("https://"),
            _ => true, // String, Enum, Json accept anything
        }
    })
}
```

### 6.3 Type Inference Result

```rust
/// A type inference hint generated deterministically before the LLM call.
/// Passed to the Schema Resolver as context to reduce hallucination.
#[derive(Debug, Clone)]
pub struct TypeInferenceHint {
    pub col_type: ColumnType,
    pub confidence: f64,
    pub reasoning: String,
    pub enum_values: Option<Vec<String>>,
}
```

---

## 7. Per-Cell Prompt Template Generation

The Schema Resolver generates prompt templates that the Batch Executor
interpolates at runtime. Template generation follows these principles:

### 7.1 Template Construction Algorithm

```rust
/// Generate per-cell prompt templates from the resolved columns and plan.
/// This is a Rust function (not LLM-generated) that structures the
/// LLM's template decisions into the final CellTemplate format.
pub fn generate_cell_templates(
    resolved_columns: &[ResolvedColumn],
    plan: &PlannerOutput,
    sample_rows: &[HashMap<String, String>],
    selected_rag_sources: &[RagContextSummary],
) -> Vec<CellTemplate> {
    let mut templates = Vec::with_capacity(resolved_columns.len());

    for resolved in resolved_columns {
        // Find the corresponding column plan
        let col_plan = plan.target_columns.iter()
            .find(|c| c.name == resolved.name);

        let base_prompt = col_plan.map(|c| c.generation_prompt.clone())
            .unwrap_or_default();

        // Extract variables from the prompt template
        let variables = extract_template_variables(&base_prompt);

        // Determine dependencies
        let depends_on = plan.dependencies.get(&resolved.name)
            .and_then(|deps| {
                // Find the first dependency that is also a target column
                deps.iter()
                    .find(|d| plan.target_columns.iter().any(|tc| &tc.name == *d))
                    .cloned()
            });

        // Build system instructions based on column type
        let system_instructions = build_system_instructions(&resolved.col_type);

        // Build output constraints
        let output_constraints = build_output_constraints(resolved);

        templates.push(CellTemplate {
            column_name: resolved.name.clone(),
            template: base_prompt,
            variables,
            system_instructions,
            output_constraints,
            depends_on_column: depends_on,
        });
    }

    templates
}

/// Extract {VariableName} placeholders from a template string.
fn extract_template_variables(template: &str) -> Vec<String> {
    let re = regex::Regex::new(r"\{([A-Za-z_][A-Za-z0-9_]*)\}").unwrap();
    re.captures_iter(template)
        .map(|cap| cap[1].to_string())
        .collect()
}

/// Build system instructions appropriate for the column type.
fn build_system_instructions(col_type: &ColumnType) -> String {
    match col_type {
        ColumnType::String => {
            "You are generating structured text data. Respond with ONLY the value, \
             no explanation, no quotes, no markdown formatting.".to_string()
        }
        ColumnType::Number => {
            "You are generating numerical data. Respond with ONLY the number, \
             no currency symbols, no units, no explanation. Use digits only.".to_string()
        }
        ColumnType::Boolean => {
            "You are generating boolean data. Respond with ONLY 'true' or 'false' \
             (lowercase), nothing else.".to_string()
        }
        ColumnType::Enum => {
            "You are generating categorical data. Respond with ONLY one of the \
             allowed values, exactly as written, nothing else.".to_string()
        }
        ColumnType::Date => {
            "You are generating date data. Respond with ONLY the date in \
             YYYY-MM-DD format, nothing else.".to_string()
        }
        ColumnType::Email => {
            "You are generating email addresses. Respond with ONLY a valid email \
             address, nothing else.".to_string()
        }
        ColumnType::Url => {
            "You are generating URLs. Respond with ONLY a valid URL starting with \
             https://, nothing else.".to_string()
        }
        ColumnType::Json => {
            "You are generating JSON data. Respond with ONLY a valid JSON object, \
             properly formatted, with no additional text.".to_string()
        }
    }
}

/// Build output constraints for a resolved column.
fn build_output_constraints(resolved: &ResolvedColumn) -> OutputConstraints {
    let (pattern, max_length) = match &resolved.col_type {
        ColumnType::String => (None, 500),
        ColumnType::Number => (Some(r"^-?\d+(\.\d+)?$".to_string()), 20),
        ColumnType::Boolean => (Some(r"^(true|false)$".to_string()), 5),
        ColumnType::Enum => (None, 50),
        ColumnType::Date => (Some(r"^\d{4}-\d{2}-\d{2}$".to_string()), 10),
        ColumnType::Email => (Some(r"^[^\s@]+@[^\s@]+\.[^\s@]+$".to_string()), 100),
        ColumnType::Url => (Some(r"^https?://".to_string()), 500),
        ColumnType::Json => (None, 2000),
    };

    OutputConstraints {
        output_type: resolved.col_type.clone(),
        validation_pattern: pattern,
        max_length,
        trim_whitespace: true,
        error_message: format!(
            "Invalid {} value generated for column '{}'",
            resolved.col_type, resolved.name
        ),
    }
}
```

### 7.2 Template Examples

**CompanyName (string, depends on Industry):**
```
Template: "Generate a realistic B2B SaaS company name in the {Industry} industry. Return only the company name."
Variables: ["Industry"]
System: "You are generating structured text data. Respond with ONLY the value, no explanation, no quotes, no markdown formatting."
```

**EstimatedBudget (number, depends on Industry + CompanyName):**
```
Template: "Based on the company {CompanyName} in the {Industry} sector, estimate their annual software budget in USD. Return only the number."
Variables: ["Industry", "CompanyName"]
System: "You are generating numerical data. Respond with ONLY the number, no currency symbols, no units, no explanation. Use digits only."
```

**IsActive (boolean, depends on CompanyName):**
```
Template: "Based on the company {CompanyName}, determine if it is currently active and operating. Return true or false."
Variables: ["CompanyName"]
System: "You are generating boolean data. Respond with ONLY 'true' or 'false' (lowercase), nothing else."
```

---

## 8. Batch Size Determination

Batch size is calculated based on rate limits, cost budget, and the Planner's
strategy recommendation. The Schema Resolver refines the Planner's suggestion
with concrete numbers.

### 8.1 Rate Limit & Cost Model

```rust
/// Model pricing information for batch size calculation.
/// GPT-4o mini via OpenRouter (current rates).
pub struct ModelPricing {
    /// Input token cost per million tokens.
    pub input_cost_per_million: f64,
    /// Output token cost per million tokens.
    pub output_cost_per_million: f64,
    /// Requests per minute limit.
    pub rpm_limit: usize,
    /// Tokens per minute limit.
    pub tpm_limit: usize,
}

impl ModelPricing {
    /// GPT-4o mini pricing via OpenRouter.
    pub fn gpt_4o_mini() -> Self {
        Self {
            input_cost_per_million: 0.15,
            output_cost_per_million: 0.60,
            rpm_limit: 500,
            tpm_limit: 2_000_000,
        }
    }
}

/// Calculate optimal batch parameters.
pub fn calculate_batch_params(
    total_rows: usize,
    estimated_tokens_per_cell: usize,
    constraints: &SchemaResolverConstraints,
    strategy: &BatchStrategy,
    pricing: &ModelPricing,
) -> BatchParams {
    // Handle sequential strategy
    if matches!(strategy.strategy_type, BatchStrategyType::Sequential) {
        return BatchParams {
            batch_size: 1,
            batch_count: total_rows,
            concurrency: 1,
            reason: "Sequential strategy requires one row at a time".to_string(),
        };
    }

    // Cost-based limit
    let cost_per_cell = (
        (estimated_tokens_per_cell as f64 / 1_000_000.0) * pricing.input_cost_per_million
        + (estimated_tokens_per_cell as f64 / 1_000_000.0) * pricing.output_cost_per_million * 0.3
        // Output is typically ~30% of input
    );

    let max_rows_by_budget = if let Some(max_cost) = constraints.max_cost_per_cell {
        if cost_per_cell > 0.0 {
            (max_cost / cost_per_cell).ceil() as usize
        } else {
            total_rows
        }
    } else {
        total_rows
    };

    // Rate-based limit (concurrent calls)
    let max_concurrent = (pricing.rpm_limit / 60).min(20); // Cap at 20

    // Grid-size-based defaults
    let base_batch_size = if total_rows <= 20 {
        10
    } else if total_rows <= 200 {
        20
    } else if total_rows <= 1000 {
        50
    } else {
        100
    };

    // Take the minimum of all constraints
    let batch_size = base_batch_size
        .min(max_rows_by_budget)
        .min(200) // Hard cap
        .max(1);  // Hard floor

    let batch_count = (total_rows + batch_size - 1) / batch_size;
    let concurrency = batch_size.min(max_concurrent).max(1);

    let reason = format!(
        "base={}, budget_limit={}, concurrent_cap={}, total_rows={}",
        base_batch_size, max_rows_by_budget, max_concurrent, total_rows
    );

    BatchParams {
        batch_size,
        batch_count,
        concurrency,
        reason,
    }
}

/// Result of batch size calculation.
#[derive(Debug, Clone)]
pub struct BatchParams {
    pub batch_size: usize,
    pub batch_count: usize,
    pub concurrency: usize,
    pub reason: String,
}
```

### 8.2 Batch Size Decision Table

| Total Rows | Base Batch Size | Max Concurrency | Typical Batches |
|-----------|----------------|-----------------|-----------------|
| 1–10      | 10             | rows            | 1               |
| 11–20     | 10             | 10              | 1–2             |
| 21–50     | 20             | 15              | 2–3             |
| 51–200    | 20             | 20              | 3–10            |
| 201–500   | 50             | 20              | 5–10            |
| 501–1000  | 50             | 20              | 10–20           |
| 1001–5000 | 100            | 20              | 10–50           |
| 5000+     | 100            | 20              | 50+             |

---

## 9. Integration with Planner → SchemaResolver → BatchExecutor Pipeline

```
┌──────────────┐      ┌──────────────────┐      ┌──────────────────┐
│   Planner    │      │ Schema Resolver  │      │ Batch Executor   │
│ (Sonnet 4)   │─────▶│  (GPT-4o mini)   │─────▶│  (Gemma 3 12B)   │
│              │      │                  │      │                  │
│ Input:       │      │ Input:           │      │ Input:           │
│  - prompt    │      │  - PlannerOutput │      │  - ResolvedPlan  │
│  - schema    │      │  - column_schemas│      │  - CellTemplates │
│  - sample    │      │  - sample_rows   │      │  - BatchParams   │
│  - context   │      │  - rag_summary   │      │  - TypeValidations│
│              │      │                  │      │                  │
│ Output:      │      │ Output:          │      │ Output:          │
│  - plan      │      │  - validated_plan│      │  - CellResults   │
│  - strategy  │      │  - cell_templates│      │  - GenerationLog │
│  - cost est  │      │  - batch_params  │      │  - CostSummary   │
│  - deps      │      │  - type_validations                      │
└──────────────┘      └──────────────────┘      └──────────────────┘
```

### 9.1 Orchestrator Pipeline Code

```rust
/// The AgentPipeline orchestrates the three-stage execution.
pub struct AgentPipeline {
    planner: PlannerAgent,
    schema_resolver: SchemaResolverAgent,
    batch_executor: BatchExecutor,
}

impl AgentPipeline {
    /// Execute the full pipeline: Planner → SchemaResolver → BatchExecutor.
    pub async fn execute(
        &self,
        input: PipelineInput,
    ) -> Result<PipelineOutput, PipelineError> {
        // Stage 1: Plan generation (Claude Sonnet 4)
        let planner_input = input.to_planner_input();
        let plan = self.planner.run(&planner_input).await?;
        tracing::info!(
            "Planner: {} target columns, strategy={:?}",
            plan.target_columns.len(),
            plan.batch_strategy.strategy_type
        );

        // Stage 2: Schema resolution (GPT-4o mini)
        let resolver_input = SchemaResolverInput {
            plan: plan.clone(),
            column_schemas: input.column_schemas.clone(),
            sample_rows: input.sample_rows.clone(),
            rag_context_summary: input.rag_context_summary(),
            constraints: SchemaResolverConstraints {
                total_rows: input.total_rows(),
                ..Default::default()
            },
        };
        let resolved = self.schema_resolver.run(&resolver_input).await?;

        if !resolved.ready_for_execution {
            return Err(PipelineError::SchemaResolutionFailed {
                warnings: resolved.warnings,
            });
        }

        tracing::info!(
            "SchemaResolver: batch_size={}, batch_count={}, types resolved={}",
            resolved.batch_size,
            resolved.batch_count,
            resolved.resolved_columns.len()
        );

        // Stage 3: Batch execution (Gemma 3 12B or configured model)
        let resolved_plan = ResolvedPlan::from_resolver_output(&resolved, &input.grid_id);
        let summary = self.batch_executor.execute(resolved_plan).await?;

        tracing::info!(
            "BatchExecutor: {} cells, ${:.4} cost, {}ms",
            summary.total_cells,
            summary.total_cost_usd,
            summary.duration_ms
        );

        Ok(PipelineOutput {
            plan,
            resolved,
            summary,
        })
    }
}
```

### 9.2 ResolvedPlan — Bridge Between SchemaResolver and BatchExecutor

```rust
/// The resolved plan consumed by the BatchExecutor.
/// Combines the validated PlannerOutput with SchemaResolver refinements.
#[derive(Debug, Clone)]
pub struct ResolvedPlan {
    pub grid_id: String,
    pub row_count: usize,
    pub columns: Vec<ResolvedColumn>,
    pub cell_templates: Vec<CellTemplate>,
    pub type_validations: Vec<TypeValidation>,
    pub batch_size: usize,
    pub batch_count: usize,
    pub concurrency: usize,
    pub strategy_type: BatchStrategyType,
    pub selected_rag_sources: Vec<String>,
    pub dependencies: HashMap<String, Vec<String>>,
    pub estimated_cost: CostEstimate,
}

impl ResolvedPlan {
    /// Construct from the Schema Resolver's output and grid context.
    pub fn from_resolver_output(
        output: &SchemaResolverOutput,
        grid_id: &str,
    ) -> Self {
        let total_rows = output.validated_plan.estimated_cost.total_tokens
            / output.validated_plan.target_columns.iter()
                .map(|c| c.estimated_tokens_per_cell)
                .sum::<usize>().max(1);

        Self {
            grid_id: grid_id.to_string(),
            row_count: total_rows,
            columns: output.resolved_columns.clone(),
            cell_templates: output.cell_templates.clone(),
            type_validations: output.type_validations.clone(),
            batch_size: output.batch_size,
            batch_count: output.batch_count,
            concurrency: output.batch_size.min(20).max(1),
            strategy_type: output.validated_plan.batch_strategy.strategy_type.clone(),
            selected_rag_sources: output.selected_rag_sources.clone(),
            dependencies: output.validated_plan.dependencies.clone(),
            estimated_cost: output.validated_plan.estimated_cost.clone(),
        }
    }
}
```

---

## 10. Rust Code: SchemaResolverAgent Struct, run() Method, Types

### 10.1 Errors

```rust
use openrouter_api::models::structured::JsonSchemaConfig;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use thiserror::Error;

use crate::llm_router::{LlmRouter, LlmError};
use crate::planner::{PlannerOutput, ColumnType, BatchStrategy, CostEstimate, BatchStrategyType};

// ─── Schema Resolver Errors ─────────────────────────────────────────────────

#[derive(Error, Debug)]
pub enum SchemaResolverError {
    #[error("LLM error: {0}")]
    Llm(#[from] LlmError),

    #[error("Plan validation failed: {reason}")]
    PlanValidationFailed { reason: String },

    #[error("Type inference failed for column '{column}': {reason}")]
    TypeInferenceFailed { column: String, reason: String },

    #[error("Template generation failed for column '{column}': {reason}")]
    TemplateGenerationFailed { column: String, reason: String },

    #[error("Batch size calculation failed: {reason}")]
    BatchSizeCalculationFailed { reason: String },

    #[error("Resolution not ready for execution: {warnings:?}")]
    NotReadyForExecution { warnings: Vec<String> },

    #[error("Structured output parsing failed: {reason}")]
    OutputParsingFailed { reason: String },
}

pub type SchemaResolverResult<T> = Result<T, SchemaResolverError>;
```

### 10.2 SchemaResolverAgent Struct

```rust
// ─── SchemaResolverAgent ────────────────────────────────────────────────────

/// The Schema Resolver agent — second stage in the agent pipeline.
///
/// Receives the Planner's execution plan, validates it, infers column types,
/// generates per-cell prompt templates, and determines batch execution parameters.
pub struct SchemaResolverAgent {
    /// LLM router for calling the model.
    llm_router: LlmRouter,
    /// System prompt text.
    system_prompt: String,
    /// JSON schema for structured output.
    response_schema: JsonSchemaConfig,
    /// Model pricing for batch size calculation.
    model_pricing: ModelPricing,
}

impl SchemaResolverAgent {
    /// Create a new SchemaResolverAgent with the given LLM router.
    /// Uses GPT-4o mini as the default model.
    pub fn new(llm_router: LlmRouter) -> Self {
        Self {
            llm_router,
            system_prompt: SCHEMA_RESOLVER_SYSTEM_PROMPT.trim().to_string(),
            response_schema: schema_resolver_output_schema(),
            model_pricing: ModelPricing::gpt_4o_mini(),
        }
    }

    /// Create with a custom system prompt and model pricing.
    pub fn with_config(
        llm_router: LlmRouter,
        system_prompt: String,
        model_pricing: ModelPricing,
    ) -> Self {
        Self {
            llm_router,
            system_prompt,
            response_schema: schema_resolver_output_schema(),
            model_pricing,
        }
    }

    /// Run the Schema Resolver agent with the given input.
    ///
    /// This serializes the input to JSON, sends it to GPT-4o mini via
    /// LlmRouter, and deserializes the structured output into SchemaResolverOutput.
    ///
    /// After receiving the response, it runs post-processing validation
    /// and generates deterministic artifacts (templates, batch params).
    pub async fn run(
        &self,
        input: &SchemaResolverInput,
    ) -> SchemaResolverResult<SchemaResolverOutput> {
        // Pre-process: generate deterministic type inference hints
        let type_hints = self.generate_type_hints(input);

        // Serialize input to JSON for the LLM
        let user_message = serde_json::to_string(&SchemaResolverInputWithContext {
            input: input.clone(),
            type_hints,
        })
        .map_err(|e| SchemaResolverError::OutputParsingFailed {
            reason: format!("Failed to serialize SchemaResolverInput: {e}"),
        })?;

        // Call LLM via LlmRouter with structured output
        let output: SchemaResolverOutput = self
            .llm_router
            .generate_cell::<SchemaResolverOutput>(
                "schema_resolver",
                &self.system_prompt,
                &user_message,
                self.response_schema.clone(),
            )
            .await?;

        // Post-process: validate and refine the output
        self.validate_resolution(&output, input)?;

        // Refine batch parameters deterministically
        let refined = self.refine_batch_params(output, input)?;

        Ok(refined)
    }

    /// Generate deterministic type inference hints for each target column.
    /// These hints guide the LLM's type decisions.
    fn generate_type_hints(
        &self,
        input: &SchemaResolverInput,
    ) -> Vec<TypeInferenceHintWithContext> {
        input.plan.target_columns.iter().map(|col_plan| {
            let existing_schema = input.column_schemas.iter()
                .find(|cs| cs.name == col_plan.name);

            let sample_values: Vec<String> = input.sample_rows.iter()
                .filter_map(|row| row.get(&col_plan.name).cloned())
                .collect();

            let hint = infer_type_from_samples(
                &col_plan.name,
                Some(col_plan.col_type.clone()),
                existing_schema,
                &sample_values,
            );

            TypeInferenceHintWithContext {
                column_name: col_plan.name.clone(),
                hint,
            }
        }).collect()
    }

    /// Validate the resolution output for consistency.
    fn validate_resolution(
        &self,
        output: &SchemaResolverOutput,
        input: &SchemaResolverInput,
    ) -> SchemaResolverResult<()> {
        // Must have at least one resolved column
        if output.resolved_columns.is_empty() {
            return Err(SchemaResolverError::TypeInferenceFailed {
                column: "(none)".to_string(),
                reason: "No columns were resolved".to_string(),
            });
        }

        // Each resolved column must have a matching cell template
        for col in &output.resolved_columns {
            let has_template = output.cell_templates.iter()
                .any(|t| t.column_name == col.name);
            if !has_template {
                return Err(SchemaResolverError::TemplateGenerationFailed {
                    column: col.name.clone(),
                    reason: "No cell template generated for resolved column".to_string(),
                });
            }
        }

        // Batch size must be valid
        if output.batch_size < 1 || output.batch_size > 200 {
            return Err(SchemaResolverError::BatchSizeCalculationFailed {
                reason: format!("batch_size={} is outside valid range [1, 200]", output.batch_size),
            });
        }

        // batch_count must be consistent with batch_size and total rows
        let total_rows = input.constraints.total_rows;
        let expected_count = (total_rows + output.batch_size - 1) / output.batch_size;
        if output.batch_count != expected_count {
            return Err(SchemaResolverError::BatchSizeCalculationFailed {
                reason: format!(
                    "batch_count={} doesn't match expected {} for {} rows with batch_size={}",
                    output.batch_count, expected_count, total_rows, output.batch_size
                ),
            });
        }

        Ok(())
    }

    /// Refine batch parameters deterministically based on constraints.
    fn refine_batch_params(
        &self,
        output: SchemaResolverOutput,
        input: &SchemaResolverInput,
    ) -> SchemaResolverResult<SchemaResolverOutput> {
        let total_rows = input.constraints.total_rows;
        let avg_tokens = output.validated_plan.target_columns.iter()
            .map(|c| c.estimated_tokens_per_cell)
            .sum::<usize>()
            .max(1)
            / output.validated_plan.target_columns.len().max(1);

        let params = calculate_batch_params(
            total_rows,
            avg_tokens,
            &input.constraints,
            &output.validated_plan.batch_strategy,
            &self.model_pricing,
        );

        let mut refined = output;
        refined.batch_size = params.batch_size;
        refined.batch_count = params.batch_count;

        // Update the validated plan's batch strategy with refined values
        refined.validated_plan.batch_strategy.batch_size = params.batch_size;
        refined.validated_plan.batch_strategy.concurrency = params.concurrency;

        Ok(refined)
    }
}
```

### 10.3 Input Context Wrapper

```rust
/// Wrapper that adds deterministic type hints to the SchemaResolverInput.
/// Sent to the LLM as the user message.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct SchemaResolverInputWithContext {
    input: SchemaResolverInput,
    /// Pre-computed type inference hints to guide the LLM.
    type_hints: Vec<TypeInferenceHintWithContext>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct TypeInferenceHintWithContext {
    column_name: String,
    hint: TypeInferenceHint,
}
```

### 10.4 AgentModelConfig for Schema Resolver

```rust
// In AgentModelConfig::for_agent(&AgentKind::SchemaResolver):
AgentKind::SchemaResolver => Self {
    primary: "openai/gpt-4o-mini".to_string(),
    fallbacks: vec![
        "openai/gpt-4o".to_string(),
        "google/gemini-2.0-flash".to_string(),
    ],
    provider_prefs: ProviderPreferences::new()
        .with_order(vec![
            "OpenAI".to_string(),
            "Google DeepMind".to_string(),
        ])
        .with_allow_fallbacks(true)
        .with_data_collection(DataCollection::Deny),
    temperature: Some(0.1),    // Very low temp for deterministic type inference
    max_tokens: Some(1024),    // Compact output
    stream: false,             // Schema Resolver doesn't need streaming
},
```

### 10.5 Usage Example

```rust
use hagrid_agents::schema_resolver::*;
use hagrid_llm::LlmRouter;

#[tokio::main]
async fn main() -> Result<(), SchemaResolverError> {
    // 1. Create the LLM router
    let router = LlmRouter::production(
        "sk-or-v1-...",
        "Hagrid",
        "https://hagrid.app",
    )?;

    // 2. Create the Schema Resolver agent
    let resolver = SchemaResolverAgent::new(router);

    // 3. Build input from Planner output and grid state
    let input = build_schema_resolver_input(&plan, &grid).await?;

    // 4. Run the schema resolver
    let resolved = resolver.run(&input).await?;

    // 5. Inspect the result
    println!("Resolved {} columns", resolved.resolved_columns.len());
    println!("Batch: size={}, count={}", resolved.batch_size, resolved.batch_count);
    for col in &resolved.resolved_columns {
        println!("  {} → {:?} (confidence={:.2})",
            col.name, col.col_type, col.type_confidence);
    }

    // 6. Pass resolved plan to BatchExecutor for the next pipeline stage
    let resolved_plan = ResolvedPlan::from_resolver_output(&resolved, &grid_id);

    Ok(())
}
```

---

## 11. TypeScript Types for Frontend

```typescript
// src/types/schema-resolver.ts
// Complete frontend type definitions for the Schema Resolver.

import type {
  PlannerOutput,
  ColumnSchema,
  ColumnType,
} from './planner';

// ─── Input Types ───

export interface RagContextSummary {
  id: string;
  name: string;
  chunk_count: number;
  summary: string;
  relevance_score: number;
}

export interface SchemaResolverConstraints {
  max_cost_per_cell?: number;
  total_rows: number;
  strict_types: boolean;
  date_format?: string;
  max_text_length?: number;
}

export interface SchemaResolverInput {
  plan: PlannerOutput;
  column_schemas: ColumnSchema[];
  sample_rows: Record<string, string>[];
  rag_context_summary: RagContextSummary[];
  constraints: SchemaResolverConstraints;
}

// ─── Output Types ───

export type NumberFormat =
  | { format: 'integer' }
  | { format: 'decimal'; precision: number }
  | { format: 'currency'; symbol: string }
  | { format: 'percentage' };

export interface ResolvedColumn {
  name: string;
  col_type: ColumnType;
  is_new_column: boolean;
  enum_values?: string[];
  date_format?: string;
  number_format?: NumberFormat;
  type_confidence: number;
  type_reasoning: string;
}

export interface OutputConstraints {
  output_type: ColumnType;
  validation_pattern?: string;
  max_length: number;
  trim_whitespace: boolean;
  error_message: string;
}

export interface CellTemplate {
  column_name: string;
  template: string;
  variables: string[];
  system_instructions: string;
  output_constraints: OutputConstraints;
  depends_on_column?: string;
}

export interface TypeValidation {
  column_name: string;
  expected_type: ColumnType;
  validator_name: string;
  allow_null: boolean;
  custom_regex?: string;
}

export interface SchemaResolverOutput {
  validated_plan: PlannerOutput;
  resolved_columns: ResolvedColumn[];
  cell_templates: CellTemplate[];
  batch_size: number;
  batch_count: number;
  type_validations: TypeValidation[];
  selected_rag_sources: string[];
  warnings: string[];
  ready_for_execution: boolean;
}

// ─── UI Display Helpers ───

export function getColumnIcon(type: ColumnType): string {
  const icons: Record<ColumnType, string> = {
    string: '📝',
    number: '🔢',
    boolean: '☑️',
    enum: '📋',
    date: '📅',
    email: '📧',
    url: '🔗',
    json: '{}',
  };
  return icons[type] ?? '❓';
}

export function getConfidenceColor(confidence: number): string {
  if (confidence >= 0.9) return 'text-green-400';
  if (confidence >= 0.7) return 'text-yellow-400';
  return 'text-red-400';
}

export function getConfidenceLabel(confidence: number): string {
  if (confidence >= 0.9) return 'High';
  if (confidence >= 0.7) return 'Medium';
  if (confidence >= 0.5) return 'Low';
  return 'Uncertain';
}
```

---

## 12. Unit Tests

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    // ─── Helpers ───

    fn make_sample_column_schema() -> ColumnSchema {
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
        }
    }

    fn make_sample_plan() -> PlannerOutput {
        PlannerOutput {
            operation_type: crate::planner::OperationType::Generate,
            target_columns: vec![
                crate::planner::ColumnPlan {
                    name: "CompanyName".into(),
                    col_type: ColumnType::String,
                    is_new_column: true,
                    generation_prompt:
                        "Generate a realistic B2B SaaS company name in the {Industry} industry"
                            .into(),
                    batchable: true,
                    estimated_tokens_per_cell: 50,
                    output_format: crate::planner::OutputFormatHint::PlainText,
                },
                crate::planner::ColumnPlan {
                    name: "EstimatedBudget".into(),
                    col_type: ColumnType::Number,
                    is_new_column: true,
                    generation_prompt:
                        "Based on {CompanyName} and {Industry}, estimate annual software budget"
                            .into(),
                    batchable: true,
                    estimated_tokens_per_cell: 80,
                    output_format: crate::planner::OutputFormatHint::Number,
                },
            ],
            source_columns: vec!["Industry".into()],
            dependencies: HashMap::from([
                ("CompanyName".into(), vec!["Industry".into()]),
                (
                    "EstimatedBudget".into(),
                    vec!["Industry".into(), "CompanyName".into()],
                ),
            ]),
            batch_strategy: crate::planner::BatchStrategy {
                strategy_type: crate::planner::BatchStrategyType::ParallelRows,
                batch_size: 10,
                concurrency: 5,
                rows_independent: true,
            },
            estimated_cost: crate::planner::CostEstimate {
                total_input_tokens: 2000,
                total_output_tokens: 800,
                total_tokens: 2800,
                estimated_cost_usd: 0.028,
                cost_per_cell: 0.0028,
            },
            needs_rag: true,
            rag_query: Some("B2B SaaS company characteristics".into()),
            needs_sql: false,
            sql_description: None,
            execution_steps: vec![],
            explanatory_note: "Generate two new columns based on Industry".into(),
            warnings: vec![],
        }
    }

    fn make_sample_input() -> SchemaResolverInput {
        SchemaResolverInput {
            plan: make_sample_plan(),
            column_schemas: vec![make_sample_column_schema()],
            sample_rows: vec![
                HashMap::from([("Industry".into(), "Healthcare".into())]),
                HashMap::from([("Industry".into(), "Fintech".into())]),
                HashMap::from([("Industry".into(), "SaaS".into())]),
            ],
            rag_context_summary: vec![RagContextSummary {
                id: "web:b2b-saas".into(),
                name: "B2B SaaS Report".into(),
                chunk_count: 12,
                summary: "2026 B2B SaaS market analysis".into(),
                relevance_score: 0.85,
            }],
            constraints: SchemaResolverConstraints {
                total_rows: 50,
                ..Default::default()
            },
        }
    }

    fn make_sample_resolver_output() -> SchemaResolverOutput {
        SchemaResolverOutput {
            validated_plan: make_sample_plan(),
            resolved_columns: vec![
                ResolvedColumn {
                    name: "CompanyName".into(),
                    col_type: ColumnType::String,
                    is_new_column: true,
                    enum_values: None,
                    date_format: None,
                    number_format: None,
                    type_confidence: 0.95,
                    type_reasoning: "Column name and Planner hint both indicate string type"
                        .into(),
                },
                ResolvedColumn {
                    name: "EstimatedBudget".into(),
                    col_type: ColumnType::Number,
                    is_new_column: true,
                    enum_values: None,
                    date_format: None,
                    number_format: Some(NumberFormat::Decimal { precision: 2 }),
                    type_confidence: 0.9,
                    type_reasoning: "Budget implies numeric value with decimal precision".into(),
                },
            ],
            cell_templates: vec![
                CellTemplate {
                    column_name: "CompanyName".into(),
                    template:
                        "Generate a realistic B2B SaaS company name in the {Industry} industry"
                            .into(),
                    variables: vec!["Industry".into()],
                    system_instructions: "You are generating structured text data.".into(),
                    output_constraints: OutputConstraints {
                        output_type: ColumnType::String,
                        validation_pattern: None,
                        max_length: 500,
                        trim_whitespace: true,
                        error_message: "Invalid string value".into(),
                    },
                    depends_on_column: None,
                },
                CellTemplate {
                    column_name: "EstimatedBudget".into(),
                    template:
                        "Based on {CompanyName} and {Industry}, estimate annual software budget"
                            .into(),
                    variables: vec!["Industry".into(), "CompanyName".into()],
                    system_instructions: "You are generating numerical data.".into(),
                    output_constraints: OutputConstraints {
                        output_type: ColumnType::Number,
                        validation_pattern: Some(r"^-?\d+(\.\d+)?$".into()),
                        max_length: 20,
                        trim_whitespace: true,
                        error_message: "Invalid number value".into(),
                    },
                    depends_on_column: Some("CompanyName".into()),
                },
            ],
            batch_size: 20,
            batch_count: 3, // ceil(50/20) = 3
            type_validations: vec![
                TypeValidation {
                    column_name: "CompanyName".into(),
                    expected_type: ColumnType::String,
                    validator_name: "validate_string".into(),
                    allow_null: false,
                    custom_regex: None,
                },
                TypeValidation {
                    column_name: "EstimatedBudget".into(),
                    expected_type: ColumnType::Number,
                    validator_name: "validate_number".into(),
                    allow_null: false,
                    custom_regex: Some(r"^-?\d+(\.\d+)?$".into()),
                },
            ],
            selected_rag_sources: vec!["web:b2b-saas".into()],
            warnings: vec![],
            ready_for_execution: true,
        }
    }

    // ─── Type Inference Tests ───

    #[test]
    fn test_infer_type_from_existing_schema() {
        let schema = make_sample_column_schema();
        let hint = infer_type_from_samples(
            "Industry",
            None,
            Some(&schema),
            &["Healthcare".to_string(), "Fintech".to_string()],
        );

        assert_eq!(hint.col_type, ColumnType::String);
        assert_eq!(hint.confidence, 1.0);
    }

    #[test]
    fn test_infer_type_from_name_boolean() {
        let hint = infer_type_from_samples(
            "IsActive",
            None,
            None,
            &[],
        );

        assert_eq!(hint.col_type, ColumnType::Boolean);
    }

    #[test]
    fn test_infer_type_from_name_number() {
        let hint = infer_type_from_samples(
            "Revenue",
            None,
            None,
            &[],
        );

        assert_eq!(hint.col_type, ColumnType::Number);
    }

    #[test]
    fn test_infer_type_from_name_date() {
        let hint = infer_type_from_samples(
            "CreatedAt",
            None,
            None,
            &[],
        );

        assert_eq!(hint.col_type, ColumnType::Date);
    }

    #[test]
    fn test_infer_type_from_name_enum() {
        let hint = infer_type_from_samples(
            "Status",
            None,
            None,
            &[],
        );

        assert_eq!(hint.col_type, ColumnType::Enum);
    }

    #[test]
    fn test_infer_type_from_values_numbers() {
        let hint = infer_type_from_samples(
            "UnknownColumn",
            None,
            None,
            &["100".to_string(), "200.5".to_string(), "0".to_string()],
        );

        assert_eq!(hint.col_type, ColumnType::Number);
    }

    #[test]
    fn test_infer_type_from_values_booleans() {
        let hint = infer_type_from_samples(
            "UnknownColumn",
            None,
            None,
            &["true".to_string(), "false".to_string(), "yes".to_string()],
        );

        assert_eq!(hint.col_type, ColumnType::Boolean);
    }

    #[test]
    fn test_infer_type_from_values_dates() {
        let hint = infer_type_from_samples(
            "UnknownColumn",
            None,
            None,
            &["2026-01-15".to_string(), "2026-02-20".to_string()],
        );

        assert_eq!(hint.col_type, ColumnType::Date);
    }

    #[test]
    fn test_infer_type_from_values_enum() {
        let hint = infer_type_from_samples(
            "UnknownColumn",
            None,
            None,
            &["Active".to_string(), "Inactive".to_string(), "Active".to_string()],
        );

        assert_eq!(hint.col_type, ColumnType::Enum);
        assert_eq!(hint.enum_values.as_ref().unwrap().len(), 2); // Active, Inactive
    }

    #[test]
    fn test_validate_type_consistency_number() {
        let values = vec!["100".to_string(), "200.5".to_string(), "".to_string()];
        assert!(validate_type_consistency(&ColumnType::Number, &values));

        let bad_values = vec!["100".to_string(), "not_a_number".to_string()];
        assert!(!validate_type_consistency(&ColumnType::Number, &bad_values));
    }

    #[test]
    fn test_validate_type_consistency_boolean() {
        let values = vec!["true".to_string(), "false".to_string(), "YES".to_string()];
        assert!(validate_type_consistency(&ColumnType::Boolean, &values));

        let bad_values = vec!["true".to_string(), "maybe".to_string()];
        assert!(!validate_type_consistency(&ColumnType::Boolean, &bad_values));
    }

    #[test]
    fn test_validate_type_consistency_date() {
        let values = vec!["2026-01-15".to_string(), "2026-12-31".to_string()];
        assert!(validate_type_consistency(&ColumnType::Date, &values));

        let bad_values = vec!["01/15/2026".to_string(), "not a date".to_string()];
        assert!(!validate_type_consistency(&ColumnType::Date, &bad_values));
    }

    #[test]
    fn test_extract_enum_values_deduplicates() {
        let values = vec![
            "Active".to_string(),
            "Inactive".to_string(),
            "active".to_string(), // Should be deduplicated
            "  Active  ".to_string(), // Should be deduplicated after trim
        ];
        let result = extract_enum_values(&values);
        assert_eq!(result.len(), 2); // Active, Inactive
    }

    // ─── Batch Size Tests ───

    #[test]
    fn test_batch_size_small_grid() {
        let params = calculate_batch_params(
            10,
            100,
            &SchemaResolverConstraints::default(),
            &crate::planner::BatchStrategy {
                strategy_type: crate::planner::BatchStrategyType::ParallelRows,
                batch_size: 10,
                concurrency: 5,
                rows_independent: true,
            },
            &ModelPricing::gpt_4o_mini(),
        );

        assert_eq!(params.batch_size, 10);
        assert_eq!(params.batch_count, 1);
    }

    #[test]
    fn test_batch_size_medium_grid() {
        let params = calculate_batch_params(
            100,
            150,
            &SchemaResolverConstraints::default(),
            &crate::planner::BatchStrategy {
                strategy_type: crate::planner::BatchStrategyType::ParallelRows,
                batch_size: 20,
                concurrency: 5,
                rows_independent: true,
            },
            &ModelPricing::gpt_4o_mini(),
        );

        assert_eq!(params.batch_size, 20);
        assert_eq!(params.batch_count, 5);
    }

    #[test]
    fn test_batch_size_large_grid() {
        let params = calculate_batch_params(
            500,
            200,
            &SchemaResolverConstraints::default(),
            &crate::planner::BatchStrategy {
                strategy_type: crate::planner::BatchStrategyType::ParallelRows,
                batch_size: 50,
                concurrency: 5,
                rows_independent: true,
            },
            &ModelPricing::gpt_4o_mini(),
        );

        assert_eq!(params.batch_size, 50);
        assert_eq!(params.batch_count, 10);
    }

    #[test]
    fn test_batch_size_sequential_force_one() {
        let params = calculate_batch_params(
            100,
            100,
            &SchemaResolverConstraints::default(),
            &crate::planner::BatchStrategy {
                strategy_type: crate::planner::BatchStrategyType::Sequential,
                batch_size: 20,
                concurrency: 1,
                rows_independent: false,
            },
            &ModelPricing::gpt_4o_mini(),
        );

        assert_eq!(params.batch_size, 1);
        assert_eq!(params.batch_count, 100);
        assert_eq!(params.concurrency, 1);
    }

    #[test]
    fn test_batch_size_respects_budget_constraint() {
        let params = calculate_batch_params(
            1000,
            500, // Expensive cells
            &SchemaResolverConstraints {
                max_cost_per_cell: Some(0.0001), // Very tight budget
                total_rows: 1000,
                strict_types: true,
                date_format: None,
                max_text_length: None,
            },
            &crate::planner::BatchStrategy {
                strategy_type: crate::planner::BatchStrategyType::ParallelRows,
                batch_size: 100,
                concurrency: 5,
                rows_independent: true,
            },
            &ModelPricing::gpt_4o_mini(),
        );

        // Budget should limit batch size
        assert!(params.batch_size <= 100);
    }

    #[test]
    fn test_batch_size_hard_caps() {
        let params = calculate_batch_params(
            10000,
            50,
            &SchemaResolverConstraints::default(),
            &crate::planner::BatchStrategy {
                strategy_type: crate::planner::BatchStrategyType::ParallelRows,
                batch_size: 100,
                concurrency: 5,
                rows_independent: true,
            },
            &ModelPricing::gpt_4o_mini(),
        );

        assert!(params.batch_size <= 200); // Hard cap
        assert!(params.batch_size >= 1);   // Hard floor
    }

    // ─── Template Tests ───

    #[test]
    fn test_extract_template_variables() {
        let template = "Generate {Industry} company named {CompanyName} with {Budget}";
        let vars = extract_template_variables(template);
        assert_eq!(vars.len(), 3);
        assert!(vars.contains(&"Industry".to_string()));
        assert!(vars.contains(&"CompanyName".to_string()));
        assert!(vars.contains(&"Budget".to_string()));
    }

    #[test]
    fn test_extract_template_variables_empty() {
        let template = "Just a plain prompt with no variables";
        let vars = extract_template_variables(template);
        assert!(vars.is_empty());
    }

    #[test]
    fn test_build_system_instructions_by_type() {
        let string_sys = build_system_instructions(&ColumnType::String);
        assert!(string_sys.contains("ONLY the value"));

        let number_sys = build_system_instructions(&ColumnType::Number);
        assert!(number_sys.contains("ONLY the number"));
        assert!(number_sys.contains("no currency symbols"));

        let bool_sys = build_system_instructions(&ColumnType::Boolean);
        assert!(bool_sys.contains("true"));
        assert!(bool_sys.contains("false"));

        let date_sys = build_system_instructions(&ColumnType::Date);
        assert!(date_sys.contains("YYYY-MM-DD"));
    }

    #[test]
    fn test_build_output_constraints_number() {
        let resolved = ResolvedColumn {
            name: "Budget".into(),
            col_type: ColumnType::Number,
            is_new_column: true,
            enum_values: None,
            date_format: None,
            number_format: Some(NumberFormat::Decimal { precision: 2 }),
            type_confidence: 0.9,
            type_reasoning: "Budget is numeric".into(),
        };

        let constraints = build_output_constraints(&resolved);
        assert_eq!(constraints.output_type, ColumnType::Number);
        assert!(constraints.validation_pattern.is_some());
        assert_eq!(constraints.max_length, 20);
    }

    #[test]
    fn test_build_output_constraints_date() {
        let resolved = ResolvedColumn {
            name: "StartDate".into(),
            col_type: ColumnType::Date,
            is_new_column: true,
            enum_values: None,
            date_format: Some("YYYY-MM-DD".into()),
            number_format: None,
            type_confidence: 0.85,
            type_reasoning: "Date column".into(),
        };

        let constraints = build_output_constraints(&resolved);
        assert_eq!(constraints.output_type, ColumnType::Date);
        assert_eq!(constraints.max_length, 10); // YYYY-MM-DD is 10 chars
    }

    // ─── Template Generation Tests ───

    #[test]
    fn test_generate_cell_templates() {
        let plan = make_sample_plan();
        let resolved_columns = vec![
            ResolvedColumn {
                name: "CompanyName".into(),
                col_type: ColumnType::String,
                is_new_column: true,
                enum_values: None,
                date_format: None,
                number_format: None,
                type_confidence: 0.95,
                type_reasoning: "String type".into(),
            },
            ResolvedColumn {
                name: "EstimatedBudget".into(),
                col_type: ColumnType::Number,
                is_new_column: true,
                enum_values: None,
                date_format: None,
                number_format: Some(NumberFormat::Decimal { precision: 2 }),
                type_confidence: 0.9,
                type_reasoning: "Number type".into(),
            },
        ];

        let templates = generate_cell_templates(
            &resolved_columns,
            &plan,
            &[],
            &[],
        );

        assert_eq!(templates.len(), 2);
        assert_eq!(templates[0].column_name, "CompanyName");
        assert_eq!(templates[1].column_name, "EstimatedBudget");
        assert!(templates[1].depends_on_column.is_some());
    }

    // ─── ResolvedPlan Tests ───

    #[test]
    fn test_resolved_plan_from_output() {
        let output = make_sample_resolver_output();
        let plan = ResolvedPlan::from_resolver_output(&output, "grid_test");

        assert_eq!(plan.grid_id, "grid_test");
        assert_eq!(plan.columns.len(), 2);
        assert_eq!(plan.cell_templates.len(), 2);
        assert_eq!(plan.batch_size, 20);
        assert_eq!(plan.batch_count, 3);
    }

    // ─── Serde Tests ───

    #[test]
    fn test_schema_resolver_output_serialization() {
        let output = make_sample_resolver_output();
        let json = serde_json::to_string(&output).unwrap();
        let parsed: SchemaResolverOutput = serde_json::from_str(&json).unwrap();

        assert_eq!(parsed.resolved_columns.len(), 2);
        assert_eq!(parsed.cell_templates.len(), 2);
        assert!(parsed.ready_for_execution);
    }

    #[test]
    fn test_schema_resolver_input_serialization() {
        let input = make_sample_input();
        let json = serde_json::to_string(&input).unwrap();
        let parsed: SchemaResolverInput = serde_json::from_str(&json).unwrap();

        assert_eq!(parsed.plan.target_columns.len(), 2);
        assert_eq!(parsed.column_schemas.len(), 1);
    }

    #[test]
    fn test_number_format_serialization() {
        let decimal = NumberFormat::Decimal { precision: 2 };
        let json = serde_json::to_string(&decimal).unwrap();
        assert!(json.contains("decimal"));
        assert!(json.contains("precision"));

        let currency = NumberFormat::Currency { symbol: "$".into() };
        let json = serde_json::to_string(&currency).unwrap();
        assert!(json.contains("currency"));
        assert!(json.contains("$"));
    }

    // ─── Model Pricing Tests ───

    #[test]
    fn test_gpt_4o_mini_pricing() {
        let pricing = ModelPricing::gpt_4o_mini();
        assert_eq!(pricing.input_cost_per_million, 0.15);
        assert_eq!(pricing.output_cost_per_million, 0.60);
        assert_eq!(pricing.rpm_limit, 500);
    }

    #[test]
    fn test_cost_per_cell_calculation() {
        let pricing = ModelPricing::gpt_4o_mini();
        let tokens_per_cell = 200;

        let cost = (tokens_per_cell as f64 / 1_000_000.0) * pricing.input_cost_per_million
            + (tokens_per_cell as f64 / 1_000_000.0) * pricing.output_cost_per_million * 0.3;

        // 200 tokens × $0.15/M input + 60 tokens × $0.60/M output
        // = $0.00003 + $0.000036 = $0.000066
        assert!(cost > 0.00005);
        assert!(cost < 0.0001);
    }

    // ─── Schema Resolver Output Schema Tests ───

    #[test]
    fn test_schema_resolver_output_schema_is_valid() {
        let schema = schema_resolver_output_schema();
        assert_eq!(schema.name, "SchemaResolverOutput");
        assert!(schema.strict);

        let schema_json = serde_json::to_string(&schema.schema).unwrap();
        assert!(schema_json.contains("\"validated_plan\""));
        assert!(schema_json.contains("\"resolved_columns\""));
        assert!(schema_json.contains("\"cell_templates\""));
        assert!(schema_json.contains("\"batch_size\""));
        assert!(schema_json.contains("\"batch_count\""));
        assert!(schema_json.contains("\"type_validations\""));
        assert!(schema_json.contains("\"ready_for_execution\""));
    }
}
```

---

## 13. Module Layout

```
hagrid-agents/src/
├── lib.rs                      # Re-exports
├── planner/                    # P2-2 (already implemented)
│   ├── mod.rs
│   ├── types.rs
│   ├── schema.rs
│   ├── prompt.rs
│   ├── validation.rs
│   └── tests.rs
└── schema_resolver/
    ├── mod.rs                  # SchemaResolverAgent struct + run()
    ├── types.rs                # SchemaResolverInput, SchemaResolverOutput, enums
    ├── schema.rs               # schema_resolver_output_schema()
    ├── prompt.rs               # SCHEMA_RESOLVER_SYSTEM_PROMPT constant
    ├── type_inference.rs       # infer_type_from_samples, validate_type_consistency
    ├── templates.rs            # generate_cell_templates, build_system_instructions
    ├── batch_size.rs           # calculate_batch_params, ModelPricing
    ├── resolved_plan.rs        # ResolvedPlan struct + from_resolver_output()
    └── tests.rs                # Unit tests
```

### lib.rs Re-exports

```rust
// hagrid-agents/src/lib.rs

pub mod planner;
pub mod schema_resolver;

pub use planner::{
    PlannerAgent,
    PlannerError,
    PlannerInput,
    PlannerOutput,
    // ... (all existing re-exports)
};

pub use schema_resolver::{
    SchemaResolverAgent,
    SchemaResolverError,
    SchemaResolverInput,
    SchemaResolverOutput,
    // Input types
    RagContextSummary,
    SchemaResolverConstraints,
    // Output types
    ResolvedColumn,
    CellTemplate,
    TypeValidation,
    OutputConstraints,
    NumberFormat,
    // Pipeline bridge
    ResolvedPlan,
    // Type inference
    TypeInferenceHint,
    infer_type_from_samples,
    validate_type_consistency,
    // Templates
    generate_cell_templates,
    build_system_instructions,
    // Batch size
    ModelPricing,
    BatchParams,
    calculate_batch_params,
    // Schema
    schema_resolver_output_schema,
};
```

---

## 14. Integration Checklist

- [ ] Create `schema_resolver` module in `hagrid-agents` crate
- [ ] Add `AgentKind::SchemaResolver` variant to agent kind enum
- [ ] Add `AgentModelConfig::for_agent(&AgentKind::SchemaResolver)` with GPT-4o mini
- [ ] Implement `SchemaResolverAgent` struct with `run()` method
- [ ] Implement `schema_resolver_output_schema()` for structured output
- [ ] Implement type inference helpers (`infer_type_from_samples`, etc.)
- [ ] Implement template generation functions
- [ ] Implement batch size calculator
- [ ] Implement `ResolvedPlan` bridge struct
- [ ] Wire `SchemaResolverAgent` into `AgentPipeline.execute()`
- [ ] Add unit tests for all validation and inference functions
- [ ] Add TypeScript types to `src/types/schema-resolver.ts`
- [ ] Add Tauri IPC command for schema resolution (if needed as standalone)
- [ ] Test with sample Planner outputs against OpenRouter API
- [ ] Verify end-to-end pipeline: Prompt → Planner → SchemaResolver → BatchExecutor

---

## 15. Quick Start

```rust
use hagrid_agents::schema_resolver::*;
use hagrid_agents::planner::*;
use hagrid_llm::LlmRouter;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    // 1. Create the LLM router
    let router = LlmRouter::production(
        "sk-or-v1-...",
        "Hagrid",
        "https://hagrid.app",
    )?;

    // 2. Run the Planner first
    let planner = PlannerAgent::new(router.clone());
    let planner_input = build_planner_input_from_grid(&grid, &prompt).await?;
    let plan = planner.run(&planner_input).await?;

    // 3. Create the Schema Resolver agent
    let resolver = SchemaResolverAgent::new(router);

    // 4. Build Schema Resolver input from Planner output
    let resolver_input = SchemaResolverInput {
        plan,
        column_schemas: grid.column_schemas.clone(),
        sample_rows: grid.sample_rows(5),
        rag_context_summary: grid.rag_summaries(),
        constraints: SchemaResolverConstraints {
            total_rows: grid.row_count(),
            ..Default::default()
        },
    };

    // 5. Run the schema resolver
    let resolved = resolver.run(&resolver_input).await?;

    // 6. Inspect results
    println!("Resolved {} columns:", resolved.resolved_columns.len());
    for col in &resolved.resolved_columns {
        println!(
            "  {} → {:?} (confidence={:.2}, {})",
            col.name, col.col_type, col.type_confidence, col.type_reasoning
        );
    }
    println!(
        "Batch: size={}, count={}, ready={}",
        resolved.batch_size, resolved.batch_count, resolved.ready_for_execution
    );

    // 7. Bridge to BatchExecutor
    let resolved_plan = ResolvedPlan::from_resolver_output(&resolved, &grid.id);

    Ok(())
}
```

---

## 16. Cost Estimate

| Component | Model | Input Tokens | Output Tokens | Cost per Call |
|-----------|-------|-------------|---------------|---------------|
| Schema Resolver | GPT-4o mini | ~2,000 | ~1,000 | ~$0.001 |

The Schema Resolver runs **once per generation request**, so its cost is
negligible compared to the Batch Executor's per-cell calls. Even at 500
requests/minute via OpenRouter, a single resolution costs less than one cent.
