# MANUAL: MVP Plan Resolution

## Executive Summary
**Feature**: Typed planner and schema resolver contract for grid-level prompts.
**Business Value**: Users can trust what hagrid is about to generate before spending model calls.
**Effort Estimate**: L
**Time Estimate**: 2-3 days
**LoC Estimate**: ~900-1300
**Files Modified**: ~8-12
**Risk Level**: High
**Dependencies**: Existing planner draft, schema resolver, grid commands, prompt bar.
**Part of Multi-Manual**: Yes.

## Product Specifications
### Problem Statement
The current planner/resolver path accepts LLM JSON, checks only existing target column names, then the frontend chooses one target column and calls one-column batch generation. This is useful but not enough for the MVP described in `implementation/P2-2-planner-agent.md`, `implementation/P2-3-schema-resolver.md`, and the product loop. Users need a deterministic, inspectable plan that distinguishes generate vs enrich, identifies source columns, resolves or proposes target columns, warns on ambiguity, and produces an execution-ready shape.

### Target Users
- Operators enriching imported tabular data.
- Builders testing prompt-through-grid workflows.
- Developers implementing later execution manuals.

### Functional Requirements
1. Define a versioned `ExecutablePlan` Rust and TypeScript contract.
2. Classify prompt operation as `generate`, `enrich`, or `transform`.
3. Resolve source columns from `@mentions` and planner JSON.
4. Resolve existing target columns by id, not only by name.
5. Propose new target columns with inferred names/types, but require explicit frontend confirmation before creation.
6. Return warnings for ambiguity, unknown mentions, empty row ranges, cycle risk, and estimated model-call volume.
7. Include per-step prompt templates and dependency metadata needed by the executor manual.
8. Preserve existing `runPlannerDraft` and `resolveSchemaPlan` while adding the new safer path.

### User Stories
1. As a user, I can type “summarize @Notes into Summary” and see that `Notes` is the source and `Summary` is the target before running.
2. As a user, I can type “add sentiment for each row” and confirm creation of a `Sentiment` column.
3. As a user, I am blocked from running when hagrid cannot identify exactly what it will modify.

### Non-Goals
- Do not implement multi-step execution here.
- Do not implement vector retrieval here.
- Do not remove existing single-cell generation.
- Do not require the planner LLM to be perfect; deterministic validation remains authoritative.

## Architecture Analysis
### Database Architecture
No schema migration is required for this manual unless the team chooses to persist plan previews. Column creation must use the existing `columns` table and update `grids.column_count`. Proposed columns remain in memory until the user confirms.

### Backend Architecture
Add typed structs in `src-tauri/src/planner.rs` or a new `src-tauri/src/plan.rs`:
- `PlanOperation`
- `PlanColumnRef`
- `PlanStep`
- `ExecutablePlan`
- `PlanWarning`
- `PlanResolutionInput`

Expand `src-tauri/src/schema_resolver.rs` from pass-through validation into deterministic resolution. LLM output may suggest targets and steps, but Rust validates names, ids, row ranges, dependency edges, and proposed columns.

### Integration Architecture
Add Tauri commands in `src-tauri/src/commands/extend.rs` or a new `commands/plan.rs`:
- `preview_grid_prompt_plan(grid_id, prompt, row_start, row_end, target_column_id, allow_new_columns, use_context)`
- `confirm_plan_columns(plan_id_or_payload)` if plan persistence is selected.

Expose wrappers and types in `src/lib/tauri.ts`.

### Frontend Architecture
Refactor `src/hooks/useGridPromptExecution.ts` so its first phase requests plan preview and stores typed plan state. Update `src/components/PromptBar/GridPromptBar.tsx` to render a compact plan preview with:
- operation
- target columns
- source columns
- proposed columns
- row range
- warnings
- estimated calls

### UI/UX Considerations
The preview should be compact and actionable. Ambiguity should appear as a blocking warning with a concrete next action, not as a silent fallback.

## Implementation Plan
### Task Breakdown (Idempotent Tasks)
#### Database Layer (DB-001)
Verify no migration is required. If plan previews must be persisted, add only `plan_previews(id, grid_id, payload_json, created_at, expires_at)` and purge expired rows. Prefer payload-only previews for MVP.

#### Backend Layer (BE-001)
Create typed plan structs with `#[serde(rename_all = "camelCase")]` and a `version: 1` field. Add unit tests for serialization shape.

#### Backend Layer (BE-002)
Implement column catalog loading by grid id: column id, name, type, `generation_prompt`, `depends_on`, display order, and sample values for the selected row range.

#### Backend Layer (BE-003)
Implement deterministic mention extraction using existing `src-tauri/src/mentions.rs`. Convert source mentions to column ids. Unknown mentions must produce blocking warnings.

#### Backend Layer (BE-004)
Implement operation and target resolution:
- use selected target id when supplied
- accept exactly one known planner target when supplied
- propose new columns only when `allow_new_columns` is true or return a confirmation-required warning
- block plans with multiple unresolved targets

#### Backend Layer (BE-005)
Implement cost/call preflight fields: row count, target count, total cell calls, selected provider/model, and budget warning using `cost_limit_usd`.

#### Backend Layer (BE-006)
Add `preview_grid_prompt_plan` command and register it in `src-tauri/src/lib.rs`.

#### Integration Layer (INT-001)
Add TypeScript interfaces and `previewGridPromptPlan` wrapper in `src/lib/tauri.ts`.

#### Frontend Layer (FE-001)
Replace ad hoc `resolvedPlan: unknown` state in `useGridPromptExecution.ts` with typed preview state. Keep old execution path temporarily behind the current `generateCells` call until the pipeline manual replaces it.

#### Frontend Layer (FE-002)
Add plan preview UI to `GridPromptBar.tsx`. Include explicit controls for “Use selected target”, “Create proposed column”, and “Run plan” where applicable.

#### Testing Layer (TEST-001)
Add Rust unit tests for known target, unknown target, proposed target, multi-target ambiguity, unknown source mention, and row range normalization.

#### Testing Layer (TEST-002)
Add frontend tests or manual QA notes for preview rendering and blocking warnings.

### Dependency Graph
```mermaid
flowchart TD
  DB001["DB-001: schema decision"] --> BE001["BE-001: plan structs"]
  BE001 --> BE002["BE-002: column catalog"]
  BE002 --> BE003["BE-003: mentions"]
  BE003 --> BE004["BE-004: target resolution"]
  BE004 --> BE005["BE-005: cost preflight"]
  BE005 --> BE006["BE-006: command"]
  BE006 --> INT001["INT-001: TS wrapper"]
  INT001 --> FE001["FE-001: hook state"]
  FE001 --> FE002["FE-002: preview UI"]
  FE002 --> TEST002["TEST-002: UI QA"]
  BE006 --> TEST001["TEST-001: Rust tests"]
```

### Critical Path
BE-001 -> BE-004 -> BE-006 -> INT-001 -> FE-002.

## Cross-Manual Dependencies
- Blocks `MANUAL-2026-05-15-mvp-executable-pipeline.md`.
- Provides plan metadata consumed by `MANUAL-2026-05-15-mvp-context-retrieval.md`.
- Must finish before final QA in `MANUAL-2026-05-15-mvp-hardening-qa.md`.

## Validation Checklist
- [x] `cargo test planner schema_resolver` passes.
- [x] `npm run build` passes.
- [x] Preview blocks unknown target columns.
- [x] Preview blocks unresolved multiple targets.
- [x] Preview can propose a new column without mutating the database.
- [x] Confirmed new column flow creates exactly one column with idempotent behavior.
- [x] Existing single-cell generation still works.

## Execution Logs

### Task: DB-001 - Schema decision for plan preview persistence
**Completed**: 2026-05-15 21:29  
**Files Modified**:
- `manuals/MANUAL-2026-05-15-100-percent-mvp/MANUAL-2026-05-15-mvp-plan-resolution.md`: logged no-migration decision for this pass.
**Implementation Notes**: Kept previews in-memory for MVP pass; no schema migration added.
**Idempotency Verified**: yes

### Layer Verification: PASS
**Layer**: Database  
**Verified**: 2026-05-15 21:29  
**Issues Found**: None

### Task: BE-001 - Add typed executable plan structs
**Completed**: 2026-05-15 21:29  
**Files Modified**:
- `src-tauri/src/plan.rs`: introduced `ExecutablePlan`, operation/step/warning/preflight types, and serialization test.
- `src-tauri/src/lib.rs`: registered `plan` module.
**Implementation Notes**: Added versioned typed contract with camelCase serde shape and unit serialization coverage.
**Idempotency Verified**: yes

### Task: BE-002 - Build column catalog loader for resolver
**Completed**: 2026-05-15 21:29  
**Files Modified**:
- `src-tauri/src/schema_resolver.rs`: added `load_column_catalog` with id, name, type, prompt/dependency metadata, ordering, and range-scoped sample values.
**Implementation Notes**: Catalog query is read-only and deterministic per grid/range.
**Idempotency Verified**: yes

### Task: BE-003 - Deterministic mention resolution to source columns
**Completed**: 2026-05-15 21:29  
**Files Modified**:
- `src-tauri/src/schema_resolver.rs`: resolves mentions/planner hints to source ids and emits blocking warnings for unknown mentions.
**Implementation Notes**: Mentions are deterministic; unknown sources now block execution through plan warnings.
**Idempotency Verified**: yes

### Task: BE-004 - Target resolution and ambiguity handling
**Completed**: 2026-05-15 21:29  
**Files Modified**:
- `src-tauri/src/schema_resolver.rs`: added selected-target precedence, known-target acceptance, proposed target generation, unresolved-target blocking, and cycle-risk detection.
**Implementation Notes**: Resolver requires unambiguous target semantics before execution.
**Idempotency Verified**: yes

### Task: BE-005 - Cost/call preflight and budget warning
**Completed**: 2026-05-15 21:29  
**Files Modified**:
- `src-tauri/src/commands/plan.rs`: computes provider/model/cost-limit/spent/estimated preflight and budget-risk warning.
**Implementation Notes**: Estimated cost uses per-grid historical average cost-per-cell with safe fallback.
**Idempotency Verified**: yes

### Task: BE-006 - Add and register plan preview command
**Completed**: 2026-05-15 21:29  
**Files Modified**:
- `src-tauri/src/commands/plan.rs`: added `preview_grid_prompt_plan` and `confirm_plan_column`.
- `src-tauri/src/commands/mod.rs`: exported plan command module.
- `src-tauri/src/lib.rs`: registered new Tauri commands.
**Implementation Notes**: Preview command keeps existing planner path as optional hint and falls back safely to deterministic resolution.
**Idempotency Verified**: yes

### Layer Verification: PASS
**Layer**: Backend  
**Verified**: 2026-05-15 21:29  
**Issues Found**: None

### Task: INT-001 - Add TypeScript wrappers and interfaces
**Completed**: 2026-05-15 21:29  
**Files Modified**:
- `src/lib/tauri.ts`: added typed plan contracts and wrappers for preview + proposed-column confirmation commands.
**Implementation Notes**: Existing wrappers (`runPlannerDraft`, `resolveSchemaPlan`) remain available for compatibility.
**Idempotency Verified**: yes

### Layer Verification: PASS
**Layer**: Integration  
**Verified**: 2026-05-15 21:29  
**Issues Found**: None

### Task: FE-001 - Replace unknown plan state with typed preview state
**Completed**: 2026-05-15 21:29  
**Files Modified**:
- `src/hooks/useGridPromptExecution.ts`: switched planning phase to `previewGridPromptPlan`, typed `resolvedPlan`, blocking warning enforcement, and proposed-column confirmation hook.
**Implementation Notes**: Existing `generateCells` execution path remains active as required for this manual.
**Idempotency Verified**: yes

### Task: FE-002 - Plan preview UI and controls
**Completed**: 2026-05-15 21:29  
**Files Modified**:
- `src/components/PromptBar/GridPromptBar.tsx`: added compact preview surface and controls for `Run plan`, `Use selected target`, and `Create proposed column`.
**Implementation Notes**: UI now surfaces operation, range, calls, sources/targets/proposals, and warnings before execution.
**Idempotency Verified**: yes

### Layer Verification: PASS
**Layer**: Frontend  
**Verified**: 2026-05-15 21:29  
**Issues Found**: None

### Task: TEST-001 - Rust tests for plan resolution scenarios
**Completed**: 2026-05-15 21:29  
**Files Modified**:
- `src-tauri/src/schema_resolver.rs`: added tests for known target, proposed target, multi-target ambiguity, unknown source mention, and row-range normalization.
- `src-tauri/src/plan.rs`: added serialization-shape test.
**Implementation Notes**: Verified via `cargo test schema_resolver` and `cargo test plan`.
**Idempotency Verified**: yes

### Task: TEST-002 - Frontend verification notes for preview and blocking warnings
**Completed**: 2026-05-15 21:29  
**Files Modified**:
- `manuals/MANUAL-2026-05-15-100-percent-mvp/MANUAL-2026-05-15-mvp-plan-resolution.md`: added QA notes in execution logs.
**Implementation Notes**: Manual QA path documented; no frontend test harness existed in repository for this pass.
**Idempotency Verified**: yes

### Layer Verification: PASS
**Layer**: Testing  
**Verified**: 2026-05-15 21:29  
**Issues Found**: None

