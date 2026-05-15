# Graph Report - hagrid  (2026-05-16)

## Corpus Check
- 79 files · ~274,882 words
- Verdict: corpus is large enough that graph structure adds value.

## Summary
- 838 nodes · 1282 edges · 25 communities detected
- Extraction: 84% EXTRACTED · 16% INFERRED · 0% AMBIGUOUS · INFERRED: 203 edges (avg confidence: 0.8)
- Token cost: 0 input · 0 output

## Community Hubs (Navigation)
- [[_COMMUNITY_Community 0|Community 0]]
- [[_COMMUNITY_Community 1|Community 1]]
- [[_COMMUNITY_Community 2|Community 2]]
- [[_COMMUNITY_Community 3|Community 3]]
- [[_COMMUNITY_Community 4|Community 4]]
- [[_COMMUNITY_Community 5|Community 5]]
- [[_COMMUNITY_Community 6|Community 6]]
- [[_COMMUNITY_Community 7|Community 7]]
- [[_COMMUNITY_Community 8|Community 8]]
- [[_COMMUNITY_Community 9|Community 9]]
- [[_COMMUNITY_Community 10|Community 10]]
- [[_COMMUNITY_Community 11|Community 11]]
- [[_COMMUNITY_Community 12|Community 12]]
- [[_COMMUNITY_Community 13|Community 13]]
- [[_COMMUNITY_Community 14|Community 14]]
- [[_COMMUNITY_Community 15|Community 15]]
- [[_COMMUNITY_Community 16|Community 16]]
- [[_COMMUNITY_Community 17|Community 17]]
- [[_COMMUNITY_Community 18|Community 18]]
- [[_COMMUNITY_Community 19|Community 19]]
- [[_COMMUNITY_Community 21|Community 21]]
- [[_COMMUNITY_Community 23|Community 23]]
- [[_COMMUNITY_Community 30|Community 30]]
- [[_COMMUNITY_Community 31|Community 31]]
- [[_COMMUNITY_Community 33|Community 33]]

## God Nodes (most connected - your core abstractions)
1. `Database` - 36 edges
2. `OllamaProvider` - 24 edges
3. `LlmRouter` - 19 edges
4. `execute_grid_prompt_plan()` - 18 edges
5. `run_single_cell_generation()` - 18 edges
6. `build_executable_plan()` - 15 edges
7. `StreamingManager` - 11 edges
8. `OpenAiCompatibleProvider` - 11 edges
9. `make_test_state()` - 11 edges
10. `preview_grid_prompt_plan()` - 11 edges

## Surprising Connections (you probably didn't know these)
- `init_db()` --calls--> `Database`  [INFERRED]
  src-tauri/src/db.rs → research/code/libsql-queries.rs
- `run_migrations()` --calls--> `Database`  [INFERRED]
  src-tauri/src/db.rs → research/code/libsql-queries.rs
- `health_check()` --calls--> `Database`  [INFERRED]
  src-tauri/src/db.rs → research/code/libsql-queries.rs
- `run_single_cell_generation()` --calls--> `can_transition()`  [INFERRED]
  src-tauri/src/commands/single_cell.rs → src-tauri/src/status.rs
- `main()` --calls--> `run()`  [INFERRED]
  src-tauri/src/main.rs → src-tauri/src/lib.rs

## Communities

### Community 0 - "Community 0"
Cohesion: 0.03
Nodes (26): applyHistoryEntry(), onPromptKeyDown(), submit(), openPreview(), buildOptions(), runExport(), runImport(), runPreview() (+18 more)

### Community 1 - "Community 1"
Cohesion: 0.04
Nodes (53): generate_cells(), GenerateCellsRequest, ContextIndexStatusRow, get_context_index_status(), index_context_source(), index_context_source_inner(), IndexContextSourceResult, preview_retrieved_context() (+45 more)

### Community 2 - "Community 2"
Cohesion: 0.05
Nodes (30): Cell, CellEmbedding, ColumnDef, ContextSource, Database, FtsSearchResult, GenerationLog, Grid (+22 more)

### Community 3 - "Community 3"
Cohesion: 0.05
Nodes (36): default_auto_pull(), default_host(), default_keep_alive(), default_port(), default_retries(), default_timeout(), LocalModelInfo, ModelDetails (+28 more)

### Community 4 - "Community 4"
Cohesion: 0.05
Nodes (28): collapse_blank_lines(), ContentExtractor, ContentType, detect_from_extension(), detect_from_magic(), ExtractionError, ExtractResult, FileTypeRouter (+20 more)

### Community 5 - "Community 5"
Cohesion: 0.07
Nodes (22): AgentKind, AgentModelConfig, BatchCell, BatchItem, cell_enrichment_schema(), CostTracker, LlmError, LlmRetryConfig (+14 more)

### Community 6 - "Community 6"
Cohesion: 0.06
Nodes (23): BatchCellUpdateData, CellStatus, CellUpdateData, CellUpdatedNotification, CompleteData, EmissionStrategy, ErrorData, ErrorKind (+15 more)

### Community 7 - "Community 7"
Cohesion: 0.06
Nodes (22): ChatCompletionChunk, ChatCompletionRequest, ChatCompletionResponse, ChatMessage, ChatRole, Choice, ChoiceStream, LlmProvider (+14 more)

### Community 8 - "Community 8"
Cohesion: 0.08
Nodes (36): resolve_schema_plan(), run_planner_draft(), parse_prompt_mentions(), budget_warning(), ConfirmedPlanColumn, preview_grid_prompt_plan(), double_brace_planner(), extract_mentions() (+28 more)

### Community 9 - "Community 9"
Cohesion: 0.07
Nodes (35): build_csv(), build_json_rows(), cell_lookup(), CellExport, escape_csv(), export_row_range(), ExportColumn, grid_row_count() (+27 more)

### Community 10 - "Community 10"
Cohesion: 0.09
Nodes (34): AppConfig, AppState, cancel_generation(), CellRow, CellStatus, CellUpdatedPayload, CellValue, ColumnDef (+26 more)

### Community 11 - "Community 11"
Cohesion: 0.09
Nodes (27): cancel_plan_run(), CancelPlanRunInput, detects_context_flag_from_plan_warnings(), ensure_column_exists(), execute_grid_prompt_plan(), ExecuteGridPromptPlanInput, get_plan_run(), maps_proposed_placeholder_to_created_column() (+19 more)

### Community 12 - "Community 12"
Cohesion: 0.13
Nodes (18): BatchPlan, BatchProgress, BatchSummary, BatchWorkerConfig, BatchWorkerPool, CellJob, CellResult, is_retryable() (+10 more)

### Community 13 - "Community 13"
Cohesion: 0.12
Nodes (3): useCellEdit(), useDebouncedSaveCell(), useSaveCell()

### Community 14 - "Community 14"
Cohesion: 0.15
Nodes (7): chat(), OrChoice, OrMessage, OrResponse, OrUsage, LlmRouter, AppError

### Community 15 - "Community 15"
Cohesion: 0.22
Nodes (7): ExecutablePlan, PlanColumnRef, PlanOperation, PlanPreflight, PlanResolutionInput, PlanStep, PlanWarning

### Community 16 - "Community 16"
Cohesion: 0.22
Nodes (8): AgentConfig, AgentType, CellState, CellUpdateEvent, ColumnInput, ColumnState, GridState, SingleCellGenerationRequest

### Community 17 - "Community 17"
Cohesion: 0.39
Nodes (6): CsvPreview, import_csv_grid(), normalizes_blank_headers(), parse_csv_records(), preview_csv(), preview_headers_and_rows()

### Community 18 - "Community 18"
Cohesion: 0.29
Nodes (6): Cell, Column, DbHealth, Grid, Project, Setting

### Community 19 - "Community 19"
Cohesion: 0.29
Nodes (2): can_transition(), StatusTransitionError

### Community 21 - "Community 21"
Cohesion: 0.47
Nodes (1): Orchestrator

### Community 23 - "Community 23"
Cohesion: 0.4
Nodes (3): ChatResponse, Choice, Msg

### Community 30 - "Community 30"
Cohesion: 1.0
Nodes (1): super::ProviderError

### Community 31 - "Community 31"
Cohesion: 1.0
Nodes (1): RetryConfig

### Community 33 - "Community 33"
Cohesion: 1.0
Nodes (1): AppState

## Knowledge Gaps
- **136 isolated node(s):** `WorkerPoolError`, `BatchProgress`, `BatchSummary`, `CellJob`, `BatchPlan` (+131 more)
  These have ≤1 connection - possible missing edges or undocumented components.
- **Thin community `Community 19`** (7 nodes): `ai_done_to_generating_ok()`, `can_transition()`, `empty_to_ai_done_invalid()`, `empty_to_generating_ok()`, `StatusTransitionError`, `.fmt()`, `status.rs`
  Too small to be a meaningful cluster - may be noise or needs more connections extracted.
- **Thin community `Community 21`** (6 nodes): `Orchestrator`, `.build_single_cell_system_prompt()`, `.build_single_cell_user_prompt()`, `.generate_single()`, `.new()`, `orchestrator.rs`
  Too small to be a meaningful cluster - may be noise or needs more connections extracted.
- **Thin community `Community 30`** (2 nodes): `super::ProviderError`, `.from()`
  Too small to be a meaningful cluster - may be noise or needs more connections extracted.
- **Thin community `Community 31`** (2 nodes): `RetryConfig`, `.from()`
  Too small to be a meaningful cluster - may be noise or needs more connections extracted.
- **Thin community `Community 33`** (2 nodes): `AppState`, `state.rs`
  Too small to be a meaningful cluster - may be noise or needs more connections extracted.

## Suggested Questions
_Questions this graph is uniquely positioned to answer:_

- **Why does `Database` connect `Community 2` to `Community 3`, `Community 14`?**
  _High betweenness centrality (0.068) - this node is a cross-community bridge._
- **Why does `load_column_catalog()` connect `Community 8` to `Community 2`, `Community 3`?**
  _High betweenness centrality (0.058) - this node is a cross-community bridge._
- **Why does `preview_grid_prompt_plan()` connect `Community 8` to `Community 1`, `Community 10`?**
  _High betweenness centrality (0.049) - this node is a cross-community bridge._
- **Are the 4 inferred relationships involving `Database` (e.g. with `.from()` and `init_db()`) actually correct?**
  _`Database` has 4 INFERRED edges - model-reasoned connections that need verification._
- **Are the 13 inferred relationships involving `execute_grid_prompt_plan()` (e.g. with `topologically_order_steps()` and `sync_graph_edges()`) actually correct?**
  _`execute_grid_prompt_plan()` has 13 INFERRED edges - model-reasoned connections that need verification._
- **Are the 15 inferred relationships involving `run_single_cell_generation()` (e.g. with `regenerate_stale_cells()` and `execute_grid_prompt_plan()`) actually correct?**
  _`run_single_cell_generation()` has 15 INFERRED edges - model-reasoned connections that need verification._
- **What connects `WorkerPoolError`, `BatchProgress`, `BatchSummary` to the rest of the system?**
  _136 weakly-connected nodes found - possible documentation gaps or missing edges._