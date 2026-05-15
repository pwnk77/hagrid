//! Cell operation tools: column creation, cell status, generation, and writes.
//!
//! Wraps existing single_cell.rs and plan_runs.rs behavior as typed tool operations.

use std::sync::Arc;

use libsql::{params, Connection};
use tokio::sync::Mutex;
use uuid::Uuid;

use crate::agent::types::{CellTask, CellWriteResult};
use crate::cell_status::CellStatus;
use crate::commands::types::{AgentConfig, AgentType};
use crate::error::AppError;
use crate::graph_sync;
use crate::mentions;
use crate::orchestrator::Orchestrator;
use crate::status::can_transition;

/// Cell operations tool for column creation, cell status management, and generation.
pub struct CellOpsTool {
    db: Arc<Mutex<Connection>>,
    orchestrator: Arc<Orchestrator>,
}

impl CellOpsTool {
    pub fn new(db: Arc<Mutex<Connection>>, orchestrator: Arc<Orchestrator>) -> Self {
        Self { db, orchestrator }
    }

    /// Ensure a column exists, creating it if needed. Returns the column ID.
    pub async fn ensure_column(
        &self,
        grid_id: &str,
        name: &str,
        col_type: &str,
        depends_on: &[String],
    ) -> Result<String, AppError> {
        let conn = self.db.lock().await;
        let mut rows = conn
            .query(
                "SELECT id FROM columns WHERE grid_id = ?1 AND lower(name) = lower(?2) LIMIT 1",
                params![grid_id.to_string(), name.to_string()],
            )
            .await?;
        if let Some(r) = rows.next().await? {
            return Ok(r.get(0)?);
        }

        let mut max_rows = conn
            .query(
                "SELECT COALESCE(MAX(display_order), -1) FROM columns WHERE grid_id = ?1",
                params![grid_id.to_string()],
            )
            .await?;
        let max_display: i64 = if let Some(r) = max_rows.next().await? {
            r.get(0)?
        } else {
            -1
        };
        let new_id = Uuid::new_v4().to_string();
        conn.execute(
            "INSERT INTO columns (
                id, grid_id, name, col_type, generation_prompt, depends_on, display_order,
                visible, frozen, validation_rules, sortable, filterable, editable, created_at, updated_at
             ) VALUES (?1, ?2, ?3, ?4, NULL, ?5, ?6, 1, 0, '{}', 1, 1, 1, datetime('now'), datetime('now'))",
            params![
                new_id.clone(),
                grid_id.to_string(),
                name.to_string(),
                col_type.to_string(),
                serde_json::to_string(depends_on)?,
                max_display + 1
            ],
        )
        .await?;
        conn.execute(
            "UPDATE grids SET column_count = column_count + 1, updated_at = datetime('now') WHERE id = ?1",
            params![grid_id.to_string()],
        )
        .await?;
        Ok(new_id)
    }

    /// Mark a cell as queued for generation.
    pub async fn mark_cell_queued(
        &self,
        grid_id: &str,
        row_index: i64,
        column_id: &str,
    ) -> Result<String, AppError> {
        let conn = self.db.lock().await;
        let mut rows = conn
            .query(
                "SELECT id FROM cells WHERE grid_id = ?1 AND row_index = ?2 AND column_id = ?3",
                params![grid_id.to_string(), row_index, column_id.to_string()],
            )
            .await?;

        let cell_id = if let Some(r) = rows.next().await? {
            let id: String = r.get(0)?;
            conn.execute(
                "UPDATE cells SET status = 'queued', updated_at = datetime('now') WHERE id = ?1",
                params![id.clone()],
            )
            .await?;
            id
        } else {
            let id = Uuid::new_v4().to_string();
            conn.execute(
                "INSERT INTO cells (id, grid_id, row_index, column_id, status, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, 'queued', datetime('now'), datetime('now'))",
                params![id.clone(), grid_id.to_string(), row_index, column_id.to_string()],
            )
            .await?;
            id
        };
        Ok(cell_id)
    }

    /// Generate a cell value using the LLM.
    pub async fn generate_cell(
        &self,
        task: &CellTask,
        grid_id: &str,
        model: &str,
        provider: &str,
        temperature: f32,
        rag_snippet: Option<&str>,
    ) -> Result<CellWriteResult, AppError> {
        let conn = self.db.lock().await;

        let mut rows = conn
            .query(
                "SELECT id, value, status FROM cells WHERE grid_id = ?1 AND row_index = ?2 AND column_id = ?3",
                params![grid_id.to_string(), task.row_index, task.column_id.clone()],
            )
            .await?;

        let (cell_id, previous_value, status_str) = if let Some(row) = rows.next().await? {
            (
                row.get::<String>(0)?,
                row.get::<Option<String>>(1)?,
                row.get::<String>(2)?,
            )
        } else {
            let new_id = Uuid::new_v4().to_string();
            conn.execute(
                "INSERT INTO cells (id, grid_id, row_index, column_id, status, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, 'empty', datetime('now'), datetime('now'))",
                params![new_id.clone(), grid_id.to_string(), task.row_index, task.column_id.clone()],
            )
            .await?;
            (new_id, None, "empty".to_string())
        };

        let from_status = CellStatus::from_db_str(&status_str).unwrap_or(CellStatus::Empty);
        can_transition(&from_status, &CellStatus::Generating)
            .map_err(|e| AppError::Validation(format!("Invalid status transition: {e}")))?;

        conn.execute(
            "UPDATE cells SET status = 'generating', updated_at = datetime('now') WHERE id = ?1",
            params![cell_id.clone()],
        )
        .await?;

        let mut context_rows = conn
            .query(
                "SELECT c.id, c.name, cel.value
                 FROM columns c
                 LEFT JOIN cells cel ON cel.column_id = c.id
                     AND cel.grid_id = c.grid_id
                     AND cel.row_index = ?1
                 WHERE c.grid_id = ?2
                 ORDER BY c.display_order",
                params![task.row_index, grid_id.to_string()],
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
            if col_id != task.column_id && !v.is_empty() {
                row_context.push(format!("{}: {}", col_name, v));
            }
        }
        drop(conn);

        let prompt_for_llm = mentions::interpolate_row_mentions(&task.prompt_template, &pairs);

        let agent_config = AgentConfig {
            agent_type: if previous_value.is_some() {
                AgentType::SingleCellTransform
            } else {
                AgentType::SingleCellGenerate
            },
            model: model.to_string(),
            temperature,
            max_tokens: Some(2048),
            use_context: rag_snippet.is_some(),
            column_type: Some(task.column_type.clone()),
            llm_provider: provider.to_string(),
            rag_snippet: rag_snippet.map(|s| s.to_string()),
        };

        let result = self
            .orchestrator
            .generate_single(&prompt_for_llm, &agent_config, &row_context)
            .await;

        let now = chrono::Utc::now().to_rfc3339();
        let conn = self.db.lock().await;

        match result {
            Ok((value, token_count, cost_usd, model_used)) => {
                conn.execute(
                    "UPDATE cells SET
                        value = ?1, status = 'ai_done', source = 'ai',
                        prompt_used = ?2, model_used = ?3,
                        token_count = ?4, cost_usd = ?5,
                        generated_at = ?6, updated_at = datetime('now'), error_message = NULL
                     WHERE id = ?7",
                    params![
                        value.clone(),
                        task.prompt_template.clone(),
                        model_used.clone(),
                        token_count,
                        cost_usd,
                        now,
                        cell_id.clone()
                    ],
                )
                .await?;

                let history_id = Uuid::new_v4().to_string();
                conn.execute(
                    "INSERT INTO cell_history (id, cell_id, previous_value, new_value, source, created_at)
                     VALUES (?1, ?2, ?3, ?4, 'ai', datetime('now'))",
                    params![history_id, cell_id.clone(), previous_value, value.clone()],
                )
                .await?;

                let log_id = Uuid::new_v4().to_string();
                conn.execute(
                    "INSERT INTO generation_log (id, grid_id, operation, prompt_used, model_used,
                         provider, rows_affected, cells_affected, tokens_total, cost_usd, status, metadata, created_at)
                     VALUES (?1, ?2, 'single_cell', ?3, ?4, ?5, 1, 1, ?6, ?7, 'success', '{}', datetime('now'))",
                    params![
                        log_id,
                        grid_id.to_string(),
                        task.prompt_template.clone(),
                        model_used,
                        provider.to_string(),
                        token_count,
                        cost_usd
                    ],
                )
                .await?;

                graph_sync::mark_dependents_stale(&conn, grid_id, task.row_index, &task.column_id).await?;

                Ok(CellWriteResult {
                    cell_id,
                    row_index: task.row_index,
                    column_id: task.column_id.clone(),
                    value: Some(value),
                    status: "ai_done".to_string(),
                    token_count,
                    cost_usd,
                    error_message: None,
                })
            }
            Err(err_msg) => {
                conn.execute(
                    "UPDATE cells SET status = 'error', error_message = ?1, updated_at = datetime('now')
                     WHERE id = ?2",
                    params![err_msg.clone(), cell_id.clone()],
                )
                .await?;

                Ok(CellWriteResult {
                    cell_id,
                    row_index: task.row_index,
                    column_id: task.column_id.clone(),
                    value: None,
                    status: "error".to_string(),
                    token_count: None,
                    cost_usd: None,
                    error_message: Some(err_msg),
                })
            }
        }
    }

    /// Write a value directly to a cell.
    pub async fn write_cell_value(
        &self,
        grid_id: &str,
        row_index: i64,
        column_id: &str,
        value: &str,
    ) -> Result<CellWriteResult, AppError> {
        let conn = self.db.lock().await;
        let mut rows = conn
            .query(
                "SELECT id FROM cells WHERE grid_id = ?1 AND row_index = ?2 AND column_id = ?3",
                params![grid_id.to_string(), row_index, column_id.to_string()],
            )
            .await?;

        let cell_id = if let Some(r) = rows.next().await? {
            let id: String = r.get(0)?;
            conn.execute(
                "UPDATE cells SET value = ?1, status = 'manual', source = 'user', updated_at = datetime('now')
                 WHERE id = ?2",
                params![value.to_string(), id.clone()],
            )
            .await?;
            id
        } else {
            let id = Uuid::new_v4().to_string();
            conn.execute(
                "INSERT INTO cells (id, grid_id, row_index, column_id, value, status, source, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, 'manual', 'user', datetime('now'), datetime('now'))",
                params![id.clone(), grid_id.to_string(), row_index, column_id.to_string(), value.to_string()],
            )
            .await?;
            id
        };

        Ok(CellWriteResult {
            cell_id,
            row_index,
            column_id: column_id.to_string(),
            value: Some(value.to_string()),
            status: "manual".to_string(),
            token_count: None,
            cost_usd: None,
            error_message: None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cell_write_result_is_serializable() {
        let result = CellWriteResult {
            cell_id: "c1".into(),
            row_index: 0,
            column_id: "col1".into(),
            value: Some("test".into()),
            status: "ai_done".into(),
            token_count: Some(100),
            cost_usd: Some(0.001),
            error_message: None,
        };
        let json = serde_json::to_string(&result).unwrap();
        assert!(json.contains("ai_done"));
    }
}
