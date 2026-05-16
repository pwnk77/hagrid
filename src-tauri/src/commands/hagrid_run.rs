//! HagridAgent run commands: preview and execute grid operations.
//!
//! These commands use the single-agent tool runtime with harness integration
//! for typed tools, schema-derived contracts, and proper status tracking.

use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::Arc;
use std::time::Instant;

use libsql::params;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, State};
use tokio::sync::Semaphore;
use uuid::Uuid;

use crate::agent::types::{AgentToolKind, CellTask, HagridRunPlan, HagridRunProgress, HagridRunStatus};
use crate::agent::{HagridAgent, summarize_json};
use crate::error::AppError;
use crate::events::{BatchedEventEmitter, CellUpdate};
use crate::graph_sync;
use crate::pipeline::{
    insert_plan_run, insert_plan_run_step, set_plan_run_status, set_plan_step_status,
    sync_pipeline_state_from_run, update_plan_run_counts, update_plan_step_counts,
    get_plan_run as db_get_plan_run,
};
use crate::plan::ExecutablePlan;
use crate::state::AppState;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HagridRunPreview {
    pub plan: HagridRunPlan,
    pub warnings: Vec<String>,
    pub can_execute: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HagridRunResult {
    pub run_id: String,
    pub grid_id: String,
    pub status: String,
    pub total_cells: i64,
    pub completed_cells: i64,
    pub failed_cells: i64,
    pub canceled_cells: i64,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PreviewHagridRunInput {
    pub grid_id: String,
    pub prompt: String,
    pub row_start: Option<i64>,
    pub row_end: Option<i64>,
    pub target_column_id: Option<String>,
    pub allow_new_columns: bool,
    pub use_context: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExecuteHagridRunInput {
    pub plan: ExecutablePlan,
}

/// Preview a HagridAgent run without executing it.
#[tauri::command(rename_all = "snake_case")]
pub async fn preview_hagrid_run(
    state: State<'_, AppState>,
    input: PreviewHagridRunInput,
) -> Result<HagridRunPreview, AppError> {
    let orch = state
        .orchestrator
        .as_ref()
        .ok_or_else(|| AppError::Config("AI router unavailable.".into()))?
        .clone();

    let db = state.db.clone();
    let agent = HagridAgent::new(db.clone(), orch);

    let conn = state.db.lock().await;
    let mut grid_rows = conn
        .query("SELECT row_count FROM grids WHERE id = ?1", params![input.grid_id.clone()])
        .await?;
    let row_count: i64 = if let Some(r) = grid_rows.next().await? {
        r.get(0)?
    } else {
        return Err(AppError::NotFound {
            entity: "grid".into(),
            id: input.grid_id,
        });
    };
    drop(conn);

    let range = crate::schema_resolver::normalize_row_range(
        row_count,
        input.row_start,
        input.row_end,
    );

    let catalog = agent
        .planning()
        .load_schema_map(&input.grid_id, range.start, range.end)
        .await?;

    let column_names: Vec<String> = catalog.iter().map(|c| c.name.clone()).collect();
    let planner_msg = agent.planning().build_planner_message(&column_names, &input.prompt);
    let draft: serde_json::Value = serde_json::from_str(&planner_msg).unwrap_or(serde_json::json!({}));

    let executable_plan = agent.planning().resolve_columns(
        &input.grid_id,
        &input.prompt,
        row_count,
        input.row_start,
        input.row_end,
        input.target_column_id.as_deref(),
        input.allow_new_columns,
        &draft,
        &catalog,
    );

    let run_id = Uuid::new_v4().to_string();
    let hagrid_plan = agent.planning().build_run_plan(&run_id, &executable_plan, input.use_context);

    let warnings: Vec<String> = executable_plan
        .warnings
        .iter()
        .filter(|w| w.blocking)
        .map(|w| w.message.clone())
        .collect();

    let can_execute = warnings.is_empty() && !hagrid_plan.cell_tasks.is_empty();

    Ok(HagridRunPreview {
        plan: hagrid_plan,
        warnings,
        can_execute,
    })
}

/// Execute a HagridAgent run with the given plan.
#[tauri::command(rename_all = "snake_case")]
pub async fn execute_hagrid_run(
    state: State<'_, AppState>,
    app: AppHandle,
    input: ExecuteHagridRunInput,
) -> Result<HagridRunResult, AppError> {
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

    let db = state.db.clone();
    let agent = HagridAgent::new(db.clone(), orch);

    let run_id = Uuid::new_v4().to_string();
    let total_rows = (plan.row_end - plan.row_start + 1).max(0);
    let estimated_total_cells = plan.estimated_calls;
    let plan_json = serde_json::to_string(&plan)?;

    let conn = state.db.lock().await;
    graph_sync::sync_graph_edges(&conn, &plan.grid_id).await?;
    graph_sync::ensure_grid_acyclic(&conn, &plan.grid_id).await?;

    insert_plan_run(
        &conn,
        &run_id,
        &plan.grid_id,
        &plan_json,
        plan.steps.len() as i64,
        estimated_total_cells,
    )
    .await?;

    let mut created_target_ids = Vec::new();
    let source_dep_ids: Vec<String> = plan
        .source_columns
        .iter()
        .filter_map(|c| c.id.clone())
        .collect();
    drop(conn);

    for col in &plan.proposed_columns {
        let col_id = agent
            .cell_ops()
            .ensure_column(
                &plan.grid_id,
                &col.name,
                &col.col_type,
                &source_dep_ids,
            )
            .await?;
        created_target_ids.push(col_id);
    }

    let conn = state.db.lock().await;
    let mut step_run_ids = Vec::new();
    for (idx, step) in plan.steps.iter().enumerate() {
        let step_targets = get_step_target_ids(&plan, &created_target_ids, &step.target_column_ids);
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

    let planning_input = serde_json::json!({ "prompt": plan.prompt, "rows": total_rows });
    let planning_summary = format!("Plan {} rows for grid {}", total_rows, plan.grid_id);
    let planning_tool_id = agent
        .record_tool_call_with_summary(
            &run_id,
            "plan_grid_run",
            AgentToolKind::Planning,
            &planning_input,
            Some(&planning_summary),
        )
        .await?;
    agent.start_tool_call(&planning_tool_id).await?;
    let planning_start = Instant::now();
    
    let planning_output = serde_json::json!({
        "steps": plan.steps.len(),
        "estimatedCells": estimated_total_cells,
        "targetColumns": plan.target_columns.len()
    });
    let planning_duration = planning_start.elapsed().as_millis() as i64;
    let planning_output_summary = format!("{} steps, {} cells", plan.steps.len(), estimated_total_cells);
    agent
        .complete_tool_call_with_summary(
            &planning_tool_id,
            &planning_output,
            planning_duration,
            Some(&planning_output_summary),
        )
        .await?;

    let _ = app.emit(
        "hagrid:run-started",
        serde_json::json!({
            "runId": run_id,
            "gridId": plan.grid_id,
            "totalCells": estimated_total_cells,
            "status": "planning"
        }),
    );

    let conn = state.db.lock().await;
    let workers: usize = crate::commands::settings::read_setting_display(&conn, "concurrent_workers")
        .await?
        .and_then(|s| s.parse::<i64>().ok())
        .unwrap_or(4)
        .clamp(1, 32) as usize;
    let model = crate::commands::settings::read_json_string_setting(
        &conn,
        "default_model",
        "openai/gpt-4o-mini",
    )
    .await?;
    let provider = crate::commands::settings::read_json_string_setting(&conn, "provider", "openrouter").await?;
    drop(conn);

    let use_context = plan.warnings.iter().any(|w| w.code == "context_enabled");
    let sem = Arc::new(Semaphore::new(workers));
    let completed_cells = Arc::new(AtomicI64::new(0));
    let failed_cells = Arc::new(AtomicI64::new(0));
    let canceled_cells = Arc::new(AtomicI64::new(0));
    let mut completed_steps: i64 = 0;
    let mut run_failed: Option<String> = None;
    
    let mut batch_emitter = BatchedEventEmitter::new(app.clone(), plan.grid_id.clone(), run_id.clone())
        .with_batch_size(15);

    let retrieval_tool_id: Option<String> = if use_context {
        let retrieval_input = serde_json::json!({ "prompt": plan.prompt, "gridId": plan.grid_id });
        let retrieval_summary = format!("Retrieve context for: {}", summarize_json(&serde_json::json!(plan.prompt), 50));
        let tid = agent
            .record_tool_call_with_summary(
                &run_id,
                "retrieve_context",
                AgentToolKind::Retrieval,
                &retrieval_input,
                Some(&retrieval_summary),
            )
            .await?;
        agent.start_tool_call(&tid).await?;
        Some(tid)
    } else {
        None
    };

    let retrieval_start = Instant::now();
    
    let _ = app.emit(
        "hagrid:run-progress",
        serde_json::json!({
            "runId": run_id,
            "gridId": plan.grid_id,
            "phase": "generating",
            "completedCells": 0,
            "totalCells": estimated_total_cells
        }),
    );
    
    for (idx, step) in plan.steps.iter().enumerate() {
        let step_id = step_run_ids
            .get(idx)
            .ok_or_else(|| AppError::Internal("step/run mapping mismatch".into()))?
            .clone();
        let targets = get_step_target_ids(&plan, &created_target_ids, &step.target_column_ids);
        if targets.is_empty() {
            run_failed = Some(format!("Step '{}' has no target column.", step.id));
            break;
        }
        let step_total = total_rows * (targets.len() as i64);

        let conn = state.db.lock().await;
        set_plan_step_status(&conn, &step_id, "running", None, true, false).await?;
        drop(conn);

        let mut step_completed = 0_i64;
        let mut step_failed = 0_i64;
        let mut scheduled_cells = 0_i64;

        let cell_tasks: Vec<CellTask> = (plan.row_start..=plan.row_end)
            .flat_map(|row| {
                targets.iter().map(move |cid| CellTask {
                    row_index: row,
                    column_id: cid.clone(),
                    column_name: String::new(),
                    column_type: "string".to_string(),
                    prompt_template: step.prompt_template.clone(),
                    source_column_ids: step.source_column_ids.clone(),
                })
            })
            .collect();

        let mut canceled = false;
        for chunk in cell_tasks.chunks(workers) {
            if state.canceled_plan_runs.lock().await.contains(&run_id) {
                canceled = true;
                break;
            }
            let mut join_set = tokio::task::JoinSet::new();
            for task in chunk {
                if state.canceled_plan_runs.lock().await.contains(&run_id) {
                    canceled = true;
                    break;
                }
                scheduled_cells += 1;
                let permit = sem
                    .clone()
                    .acquire_owned()
                    .await
                    .map_err(|e| AppError::Internal(e.to_string()))?;

                let agent_clone = HagridAgent::new(state.db.clone(), state.orchestrator.as_ref().unwrap().clone());
                let task_clone = task.clone();
                let grid_id = plan.grid_id.clone();
                let model_clone = model.clone();
                let provider_clone = provider.clone();

                let rag_snippet: Option<String> = if use_context {
                    let bundle = agent_clone
                        .retrieval()
                        .retrieve_for_grid(&grid_id, &task_clone.prompt_template, 5)
                        .await
                        .ok()
                        .flatten();
                    bundle.map(|b| b.rag_snippet)
                } else {
                    None
                };

                join_set.spawn(async move {
                    let _permit = permit;
                    agent_clone
                        .cell_ops()
                        .generate_cell(
                            &task_clone,
                            &grid_id,
                            &model_clone,
                            &provider_clone,
                            0.7,
                            rag_snippet.as_deref(),
                        )
                        .await
                });
            }

            while let Some(out) = join_set.join_next().await {
                match out {
                    Ok(Ok(result)) => {
                        if result.status == "error" {
                            step_failed += 1;
                            failed_cells.fetch_add(1, Ordering::SeqCst);
                        } else {
                            step_completed += 1;
                            let run_done = completed_cells.fetch_add(1, Ordering::SeqCst) + 1;
                            let _ = app.emit(
                                "hagrid:run-progress",
                                serde_json::json!({
                                    "runId": run_id,
                                    "gridId": plan.grid_id,
                                    "phase": "generating",
                                    "completedCells": run_done,
                                    "failedCells": failed_cells.load(Ordering::SeqCst),
                                    "totalCells": estimated_total_cells
                                }),
                            );
                            
                            batch_emitter.queue(CellUpdate {
                                cell_id: result.cell_id.clone(),
                                row_index: result.row_index,
                                column_id: result.column_id.clone(),
                                value: result.value.clone(),
                                status: result.status.clone(),
                                validation_status: result.validation_status.clone(),
                                confidence: result.confidence,
                                token_count: result.token_count,
                                cost_usd: result.cost_usd,
                            });
                            
                            let _ = app.emit(
                                "hagrid:cell-updated",
                                serde_json::json!({
                                    "gridId": plan.grid_id,
                                    "rowIndex": result.row_index,
                                    "columnId": result.column_id,
                                    "value": result.value,
                                    "status": result.status,
                                    "validationStatus": result.validation_status,
                                    "confidence": result.confidence,
                                    "tokenCost": result.cost_usd
                                }),
                            );
                        }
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
            set_plan_step_status(&conn, &step_id, "failed", Some("One or more cells failed."), false, true).await?;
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

        if canceled {
            break;
        }
    }

    batch_emitter.flush();
    
    if let Some(ref tid) = retrieval_tool_id {
        let retrieval_duration = retrieval_start.elapsed().as_millis() as i64;
        let retrieval_output = serde_json::json!({
            "contextUsed": use_context,
            "completedCells": completed_cells.load(Ordering::SeqCst)
        });
        let _ = agent.complete_tool_call_with_summary(
            tid,
            &retrieval_output,
            retrieval_duration,
            Some("Context retrieval completed"),
        ).await;
    }
    
    let was_canceled = state.canceled_plan_runs.lock().await.remove(&run_id);

    let conn = state.db.lock().await;
    let final_status = if let Some(err) = run_failed {
        set_plan_run_status(&conn, &run_id, "failed", Some(&err), true).await?;
        "failed"
    } else if was_canceled {
        set_plan_run_status(&conn, &run_id, "canceled", None, true).await?;
        "canceled"
    } else if failed_cells.load(Ordering::SeqCst) > 0 {
        set_plan_run_status(&conn, &run_id, "failed", Some("One or more steps failed."), true).await?;
        "failed"
    } else {
        set_plan_run_status(&conn, &run_id, "completed", None, true).await?;
        "completed"
    };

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
    }
    drop(conn);

    let _ = app.emit(
        &format!("hagrid:run-{}", final_status),
        serde_json::json!({
            "runId": run_id,
            "gridId": plan.grid_id,
            "status": final_status,
            "completedCells": completed_cells.load(Ordering::SeqCst),
            "failedCells": failed_cells.load(Ordering::SeqCst),
            "canceledCells": canceled_cells.load(Ordering::SeqCst),
            "totalCells": estimated_total_cells
        }),
    );

    Ok(HagridRunResult {
        run_id,
        grid_id: plan.grid_id,
        status: final_status.to_string(),
        total_cells: estimated_total_cells,
        completed_cells: completed_cells.load(Ordering::SeqCst),
        failed_cells: failed_cells.load(Ordering::SeqCst),
        canceled_cells: canceled_cells.load(Ordering::SeqCst),
    })
}

/// Get the HagridAgent run status.
#[tauri::command(rename_all = "snake_case")]
pub async fn get_hagrid_run(
    state: State<'_, AppState>,
    run_id: String,
) -> Result<HagridRunProgress, AppError> {
    let conn = state.db.lock().await;
    let run = db_get_plan_run(&conn, &run_id).await?.ok_or_else(|| AppError::NotFound {
        entity: "run".into(),
        id: run_id.clone(),
    })?;

    let mut tool_count_rows = conn
        .query(
            "SELECT COUNT(*) FROM agent_tool_calls WHERE run_id = ?1",
            params![run_id.clone()],
        )
        .await?;
    let tool_calls_count: i64 = if let Some(r) = tool_count_rows.next().await? {
        r.get(0)?
    } else {
        0
    };

    Ok(HagridRunProgress {
        run_id: run.id,
        grid_id: run.grid_id,
        status: HagridRunStatus::from_str(&run.status).unwrap_or(HagridRunStatus::Planning),
        phase: run.status.clone(),
        total_cells: run.total_cells,
        completed_cells: run.completed_cells,
        failed_cells: run.failed_cells,
        canceled_cells: run.canceled_cells,
        tool_calls_count,
    })
}

/// Cancel a HagridAgent run.
#[tauri::command(rename_all = "snake_case")]
pub async fn cancel_hagrid_run(
    state: State<'_, AppState>,
    run_id: String,
) -> Result<(), AppError> {
    {
        let mut cancel_set = state.canceled_plan_runs.lock().await;
        cancel_set.insert(run_id.clone());
    }
    let conn = state.db.lock().await;
    if let Some(run) = db_get_plan_run(&conn, &run_id).await? {
        if run.status == "running" {
            set_plan_run_status(&conn, &run_id, "running", Some("Cancellation requested."), false).await?;
        }
    }
    Ok(())
}

fn get_step_target_ids(plan: &ExecutablePlan, created_ids: &[String], raw_ids: &[String]) -> Vec<String> {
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
