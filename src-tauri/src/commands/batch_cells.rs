//! Multi-row generation (P2-4 subset): sequential runs sharing [`super::single_cell::run_single_cell_generation`].

use std::sync::atomic::Ordering;

use serde::Deserialize;
use tauri::{AppHandle, State};

use crate::commands::single_cell::run_single_cell_generation;
use crate::commands::types::SingleCellGenerationRequest;
use crate::error::AppError;
use crate::state::AppState;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GenerateCellsRequest {
    pub grid_id: String,
    pub column_id: String,
    pub row_start: i64,
    pub row_end: i64,
    pub prompt: String,
    pub model: Option<String>,
    pub temperature: Option<f32>,
    pub use_context: Option<bool>,
}

#[tauri::command(rename_all = "snake_case")]
pub async fn generate_cells(
    state: State<'_, AppState>,
    app: AppHandle,
    request: GenerateCellsRequest,
) -> Result<u32, AppError> {
    let orch = state
        .orchestrator
        .as_ref()
        .ok_or_else(|| AppError::Config("OPENROUTER_API_KEY not set — AI generation disabled.".into()))?;

    if request.prompt.trim().is_empty() {
        return Err(AppError::Validation("Prompt cannot be empty".into()));
    }
    if request.row_end < request.row_start {
        return Err(AppError::Validation("row_end must be >= row_start".into()));
    }

    state
        .cancel_generation
        .store(false, Ordering::SeqCst);

    let mut completed: u32 = 0;
    for row in request.row_start..=request.row_end {
        if state.cancel_generation.load(Ordering::SeqCst) {
            break;
        }
        let cell_req = SingleCellGenerationRequest {
            grid_id: request.grid_id.clone(),
            row_index: row,
            column_id: request.column_id.clone(),
            prompt: request.prompt.clone(),
            model: request.model.clone(),
            temperature: request.temperature,
            use_context: request.use_context,
        };
        match run_single_cell_generation(orch.as_ref(), &state, &app, cell_req).await {
            Ok(_) => completed += 1,
            Err(e) => log::warn!("batch row {} skipped: {}", row, e),
        }
    }

    Ok(completed)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn cancel_generation(state: State<'_, AppState>) -> Result<(), AppError> {
    state.cancel_generation.store(true, Ordering::SeqCst);
    Ok(())
}
