//! Retrieval tools: context lookup and evidence bundle building.
//!
//! Wraps existing context/retrieve.rs behavior as typed tool operations.
//! Implements the Tool trait for registry integration.

#![allow(dead_code)]

use std::sync::Arc;

use async_trait::async_trait;
use libsql::{params, Connection};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::sync::Mutex;

use crate::agent::harness::{Tool, ToolContext, ToolDefinition, ToolError, ToolOutput};
use crate::agent::types::{AgentToolKind, EvidenceBundle, RetrievedChunkRef};
use crate::context::retrieve::{build_rag_snippet, retrieve_chunks, RetrievedChunk};
use crate::embeddings;
use crate::error::AppError;

/// Input for the retrieve_context tool.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct RetrieveContextInput {
    pub grid_id: String,
    pub query: String,
    pub limit: Option<i64>,
}

/// Output from the retrieve_context tool.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct RetrieveContextOutput {
    pub chunks_count: i64,
    pub retrieval_mode: String,
    pub total_score: f64,
    pub has_context: bool,
}

/// Retrieval tool for context lookup and evidence bundling.
pub struct RetrievalTool {
    db: Arc<Mutex<Connection>>,
}

impl RetrievalTool {
    pub fn new(db: Arc<Mutex<Connection>>) -> Self {
        Self { db }
    }

    /// Get the tool definition for registry.
    pub fn tool_definition() -> ToolDefinition {
        ToolDefinition::new::<RetrieveContextInput, RetrieveContextOutput>(
            "retrieve_context",
            "Retrieves relevant context chunks from project sources for a query",
            AgentToolKind::Retrieval,
        )
    }

    /// Retrieve context chunks for a query within a project.
    pub async fn retrieve_context(
        &self,
        project_id: &str,
        query: &str,
        limit: i64,
    ) -> Result<Vec<RetrievedChunkRef>, AppError> {
        let conn = self.db.lock().await;
        let chunks = retrieve_chunks(&conn, project_id, query, limit).await?;
        Ok(chunks
            .into_iter()
            .map(|c| RetrievedChunkRef {
                chunk_id: c.chunk_id,
                source_id: c.source_id,
                source_name: c.source_name,
                text: c.text,
                score: c.score,
                retrieval_mode: c.retrieval_mode,
            })
            .collect())
    }

    /// Preview context for a prompt without full retrieval.
    pub async fn preview_context(
        &self,
        project_id: &str,
        query: &str,
        limit: i64,
    ) -> Result<(Vec<RetrievedChunkRef>, String), AppError> {
        let chunks = self.retrieve_context(project_id, query, limit).await?;
        let internal_chunks: Vec<RetrievedChunk> = chunks
            .iter()
            .map(|c| RetrievedChunk {
                chunk_id: c.chunk_id.clone(),
                source_id: c.source_id.clone(),
                source_name: c.source_name.clone(),
                text: c.text.clone(),
                score: c.score,
                retrieval_mode: c.retrieval_mode.clone(),
            })
            .collect();
        let snippet = build_rag_snippet(&internal_chunks);
        Ok((chunks, snippet))
    }

    /// Build an evidence bundle from retrieved chunks.
    pub async fn build_evidence_bundle(
        &self,
        project_id: &str,
        query: &str,
        limit: i64,
    ) -> Result<EvidenceBundle, AppError> {
        let (chunks, rag_snippet) = self.preview_context(project_id, query, limit).await?;
        let total_score: f64 = chunks.iter().map(|c| c.score).sum();
        let retrieval_mode = chunks
            .first()
            .map(|c| c.retrieval_mode.clone())
            .unwrap_or_else(|| "none".to_string());

        Ok(EvidenceBundle {
            chunks,
            retrieval_mode,
            total_score,
            rag_snippet,
        })
    }

    /// Get project context digest as fallback when no chunks match.
    pub async fn get_context_digest(&self, project_id: &str) -> Result<Option<String>, AppError> {
        let conn = self.db.lock().await;
        let digest = embeddings::project_context_digest(&conn, project_id).await?;
        if digest.trim().is_empty() {
            Ok(None)
        } else {
            Ok(Some(digest))
        }
    }

    /// Get project ID for a grid.
    pub async fn get_project_id_for_grid(&self, grid_id: &str) -> Result<Option<String>, AppError> {
        let conn = self.db.lock().await;
        let mut rows = conn
            .query(
                "SELECT project_id FROM grids WHERE id = ?1",
                params![grid_id.to_string()],
            )
            .await?;
        if let Some(row) = rows.next().await? {
            Ok(Some(row.get(0)?))
        } else {
            Ok(None)
        }
    }

    /// Retrieve context for a grid prompt, returning evidence bundle or digest fallback.
    pub async fn retrieve_for_grid(
        &self,
        grid_id: &str,
        query: &str,
        limit: i64,
    ) -> Result<Option<EvidenceBundle>, AppError> {
        let project_id = match self.get_project_id_for_grid(grid_id).await? {
            Some(pid) => pid,
            None => return Ok(None),
        };

        let bundle = self.build_evidence_bundle(&project_id, query, limit).await?;

        if bundle.chunks.is_empty() {
            if let Some(digest) = self.get_context_digest(&project_id).await? {
                return Ok(Some(EvidenceBundle {
                    chunks: vec![],
                    retrieval_mode: "digest_fallback".to_string(),
                    total_score: 0.0,
                    rag_snippet: digest,
                }));
            }
            return Ok(None);
        }

        Ok(Some(bundle))
    }
}

/// Wrapper to implement Tool trait for RetrievalTool.
pub struct RetrieveContextTool {
    inner: Arc<RetrievalTool>,
}

impl RetrieveContextTool {
    pub fn new(retrieval_tool: Arc<RetrievalTool>) -> Self {
        Self { inner: retrieval_tool }
    }
}

#[async_trait]
impl Tool for RetrieveContextTool {
    fn definition(&self) -> ToolDefinition {
        RetrievalTool::tool_definition()
    }

    async fn execute(
        &self,
        _ctx: &ToolContext,
        input: Value,
    ) -> Result<ToolOutput, ToolError> {
        let input: RetrieveContextInput = serde_json::from_value(input)
            .map_err(|e| ToolError::InvalidInput(e.to_string()))?;

        let limit = input.limit.unwrap_or(8);
        let bundle = self
            .inner
            .retrieve_for_grid(&input.grid_id, &input.query, limit)
            .await
            .map_err(|e| ToolError::ExecutionFailed(e.to_string()))?;

        let output = match bundle {
            Some(b) => RetrieveContextOutput {
                chunks_count: b.chunks.len() as i64,
                retrieval_mode: b.retrieval_mode,
                total_score: b.total_score,
                has_context: !b.chunks.is_empty() || !b.rag_snippet.is_empty(),
            },
            None => RetrieveContextOutput {
                chunks_count: 0,
                retrieval_mode: "none".to_string(),
                total_score: 0.0,
                has_context: false,
            },
        };

        let summary = format!(
            "Retrieved {} chunks (mode: {})",
            output.chunks_count, output.retrieval_mode
        );

        ToolOutput::from_value_with_summary(&output, summary)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn evidence_bundle_is_serializable() {
        use crate::agent::types::EvidenceBundle;
        let bundle = EvidenceBundle {
            chunks: vec![],
            retrieval_mode: "vector".to_string(),
            total_score: 0.0,
            rag_snippet: "test".to_string(),
        };
        let json = serde_json::to_string(&bundle).unwrap();
        assert!(json.contains("vector"));
    }

    #[test]
    fn tool_definition_has_valid_schema() {
        let def = RetrievalTool::tool_definition();
        assert_eq!(def.name, "retrieve_context");
        assert_eq!(def.kind, AgentToolKind::Retrieval);
        assert!(def.input_schema.is_object());
    }

    #[test]
    fn retrieve_input_derives_schema() {
        let schema = schemars::schema_for!(RetrieveContextInput);
        let json = serde_json::to_value(&schema).unwrap();
        assert!(json.get("properties").is_some());
    }
}
