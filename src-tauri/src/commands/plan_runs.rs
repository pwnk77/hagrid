//! Execute and monitor typed grid prompt plans.

use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::Arc;

use libsql::params;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, State};
use tokio::sync::Semaphore;
use uuid::Uuid;

use crate::commands::single_cell::run_single_cell_generation;
use crate::commands::types::SingleCellGenerationRequest;
use crate::error::AppError;
use crate::graph_sync;
use crate::pipeline::{
    get_plan_run as db_get_plan_run, insert_plan_run, insert_plan_run_step, list_plan_run_steps,
    list_plan_runs as db_list_plan_runs,
    set_plan_run_status, set_plan_step_status, sync_pipeline_state_from_run, topologically_order_steps,
    update_plan_run_counts, update_plan_step_counts, PlanRunRow, PlanRunStepRow,
};
use crate::plan::{ExecutablePlan, PlanColumnRef};
use crate::state::AppState;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanRunDetail {
    pub run: PlanRunRow,
    pub steps: Vec<PlanRunStepRow>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExecuteGridPromptPlanInput {
    pub plan: ExecutablePlan,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CancelPlanRunInput {
    pub run_id: String,
}

fn plan_uses_context(plan: &ExecutablePlan) -> bool {
    plan.warnings.iter().any(|w| w.code == "context_enabled")
}

async fn ensure_column_exists(
    conn: &libsql::Connection,
    grid_id: &str,
    col: &PlanColumnRef,
    depends_on: &[String],
) -> Result<String, AppError> {
    if let Some(id) = &col.id {
        return Ok(id.clone());
    }
    let mut rows = conn
        .query(
            "SELECT id FROM columns WHERE grid_id = ?1 AND lower(name) = lower(?2) LIMIT 1",
            params![grid_id.to_string(), col.name.clone()],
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
            col.name.clone(),
            col.col_type.clone(),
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

fn step_target_ids(plan: &ExecutablePlan, created_ids: &[String], raw_ids: &[String]) -> Vec<String> {
    if raw_ids.is_empty() {
        if let Some(id) = plan.target_columns.iter().find_map(|c| c.id.clone()) {
            return vec![id];
        }
        if let Some(id) = created_ids.first() {
            return vec![id.clone()];
        }
        return vec![];
    }
    raw_ids
        .iter()
        .filter_map(|id| {
            if id == "__proposed__" {
                created_ids.first().cloned()
            } else {
                Some(id.clone())
            }
        })
        .collect()
}

#[tauri::command(rename_all = "snake_case")]
pub async fn execute_grid_prompt_plan(
    state: State<'_, AppState>,
    app: AppHandle,
    input: ExecuteGridPromptPlanInput,
) -> Result<PlanRunDetail, AppError> {
    let orch = state
        .orchestrator
        .as_ref()
        .ok_or_else(|| AppError::Config("AI router unavailable.".into()))?
        .clone();
    let plan = input.plan;
    if plan.version != 1 {
        return Err(AppError::Validation(format!(
            "Unsupported plan version: {}",
            plan.version
        )));
    }
    if plan.row_end < plan.row_start {
        return Err(AppError::Validation("Plan row range is invalid.".into()));
    }
    if plan.warnings.iter().any(|w| w.blocking) {
        return Err(AppError::Validation(
            "Plan has blocking warnings; resolve before execution.".into(),
        ));
    }

    let ordered_steps = if plan.steps.is_empty() {
        return Err(AppError::Validation("Plan has no executable steps.".into()));
    } else {
        topologically_order_steps(&plan.steps)?
    };
    let run_id = Uuid::new_v4().to_string();
    let total_rows = (plan.row_end - plan.row_start + 1).max(0);
    let estimated_total_cells: i64 = ordered_steps
        .iter()
        .map(|s| total_rows * (s.target_column_ids.len() as i64).max(1))
        .sum();
    let plan_json = serde_json::to_string(&plan)?;

    let conn = state.db.lock().await;
    graph_sync::sync_graph_edges(&conn, &plan.grid_id).await?;
    graph_sync::ensure_grid_acyclic(&conn, &plan.grid_id).await?;
    insert_plan_run(
        &conn,
        &run_id,
        &plan.grid_id,
        &plan_json,
        ordered_steps.len() as i64,
        estimated_total_cells,
    )
    .await?;

    let mut created_target_ids = Vec::new();
    let source_dep_ids: Vec<String> = plan
        .source_columns
        .iter()
        .filter_map(|c| c.id.clone())
        .collect();
    for col in &plan.proposed_columns {
        let id = ensure_column_exists(&conn, &plan.grid_id, col, &source_dep_ids).await?;
        created_target_ids.push(id);
    }

    let mut step_run_ids = Vec::new();
    for (idx, step) in ordered_steps.iter().enumerate() {
        let step_targets = step_target_ids(&plan, &created_target_ids, &step.target_column_ids);
        let total_cells = total_rows * (step_targets.len() as i64).max(1);
        let sid = Uuid::new_v4().to_string();
        insert_plan_run_step(
            &conn,
            &sid,
            &run_id,
            idx as i64,
            step_targets.first().map(String::as_str),
            total_cells,
        )
        .await?;
        step_run_ids.push(sid);
    }

    if let Some(run_row) = db_get_plan_run(&conn, &run_id).await? {
        sync_pipeline_state_from_run(&conn, &run_row).await?;
    }

    drop(conn);

    {
        let mut cancel_set = state.canceled_plan_runs.lock().await;
        cancel_set.remove(&run_id);
    }

    let _ = app.emit(
        "hagrid:plan-run-started",
        serde_json::json!({
            "runId": run_id,
            "gridId": plan.grid_id,
            "totalSteps": ordered_steps.len(),
            "totalCells": estimated_total_cells
        }),
    );

    let conn = state.db.lock().await;
    let workers: usize = crate::commands::settings::read_setting_display(&conn, "concurrent_workers")
        .await?
        .and_then(|s| s.parse::<i64>().ok())
        .unwrap_or(4)
        .clamp(1, 32) as usize;
    drop(conn);
    let sem = Arc::new(Semaphore::new(workers));
    let completed_cells = Arc::new(AtomicI64::new(0));
    let failed_cells = Arc::new(AtomicI64::new(0));
    let canceled_cells = Arc::new(AtomicI64::new(0));
    let mut completed_steps: i64 = 0;
    let mut run_failed: Option<String> = None;
    let use_context = plan_uses_context(&plan);

    for (idx, step) in ordered_steps.iter().enumerate() {
        let step_id = step_run_ids
            .get(idx)
            .ok_or_else(|| AppError::Internal("step/run mapping mismatch".into()))?
            .clone();
        let targets = step_target_ids(&plan, &created_target_ids, &step.target_column_ids);
        if targets.is_empty() {
            run_failed = Some(format!("Step '{}' has no target column.", step.id));
            break;
        }
        let step_total = total_rows * (targets.len() as i64);

        let conn = state.db.lock().await;
        set_plan_step_status(&conn, &step_id, "running", None, true, false).await?;
        drop(conn);
        let _ = app.emit(
            "hagrid:plan-run-step-progress",
            serde_json::json!({
                "runId": run_id,
                "gridId": plan.grid_id,
                "stepId": step.id,
                "stepIndex": idx,
                "targetColumnId": targets.first(),
                "completedCells": 0,
                "failedCells": 0,
                "totalCells": step_total,
                "status": "running"
            }),
        );

        let mut step_completed = 0_i64;
        let mut step_failed = 0_i64;
        let mut scheduled_cells = 0_i64;
        let cells: Vec<(i64, String)> = (plan.row_start..=plan.row_end)
            .flat_map(|row| targets.iter().cloned().map(move |cid| (row, cid)))
            .collect();

        let mut canceled = false;
        for chunk in cells.chunks(workers) {
            if state
                .canceled_plan_runs
                .lock()
                .await
                .contains(&run_id)
            {
                canceled = true;
                break;
            }
            let mut join_set = tokio::task::JoinSet::new();
            for (row, cid) in chunk {
                if state
                    .canceled_plan_runs
                    .lock()
                    .await
                    .contains(&run_id)
                {
                    canceled = true;
                    break;
                }
                scheduled_cells += 1;
                let permit = sem
                    .clone()
                    .acquire_owned()
                    .await
                    .map_err(|e| AppError::Internal(e.to_string()))?;
                let app_c = app.clone();
                let st = state.inner().clone();
                let orch_c = orch.clone();
                let req = SingleCellGenerationRequest {
                    grid_id: plan.grid_id.clone(),
                    row_index: *row,
                    column_id: cid.clone(),
                    prompt: step.prompt_template.clone(),
                    model: Some(plan.preflight.model.clone()),
                    temperature: Some(0.7),
                    use_context: Some(use_context),
                };
                join_set.spawn(async move {
                    let _permit = permit;
                    run_single_cell_generation(orch_c.as_ref(), &st, &app_c, req)
                        .await
                        .map(|_| ())
                });
            }
            while let Some(out) = join_set.join_next().await {
                match out {
                    Ok(Ok(())) => {
                        step_completed += 1;
                        let run_done = completed_cells.fetch_add(1, Ordering::SeqCst) + 1;
                        let _ = app.emit(
                            "hagrid:plan-run-progress",
                            serde_json::json!({
                                "runId": run_id,
                                "gridId": plan.grid_id,
                                "completedCells": run_done,
                                "failedCells": failed_cells.load(Ordering::SeqCst),
                                "canceledCells": canceled_cells.load(Ordering::SeqCst),
                                "totalCells": estimated_total_cells,
                                "currentStepIndex": idx,
                                "status": "running"
                            }),
                        );
                    }
                    _ => {
                        step_failed += 1;
                        failed_cells.fetch_add(1, Ordering::SeqCst);
                    }
                }
            }
            if canceled {
                break;
            }
        }
        if canceled {
            let unscheduled = step_total.saturating_sub(scheduled_cells);
            canceled_cells.fetch_add(unscheduled, Ordering::SeqCst);
        }

        let conn = state.db.lock().await;
        update_plan_step_counts(&conn, &step_id, step_completed, step_failed).await?;
        if canceled {
            set_plan_step_status(&conn, &step_id, "canceled", None, false, true).await?;
        } else if step_failed > 0 {
            set_plan_step_status(
                &conn,
                &step_id,
                "failed",
                Some("One or more cells failed."),
                false,
                true,
            )
            .await?;
        } else {
            set_plan_step_status(&conn, &step_id, "completed", None, false, true).await?;
            completed_steps += 1;
        }
        update_plan_run_counts(
            &conn,
            &run_id,
            completed_steps,
            completed_cells.load(Ordering::SeqCst),
            failed_cells.load(Ordering::SeqCst),
            canceled_cells.load(Ordering::SeqCst),
        )
        .await?;
        drop(conn);

        let _ = app.emit(
            "hagrid:plan-run-step-progress",
            serde_json::json!({
                "runId": run_id,
                "gridId": plan.grid_id,
                "stepId": step.id,
                "stepIndex": idx,
                "targetColumnId": targets.first(),
                "completedCells": step_completed,
                "failedCells": step_failed,
                "totalCells": step_total,
                "status": if canceled { "canceled" } else if step_failed > 0 { "failed" } else { "completed" }
            }),
        );

        if canceled {
            break;
        }
    }

    let was_canceled = state
        .canceled_plan_runs
        .lock()
        .await
        .remove(&run_id);

    let conn = state.db.lock().await;
    if let Some(err) = run_failed {
        set_plan_run_status(&conn, &run_id, "failed", Some(&err), true).await?;
    } else if was_canceled {
        set_plan_run_status(&conn, &run_id, "canceled", None, true).await?;
    } else if failed_cells.load(Ordering::SeqCst) > 0 {
        set_plan_run_status(
            &conn,
            &run_id,
            "failed",
            Some("One or more steps failed."),
            true,
        )
        .await?;
    } else {
        set_plan_run_status(&conn, &run_id, "completed", None, true).await?;
    }
    update_plan_run_counts(
        &conn,
        &run_id,
        completed_steps,
        completed_cells.load(Ordering::SeqCst),
        failed_cells.load(Ordering::SeqCst),
        canceled_cells.load(Ordering::SeqCst),
    )
    .await?;
    if let Some(run_row) = db_get_plan_run(&conn, &run_id).await? {
        sync_pipeline_state_from_run(&conn, &run_row).await?;
        let terminal_event = match run_row.status.as_str() {
            "completed" => "hagrid:plan-run-completed",
            "canceled" => "hagrid:plan-run-canceled",
            _ => "hagrid:plan-run-failed",
        };
        let _ = app.emit(
            terminal_event,
            serde_json::json!({
                "runId": run_row.id,
                "gridId": run_row.grid_id,
                "status": run_row.status,
                "completedCells": run_row.completed_cells,
                "failedCells": run_row.failed_cells,
                "canceledCells": run_row.canceled_cells,
                "totalCells": run_row.total_cells
            }),
        );
    }
    drop(conn);

    get_plan_run(state, run_id).await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn get_plan_run(
    state: State<'_, AppState>,
    run_id: String,
) -> Result<PlanRunDetail, AppError> {
    let conn = state.db.lock().await;
    let run = db_get_plan_run(&conn, &run_id).await?.ok_or_else(|| AppError::NotFound {
        entity: "plan_run".into(),
        id: run_id.clone(),
    })?;
    let steps = list_plan_run_steps(&conn, &run_id).await?;
    Ok(PlanRunDetail { run, steps })
}

#[tauri::command(rename_all = "snake_case")]
pub async fn list_plan_runs(
    state: State<'_, AppState>,
    grid_id: String,
    limit: Option<i64>,
) -> Result<Vec<PlanRunRow>, AppError> {
    let conn = state.db.lock().await;
    db_list_plan_runs(&conn, &grid_id, limit.unwrap_or(20).clamp(1, 100)).await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn cancel_plan_run(
    state: State<'_, AppState>,
    input: CancelPlanRunInput,
) -> Result<(), AppError> {
    {
        let mut cancel_set = state.canceled_plan_runs.lock().await;
        cancel_set.insert(input.run_id.clone());
    }
    let conn = state.db.lock().await;
    if let Some(run) = db_get_plan_run(&conn, &input.run_id).await? {
        if run.status == "running" {
            set_plan_run_status(
                &conn,
                &input.run_id,
                "running",
                Some("Cancellation requested."),
                false,
            )
            .await?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plan::{PlanOperation, PlanPreflight, PlanStep, PlanWarning};

    fn sample_plan() -> ExecutablePlan {
        ExecutablePlan {
            version: 1,
            grid_id: "g".into(),
            prompt: "p".into(),
            operation: PlanOperation::Generate,
            row_start: 0,
            row_end: 1,
            source_columns: vec![],
            target_columns: vec![PlanColumnRef {
                id: Some("c1".into()),
                name: "C1".into(),
                col_type: "string".into(),
                exists: true,
            }],
            proposed_columns: vec![],
            steps: vec![PlanStep {
                id: "s1".into(),
                operation: PlanOperation::Generate,
                prompt_template: "p".into(),
                source_column_ids: vec![],
                target_column_ids: vec!["c1".into()],
                depends_on_step_ids: vec![],
            }],
            warnings: vec![],
            estimated_calls: 2,
            preflight: PlanPreflight {
                row_count: 2,
                target_count: 1,
                total_cell_calls: 2,
                provider: "openrouter".into(),
                model: "m".into(),
                cost_limit_usd: 10.0,
                spent_usd: 0.0,
                estimated_cost_usd: 0.1,
                budget_warning: false,
            },
        }
    }

    #[test]
    fn maps_proposed_placeholder_to_created_column() {
        let plan = sample_plan();
        let mapped = step_target_ids(&plan, &["new-col".into()], &["__proposed__".into()]);
        assert_eq!(mapped, vec!["new-col".to_string()]);
    }

    #[test]
    fn detects_context_flag_from_plan_warnings() {
        let mut plan = sample_plan();
        assert!(!plan_uses_context(&plan));
        plan.warnings.push(PlanWarning {
            code: "context_enabled".into(),
            message: "on".into(),
            blocking: false,
            suggestion: None,
        });
        assert!(plan_uses_context(&plan));
    }
}
