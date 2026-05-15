//! Single-cell LLM generation (P1-2) + shared runner for batch (P2-4).

use libsql::params;
use tauri::{AppHandle, Emitter, State};
use uuid::Uuid;

use crate::commands::types::{
    AgentConfig, AgentType, CellState, CellUpdateEvent, SingleCellGenerationRequest,
};
use crate::cell_status::CellStatus;
use crate::embeddings;
use crate::error::AppError;
use crate::graph_sync;
use crate::orchestrator::Orchestrator;
use crate::state::AppState;
use crate::status::can_transition;

#[tauri::command(rename_all = "snake_case")]
pub async fn generate_single_cell(
    state: State<'_, AppState>,
    app: AppHandle,
    request: SingleCellGenerationRequest,
) -> Result<CellState, AppError> {
    let orch = state
        .orchestrator
        .as_ref()
        .ok_or_else(|| AppError::Config("AI router unavailable.".into()))?;
    run_single_cell_generation(orch.as_ref(), &state, &app, request).await
}

/// Shared by single-cell command and [`super::batch_cells::generate_cells`].
pub(crate) async fn run_single_cell_generation(
    orch: &Orchestrator,
    state: &AppState,
    app: &AppHandle,
    request: SingleCellGenerationRequest,
) -> Result<CellState, AppError> {
    if request.prompt.trim().is_empty() {
        return Err(AppError::Validation("Prompt cannot be empty".into()));
    }

    let gid = request.grid_id.clone();
    let cid = request.column_id.clone();

    let db_lock = state.db.lock().await;

    let grid_exists = db_lock
        .query("SELECT 1 FROM grids WHERE id = ?1", params![gid.clone()])
        .await?
        .next()
        .await?
        .is_some();

    if !grid_exists {
        return Err(AppError::NotFound {
            entity: "grid".into(),
            id: gid,
        });
    }

    graph_sync::sync_graph_edges(&db_lock, &gid).await?;
    graph_sync::ensure_grid_acyclic(&db_lock, &gid).await?;
    let mut col_rows = db_lock
        .query(
            "SELECT id, col_type, generation_prompt FROM columns \
             WHERE id = ?1 AND grid_id = ?2",
            params![cid.clone(), gid.clone()],
        )
        .await?;

    let col_row = col_rows.next().await?.ok_or_else(|| AppError::NotFound {
        entity: "column".into(),
        id: cid.clone(),
    })?;

    let column_type: String = col_row.get(1)?;

    let mut existing = db_lock
        .query(
            "SELECT id, value, status FROM cells \
             WHERE grid_id = ?1 AND row_index = ?2 AND column_id = ?3",
            params![gid.clone(), request.row_index, cid.clone()],
        )
        .await?;

    let (cell_id, previous_value, status_str) =
        if let Some(row) = existing.next().await? {
            (
                row.get::<String>(0)?,
                row.get::<Option<String>>(1)?,
                row.get::<String>(2)?,
            )
        } else {
            let new_id = Uuid::new_v4().to_string();
            db_lock
                .execute(
                    "INSERT INTO cells (id, grid_id, row_index, column_id, status, \
                     created_at, updated_at) \
                     VALUES (?1, ?2, ?3, ?4, 'empty', datetime('now'), datetime('now'))",
                    params![
                        new_id.clone(),
                        gid.clone(),
                        request.row_index,
                        cid.clone()
                    ],
                )
                .await?;
            (new_id, None, "empty".to_string())
        };

    let from_status =
        CellStatus::from_db_str(&status_str).unwrap_or(CellStatus::Empty);

    let to_gen = CellStatus::Generating;
    can_transition(&from_status, &to_gen).map_err(|e| {
        AppError::Validation(format!("Invalid status transition: {e}"))
    })?;

    let cost_limit: f64 = {
        let v = crate::commands::settings::read_setting_display(&db_lock, "cost_limit_usd")
            .await?;
        v.and_then(|s| s.parse().ok()).unwrap_or(10.0)
    };
    let mut rows_cost = db_lock
        .query(
            "SELECT COALESCE(SUM(cost_usd), 0.0) FROM generation_log WHERE grid_id = ?1",
            params![gid.clone()],
        )
        .await?;
    let spent: f64 = if let Some(r) = rows_cost.next().await? {
        r.get(0)?
    } else {
        0.0
    };
    if spent >= cost_limit {
        return Err(AppError::Validation(format!(
            "Cost limit {:.2} USD reached (spent {:.2}). Raise cost_limit_usd in Settings.",
            cost_limit, spent
        )));
    }

    db_lock
        .execute(
            "UPDATE cells SET status = 'generating', updated_at = datetime('now') WHERE id = ?1",
            params![cell_id.clone()],
        )
        .await?;
    drop(db_lock);

    let _ = app.emit(
        "hagrid:cell-updated",
        CellUpdateEvent {
            grid_id: gid.clone(),
            row_index: request.row_index,
            column_id: cid.clone(),
            value: None,
            status: "generating".into(),
            token_cost: None,
            error: None,
        },
    );

    let temperature = request.temperature.unwrap_or(0.7);
    let use_context = request.use_context.unwrap_or(false);

    let conn = state.db.lock().await;
    let llm_provider =
        crate::commands::settings::read_json_string_setting(&conn, "provider", "openrouter")
            .await?;
    drop(conn);

    let model = if let Some(ref m) = request.model {
        m.clone()
    } else {
        let conn = state.db.lock().await;
        crate::commands::settings::read_json_string_setting(
            &conn,
            "default_model",
            "openai/gpt-4o-mini",
        )
        .await?
    };

    let mut agent_config = AgentConfig {
        agent_type: if previous_value.is_some() {
            AgentType::SingleCellTransform
        } else {
            AgentType::SingleCellGenerate
        },
        model,
        temperature,
        max_tokens: Some(2048),
        use_context,
        column_type: Some(column_type.clone()),
        llm_provider,
        rag_snippet: None,
    };

    let db_lock = state.db.lock().await;
    let mut context_rows = db_lock
        .query(
            "SELECT c.id, c.name, cel.value \
             FROM columns c \
             LEFT JOIN cells cel ON cel.column_id = c.id \
                 AND cel.grid_id = c.grid_id \
                 AND cel.row_index = ?1 \
             WHERE c.grid_id = ?2 \
             ORDER BY c.display_order",
            params![request.row_index, gid.clone()],
        )
        .await?;

    let mut pairs: Vec<(String, String)> = Vec::new();
    let mut row_context = Vec::new();
    while let Some(crow) = context_rows.next().await? {
        let col_id: String = crow.get(0)?;
        let col_name: String = crow.get(1)?;
        let col_val: Option<String> = crow.get(2)?;
        let v = col_val.unwrap_or_default();
        pairs.push((col_name.clone(), v.clone()));
        if col_id != cid && !v.is_empty() {
            row_context.push(format!("{}: {}", col_name, v));
        }
    }
    drop(db_lock);

    let prompt_for_llm =
        crate::mentions::interpolate_row_mentions(&request.prompt, &pairs);

    let rag_snippet = if use_context {
        let conn = state.db.lock().await;
        let mut pr = conn
            .query(
                "SELECT project_id FROM grids WHERE id = ?1",
                params![gid.clone()],
            )
            .await?;
        let pid: Option<String> = if let Some(r) = pr.next().await? {
            Some(r.get(0)?)
        } else {
            None
        };
        let snippets = if let Some(ref p) = pid {
            crate::context::retrieve::retrieve_chunks(&conn, p, &prompt_for_llm, 5).await?
        } else {
            vec![]
        };
        if !snippets.is_empty() {
            Some(crate::context::retrieve::build_rag_snippet(&snippets))
        } else if let Some(ref p) = pid {
            let digest = embeddings::project_context_digest(&conn, p).await?;
            if digest.trim().is_empty() {
                None
            } else {
                Some(digest)
            }
        } else {
            None
        }
    } else {
        None
    };

    agent_config.rag_snippet = rag_snippet;

    let result = orch
        .generate_single(&prompt_for_llm, &agent_config, &row_context)
        .await;
    let now = chrono::Utc::now().to_rfc3339();

    match result {
        Ok((value, token_count, cost_usd, model_used)) => {
            let db = state.db.lock().await;
            db.execute(
                "UPDATE cells SET \
                    value = ?1, status = 'ai_done', source = 'ai', \
                    prompt_used = ?2, model_used = ?3, \
                    token_count = ?4, cost_usd = ?5, \
                    generated_at = ?6, updated_at = datetime('now'), error_message = NULL \
                 WHERE id = ?7",
                    params![
                        value.clone(),
                        request.prompt.clone(),
                        model_used.clone(),
                        token_count,
                        cost_usd,
                        now,
                        cell_id.clone(),
                    ],
            )
            .await?;

            let history_id = Uuid::new_v4().to_string();
            db.execute(
                "INSERT INTO cell_history (id, cell_id, previous_value, new_value, source, created_at) \
                 VALUES (?1, ?2, ?3, ?4, 'ai', datetime('now'))",
                params![
                    history_id,
                    cell_id.clone(),
                    previous_value,
                    value.clone()
                ],
            )
            .await?;

            let log_id = Uuid::new_v4().to_string();
            db.execute(
                "INSERT INTO generation_log (id, grid_id, operation, prompt_used, model_used, \
                     provider, rows_affected, cells_affected, tokens_total, cost_usd, status, metadata, created_at) \
                     VALUES (?1, ?2, 'single_cell', ?3, ?4, ?5, 1, 1, ?6, ?7, 'success', '{}', datetime('now'))",
                params![
                    log_id,
                    gid.clone(),
                    request.prompt.clone(),
                    model_used.clone(),
                    agent_config.llm_provider.clone(),
                    token_count,
                    cost_usd,
                ],
            )
            .await?;

            crate::graph_sync::mark_dependents_stale(&db, &gid, request.row_index, &cid).await?;

            let _ = app.emit(
                "hagrid:cell-updated",
                CellUpdateEvent {
                    grid_id: gid.clone(),
                    row_index: request.row_index,
                    column_id: cid.clone(),
                    value: Some(value),
                    status: "ai_done".into(),
                    token_cost: cost_usd,
                    error: None,
                },
            );

            Ok(fetch_cell_state(&db, &cell_id).await?)
        }
        Err(err_msg) => {
            let db = state.db.lock().await;
            db.execute(
                "UPDATE cells SET \
                    status = 'error', error_message = ?1, \
                    updated_at = datetime('now') \
                 WHERE id = ?2",
                params![err_msg.clone(), cell_id.clone()],
            )
            .await?;

            let _ = app.emit(
                "hagrid:cell-updated",
                CellUpdateEvent {
                    grid_id: gid.clone(),
                    row_index: request.row_index,
                    column_id: cid.clone(),
                    value: None,
                    status: "error".into(),
                    token_cost: None,
                    error: Some(err_msg.clone()),
                },
            );

            Err(AppError::Internal(format!(
                "Single cell generation failed: {}",
                err_msg
            )))
        }
    }
}

async fn fetch_cell_state(conn: &libsql::Connection, cell_id: &str) -> Result<CellState, AppError> {
    let mut rows = conn
        .query(
            "SELECT id, grid_id, row_index, column_id, value, status,
                    source, prompt_used, model_used, token_count, cost_usd,
                    error_message, parent_cell_ids, checksum, generated_at,
                    created_at, updated_at
             FROM cells WHERE id = ?1",
            params![cell_id.to_string()],
        )
        .await?;
    let row = rows
        .next()
        .await?
        .ok_or_else(|| AppError::NotFound {
            entity: "cell".into(),
            id: cell_id.to_string(),
        })?;
    let parent_cell_ids_str: String = row.get(12)?;
    let parent_cell_ids: Vec<String> =
        serde_json::from_str(&parent_cell_ids_str).unwrap_or_default();
    Ok(CellState {
        id: row.get(0)?,
        grid_id: row.get(1)?,
        row_index: row.get(2)?,
        column_id: row.get(3)?,
        value: row.get(4)?,
        status: row.get(5)?,
        source: row.get(6)?,
        prompt_used: row.get(7)?,
        model_used: row.get(8)?,
        token_count: row.get(9)?,
        cost_usd: row.get(10)?,
        error_message: row.get(11)?,
        parent_cell_ids,
        checksum: row.get(13)?,
        generated_at: row.get(14)?,
        created_at: row.get(15)?,
        updated_at: row.get(16)?,
    })
}
