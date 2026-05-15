//! Plan preview and target-column confirmation commands.

use libsql::params;
use serde::Serialize;
use serde_json::Value;
use tauri::State;
use uuid::Uuid;

use crate::commands::settings::{read_json_string_setting, read_setting_display};
use crate::error::AppError;
use crate::mentions;
use crate::plan::{ExecutablePlan, PlanColumnRef};
use crate::planner;
use crate::schema_resolver;
use crate::state::AppState;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfirmedPlanColumn {
    pub column: PlanColumnRef,
    pub created: bool,
}

fn budget_warning(spent_usd: f64, estimated_cost_usd: f64, cost_limit_usd: f64) -> bool {
    spent_usd + estimated_cost_usd > cost_limit_usd
}

#[tauri::command(rename_all = "snake_case")]
pub async fn preview_grid_prompt_plan(
    state: State<'_, AppState>,
    grid_id: String,
    prompt: String,
    row_start: Option<i64>,
    row_end: Option<i64>,
    target_column_id: Option<String>,
    allow_new_columns: Option<bool>,
    use_context: Option<bool>,
) -> Result<ExecutablePlan, AppError> {
    let allow_new_columns = allow_new_columns.unwrap_or(false);
    let use_context = use_context.unwrap_or(false);

    let conn = state.db.lock().await;
    let mut grid_rows = conn
        .query(
            "SELECT row_count FROM grids WHERE id = ?1",
            params![grid_id.clone()],
        )
        .await?;
    let grid_row = grid_rows
        .next()
        .await?
        .ok_or_else(|| AppError::NotFound {
            entity: "grid".into(),
            id: grid_id.clone(),
        })?;
    let grid_row_count: i64 = grid_row.get(0)?;

    let provider = read_json_string_setting(&conn, "provider", "openrouter").await?;
    let model = read_json_string_setting(&conn, "default_model", "openai/gpt-4o-mini").await?;
    let cost_limit_usd = read_setting_display(&conn, "cost_limit_usd")
        .await?
        .and_then(|v| v.parse::<f64>().ok())
        .unwrap_or(10.0);
    let mut spent_rows = conn
        .query(
            "SELECT COALESCE(SUM(cost_usd), 0.0) FROM generation_log WHERE grid_id = ?1",
            params![grid_id.clone()],
        )
        .await?;
    let spent_usd: f64 = if let Some(r) = spent_rows.next().await? {
        r.get(0)?
    } else {
        0.0
    };
    let mut avg_rows = conn
        .query(
            "SELECT COALESCE(AVG(cost_usd / NULLIF(cells_affected, 0)), 0.01)
             FROM generation_log
             WHERE grid_id = ?1 AND cost_usd IS NOT NULL AND cells_affected > 0",
            params![grid_id.clone()],
        )
        .await?;
    let avg_cost_per_cell: f64 = if let Some(r) = avg_rows.next().await? {
        r.get(0)?
    } else {
        0.01
    };

    let range = schema_resolver::normalize_row_range(grid_row_count, row_start, row_end);
    let catalog = schema_resolver::load_column_catalog(
        &conn,
        &grid_id,
        range.start.max(0),
        range.end.max(0),
    )
    .await?;
    let column_names: Vec<String> = catalog.iter().map(|c| c.name.clone()).collect();
    drop(conn);

    let mut draft: Value = Value::Object(Default::default());
    let mut planner_warning: Option<String> = None;
    if let Some(orch) = state.orchestrator.as_ref() {
        let tpl = mentions::to_double_brace_planner(&prompt, &column_names);
        let user = planner::planner_user_message(&column_names, &prompt, &tpl);
        let system = planner::planner_system_prompt();
        match orch
            .llm
            .chat_completion(&provider, &model, system, &user, 0.2, 1024)
            .await
        {
            Ok((text, _, _, _)) => match serde_json::from_str::<Value>(&text) {
                Ok(parsed) => draft = parsed,
                Err(err) => {
                    planner_warning = Some(format!("Planner response JSON parse failed: {}", err))
                }
            },
            Err(err) => planner_warning = Some(format!("Planner draft failed: {}", err)),
        }
    } else {
        planner_warning = Some("Planner model unavailable; using deterministic resolver only.".into());
    }

    let mut plan = schema_resolver::build_executable_plan(
        &grid_id,
        &prompt,
        &range,
        target_column_id.as_deref(),
        allow_new_columns,
        &draft,
        &catalog,
    );
    plan.preflight.provider = provider;
    plan.preflight.model = model;
    plan.preflight.cost_limit_usd = cost_limit_usd;
    plan.preflight.spent_usd = spent_usd;
    plan.preflight.estimated_cost_usd = avg_cost_per_cell * (plan.estimated_calls as f64);
    plan.preflight.budget_warning =
        budget_warning(spent_usd, plan.preflight.estimated_cost_usd, cost_limit_usd);
    if plan.preflight.budget_warning {
        plan.warnings.push(crate::plan::PlanWarning {
            code: "budget_risk".into(),
            message: format!(
                "Estimated run may exceed cost limit ({:.2} spent + {:.2} estimated > {:.2}).",
                spent_usd, plan.preflight.estimated_cost_usd, cost_limit_usd
            ),
            blocking: false,
            suggestion: Some("Reduce row range, lower target count, or raise cost limit.".into()),
        });
    }
    if use_context {
        plan.warnings.push(crate::plan::PlanWarning {
            code: "context_enabled".into(),
            message: "Context retrieval is enabled for this run.".into(),
            blocking: false,
            suggestion: None,
        });
    }
    if let Some(msg) = planner_warning {
        plan.warnings.push(crate::plan::PlanWarning {
            code: "planner_fallback".into(),
            message: msg,
            blocking: false,
            suggestion: Some("Review plan preview before running.".into()),
        });
    }
    Ok(plan)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn confirm_plan_column(
    state: State<'_, AppState>,
    grid_id: String,
    name: String,
    col_type: Option<String>,
    depends_on: Option<Vec<String>>,
) -> Result<ConfirmedPlanColumn, AppError> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Err(AppError::Validation(
            "Proposed column name cannot be empty.".into(),
        ));
    }
    let col_type = col_type.unwrap_or_else(|| "string".into());
    let depends_on = depends_on.unwrap_or_default();

    let conn = state.db.lock().await;
    let mut existing = conn
        .query(
            "SELECT id, name, col_type FROM columns
             WHERE grid_id = ?1 AND lower(name) = lower(?2)
             LIMIT 1",
            params![grid_id.clone(), trimmed.to_string()],
        )
        .await?;
    if let Some(row) = existing.next().await? {
        return Ok(ConfirmedPlanColumn {
            column: PlanColumnRef {
                id: Some(row.get(0)?),
                name: row.get(1)?,
                col_type: row.get(2)?,
                exists: true,
            },
            created: false,
        });
    }

    let mut max_rows = conn
        .query(
            "SELECT COALESCE(MAX(display_order), -1) FROM columns WHERE grid_id = ?1",
            params![grid_id.clone()],
        )
        .await?;
    let display_order: i64 = if let Some(row) = max_rows.next().await? {
        row.get(0)?
    } else {
        -1
    };
    let column_id = Uuid::new_v4().to_string();
    conn.execute(
        "INSERT INTO columns (
            id, grid_id, name, col_type, generation_prompt, depends_on, display_order,
            visible, frozen, validation_rules, sortable, filterable, editable, created_at, updated_at
         ) VALUES (?1, ?2, ?3, ?4, NULL, ?5, ?6, 1, 0, '{}', 1, 1, 1, datetime('now'), datetime('now'))",
        params![
            column_id.clone(),
            grid_id.clone(),
            trimmed.to_string(),
            col_type.clone(),
            serde_json::to_string(&depends_on)?,
            display_order + 1
        ],
    )
    .await?;
    conn.execute(
        "UPDATE grids
         SET column_count = column_count + 1, updated_at = datetime('now')
         WHERE id = ?1",
        params![grid_id],
    )
    .await?;

    Ok(ConfirmedPlanColumn {
        column: PlanColumnRef {
            id: Some(column_id),
            name: trimmed.to_string(),
            col_type,
            exists: true,
        },
        created: true,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn budget_warning_when_plan_exceeds_limit() {
        assert!(budget_warning(8.0, 3.0, 10.0));
        assert!(!budget_warning(6.0, 3.5, 10.0));
    }
}
