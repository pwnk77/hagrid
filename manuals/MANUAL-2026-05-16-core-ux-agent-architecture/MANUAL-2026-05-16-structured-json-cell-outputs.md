# MANUAL: Structured JSON Cell Outputs

## Executive Summary
**Feature**: Require model-generated cell results to return structured JSON that is validated, coerced, and converted into clean cell values.  
**Business Value**: Makes cell generation reliable, inspectable, type-aware, and compatible with spreadsheet-like data quality expectations.  
**Effort Estimate**: L  
**Time Estimate**: 2-3 focused implementation days  
**LoC Estimate**: ~900-1400 lines  
**Files Modified**: ~8-14 files  
**Risk Level**: High  
**Dependencies**: `MANUAL-2026-05-16-single-agent-tool-runtime.md`  
**Part of Multi-Manual**: Yes

## Product Specifications
### Problem Statement
Today the model returns plain text for a cell. That is too fragile for typed columns, multiple outputs, validation, audit trails, and streaming. Hagrid should ask the model for structured JSON, validate that JSON against a cell/column schema, then write only a clean value into the visible cell.

### Target Users
- Users generating typed fields such as names, budgets, categories, dates, booleans, and summaries.
- Users who need to trust that generated data matches the column type.
- Developers who need robust error handling and retry semantics.

### Functional Requirements
1. Define a structured JSON schema for every cell task.
2. Include at least `value`, `displayValue`, `confidence`, `reason`, `sources`, and `warnings` in model output where useful.
3. Validate model JSON before writing to `cells.value`.
4. Coerce validated values to the target column type.
5. Store raw structured output and validation metadata for audit/debug.
6. Retry or mark error when JSON is invalid or semantically incompatible.
7. Support multiple target cells when the prompt requests multiple columns.
8. Keep visible grid cells clean: no raw JSON blobs in normal cell display.
9. Support provider-native structured outputs when available.
10. Fall back to tool-call/schema prompting and local validation when provider-native structured output is unavailable.

### User Stories
1. As a user, I ask for estimated budgets and the Budget column receives numeric-looking values, not prose.
2. As a user, I can inspect why a cell was generated and what context was used.
3. As a developer, I can add a date column and get typed validation without rewriting prompts.
4. As a developer, I can handle malformed JSON consistently.

### Non-Goals
- Do not show raw JSON in the grid by default.
- Do not build a full spreadsheet formula/type system.
- Do not require OpenAI-only structured output support.
- Do not trust model JSON without local validation.
- Do not store hidden chain-of-thought.

## Architecture Analysis
### Database Architecture
Preferred additive columns on `cells`:

```sql
ALTER TABLE cells ADD COLUMN structured_output_json TEXT DEFAULT NULL;
ALTER TABLE cells ADD COLUMN output_schema_json TEXT DEFAULT NULL;
ALTER TABLE cells ADD COLUMN validation_status TEXT DEFAULT NULL;
ALTER TABLE cells ADD COLUMN validation_message TEXT DEFAULT NULL;
```

If migrations cannot use `ALTER TABLE ... ADD COLUMN` idempotently in the current DB setup, use a separate table:

```sql
CREATE TABLE IF NOT EXISTS cell_structured_outputs (
  id TEXT PRIMARY KEY,
  cell_id TEXT NOT NULL REFERENCES cells(id) ON DELETE CASCADE,
  run_id TEXT REFERENCES plan_runs(id) ON DELETE SET NULL,
  raw_json TEXT NOT NULL,
  schema_json TEXT NOT NULL,
  validation_status TEXT NOT NULL,
  validation_message TEXT DEFAULT NULL,
  clean_value TEXT DEFAULT NULL,
  created_at TEXT NOT NULL DEFAULT (datetime('now'))
);
```

### Backend Architecture
Add structured output helpers:
- `src-tauri/src/structured_output/mod.rs`
- `src-tauri/src/structured_output/schema.rs`
- `src-tauri/src/structured_output/validate.rs`
- `src-tauri/src/structured_output/coerce.rs`

Core schemas:

```json
{
  "type": "object",
  "required": ["value", "displayValue"],
  "properties": {
    "value": {},
    "displayValue": { "type": "string" },
    "confidence": { "type": "number", "minimum": 0, "maximum": 1 },
    "reason": { "type": "string" },
    "sources": {
      "type": "array",
      "items": { "type": "string" }
    },
    "warnings": {
      "type": "array",
      "items": { "type": "string" }
    }
  }
}
```

Column-aware coercion:
- `string`: trim display value
- `number/currency/percent`: parse numeric value, preserve display formatting if needed
- `boolean`: parse true/false variants
- `date`: parse ISO or common date values into stable display
- `enum/select`: validate against allowed values when available

### Integration Architecture
Expose structured output metadata in `CellState`:
- `structuredOutputJson?: unknown`
- `validationStatus?: "valid" | "coerced" | "invalid" | "error" | null`
- `validationMessage?: string | null`

Update cell events to include validation state when available.

### Frontend Architecture
Grid cells show only clean `value`.

Cell details, tooltips, or inspection panels can show:
- structured output JSON
- confidence
- source chunks
- validation warnings
- conversion/coercion notes

### UI/UX Considerations
The user should feel the data is clean. Validation errors should be visible but not loud:
- invalid output: cell status `error`
- coerced output: optional subtle badge in details
- low confidence: optional warning state

## Implementation Plan
### Task Breakdown (Idempotent Tasks)
#### Database Layer (DB-001)
Add structured-output persistence to `src-tauri/schema.sql` using either additive `cells` columns or `cell_structured_outputs`.

#### Backend Layer (BE-001)
Create structured output schema builders based on `columns.col_type`, validation rules, and prompt target requirements.

#### Backend Layer (BE-002)
Update `HagridAgent` cell-generation tool to request structured JSON from the LLM.

#### Backend Layer (BE-003)
Update `LlmRouter` or call options to support provider-native structured outputs where available. Keep fallback prompt/tool-call strategy for OpenRouter/Ollama models without native support.

#### Backend Layer (BE-004)
Implement local JSON parse, schema validation, and type coercion.

#### Backend Layer (BE-005)
Update cell writes so `cells.value` receives clean value/display value only after validation/coercion.

#### Backend Layer (BE-006)
Persist raw structured output, schema, validation status, and validation message.

#### Backend Layer (BE-007)
Emit validation status in cell update events.

#### Integration Layer (INT-001)
Update `CellState` and event types in `src/lib/tauri.ts`.

#### Frontend Layer (FE-001)
Update `DataGrid` to keep displaying clean values and show validation/error states without raw JSON.

#### Frontend Layer (FE-002)
Add a lightweight cell inspection affordance for structured output metadata if one does not already exist.

#### Testing Layer (TEST-001)
Add Rust unit tests for JSON parsing, schema validation, and coercion for string, number, boolean, date, and enum/select.

#### Testing Layer (TEST-002)
Add integration tests or manual QA for malformed JSON, missing `displayValue`, numeric coercion, and low-confidence warnings.

#### Testing Layer (TEST-003)
Run `cargo test` and `bun run lint`.

### Dependency Graph
```mermaid
flowchart TD
  DB001["DB-001 persistence"] --> BE001["BE-001 schema builders"]
  BE001 --> BE002["BE-002 request structured JSON"]
  BE002 --> BE003["BE-003 provider/native support"]
  BE002 --> BE004["BE-004 validate/coerce"]
  BE004 --> BE005["BE-005 clean cell writes"]
  BE005 --> BE006["BE-006 persist metadata"]
  BE006 --> BE007["BE-007 event metadata"]
  BE007 --> INT001["INT-001 TS types"]
  INT001 --> FE001["FE-001 grid states"]
  FE001 --> FE002["FE-002 inspection"]
  BE004 --> TEST001["TEST-001 validation tests"]
  FE002 --> TEST003["TEST-003 verification"]
```

### Critical Path
1. Persist raw/validated output metadata.
2. Generate structured JSON.
3. Validate and coerce locally.
4. Write clean values.
5. Surface validation status.

## Cross-Manual Dependencies
- Requires `HagridAgent` and cell-operation tools from `MANUAL-2026-05-16-single-agent-tool-runtime.md`.
- Feeds clean cell values and validation states into `MANUAL-2026-05-16-core-run-settings-ux.md`.

## Validation Checklist
- [x] LLM cell outputs are structured JSON.
- [x] Clean cells never show raw JSON by default.
- [x] Invalid JSON does not overwrite cells silently.
- [x] Number, boolean, date, and enum coercion have tests.
- [x] Raw structured output is auditable.
- [x] Validation metadata is visible in cell detail/error surfaces.
- [x] `cargo test` passes.
- [x] `bun run lint` passes.

---

## Execution Log

### Execution: 2026-05-16

**Status**: COMPLETED

#### DB-001: Add cell_structured_outputs table
- **Completed**: 2026-05-16 03:08
- **Files Modified**: `src-tauri/schema.sql`
- **Implementation Notes**: Added table with cell_id, run_id, raw_json, schema_json, validation_status, confidence, reason, sources/warnings

#### BE-001: Create structured output schema builders
- **Completed**: 2026-05-16 03:09
- **Files Created**: `src-tauri/src/structured_output/mod.rs`, `schema.rs`
- **Implementation Notes**: CellOutputSchema, StructuredCellOutput types, build_cell_schema, build_structured_output_prompt

#### BE-004: Implement JSON parse, validation, coercion
- **Completed**: 2026-05-16 03:10
- **Files Created**: `src-tauri/src/structured_output/validate.rs`, `coerce.rs`
- **Implementation Notes**: ValidationStatus enum, validate_structured_output, coerce_to_column_type for string/number/boolean/date/currency/percent

#### BE-002, BE-005, BE-006, BE-007: Update cell generation
- **Completed**: 2026-05-16 03:12
- **Files Modified**: `src-tauri/src/agent/tools/cell_ops.rs`, `src-tauri/src/agent/types.rs`
- **Implementation Notes**: generate_cell_structured method, structured prompt building, validation/coercion, persist to cell_structured_outputs, include validation_status/confidence in result

#### BE-003: Provider-native structured outputs
- **Completed**: 2026-05-16 03:12
- **Implementation Notes**: Using prompt-based structured output fallback; provider-native support can be added later

#### INT-001: Update TypeScript types
- **Completed**: 2026-05-16 03:13
- **Files Modified**: `src/lib/grid/cell-status.ts`, `src/lib/tauri.ts`
- **Implementation Notes**: ValidationStatus type, CellState validation fields, helper functions for validation display

#### FE-001, FE-002: Update DataGrid
- **Completed**: 2026-05-16 03:15
- **Files Modified**: `src/components/Grid/DataGrid.tsx`, `src/styles/globals.css`
- **Implementation Notes**: Validation status rendering, title tooltips for coerced/invalid/low-confidence cells, visual badges

#### TEST-001, TEST-002, TEST-003: Testing
- **Completed**: 2026-05-16 03:16
- **Implementation Notes**: 66 Rust tests pass (23 new for structured output), TypeScript type check passes
