# hagrid Core UX Single-Agent Tool Architecture Manuals

## Research Findings: External Projects and Patterns
**Query**: Web search for similar AI spreadsheet, enrichment-table, structured-output, and agent-tool projects.

### Findings
| Source | Relevance | Summary |
|--------|-----------|---------|
| [Airtable AI in fields](https://support.airtable.com/docs/using-airtable-ai-in-fields) | High | Airtable frames AI as field/cell-level agents that retrieve, analyze, or generate data based on other fields. This validates hagrid's table-native UX, but hagrid should avoid exposing one separate agent per field. |
| [Airtable Generate structured data](https://support.airtable.com/airtable-automation-actions-generate-with-ai) | High | Airtable lets users define a JSON-schema-like output format, then uses structured data in later automation steps. This strongly supports making hagrid LLM outputs structured JSON before converting to clean cell values. |
| [Pista: Auditing and Controlling AI Agent Actions in Spreadsheets](https://arxiv.org/abs/2604.20070) | High | Recent spreadsheet-agent research argues that users need auditable, controllable actions during execution because agent decisions directly modify user-owned cells. This supports one visible agent with an action/task log rather than hidden multi-agent chatter. |
| [Clay/Enrich comparison](https://www.enrich.so/blog/enrich-vs-clay) | Medium | Clay is described as a spreadsheet UI for multi-step enrichment workflows and provider orchestration. The useful pattern is tool/workflow orchestration in rows and columns, not multiple visible agents. |
| [Clay review](https://www.cleanlist.ai/blog/clay-data-enrichment-review) | Medium | Clay's strengths are visual workflow building, provider waterfalls, and AI research in an enrichment table; weaknesses include complexity and cost. hagrid should keep the main flow simple and make cost/tool decisions legible. |
| [OpenAI Structured Outputs](https://developers.openai.com/api/docs/guides/structured-outputs) | High | Structured Outputs distinguish tool/function calls from final structured responses and recommend schema-adherent outputs over JSON mode when possible. This maps well to hagrid: tools plan/retrieve/write, while cell generation returns schema-bound JSON. |
| [LangChain structured output](https://docs.langchain.com/oss/python/langchain/structured-output) | Medium | LangChain automatically chooses provider-native structured output when available and falls back to tool-calling strategy otherwise. hagrid can copy the strategy concept without adopting LangChain. |
| [agent-xlsx](https://agent-xlsx.dev/) | Medium | This CLI is agent-first and emits compact structured JSON for spreadsheet operations. It validates the "structured JSON as the agent boundary" approach for spreadsheet tooling. |
| [MCP tool usage study](https://arxiv.org/abs/2603.23802) | Medium | A 2026 study of 177K MCP tools classifies agent tools into perception, reasoning, and action tools. hagrid's tools map cleanly: retrieval is perception, planning is reasoning, cell writes are action. |
| [Structured context engineering study](https://arxiv.org/abs/2602.05447) | Medium | Structured context for programmatic agent work is model-dependent, and model capability dominates format effects. hagrid should make structured context explicit but keep provider/model testing central. |

### Recommendations
1. Replace the prior three-agent plan with one `HagridAgent` that can call planning, retrieval, and cell-operation tools.
2. Treat planning/retrieval/cell ops as tool categories, not separate autonomous actors.
3. Make every model-generated cell result a structured JSON object validated against a column-aware schema.
4. Convert structured JSON into display-clean cell values only after validation, coercion, and error handling.
5. Show the user auditable actions and cell updates, not internal agent debates.

### Files to Read (for planning)
- `plan/agent-architecture-deep-dive.html`
- `src-tauri/src/planner.rs`
- `src-tauri/src/schema_resolver.rs`
- `src-tauri/src/orchestrator.rs`
- `src-tauri/src/commands/single_cell.rs`
- `src-tauri/src/commands/plan_runs.rs`
- `src-tauri/src/context/retrieve.rs`
- `src/components/PromptBar/GridPromptBar.tsx`
- `src/components/Grid/DataGrid.tsx`
- `src/components/SettingsDialog.tsx`

### Confidence
- **Level**: High
- **Gaps**: Provider-specific structured-output support should be discovered through model testing during implementation.

## Research Findings: Database
**Query**: Review persistence needed for a single-agent tool architecture, structured JSON cell results, and auditable actions.

### Findings
| Source | Relevance | Summary |
|--------|-----------|---------|
| `src-tauri/schema.sql` | High | Existing `plan_runs`, `plan_run_steps`, `cells`, `generation_log`, `context_chunks`, and `embedding_jobs` support most of the architecture. `cells` can store clean display values, but not raw structured output or validation metadata. |
| `src-tauri/src/pipeline.rs` | High | Run and step persistence can be reused for agent tool actions if step metadata is stored in `plan_json` or an additive action table. |
| `src-tauri/src/commands/single_cell.rs` | High | Cell generation writes value, prompt, model, tokens, cost, and errors. It should also persist structured output metadata and conversion errors. |

### Recommendations
1. Add minimal persistence for raw structured cell JSON and conversion metadata.
2. Reuse `plan_runs` as the single-agent run record.
3. Add a tool-action log only if `plan_run_steps` cannot represent planning/retrieval/cell write actions clearly enough.

### Files to Read (for planning)
- `src-tauri/schema.sql`
- `src-tauri/src/pipeline.rs`
- `src-tauri/src/commands/single_cell.rs`

### Confidence
- **Level**: High
- **Gaps**: Exact storage location for structured JSON can be either new columns on `cells` or a separate `cell_outputs` table.

## Research Findings: Backend
**Query**: Determine how current planner, resolver, retrieval, and worker code should become tools for one agent.

### Findings
| Source | Relevance | Summary |
|--------|-----------|---------|
| `src-tauri/src/planner.rs` | High | Current Planner prompt builder becomes a `plan_grid_run` tool behind the single agent. |
| `src-tauri/src/schema_resolver.rs` | High | Resolver becomes part of planning/schema tools, producing cell task specs and column schemas. |
| `src-tauri/src/context/retrieve.rs` | High | Retrieval becomes a `retrieve_context` tool. |
| `src-tauri/src/orchestrator.rs` | High | Current orchestrator should become `HagridAgent`, with a tool registry and structured-output model calls. |
| `src-tauri/src/commands/plan_runs.rs` | High | Execution already manages concurrency and cell tasks; it should execute an agent tool plan rather than a multi-agent dispatch. |

### Recommendations
1. Implement one `HagridAgent` with a typed tool registry.
2. Represent planning, retrieval, and cell writes as `AgentToolCall` records.
3. Use structured output schemas for both run planning and cell generation.
4. Keep concurrency an executor concern controlled by the agent's plan.

### Files to Read (for planning)
- `src-tauri/src/planner.rs`
- `src-tauri/src/schema_resolver.rs`
- `src-tauri/src/context/retrieve.rs`
- `src-tauri/src/orchestrator.rs`
- `src-tauri/src/commands/plan_runs.rs`

### Confidence
- **Level**: High
- **Gaps**: None blocking manual creation.

## Research Findings: Integration
**Query**: Review frontend/backend IPC changes for a one-agent run flow.

### Findings
| Source | Relevance | Summary |
|--------|-----------|---------|
| `src/lib/tauri.ts` | High | Existing plan preview/execution wrappers can be renamed or adapted to `previewHagridRun` and `executeHagridRun`. |
| `src/hooks/useGridPromptExecution.ts` | High | The hook already owns prompt execution. It should become one-agent orchestration from the frontend's perspective. |
| `src/hooks/useCellUpdateEvents.ts` | High | Event handling should patch cell values/statuses from validated structured outputs. |
| `src/hooks/usePlanRunEvents.ts` | Medium | This hook exists but needs to be wired into `App.tsx`. |

### Recommendations
1. Keep a single frontend run hook.
2. Make tool calls and structured output metadata visible as run details, not as separate agent surfaces.
3. Add TypeScript types for structured cell outputs and conversion status.

### Files to Read (for planning)
- `src/lib/tauri.ts`
- `src/hooks/useGridPromptExecution.ts`
- `src/hooks/useCellUpdateEvents.ts`
- `src/hooks/usePlanRunEvents.ts`

### Confidence
- **Level**: High
- **Gaps**: None blocking manual creation.

## Research Findings: Frontend and UX
**Query**: Determine how the user should experience one agent with tools.

### Findings
| Source | Relevance | Summary |
|--------|-----------|---------|
| `src/components/PromptBar/GridPromptBar.tsx` | High | The prompt bar is already the command center. It should expose one Run button and optional plan/validation interventions. |
| `src/components/Grid/DataGrid.tsx` | High | Grid status rendering can show pending, generating, validating, done, and error states. |
| `src/components/SettingsDialog.tsx` | High | Settings should configure one agent model plus tool/model capabilities, not Planner/Worker/Retriever agents. |
| `src/components/RunStatusStrip.tsx` | Medium | Existing run status UI can show tool actions and cell progress once wired. |

### Recommendations
1. Main UX says "Run" and "Hagrid is updating cells," not "Planner/Worker/Retriever are running."
2. Settings should expose model/provider, structured-output support test, max parallel cell ops, retrieval settings, and budget.
3. Cell rendering should distinguish raw model JSON, validated structured output, and final clean display value only in details; cells show clean values.

### Files to Read (for planning)
- `src/components/PromptBar/GridPromptBar.tsx`
- `src/components/Grid/DataGrid.tsx`
- `src/components/SettingsDialog.tsx`
- `src/components/RunStatusStrip.tsx`
- `src/styles/globals.css`

### Confidence
- **Level**: High
- **Gaps**: None blocking manual creation.

## Manual Planning Decision
**Feature Request**: Replace the earlier three-agent architecture with one agent that has planning, retrieval, and cell-level operation tools; research similar projects; update the core UX manuals to include structured JSON outputs converted into clean cell data.

**Complexity Assessment**: Epic
**Decision**: Multiple Manuals

**Metrics**:
- Effort Estimate: XL
- Time Estimate: 7-10 focused implementation days
- LoC Estimate: ~2800-4200 lines
- Files Modified: ~24-36 files
- Layers Affected: Database, Backend, Integration, Frontend, UI/UX, Testing
- User Stories: 11

**Decision Rationale**:
The abstraction shift affects runtime architecture, output contracts, cell persistence, run UX, and Settings. Keeping this as multiple manuals lets implementation land the one-agent tool runtime first, then structured cell output validation, then the polished run/settings UX.

## Target Architecture
Hagrid should use one visible and runtime-level agent:

`HagridAgent`

The agent has tools:
- Planning tools: parse prompt, load schema map, create run plan, estimate cost, derive cell output schemas.
- Retrieval tools: search indexed context, build evidence bundles, produce citation/context snippets.
- Cell operation tools: create columns, mark cells queued, generate structured cell JSON, validate/coerce output, write clean cell values, record history.

The agent may execute many cell operations concurrently, but those are tool invocations, not worker agents.

## Execution Order
1. `MANUAL-2026-05-16-single-agent-tool-runtime.md`
2. `MANUAL-2026-05-16-structured-json-cell-outputs.md`
3. `MANUAL-2026-05-16-core-run-settings-ux.md`

## Cross-Manual Dependency Graph
```mermaid
flowchart TD
  A["Single Agent Tool Runtime"] --> B["Structured JSON Cell Outputs"]
  A --> C["Core Run + Settings UX"]
  B --> C
```

## Validation Checklist
- [x] Confidence >= 95%
- [x] Detailed web research completed
- [x] Abstraction updated from three agents to one agent with tools
- [x] Structured JSON output requirement included
- [x] Layer coverage complete
- [x] Non-goals explicit in each manual
- [x] Tasks idempotent and ordered
- [x] Dependencies mapped
- [x] File paths specific
- [x] Multiple-manual decision justified
