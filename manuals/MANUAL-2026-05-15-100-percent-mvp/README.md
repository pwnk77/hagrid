# hagrid 100% MVP Manuals

## Research Findings: Database
**Query**: Compare `implementation/`, `research/`, and the current libSQL schema against the target MVP workflow.

### Findings
| Source | Relevance | Summary |
|--------|-----------|---------|
| `src-tauri/schema.sql` | High | Core grid tables exist, plus `context_sources`, `generation_log`, `graph_edges`, `prompt_history`, and single-row `pipeline_state`. There is no `context_chunks`, embedding job table, plan run table, or pipeline step table. |
| `src-tauri/src/pipeline.rs` | High | Pipeline state is phase/detail persistence only. It does not persist executable plans, step checkpoints, row/cell progress, or resumable work. |
| `implementation/P3-2-rag-embeddings.md` | High | The intended RAG design requires chunk-level storage and embedding jobs, which are not present in the current schema. |
| `implementation/P3-3-enrichment-pipeline.md` | High | The intended pipeline requires an orchestrator and richer state machine than the current `pipeline_state` table can honestly represent. |

### Recommendations
1. Add only MVP-grade persistence needed for executable plans, plan runs, step progress, context chunks, and embedding jobs.
2. Treat migrations as additive and idempotent; keep existing tables and commands compatible.

### Files to Read (for planning)
- `src-tauri/schema.sql`
- `src-tauri/src/db.rs`
- `src-tauri/src/pipeline.rs`
- `implementation/P3-2-rag-embeddings.md`
- `implementation/P3-3-enrichment-pipeline.md`

### Confidence
- **Level**: High
- **Gaps**: None blocking manual creation.

## Research Findings: Backend
**Query**: Compare planner, resolver, batch generation, context, graph, and observability modules against the original implementation guides.

### Findings
| Source | Relevance | Summary |
|--------|-----------|---------|
| `src-tauri/src/planner.rs` | High | Planner is a compact prompt builder and system prompt, not a typed planner agent with operation classification, source/target resolution, or cost warnings. |
| `src-tauri/src/schema_resolver.rs` | High | Resolver only validates existing `target_columns` and tags `resolved: true`; it does not infer or create columns, type templates, batch sizing, or RAG selection. |
| `src-tauri/src/commands/batch_cells.rs` | High | Batch execution fills one existing target column across a row range. It does not run multi-step or multi-column plans. |
| `src-tauri/src/embeddings.rs` | High | RAG is a bounded project context digest, not chunked retrieval. |
| `src-tauri/src/graph_sync.rs` | Medium | Graph sync, cycle detection, and stale propagation exist, including recent transitive stale behavior, but not full dependency-aware plan execution. |
| `src-tauri/src/commands/import.rs` and `src-tauri/src/commands/export_helpers.rs` | Medium | CSV import and CSV/JSON/XLSX export exist at useful MVP level; they need validation and QA polish more than a wholesale rewrite. |

### Recommendations
1. Replace the planner/resolver pass-through with a typed `ExecutablePlan` contract before expanding execution.
2. Build plan execution on existing single-cell and batch generation primitives where possible.
3. Upgrade RAG independently, then wire retrieved chunks into generation only through a small prompt-assembly interface.

### Files to Read (for planning)
- `src-tauri/src/planner.rs`
- `src-tauri/src/schema_resolver.rs`
- `src-tauri/src/commands/extend.rs`
- `src-tauri/src/commands/batch_cells.rs`
- `src-tauri/src/commands/single_cell.rs`
- `src-tauri/src/embeddings.rs`
- `src-tauri/src/graph_sync.rs`

### Confidence
- **Level**: High
- **Gaps**: Exact UX copy can evolve during implementation.

## Research Findings: Integration
**Query**: Compare TypeScript wrappers and hooks against the backend contracts needed for the MVP workflow.

### Findings
| Source | Relevance | Summary |
|--------|-----------|---------|
| `src/lib/tauri.ts` | High | Wrappers exist for planner draft, schema resolution, `generateCells`, prompt history, context, import/export, cost, and graph calls. There is no typed plan preview or plan execution wrapper. |
| `src/hooks/useGridPromptExecution.ts` | High | The hook already composes planner -> resolver -> one-column generation and now blocks ambiguous planner targets, but it cannot execute a real multi-step plan. |
| `src/hooks/useCellUpdateEvents.ts` | Medium | Batch progress events are consumed, but there is no run/step event stream for plan execution. |

### Recommendations
1. Introduce typed plan preview and execution wrappers rather than expanding stringly-typed JSON flows.
2. Keep old wrappers available during migration; switch the prompt bar only after backend tests pass.

### Files to Read (for planning)
- `src/lib/tauri.ts`
- `src/hooks/useGridPromptExecution.ts`
- `src/hooks/useCellUpdateEvents.ts`
- `src/stores/gen-ui-store.ts`

### Confidence
- **Level**: High
- **Gaps**: None blocking manual creation.

## Research Findings: Frontend
**Query**: Compare actual UI with the `load -> prompt -> enrich -> export` MVP and implementation guides.

### Findings
| Source | Relevance | Summary |
|--------|-----------|---------|
| `src/components/PromptBar/GridPromptBar.tsx` | High | A grid prompt bar now exists and can run with a selected target when planner output is ambiguous. It still lacks plan preview, new-column confirmation, multi-step execution visibility, and context retrieval evidence. |
| `src/components/ContextPanel.tsx` | High | Paste, URL, file text flow, search, preview, and remove interactions exist, but indexing/chunk status and retrieval preview are missing. |
| `src/components/RunStatusStrip.tsx` | High | Operational strip shows batch progress, pipeline phase, cycle warning, refresh, and cancel. It should be backed by real plan run state before adding richer controls. |
| `src/components/ExportDialog.tsx` | Medium | Export is usable for MVP and should be retained, with QA coverage and better error surfaces. |
| `src/components/CostDialog.tsx` | Medium | Cost summary exists; MVP needs preflight cost/budget warnings for planned batch runs. |

### Recommendations
1. Add a compact plan preview and confirmation flow to the prompt bar.
2. Show context indexing and retrieved-chunk evidence in the context/prompt workflow.
3. Keep the run strip truthful: expose only controls supported by backend semantics.

### Files to Read (for planning)
- `src/components/PromptBar/GridPromptBar.tsx`
- `src/components/ContextPanel.tsx`
- `src/components/RunStatusStrip.tsx`
- `src/components/CostDialog.tsx`
- `src/components/ExportDialog.tsx`
- `src/App.tsx`

### Confidence
- **Level**: High
- **Gaps**: None blocking manual creation.

## Research Findings: UI/UX
**Query**: Determine what interaction truth is required for a credible MVP.

### Findings
| Source | Relevance | Summary |
|--------|-----------|---------|
| `implementation/DESIGN-SYSTEM.md` | Medium | Current styles are aligned enough for MVP; the bigger gap is workflow clarity rather than visual system invention. |
| `src/styles/globals.css` | Medium | Styles already cover prompt bar, import/export, context, cost, and run status surfaces. |
| `implementation/P4-2-cost-dashboard.md` | Medium | The full dashboard is broader than MVP; budget preflight and after-run audit are enough for this phase. |

### Recommendations
1. Prefer transparent workflow states over decorative polish.
2. Make ambiguity explicit before expensive generation: target columns, new columns, row range, context usage, estimated calls, and budget.

### Files to Read (for planning)
- `implementation/DESIGN-SYSTEM.md`
- `src/styles/globals.css`
- `implementation/P4-2-cost-dashboard.md`

### Confidence
- **Level**: High
- **Gaps**: None blocking manual creation.

## Manual Planning Decision
**Feature Request**: Write manuals to take hagrid to 100% MVP while addressing gaps between `plan/`, `research/`, `implementation/`, and the current codebase.

**Complexity Assessment**: Epic
**Decision**: Multiple Manuals

**Metrics**:
- Effort Estimate: XL
- Time Estimate: 8-12 focused implementation days
- LoC Estimate: ~3500-5200 lines
- Files Modified: ~30-45 files
- Layers Affected: Database, Backend, Integration, Frontend, UI/UX, Testing
- User Stories: 12

**Decision Rationale**:
The remaining work is not one feature. The MVP gap is a chain: typed planning must exist before a real executor, the executor needs honest run state, RAG needs chunk retrieval before it can improve generation, and the final release needs QA surfaces that prove the loop works. Splitting the work lets each manual ship independently with a clean verification gate.

## MVP Definition
100% MVP means a user can:
1. Import or create a grid.
2. Add context sources.
3. Enter a natural-language grid prompt.
4. Preview the resolved plan, including target columns, source columns, row range, context usage, and budget risk.
5. Confirm safe column creation when needed.
6. Execute one or more generated/enriched columns with progress, cancelation, graph cycle protection, and persisted audit data.
7. Use retrieved context chunks, not only a whole-project digest.
8. Export the enriched grid.
9. Trust that UI controls match actual backend behavior.

## Execution Order
1. `MANUAL-2026-05-15-mvp-plan-resolution.md`
2. `MANUAL-2026-05-15-mvp-executable-pipeline.md`
3. `MANUAL-2026-05-15-mvp-context-retrieval.md`
4. `MANUAL-2026-05-15-mvp-hardening-qa.md`

## Cross-Manual Dependency Graph
```mermaid
flowchart TD
  A["MVP Plan Resolution"] --> B["Executable Pipeline"]
  A --> C["Context Retrieval"]
  C --> B
  B --> D["Hardening and QA"]
  C --> D
```

## Validation Checklist
- [x] Confidence >= 95%
- [x] Ambiguity resolved through repo evidence
- [x] Layer coverage complete
- [x] Non-goals explicit in each manual
- [x] Tasks idempotent and ordered
- [x] Dependencies mapped
- [x] File paths specific
- [x] Estimates realistic
- [x] Multiple-manual decision justified

