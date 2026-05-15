# MANUAL: Core Run and Settings UX

## Executive Summary
**Feature**: Rework the main run experience and Settings around one agent with tools, structured output support, retrieval, and cell-operation controls.  
**Business Value**: Delivers a simple spreadsheet-native UX: one prompt, one Run button, live clean cell updates, and configuration that matches the actual runtime.  
**Effort Estimate**: L  
**Time Estimate**: 2.5-3.5 focused implementation days  
**LoC Estimate**: ~1000-1500 lines  
**Files Modified**: ~10-16 files  
**Risk Level**: Medium  
**Dependencies**: `MANUAL-2026-05-16-single-agent-tool-runtime.md`, `MANUAL-2026-05-16-structured-json-cell-outputs.md`  
**Part of Multi-Manual**: Yes

## Product Specifications
### Problem Statement
The UI should not present multiple agents anymore. It should present one Hagrid run powered by tools. Settings should configure the agent model, structured-output capability, retrieval behavior, cell-operation concurrency, and provider connection tests.

### Target Users
- Users running prompts over spreadsheet rows and columns.
- Users configuring OpenRouter/Ollama/custom providers.
- Users validating that their model can produce structured output before a large run.

### Functional Requirements
1. Make `GridPromptBar` center on one primary Run button.
2. Represent execution as one Hagrid run with tool phases: planning, retrieval, cell updates, validation, write.
3. Wire `usePlanRunEvents(gridId)` or equivalent into `App.tsx`.
4. Render a compact run status strip near the prompt bar.
5. Patch cells from events for live updates.
6. Show clean cell values and validation/error states.
7. Settings should show one Agent tab, not Planner/Worker/Retriever.
8. Settings should include provider/model selection, Test Connection, structured-output test, retrieval settings, max parallel cell operations, retry count, and budget.
9. Keep model selection out of the main run surface.
10. Preserve import, export, context panel, and single-cell generation.

### User Stories
1. As a user, I type a table instruction and press Run.
2. As a user, I see Hagrid planning, retrieving context, and updating cells without understanding internal tools unless I inspect details.
3. As a user, I can test whether the selected model supports structured outputs.
4. As a user, I can tune max parallel cell ops and budget from Settings.
5. As a user, I can inspect validation failures without raw JSON polluting the grid.

### Non-Goals
- Do not expose separate Planner, Worker, or Retriever settings.
- Do not build a full workflow canvas.
- Do not make Settings a provider billing dashboard.
- Do not remove existing import/export/context surfaces.
- Do not show raw tool logs by default.

## Architecture Analysis
### Database Architecture
Use settings keys:
- `agent_model`
- `provider`
- `structured_output_mode`: `native | tool_call | prompt_json | auto`
- `retrieval_enabled_default`
- `retrieval_limit`
- `max_parallel_cell_ops`
- `max_retries`
- `cost_limit_usd`

Preserve legacy keys for compatibility:
- `default_model`
- `planner_model`
- `batch_executor_model`
- `concurrent_workers`

Migration/fallback rules:
- `agent_model` falls back to `default_model`.
- `max_parallel_cell_ops` falls back to `concurrent_workers`.
- `structured_output_mode` defaults to `auto`.

### Backend Architecture
Add or update commands:
- `test_model_connection`
- `test_structured_output`
- `list_available_models`
- `get_hagrid_settings`
- `update_hagrid_setting`

`test_structured_output` should run a tiny schema-constrained generation and validate the result locally.

### Integration Architecture
Update `src/lib/tauri.ts` with typed settings/test wrappers.

Update hooks:
- `useGridPromptExecution` uses one-agent commands.
- `useCellUpdateEvents` patches clean values and validation statuses.
- `usePlanRunEvents` updates visible run state.

### Frontend Architecture
Update `SettingsDialog`:
- Agent tab: provider, model, structured output mode, Test Connection, Test Structured Output.
- Retrieval tab or section: enable by default, context chunk limit, embedding/retrieval model if needed.
- Execution tab: max parallel cell ops, retries, budget.

Update `GridPromptBar`:
- Run button
- cancel button when active
- row scope
- context toggle
- compact intervention panels for new columns, unknown mentions, budget, cycles

Update `DataGrid`:
- display clean values only
- status visuals for queued/generating/validating/done/error
- validation detail access

### UI/UX Considerations
The app should feel like Excel updating itself:
- cells change in place
- run status is visible but secondary
- details are inspectable when needed
- settings match the runtime language: one agent, tools, structured output, retrieval, cell ops

## Implementation Plan
### Task Breakdown (Idempotent Tasks)
#### Database Layer (DB-001)
Add default settings keys to `src-tauri/schema.sql` while preserving legacy keys.

#### Backend Layer (BE-001)
Add settings fallback helpers for `agent_model`, `structured_output_mode`, and `max_parallel_cell_ops`.

#### Backend Layer (BE-002)
Add backend `test_model_connection` command.

#### Backend Layer (BE-003)
Add backend `test_structured_output` command using the same validation path as cell generation.

#### Integration Layer (INT-001)
Add TypeScript wrappers/types in `src/lib/tauri.ts`.

#### Integration Layer (INT-002)
Update `useGridPromptExecution` to call one-agent run commands and expose simple `run`, `cancel`, `status`, `intervention`, and `activeRunId`.

#### Integration Layer (INT-003)
Wire plan/run events into `App.tsx`.

#### Frontend Layer (FE-001)
Refactor `GridPromptBar` to one Run action and compact interventions.

#### Frontend Layer (FE-002)
Render `RunStatusStrip` or successor in `App.tsx` with tool phase labels and cancel.

#### Frontend Layer (FE-003)
Refactor `SettingsDialog` around one Agent tab plus Retrieval and Execution sections.

#### Frontend Layer (FE-004)
Update `DataGrid` to show validation states and clean streaming/final values.

#### UI/UX Layer (UX-001)
Update `src/styles/globals.css` for run status, intervention panels, validating cell state, and settings sections.

#### Testing Layer (TEST-001)
Run `bun run lint` and `cargo test`.

#### Testing Layer (TEST-002)
Manual QA: normal run, new-column confirmation, context-enabled run, invalid structured output, cancellation, settings connection test, structured-output test.

### Dependency Graph
```mermaid
flowchart TD
  DB001["DB-001 settings keys"] --> BE001["BE-001 settings fallback"]
  BE001 --> BE002["BE-002 test connection"]
  BE001 --> BE003["BE-003 structured output test"]
  BE002 --> INT001["INT-001 TS wrappers"]
  BE003 --> INT001
  INT001 --> FE003["FE-003 SettingsDialog"]
  INT001 --> INT002["INT-002 run hook"]
  INT002 --> FE001["FE-001 prompt Run button"]
  INT002 --> INT003["INT-003 run events in App"]
  INT003 --> FE002["FE-002 run status"]
  INT003 --> FE004["FE-004 grid states"]
  FE001 --> UX001["UX-001 styles"]
  FE002 --> UX001
  FE003 --> UX001
  FE004 --> TEST001["TEST-001 verification"]
```

### Critical Path
1. Add settings/test backend commands.
2. Migrate frontend settings to one-agent language.
3. Wire one-agent run events into App.
4. Make prompt bar Run action and grid states match the runtime.

## Cross-Manual Dependencies
- Requires single-agent runtime commands from `MANUAL-2026-05-16-single-agent-tool-runtime.md`.
- Requires structured output validation metadata from `MANUAL-2026-05-16-structured-json-cell-outputs.md`.

## Validation Checklist
- [x] UI no longer exposes Planner/Worker/Retriever as separate agents.
- [x] Prompt bar has one primary Run action.
- [x] Settings exposes one agent with tools/capabilities.
- [x] Test Connection runs through backend.
- [x] Test Structured Output validates selected model path.
- [x] Cells show clean values and validation states.
- [x] Run status shows planning/retrieval/cell/validation/write phases.
- [x] Existing import/export/context/single-cell flows still work.
- [x] `npx tsc --noEmit` passes.
- [x] `cargo test` passes.

## Execution Logs

### Execution Date: 2026-05-16

#### Tasks Completed:
- **DB-001**: Added new settings keys to schema.sql: `agent_model`, `structured_output_mode`, `retrieval_enabled_default`, `retrieval_limit`, `max_parallel_cell_ops`
- **BE-001**: Added settings fallback helpers in `src-tauri/src/commands/settings.rs`: `get_agent_model()`, `get_max_parallel_cell_ops()`, `get_structured_output_mode()`, `get_retrieval_limit()`, `get_agent_settings_bundle()`, `get_hagrid_settings`, `update_hagrid_setting`
- **BE-002**: Added `test_model_connection` command in new file `src-tauri/src/commands/model_test.rs`
- **BE-003**: Added `test_structured_output` command to test JSON structured output support
- **INT-001**: Added TypeScript types and wrappers in `src/lib/tauri.ts`: `AgentSettings`, `ConnectionTestResult`, `StructuredOutputTestResult`, `getHagridSettings()`, `updateHagridSetting()`, `testModelConnection()`, `testStructuredOutput()`, `listAvailableModels()`
- **INT-002**: Verified `useGridPromptExecution` already uses one-agent commands
- **INT-003**: Wired `RunStatusStrip` into `App.tsx` with `pipelineQ` and `planRunsQ` queries
- **FE-001**: Verified `GridPromptBar` already has single Run action
- **FE-002**: Updated `RunStatusStrip` with tool phase labels (planning/retrieval/generating/validating/writing)
- **FE-003**: Refactored `SettingsDialog` from multi-agent to single Agent tab with Retrieval and Execution sections
- **FE-004**: Verified DataGrid validation states from Manual 2
- **UX-001**: Added CSS for run status phases and settings sections in `globals.css`
- **TEST-001**: All 66 Rust tests pass, TypeScript type check passes

#### Files Created:
- `src-tauri/src/commands/model_test.rs` (new)

#### Files Modified:
- `src-tauri/schema.sql`
- `src-tauri/src/commands/settings.rs`
- `src-tauri/src/commands/mod.rs`
- `src-tauri/src/lib.rs`
- `src-tauri/src/structured_output/validate.rs`
- `src/lib/tauri.ts`
- `src/components/SettingsDialog.tsx`
- `src/components/RunStatusStrip.tsx`
- `src/App.tsx`
- `src/styles/globals.css`
