//! P2–P4 bridge commands: context sources, CSV export, planner JSON, prompt history, Ollama probe, stats.

use libsql::params;
use serde::{Deserialize, Serialize};
use tauri::State;
use uuid::Uuid;

use crate::error::AppError;
use crate::graph_sync;
use crate::state::AppState;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AddContextSourceInput {
    pub project_id: String,
    pub name: String,
    pub source_type: String,
    pub content: String,
}

#[tauri::command(rename_all = "snake_case")]
pub async fn add_context_source(
    state: State<'_, AppState>,
    input: AddContextSourceInput,
) -> Result<String, AppError> {
    let id = Uuid::new_v4().to_string();
    let conn = state.db.lock().await;
    let meta = serde_json::json!({}).to_string();
    conn.execute(
        "INSERT INTO context_sources (id, project_id, name, source_type, content, metadata, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, datetime('now'))",
        params![
            id.clone(),
            input.project_id,
            input.name,
            input.source_type,
            input.content,
            meta
        ],
    )
    .await?;
    Ok(id)
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ContextSourceRow {
    pub id: String,
    pub project_id: String,
    pub name: String,
    pub source_type: String,
    pub preview: String,
    pub created_at: String,
}

#[tauri::command(rename_all = "snake_case")]
pub async fn list_context_sources(
    state: State<'_, AppState>,
    project_id: String,
) -> Result<Vec<ContextSourceRow>, AppError> {
    let conn = state.db.lock().await;
    let mut rows = conn
        .query(
            "SELECT id, project_id, name, source_type, substr(content,1,120), created_at
             FROM context_sources WHERE project_id = ?1 ORDER BY created_at DESC",
            params![project_id],
        )
        .await?;
    let mut out = Vec::new();
    while let Some(r) = rows.next().await? {
        out.push(ContextSourceRow {
            id: r.get(0)?,
            project_id: r.get(1)?,
            name: r.get(2)?,
            source_type: r.get(3)?,
            preview: r.get(4)?,
            created_at: r.get(5)?,
        });
    }
    Ok(out)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn remove_context_source(
    state: State<'_, AppState>,
    source_id: String,
) -> Result<(), AppError> {
    let conn = state.db.lock().await;
    conn.execute(
        "DELETE FROM context_sources WHERE id = ?1",
        params![source_id],
    )
    .await?;
    Ok(())
}

#[tauri::command(rename_all = "snake_case")]
pub async fn search_context(
    state: State<'_, AppState>,
    project_id: String,
    query: String,
) -> Result<Vec<ContextSourceRow>, AppError> {
    let conn = state.db.lock().await;
    let needle = format!("%{}%", query.replace('%', "\\%"));
    let mut rows = conn
        .query(
            "SELECT id, project_id, name, source_type, substr(content,1,120), created_at
             FROM context_sources WHERE project_id = ?1 AND content LIKE ?2 ESCAPE '\\' LIMIT 50",
            params![project_id, needle],
        )
        .await?;
    let mut out = Vec::new();
    while let Some(r) = rows.next().await? {
        out.push(ContextSourceRow {
            id: r.get(0)?,
            project_id: r.get(1)?,
            name: r.get(2)?,
            source_type: r.get(3)?,
            preview: r.get(4)?,
            created_at: r.get(5)?,
        });
    }
    Ok(out)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn export_grid_csv(state: State<'_, AppState>, grid_id: String) -> Result<String, AppError> {
    let conn = state.db.lock().await;
    let mut cols = conn
        .query(
            "SELECT id, name FROM columns WHERE grid_id = ?1 ORDER BY display_order",
            params![grid_id.clone()],
        )
        .await?;
    let mut headers: Vec<(String, String)> = Vec::new();
    while let Some(r) = cols.next().await? {
        headers.push((r.get(0)?, r.get(1)?));
    }
    let row_count: i64 = conn
        .query(
            "SELECT row_count FROM grids WHERE id = ?1",
            params![grid_id.clone()],
        )
        .await?
        .next()
        .await?
        .ok_or_else(|| AppError::NotFound {
            entity: "grid".into(),
            id: grid_id.clone(),
        })?
        .get(0)?;

    let mut csv = String::new();
    csv.push_str(&headers.iter().map(|(_, n)| escape_csv(n)).collect::<Vec<_>>().join(","));
    csv.push('\n');

    for ri in 0..row_count {
        let mut line: Vec<String> = Vec::new();
        for (cid, _) in &headers {
            let mut cr = conn
                .query(
                    "SELECT value FROM cells WHERE grid_id = ?1 AND row_index = ?2 AND column_id = ?3",
                    params![grid_id.clone(), ri, cid.clone()],
                )
                .await?;
            let val: Option<String> = if let Some(row) = cr.next().await? {
                row.get(0)?
            } else {
                None
            };
            line.push(escape_csv(&val.unwrap_or_default()));
        }
        csv.push_str(&line.join(","));
        csv.push('\n');
    }
    Ok(csv)
}

fn escape_csv(s: &str) -> String {
    if s.contains(',') || s.contains('"') || s.contains('\n') {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

#[tauri::command(rename_all = "snake_case")]
pub async fn run_planner_draft(
    state: State<'_, AppState>,
    columns: Vec<String>,
    goal: String,
) -> Result<String, AppError> {
    let orch = state
        .orchestrator
        .as_ref()
        .ok_or_else(|| AppError::Config("OPENROUTER_API_KEY not set.".into()))?;
    let conn = state.db.lock().await;
    let model = crate::commands::settings::read_json_string_setting(
        &conn,
        "planner_model",
        "anthropic/claude-3.5-sonnet",
    )
    .await?;
    drop(conn);

    let cols = columns.join(", ");
    let system = "You are PlannerAgent. Reply with ONLY compact JSON: {\"summary\":string,\"steps\":[string]}";
    let user = format!("Columns: [{}]. User goal: {}", cols, goal);
    orch.llm
        .chat_completion(&model, system, &user, 0.2, 1024)
        .await
        .map(|(t, _, _, _)| t)
        .map_err(AppError::Internal)
}

#[tauri::command(rename_all = "snake_case")]
pub fn resolve_planner_json(payload: String) -> Result<serde_json::Value, AppError> {
    serde_json::from_str(&payload).map_err(|e| AppError::Validation(e.to_string()))
}

#[tauri::command(rename_all = "snake_case")]
pub async fn record_prompt(
    state: State<'_, AppState>,
    grid_id: String,
    column_id: Option<String>,
    prompt_text: String,
) -> Result<(), AppError> {
    let conn = state.db.lock().await;
    let id = Uuid::new_v4().to_string();
    conn.execute(
        "INSERT INTO prompt_history (id, grid_id, column_id, prompt_text, usage_count, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, 1, datetime('now'), datetime('now'))",
        params![id, grid_id, column_id, prompt_text],
    )
    .await?;
    Ok(())
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PromptHistoryRow {
    pub id: String,
    pub prompt_text: String,
    pub usage_count: i64,
    pub updated_at: String,
}

#[tauri::command(rename_all = "snake_case")]
pub async fn list_prompt_history(
    state: State<'_, AppState>,
    grid_id: String,
    limit: i64,
) -> Result<Vec<PromptHistoryRow>, AppError> {
    let conn = state.db.lock().await;
    let mut rows = conn
        .query(
            "SELECT id, prompt_text, usage_count, updated_at FROM prompt_history
             WHERE grid_id = ?1 ORDER BY updated_at DESC LIMIT ?2",
            params![grid_id, limit],
        )
        .await?;
    let mut out = Vec::new();
    while let Some(r) = rows.next().await? {
        out.push(PromptHistoryRow {
            id: r.get(0)?,
            prompt_text: r.get(1)?,
            usage_count: r.get(2)?,
            updated_at: r.get(3)?,
        });
    }
    Ok(out)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn sync_graph_edges_cmd(
    state: State<'_, AppState>,
    grid_id: String,
) -> Result<(), AppError> {
    let conn = state.db.lock().await;
    graph_sync::sync_graph_edges(&conn, &grid_id).await
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GenerationStatRow {
    pub grid_id: String,
    pub operations: i64,
    pub total_cost: f64,
}

#[tauri::command(rename_all = "snake_case")]
pub async fn get_generation_stats(
    state: State<'_, AppState>,
    grid_id: String,
) -> Result<GenerationStatRow, AppError> {
    let conn = state.db.lock().await;
    let mut rows = conn
        .query(
            "SELECT COUNT(*), COALESCE(SUM(cost_usd), 0.0) FROM generation_log WHERE grid_id = ?1",
            params![grid_id.clone()],
        )
        .await?;
    let row = rows
        .next()
        .await?
        .ok_or_else(|| AppError::Internal("stats query failed".into()))?;
    Ok(GenerationStatRow {
        grid_id,
        operations: row.get(0)?,
        total_cost: row.get(1)?,
    })
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EnrichmentPipelineState {
    pub phase: String,
    pub detail: String,
}

#[tauri::command(rename_all = "snake_case")]
pub async fn get_enrichment_pipeline_state(
    _state: State<'_, AppState>,
) -> Result<EnrichmentPipelineState, AppError> {
    Ok(EnrichmentPipelineState {
        phase: "idle".into(),
        detail: "Full P3-3 orchestrator not started.".into(),
    })
}

#[derive(Debug, Deserialize)]
pub struct OllamaTagsResponse {
    pub models: Vec<OllamaModel>,
}

#[derive(Debug, Deserialize)]
pub struct OllamaModel {
    pub name: String,
}

#[tauri::command(rename_all = "snake_case")]
pub async fn list_ollama_models(host: Option<String>) -> Result<Vec<String>, AppError> {
    let base = host.unwrap_or_else(|| "http://127.0.0.1:11434".into());
    let url = format!("{}/api/tags", base.trim_end_matches('/'));
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(4))
        .build()
        .map_err(|e| AppError::Internal(e.to_string()))?;
    let res = client.get(&url).send().await;
    let Ok(res) = res else {
        return Ok(vec![]);
    };
    let Ok(parsed) = res.json::<OllamaTagsResponse>().await else {
        return Ok(vec![]);
    };
    Ok(parsed.models.into_iter().map(|m| m.name).collect())
}
