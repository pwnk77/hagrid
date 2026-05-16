//! Cell operation tools: column creation, cell status, generation, and writes.
//!
//! Wraps existing single_cell.rs and plan_runs.rs behavior as typed tool operations.
//! Supports structured JSON output with validation and coercion.
//! Implements the Tool trait for registry integration.

#![allow(dead_code)]

use std::sync::Arc;

use async_trait::async_trait;
use libsql::{params, Connection};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::sync::Mutex;
use uuid::Uuid;

use crate::agent::harness::{Tool, ToolContext, ToolDefinition, ToolError, ToolOutput};
use crate::agent::types::{AgentToolKind, CellTask, CellWriteResult};
use crate::cell_status::CellStatus;
use crate::commands::types::{AgentConfig, AgentType};
use crate::error::AppError;
use crate::graph_sync;
use crate::mentions;
use crate::orchestrator::Orchestrator;
use crate::status::can_transition;
use crate::structured_output::{
    build_cell_schema, coerce_to_column_type, validate_structured_output,
    CellOutputSchema, ValidationStatus,
};

/// Input for the generate_cell tool.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct GenerateCellInput {
    pub row_index: i64,
    pub column_id: String,
    pub column_name: String,
    pub column_type: String,
    pub prompt_template: String,
    pub source_column_ids: Vec<String>,
    pub rag_snippet: Option<String>,
}

/// Output from the generate_cell tool.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct GenerateCellOutput {
    pub cell_id: String,
    pub row_index: i64,
    pub column_id: String,
    pub value: Option<String>,
    pub status: String,
    pub validation_status: Option<String>,
    pub confidence: Option<f64>,
    pub token_count: Option<i64>,
    pub cost_usd: Option<f64>,
}

impl From<CellWriteResult> for GenerateCellOutput {
    fn from(r: CellWriteResult) -> Self {
        Self {
            cell_id: r.cell_id,
            row_index: r.row_index,
            column_id: r.column_id,
            value: r.value,
            status: r.status,
            validation_status: r.validation_status,
            confidence: r.confidence,
            token_count: r.token_count,
            cost_usd: r.cost_usd,
        }
    }
}

/// Cell operations tool for column creation, cell status management, and generation.
pub struct CellOpsTool {
    db: Arc<Mutex<Connection>>,
    orchestrator: Arc<Orchestrator>,
}

impl CellOpsTool {
    pub fn new(db: Arc<Mutex<Connection>>, orchestrator: Arc<Orchestrator>) -> Self {
        Self { db, orchestrator }
    }

    /// Get the tool definition for generate_cell.
    pub fn generate_cell_definition() -> ToolDefinition {
        ToolDefinition::new::<GenerateCellInput, GenerateCellOutput>(
            "generate_cell",
            "Generates a cell value using LLM with structured output validation",
            AgentToolKind::CellOps,
        )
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

    /// Generate a cell value using the LLM with structured output.
    pub async fn generate_cell(
        &self,
        task: &CellTask,
        grid_id: &str,
        model: &str,
        provider: &str,
        temperature: f32,
        rag_snippet: Option<&str>,
    ) -> Result<CellWriteResult, AppError> {
        self.generate_cell_structured(task, grid_id, model, provider, temperature, rag_snippet, None).await
    }

    /// Generate a cell value with structured output and optional run tracking.
    pub async fn generate_cell_structured(
        &self,
        task: &CellTask,
        grid_id: &str,
        model: &str,
        provider: &str,
        temperature: f32,
        rag_snippet: Option<&str>,
        run_id: Option<&str>,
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

        // Build structured output schema and prompt
        let schema = build_cell_schema(&task.column_id, &task.column_name, &task.column_type);
        let base_prompt = mentions::interpolate_row_mentions(&task.prompt_template, &pairs);
        let structured_prompt = self.build_structured_prompt(&base_prompt, &schema);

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
            .generate_single(&structured_prompt, &agent_config, &row_context)
            .await;

        let now = chrono::Utc::now().to_rfc3339();
        let conn = self.db.lock().await;

        match result {
            Ok((raw_response, token_count, cost_usd, model_used)) => {
                // Validate and coerce the structured output
                let validation = validate_structured_output(&raw_response, &task.column_type);
                
                let (clean_value, validation_status, validation_message) = match &validation.output {
                    Some(output) => {
                        // Coerce to final display value
                        let coercion = coerce_to_column_type(
                            &output.value,
                            &output.display_value,
                            &task.column_type,
                        );
                        
                        let status = if coercion.success {
                            if validation.status == ValidationStatus::Coerced || coercion.message.is_some() {
                                "coerced"
                            } else {
                                "valid"
                            }
                        } else {
                            "invalid"
                        };
                        
                        (
                            coercion.clean_value,
                            status.to_string(),
                            validation.message.clone().or(coercion.message),
                        )
                    }
                    None => {
                        // Fallback to raw response if structured parsing fails
                        (
                            raw_response.trim().to_string(),
                            "error".to_string(),
                            validation.message.clone(),
                        )
                    }
                };

                // Update cell with clean value
                conn.execute(
                    "UPDATE cells SET
                        value = ?1, status = 'ai_done', source = 'ai',
                        prompt_used = ?2, model_used = ?3,
                        token_count = ?4, cost_usd = ?5,
                        generated_at = ?6, updated_at = datetime('now'), error_message = NULL
                     WHERE id = ?7",
                    params![
                        clean_value.clone(),
                        task.prompt_template.clone(),
                        model_used.clone(),
                        token_count,
                        cost_usd,
                        now.clone(),
                        cell_id.clone()
                    ],
                )
                .await?;

                // Persist structured output metadata
                let so_id = Uuid::new_v4().to_string();
                let schema_json = serde_json::to_string(&schema.json_schema)?;
                let (confidence, reason, sources_json, warnings_json) = match &validation.output {
                    Some(output) => (
                        output.confidence,
                        output.reason.clone(),
                        serde_json::to_string(&output.sources)?,
                        serde_json::to_string(&output.warnings)?,
                    ),
                    None => (None, None, "[]".to_string(), "[]".to_string()),
                };
                
                conn.execute(
                    "INSERT INTO cell_structured_outputs (
                        id, cell_id, run_id, raw_json, schema_json, validation_status,
                        validation_message, clean_value, confidence, reason, sources_json, warnings_json, created_at
                     ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, datetime('now'))",
                    params![
                        so_id,
                        cell_id.clone(),
                        run_id.map(|s| s.to_string()),
                        validation.raw_json.clone(),
                        schema_json,
                        validation_status.clone(),
                        validation_message.clone(),
                        clean_value.clone(),
                        confidence,
                        reason,
                        sources_json,
                        warnings_json
                    ],
                )
                .await?;

                // Record history
                let history_id = Uuid::new_v4().to_string();
                conn.execute(
                    "INSERT INTO cell_history (id, cell_id, previous_value, new_value, source, created_at)
                     VALUES (?1, ?2, ?3, ?4, 'ai', datetime('now'))",
                    params![history_id, cell_id.clone(), previous_value, clean_value.clone()],
                )
                .await?;

                // Log generation
                let log_id = Uuid::new_v4().to_string();
                conn.execute(
                    "INSERT INTO generation_log (id, grid_id, operation, prompt_used, model_used,
                         provider, rows_affected, cells_affected, tokens_total, cost_usd, status, metadata, created_at)
                     VALUES (?1, ?2, 'single_cell', ?3, ?4, ?5, 1, 1, ?6, ?7, 'success', ?8, datetime('now'))",
                    params![
                        log_id,
                        grid_id.to_string(),
                        task.prompt_template.clone(),
                        model_used,
                        provider.to_string(),
                        token_count,
                        cost_usd,
                        serde_json::json!({ "validationStatus": validation_status }).to_string()
                    ],
                )
                .await?;

                graph_sync::mark_dependents_stale(&conn, grid_id, task.row_index, &task.column_id).await?;

                let confidence = validation.output.as_ref().and_then(|o| o.confidence);
                
                Ok(CellWriteResult {
                    cell_id,
                    row_index: task.row_index,
                    column_id: task.column_id.clone(),
                    value: Some(clean_value),
                    status: "ai_done".to_string(),
                    token_count,
                    cost_usd,
                    error_message: validation_message,
                    validation_status: Some(validation_status),
                    confidence,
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
                    validation_status: Some("error".to_string()),
                    confidence: None,
                })
            }
        }
    }

    /// Build prompt with structured output instructions.
    fn build_structured_prompt(&self, base_prompt: &str, schema: &CellOutputSchema) -> String {
        format!(
            "{}\n\n{}",
            base_prompt,
            crate::structured_output::schema::build_structured_output_prompt(schema)
        )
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
            validation_status: None,
            confidence: None,
        })
    }
}

/// Wrapper to implement Tool trait for CellOpsTool cell generation.
pub struct GenerateCellTool {
    inner: Arc<CellOpsTool>,
}

impl GenerateCellTool {
    pub fn new(cell_ops_tool: Arc<CellOpsTool>) -> Self {
        Self { inner: cell_ops_tool }
    }
}

#[async_trait]
impl Tool for GenerateCellTool {
    fn definition(&self) -> ToolDefinition {
        CellOpsTool::generate_cell_definition()
    }

    async fn execute(
        &self,
        ctx: &ToolContext,
        input: Value,
    ) -> Result<ToolOutput, ToolError> {
        let input: GenerateCellInput = serde_json::from_value(input)
            .map_err(|e| ToolError::InvalidInput(e.to_string()))?;

        let task = CellTask {
            row_index: input.row_index,
            column_id: input.column_id.clone(),
            column_name: input.column_name.clone(),
            column_type: input.column_type.clone(),
            prompt_template: input.prompt_template.clone(),
            source_column_ids: input.source_column_ids.clone(),
        };

        let result = self
            .inner
            .generate_cell_structured(
                &task,
                &ctx.grid_id,
                &ctx.model,
                &ctx.provider,
                ctx.temperature,
                input.rag_snippet.as_deref(),
                Some(&ctx.run_id),
            )
            .await
            .map_err(|e| ToolError::ExecutionFailed(e.to_string()))?;

        let output: GenerateCellOutput = result.into();
        let summary = format!(
            "Cell ({},{}) -> {} [{}]",
            output.row_index,
            output.column_id,
            output.value.as_deref().unwrap_or("null").chars().take(30).collect::<String>(),
            output.status
        );

        ToolOutput::from_value_with_summary(&output, summary)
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
            validation_status: Some("valid".into()),
            confidence: Some(0.95),
        };
        let json = serde_json::to_string(&result).unwrap();
        assert!(json.contains("ai_done"));
        assert!(json.contains("valid"));
    }

    #[test]
    fn tool_definition_has_valid_schema() {
        let def = CellOpsTool::generate_cell_definition();
        assert_eq!(def.name, "generate_cell");
        assert_eq!(def.kind, AgentToolKind::CellOps);
        assert!(def.input_schema.is_object());
    }

    #[test]
    fn generate_cell_input_derives_schema() {
        let schema = schemars::schema_for!(GenerateCellInput);
        let json = serde_json::to_value(&schema).unwrap();
        assert!(json.get("properties").is_some());
    }

    #[test]
    fn generate_cell_output_from_write_result() {
        let result = CellWriteResult {
            cell_id: "c1".into(),
            row_index: 0,
            column_id: "col1".into(),
            value: Some("test".into()),
            status: "ai_done".into(),
            token_count: Some(100),
            cost_usd: Some(0.001),
            error_message: None,
            validation_status: Some("valid".into()),
            confidence: Some(0.95),
        };
        let output: GenerateCellOutput = result.into();
        assert_eq!(output.status, "ai_done");
        assert_eq!(output.confidence, Some(0.95));
    }
}
