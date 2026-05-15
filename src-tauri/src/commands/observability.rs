//! Observability: graph edges listing, cost summary, cycle check, stale regeneration.

use libsql::params;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, State};

use crate::commands::single_cell::run_single_cell_generation;
use crate::commands::types::SingleCellGenerationRequest;
use crate::error::AppError;
use crate::graph_sync;
use crate::state::AppState;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GraphEdgeRow {
    pub id: String,
    pub from_column_id: String,
    pub to_column_id: String,
    pub from_column_name: String,
    pub to_column_name: String,
}

#[tauri::command(rename_all = "snake_case")]
pub async fn list_graph_edges(
    state: State<'_, AppState>,
    grid_id: String,
) -> Result<Vec<GraphEdgeRow>, AppError> {
    let conn = state.db.lock().await;
    graph_sync::sync_graph_edges(&conn, &grid_id).await?;
    let mut rows = conn
        .query(
            "SELECT e.id, e.from_column_id, e.to_column_id, cf.name, ct.name
             FROM graph_edges e
             JOIN columns cf ON cf.id = e.from_column_id AND cf.grid_id = e.grid_id
             JOIN columns ct ON ct.id = e.to_column_id AND ct.grid_id = e.grid_id
             WHERE e.grid_id = ?1
             ORDER BY cf.display_order, ct.display_order",
            params![grid_id],
        )
        .await?;
    let mut out = Vec::new();
    while let Some(r) = rows.next().await? {
        out.push(GraphEdgeRow {
            id: r.get(0)?,
            from_column_id: r.get(1)?,
            to_column_id: r.get(2)?,
            from_column_name: r.get(3)?,
            to_column_name: r.get(4)?,
        });
    }
    Ok(out)
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelCostRow {
    pub model: String,
    pub provider: String,
    pub operations: i64,
    pub total_cost: f64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CostSummary {
    pub grid_id: String,
    pub operations: i64,
    pub total_cost: f64,
    pub budget_limit_usd: f64,
    pub percent_used: f64,
    pub budget_state: String,
    pub model_breakdown: Vec<ModelCostRow>,
}

fn budget_state(percent: f64) -> &'static str {
    if percent >= 100.0 {
        "over"
    } else if percent >= 90.0 {
        "critical"
    } else if percent >= 75.0 {
        "warning"
    } else {
        "ok"
    }
}

#[tauri::command(rename_all = "snake_case")]
pub async fn get_cost_summary(
    state: State<'_, AppState>,
    grid_id: String,
) -> Result<CostSummary, AppError> {
    let conn = state.db.lock().await;
    let budget_limit: f64 = crate::commands::settings::read_setting_display(&conn, "cost_limit_usd")
        .await?
        .and_then(|s| s.parse().ok())
        .unwrap_or(10.0);

    let mut rows = conn
        .query(
            "SELECT COUNT(*), COALESCE(SUM(cost_usd), 0.0) FROM generation_log WHERE grid_id = ?1",
            params![grid_id.clone()],
        )
        .await?;
    let row = rows
        .next()
        .await?
        .ok_or_else(|| AppError::Internal("cost aggregate failed".into()))?;
    let operations: i64 = row.get(0)?;
    let total_cost: f64 = row.get(1)?;

    let percent_used = if budget_limit > 0.0 {
        (total_cost / budget_limit) * 100.0
    } else {
        0.0
    };
    let state_label = budget_state(percent_used).to_string();

    let mut br = conn
        .query(
            "SELECT model_used, COALESCE(provider, ''), COUNT(*), COALESCE(SUM(cost_usd), 0.0)
             FROM generation_log WHERE grid_id = ?1
             GROUP BY model_used, COALESCE(provider, '')
             ORDER BY SUM(cost_usd) DESC",
            params![grid_id.clone()],
        )
        .await?;
    let mut model_breakdown: Vec<ModelCostRow> = Vec::new();
    while let Some(r) = br.next().await? {
        model_breakdown.push(ModelCostRow {
            model: r.get(0)?,
            provider: r.get(1)?,
            operations: r.get(2)?,
            total_cost: r.get(3)?,
        });
    }

    Ok(CostSummary {
        grid_id,
        operations,
        total_cost,
        budget_limit_usd: budget_limit,
        percent_used,
        budget_state: state_label,
        model_breakdown,
    })
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GridCycleCheck {
    pub cyclic: bool,
    pub message: String,
}

#[tauri::command(rename_all = "snake_case")]
pub async fn check_grid_dependency_cycle(
    state: State<'_, AppState>,
    grid_id: String,
) -> Result<GridCycleCheck, AppError> {
    let conn = state.db.lock().await;
    graph_sync::sync_graph_edges(&conn, &grid_id).await?;
    let cyclic = graph_sync::grid_has_dependency_cycle(&conn, &grid_id).await?;
    let message = if cyclic {
        "Column dependency graph contains a cycle. Adjust depends_on / graph before generating."
            .to_string()
    } else {
        String::new()
    };
    Ok(GridCycleCheck { cyclic, message })
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RegenerateStaleCellsInput {
    pub grid_id: String,
    pub column_id: String,
    pub row_index: Option<i64>,
    pub prompt: Option<String>,
    pub model: Option<String>,
    pub temperature: Option<f32>,
    pub use_context: Option<bool>,
}

#[tauri::command(rename_all = "snake_case")]
pub async fn regenerate_stale_cells(
    state: State<'_, AppState>,
    app: AppHandle,
    input: RegenerateStaleCellsInput,
) -> Result<u32, AppError> {
    let orch = state
        .orchestrator
        .as_ref()
        .ok_or_else(|| AppError::Config("AI router unavailable.".into()))?
        .clone();

    let conn = state.db.lock().await;
    graph_sync::sync_graph_edges(&conn, &input.grid_id).await?;
    graph_sync::ensure_grid_acyclic(&conn, &input.grid_id).await?;

    let mut col_q = conn
        .query(
            "SELECT name, COALESCE(generation_prompt, '') FROM columns WHERE id = ?1 AND grid_id = ?2",
            params![input.column_id.clone(), input.grid_id.clone()],
        )
        .await?;
    let col_row = col_q
        .next()
        .await?
        .ok_or_else(|| AppError::NotFound {
            entity: "column".into(),
            id: input.column_id.clone(),
        })?;
    let col_name: String = col_row.get(0)?;
    let gen_prompt: String = col_row.get(1)?;

    let default_prompt = if gen_prompt.trim().is_empty() {
        format!(
            "Regenerate the \"{}\" cell from current row values and upstream dependencies.",
            col_name
        )
    } else {
        gen_prompt
    };

    let sql = if input.row_index.is_some() {
        "SELECT row_index FROM cells WHERE grid_id = ?1 AND column_id = ?2 AND status = 'stale' AND row_index = ?3"
            .to_string()
    } else {
        "SELECT row_index FROM cells WHERE grid_id = ?1 AND column_id = ?2 AND status = 'stale' ORDER BY row_index"
            .to_string()
    };

    let mut targets: Vec<i64> = Vec::new();
    if let Some(ri) = input.row_index {
        let mut r = conn
            .query(&sql, params![input.grid_id.clone(), input.column_id.clone(), ri])
            .await?;
        while let Some(row) = r.next().await? {
            targets.push(row.get(0)?);
        }
    } else {
        let mut r = conn
            .query(
                &sql,
                params![input.grid_id.clone(), input.column_id.clone()],
            )
            .await?;
        while let Some(row) = r.next().await? {
            targets.push(row.get(0)?);
        }
    }
    drop(conn);

    let prompt = input
        .prompt
        .clone()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(default_prompt);

    let mut n: u32 = 0;
    for row_index in targets {
        let req = SingleCellGenerationRequest {
            grid_id: input.grid_id.clone(),
            row_index,
            column_id: input.column_id.clone(),
            prompt: prompt.clone(),
            model: input.model.clone(),
            temperature: input.temperature,
            use_context: input.use_context,
        };
        match run_single_cell_generation(orch.as_ref(), &state, &app, req).await {
            Ok(_) => n += 1,
            Err(_) => continue,
        }
    }

    Ok(n)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn budget_state_labels() {
        assert_eq!(budget_state(50.0), "ok");
        assert_eq!(budget_state(76.0), "warning");
        assert_eq!(budget_state(95.0), "critical");
        assert_eq!(budget_state(100.0), "over");
    }
}
