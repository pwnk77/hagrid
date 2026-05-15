# hagrid Implementation Delta Manuals

## Research Findings: Database
**Query**: Compare `plan/`, `implementation/`, `graphify-out/GRAPH_REPORT.md`, `src-tauri/schema.sql`, and database command modules.

### Findings
| Source | Relevance | Summary |
|--------|-----------|---------|
| `graphify-out/GRAPH_REPORT.md` | High | Graphify identifies `Database` as the highest-degree node and highlights context, prompt history, pipeline, graph, and batch communities. |
| `src-tauri/schema.sql` | High | Tables exist for cells, context sources, generation log, prompt history, graph edges, and pipeline state. There is no import job/table or export option persistence. |
| `src-tauri/src/pipeline.rs` | High | Pipeline support is state-only: phase/detail persistence, not a full enrichment orchestrator. |
| `src-tauri/src/graph_sync.rs` | High | Basic graph edge sync, direct dependent stale marking, and cycle guard exist; recursive cascade and regeneration planning are not complete. |

### Recommendations
1. Treat the current schema as an MVP base and add only small, targeted persistence needed for import jobs and frontend execution state.
2. Complete planner, schema resolver, batch, pipeline, and graph behavior through explicit commands before expanding UI polish.

### Files to Read (for planning)
- `src-tauri/schema.sql`
- `src-tauri/src/commands/grid.rs`
- `src-tauri/src/commands/batch_cells.rs`
- `src-tauri/src/commands/extend.rs`
- `src-tauri/src/pipeline.rs`
- `src-tauri/src/graph_sync.rs`

### Confidence
- **Level**: High
- **Gaps**: None blocking manual creation.

## Research Findings: Backend
**Query**: Compare implementation tickets P2/P3/P4/P5 against registered Tauri commands and Rust modules.

### Findings
| Source | Relevance | Summary |
|--------|-----------|---------|
| `src-tauri/src/lib.rs` | High | Commands exist for planner draft, schema plan resolution, batch generation, pipeline state, exports, prompt history, context, and Ollama models. |
| `src-tauri/src/planner.rs` | High | Planner is a compact prompt builder, not the full agent described in implementation P2-2. |
| `src-tauri/src/schema_resolver.rs` | High | Schema resolver validates target columns and attaches metadata, but does not infer/create columns, resolve types, batch sizes, or RAG selection. |
| `src-tauri/src/commands/batch_cells.rs` | High | Batch generation can fill one existing column across a row range with bounded concurrency. It does not execute multi-column plans or create new rows/columns. |
| `src-tauri/src/commands/extend.rs` | High | CSV/JSON exports return whole strings, XLSX writes a file, and cost stats are aggregate-only. |

### Recommendations
1. Introduce one end-to-end grid prompt command or compose existing commands behind a single frontend mutation.
2. Upgrade backend subsets only where the frontend flow needs them; avoid reimplementing all guide examples wholesale.

### Files to Read (for planning)
- `implementation/P2-2-planner-agent.md`
- `implementation/P2-3-schema-resolver.md`
- `implementation/P2-4-batch-executor.md`
- `implementation/P3-3-enrichment-pipeline.md`
- `implementation/P4-1-export-formats.md`
- `implementation/P4-2-cost-dashboard.md`

### Confidence
- **Level**: High
- **Gaps**: Exact desired UX names can be refined later, but implementation scope is clear.

## Research Findings: Integration
**Query**: Compare TypeScript IPC wrappers to usage in React components.

### Findings
| Source | Relevance | Summary |
|--------|-----------|---------|
| `src/lib/tauri.ts` | High | Wrappers exist for `runPlannerDraft`, `resolveSchemaPlan`, `generateCells`, `cancelGeneration`, `parsePromptMentions`, CSV export, pipeline controls, and prompt history search. |
| `src/App.tsx` | High | App uses grid bootstrap, single-cell generation, context drawer, basic JSON/XLSX export, pipeline polling, and cost dialog only. |
| `src/components/WorkspaceToolbar.tsx` | High | Toolbar exposes project/grid selection and several buttons, but no global prompt bar, batch controls, CSV export, import, or pipeline controls. |

### Recommendations
1. Connect the existing wrappers before adding new backend APIs.
2. Move hooks in `App.tsx` above conditional returns before adding more frontend state.

### Files to Read (for planning)
- `src/App.tsx`
- `src/lib/tauri.ts`
- `src/components/WorkspaceToolbar.tsx`
- `src/hooks/useCellUpdateEvents.ts`

### Confidence
- **Level**: High
- **Gaps**: None blocking manual creation.

## Research Findings: Frontend
**Query**: Compare `plan/product-vision.html`, `plan/ui-design.html`, and implementation frontend sections against `src/`.

### Findings
| Source | Relevance | Summary |
|--------|-----------|---------|
| `plan/product-vision.html` | High | Core workflow is load -> prompt -> enrich -> export, with a top prompt bar as the command center. |
| `plan/ui-design.html` | High | Three-zone layout includes top prompt bar, center grid, and left context panel. |
| `src/App.tsx` | High | No global prompt bar exists; prompt entry is confined to `GenerateDialog` for a selected cell. |
| `src/components/CellEditor/GenerateDialog.tsx` | High | Single-cell prompt supports mentions and history, but not grid-level generate/enrich. |
| `src/components/ContextPanel.tsx` | High | Context UI supports paste and URL only; no file drop, tabs, active toggle, preview modal, token budget, or per-grid scoping. |
| `src/components/CostDialog.tsx` | Medium | Cost UI shows operation count and total cost only; no budgets, alerts, model breakdown, or real-time events. |
| `src/components/Grid/DataGrid.tsx` | Medium | Grid has virtualization, direct editing, status border colors, and simple dependency badges. It lacks dependency inspection, stale-cell actions, and batch progress UI. |

### Recommendations
1. Make a top prompt bar the primary workflow and keep single-cell generation as a secondary cell action.
2. Implement missing frontend surfaces incrementally in dependency order: runtime safety, prompt execution, import/context/export, then observability/dependency UX.

### Files to Read (for planning)
- `src/App.tsx`
- `src/components/CellEditor/GenerateDialog.tsx`
- `src/components/Grid/DataGrid.tsx`
- `src/components/ContextPanel.tsx`
- `src/components/CostDialog.tsx`
- `src/styles/globals.css`

### Confidence
- **Level**: High
- **Gaps**: None blocking manual creation.

## Research Findings: UI/UX
**Query**: Compare design docs to actual controls and information hierarchy.

### Findings
| Source | Relevance | Summary |
|--------|-----------|---------|
| `implementation/DESIGN-SYSTEM.md` | Medium | Defines Supabase-like dark system; current CSS uses matching tokens but the interaction model is still toolbar/dialog-heavy. |
| `src/styles/globals.css` | High | Provides base surfaces, toolbar, grid, modal, mention menu, context drawer, and cost list styles. |
| `src/components/WorkspaceToolbar.tsx` | High | The top area is a management toolbar rather than the plan's natural-language command center. |

### Recommendations
1. Rebalance the first viewport around grid prompt execution.
2. Keep management controls secondary so they do not displace the core workflow.

### Files to Read (for planning)
- `implementation/DESIGN-SYSTEM.md`
- `src/styles/globals.css`
- `src/components/WorkspaceToolbar.tsx`

### Confidence
- **Level**: High
- **Gaps**: None blocking manual creation.

## Manual Planning Decision
**Feature Request**: Review `plan/` and `implementation/` versus the actual codebase with graphify, identify implementation deltas, and write manuals to fix the deltas.

**Complexity Assessment**: Complex
**Decision**: Multiple Manuals

**Metrics**:
- Effort Estimate: L
- Time Estimate: 5-8 focused implementation days
- LoC Estimate: ~2200-3300 lines
- Files Modified: ~20-30 files
- Layers Affected: Database, Backend, Integration, Frontend, UI/UX, Testing
- User Stories: 9

**Decision Rationale**:
The deltas are related but not one safe implementation unit. The highest-priority missing behavior is the frontend-to-backend grid prompt workflow. Import/context/export parity is adjacent but can ship independently once the prompt workflow has stable grid state. Dependency, pipeline, progress, and cost UX depend on the first two manuals for meaningful data and should follow them.

## Delta Summary
| Delta | Evidence | Manual |
|-------|----------|--------|
| No global prompt bar / grid-level generate-enrich workflow | `plan/product-vision.html`, `plan/ui-design.html`, `src/App.tsx`, `src/components/CellEditor/GenerateDialog.tsx` | `MANUAL-2026-05-15-grid-prompt-pipeline.md` |
| Planner/schema/batch backend exists only as subsets and is not integrated into a full frontend flow | `src/lib/tauri.ts`, `src-tauri/src/planner.rs`, `src-tauri/src/schema_resolver.rs`, `src-tauri/src/commands/batch_cells.rs` | `MANUAL-2026-05-15-grid-prompt-pipeline.md` |
| App hook order risk before loaded render path | `src/App.tsx` | `MANUAL-2026-05-15-grid-prompt-pipeline.md` |
| Load/import workflow missing for the stated data-enrichment loop | `plan/product-vision.html`, `src-tauri/src/commands/grid.rs`, `src/components/WorkspaceToolbar.tsx` | `MANUAL-2026-05-15-ingest-context-export.md` |
| Context panel is a P3-1 subset only | `src/components/ContextPanel.tsx`, `src-tauri/src/commands/extend.rs` | `MANUAL-2026-05-15-ingest-context-export.md` |
| Export UI and backend options are much thinner than P4-1 | `implementation/P4-1-export-formats.md`, `src/App.tsx`, `src-tauri/src/commands/extend.rs` | `MANUAL-2026-05-15-ingest-context-export.md` |
| Pipeline, cost, and dependency graph are mostly invisible or shallow in UI | `src/components/CostDialog.tsx`, `src/components/Grid/DataGrid.tsx`, `src-tauri/src/pipeline.rs`, `src-tauri/src/graph_sync.rs` | `MANUAL-2026-05-15-observability-dependency-ux.md` |

## Execution Order
1. `MANUAL-2026-05-15-grid-prompt-pipeline.md`
2. `MANUAL-2026-05-15-ingest-context-export.md`
3. `MANUAL-2026-05-15-observability-dependency-ux.md`

## Validation Checklist
- [x] Confidence >= 95%
- [x] Ambiguity resolved through repo evidence
- [x] Layer coverage complete
- [x] Non-goals explicit in each manual
- [x] Tasks idempotent and ordered
- [x] Dependencies mapped
- [x] File paths specific
- [x] Estimates realistic
- [x] Single vs multiple manuals justified

