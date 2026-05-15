# Graph Report - hagrid  (2026-05-15)

## Corpus Check
- 70 files · ~254,883 words
- Verdict: corpus is large enough that graph structure adds value.

## Summary
- 717 nodes · 1100 edges · 21 communities detected
- Extraction: 84% EXTRACTED · 16% INFERRED · 0% AMBIGUOUS · INFERRED: 176 edges (avg confidence: 0.8)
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
- [[_COMMUNITY_Community 17|Community 17]]
- [[_COMMUNITY_Community 18|Community 18]]
- [[_COMMUNITY_Community 19|Community 19]]
- [[_COMMUNITY_Community 25|Community 25]]
- [[_COMMUNITY_Community 26|Community 26]]
- [[_COMMUNITY_Community 28|Community 28]]

## God Nodes (most connected - your core abstractions)
1. `Database` - 36 edges
2. `OllamaProvider` - 24 edges
3. `LlmRouter` - 19 edges
4. `run_single_cell_generation()` - 16 edges
5. `StreamingManager` - 11 edges
6. `OpenAiCompatibleProvider` - 11 edges
7. `make_test_state()` - 11 edges
8. `BatchWorkerPool` - 10 edges
9. `FileTypeRouter` - 10 edges
10. `PdfExtractor` - 9 edges

## Surprising Connections (you probably didn't know these)
- `Database` --calls--> `init_db()`  [INFERRED]
  research/code/libsql-queries.rs → src-tauri/src/db.rs
- `Database` --calls--> `run_migrations()`  [INFERRED]
  research/code/libsql-queries.rs → src-tauri/src/db.rs
- `Database` --calls--> `health_check()`  [INFERRED]
  research/code/libsql-queries.rs → src-tauri/src/db.rs
- `run()` --calls--> `main()`  [INFERRED]
  src-tauri/src/lib.rs → src-tauri/src/main.rs
- `planner_user_message()` --calls--> `run_planner_draft()`  [INFERRED]
  src-tauri/src/planner.rs → src-tauri/src/commands/extend.rs

## Communities

### Community 0 - "Community 0"
Cohesion: 0.04
Nodes (52): Cell, CellEmbedding, ColumnDef, ContextSource, Database, FtsSearchResult, GenerationLog, Grid (+44 more)

### Community 1 - "Community 1"
Cohesion: 0.05
Nodes (36): default_auto_pull(), default_host(), default_keep_alive(), default_port(), default_retries(), default_timeout(), LocalModelInfo, ModelDetails (+28 more)

### Community 2 - "Community 2"
Cohesion: 0.05
Nodes (28): collapse_blank_lines(), ContentExtractor, ContentType, detect_from_extension(), detect_from_magic(), ExtractionError, ExtractResult, FileTypeRouter (+20 more)

### Community 3 - "Community 3"
Cohesion: 0.04
Nodes (16): applyHistoryEntry(), onPromptKeyDown(), submit(), openPreview(), buildOptions(), runExport(), runImport(), runPreview() (+8 more)

### Community 4 - "Community 4"
Cohesion: 0.05
Nodes (37): generate_cells(), GenerateCellsRequest, run_planner_draft(), sync_graph_edges_cmd(), parse_prompt_mentions(), budget_state(), check_grid_dependency_cycle(), CostSummary (+29 more)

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
Cohesion: 0.09
Nodes (35): AppConfig, AppState, cancel_generation(), CellRow, CellStatus, CellUpdatedPayload, CellValue, ColumnDef (+27 more)

### Community 9 - "Community 9"
Cohesion: 0.08
Nodes (23): add_context_source(), AddContextSourceInput, ContextSourceDetail, ContextSourceRow, EnrichmentPipelineState, GenerationStatRow, get_enrichment_pipeline_state(), OllamaModel (+15 more)

### Community 10 - "Community 10"
Cohesion: 0.13
Nodes (18): BatchPlan, BatchProgress, BatchSummary, BatchWorkerConfig, BatchWorkerPool, CellJob, CellResult, is_retryable() (+10 more)

### Community 11 - "Community 11"
Cohesion: 0.12
Nodes (3): useCellEdit(), useDebouncedSaveCell(), useSaveCell()

### Community 12 - "Community 12"
Cohesion: 0.15
Nodes (7): chat(), OrChoice, OrMessage, OrResponse, OrUsage, LlmRouter, AppError

### Community 13 - "Community 13"
Cohesion: 0.22
Nodes (8): AgentConfig, AgentType, CellState, CellUpdateEvent, ColumnInput, ColumnState, GridState, SingleCellGenerationRequest

### Community 14 - "Community 14"
Cohesion: 0.29
Nodes (6): Cell, Column, DbHealth, Grid, Project, Setting

### Community 17 - "Community 17"
Cohesion: 0.6
Nodes (1): Orchestrator

### Community 18 - "Community 18"
Cohesion: 0.4
Nodes (3): ChatResponse, Choice, Msg

### Community 19 - "Community 19"
Cohesion: 0.5
Nodes (1): CreateProjectInput

### Community 25 - "Community 25"
Cohesion: 1.0
Nodes (1): super::ProviderError

### Community 26 - "Community 26"
Cohesion: 1.0
Nodes (1): RetryConfig

### Community 28 - "Community 28"
Cohesion: 1.0
Nodes (1): AppState

## Knowledge Gaps
- **113 isolated node(s):** `WorkerPoolError`, `BatchProgress`, `BatchSummary`, `CellJob`, `BatchPlan` (+108 more)
  These have ≤1 connection - possible missing edges or undocumented components.
- **Thin community `Community 17`** (5 nodes): `Orchestrator`, `.build_single_cell_system_prompt()`, `.build_single_cell_user_prompt()`, `.generate_single()`, `orchestrator.rs`
  Too small to be a meaningful cluster - may be noise or needs more connections extracted.
- **Thin community `Community 19`** (4 nodes): `create_project()`, `CreateProjectInput`, `delete_project()`, `project.rs`
  Too small to be a meaningful cluster - may be noise or needs more connections extracted.
- **Thin community `Community 25`** (2 nodes): `super::ProviderError`, `.from()`
  Too small to be a meaningful cluster - may be noise or needs more connections extracted.
- **Thin community `Community 26`** (2 nodes): `RetryConfig`, `.from()`
  Too small to be a meaningful cluster - may be noise or needs more connections extracted.
- **Thin community `Community 28`** (2 nodes): `AppState`, `state.rs`
  Too small to be a meaningful cluster - may be noise or needs more connections extracted.

## Suggested Questions
_Questions this graph is uniquely positioned to answer:_

- **Why does `Database` connect `Community 0` to `Community 1`, `Community 12`?**
  _High betweenness centrality (0.087) - this node is a cross-community bridge._
- **Why does `get_settings()` connect `Community 0` to `Community 1`, `Community 4`?**
  _High betweenness centrality (0.047) - this node is a cross-community bridge._
- **Why does `mark_dependents_stale()` connect `Community 0` to `Community 1`, `Community 4`?**
  _High betweenness centrality (0.047) - this node is a cross-community bridge._
- **Are the 4 inferred relationships involving `Database` (e.g. with `.from()` and `init_db()`) actually correct?**
  _`Database` has 4 INFERRED edges - model-reasoned connections that need verification._
- **Are the 13 inferred relationships involving `run_single_cell_generation()` (e.g. with `regenerate_stale_cells()` and `generate_cells()`) actually correct?**
  _`run_single_cell_generation()` has 13 INFERRED edges - model-reasoned connections that need verification._
- **What connects `WorkerPoolError`, `BatchProgress`, `BatchSummary` to the rest of the system?**
  _113 weakly-connected nodes found - possible documentation gaps or missing edges._
- **Should `Community 0` be split into smaller, more focused modules?**
  _Cohesion score 0.04 - nodes in this community are weakly interconnected._