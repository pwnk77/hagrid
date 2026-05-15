//! Domain models shared between commands and the database layer.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Project {
    pub id: String,
    pub name: String,
    pub description: String,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Grid {
    pub id: String,
    pub project_id: String,
    pub name: String,
    pub prompt_template: Option<String>,
    pub row_count: i64,
    pub column_count: i64,
    pub status: String,
    pub created_at: String,
    pub updated_at: String,
}

/// Row shape for future typed IPC; grid commands use ad-hoc queries today.
#[allow(dead_code)]
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Column {
    pub id: String,
    pub grid_id: String,
    pub name: String,
    pub col_type: String,
    pub generation_prompt: Option<String>,
    pub depends_on: String,
    pub display_order: i64,
    pub width: Option<i64>,
    pub visible: bool,
    pub frozen: bool,
    pub validation_rules: String,
    pub sortable: bool,
    pub filterable: bool,
    pub editable: bool,
    pub created_at: String,
    pub updated_at: String,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Cell {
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
    pub parent_cell_ids: String,
    pub checksum: Option<String>,
    pub generated_at: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Setting {
    pub key: String,
    pub value: String,
    pub scope: String,
    pub scope_id: Option<String>,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DbHealth {
    pub status: String,
    pub database_path: String,
    pub tables_found: usize,
    pub expected_tables: usize,
    pub message: String,
}
