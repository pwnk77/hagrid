//! HagridAgent: the single runtime agent for grid operations.
//!
//! Owns DB access, LLM router, and a typed tool registry for planning,
//! retrieval, and cell operations.

#![allow(dead_code)]

use std::sync::Arc;

use libsql::Connection;
use tokio::sync::Mutex;
use uuid::Uuid;

use crate::agent::types::*;
use crate::agent::tools::{CellOpsTool, PlanningTool, RetrievalTool};
use crate::error::AppError;
use crate::orchestrator::Orchestrator;

/// The single HagridAgent that coordinates all grid operations.
pub struct HagridAgent {
    db: Arc<Mutex<Connection>>,
    orchestrator: Arc<Orchestrator>,
    planning: PlanningTool,
    retrieval: RetrievalTool,
    cell_ops: CellOpsTool,
}

impl HagridAgent {
    /// Create a new HagridAgent with access to DB and LLM orchestrator.
    pub fn new(db: Arc<Mutex<Connection>>, orchestrator: Arc<Orchestrator>) -> Self {
        Self {
            db: db.clone(),
            orchestrator: orchestrator.clone(),
            planning: PlanningTool::new(db.clone()),
            retrieval: RetrievalTool::new(db.clone()),
            cell_ops: CellOpsTool::new(db.clone(), orchestrator),
        }
    }

    /// Access the planning tool for prompt parsing, schema resolution, and run planning.
    pub fn planning(&self) -> &PlanningTool {
        &self.planning
    }

    /// Access the retrieval tool for context lookup and evidence bundling.
    pub fn retrieval(&self) -> &RetrievalTool {
        &self.retrieval
    }

    /// Access the cell operations tool for cell generation and writes.
    pub fn cell_ops(&self) -> &CellOpsTool {
        &self.cell_ops
    }

    /// Record a tool call to the agent_tool_calls table.
    pub async fn record_tool_call(
        &self,
        run_id: &str,
        tool_name: &str,
        tool_kind: AgentToolKind,
        input: &serde_json::Value,
    ) -> Result<String, AppError> {
        let id = Uuid::new_v4().to_string();
        let conn = self.db.lock().await;
        conn.execute(
            "INSERT INTO agent_tool_calls (id, run_id, tool_name, tool_kind, status, input_json, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, 'queued', ?5, datetime('now'), datetime('now'))",
            libsql::params![
                id.clone(),
                run_id.to_string(),
                tool_name.to_string(),
                tool_kind.as_str().to_string(),
                input.to_string()
            ],
        )
        .await?;
        Ok(id)
    }

    /// Update a tool call status to running.
    pub async fn start_tool_call(&self, tool_call_id: &str) -> Result<(), AppError> {
        let conn = self.db.lock().await;
        conn.execute(
            "UPDATE agent_tool_calls SET status = 'running', started_at = datetime('now'), updated_at = datetime('now')
             WHERE id = ?1",
            libsql::params![tool_call_id.to_string()],
        )
        .await?;
        Ok(())
    }

    /// Mark a tool call as completed with output.
    pub async fn complete_tool_call(
        &self,
        tool_call_id: &str,
        output: &serde_json::Value,
    ) -> Result<(), AppError> {
        let conn = self.db.lock().await;
        conn.execute(
            "UPDATE agent_tool_calls SET status = 'completed', output_json = ?1, completed_at = datetime('now'), updated_at = datetime('now')
             WHERE id = ?2",
            libsql::params![output.to_string(), tool_call_id.to_string()],
        )
        .await?;
        Ok(())
    }

    /// Mark a tool call as failed with error message.
    pub async fn fail_tool_call(
        &self,
        tool_call_id: &str,
        error: &str,
    ) -> Result<(), AppError> {
        let conn = self.db.lock().await;
        conn.execute(
            "UPDATE agent_tool_calls SET status = 'failed', error_message = ?1, completed_at = datetime('now'), updated_at = datetime('now')
             WHERE id = ?2",
            libsql::params![error.to_string(), tool_call_id.to_string()],
        )
        .await?;
        Ok(())
    }

    /// List tool calls for a run.
    pub async fn list_tool_calls(&self, run_id: &str) -> Result<Vec<AgentToolCall>, AppError> {
        let conn = self.db.lock().await;
        let mut rows = conn
            .query(
                "SELECT id, run_id, tool_name, tool_kind, status, input_json, output_json, error_message,
                        duration_ms, retry_count, input_summary, output_summary,
                        started_at, completed_at, created_at, updated_at
                 FROM agent_tool_calls WHERE run_id = ?1 ORDER BY created_at ASC",
                libsql::params![run_id.to_string()],
            )
            .await?;

        let mut calls = Vec::new();
        while let Some(row) = rows.next().await? {
            let tool_kind_str: String = row.get(3)?;
            let status_str: String = row.get(4)?;
            let input_str: String = row.get(5)?;
            let output_str: Option<String> = row.get(6)?;

            calls.push(AgentToolCall {
                id: row.get(0)?,
                run_id: row.get(1)?,
                tool_name: row.get(2)?,
                tool_kind: match tool_kind_str.as_str() {
                    "planning" => AgentToolKind::Planning,
                    "retrieval" => AgentToolKind::Retrieval,
                    "cell_ops" => AgentToolKind::CellOps,
                    _ => AgentToolKind::Planning,
                },
                status: ToolCallStatus::from_str(&status_str).unwrap_or(ToolCallStatus::Queued),
                input_json: serde_json::from_str(&input_str).unwrap_or(serde_json::json!({})),
                output_json: output_str.and_then(|s| serde_json::from_str(&s).ok()),
                error_message: row.get(7)?,
                duration_ms: row.get(8)?,
                retry_count: row.get::<i64>(9).unwrap_or(0) as i32,
                input_summary: row.get(10)?,
                output_summary: row.get(11)?,
                started_at: row.get(12)?,
                completed_at: row.get(13)?,
                created_at: row.get(14)?,
                updated_at: row.get(15)?,
            });
        }
        Ok(calls)
    }

    /// Mark a tool call as completed with output and duration.
    pub async fn complete_tool_call_with_summary(
        &self,
        tool_call_id: &str,
        output: &serde_json::Value,
        duration_ms: i64,
        output_summary: Option<&str>,
    ) -> Result<(), AppError> {
        let conn = self.db.lock().await;
        conn.execute(
            "UPDATE agent_tool_calls SET 
                status = 'completed', 
                output_json = ?1, 
                duration_ms = ?2,
                output_summary = ?3,
                completed_at = datetime('now'), 
                updated_at = datetime('now')
             WHERE id = ?4",
            libsql::params![
                output.to_string(),
                duration_ms,
                output_summary.map(|s| s.to_string()),
                tool_call_id.to_string()
            ],
        )
        .await?;
        Ok(())
    }

    /// Mark a tool call as failed with error and duration.
    pub async fn fail_tool_call_with_duration(
        &self,
        tool_call_id: &str,
        error: &str,
        duration_ms: i64,
        retry_count: i32,
    ) -> Result<(), AppError> {
        let conn = self.db.lock().await;
        conn.execute(
            "UPDATE agent_tool_calls SET 
                status = 'failed', 
                error_message = ?1, 
                duration_ms = ?2,
                retry_count = ?3,
                completed_at = datetime('now'), 
                updated_at = datetime('now')
             WHERE id = ?4",
            libsql::params![
                error.to_string(),
                duration_ms,
                retry_count as i64,
                tool_call_id.to_string()
            ],
        )
        .await?;
        Ok(())
    }

    /// Record a tool call with input summary.
    pub async fn record_tool_call_with_summary(
        &self,
        run_id: &str,
        tool_name: &str,
        tool_kind: AgentToolKind,
        input: &serde_json::Value,
        input_summary: Option<&str>,
    ) -> Result<String, AppError> {
        let id = Uuid::new_v4().to_string();
        let conn = self.db.lock().await;
        conn.execute(
            "INSERT INTO agent_tool_calls (id, run_id, tool_name, tool_kind, status, input_json, input_summary, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, 'queued', ?5, ?6, datetime('now'), datetime('now'))",
            libsql::params![
                id.clone(),
                run_id.to_string(),
                tool_name.to_string(),
                tool_kind.as_str().to_string(),
                input.to_string(),
                input_summary.map(|s| s.to_string())
            ],
        )
        .await?;
        Ok(id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn agent_tool_kind_to_str() {
        assert_eq!(AgentToolKind::Planning.as_str(), "planning");
        assert_eq!(AgentToolKind::Retrieval.as_str(), "retrieval");
        assert_eq!(AgentToolKind::CellOps.as_str(), "cell_ops");
    }
}
