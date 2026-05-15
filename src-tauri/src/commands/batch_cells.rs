//! Multi-row generation (P2-4): bounded Tokio concurrency + cycle guard.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

use serde::Deserialize;
use serde_json::json;
use tauri::{AppHandle, Emitter, State};
use tokio::sync::Semaphore;

use crate::commands::single_cell::run_single_cell_generation;
use crate::commands::types::SingleCellGenerationRequest;
use crate::error::AppError;
use crate::graph_sync;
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
        .ok_or_else(|| AppError::Config("AI router unavailable.".into()))?
        .clone();

    if request.prompt.trim().is_empty() {
        return Err(AppError::Validation("Prompt cannot be empty".into()));
    }
    if request.row_end < request.row_start {
        return Err(AppError::Validation("row_end must be >= row_start".into()));
    }

    state.cancel_generation.store(false, Ordering::SeqCst);

    let conn = state.db.lock().await;
    graph_sync::sync_graph_edges(&conn, &request.grid_id).await?;
    graph_sync::ensure_grid_acyclic(&conn, &request.grid_id).await?;
    let workers: i64 = crate::commands::settings::read_setting_display(&conn, "concurrent_workers")
        .await?
        .and_then(|s| s.parse().ok())
        .unwrap_or(4);
    drop(conn);

    let workers = (workers.clamp(1, 32)) as usize;
    let sem = Arc::new(Semaphore::new(workers));
    let total = (request.row_end - request.row_start + 1) as u32;
    let done_counter = Arc::new(AtomicU32::new(0));

    let rows: Vec<i64> = (request.row_start..=request.row_end).collect();
    for chunk in rows.chunks(workers) {
        if state.cancel_generation.load(Ordering::SeqCst) {
            break;
        }
        let mut chunk_set = tokio::task::JoinSet::new();
        for &row in chunk {
            let permit = sem
                .clone()
                .acquire_owned()
                .await
                .map_err(|e| AppError::Internal(e.to_string()))?;
            let st = state.inner().clone();
            let app_c = app.clone();
            let orch_c = orch.clone();
            let gid = request.grid_id.clone();
            let cid = request.column_id.clone();
            let prompt = request.prompt.clone();
            let model = request.model.clone();
            let temp = request.temperature;
            let uc = request.use_context;
            let done_counter_c = done_counter.clone();

            chunk_set.spawn(async move {
                let _permit = permit;
                let cell_req = SingleCellGenerationRequest {
                    grid_id: gid.clone(),
                    row_index: row,
                    column_id: cid,
                    prompt,
                    model,
                    temperature: temp,
                    use_context: uc,
                };
                let ok = run_single_cell_generation(orch_c.as_ref(), &st, &app_c, cell_req)
                    .await
                    .is_ok();
                if ok {
                    let n = done_counter_c.fetch_add(1, Ordering::SeqCst) + 1;
                    let _ = app_c.emit(
                        "hagrid:batch-progress",
                        json!({
                            "gridId": gid,
                            "completed": n,
                            "total": total,
                        }),
                    );
                }
            });
        }
        while chunk_set.join_next().await.is_some() {}
    }

    Ok(done_counter.load(Ordering::SeqCst))
}

#[tauri::command(rename_all = "snake_case")]
pub async fn cancel_generation(state: State<'_, AppState>) -> Result<(), AppError> {
    state.cancel_generation.store(true, Ordering::SeqCst);
    Ok(())
}
