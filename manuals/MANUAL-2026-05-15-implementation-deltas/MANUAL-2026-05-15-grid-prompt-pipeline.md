# MANUAL: Grid Prompt Pipeline

## Executive Summary
**Feature**: Wire the planned top prompt bar to an end-to-end grid generation/enrichment flow.
**Business Value**: Restores the product's central premise: users prompt through the grid, not only through individual cell dialogs.
**Effort Estimate**: L
**Time Estimate**: 2-3 days
**LoC Estimate**: ~900-1300 lines
**Files Modified**: ~10-14 files
**Risk Level**: High
**Dependencies**: Existing Tauri commands, React Query, TanStack grid, prompt history, batch generation.
**Part of Multi-Manual**: Yes

## Product Specifications
### Problem Statement
The plan and implementation guides describe a top prompt bar that accepts natural-language grid commands, detects `@` mentions, runs planner/schema resolution, and dispatches batch generation. The actual frontend only opens a single-cell generation dialog from a cell context action. Backend and TypeScript wrappers for planner, schema, batch, cancel, and mention parsing exist, but they are not composed into the primary UI workflow.

### Target Users
- Data workers enriching an existing grid.
- Researchers converting prompts and context into structured columns.
- Developers generating or transforming test data across multiple rows.

### Functional Requirements
1. Move `App.tsx` hook declarations so hook count is stable across loading and loaded states.
2. Add a top prompt component in the header that accepts grid-level prompts.
3. Support `@ColumnName` autocomplete in the top prompt using existing columns.
4. Use existing prompt history APIs for global grid prompts with `column_id = null`.
5. Execute a minimal Planner -> Schema Resolver -> Batch flow using existing wrappers.
6. Allow users to choose target column, row range, model, temperature, and context usage before dispatch when automatic resolution is incomplete.
7. Call `generateCells` for the selected target column and row range.
8. Show running, completed, canceled, and error states from `hagrid:batch-progress` and React Query invalidations.
9. Keep single-cell generation available as a secondary action.

### User Stories
1. As a user, I can type `Based on @Industry, fill @Budget` in the top prompt and generate a column across rows.
2. As a user, I can generate a new batch for selected rows without right-clicking each cell.
3. As a user, I can cancel a long-running batch.
4. As a user, I can reuse previous grid-level prompts from history.

### Non-Goals
- Full autonomous multi-column plan execution in this manual.
- Creating brand-new columns from planner output without user confirmation.
- Replacing the single-cell dialog.
- Implementing import, rich export, or cost analytics; those are covered by later manuals.

## Architecture Analysis
### Database Architecture
Existing `prompt_history`, `cells`, `columns`, `generation_log`, `graph_edges`, and `pipeline_state` tables are sufficient for this manual. No schema migration is required unless a later task chooses to persist long-running prompt executions separately.

### Backend Architecture
Use existing commands first:
- `run_planner_draft`
- `resolve_schema_plan`
- `generate_cells`
- `cancel_generation`
- `parse_prompt_mentions`
- `record_prompt`
- `list_prompt_history`
- `search_prompt_history`

Backend subset constraints:
- `planner.rs` returns compact JSON instructions only.
- `schema_resolver.rs` validates known target columns only.
- `batch_cells.rs` generates one existing column over a row range.

The frontend must therefore provide a confirmation step when the planner cannot unambiguously select an existing target column.

### Integration Architecture
`src/lib/tauri.ts` already exposes all required wrappers. Add one frontend orchestration hook so UI components do not scatter command sequencing.

Recommended new hook:
- `src/hooks/useGridPromptExecution.ts`

Recommended new component:
- `src/components/PromptBar/GridPromptBar.tsx`

### Frontend Architecture
`App.tsx` owns active project/grid state. It should render:
1. Workspace/project controls.
2. Grid prompt bar.
3. Grid body.
4. Context panel.
5. Dialogs.

Move all hooks above conditional returns, including `exportJson` and `exportXlsx`, before adding new prompt hooks.

### UI/UX Considerations
The top prompt bar is the primary action surface. It should not be buried behind the management toolbar. Keep it compact, keyboard-first, and visually aligned with the existing dark theme. The prompt bar may include icon-free text buttons because the project currently has no icon library.

## Implementation Plan
### Task Breakdown (Idempotent Tasks)
#### Database Layer (DB-001)
- Confirm no migration is needed.
- Verify `prompt_history.column_id` accepts `NULL` for global prompts.
- Acceptance: `recordPrompt(gridId, null, prompt)` persists and `listPromptHistory(gridId, 50)` returns it.

#### Backend Layer (BE-001)
- Add focused tests for `mentions::parse_prompt_mentions` and `schema_resolver::validate_plan_columns` if missing.
- Add a small helper in `src-tauri/src/commands/extend.rs` only if the frontend needs normalized plan output.
- Acceptance: existing commands remain registered in `src-tauri/src/lib.rs`.

#### Integration Layer (INT-001)
- Create `src/hooks/useGridPromptExecution.ts`.
- Inputs: `grid`, `defaultModel`, optional callbacks for invalidating cells/pipeline.
- Expose: `prompt`, setters, `execute`, `cancel`, `status`, `progress`, `error`, `resolvedPlan`.
- Sequence:
  1. Parse mentions locally or through `parsePromptMentions`.
  2. Run `runPlannerDraft(grid.columns.map(c => c.name), prompt)`.
  3. Run `resolveSchemaPlan(columnNames, plannerJson)`.
  4. Pick target column from `target_columns[0]` if it maps to an existing column.
  5. Fall back to a confirmation state if target is absent or ambiguous.
  6. Call `generateCells`.
  7. Record prompt with `column_id = null`.
- Acceptance: a mocked hook test can exercise success, ambiguous target, and failure states.

#### Frontend Layer (FE-001)
- Fix `src/App.tsx` hook order.
- Move `exportJson` and `exportXlsx` callbacks above conditional returns.
- Add the new `GridPromptBar` component under the toolbar.
- Wire it to `useGridPromptExecution`.
- Acceptance: no React hook-order runtime error when moving from loading to loaded state.

#### Frontend Layer (FE-002)
- Add top prompt `@` autocomplete using column names.
- Reuse logic from `GenerateDialog` where practical, or extract a shared mention input helper.
- Acceptance: typing `@` filters existing column names and inserts raw `@ColumnName` text.

#### Frontend Layer (FE-003)
- Add batch execution controls.
- Minimal fields: target column, row start, row end, model, temperature, include context, execute, cancel.
- Acceptance: user can generate rows 0 through 9 for a selected column from the top prompt.

#### Frontend Layer (FE-004)
- Subscribe to `hagrid:batch-progress` with richer local state.
- Keep `useCellUpdateEvents` for cell invalidation, but expose progress to the prompt bar or app shell.
- Acceptance: completed/total progress updates without refreshing the entire app shell.

#### Testing Layer (TEST-001)
- Run `npm run build`.
- Run Rust tests for mentions/schema/batch if present with `cargo test`.
- Manually verify:
  1. Empty grid loads.
  2. Prompt bar appears.
  3. `@` autocomplete works.
  4. Batch generation starts.
  5. Cancel flips generation flag.
  6. Single-cell generation still works.

### Dependency Graph
```text
DB-001 -> BE-001 -> INT-001 -> FE-001 -> FE-002 -> FE-003 -> FE-004 -> TEST-001
```

### Critical Path
`App.tsx` hook-order fix -> prompt execution hook -> prompt bar UI -> batch dispatch -> progress handling.

## Cross-Manual Dependencies
- Blocks `MANUAL-2026-05-15-observability-dependency-ux.md`, because progress/cost/dependency UI needs a primary batch workflow to observe.
- Independent from `MANUAL-2026-05-15-ingest-context-export.md`, but both touch `App.tsx` and `WorkspaceToolbar.tsx`; implement this manual first to reduce conflicts.

## Validation Checklist
- [x] App hooks are stable across all render paths.
- [x] Top prompt bar is visible in the first viewport.
- [x] Grid prompt can resolve existing columns by `@` mention.
- [x] Existing batch command is reachable from UI.
- [x] Prompt history works for global prompts.
- [x] Cancel generation works from UI.
- [x] Single-cell dialog remains available.
- [x] `npm run build` passes.

## Execution Logs (Bob)

### Task: DB-001 — Confirm prompt_history null column_id
**Completed**: 2026-05-15  
**Files Modified**: (none)  
**Implementation Notes**: `schema.sql` already has nullable `column_id`; `record_prompt` accepts `Option<String>`.  
**Idempotency Verified**: yes

### Task: BE-001 — Tests for mentions / schema resolver
**Completed**: 2026-05-15  
**Files Modified**:
- `src-tauri/src/schema_resolver.rs`: unit tests for `validate_plan_columns`  
**Implementation Notes**: `mentions` tests already present.  
**Idempotency Verified**: yes

### Task: INT-001 — `useGridPromptExecution`
**Completed**: 2026-05-15  
**Files Modified**:
- `src/hooks/useGridPromptExecution.ts` (new)  
**Idempotency Verified**: yes

### Task: FE-001 — Hook order + `GridPromptBar` wiring
**Completed**: 2026-05-15  
**Files Modified**:
- `src/App.tsx`  
- `src/components/PromptBar/GridPromptBar.tsx` (new)  
**Idempotency Verified**: yes

### Task: FE-002 — `@` autocomplete
**Completed**: 2026-05-15  
**Files Modified**:
- `src/hooks/useColumnMentionMenu.ts` (new)  
- `src/components/CellEditor/GenerateDialog.tsx` (refactor to shared hook)  
**Idempotency Verified**: yes

### Task: FE-003 — Batch controls
**Completed**: 2026-05-15  
**Files Modified**: `GridPromptBar.tsx` (target column, row range, model, temp, context, run/cancel)  
**Idempotency Verified**: yes

### Task: FE-004 — Batch progress in UI
**Completed**: 2026-05-15  
**Files Modified**:
- `src/hooks/useCellUpdateEvents.ts` (expose `batchProgress`, `resetBatchProgress`)  
- `GridPromptBar.tsx`, `App.tsx`  
**Idempotency Verified**: yes

### Task: TEST-001 — Build + Rust tests
**Completed**: 2026-05-15  
**Verification**: `npm run build`, `cargo test` (9 passed).  
**Idempotency Verified**: yes

### Layer Verification: PASS
**Layer**: All (DB → BE → INT → FE → TEST)  
**Verified**: 2026-05-15  
**Issues Found**: None
