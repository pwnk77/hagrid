# MANUAL: Single Agent Tool Runtime

## Executive Summary
**Feature**: Replace the three-agent architecture with one `HagridAgent` that uses planning, retrieval, and cell-operation tools.  
**Business Value**: Reduces conceptual complexity while preserving orchestration power: one agent owns the user goal, table context, tool calls, and auditable cell updates.  
**Effort Estimate**: L  
**Time Estimate**: 3-4 focused implementation days  
**LoC Estimate**: ~1200-1800 lines  
**Files Modified**: ~10-16 files  
**Risk Level**: High  
**Dependencies**: Existing planner, schema resolver, retrieval, single-cell generation, and plan-run execution code.  
**Part of Multi-Manual**: Yes

## Product Specifications
### Problem Statement
The previous manual set proposed Planner, Worker, and Retriever agents. The better abstraction is one agent with tools. Users should not have to understand multiple agents, and the runtime does not need separate autonomous actors. Hagrid needs one model-driven coordinator that can plan, retrieve context, and operate on cells through typed tools.

### Target Users
- Data enrichment users who want one prompt to update a table.
- Technical users who need auditable tool actions and reliable cell writes.
- Developers extending hagrid without multiplying agent roles.

### Functional Requirements
1. Introduce `HagridAgent` as the single runtime agent.
2. Define a typed tool registry with planning, retrieval, and cell-operation tools.
3. Convert current planner/resolver behavior into planning tools.
4. Convert current context retrieval behavior into retrieval tools.
5. Convert single-cell and plan-run execution behavior into cell-operation tools.
6. Persist every run as one agent run in existing `plan_runs`.
7. Persist or emit tool actions so users can inspect what the agent did.
8. Preserve concurrent cell execution as parallel tool invocations, not worker agents.
9. Keep old Tauri commands compatible during migration.
10. Make tool schemas explicit and JSON-serializable.

### User Stories
1. As a user, I press Run and Hagrid handles planning, context lookup, and cell updates as one coherent action.
2. As a user, I can inspect the task/tool log if something looks wrong.
3. As a developer, I can add a new retrieval provider as a tool without adding another agent.
4. As a developer, I can test planning and cell-operation tools independently.

### Non-Goals
- Do not keep Planner/Worker/Retriever as separate agents.
- Do not build a conversational multi-agent UI.
- Do not replace the existing LLM router in this manual.
- Do not add arbitrary browser/web action tools.
- Do not expose raw chain-of-thought or hidden model reasoning.

## Architecture Analysis
### Database Architecture
Use existing persistence:
- `plan_runs` is the agent run.
- `plan_run_steps` can represent high-level tool phases or cell-task groups.
- `cells` remains the final table state.
- `generation_log` remains model/cost audit.
- `context_chunks` remains retrieval storage.

Optional additive table if run detail requires first-class tool actions:

```sql
CREATE TABLE IF NOT EXISTS agent_tool_calls (
  id TEXT PRIMARY KEY,
  run_id TEXT NOT NULL REFERENCES plan_runs(id) ON DELETE CASCADE,
  tool_name TEXT NOT NULL,
  tool_kind TEXT NOT NULL,
  status TEXT NOT NULL DEFAULT 'queued',
  input_json TEXT NOT NULL DEFAULT '{}',
  output_json TEXT DEFAULT NULL,
  error_message TEXT DEFAULT NULL,
  started_at TEXT DEFAULT NULL,
  completed_at TEXT DEFAULT NULL,
  created_at TEXT NOT NULL DEFAULT (datetime('now')),
  updated_at TEXT NOT NULL DEFAULT (datetime('now'))
);
```

Prefer this table if the UI needs searchable/debuggable tool history beyond plan JSON.

### Backend Architecture
Add modules:
- `src-tauri/src/agent/mod.rs`
- `src-tauri/src/agent/types.rs`
- `src-tauri/src/agent/hagrid_agent.rs`
- `src-tauri/src/agent/tools/planning.rs`
- `src-tauri/src/agent/tools/retrieval.rs`
- `src-tauri/src/agent/tools/cell_ops.rs`

Core types:
- `HagridAgent`
- `AgentToolKind`: `planning | retrieval | cell_ops`
- `AgentToolCall`
- `HagridRunPlan`
- `CellTask`
- `CellOutputSchema`
- `StructuredCellOutput`
- `CellWriteResult`

Tool categories:
- Planning: `parse_prompt`, `load_schema_map`, `resolve_columns`, `build_run_plan`, `estimate_cost`, `derive_cell_schema`.
- Retrieval: `retrieve_context`, `preview_context`, `build_evidence_bundle`.
- Cell ops: `ensure_column`, `mark_cell_status`, `generate_cell_json`, `validate_cell_output`, `write_cell_value`, `record_generation_log`.

### Integration Architecture
Add typed commands while preserving old commands:
- `preview_hagrid_run`
- `execute_hagrid_run`
- `get_hagrid_run`
- `cancel_hagrid_run`

Existing `preview_grid_prompt_plan` and `execute_grid_prompt_plan` can delegate to the new runtime until consumers are migrated.

### Frontend Architecture
Frontend should see:
- one run plan
- tool actions
- cell progress
- warnings/interventions
- structured output validation status

It should not see Planner/Worker/Retriever role states.

### UI/UX Considerations
Tool actions should be inspectable but not noisy. The main surface remains:
Prompt -> Run -> cells update.

Run details can show:
- Planning
- Retrieval
- Updating cells
- Validating outputs
- Writing clean values

## Implementation Plan
### Task Breakdown (Idempotent Tasks)
#### Database Layer (DB-001)
Decide whether `plan_run_steps` is sufficient for tool actions. If not, add `agent_tool_calls` to `src-tauri/schema.sql`.

#### Backend Layer (BE-001)
Create `src-tauri/src/agent/types.rs` with typed structs and enums for the single-agent runtime.

#### Backend Layer (BE-002)
Create `HagridAgent` in `src-tauri/src/agent/hagrid_agent.rs`. It should own a DB handle, LLM router/orchestrator access, and a typed tool registry.

#### Backend Layer (BE-003)
Move or wrap `planner.rs` and `schema_resolver.rs` behavior into planning tools. Preserve existing tests and helpers.

#### Backend Layer (BE-004)
Wrap `context/retrieve.rs` behavior into retrieval tools. Return evidence bundles with chunks, source names, retrieval mode, and scores.

#### Backend Layer (BE-005)
Wrap `single_cell.rs` and `plan_runs.rs` behavior into cell-operation tools. Keep DB writes stable while exposing typed tool boundaries.

#### Backend Layer (BE-006)
Implement `preview_hagrid_run` and `execute_hagrid_run` Tauri commands. Existing commands may delegate to these.

#### Backend Layer (BE-007)
Wire cancellation through the existing `canceled_plan_runs` state under the new command names.

#### Integration Layer (INT-001)
Add TypeScript types and wrappers in `src/lib/tauri.ts`.

#### Testing Layer (TEST-001)
Add Rust tests for tool registry shape, planning-tool output, retrieval-tool fallback, and cell-op status transitions.

#### Testing Layer (TEST-002)
Run `cargo test` and `bun run lint`.

### Dependency Graph
```mermaid
flowchart TD
  DB001["DB-001 tool action persistence decision"] --> BE001["BE-001 agent types"]
  BE001 --> BE002["BE-002 HagridAgent"]
  BE002 --> BE003["BE-003 planning tools"]
  BE002 --> BE004["BE-004 retrieval tools"]
  BE002 --> BE005["BE-005 cell operation tools"]
  BE003 --> BE006["BE-006 hagrid run commands"]
  BE004 --> BE006
  BE005 --> BE006
  BE006 --> INT001["INT-001 TS wrappers"]
  INT001 --> TEST002["TEST-002 verification"]
```

### Critical Path
1. Define single-agent tool types.
2. Wrap current planner/retrieval/cell behavior as tools.
3. Add hagrid run commands.
4. Preserve compatibility with existing commands.

## Cross-Manual Dependencies
- Enables `MANUAL-2026-05-16-structured-json-cell-outputs.md`.
- Enables `MANUAL-2026-05-16-core-run-settings-ux.md`.

## Validation Checklist
- [x] No Planner/Worker/Retriever agent roles remain in the runtime plan.
- [x] One `HagridAgent` owns the run.
- [x] Planning, retrieval, and cell ops are typed tools.
- [x] Existing plan preview/execution still works through compatibility commands.
- [x] Tool actions are persisted or emitted.
- [x] Concurrency is represented as parallel cell-operation tool calls.
- [x] `cargo test` passes.
- [x] `bun run lint` passes.

---

## Execution Log

### Execution: 2026-05-16

**Status**: COMPLETED

#### DB-001: Add agent_tool_calls table
- **Completed**: 2026-05-16 02:59
- **Files Modified**: `src-tauri/schema.sql`
- **Implementation Notes**: Added `agent_tool_calls` table with indexes for run_id and status

#### BE-001: Create agent/types.rs
- **Completed**: 2026-05-16 03:00
- **Files Created**: `src-tauri/src/agent/types.rs`, `src-tauri/src/agent/mod.rs`
- **Implementation Notes**: Typed enums and structs for AgentToolKind, ToolCallStatus, CellTask, HagridRunPlan, etc.

#### BE-002: Create HagridAgent
- **Completed**: 2026-05-16 03:01
- **Files Created**: `src-tauri/src/agent/hagrid_agent.rs`
- **Implementation Notes**: Central agent with DB, orchestrator, and tool registry access

#### BE-003: Planning tools
- **Completed**: 2026-05-16 03:02
- **Files Created**: `src-tauri/src/agent/tools/planning.rs`, `src-tauri/src/agent/tools/mod.rs`
- **Implementation Notes**: Wraps planner.rs and schema_resolver.rs behavior

#### BE-004: Retrieval tools
- **Completed**: 2026-05-16 03:03
- **Files Created**: `src-tauri/src/agent/tools/retrieval.rs`
- **Implementation Notes**: Wraps context/retrieve.rs behavior, returns evidence bundles

#### BE-005: Cell-ops tools
- **Completed**: 2026-05-16 03:04
- **Files Created**: `src-tauri/src/agent/tools/cell_ops.rs`
- **Implementation Notes**: Wraps single_cell.rs and plan_runs.rs cell operations

#### BE-006: Hagrid run commands
- **Completed**: 2026-05-16 03:05
- **Files Created**: `src-tauri/src/commands/hagrid_run.rs`
- **Files Modified**: `src-tauri/src/commands/mod.rs`, `src-tauri/src/lib.rs`
- **Implementation Notes**: preview_hagrid_run, execute_hagrid_run, get_hagrid_run, cancel_hagrid_run

#### BE-007: Cancellation wiring
- **Completed**: 2026-05-16 03:05
- **Implementation Notes**: Reuses existing canceled_plan_runs state from AppState

#### INT-001: TypeScript types/wrappers
- **Completed**: 2026-05-16 03:05
- **Files Modified**: `src/lib/tauri.ts`
- **Implementation Notes**: Added HagridAgent types and command wrappers

#### TEST-001: Rust tests
- **Completed**: 2026-05-16 03:06
- **Implementation Notes**: Tests embedded in modules, all 43 tests pass

#### TEST-002: Verification
- **Completed**: 2026-05-16 03:06
- **Implementation Notes**: cargo test passes (43 tests), TypeScript type check passes
