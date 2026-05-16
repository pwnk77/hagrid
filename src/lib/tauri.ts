import { invoke } from "@tauri-apps/api/core";

export interface Project {
  id: string;
  name: string;
  description: string;
  created_at: string;
  updated_at: string;
}

export interface CreateProjectInput {
  name: string;
  description?: string;
}

export interface Grid {
  id: string;
  project_id: string;
  name: string;
  prompt_template: string | null;
  row_count: number;
  column_count: number;
  status: string;
  created_at: string;
  updated_at: string;
}

/** IPC `load_grid` payload — serde camelCase from Rust. */
export interface ColumnState {
  id: string;
  gridId: string;
  name: string;
  colType: string;
  generationPrompt: string | null;
  dependsOn: string[];
  displayOrder: number;
  width: number | null;
  visible: boolean;
  frozen: boolean;
  validationRules: unknown;
  sortable: boolean;
  filterable: boolean;
  editable: boolean;
  createdAt: string;
  updatedAt: string;
}

export interface GridState {
  id: string;
  projectId: string;
  name: string;
  promptTemplate: string | null;
  rowCount: number;
  columnCount: number;
  status: string;
  columns: ColumnState[];
  createdAt: string;
  updatedAt: string;
}

export type { CellState, CellStatus } from "./grid/cell-status";
import type { CellState } from "./grid/cell-status";

/** Matches Rust `ColumnInput` (camelCase JSON). */
export interface ColumnInput {
  name: string;
  colType: string;
  generationPrompt?: string;
  dependsOn?: string[];
  displayOrder?: number;
  validationRules?: unknown;
}

export interface SingleCellGenerationRequest {
  gridId: string;
  rowIndex: number;
  columnId: string;
  prompt: string;
  model?: string;
  temperature?: number;
  useContext?: boolean;
}

/** Matches Rust `SettingResponse` (camelCase). */
export interface SettingEntry {
  key: string;
  value: unknown;
  scope: string;
  scopeId: string | null;
  updatedAt: string;
}

export async function listProjects(): Promise<Project[]> {
  return invoke("list_projects");
}

export async function createProject(
  input: CreateProjectInput,
): Promise<Project> {
  return invoke("create_project", { input });
}

export async function listGrids(project_id: string): Promise<Grid[]> {
  return invoke("list_grids", { project_id });
}

export async function loadGrid(id: string): Promise<GridState> {
  return invoke("load_grid", { id });
}

export async function createGrid(
  project_id: string,
  name: string,
  columns: ColumnInput[],
): Promise<Grid> {
  return invoke("create_grid", { project_id, name, columns });
}

export async function loadCells(
  grid_id: string,
  row_start?: number | null,
  row_end?: number | null,
  column_ids?: string[] | null,
): Promise<CellState[]> {
  return invoke("load_cells", {
    grid_id,
    row_start,
    row_end,
    column_ids,
  });
}

export async function saveCell(
  grid_id: string,
  row_index: number,
  column_id: string,
  value: string | null,
): Promise<CellState> {
  return invoke("save_cell", {
    grid_id,
    row_index,
    column_id,
    value,
  });
}

export async function generateSingleCell(
  request: SingleCellGenerationRequest,
): Promise<CellState> {
  return invoke("generate_single_cell", { request });
}

export async function getSettings(): Promise<SettingEntry[]> {
  return invoke("get_settings");
}

export async function updateSetting(key: string, value: string): Promise<void> {
  return invoke("update_setting", { key, value });
}

export async function deleteProject(project_id: string): Promise<void> {
  return invoke("delete_project", { project_id });
}

export async function deleteGrid(grid_id: string): Promise<void> {
  return invoke("delete_grid", { grid_id });
}

export interface AddContextSourceInput {
  projectId: string;
  name: string;
  sourceType: string;
  content: string;
}

export interface ContextSourceRow {
  id: string;
  projectId: string;
  name: string;
  sourceType: string;
  preview: string;
  createdAt: string;
}

export interface ContextIndexStatusRow {
  sourceId: string;
  sourceName: string;
  status: string;
  chunkCount: number;
  retrievalMode: string;
  errorMessage: string | null;
  updatedAt: string;
}

export interface RetrievedChunk {
  chunkId: string;
  sourceId: string;
  sourceName: string;
  text: string;
  score: number;
  retrievalMode: string;
}

export interface RetrievedContextPreview {
  mode: string;
  chunks: RetrievedChunk[];
  ragSnippet: string;
}

export async function addContextSource(
  input: AddContextSourceInput,
): Promise<string> {
  return invoke("add_context_source", { input });
}

export async function listContextSources(
  project_id: string,
): Promise<ContextSourceRow[]> {
  return invoke("list_context_sources", { project_id });
}

export async function removeContextSource(source_id: string): Promise<void> {
  return invoke("remove_context_source", { source_id });
}

export async function indexContextSource(
  sourceId: string,
): Promise<{
  sourceId: string;
  status: string;
  chunkCount: number;
  retrievalMode: string;
  errorMessage: string | null;
}> {
  return invoke("index_context_source", { source_id: sourceId });
}

export async function getContextIndexStatus(
  projectId: string,
): Promise<ContextIndexStatusRow[]> {
  return invoke("get_context_index_status", { project_id: projectId });
}

export async function searchContext(
  project_id: string,
  query: string,
): Promise<ContextSourceRow[]> {
  return invoke("search_context", { project_id, query });
}

export async function searchContextChunks(
  projectId: string,
  query: string,
  limit?: number,
): Promise<RetrievedChunk[]> {
  return invoke("search_context_chunks", {
    project_id: projectId,
    query,
    limit: limit ?? null,
  });
}

export async function previewRetrievedContext(input: {
  gridId: string;
  prompt: string;
  rowIndex?: number | null;
  limit?: number;
}): Promise<RetrievedContextPreview> {
  return invoke("preview_retrieved_context", {
    grid_id: input.gridId,
    prompt: input.prompt,
    row_index: input.rowIndex ?? null,
    limit: input.limit ?? null,
  });
}

export interface CsvPreview {
  headers: string[];
  rows: string[][];
  totalDataRows: number;
}

export async function previewCsv(
  csvText: string,
  hasHeaders: boolean,
  maxRows?: number | null,
): Promise<CsvPreview> {
  return invoke("preview_csv", {
    csv_text: csvText,
    has_headers: hasHeaders,
    max_rows: maxRows ?? null,
  });
}

export async function importCsvGrid(
  projectId: string,
  name: string,
  csvText: string,
  hasHeaders: boolean,
): Promise<Grid> {
  return invoke("import_csv_grid", {
    project_id: projectId,
    name,
    csv_text: csvText,
    has_headers: hasHeaders,
  });
}

export interface ContextSourceDetail {
  id: string;
  projectId: string;
  name: string;
  sourceType: string;
  content: string;
  createdAt: string;
}

export async function getContextSourceDetail(
  sourceId: string,
): Promise<ContextSourceDetail> {
  return invoke("get_context_source_detail", { source_id: sourceId });
}

export interface GridExportOptions {
  includeStatus?: boolean;
  includeMetadata?: boolean;
  rowStart?: number | null;
  rowEnd?: number | null;
  columnIds?: string[] | null;
}

export async function exportGridCsv(
  grid_id: string,
  options?: GridExportOptions | null,
): Promise<string> {
  return invoke("export_grid_csv", {
    grid_id,
    options: options ?? null,
  });
}

export async function runPlannerDraft(
  columns: string[],
  goal: string,
): Promise<string> {
  return invoke("run_planner_draft", { columns, goal });
}

export type PlanOperation = "generate" | "enrich" | "transform";

export interface PlanColumnRef {
  id: string | null;
  name: string;
  colType: string;
  exists: boolean;
}

export interface PlanStep {
  id: string;
  operation: PlanOperation;
  promptTemplate: string;
  sourceColumnIds: string[];
  targetColumnIds: string[];
  dependsOnStepIds: string[];
}

export interface PlanWarning {
  code: string;
  message: string;
  blocking: boolean;
  suggestion: string | null;
}

export interface PlanPreflight {
  rowCount: number;
  targetCount: number;
  totalCellCalls: number;
  provider: string;
  model: string;
  costLimitUsd: number;
  spentUsd: number;
  estimatedCostUsd: number;
  budgetWarning: boolean;
}

export interface ExecutablePlan {
  version: number;
  gridId: string;
  prompt: string;
  operation: PlanOperation;
  rowStart: number;
  rowEnd: number;
  sourceColumns: PlanColumnRef[];
  targetColumns: PlanColumnRef[];
  proposedColumns: PlanColumnRef[];
  steps: PlanStep[];
  warnings: PlanWarning[];
  estimatedCalls: number;
  preflight: PlanPreflight;
}

export interface ConfirmedPlanColumn {
  column: PlanColumnRef;
  created: boolean;
}

export interface PlanRunRow {
  id: string;
  gridId: string;
  planJson: string;
  status: string;
  totalSteps: number;
  completedSteps: number;
  totalCells: number;
  completedCells: number;
  canceledCells: number;
  failedCells: number;
  errorMessage: string | null;
  startedAt: string | null;
  completedAt: string | null;
  createdAt: string;
  updatedAt: string;
}

export interface PlanRunStepRow {
  id: string;
  runId: string;
  stepIndex: number;
  targetColumnId: string | null;
  status: string;
  totalCells: number;
  completedCells: number;
  failedCells: number;
  errorMessage: string | null;
  startedAt: string | null;
  completedAt: string | null;
  createdAt: string;
  updatedAt: string;
}

export interface PlanRunDetail {
  run: PlanRunRow;
  steps: PlanRunStepRow[];
}

export async function previewGridPromptPlan(input: {
  gridId: string;
  prompt: string;
  rowStart?: number | null;
  rowEnd?: number | null;
  targetColumnId?: string | null;
  allowNewColumns?: boolean;
  useContext?: boolean;
}): Promise<ExecutablePlan> {
  return invoke("preview_grid_prompt_plan", {
    grid_id: input.gridId,
    prompt: input.prompt,
    row_start: input.rowStart ?? null,
    row_end: input.rowEnd ?? null,
    target_column_id: input.targetColumnId ?? null,
    allow_new_columns: input.allowNewColumns ?? false,
    use_context: input.useContext ?? false,
  });
}

export async function confirmPlanColumn(input: {
  gridId: string;
  name: string;
  colType?: string | null;
  dependsOn?: string[] | null;
}): Promise<ConfirmedPlanColumn> {
  return invoke("confirm_plan_column", {
    grid_id: input.gridId,
    name: input.name,
    col_type: input.colType ?? null,
    depends_on: input.dependsOn ?? null,
  });
}

export async function executeGridPromptPlan(
  plan: ExecutablePlan,
): Promise<PlanRunDetail> {
  return invoke("execute_grid_prompt_plan", { input: { plan } });
}

export async function getPlanRun(runId: string): Promise<PlanRunDetail> {
  return invoke("get_plan_run", { run_id: runId });
}

export async function listPlanRuns(
  gridId: string,
  limit?: number,
): Promise<PlanRunRow[]> {
  return invoke("list_plan_runs", { grid_id: gridId, limit: limit ?? null });
}

export async function cancelPlanRun(runId: string): Promise<void> {
  return invoke("cancel_plan_run", { input: { run_id: runId } });
}

export async function resolvePlannerJson(
  payload: string,
): Promise<unknown> {
  return invoke("resolve_planner_json", { payload });
}

export async function recordPrompt(
  grid_id: string,
  column_id: string | null,
  prompt_text: string,
): Promise<void> {
  return invoke("record_prompt", { grid_id, column_id, prompt_text });
}

export interface PromptHistoryRow {
  id: string;
  promptText: string;
  usageCount: number;
  updatedAt: string;
}

export async function listPromptHistory(
  grid_id: string,
  limit: number,
): Promise<PromptHistoryRow[]> {
  return invoke("list_prompt_history", { grid_id, limit });
}

export async function syncGraphEdges(grid_id: string): Promise<void> {
  return invoke("sync_graph_edges_cmd", { grid_id });
}

export interface GenerationStatRow {
  gridId: string;
  operations: number;
  totalCost: number;
}

export async function getGenerationStats(
  grid_id: string,
): Promise<GenerationStatRow> {
  return invoke("get_generation_stats", { grid_id });
}

export async function getEnrichmentPipelineState(
  grid_id: string,
): Promise<{
  phase: string;
  detail: string;
}> {
  return invoke("get_enrichment_pipeline_state", { grid_id });
}

export async function startEnrichmentPipeline(grid_id: string): Promise<void> {
  return invoke("start_enrichment_pipeline", { grid_id });
}

export async function pauseEnrichmentPipeline(grid_id: string): Promise<void> {
  return invoke("pause_enrichment_pipeline", { grid_id });
}

export async function resumeEnrichmentPipeline(grid_id: string): Promise<void> {
  return invoke("resume_enrichment_pipeline", { grid_id });
}

export async function stopEnrichmentPipeline(grid_id: string): Promise<void> {
  return invoke("stop_enrichment_pipeline", { grid_id });
}

export async function exportGridJson(
  grid_id: string,
  options?: GridExportOptions | null,
): Promise<string> {
  return invoke("export_grid_json", {
    grid_id,
    options: options ?? null,
  });
}

export async function exportGridXlsx(
  grid_id: string,
  path: string,
  options?: GridExportOptions | null,
): Promise<void> {
  return invoke("export_grid_xlsx", {
    grid_id,
    path,
    options: options ?? null,
  });
}

export async function searchPromptHistory(
  grid_id: string,
  query: string,
  limit: number,
): Promise<PromptHistoryRow[]> {
  return invoke("search_prompt_history", { grid_id, query, limit });
}

export async function resolveSchemaPlan(
  columns: string[],
  draft_json: string,
): Promise<unknown> {
  return invoke("resolve_schema_plan", { columns, draft_json });
}

export async function listOllamaModels(host?: string): Promise<string[]> {
  return invoke("list_ollama_models", { host });
}

export interface GenerateCellsRequest {
  gridId: string;
  columnId: string;
  rowStart: number;
  rowEnd: number;
  prompt: string;
  model?: string;
  temperature?: number;
  useContext?: boolean;
}

export async function generateCells(
  request: GenerateCellsRequest,
): Promise<number> {
  return invoke("generate_cells", { request });
}

export async function cancelGeneration(): Promise<void> {
  return invoke("cancel_generation");
}

export async function parsePromptMentions(prompt: string): Promise<string[]> {
  return invoke("parse_prompt_mentions", { prompt });
}

export interface GraphEdgeRow {
  id: string;
  fromColumnId: string;
  toColumnId: string;
  fromColumnName: string;
  toColumnName: string;
}

export async function listGraphEdges(grid_id: string): Promise<GraphEdgeRow[]> {
  return invoke("list_graph_edges", { grid_id });
}

export interface ModelCostRow {
  model: string;
  provider: string;
  operations: number;
  totalCost: number;
}

export interface CostSummary {
  gridId: string;
  operations: number;
  totalCost: number;
  budgetLimitUsd: number;
  percentUsed: number;
  budgetState: string;
  modelBreakdown: ModelCostRow[];
}

export async function getCostSummary(grid_id: string): Promise<CostSummary> {
  return invoke("get_cost_summary", { grid_id });
}

export interface GridCycleCheck {
  cyclic: boolean;
  message: string;
}

export async function checkGridDependencyCycle(
  grid_id: string,
): Promise<GridCycleCheck> {
  return invoke("check_grid_dependency_cycle", { grid_id });
}

export interface RegenerateStaleCellsInput {
  gridId: string;
  columnId: string;
  rowIndex?: number | null;
  prompt?: string | null;
  model?: string | null;
  temperature?: number | null;
  useContext?: boolean | null;
}

export async function regenerateStaleCells(
  input: RegenerateStaleCellsInput,
): Promise<number> {
  return invoke("regenerate_stale_cells", {
    input: {
      grid_id: input.gridId,
      column_id: input.columnId,
      row_index: input.rowIndex ?? null,
      prompt: input.prompt ?? null,
      model: input.model ?? null,
      temperature: input.temperature ?? null,
      use_context: input.useContext ?? null,
    },
  });
}

// ============================================================================
// HagridAgent Types and Commands
// ============================================================================

/** Tool category for agent tool calls. */
export type AgentToolKind = "planning" | "retrieval" | "cell_ops";

/** Status of a tool call execution. */
export type ToolCallStatus =
  | "queued"
  | "running"
  | "completed"
  | "failed"
  | "canceled";

/** A recorded agent tool call with input/output, timing, and summaries. */
export interface AgentToolCall {
  id: string;
  runId: string;
  toolName: string;
  toolKind: AgentToolKind;
  status: ToolCallStatus;
  inputJson: unknown;
  outputJson: unknown | null;
  errorMessage: string | null;
  durationMs: number | null;
  retryCount: number;
  inputSummary: string | null;
  outputSummary: string | null;
  startedAt: string | null;
  completedAt: string | null;
  createdAt: string;
  updatedAt: string;
}

/** Definition of a tool with JSON Schema contracts. */
export interface ToolDefinition {
  name: string;
  description: string;
  kind: AgentToolKind;
  inputSchema: unknown;
  outputSchema: unknown;
}

/** Execution summary for a tool call. */
export interface ToolExecutionSummary {
  toolCallId: string;
  toolName: string;
  toolKind: AgentToolKind;
  status: ToolCallStatus;
  durationMs: number | null;
  inputSummary: string | null;
  outputSummary: string | null;
}

/** A single cell update in a batch. */
export interface CellUpdate {
  cellId: string;
  rowIndex: number;
  columnId: string;
  value: string | null;
  status: string;
  validationStatus: string | null;
  confidence: number | null;
  tokenCount: number | null;
  costUsd: number | null;
}

/** Batch of cell updates for a single event. */
export interface CellUpdateBatch {
  gridId: string;
  runId: string;
  updates: CellUpdate[];
  batchIndex: number;
  totalBatches: number | null;
}

/** Cell task specification for a single cell generation operation. */
export interface CellTask {
  rowIndex: number;
  columnId: string;
  columnName: string;
  columnType: string;
  promptTemplate: string;
  sourceColumnIds: string[];
}

/** Schema for a cell's expected output based on column type. */
export interface CellOutputSchema {
  columnId: string;
  columnName: string;
  columnType: string;
  expectedType: string;
  validationRules: unknown | null;
}

/** Validation status for structured cell output. */
export type StructuredValidationStatus = "valid" | "coerced" | "invalid" | "error";

/** Structured output metadata for a cell. */
export interface CellStructuredOutput {
  id: string;
  cellId: string;
  runId: string | null;
  rawJson: string;
  schemaJson: string;
  validationStatus: StructuredValidationStatus;
  validationMessage: string | null;
  cleanValue: string | null;
  confidence: number | null;
  reason: string | null;
  sourcesJson: string;
  warningsJson: string;
  createdAt: string;
}

/** Cell write result with validation metadata. */
export interface CellWriteResultWithValidation {
  cellId: string;
  rowIndex: number;
  columnId: string;
  value: string | null;
  status: string;
  tokenCount: number | null;
  costUsd: number | null;
  errorMessage: string | null;
  validationStatus: StructuredValidationStatus | null;
  confidence: number | null;
}

/** Run plan produced by the HagridAgent during planning phase. */
export interface HagridRunPlan {
  runId: string;
  gridId: string;
  prompt: string;
  rowStart: number;
  rowEnd: number;
  cellTasks: CellTask[];
  outputSchemas: CellOutputSchema[];
  useContext: boolean;
  estimatedCalls: number;
  estimatedCostUsd: number;
}

/** Status of a HagridAgent run. */
export type HagridRunStatus =
  | "planning"
  | "retrieving"
  | "generating"
  | "validating"
  | "writing"
  | "completed"
  | "failed"
  | "canceled";

/** Progress snapshot of a HagridAgent run. */
export interface HagridRunProgress {
  runId: string;
  gridId: string;
  status: HagridRunStatus;
  phase: string;
  totalCells: number;
  completedCells: number;
  failedCells: number;
  canceledCells: number;
  toolCallsCount: number;
}

/** Preview result from previewHagridRun. */
export interface HagridRunPreview {
  plan: HagridRunPlan;
  warnings: string[];
  canExecute: boolean;
}

/** Result from executeHagridRun. */
export interface HagridRunResult {
  runId: string;
  gridId: string;
  status: string;
  totalCells: number;
  completedCells: number;
  failedCells: number;
  canceledCells: number;
}

/** Input for previewHagridRun. */
export interface PreviewHagridRunInput {
  gridId: string;
  prompt: string;
  rowStart?: number | null;
  rowEnd?: number | null;
  targetColumnId?: string | null;
  allowNewColumns?: boolean;
  useContext?: boolean;
}

/** Preview a HagridAgent run without executing it. */
export async function previewHagridRun(
  input: PreviewHagridRunInput,
): Promise<HagridRunPreview> {
  return invoke("preview_hagrid_run", {
    input: {
      grid_id: input.gridId,
      prompt: input.prompt,
      row_start: input.rowStart ?? null,
      row_end: input.rowEnd ?? null,
      target_column_id: input.targetColumnId ?? null,
      allow_new_columns: input.allowNewColumns ?? false,
      use_context: input.useContext ?? false,
    },
  });
}

/** Execute a HagridAgent run with the given plan. */
export async function executeHagridRun(
  plan: ExecutablePlan,
): Promise<HagridRunResult> {
  return invoke("execute_hagrid_run", { input: { plan } });
}

/** Get the HagridAgent run status. */
export async function getHagridRun(runId: string): Promise<HagridRunProgress> {
  return invoke("get_hagrid_run", { run_id: runId });
}

/** Cancel a HagridAgent run. */
export async function cancelHagridRun(runId: string): Promise<void> {
  return invoke("cancel_hagrid_run", { run_id: runId });
}

// ============================================================================
// Agent Settings Types and Commands
// ============================================================================

/** Agent settings bundle. */
export interface AgentSettings {
  agentModel: string;
  provider: string;
  structuredOutputMode: string;
  retrievalEnabledDefault: boolean;
  retrievalLimit: number;
  maxParallelCellOps: number;
  maxRetries: number;
  costLimitUsd: number;
}

/** Result from testing model connection. */
export interface ConnectionTestResult {
  success: boolean;
  provider: string;
  model: string;
  message: string;
  latencyMs: number | null;
}

/** Result from testing structured output support. */
export interface StructuredOutputTestResult {
  success: boolean;
  provider: string;
  model: string;
  message: string;
  validationStatus: string;
  rawOutput: string | null;
  parsedValue: string | null;
}

/** Get all agent settings as a bundle. */
export async function getHagridSettings(): Promise<AgentSettings> {
  return invoke("get_hagrid_settings");
}

/** Update a single agent setting. */
export async function updateHagridSetting(
  key: string,
  value: string,
): Promise<void> {
  return invoke("update_hagrid_setting", { key, value });
}

/** Test model connection. */
export async function testModelConnection(
  provider: string,
  model: string,
): Promise<ConnectionTestResult> {
  return invoke("test_model_connection", { provider, model });
}

/** Test structured output support. */
export async function testStructuredOutput(
  provider: string,
  model: string,
): Promise<StructuredOutputTestResult> {
  return invoke("test_structured_output", { provider, model });
}

/** List available models for a provider. */
export async function listAvailableModels(
  provider: string,
): Promise<string[]> {
  return invoke("list_available_models", { provider });
}
