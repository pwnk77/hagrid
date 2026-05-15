//! Example Tauri 2.0 command module for the hagrid project.
//!
//! This module demonstrates compilable patterns for:
//! - Grid CRUD commands (load_grid, save_cell)
//! - LLM generation commands (generate_cells, cancel_generation)
//! - Custom error types with Serialize
//! - State sharing via tauri::State
//! - Event emission via AppHandle
//! - Channel-based streaming for progress
//!
//! To use: place in src-tauri/src/commands/grid.rs or similar.
//! Dependencies needed in Cargo.toml:
//!   tauri = "2"
//!   serde = { version = "1", features = ["derive"] }
//!   serde_json = "1"
//!   tokio = { version = "1", features = ["full"] }
//!   uuid = { version = "1", features = ["v4", "serde"] }
//!   chrono = { version = "0.4", features = ["serde"] }
//!   thiserror = "2"
//!   libsql = "0.8"  // or tauri-plugin-sql

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use chrono::Utc;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, ipc::Channel, State};
use tokio::sync::Mutex;

// ──────────────────────────────────────────────
// Error Types
// ──────────────────────────────────────────────

/// Comprehensive error type for all grid operations.
/// Implements Serialize so Tauri can send it across the IPC boundary.
#[derive(Debug, thiserror::Error)]
pub enum GridError {
    #[error("Database error: {0}")]
    Database(String),

    #[error("Grid not found: {0}")]
    GridNotFound(String),

    #[error("Row not found: {0}")]
    RowNotFound(usize),

    #[error("Column not found: {0}")]
    ColumnNotFound(String),

    #[error("Validation error: {0}")]
    Validation(String),

    #[error("Generation cancelled: {0}")]
    GenerationCancelled(String),

    #[error("LLM API error: {0}")]
    LlmError(String),

    #[error("Task not found: {0}")]
    TaskNotFound(String),

    #[error("Serialization error: {0}")]
    Serde(String),
}

// Tauri requires errors to implement Serialize for IPC transport.
// We serialize as a JSON object with kind and message fields.
impl Serialize for GridError {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        use serde::ser::SerializeMap;
        let mut map = serializer.serialize_map(Some(2))?;
        match self {
            Self::Database(msg)
            | Self::GridNotFound(msg)
            | Self::Validation(msg)
            | Self::GenerationCancelled(msg)
            | Self::LlmError(msg)
            | Self::TaskNotFound(msg)
            | Self::Serde(msg) => {
                map.serialize_entry("kind", self.kind())?;
                map.serialize_entry("message", msg)?;
            }
            Self::RowNotFound(idx) => {
                map.serialize_entry("kind", "RowNotFound")?;
                map.serialize_entry("message", &format!("Row not found: {}", idx))?;
            }
            Self::ColumnNotFound(name) => {
                map.serialize_entry("kind", "ColumnNotFound")?;
                map.serialize_entry("message", &format!("Column not found: {}", name))?;
            }
        }
        map.end()
    }
}

impl GridError {
    fn kind(&self) -> &'static str {
        match self {
            Self::Database(_) => "Database",
            Self::GridNotFound(_) => "GridNotFound",
            Self::RowNotFound(_) => "RowNotFound",
            Self::ColumnNotFound(_) => "ColumnNotFound",
            Self::Validation(_) => "Validation",
            Self::GenerationCancelled(_) => "GenerationCancelled",
            Self::LlmError(_) => "LlmError",
            Self::TaskNotFound(_) => "TaskNotFound",
            Self::Serde(_) => "Serde",
        }
    }
}

// ──────────────────────────────────────────────
// Application State
// ──────────────────────────────────────────────

/// Shared application state, managed by Tauri and injected into commands.
pub struct AppState {
    /// Simulated database connection (wrapped in Arc<Mutex> for thread safety).
    /// In production, use libsql::Connection or tauri-plugin-sql.
    pub db: Arc<Mutex<MockDb>>,

    /// Manager for tracking in-flight LLM generation tasks.
    pub generation_tasks: Arc<Mutex<HashMap<String, GenerationTask>>>,

    /// Application configuration.
    pub config: AppConfig,
}

/// Mock database for demonstration. Replace with libsql::Connection in production.
pub struct MockDb {
    pub grids: HashMap<String, GridMeta>,
    pub cells: HashMap<String, Vec<CellRow>>,
}

impl MockDb {
    pub fn new() -> Self {
        Self {
            grids: HashMap::new(),
            cells: HashMap::new(),
        }
    }
}

/// Application configuration (replace with config file loading in production).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AppConfig {
    pub llm_provider: String,
    pub llm_endpoint: String,
    pub llm_api_key: String,
    pub max_concurrent_generations: usize,
    pub default_model: String,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            llm_provider: "openai".into(),
            llm_endpoint: "https://api.openai.com/v1".into(),
            llm_api_key: String::new(),
            max_concurrent_generations: 5,
            default_model: "gpt-4o".into(),
        }
    }
}

// ──────────────────────────────────────────────
// Domain Types
// ──────────────────────────────────────────────

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GridMeta {
    pub id: String,
    pub name: String,
    pub columns: Vec<ColumnDef>,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ColumnDef {
    pub key: String,
    pub label: String,
    pub kind: ColumnKind,
    pub editable: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum ColumnKind {
    Text,
    Number,
    Boolean,
    Select(Vec<String>),
    LlmGenerated,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CellRow {
    pub id: String,
    pub row_index: usize,
    pub col_key: String,
    pub value: Option<String>,
    pub raw_value: Option<String>,
    pub status: CellStatus,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub enum CellStatus {
    Empty,
    Edited,
    Generating,
    Generated,
    Failed,
}

/// Tracked generation task.
pub struct GenerationTask {
    pub grid_id: String,
    pub prompt: String,
    pub target_rows: Vec<usize>,
    pub target_cols: Vec<String>,
    pub cancelled: bool,
    pub progress: usize,
    pub total: usize,
}

// ──────────────────────────────────────────────
// Response Payloads
// ──────────────────────────────────────────────

#[derive(Debug, Clone, Serialize)]
pub struct GridData {
    pub id: String,
    pub name: String,
    pub columns: Vec<ColumnDef>,
    pub total_rows: usize,
    pub rows: Vec<GridRow>,
}

#[derive(Debug, Clone, Serialize)]
pub struct GridRow {
    pub index: usize,
    pub cells: HashMap<String, CellValue>,
}

#[derive(Debug, Clone, Serialize)]
pub struct CellValue {
    pub value: Option<String>,
    pub raw_value: Option<String>,
    pub status: CellStatus,
}

#[derive(Debug, Clone, Serialize)]
pub struct GenerationStatus {
    pub task_id: String,
    pub grid_id: String,
    pub status: String, // "running", "completed", "cancelled", "failed"
    pub progress: usize,
    pub total: usize,
}

// ──────────────────────────────────────────────
// Event Payloads (for emit/listen system)
// ──────────────────────────────────────────────

#[derive(Debug, Clone, Serialize)]
pub struct CellUpdatedPayload {
    pub grid_id: String,
    pub row: usize,
    pub col_key: String,
    pub value: String,
    pub status: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct GenerationProgressPayload {
    pub task_id: String,
    pub grid_id: String,
    pub completed: usize,
    pub total: usize,
    pub current_cell: Option<String>,
}

// ──────────────────────────────────────────────
// Channel Event Types (for streaming)
// ──────────────────────────────────────────────

/// Events streamed back to the frontend during generation via Channel.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum GenerationStreamEvent {
    Progress {
        completed: usize,
        total: usize,
    },
    CellGenerated {
        row: usize,
        col_key: String,
        value: String,
        llm_raw: String,
    },
    Error {
        message: String,
    },
    Complete {
        total_cells: usize,
        duration_ms: u64,
    },
}

// ──────────────────────────────────────────────
// Commands: Grid Operations
// ──────────────────────────────────────────────

/// Load a grid by ID with pagination.
///
/// Returns grid metadata, column definitions, and paginated rows.
#[tauri::command]
pub async fn load_grid(
    state: State<'_, AppState>,
    grid_id: String,
    page: Option<usize>,
    page_size: Option<usize>,
) -> Result<GridData, GridError> {
    let db = state.db.lock().await;
    let page = page.unwrap_or(0);
    let page_size = page_size.unwrap_or(50);

    let grid = db
        .grids
        .get(&grid_id)
        .cloned()
        .ok_or_else(|| GridError::GridNotFound(grid_id.clone()))?;

    let all_cells = db.cells.get(&grid_id).cloned().unwrap_or_default();
    let total_rows = all_cells
        .iter()
        .map(|c| c.row_index)
        .max()
        .unwrap_or(0)
        + 1;

    let start = page * page_size;
    let end = (start + page_size).min(total_rows);

    let mut rows: Vec<GridRow> = Vec::new();
    for idx in start..end {
        let row_cells: HashMap<String, CellValue> = all_cells
            .iter()
            .filter(|c| c.row_index == idx)
            .map(|c| {
                (
                    c.col_key.clone(),
                    CellValue {
                        value: c.value.clone(),
                        raw_value: c.raw_value.clone(),
                        status: c.status.clone(),
                    },
                )
            })
            .collect();

        rows.push(GridRow {
            index: idx,
            cells: row_cells,
        });
    }

    Ok(GridData {
        id: grid.id,
        name: grid.name,
        columns: grid.columns,
        total_rows,
        rows,
    })
}

/// Save a single cell value.
///
/// If the cell doesn't exist, it's created. If it does, it's updated.
/// Emits a "hagrid:cell-updated" event after saving.
#[tauri::command]
pub async fn save_cell(
    state: State<'_, AppState>,
    app: AppHandle,
    grid_id: String,
    row_index: usize,
    col_key: String,
    value: String,
) -> Result<(), GridError> {
    // Validate grid exists
    {
        let db = state.db.lock().await;
        if !db.grids.contains_key(&grid_id) {
            return Err(GridError::GridNotFound(grid_id.clone()));
        }
    }

    let now = Utc::now().to_rfc3339();
    let cell_id = format!("{}-{}-{}", grid_id, row_index, col_key);

    // Upsert the cell
    {
        let mut db = state.db.lock().await;
        let cells = db.cells.entry(grid_id.clone()).or_default();

        if let Some(existing) = cells
            .iter_mut()
            .find(|c| c.row_index == row_index && c.col_key == col_key)
        {
            existing.value = Some(value.clone());
            existing.raw_value = Some(value.clone());
            existing.status = CellStatus::Edited;
            existing.updated_at = now;
        } else {
            cells.push(CellRow {
                id: cell_id,
                row_index,
                col_key: col_key.clone(),
                value: Some(value.clone()),
                raw_value: Some(value),
                status: CellStatus::Edited,
                updated_at: now,
            });
        }
    }

    // Notify frontend via event system
    let _ = app.emit(
        "hagrid:cell-updated",
        CellUpdatedPayload {
            grid_id,
            row: row_index,
            col_key,
            value: "set".to_string(), // or pass actual value
            status: "edited".to_string(),
        },
    );

    Ok(())
}

/// Create a new grid with column definitions.
#[tauri::command]
pub async fn create_grid(
    state: State<'_, AppState>,
    name: String,
    columns: Vec<ColumnDef>,
) -> Result<GridData, GridError> {
    if name.is_empty() {
        return Err(GridError::Validation("Grid name cannot be empty".into()));
    }
    if columns.is_empty() {
        return Err(GridError::Validation(
            "Grid must have at least one column".into(),
        ));
    }

    let id = uuid::Uuid::new_v4().to_string();
    let now = Utc::now().to_rfc3339();

    let grid = GridMeta {
        id: id.clone(),
        name,
        columns,
        created_at: now,
    };

    {
        let mut db = state.db.lock().await;
        db.grids.insert(id.clone(), grid.clone());
        db.cells.entry(id.clone()).or_default();
    }

    Ok(GridData {
        id: grid.id,
        name: grid.name,
        columns: grid.columns,
        total_rows: 0,
        rows: Vec::new(),
    })
}

// ──────────────────────────────────────────────
// Commands: Generation Operations
// ──────────────────────────────────────────────

/// Start LLM-powered cell generation for specified rows and columns.
///
/// Uses a Channel to stream progress and results back to the frontend.
/// Returns a task ID for cancellation via cancel_generation.
#[tauri::command]
pub async fn generate_cells(
    state: State<'_, AppState>,
    app: AppHandle,
    grid_id: String,
    rows: Vec<usize>,
    columns: Vec<String>,
    prompt: String,
    on_event: Channel<GenerationStreamEvent>,
) -> Result<String, GridError> {
    if rows.is_empty() || columns.is_empty() {
        return Err(GridError::Validation(
            "Must specify at least one row and one column".into(),
        ));
    }

    // Validate grid exists
    {
        let db = state.db.lock().await;
        if !db.grids.contains_key(&grid_id) {
            return Err(GridError::GridNotFound(grid_id.clone()));
        }
    }

    let task_id = uuid::Uuid::new_v4().to_string();
    let total = rows.len() * columns.len();

    // Register the task
    {
        let mut tasks = state.generation_tasks.lock().await;
        tasks.insert(
            task_id.clone(),
            GenerationTask {
                grid_id: grid_id.clone(),
                prompt: prompt.clone(),
                target_rows: rows.clone(),
                target_cols: columns.clone(),
                cancelled: false,
                progress: 0,
                total,
            },
        );
    }

    let _ = on_event.send(GenerationStreamEvent::Progress {
        completed: 0,
        total,
    });

    // Clone what we need for the async task
    let tasks = state.generation_tasks.clone();
    let db = state.db.clone();
    let app_clone = app.clone();
    let task_id_clone = task_id.clone();
    let grid_id_clone = grid_id.clone();

    // Spawn the generation work on a background task
    tokio::spawn(async move {
        let start_time = std::time::Instant::now();
        let mut completed = 0;

        for &row in &rows {
            for col in &columns {
                // Check if cancelled
                {
                    let tasks_lock = tasks.lock().await;
                    if let Some(task) = tasks_lock.get(&task_id_clone) {
                        if task.cancelled {
                            let _ = on_event.send(GenerationStreamEvent::Error {
                                message: "Generation cancelled by user".into(),
                            });
                            return;
                        }
                    }
                }

                // Simulate LLM API call — replace with actual reqwest call
                let llm_result = simulate_llm_call(&prompt, row, col).await;

                match llm_result {
                    Ok(generated_value) => {
                        // Save to database
                        {
                            let now = Utc::now().to_rfc3339();
                            let cell_id =
                                format!("{}-{}-{}", grid_id_clone, row, col);
                            let mut db_lock = db.lock().await;
                            let cells =
                                db_lock.cells.entry(grid_id_clone.clone()).or_default();

                            if let Some(existing) = cells.iter_mut().find(|c| {
                                c.row_index == row && c.col_key == col.clone()
                            }) {
                                existing.value = Some(generated_value.clone());
                                existing.raw_value = Some(generated_value.clone());
                                existing.status = CellStatus::Generated;
                                existing.updated_at = now;
                            } else {
                                cells.push(CellRow {
                                    id: cell_id,
                                    row_index: row,
                                    col_key: col.clone(),
                                    value: Some(generated_value.clone()),
                                    raw_value: Some(generated_value.clone()),
                                    status: CellStatus::Generated,
                                    updated_at: now,
                                });
                            }
                        }

                        // Emit cell update via event system
                        let _ = app_clone.emit(
                            "hagrid:cell-updated",
                            CellUpdatedPayload {
                                grid_id: grid_id_clone.clone(),
                                row,
                                col_key: col.clone(),
                                value: generated_value.clone(),
                                status: "generated".to_string(),
                            },
                        );

                        // Send progress via channel
                        let _ =
                            on_event.send(GenerationStreamEvent::CellGenerated {
                                row,
                                col_key: col.clone(),
                                value: generated_value,
                                llm_raw: String::new(),
                            });
                    }
                    Err(e) => {
                        let _ = on_event.send(GenerationStreamEvent::Error {
                            message: e,
                        });
                        return;
                    }
                }

                completed += 1;
                let _ = on_event.send(GenerationStreamEvent::Progress {
                    completed,
                    total,
                });

                // Update task progress
                {
                    let mut tasks_lock = tasks.lock().await;
                    if let Some(task) = tasks_lock.get_mut(&task_id_clone) {
                        task.progress = completed;
                    }
                }
            }
        }

        let duration_ms = start_time.elapsed().as_millis() as u64;
        let _ = on_event.send(GenerationStreamEvent::Complete {
            total_cells: total,
            duration_ms,
        });

        // Emit completion event
        let _ = app_clone.emit(
            "hagrid:generation-complete",
            GenerationProgressPayload {
                task_id: task_id_clone,
                grid_id: grid_id_clone,
                completed,
                total,
                current_cell: None,
            },
        );
    });

    Ok(task_id)
}

/// Cancel a running generation task.
///
/// Sets the task's `cancelled` flag to true. The background task checks
/// this flag between cell generations.
#[tauri::command]
pub async fn cancel_generation(
    state: State<'_, AppState>,
    task_id: String,
) -> Result<(), GridError> {
    let mut tasks = state.generation_tasks.lock().await;
    match tasks.get_mut(&task_id) {
        Some(task) => {
            task.cancelled = true;
            Ok(())
        }
        None => Err(GridError::TaskNotFound(format!(
            "No generation task found with id: {}",
            task_id
        ))),
    }
}

/// Get the current status of a generation task.
#[tauri::command]
pub async fn get_generation_status(
    state: State<'_, AppState>,
    task_id: String,
) -> Result<GenerationStatus, GridError> {
    let tasks = state.generation_tasks.lock().await;
    match tasks.get(&task_id) {
        Some(task) => {
            let status = if task.cancelled {
                "cancelled"
            } else if task.progress >= task.total {
                "completed"
            } else {
                "running"
            };

            Ok(GenerationStatus {
                task_id,
                grid_id: task.grid_id.clone(),
                status: status.to_string(),
                progress: task.progress,
                total: task.total,
            })
        }
        None => Err(GridError::TaskNotFound(task_id)),
    }
}

// ──────────────────────────────────────────────
// Helpers
// ──────────────────────────────────────────────

/// Simulated LLM call — replace with actual HTTP request to LLM provider.
async fn simulate_llm_call(prompt: &str, row: usize, col: usize) -> Result<String, String> {
    // Artificial delay to simulate network latency
    tokio::time::sleep(Duration::from_millis(50)).await;

    // Return a deterministic mock result for demonstration
    Ok(format!(
        "[LLM] Row {} / Col {}: Generated from prompt '{}'",
        row, col, prompt
    ))
}

// ──────────────────────────────────────────────
// Tests
// ──────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    fn make_test_state() -> AppState {
        let mut db = MockDb::new();
        let grid_id = "grid-1".to_string();

        db.grids.insert(
            grid_id.clone(),
            GridMeta {
                id: grid_id.clone(),
                name: "Test Grid".into(),
                columns: vec![
                    ColumnDef {
                        key: "name".into(),
                        label: "Name".into(),
                        kind: ColumnKind::Text,
                        editable: true,
                    },
                    ColumnDef {
                        key: "email".into(),
                        label: "Email".into(),
                        kind: ColumnKind::Text,
                        editable: true,
                    },
                    ColumnDef {
                        key: "description".into(),
                        label: "Description".into(),
                        kind: ColumnKind::LlmGenerated,
                        editable: false,
                    },
                ],
                created_at: Utc::now().to_rfc3339(),
            },
        );

        db.cells.insert(grid_id.clone(), vec![]);

        AppState {
            db: Arc::new(Mutex::new(db)),
            generation_tasks: Arc::new(Mutex::new(HashMap::new())),
            config: AppConfig::default(),
        }
    }

    #[tokio::test]
    async fn test_load_grid_not_found() {
        let state = make_test_state();
        let result = load_grid(
            tauri::State::from_ref(&state),
            "nonexistent".into(),
            None,
            None,
        )
        .await;
        assert!(result.is_err());
        match result.unwrap_err() {
            GridError::GridNotFound(_) => {} // expected
            other => panic!("Expected GridNotFound, got: {:?}", other),
        }
    }

    #[tokio::test]
    async fn test_create_grid() {
        let state = make_test_state();
        let result = create_grid(
            tauri::State::from_ref(&state),
            "New Grid".into(),
            vec![ColumnDef {
                key: "col1".into(),
                label: "Column 1".into(),
                kind: ColumnKind::Text,
                editable: true,
            }],
        )
        .await;
        assert!(result.is_ok());
        let grid = result.unwrap();
        assert_eq!(grid.name, "New Grid");
        assert_eq!(grid.columns.len(), 1);
    }

    #[tokio::test]
    async fn test_create_grid_empty_name() {
        let state = make_test_state();
        let result = create_grid(
            tauri::State::from_ref(&state),
            "".into(),
            vec![ColumnDef {
                key: "col1".into(),
                label: "Column 1".into(),
                kind: ColumnKind::Text,
                editable: true,
            }],
        )
        .await;
        assert!(result.is_err());
        match result.unwrap_err() {
            GridError::Validation(_) => {} // expected
            other => panic!("Expected Validation error, got: {:?}", other),
        }
    }

    #[tokio::test]
    async fn test_create_grid_no_columns() {
        let state = make_test_state();
        let result = create_grid(
            tauri::State::from_ref(&state),
            "Grid".into(),
            vec![],
        )
        .await;
        assert!(result.is_err());
        match result.unwrap_err() {
            GridError::Validation(msg) => {
                assert!(msg.contains("at least one column"));
            }
            other => panic!("Expected Validation error, got: {:?}", other),
        }
    }

    #[tokio::test]
    async fn test_save_and_load_cell() {
        let state = make_test_state();
        let grid_id = "grid-1".to_string();
        let app = tauri::test::mock_app(tauri::test::mock_context(tauri::test::NoopAssets));

        // Save a cell
        let result = save_cell(
            tauri::State::from_ref(&state),
            app.handle().clone(),
            grid_id.clone(),
            0,
            "name".into(),
            "Alice".into(),
        )
        .await;
        assert!(result.is_ok());

        // Load the grid and verify
        let result = load_grid(
            tauri::State::from_ref(&state),
            grid_id.clone(),
            Some(0),
            Some(50),
        )
        .await;
        assert!(result.is_ok());
        let data = result.unwrap();
        assert_eq!(data.total_rows, 1);
    }

    #[tokio::test]
    async fn test_generate_and_cancel() {
        let state = make_test_state();
        let grid_id = "grid-1".to_string();
        let app = tauri::test::mock_app(tauri::test::mock_context(tauri::test::NoopAssets));

        // Start generation
        let result = generate_cells(
            tauri::State::from_ref(&state),
            app.handle().clone(),
            grid_id.clone(),
            vec![0, 1],
            vec!["description".into()],
            "Generate descriptions".into(),
            Channel::new(),
        )
        .await;
        assert!(result.is_ok());
        let task_id = result.unwrap();

        // Cancel it
        let result = cancel_generation(
            tauri::State::from_ref(&state),
            task_id.clone(),
        )
        .await;
        assert!(result.is_ok());

        // Check status
        let result = get_generation_status(
            tauri::State::from_ref(&state),
            task_id.clone(),
        )
        .await;
        assert!(result.is_ok());
        let status = result.unwrap();
        assert_eq!(status.status, "cancelled");
    }

    #[tokio::test]
    async fn test_cancel_nonexistent_task() {
        let state = make_test_state();
        let result = cancel_generation(
            tauri::State::from_ref(&state),
            "nonexistent".into(),
        )
        .await;
        assert!(result.is_err());
        match result.unwrap_err() {
            GridError::TaskNotFound(_) => {} // expected
            other => panic!("Expected TaskNotFound, got: {:?}", other),
        }
    }

    #[tokio::test]
    async fn test_generate_with_invalid_grid() {
        let state = make_test_state();
        let app = tauri::test::mock_app(tauri::test::mock_context(tauri::test::NoopAssets));

        let result = generate_cells(
            tauri::State::from_ref(&state),
            app.handle().clone(),
            "nonexistent".into(),
            vec![0],
            vec!["col".into()],
            "prompt".into(),
            Channel::new(),
        )
        .await;
        assert!(result.is_err());
        match result.unwrap_err() {
            GridError::GridNotFound(_) => {} // expected
            other => panic!("Expected GridNotFound, got: {:?}", other),
        }
    }
}
