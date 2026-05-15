//! P2–P4 bridge commands: context sources, CSV export, planner JSON, prompt history, Ollama probe, stats.

use std::time::Duration;

use libsql::params;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tauri::State;
use uuid::Uuid;

use crate::context::fetch;
use crate::error::AppError;
use crate::graph_sync;
use crate::mentions;
use crate::pipeline;
use crate::planner;
use crate::schema_resolver;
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
    let body = if input.source_type.eq_ignore_ascii_case("url") {
        let client = Client::builder()
            .timeout(Duration::from_secs(25))
            .build()
            .map_err(|e| AppError::Internal(e.to_string()))?;
        fetch::fetch_url_text(&client, input.content.trim()).await?
    } else {
        input.content
    };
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
            body,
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
        .ok_or_else(|| AppError::Config("AI router unavailable.".into()))?;
    let conn = state.db.lock().await;
    let model = crate::commands::settings::read_json_string_setting(
        &conn,
        "planner_model",
        "anthropic/claude-3.5-sonnet",
    )
    .await?;
    let provider =
        crate::commands::settings::read_json_string_setting(&conn, "provider", "openrouter")
            .await?;
    drop(conn);

    let tpl = mentions::to_double_brace_planner(&goal, &columns);
    let user = planner::planner_user_message(&columns, &goal, &tpl);
    let system = planner::planner_system_prompt();
    orch.llm
        .chat_completion(&provider, &model, system, &user, 0.2, 1024)
        .await
        .map(|(t, _, _, _)| t)
        .map_err(AppError::Internal)
}

#[tauri::command(rename_all = "snake_case")]
pub fn resolve_planner_json(payload: String) -> Result<serde_json::Value, AppError> {
    serde_json::from_str(&payload).map_err(|e| AppError::Validation(e.to_string()))
}

#[tauri::command(rename_all = "snake_case")]
pub fn resolve_schema_plan(
    columns: Vec<String>,
    draft_json: String,
) -> Result<serde_json::Value, AppError> {
    let v: Value = serde_json::from_str(&draft_json).map_err(|e| AppError::Validation(e.to_string()))?;
    let pairs: Vec<(String, String)> = columns.iter().cloned().map(|c| (c.clone(), c)).collect();
    schema_resolver::validate_plan_columns(&v, &pairs)?;
    Ok(schema_resolver::attach_resolution_meta(v))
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
        params![id, grid_id.clone(), column_id, prompt_text],
    )
    .await?;
    conn.execute(
        "DELETE FROM prompt_history WHERE id IN (
            SELECT id FROM (
              SELECT id, ROW_NUMBER() OVER (PARTITION BY grid_id ORDER BY updated_at DESC) AS rn
              FROM prompt_history WHERE grid_id = ?1
            ) AS t WHERE rn > 50
        )",
        params![grid_id.clone()],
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
    state: State<'_, AppState>,
    grid_id: String,
) -> Result<EnrichmentPipelineState, AppError> {
    let conn = state.db.lock().await;
    let (phase, detail) = pipeline::read_pipeline(&conn, &grid_id).await?;
    Ok(EnrichmentPipelineState { phase, detail })
}

#[tauri::command(rename_all = "snake_case")]
pub async fn start_enrichment_pipeline(
    state: State<'_, AppState>,
    grid_id: String,
) -> Result<(), AppError> {
    let conn = state.db.lock().await;
    pipeline::upsert_pipeline(&conn, &grid_id, "running", "Enrichment pipeline started").await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn pause_enrichment_pipeline(
    state: State<'_, AppState>,
    grid_id: String,
) -> Result<(), AppError> {
    let conn = state.db.lock().await;
    pipeline::upsert_pipeline(&conn, &grid_id, "paused", "Paused by user").await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn resume_enrichment_pipeline(
    state: State<'_, AppState>,
    grid_id: String,
) -> Result<(), AppError> {
    let conn = state.db.lock().await;
    pipeline::upsert_pipeline(&conn, &grid_id, "running", "Resumed").await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn stop_enrichment_pipeline(
    state: State<'_, AppState>,
    grid_id: String,
) -> Result<(), AppError> {
    let conn = state.db.lock().await;
    pipeline::upsert_pipeline(&conn, &grid_id, "idle", "Stopped").await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn export_grid_json(
    state: State<'_, AppState>,
    grid_id: String,
) -> Result<String, AppError> {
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

    let mut rows_json: Vec<Value> = Vec::new();
    for ri in 0..row_count {
        let mut row = serde_json::Map::new();
        for (cid, name) in &headers {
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
            row.insert(name.clone(), json!(val.unwrap_or_default()));
        }
        rows_json.push(Value::Object(row));
    }
    serde_json::to_string(&rows_json).map_err(|e| AppError::Internal(e.to_string()))
}

#[tauri::command(rename_all = "snake_case")]
pub async fn export_grid_xlsx(
    state: State<'_, AppState>,
    grid_id: String,
    path: String,
) -> Result<(), AppError> {
    use rust_xlsxwriter::Workbook;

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

    let mut wb = Workbook::new();
    let sheet = wb.add_worksheet();
    for (i, (_, name)) in headers.iter().enumerate() {
        sheet
            .write_string(0, i as u16, name)
            .map_err(|e| AppError::Io(e.to_string()))?;
    }
    for ri in 0..row_count {
        for (ci, (cid, _)) in headers.iter().enumerate() {
            let mut cr = conn
                .query(
                    "SELECT value FROM cells WHERE grid_id = ?1 AND row_index = ?2 AND column_id = ?3",
                    params![grid_id.clone(), ri, cid.clone()],
                )
                .await?;
            let val: String = if let Some(row) = cr.next().await? {
                row.get::<Option<String>>(0)?.unwrap_or_default()
            } else {
                String::new()
            };
            sheet
                .write_string((ri + 1) as u32, ci as u16, &val)
                .map_err(|e| AppError::Io(e.to_string()))?;
        }
    }
    wb.save(std::path::Path::new(&path))
        .map_err(|e| AppError::Io(format!("xlsx save: {}", e)))?;
    Ok(())
}

#[tauri::command(rename_all = "snake_case")]
pub async fn search_prompt_history(
    state: State<'_, AppState>,
    grid_id: String,
    query: String,
    limit: i64,
) -> Result<Vec<PromptHistoryRow>, AppError> {
    let conn = state.db.lock().await;
    let needle = format!("%{}%", query.replace('%', "\\%"));
    let mut rows = conn
        .query(
            "SELECT id, prompt_text, usage_count, updated_at FROM prompt_history
             WHERE grid_id = ?1 AND prompt_text LIKE ?2 ESCAPE '\\' ORDER BY updated_at DESC LIMIT ?3",
            params![grid_id, needle, limit],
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
