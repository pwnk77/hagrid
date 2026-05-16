//! Settings IPC commands with agent-centric fallback helpers.

#![allow(dead_code)]

use libsql::params;
use serde::{Deserialize, Serialize};
use tauri::State;

use crate::state::AppState;
use crate::error::AppError;

/// Structured output mode for cell generation.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum StructuredOutputMode {
    Native,
    ToolCall,
    PromptJson,
    Auto,
}

impl Default for StructuredOutputMode {
    fn default() -> Self {
        Self::Auto
    }
}

impl std::str::FromStr for StructuredOutputMode {
    type Err = ();
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_lowercase().as_str() {
            "native" => Ok(Self::Native),
            "tool_call" => Ok(Self::ToolCall),
            "prompt_json" => Ok(Self::PromptJson),
            "auto" | _ => Ok(Self::Auto),
        }
    }
}

/// Agent settings bundle for the Hagrid agent runtime.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentSettings {
    pub agent_model: String,
    pub provider: String,
    pub structured_output_mode: String,
    pub retrieval_enabled_default: bool,
    pub retrieval_limit: u32,
    pub max_parallel_cell_ops: u32,
    pub max_retries: u32,
    pub cost_limit_usd: f64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingResponse {
    pub key: String,
    pub value: serde_json::Value,
    pub scope: String,
    pub scope_id: Option<String>,
    pub updated_at: String,
}

#[tauri::command(rename_all = "snake_case")]
pub async fn get_settings(state: State<'_, AppState>) -> Result<Vec<SettingResponse>, AppError> {
    let conn = state.db.lock().await;
    let mut rows = conn
        .query(
            "SELECT key, value, scope, scope_id, updated_at FROM settings ORDER BY scope, key",
            (),
        )
        .await?;

    let mut settings = Vec::new();
    while let Some(row) = rows.next().await? {
        let key: String = row.get(0)?;
        let value_str: String = row.get(1)?;
        let scope: String = row.get(2)?;
        let scope_id: Option<String> = row.get(3)?;
        let updated_at: String = row.get(4)?;
        let value: serde_json::Value = serde_json::from_str(&value_str)
            .unwrap_or(serde_json::Value::String(value_str.clone()));
        settings.push(SettingResponse {
            key,
            value,
            scope,
            scope_id,
            updated_at,
        });
    }
    Ok(settings)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn update_setting(
    state: State<'_, AppState>,
    key: String,
    value: String,
) -> Result<(), AppError> {
    let conn = state.db.lock().await;
    conn.execute(
        "INSERT OR REPLACE INTO settings (key, value, scope, scope_id, updated_at)
         VALUES (?1, ?2, 'global', NULL, datetime('now'))",
        params![key, value],
    )
    .await?;
    Ok(())
}

/// Read a settings row value and interpret common JSON encodings (string, number, bool).
pub async fn read_setting_display(
    conn: &libsql::Connection,
    key: &str,
) -> Result<Option<String>, AppError> {
    let mut rows = conn
        .query(
            "SELECT value FROM settings WHERE key = ?1",
            params![key.to_string()],
        )
        .await?;
    let Some(row) = rows.next().await? else {
        return Ok(None);
    };
    let raw: String = row.get(0)?;
    if let Ok(v) = serde_json::from_str::<serde_json::Value>(&raw) {
        match v {
            serde_json::Value::String(s) => Ok(Some(s)),
            serde_json::Value::Number(n) => Ok(Some(n.to_string())),
            serde_json::Value::Bool(b) => Ok(Some(b.to_string())),
            _ => Ok(Some(raw)),
        }
    } else {
        Ok(Some(raw))
    }
}

/// Model id stored as JSON string in `default_model`, etc.
pub async fn read_json_string_setting(
    conn: &libsql::Connection,
    key: &str,
    fallback: &str,
) -> Result<String, AppError> {
    let v = read_setting_display(conn, key).await?;
    Ok(v.unwrap_or_else(|| fallback.to_string()))
}

/// Read a numeric setting with fallback to another key or default.
pub async fn read_numeric_setting_with_fallback(
    conn: &libsql::Connection,
    key: &str,
    fallback_key: Option<&str>,
    default: f64,
) -> Result<f64, AppError> {
    if let Some(v) = read_setting_display(conn, key).await? {
        if let Ok(n) = v.parse::<f64>() {
            return Ok(n);
        }
    }
    if let Some(fk) = fallback_key {
        if let Some(v) = read_setting_display(conn, fk).await? {
            if let Ok(n) = v.parse::<f64>() {
                return Ok(n);
            }
        }
    }
    Ok(default)
}

/// Read a boolean setting with default.
pub async fn read_bool_setting(
    conn: &libsql::Connection,
    key: &str,
    default: bool,
) -> Result<bool, AppError> {
    if let Some(v) = read_setting_display(conn, key).await? {
        let t = v.to_lowercase();
        return Ok(t == "true" || t == "1" || t == "yes");
    }
    Ok(default)
}

/// Get agent_model with fallback to default_model.
pub async fn get_agent_model(conn: &libsql::Connection) -> Result<String, AppError> {
    if let Some(v) = read_setting_display(conn, "agent_model").await? {
        if !v.is_empty() {
            return Ok(v);
        }
    }
    read_json_string_setting(conn, "default_model", "openai/gpt-4o-mini").await
}

/// Get max_parallel_cell_ops with fallback to concurrent_workers.
pub async fn get_max_parallel_cell_ops(conn: &libsql::Connection) -> Result<u32, AppError> {
    let n = read_numeric_setting_with_fallback(conn, "max_parallel_cell_ops", Some("concurrent_workers"), 4.0).await?;
    Ok(n.max(1.0) as u32)
}

/// Get structured_output_mode with default to "auto".
pub async fn get_structured_output_mode(conn: &libsql::Connection) -> Result<StructuredOutputMode, AppError> {
    if let Some(v) = read_setting_display(conn, "structured_output_mode").await? {
        return Ok(v.parse().unwrap_or_default());
    }
    Ok(StructuredOutputMode::Auto)
}

/// Get retrieval_limit with default.
pub async fn get_retrieval_limit(conn: &libsql::Connection) -> Result<u32, AppError> {
    let n = read_numeric_setting_with_fallback(conn, "retrieval_limit", None, 8.0).await?;
    Ok(n.max(1.0) as u32)
}

/// Get all agent settings as a bundle.
pub async fn get_agent_settings_bundle(conn: &libsql::Connection) -> Result<AgentSettings, AppError> {
    let agent_model = get_agent_model(conn).await?;
    let provider = read_json_string_setting(conn, "provider", "openrouter").await?;
    let structured_output_mode = read_setting_display(conn, "structured_output_mode")
        .await?
        .unwrap_or_else(|| "auto".to_string());
    let retrieval_enabled_default = read_bool_setting(conn, "retrieval_enabled_default", true).await?;
    let retrieval_limit = get_retrieval_limit(conn).await?;
    let max_parallel_cell_ops = get_max_parallel_cell_ops(conn).await?;
    let max_retries = read_numeric_setting_with_fallback(conn, "max_retries", None, 3.0).await? as u32;
    let cost_limit_usd = read_numeric_setting_with_fallback(conn, "cost_limit_usd", None, 10.0).await?;

    Ok(AgentSettings {
        agent_model,
        provider,
        structured_output_mode,
        retrieval_enabled_default,
        retrieval_limit,
        max_parallel_cell_ops,
        max_retries,
        cost_limit_usd,
    })
}

/// IPC: Get all agent settings as a bundle.
#[tauri::command(rename_all = "snake_case")]
pub async fn get_hagrid_settings(state: State<'_, AppState>) -> Result<AgentSettings, AppError> {
    let conn = state.db.lock().await;
    get_agent_settings_bundle(&conn).await
}

/// IPC: Update a single setting key.
#[tauri::command(rename_all = "snake_case")]
pub async fn update_hagrid_setting(
    state: State<'_, AppState>,
    key: String,
    value: String,
) -> Result<(), AppError> {
    let conn = state.db.lock().await;
    conn.execute(
        "INSERT OR REPLACE INTO settings (key, value, scope, scope_id, updated_at)
         VALUES (?1, ?2, 'global', NULL, datetime('now'))",
        params![key, value],
    )
    .await?;
    Ok(())
}
