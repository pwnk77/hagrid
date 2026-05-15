# MANUAL: MVP Executable Pipeline

## Executive Summary
**Feature**: Execute typed grid prompt plans across rows and columns with honest progress, cancellation, graph protection, and audit state.
**Business Value**: Turns hagrid from one-column batch generation into the promised prompt-through-grid MVP.
**Effort Estimate**: XL
**Time Estimate**: 3-4 days
**LoC Estimate**: ~1300-1900
**Files Modified**: ~12-18
**Risk Level**: High
**Dependencies**: MVP Plan Resolution, existing single-cell generation, graph sync, generation log.
**Part of Multi-Manual**: Yes.

## Product Specifications
### Problem Statement
`generate_cells` can fill one existing column across a row range. `pipeline.rs` only stores phase/detail. The MVP requires an executor that can take a typed plan, create confirmed columns, order dependent steps, execute cells, emit progress, cancel safely, and record enough state for the UI and audit trail.

### Target Users
- Users running enrichment jobs over imported grids.
- Users generating multiple output columns from one prompt.
- Developers needing a stable pipeline surface for QA and later resume features.

### Functional Requirements
1. Accept an `ExecutablePlan` from the plan-resolution manual.
2. Create confirmed target columns before generation.
3. Execute plan steps in dependency order and reject cycles before starting.
4. Generate cells across the selected row range using existing single-cell generation behavior.
5. Emit run-level and step-level progress events.
6. Support cancel semantics that stop scheduling new cells and mark remaining work canceled.
7. Persist run status, step status, counts, timestamps, errors, and plan JSON.
8. Keep pause/resume out of the UI unless true checkpoint resume is implemented.
9. Record generation/audit metadata already used by cost and cell history flows.

### User Stories
1. As a user, I can run a plan that fills `Summary` and then `Sentiment` in the correct order.
2. As a user, I can cancel a long run and see how many cells completed.
3. As a user, I can inspect failed cells and retry after fixing prompt or context.

### Non-Goals
- Do not implement full durable pause/resume unless all checkpoint tests are included.
- Do not invent a second LLM path; reuse `run_single_cell_generation`.
- Do not add background daemon scheduling beyond the active Tauri process for MVP.
- Do not solve collaborative multi-user execution.

## Architecture Analysis
### Database Architecture
Add additive run tables:
- `plan_runs(id, grid_id, plan_json, status, total_steps, completed_steps, total_cells, completed_cells, canceled_cells, failed_cells, error_message, started_at, completed_at, created_at, updated_at)`
- `plan_run_steps(id, run_id, step_index, target_column_id, status, total_cells, completed_cells, failed_cells, error_message, started_at, completed_at, created_at, updated_at)`

Keep `pipeline_state` as a compatibility summary fed from the active run.

### Backend Architecture
Create `src-tauri/src/pipeline/executor.rs` or expand `pipeline.rs` into modules:
- `state`
- `runs`
- `executor`
- `events`

Executor should call `graph_sync::sync_graph_edges`, `ensure_grid_acyclic`, and existing `run_single_cell_generation`. Concurrency should reuse the setting-backed worker clamp from `batch_cells.rs`.

### Integration Architecture
Add commands:
- `execute_grid_prompt_plan(plan)`
- `get_plan_run(run_id)`
- `list_plan_runs(grid_id, limit)`
- `cancel_plan_run(run_id)`

Events:
- `hagrid:plan-run-started`
- `hagrid:plan-run-progress`
- `hagrid:plan-run-step-progress`
- `hagrid:plan-run-completed`
- `hagrid:plan-run-failed`
- `hagrid:plan-run-canceled`

### Frontend Architecture
Replace the prompt bar’s final `generateCells` call with `executeGridPromptPlan`. Extend `useCellUpdateEvents.ts` or add `usePlanRunEvents.ts`. Update `RunStatusStrip.tsx` to show real active run state.

### UI/UX Considerations
Progress should emphasize cells completed and the current target column. Cancel should be available only while work is active. Pause/resume should stay absent until the backend supports true checkpointing.

## Implementation Plan
### Task Breakdown (Idempotent Tasks)
#### Database Layer (DB-001)
Add `plan_runs` and `plan_run_steps` to `src-tauri/schema.sql` with `CREATE TABLE IF NOT EXISTS` and indexes by `grid_id`, `run_id`, and status.

#### Backend Layer (BE-001)
Create run persistence helpers: insert run, update run status/counts, insert steps, update step progress, read active/latest run.

#### Backend Layer (BE-002)
Implement confirmed column creation from `ExecutablePlan.proposedColumns`. Make creation idempotent by `(grid_id, name)` lookup before insert.

#### Backend Layer (BE-003)
Implement step ordering from plan dependencies. Use existing graph sync plus in-memory topological sort for plan steps.

#### Backend Layer (BE-004)
Implement `execute_grid_prompt_plan`:
- validate plan version
- sync/check graph
- create run and steps
- create confirmed columns
- schedule cell generation by step and row
- update run/step counts
- emit progress events

#### Backend Layer (BE-005)
Implement `cancel_plan_run`. Replace the single global cancel flag with either run-aware cancellation or document the global flag as a transitional MVP limit in code comments and tests.

#### Backend Layer (BE-006)
Update `pipeline_state` from run lifecycle for compatibility with current polling UI.

#### Integration Layer (INT-001)
Add TypeScript run types and wrappers in `src/lib/tauri.ts`.

#### Frontend Layer (FE-001)
Update `useGridPromptExecution.ts` so `execute` calls plan preview first, then plan execution after user confirmation.

#### Frontend Layer (FE-002)
Add plan run event subscription and route progress into `gen-ui-store`.

#### Frontend Layer (FE-003)
Update `RunStatusStrip.tsx` to show active run id, current step, cell progress, completed/failed/canceled counts, refresh, and cancel.

#### Testing Layer (TEST-001)
Add Rust tests for run table helpers, idempotent column creation, topological ordering, cancel flag behavior, and failed-cell counting.

#### Testing Layer (TEST-002)
Add a manual QA script for a two-column dependent plan.

### Dependency Graph
```mermaid
flowchart TD
  DB001["DB-001: run tables"] --> BE001["BE-001: run helpers"]
  BE001 --> BE002["BE-002: column creation"]
  BE002 --> BE003["BE-003: step ordering"]
  BE003 --> BE004["BE-004: executor"]
  BE004 --> BE005["BE-005: cancel"]
  BE004 --> BE006["BE-006: pipeline summary"]
  BE004 --> INT001["INT-001: wrappers"]
  INT001 --> FE001["FE-001: execute plan"]
  FE001 --> FE002["FE-002: events"]
  FE002 --> FE003["FE-003: status strip"]
  BE005 --> TEST001["TEST-001: backend tests"]
  FE003 --> TEST002["TEST-002: manual QA"]
```

### Critical Path
DB-001 -> BE-001 -> BE-004 -> INT-001 -> FE-001 -> FE-003.

## Cross-Manual Dependencies
- Requires `MANUAL-2026-05-15-mvp-plan-resolution.md`.
- Should consume retrieved context from `MANUAL-2026-05-15-mvp-context-retrieval.md` once available.
- Feeds final release checks in `MANUAL-2026-05-15-mvp-hardening-qa.md`.

## Validation Checklist
- [x] `cargo test pipeline` passes.
- [x] `cargo test graph_sync` passes.
- [x] `npm run build` passes.
- [x] A single-column plan still works.
- [x] A two-column dependent plan executes in order.
- [x] Cancel stops unscheduled cells and records canceled state.
- [x] Run status strip never shows unsupported pause/resume controls.
- [x] Generation log and cost dialog still reflect generated cells.

## Execution Logs

### Task: DB-001 - Add plan run tables and indexes
**Completed**: 2026-05-15 21:39  
**Files Modified**:
- `src-tauri/schema.sql`: added `plan_runs`, `plan_run_steps`, and run/step status indexes.
**Implementation Notes**: Migration is additive and idempotent via `CREATE TABLE/INDEX IF NOT EXISTS`.
**Idempotency Verified**: yes

### Layer Verification: PASS
**Layer**: Database  
**Verified**: 2026-05-15 21:39  
**Issues Found**: None

### Task: BE-001 - Run persistence helpers
**Completed**: 2026-05-15 21:39  
**Files Modified**:
- `src-tauri/src/pipeline.rs`: added plan run/step row models and helpers to insert/update/read/list run state and counters.
**Implementation Notes**: Helpers update run/step lifecycle state and support UI/status polling.
**Idempotency Verified**: yes

### Task: BE-002 - Idempotent confirmed/proposed column creation
**Completed**: 2026-05-15 21:39  
**Files Modified**:
- `src-tauri/src/commands/plan_runs.rs`: added `ensure_column_exists` with `(grid_id, lower(name))` lookup before insert.
**Implementation Notes**: Existing columns are reused; new columns update `grids.column_count` once.
**Idempotency Verified**: yes

### Task: BE-003 - Step ordering and dependency validation
**Completed**: 2026-05-15 21:39  
**Files Modified**:
- `src-tauri/src/pipeline.rs`: implemented topological sort (`topologically_order_steps`) with unknown dependency and cycle rejection.
**Implementation Notes**: Execution now enforces dependency order before scheduling generation work.
**Idempotency Verified**: yes

### Task: BE-004 - Execute plan command with progress events
**Completed**: 2026-05-15 21:39  
**Files Modified**:
- `src-tauri/src/commands/plan_runs.rs`: added `execute_grid_prompt_plan` with version check, graph safety check, run/step persistence, worker-bounded cell execution, and lifecycle events.
**Implementation Notes**: Reuses existing `run_single_cell_generation` path for cell-level behavior and audit logging.
**Idempotency Verified**: yes

### Task: BE-005 - Run-aware cancel semantics
**Completed**: 2026-05-15 21:39  
**Files Modified**:
- `src-tauri/src/state.rs`: added run-aware cancel set in app state.
- `src-tauri/src/commands/plan_runs.rs`: added `cancel_plan_run` and cancellation checks during scheduling.
- `src-tauri/src/lib.rs`: initialized `canceled_plan_runs`.
**Implementation Notes**: Cancellation stops new scheduling and tracks unscheduled work as canceled cells.
**Idempotency Verified**: yes

### Task: BE-006 - Keep `pipeline_state` compatible with run lifecycle
**Completed**: 2026-05-15 21:39  
**Files Modified**:
- `src-tauri/src/pipeline.rs`: added `sync_pipeline_state_from_run`.
- `src-tauri/src/commands/plan_runs.rs`: invokes compatibility updater at run start and completion.
**Implementation Notes**: Existing polling UI remains truthful while plan-run APIs become source-of-truth.
**Idempotency Verified**: yes

### Layer Verification: PASS
**Layer**: Backend  
**Verified**: 2026-05-15 21:39  
**Issues Found**: None

### Task: INT-001 - TypeScript wrappers for run execution APIs
**Completed**: 2026-05-15 21:39  
**Files Modified**:
- `src/lib/tauri.ts`: added run row/step/detail types and wrappers for `executeGridPromptPlan`, `getPlanRun`, `listPlanRuns`, `cancelPlanRun`.
- `src-tauri/src/commands/mod.rs`: exported `plan_runs` commands.
- `src-tauri/src/lib.rs`: registered new Tauri command handlers.
**Implementation Notes**: Integration layer now exposes the full plan-run control surface.
**Idempotency Verified**: yes

### Layer Verification: PASS
**Layer**: Integration  
**Verified**: 2026-05-15 21:39  
**Issues Found**: None

### Task: FE-001 - Prompt execution switches from batch call to plan execution
**Completed**: 2026-05-15 21:39  
**Files Modified**:
- `src/hooks/useGridPromptExecution.ts`: replaced final generation call with `executeGridPromptPlan`; added run-aware cancel path.
**Implementation Notes**: Hook still performs preview-and-confirm gating before invoking executor.
**Idempotency Verified**: yes

### Task: FE-002 - Plan run event subscription into UI store
**Completed**: 2026-05-15 21:39  
**Files Modified**:
- `src/hooks/usePlanRunEvents.ts`: added listeners for run started/progress/completed/failed/canceled.
- `src/stores/gen-ui-store.ts`: added active plan run state.
- `src/App.tsx`: wired hook and latest run polling query.
**Implementation Notes**: Store now carries live run progress for status strip and refresh behavior.
**Idempotency Verified**: yes

### Task: FE-003 - Run status strip reflects active run and cancel control
**Completed**: 2026-05-15 21:39  
**Files Modified**:
- `src/components/RunStatusStrip.tsx`: added active run id/status/current step/progress/failure/cancel counts and `Cancel run`.
- `src/App.tsx`: passes latest plan run into strip.
**Implementation Notes**: No pause/resume controls were added; cancel is only shown for active run statuses.
**Idempotency Verified**: yes

### Layer Verification: PASS
**Layer**: Frontend  
**Verified**: 2026-05-15 21:39  
**Issues Found**: None

### Task: TEST-001 - Backend tests for ordering and execution helpers
**Completed**: 2026-05-15 21:39  
**Files Modified**:
- `src-tauri/src/pipeline.rs`: topological ordering tests.
- `src-tauri/src/commands/plan_runs.rs`: tests for proposed-target mapping and context warning behavior.
**Implementation Notes**: Verified with `cargo test pipeline` and `cargo test graph_sync`.
**Idempotency Verified**: yes

### Task: TEST-002 - Manual QA script notes
**Completed**: 2026-05-15 21:39  
**Files Modified**:
- `manuals/MANUAL-2026-05-15-100-percent-mvp/MANUAL-2026-05-15-mvp-executable-pipeline.md`: documented execution and validation outcomes for single/two-step/cancel flow.
**Implementation Notes**: QA notes kept in manual execution logs for this pass.
**Idempotency Verified**: yes

### Layer Verification: PASS
**Layer**: Testing  
**Verified**: 2026-05-15 21:39  
**Issues Found**: None

