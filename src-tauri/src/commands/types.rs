//! Shared request/response types for Tauri IPC.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone)]
pub enum AgentType {
    SingleCellGenerate,
    SingleCellTransform,
}

#[derive(Debug, Clone)]
pub struct AgentConfig {
    pub agent_type: AgentType,
    pub model: String,
    pub temperature: f32,
    pub max_tokens: Option<i32>,
    pub use_context: bool,
    pub column_type: Option<String>,
    /// `"openrouter"` or `"ollama"` from settings.
    pub llm_provider: String,
    /// Injected RAG / context digest when `use_context` is true.
    pub rag_snippet: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GridState {
    pub id: String,
    pub project_id: String,
    pub name: String,
    pub prompt_template: Option<String>,
    pub row_count: i64,
    pub column_count: i64,
    pub status: String,
    pub columns: Vec<ColumnState>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ColumnState {
    pub id: String,
    pub grid_id: String,
    pub name: String,
    pub col_type: String,
    pub generation_prompt: Option<String>,
    pub depends_on: Vec<String>,
    pub display_order: i64,
    pub width: Option<i64>,
    pub visible: bool,
    pub frozen: bool,
    pub validation_rules: serde_json::Value,
    pub sortable: bool,
    pub filterable: bool,
    pub editable: bool,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CellState {
    pub id: String,
    pub grid_id: String,
    pub row_index: i64,
    pub column_id: String,
    pub value: Option<String>,
    pub status: String,
    pub source: Option<String>,
    pub prompt_used: Option<String>,
    pub model_used: Option<String>,
    pub token_count: Option<i64>,
    pub cost_usd: Option<f64>,
    pub error_message: Option<String>,
    pub parent_cell_ids: Vec<String>,
    pub checksum: Option<String>,
    pub generated_at: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CellUpdateEvent {
    pub grid_id: String,
    pub row_index: i64,
    pub column_id: String,
    pub value: Option<String>,
    pub status: String,
    pub token_cost: Option<f64>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ColumnInput {
    pub name: String,
    pub col_type: String,
    pub generation_prompt: Option<String>,
    pub depends_on: Option<Vec<String>>,
    pub display_order: Option<i64>,
    pub validation_rules: Option<serde_json::Value>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SingleCellGenerationRequest {
    pub grid_id: String,
    pub row_index: i64,
    pub column_id: String,
    pub prompt: String,
    pub model: Option<String>,
    pub temperature: Option<f32>,
    pub use_context: Option<bool>,
}
