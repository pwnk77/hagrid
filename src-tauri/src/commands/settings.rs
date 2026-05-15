//! Settings IPC commands.

use libsql::params;
use serde::Serialize;
use tauri::State;

use crate::state::AppState;
use crate::error::AppError;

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
