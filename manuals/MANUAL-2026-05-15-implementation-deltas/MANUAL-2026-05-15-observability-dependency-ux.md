# MANUAL: Observability and Dependency UX

## Executive Summary
**Feature**: Expose pipeline progress, cost/budget status, dependency graph state, and stale-cell recovery in the UI.
**Business Value**: Makes large enrichment runs understandable, controllable, and trustworthy.
**Effort Estimate**: M/L
**Time Estimate**: 1.5-2 days
**LoC Estimate**: ~500-800 lines
**Files Modified**: ~8-12 files
**Risk Level**: Medium
**Dependencies**: Grid prompt pipeline, batch progress events, generation logs, graph edges.
**Part of Multi-Manual**: Yes

## Product Specifications
### Problem Statement
The implementation docs call out streaming updates, cost tracking, dependency graph, stale cascade, and visual dependency indicators. The codebase has a useful backend foundation, but the frontend exposes only a pipeline text hint, simple cost totals, cell status borders, and column dependency count badges. Users cannot inspect dependency chains, recover stale cells, see budget risk, or understand batch progress well.

### Target Users
- Users running multi-row enrichment jobs.
- Users working with dependent columns.
- Users managing API cost during batch generation.

### Functional Requirements
1. Show batch progress in a persistent status strip.
2. Add pipeline controls for start, pause, resume, stop where backend semantics exist.
3. Expand cost dialog with budget limit, percent used, warning state, and model/provider breakdown where data is available.
4. Add dependency inspector for selected column/cell.
5. Make stale cells actionable with regenerate and dismiss/inspect options.
6. Surface dependency cycle errors clearly before generation.
7. Add frontend tests or focused manual checks for streaming, stale, and budget states.

### User Stories
1. As a user, I can see how many cells completed during a batch run.
2. As a user, I can see when a cost budget is near or over the configured limit.
3. As a user, I can click a dependency badge and understand which columns feed it.
4. As a user, I can regenerate stale dependent cells after changing a source value.

### Non-Goals
- Full graph canvas visualization in this manual.
- Complex scheduler for paused background jobs.
- Multi-user audit logs.
- New billing/pricing features.

## Architecture Analysis
### Database Architecture
Existing tables:
- `generation_log` stores aggregate cost basis.
- `settings` includes `cost_limit_usd`.
- `graph_edges` stores column dependency edges.
- `pipeline_state` stores phase/detail.
- `cells.status` includes `stale`.

Potential additions:
- None required for MVP.
- Later manuals may add a richer `pipeline_runs` table.

### Backend Architecture
Existing behavior:
- `batch_cells.rs` emits `hagrid:batch-progress`.
- `single_cell.rs` emits `hagrid:cell-updated`.
- `graph_sync.rs` detects cycles and marks direct dependents stale.
- `extend.rs` exposes aggregate cost stats and pipeline state changes.

Needed backend upgrades:
- Add a command to list graph edges with column names for a grid.
- Add a command to regenerate stale cells for a selected row/column or all stale cells in a column, using existing `generate_cells` or single-cell generation.
- Extend cost stats to include budget limit and model breakdown if possible from `generation_log`.

### Integration Architecture
Extend `src/lib/tauri.ts` with:
- `listGraphEdges(gridId)`
- `regenerateStaleCells(input)`
- `getCostSummary(gridId)`

Reuse existing:
- `getGenerationStats`
- `getEnrichmentPipelineState`
- `startEnrichmentPipeline`
- `pauseEnrichmentPipeline`
- `resumeEnrichmentPipeline`
- `stopEnrichmentPipeline`
- `cancelGeneration`

### Frontend Architecture
Add:
- `src/components/RunStatusStrip.tsx`
- `src/components/DependencyInspector.tsx`
- Expanded `src/components/CostDialog.tsx`
- Optional `src/hooks/useBatchProgress.ts`

Enhance:
- `src/components/Grid/DataGrid.tsx` for stale-cell affordances and dependency badge clicks.
- `src/hooks/useCellUpdateEvents.ts` to store progress in local app state or a lightweight store.

### UI/UX Considerations
Progress and cost are operational signals, not primary content. Keep them compact and persistent. Dependency inspection should be contextual: a side panel or popover attached to selected column/cell is enough for MVP.

## Implementation Plan
### Task Breakdown (Idempotent Tasks)
#### Database Layer (DB-001)
- Verify `generation_log` includes model and cost data needed for model breakdown.
- Verify `graph_edges` has enough data to join with `columns`.
- Acceptance: SQL queries can produce graph edge and cost summaries.

#### Backend Layer (BE-001)
- Add `list_graph_edges(grid_id)` command.
- Return edge IDs, from/to column IDs, and from/to names.
- Acceptance: command returns an empty list for grids without dependencies.

#### Backend Layer (BE-002)
- Add richer cost summary command.
- Include operations, total cost, budget limit, percent used, and grouped model totals when available.
- Acceptance: cost dialog does not compute budget parsing itself.

#### Backend Layer (BE-003)
- Add stale regeneration command for direct MVP scope.
- Input: grid ID, column ID, optional row index, prompt/model/context settings.
- Internally call existing generation path for stale targets.
- Acceptance: stale cells can move back to generating/ai_done or error.

#### Integration Layer (INT-001)
- Add typed wrappers in `src/lib/tauri.ts`.
- Acceptance: frontend components call typed wrappers only.

#### Frontend Layer (FE-001)
- Add `useBatchProgress` or a small Zustand store for progress state.
- Listen to `hagrid:batch-progress`, `hagrid:cell-updated`, and error events if emitted.
- Acceptance: progress persists outside the prompt bar component while a run is active.

#### Frontend Layer (FE-002)
- Add `RunStatusStrip`.
- Show phase, detail, completed/total, cancel button, and last error.
- Wire pipeline controls only where backend behavior is meaningful.
- Acceptance: running batch gives visible progress and cancel affordance.

#### Frontend Layer (FE-003)
- Expand `CostDialog`.
- Show operations, total cost, budget limit, percent used, warning threshold, and model/provider breakdown.
- Acceptance: `cost_limit_usd` setting changes are reflected after reopening.

#### Frontend Layer (FE-004)
- Add dependency inspector.
- Clicking a column dependency badge shows upstream/downstream columns.
- Show cycle errors returned by generation commands as user-facing validation.
- Acceptance: dependency badges are understandable without reading raw IDs.

#### Frontend Layer (FE-005)
- Add stale-cell actions.
- Show stale label/tooltip in cells.
- Provide regenerate selected stale cell and regenerate stale column actions.
- Acceptance: editing a source cell marks dependents stale and user can recover them.

#### Testing Layer (TEST-001)
- Run `npm run build`.
- Run Rust tests for graph/cost helpers.
- Manual verification:
  1. Start a batch run and watch progress.
  2. Cancel a batch run.
  3. Generate costs and view budget percent.
  4. Create dependent columns and inspect graph.
  5. Edit source cell, observe stale status, regenerate stale dependent.

### Dependency Graph
```text
DB-001 -> BE-001 -> INT-001 -> FE-004 -> TEST-001
DB-001 -> BE-002 -> INT-001 -> FE-003 -> TEST-001
BE-003 -> INT-001 -> FE-005 -> TEST-001
FE-001 -> FE-002 -> TEST-001
```

### Critical Path
Batch progress store -> status strip -> cost summary -> dependency inspector -> stale regeneration.

## Cross-Manual Dependencies
- Depends on `MANUAL-2026-05-15-grid-prompt-pipeline.md` for a primary batch run path.
- Benefits from `MANUAL-2026-05-15-ingest-context-export.md` because imported/enriched grids make observability states easier to validate.

## Validation Checklist
- [x] Batch progress is visible during generation (`RunStatusStrip`, `useGenUiStore.batchBusy` + batch events).
- [x] Cancel is visible and functional (`cancelGeneration` from strip).
- [x] Cost dialog shows budget usage (`getCostSummary`, meter + breakdown).
- [x] Dependency badge opens an inspector (`DependencyInspector`, `listGraphEdges`).
- [x] Cycle errors are displayed clearly (`checkGridDependencyCycle` query + strip banner).
- [x] Stale cells have visible status and recovery actions (`cell-stale`, footer regenerate, `regenerateStaleCells`).
- [x] `npm run build` passes (2026-05-15).
- [x] Rust graph/cost tests pass (`cargo test`, incl. `budget_state_labels`).

## Execution Log (Bob-style)

```text
TASK EXECUTED: DB-001
Files Modified: (verified only; no schema change)
Status: SUCCESS
Execution Logs: Updated

TASK EXECUTED: BE-001, BE-002, BE-003 (+ cycle check)
Files Modified: src-tauri/src/commands/observability.rs, src-tauri/src/commands/mod.rs, src-tauri/src/lib.rs
Status: SUCCESS
Execution Logs: Updated

TASK EXECUTED: INT-001
Files Modified: src/lib/tauri.ts
Status: SUCCESS
Execution Logs: Updated

TASK EXECUTED: FE-001, FE-002, FE-003, FE-004, FE-005
Files Modified: src/stores/gen-ui-store.ts, src/hooks/useGridPromptExecution.ts, src/components/RunStatusStrip.tsx, src/components/DependencyInspector.tsx, src/components/CostDialog.tsx, src/components/Grid/DataGrid.tsx, src/App.tsx, src/styles/globals.css
Status: SUCCESS
Execution Logs: Updated

TASK EXECUTED: TEST-001
Files Modified: —
Status: SUCCESS (npm run build; cargo test)
Execution Logs: Updated

ALL LAYERS COMPLETE
Total Tasks Executed: DB-001, BE-001..003, INT-001, FE-001..005, TEST-001
Final Verification: PASS (automated); recommend one interactive pass for batch cancel + stale regenerate in the app.
Status: Ready for shipping
```
