# Graph Report - hagrid  (2026-05-15)

## Corpus Check
- 49 files · ~240,788 words
- Verdict: corpus is large enough that graph structure adds value.

## Summary
- 609 nodes · 906 edges · 19 communities detected
- Extraction: 91% EXTRACTED · 9% INFERRED · 0% AMBIGUOUS · INFERRED: 83 edges (avg confidence: 0.8)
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
- [[_COMMUNITY_Community 21|Community 21]]
- [[_COMMUNITY_Community 22|Community 22]]
- [[_COMMUNITY_Community 24|Community 24]]

## God Nodes (most connected - your core abstractions)
1. `Database` - 36 edges
2. `OllamaProvider` - 24 edges
3. `LlmRouter` - 19 edges
4. `StreamingManager` - 11 edges
5. `OpenAiCompatibleProvider` - 11 edges
6. `make_test_state()` - 11 edges
7. `BatchWorkerPool` - 10 edges
8. `FileTypeRouter` - 10 edges
9. `run_single_cell_generation()` - 10 edges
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
- `run_single_cell_generation()` --calls--> `mark_dependents_stale()`  [INFERRED]
  src-tauri/src/commands/single_cell.rs → src-tauri/src/graph_sync.rs

## Communities

### Community 0 - "Community 0"
Cohesion: 0.05
Nodes (26): detect_from_magic(), Cell, CellEmbedding, ColumnDef, ContextSource, Database, FtsSearchResult, GenerationLog (+18 more)

### Community 1 - "Community 1"
Cohesion: 0.05
Nodes (27): collapse_blank_lines(), ContentExtractor, ContentType, detect_from_extension(), ExtractionError, ExtractResult, FileTypeRouter, Html2TextExtractor (+19 more)

### Community 2 - "Community 2"
Cohesion: 0.06
Nodes (27): default_auto_pull(), default_host(), default_keep_alive(), default_port(), default_retries(), default_timeout(), LocalModelInfo, ModelDetails (+19 more)

### Community 3 - "Community 3"
Cohesion: 0.07
Nodes (22): AgentKind, AgentModelConfig, BatchCell, BatchItem, cell_enrichment_schema(), CostTracker, LlmError, LlmRetryConfig (+14 more)

### Community 4 - "Community 4"
Cohesion: 0.06
Nodes (23): BatchCellUpdateData, CellStatus, CellUpdateData, CellUpdatedNotification, CompleteData, EmissionStrategy, ErrorData, ErrorKind (+15 more)

### Community 5 - "Community 5"
Cohesion: 0.06
Nodes (22): ChatCompletionChunk, ChatCompletionRequest, ChatCompletionResponse, ChatMessage, ChatRole, Choice, ChoiceStream, LlmProvider (+14 more)

### Community 6 - "Community 6"
Cohesion: 0.09
Nodes (34): AppConfig, AppState, cancel_generation(), CellRow, CellStatus, CellUpdatedPayload, CellValue, ColumnDef (+26 more)

### Community 7 - "Community 7"
Cohesion: 0.07
Nodes (19): generate_cells(), GenerateCellsRequest, run_planner_draft(), parse_prompt_mentions(), get_settings(), read_json_string_setting(), read_setting_display(), SettingResponse (+11 more)

### Community 8 - "Community 8"
Cohesion: 0.06
Nodes (3): submit(), generateSingleCell(), recordPrompt()

### Community 9 - "Community 9"
Cohesion: 0.13
Nodes (18): BatchPlan, BatchProgress, BatchSummary, BatchWorkerConfig, BatchWorkerPool, CellJob, CellResult, is_retryable() (+10 more)

### Community 10 - "Community 10"
Cohesion: 0.09
Nodes (14): AddContextSourceInput, ContextSourceRow, EnrichmentPipelineState, escape_csv(), export_grid_csv(), GenerationStatRow, list_context_sources(), list_prompt_history() (+6 more)

### Community 11 - "Community 11"
Cohesion: 0.13
Nodes (16): test_deserialize_native_chat_response(), test_deserialize_tags_response(), test_deserialize_version_response(), test_pull_event_deserialize_progress(), test_pull_event_deserialize_status(), test_parse_streaming_chunk(), test_parse_streaming_chunk_with_reasoning(), test_parse_usage_usage() (+8 more)

### Community 12 - "Community 12"
Cohesion: 0.12
Nodes (3): useCellEdit(), useDebouncedSaveCell(), useSaveCell()

### Community 13 - "Community 13"
Cohesion: 0.22
Nodes (8): AgentConfig, AgentType, CellState, CellUpdateEvent, ColumnInput, ColumnState, GridState, SingleCellGenerationRequest

### Community 14 - "Community 14"
Cohesion: 0.25
Nodes (5): LlmRouter, OrChoice, OrMessage, OrResponse, OrUsage

### Community 15 - "Community 15"
Cohesion: 0.29
Nodes (6): Cell, Column, DbHealth, Grid, Project, Setting

### Community 21 - "Community 21"
Cohesion: 1.0
Nodes (1): super::ProviderError

### Community 22 - "Community 22"
Cohesion: 1.0
Nodes (1): RetryConfig

### Community 24 - "Community 24"
Cohesion: 1.0
Nodes (1): AppState

## Knowledge Gaps
- **100 isolated node(s):** `WorkerPoolError`, `BatchProgress`, `BatchSummary`, `CellJob`, `BatchPlan` (+95 more)
  These have ≤1 connection - possible missing edges or undocumented components.
- **Thin community `Community 21`** (2 nodes): `super::ProviderError`, `.from()`
  Too small to be a meaningful cluster - may be noise or needs more connections extracted.
- **Thin community `Community 22`** (2 nodes): `RetryConfig`, `.from()`
  Too small to be a meaningful cluster - may be noise or needs more connections extracted.
- **Thin community `Community 24`** (2 nodes): `AppState`, `state.rs`
  Too small to be a meaningful cluster - may be noise or needs more connections extracted.

## Suggested Questions
_Questions this graph is uniquely positioned to answer:_

- **Why does `Database` connect `Community 0` to `Community 2`?**
  _High betweenness centrality (0.112) - this node is a cross-community bridge._
- **Why does `run()` connect `Community 0` to `Community 14`, `Community 6`?**
  _High betweenness centrality (0.078) - this node is a cross-community bridge._
- **Are the 4 inferred relationships involving `Database` (e.g. with `.from()` and `init_db()`) actually correct?**
  _`Database` has 4 INFERRED edges - model-reasoned connections that need verification._
- **What connects `WorkerPoolError`, `BatchProgress`, `BatchSummary` to the rest of the system?**
  _100 weakly-connected nodes found - possible documentation gaps or missing edges._
- **Should `Community 0` be split into smaller, more focused modules?**
  _Cohesion score 0.05 - nodes in this community are weakly interconnected._
- **Should `Community 1` be split into smaller, more focused modules?**
  _Cohesion score 0.05 - nodes in this community are weakly interconnected._
- **Should `Community 2` be split into smaller, more focused modules?**
  _Cohesion score 0.06 - nodes in this community are weakly interconnected._