//! Type definitions for the single-agent tool runtime.
//!
//! HagridAgent uses typed tools for planning, retrieval, and cell operations.
//! This module defines the core types shared across the agent system.

#![allow(dead_code)]

use serde::{Deserialize, Serialize};

/// Tool category: planning, retrieval, or cell operations.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentToolKind {
    Planning,
    Retrieval,
    CellOps,
}

impl AgentToolKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            AgentToolKind::Planning => "planning",
            AgentToolKind::Retrieval => "retrieval",
            AgentToolKind::CellOps => "cell_ops",
        }
    }
}

/// Status of a tool call execution.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolCallStatus {
    Queued,
    Running,
    Completed,
    Failed,
    Canceled,
}

impl ToolCallStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            ToolCallStatus::Queued => "queued",
            ToolCallStatus::Running => "running",
            ToolCallStatus::Completed => "completed",
            ToolCallStatus::Failed => "failed",
            ToolCallStatus::Canceled => "canceled",
        }
    }

    pub fn from_str(s: &str) -> Option<Self> {
        match s {
            "queued" => Some(ToolCallStatus::Queued),
            "running" => Some(ToolCallStatus::Running),
            "completed" => Some(ToolCallStatus::Completed),
            "failed" => Some(ToolCallStatus::Failed),
            "canceled" => Some(ToolCallStatus::Canceled),
            _ => None,
        }
    }
}

/// A recorded agent tool call with input/output and timing.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentToolCall {
    pub id: String,
    pub run_id: String,
    pub tool_name: String,
    pub tool_kind: AgentToolKind,
    pub status: ToolCallStatus,
    pub input_json: serde_json::Value,
    pub output_json: Option<serde_json::Value>,
    pub error_message: Option<String>,
    pub duration_ms: Option<i64>,
    pub retry_count: i32,
    pub input_summary: Option<String>,
    pub output_summary: Option<String>,
    pub started_at: Option<String>,
    pub completed_at: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

/// Cell task specification for a single cell generation operation.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CellTask {
    pub row_index: i64,
    pub column_id: String,
    pub column_name: String,
    pub column_type: String,
    pub prompt_template: String,
    pub source_column_ids: Vec<String>,
}

/// Schema for a cell's expected output based on column type.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CellOutputSchema {
    pub column_id: String,
    pub column_name: String,
    pub column_type: String,
    pub expected_type: String,
    pub validation_rules: Option<serde_json::Value>,
}

/// Result of a single cell write operation.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CellWriteResult {
    pub cell_id: String,
    pub row_index: i64,
    pub column_id: String,
    pub value: Option<String>,
    pub status: String,
    pub token_count: Option<i64>,
    pub cost_usd: Option<f64>,
    pub error_message: Option<String>,
    /// Validation status for structured output: valid, coerced, invalid, error.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub validation_status: Option<String>,
    /// Confidence score from structured output (0.0 to 1.0).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub confidence: Option<f64>,
}

/// Evidence bundle from retrieval containing context chunks.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EvidenceBundle {
    pub chunks: Vec<RetrievedChunkRef>,
    pub retrieval_mode: String,
    pub total_score: f64,
    pub rag_snippet: String,
}

/// Reference to a retrieved context chunk.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RetrievedChunkRef {
    pub chunk_id: String,
    pub source_id: String,
    pub source_name: String,
    pub text: String,
    pub score: f64,
    pub retrieval_mode: String,
}

/// Run plan produced by the HagridAgent during planning phase.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HagridRunPlan {
    pub run_id: String,
    pub grid_id: String,
    pub prompt: String,
    pub row_start: i64,
    pub row_end: i64,
    pub cell_tasks: Vec<CellTask>,
    pub output_schemas: Vec<CellOutputSchema>,
    pub use_context: bool,
    pub estimated_calls: i64,
    pub estimated_cost_usd: f64,
}

/// Status of a HagridAgent run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HagridRunStatus {
    Planning,
    Retrieving,
    Generating,
    Validating,
    Writing,
    Completed,
    Failed,
    Canceled,
}

impl HagridRunStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            HagridRunStatus::Planning => "planning",
            HagridRunStatus::Retrieving => "retrieving",
            HagridRunStatus::Generating => "generating",
            HagridRunStatus::Validating => "validating",
            HagridRunStatus::Writing => "writing",
            HagridRunStatus::Completed => "completed",
            HagridRunStatus::Failed => "failed",
            HagridRunStatus::Canceled => "canceled",
        }
    }

    pub fn from_str(s: &str) -> Option<Self> {
        match s {
            "planning" => Some(HagridRunStatus::Planning),
            "retrieving" => Some(HagridRunStatus::Retrieving),
            "generating" => Some(HagridRunStatus::Generating),
            "validating" => Some(HagridRunStatus::Validating),
            "writing" => Some(HagridRunStatus::Writing),
            "completed" => Some(HagridRunStatus::Completed),
            "failed" => Some(HagridRunStatus::Failed),
            "canceled" => Some(HagridRunStatus::Canceled),
            _ => None,
        }
    }
}

/// Progress snapshot of a HagridAgent run.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HagridRunProgress {
    pub run_id: String,
    pub grid_id: String,
    pub status: HagridRunStatus,
    pub phase: String,
    pub total_cells: i64,
    pub completed_cells: i64,
    pub failed_cells: i64,
    pub canceled_cells: i64,
    pub tool_calls_count: i64,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tool_kind_serializes_to_snake_case() {
        let kind = AgentToolKind::CellOps;
        let json = serde_json::to_string(&kind).unwrap();
        assert_eq!(json, "\"cell_ops\"");
    }

    #[test]
    fn tool_call_status_roundtrips() {
        for status in [
            ToolCallStatus::Queued,
            ToolCallStatus::Running,
            ToolCallStatus::Completed,
            ToolCallStatus::Failed,
            ToolCallStatus::Canceled,
        ] {
            let s = status.as_str();
            let parsed = ToolCallStatus::from_str(s).unwrap();
            assert_eq!(status, parsed);
        }
    }

    #[test]
    fn hagrid_run_status_roundtrips() {
        for status in [
            HagridRunStatus::Planning,
            HagridRunStatus::Retrieving,
            HagridRunStatus::Generating,
            HagridRunStatus::Completed,
        ] {
            let s = status.as_str();
            let parsed = HagridRunStatus::from_str(s).unwrap();
            assert_eq!(status, parsed);
        }
    }
}
