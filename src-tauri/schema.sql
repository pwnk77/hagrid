-- hagrid Database Schema — 8 tables (libSQL). $EMBEDDING_DIM replaced at runtime.

CREATE TABLE IF NOT EXISTS projects (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    description TEXT DEFAULT '',
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    updated_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS grids (
    id TEXT PRIMARY KEY,
    project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    prompt_template TEXT DEFAULT NULL,
    row_count INTEGER NOT NULL DEFAULT 0,
    column_count INTEGER NOT NULL DEFAULT 0,
    status TEXT NOT NULL DEFAULT 'active',
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    updated_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS columns (
    id TEXT PRIMARY KEY,
    grid_id TEXT NOT NULL REFERENCES grids(id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    col_type TEXT NOT NULL DEFAULT 'string',
    generation_prompt TEXT DEFAULT NULL,
    depends_on TEXT DEFAULT '[]',
    display_order INTEGER NOT NULL DEFAULT 0,
    width INTEGER DEFAULT NULL,
    visible INTEGER NOT NULL DEFAULT 1,
    frozen INTEGER NOT NULL DEFAULT 0,
    validation_rules TEXT DEFAULT '{}',
    sortable INTEGER NOT NULL DEFAULT 1,
    filterable INTEGER NOT NULL DEFAULT 1,
    editable INTEGER NOT NULL DEFAULT 1,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    updated_at TEXT NOT NULL DEFAULT (datetime('now')),
    FOREIGN KEY (grid_id) REFERENCES grids(id) ON DELETE CASCADE,
    UNIQUE(grid_id, name)
);

CREATE TABLE IF NOT EXISTS cells (
    id TEXT PRIMARY KEY,
    grid_id TEXT NOT NULL REFERENCES grids(id) ON DELETE CASCADE,
    row_index INTEGER NOT NULL,
    column_id TEXT NOT NULL REFERENCES columns(id) ON DELETE CASCADE,
    value TEXT DEFAULT NULL,
    status TEXT NOT NULL DEFAULT 'empty',
    source TEXT DEFAULT NULL,
    prompt_used TEXT DEFAULT NULL,
    model_used TEXT DEFAULT NULL,
    token_count INTEGER DEFAULT NULL,
    cost_usd REAL DEFAULT NULL,
    error_message TEXT DEFAULT NULL,
    parent_cell_ids TEXT DEFAULT '[]',
    checksum TEXT DEFAULT NULL,
    generated_at TEXT DEFAULT NULL,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    updated_at TEXT NOT NULL DEFAULT (datetime('now')),
    FOREIGN KEY (grid_id) REFERENCES grids(id) ON DELETE CASCADE,
    FOREIGN KEY (column_id) REFERENCES columns(id) ON DELETE CASCADE,
    UNIQUE(grid_id, row_index, column_id)
);

CREATE INDEX IF NOT EXISTS idx_cells_grid_row ON cells(grid_id, row_index);
CREATE INDEX IF NOT EXISTS idx_cells_grid_column ON cells(grid_id, column_id);
CREATE INDEX IF NOT EXISTS idx_cells_status ON cells(grid_id, status);

CREATE VIRTUAL TABLE IF NOT EXISTS cells_fts USING fts5(
    value,
    content='cells',
    content_rowid='rowid'
);

CREATE TRIGGER IF NOT EXISTS cells_fts_insert AFTER INSERT ON cells BEGIN
    INSERT INTO cells_fts(rowid, value) VALUES (new.rowid, new.value);
END;

CREATE TRIGGER IF NOT EXISTS cells_fts_delete AFTER DELETE ON cells BEGIN
    INSERT INTO cells_fts(cells_fts, rowid, value) VALUES ('delete', old.rowid, old.value);
END;

CREATE TRIGGER IF NOT EXISTS cells_fts_update AFTER UPDATE ON cells BEGIN
    INSERT INTO cells_fts(cells_fts, rowid, value) VALUES ('delete', old.rowid, old.value);
    INSERT INTO cells_fts(rowid, value) VALUES (new.rowid, new.value);
END;

CREATE TABLE IF NOT EXISTS context_sources (
    id TEXT PRIMARY KEY,
    project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    source_type TEXT NOT NULL,
    content TEXT NOT NULL,
    embedding F32_BLOB($EMBEDDING_DIM) DEFAULT NULL,
    metadata TEXT DEFAULT '{}',
    token_count INTEGER DEFAULT NULL,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    FOREIGN KEY (project_id) REFERENCES projects(id) ON DELETE CASCADE
);

CREATE TABLE IF NOT EXISTS context_chunks (
    id TEXT PRIMARY KEY,
    source_id TEXT NOT NULL REFERENCES context_sources(id) ON DELETE CASCADE,
    project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    chunk_index INTEGER NOT NULL,
    text TEXT NOT NULL,
    embedding_json TEXT DEFAULT NULL,
    token_count INTEGER NOT NULL DEFAULT 0,
    start_pos INTEGER NOT NULL DEFAULT 0,
    end_pos INTEGER NOT NULL DEFAULT 0,
    metadata TEXT NOT NULL DEFAULT '{}',
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    UNIQUE(source_id, chunk_index)
);

CREATE INDEX IF NOT EXISTS idx_context_chunks_project ON context_chunks(project_id, source_id, chunk_index);
CREATE INDEX IF NOT EXISTS idx_context_chunks_source ON context_chunks(source_id, chunk_index);

CREATE TABLE IF NOT EXISTS embedding_jobs (
    id TEXT PRIMARY KEY,
    source_id TEXT NOT NULL REFERENCES context_sources(id) ON DELETE CASCADE,
    project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    status TEXT NOT NULL DEFAULT 'queued',
    total_chunks INTEGER NOT NULL DEFAULT 0,
    processed_chunks INTEGER NOT NULL DEFAULT 0,
    error_message TEXT DEFAULT NULL,
    retrieval_mode TEXT NOT NULL DEFAULT 'fallback',
    started_at TEXT DEFAULT NULL,
    completed_at TEXT DEFAULT NULL,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    updated_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE INDEX IF NOT EXISTS idx_embedding_jobs_project ON embedding_jobs(project_id, updated_at DESC);
CREATE INDEX IF NOT EXISTS idx_embedding_jobs_source ON embedding_jobs(source_id, updated_at DESC);

CREATE TABLE IF NOT EXISTS generation_log (
    id TEXT PRIMARY KEY,
    grid_id TEXT NOT NULL REFERENCES grids(id) ON DELETE CASCADE,
    operation TEXT NOT NULL,
    prompt_used TEXT NOT NULL,
    model_used TEXT NOT NULL,
    provider TEXT DEFAULT NULL,
    rows_affected INTEGER NOT NULL DEFAULT 0,
    cells_affected INTEGER NOT NULL DEFAULT 0,
    tokens_prompt INTEGER DEFAULT NULL,
    tokens_completion INTEGER DEFAULT NULL,
    tokens_total INTEGER DEFAULT NULL,
    cost_usd REAL DEFAULT NULL,
    duration_ms INTEGER DEFAULT NULL,
    status TEXT NOT NULL DEFAULT 'success',
    error_message TEXT DEFAULT NULL,
    metadata TEXT DEFAULT '{}',
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    FOREIGN KEY (grid_id) REFERENCES grids(id) ON DELETE CASCADE
);

CREATE TABLE IF NOT EXISTS cell_history (
    id TEXT PRIMARY KEY,
    cell_id TEXT NOT NULL REFERENCES cells(id) ON DELETE CASCADE,
    previous_value TEXT,
    new_value TEXT,
    source TEXT NOT NULL,
    generation_log_id TEXT REFERENCES generation_log(id) ON DELETE SET NULL,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    FOREIGN KEY (cell_id) REFERENCES cells(id) ON DELETE CASCADE
);

CREATE TABLE IF NOT EXISTS settings (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL,
    scope TEXT NOT NULL DEFAULT 'global',
    scope_id TEXT DEFAULT NULL,
    updated_at TEXT NOT NULL DEFAULT (datetime('now'))
);

INSERT OR IGNORE INTO settings (key, value, scope) VALUES
    -- Legacy keys (preserved for compatibility)
    ('default_model', '"openai/gpt-4o-mini"', 'global'),
    ('planner_model', '"anthropic/claude-sonnet-4"', 'global'),
    ('batch_executor_model', '"qwen3:4b"', 'global'),
    ('concurrent_workers', '4', 'global'),
    ('batch_size', '10', 'global'),
    ('max_retries', '3', 'global'),
    ('cost_limit_usd', '10.0', 'global'),
    ('stream_cells', 'true', 'global'),
    ('provider', '"openrouter"', 'global'),
    ('embedding_dim', '768', 'global'),
    -- New agent-centric keys (Manual 3: Core Run Settings UX)
    ('agent_model', '"openai/gpt-4o-mini"', 'global'),
    ('structured_output_mode', '"auto"', 'global'),
    ('retrieval_enabled_default', 'true', 'global'),
    ('retrieval_limit', '8', 'global'),
    ('max_parallel_cell_ops', '4', 'global');

CREATE TABLE IF NOT EXISTS graph_edges (
    id TEXT PRIMARY KEY,
    grid_id TEXT NOT NULL REFERENCES grids(id) ON DELETE CASCADE,
    from_column_id TEXT NOT NULL REFERENCES columns(id) ON DELETE CASCADE,
    to_column_id TEXT NOT NULL REFERENCES columns(id) ON DELETE CASCADE,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    UNIQUE(grid_id, from_column_id, to_column_id)
);

CREATE INDEX IF NOT EXISTS idx_graph_edges_grid ON graph_edges(grid_id);

CREATE TABLE IF NOT EXISTS prompt_history (
    id TEXT PRIMARY KEY,
    grid_id TEXT NOT NULL REFERENCES grids(id) ON DELETE CASCADE,
    column_id TEXT,
    prompt_text TEXT NOT NULL,
    usage_count INTEGER NOT NULL DEFAULT 1,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    updated_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE INDEX IF NOT EXISTS idx_prompt_history_grid ON prompt_history(grid_id);
CREATE INDEX IF NOT EXISTS idx_prompt_history_ts ON prompt_history(grid_id, updated_at DESC);

CREATE TABLE IF NOT EXISTS pipeline_state (
    grid_id TEXT PRIMARY KEY REFERENCES grids(id) ON DELETE CASCADE,
    phase TEXT NOT NULL DEFAULT 'idle',
    detail TEXT NOT NULL DEFAULT '',
    checkpoint_json TEXT NOT NULL DEFAULT '{}',
    updated_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS plan_runs (
    id TEXT PRIMARY KEY,
    grid_id TEXT NOT NULL REFERENCES grids(id) ON DELETE CASCADE,
    plan_json TEXT NOT NULL,
    status TEXT NOT NULL DEFAULT 'queued',
    total_steps INTEGER NOT NULL DEFAULT 0,
    completed_steps INTEGER NOT NULL DEFAULT 0,
    total_cells INTEGER NOT NULL DEFAULT 0,
    completed_cells INTEGER NOT NULL DEFAULT 0,
    canceled_cells INTEGER NOT NULL DEFAULT 0,
    failed_cells INTEGER NOT NULL DEFAULT 0,
    error_message TEXT DEFAULT NULL,
    started_at TEXT DEFAULT NULL,
    completed_at TEXT DEFAULT NULL,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    updated_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE INDEX IF NOT EXISTS idx_plan_runs_grid ON plan_runs(grid_id, created_at DESC);
CREATE INDEX IF NOT EXISTS idx_plan_runs_status ON plan_runs(status, updated_at DESC);

CREATE TABLE IF NOT EXISTS plan_run_steps (
    id TEXT PRIMARY KEY,
    run_id TEXT NOT NULL REFERENCES plan_runs(id) ON DELETE CASCADE,
    step_index INTEGER NOT NULL,
    target_column_id TEXT DEFAULT NULL REFERENCES columns(id) ON DELETE SET NULL,
    status TEXT NOT NULL DEFAULT 'queued',
    total_cells INTEGER NOT NULL DEFAULT 0,
    completed_cells INTEGER NOT NULL DEFAULT 0,
    failed_cells INTEGER NOT NULL DEFAULT 0,
    error_message TEXT DEFAULT NULL,
    started_at TEXT DEFAULT NULL,
    completed_at TEXT DEFAULT NULL,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    updated_at TEXT NOT NULL DEFAULT (datetime('now')),
    UNIQUE(run_id, step_index)
);

CREATE INDEX IF NOT EXISTS idx_plan_run_steps_run ON plan_run_steps(run_id, step_index);
CREATE INDEX IF NOT EXISTS idx_plan_run_steps_status ON plan_run_steps(status, updated_at DESC);

CREATE TABLE IF NOT EXISTS agent_tool_calls (
    id TEXT PRIMARY KEY,
    run_id TEXT NOT NULL REFERENCES plan_runs(id) ON DELETE CASCADE,
    tool_name TEXT NOT NULL,
    tool_kind TEXT NOT NULL,
    status TEXT NOT NULL DEFAULT 'queued',
    input_json TEXT NOT NULL DEFAULT '{}',
    output_json TEXT DEFAULT NULL,
    error_message TEXT DEFAULT NULL,
    duration_ms INTEGER DEFAULT NULL,
    retry_count INTEGER NOT NULL DEFAULT 0,
    input_summary TEXT DEFAULT NULL,
    output_summary TEXT DEFAULT NULL,
    started_at TEXT DEFAULT NULL,
    completed_at TEXT DEFAULT NULL,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    updated_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE INDEX IF NOT EXISTS idx_agent_tool_calls_run ON agent_tool_calls(run_id, created_at);
CREATE INDEX IF NOT EXISTS idx_agent_tool_calls_status ON agent_tool_calls(status, updated_at DESC);

CREATE TABLE IF NOT EXISTS cell_structured_outputs (
    id TEXT PRIMARY KEY,
    cell_id TEXT NOT NULL REFERENCES cells(id) ON DELETE CASCADE,
    run_id TEXT REFERENCES plan_runs(id) ON DELETE SET NULL,
    raw_json TEXT NOT NULL,
    schema_json TEXT NOT NULL,
    validation_status TEXT NOT NULL,
    validation_message TEXT DEFAULT NULL,
    clean_value TEXT DEFAULT NULL,
    confidence REAL DEFAULT NULL,
    reason TEXT DEFAULT NULL,
    sources_json TEXT DEFAULT '[]',
    warnings_json TEXT DEFAULT '[]',
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE INDEX IF NOT EXISTS idx_cell_structured_outputs_cell ON cell_structured_outputs(cell_id, created_at DESC);
CREATE INDEX IF NOT EXISTS idx_cell_structured_outputs_run ON cell_structured_outputs(run_id, created_at DESC);
CREATE INDEX IF NOT EXISTS idx_cell_structured_outputs_status ON cell_structured_outputs(validation_status);
