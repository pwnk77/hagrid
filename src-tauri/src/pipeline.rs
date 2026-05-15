//! Plan-run persistence and compatibility pipeline state helpers.

use std::collections::{HashMap, VecDeque};

use libsql::params;
use libsql::Connection;
use serde::Serialize;

use crate::error::AppError;
use crate::plan::PlanStep;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanRunRow {
    pub id: String,
    pub grid_id: String,
    pub plan_json: String,
    pub status: String,
    pub total_steps: i64,
    pub completed_steps: i64,
    pub total_cells: i64,
    pub completed_cells: i64,
    pub canceled_cells: i64,
    pub failed_cells: i64,
    pub error_message: Option<String>,
    pub started_at: Option<String>,
    pub completed_at: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanRunStepRow {
    pub id: String,
    pub run_id: String,
    pub step_index: i64,
    pub target_column_id: Option<String>,
    pub status: String,
    pub total_cells: i64,
    pub completed_cells: i64,
    pub failed_cells: i64,
    pub error_message: Option<String>,
    pub started_at: Option<String>,
    pub completed_at: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

pub async fn upsert_pipeline(
    conn: &Connection,
    grid_id: &str,
    phase: &str,
    detail: &str,
) -> Result<(), AppError> {
    conn.execute(
        "INSERT INTO pipeline_state (grid_id, phase, detail, checkpoint_json, updated_at)
         VALUES (?1, ?2, ?3, '{}', datetime('now'))
         ON CONFLICT(grid_id) DO UPDATE SET
           phase = excluded.phase,
           detail = excluded.detail,
           updated_at = datetime('now')",
        params![
            grid_id.to_string(),
            phase.to_string(),
            detail.to_string()
        ],
    )
    .await?;
    Ok(())
}

pub async fn read_pipeline(
    conn: &Connection,
    grid_id: &str,
) -> Result<(String, String), AppError> {
    let mut rows = conn
        .query(
            "SELECT phase, detail FROM pipeline_state WHERE grid_id = ?1",
            params![grid_id.to_string()],
        )
        .await?;
    if let Some(r) = rows.next().await? {
        Ok((r.get(0)?, r.get(1)?))
    } else {
        Ok(("idle".into(), "".into()))
    }
}

pub async fn insert_plan_run(
    conn: &Connection,
    run_id: &str,
    grid_id: &str,
    plan_json: &str,
    total_steps: i64,
    total_cells: i64,
) -> Result<(), AppError> {
    conn.execute(
        "INSERT INTO plan_runs (
            id, grid_id, plan_json, status, total_steps, completed_steps, total_cells,
            completed_cells, canceled_cells, failed_cells, error_message, started_at, completed_at,
            created_at, updated_at
         ) VALUES (?1, ?2, ?3, 'running', ?4, 0, ?5, 0, 0, 0, NULL, datetime('now'), NULL, datetime('now'), datetime('now'))",
        params![run_id.to_string(), grid_id.to_string(), plan_json.to_string(), total_steps, total_cells],
    )
    .await?;
    Ok(())
}

pub async fn insert_plan_run_step(
    conn: &Connection,
    step_id: &str,
    run_id: &str,
    step_index: i64,
    target_column_id: Option<&str>,
    total_cells: i64,
) -> Result<(), AppError> {
    conn.execute(
        "INSERT INTO plan_run_steps (
            id, run_id, step_index, target_column_id, status, total_cells, completed_cells,
            failed_cells, error_message, started_at, completed_at, created_at, updated_at
         ) VALUES (?1, ?2, ?3, ?4, 'queued', ?5, 0, 0, NULL, NULL, NULL, datetime('now'), datetime('now'))",
        params![
            step_id.to_string(),
            run_id.to_string(),
            step_index,
            target_column_id.map(|x| x.to_string()),
            total_cells
        ],
    )
    .await?;
    Ok(())
}

pub async fn set_plan_run_status(
    conn: &Connection,
    run_id: &str,
    status: &str,
    error_message: Option<&str>,
    completed_at_now: bool,
) -> Result<(), AppError> {
    let completed_at = if completed_at_now {
        "datetime('now')"
    } else {
        "completed_at"
    };
    let sql = format!(
        "UPDATE plan_runs
         SET status = ?1, error_message = ?2, completed_at = {}, updated_at = datetime('now')
         WHERE id = ?3",
        completed_at
    );
    conn.execute(
        sql.as_str(),
        params![
            status.to_string(),
            error_message.map(|x| x.to_string()),
            run_id.to_string()
        ],
    )
    .await?;
    Ok(())
}

pub async fn update_plan_run_counts(
    conn: &Connection,
    run_id: &str,
    completed_steps: i64,
    completed_cells: i64,
    failed_cells: i64,
    canceled_cells: i64,
) -> Result<(), AppError> {
    conn.execute(
        "UPDATE plan_runs
         SET completed_steps = ?1,
             completed_cells = ?2,
             failed_cells = ?3,
             canceled_cells = ?4,
             updated_at = datetime('now')
         WHERE id = ?5",
        params![
            completed_steps,
            completed_cells,
            failed_cells,
            canceled_cells,
            run_id.to_string()
        ],
    )
    .await?;
    Ok(())
}

pub async fn set_plan_step_status(
    conn: &Connection,
    step_id: &str,
    status: &str,
    error_message: Option<&str>,
    mark_started: bool,
    mark_completed: bool,
) -> Result<(), AppError> {
    let started_at_sql = if mark_started {
        "datetime('now')"
    } else {
        "started_at"
    };
    let completed_at_sql = if mark_completed {
        "datetime('now')"
    } else {
        "completed_at"
    };
    let sql = format!(
        "UPDATE plan_run_steps
         SET status = ?1,
             error_message = ?2,
             started_at = {},
             completed_at = {},
             updated_at = datetime('now')
         WHERE id = ?3",
        started_at_sql, completed_at_sql
    );
    conn.execute(
        sql.as_str(),
        params![
            status.to_string(),
            error_message.map(|x| x.to_string()),
            step_id.to_string()
        ],
    )
    .await?;
    Ok(())
}

pub async fn update_plan_step_counts(
    conn: &Connection,
    step_id: &str,
    completed_cells: i64,
    failed_cells: i64,
) -> Result<(), AppError> {
    conn.execute(
        "UPDATE plan_run_steps
         SET completed_cells = ?1, failed_cells = ?2, updated_at = datetime('now')
         WHERE id = ?3",
        params![completed_cells, failed_cells, step_id.to_string()],
    )
    .await?;
    Ok(())
}

pub async fn get_plan_run(conn: &Connection, run_id: &str) -> Result<Option<PlanRunRow>, AppError> {
    let mut rows = conn
        .query(
            "SELECT id, grid_id, plan_json, status, total_steps, completed_steps, total_cells,
                    completed_cells, canceled_cells, failed_cells, error_message, started_at,
                    completed_at, created_at, updated_at
             FROM plan_runs WHERE id = ?1 LIMIT 1",
            params![run_id.to_string()],
        )
        .await?;
    if let Some(r) = rows.next().await? {
        Ok(Some(PlanRunRow {
            id: r.get(0)?,
            grid_id: r.get(1)?,
            plan_json: r.get(2)?,
            status: r.get(3)?,
            total_steps: r.get(4)?,
            completed_steps: r.get(5)?,
            total_cells: r.get(6)?,
            completed_cells: r.get(7)?,
            canceled_cells: r.get(8)?,
            failed_cells: r.get(9)?,
            error_message: r.get(10)?,
            started_at: r.get(11)?,
            completed_at: r.get(12)?,
            created_at: r.get(13)?,
            updated_at: r.get(14)?,
        }))
    } else {
        Ok(None)
    }
}

pub async fn list_plan_runs(
    conn: &Connection,
    grid_id: &str,
    limit: i64,
) -> Result<Vec<PlanRunRow>, AppError> {
    let mut rows = conn
        .query(
            "SELECT id, grid_id, plan_json, status, total_steps, completed_steps, total_cells,
                    completed_cells, canceled_cells, failed_cells, error_message, started_at,
                    completed_at, created_at, updated_at
             FROM plan_runs
             WHERE grid_id = ?1
             ORDER BY created_at DESC
             LIMIT ?2",
            params![grid_id.to_string(), limit],
        )
        .await?;
    let mut out = Vec::new();
    while let Some(r) = rows.next().await? {
        out.push(PlanRunRow {
            id: r.get(0)?,
            grid_id: r.get(1)?,
            plan_json: r.get(2)?,
            status: r.get(3)?,
            total_steps: r.get(4)?,
            completed_steps: r.get(5)?,
            total_cells: r.get(6)?,
            completed_cells: r.get(7)?,
            canceled_cells: r.get(8)?,
            failed_cells: r.get(9)?,
            error_message: r.get(10)?,
            started_at: r.get(11)?,
            completed_at: r.get(12)?,
            created_at: r.get(13)?,
            updated_at: r.get(14)?,
        });
    }
    Ok(out)
}

pub async fn list_plan_run_steps(
    conn: &Connection,
    run_id: &str,
) -> Result<Vec<PlanRunStepRow>, AppError> {
    let mut rows = conn
        .query(
            "SELECT id, run_id, step_index, target_column_id, status, total_cells,
                    completed_cells, failed_cells, error_message, started_at, completed_at,
                    created_at, updated_at
             FROM plan_run_steps
             WHERE run_id = ?1
             ORDER BY step_index ASC",
            params![run_id.to_string()],
        )
        .await?;
    let mut out = Vec::new();
    while let Some(r) = rows.next().await? {
        out.push(PlanRunStepRow {
            id: r.get(0)?,
            run_id: r.get(1)?,
            step_index: r.get(2)?,
            target_column_id: r.get(3)?,
            status: r.get(4)?,
            total_cells: r.get(5)?,
            completed_cells: r.get(6)?,
            failed_cells: r.get(7)?,
            error_message: r.get(8)?,
            started_at: r.get(9)?,
            completed_at: r.get(10)?,
            created_at: r.get(11)?,
            updated_at: r.get(12)?,
        });
    }
    Ok(out)
}

pub fn topologically_order_steps(steps: &[PlanStep]) -> Result<Vec<PlanStep>, AppError> {
    let mut indegree: HashMap<String, usize> = HashMap::new();
    let mut by_id: HashMap<String, PlanStep> = HashMap::new();
    let mut outgoing: HashMap<String, Vec<String>> = HashMap::new();

    for step in steps {
        if by_id.contains_key(&step.id) {
            return Err(AppError::Validation(format!(
                "Duplicate step id in plan: {}",
                step.id
            )));
        }
        indegree.insert(step.id.clone(), 0);
        by_id.insert(step.id.clone(), step.clone());
    }

    for step in steps {
        for dep in &step.depends_on_step_ids {
            if !indegree.contains_key(dep) {
                return Err(AppError::Validation(format!(
                    "Plan step '{}' depends on unknown step '{}'",
                    step.id, dep
                )));
            }
            *indegree.entry(step.id.clone()).or_insert(0) += 1;
            outgoing.entry(dep.clone()).or_default().push(step.id.clone());
        }
    }

    let mut q: VecDeque<String> = indegree
        .iter()
        .filter_map(|(k, v)| if *v == 0 { Some(k.clone()) } else { None })
        .collect();
    let mut ordered = Vec::new();

    while let Some(id) = q.pop_front() {
        let step = by_id
            .get(&id)
            .ok_or_else(|| AppError::Internal("topology map mismatch".into()))?
            .clone();
        ordered.push(step);
        if let Some(children) = outgoing.get(&id) {
            for c in children {
                if let Some(v) = indegree.get_mut(c) {
                    *v -= 1;
                    if *v == 0 {
                        q.push_back(c.clone());
                    }
                }
            }
        }
    }

    if ordered.len() != steps.len() {
        return Err(AppError::Validation(
            "Plan step dependencies contain a cycle.".into(),
        ));
    }
    Ok(ordered)
}

pub async fn sync_pipeline_state_from_run(
    conn: &Connection,
    run: &PlanRunRow,
) -> Result<(), AppError> {
    let (phase, detail) = pipeline_summary_for_run(run);
    upsert_pipeline(conn, &run.grid_id, phase, &detail).await
}

fn pipeline_summary_for_run(run: &PlanRunRow) -> (&'static str, String) {
    let phase = match run.status.as_str() {
        "queued" | "running" => "running",
        "completed" => "idle",
        "failed" => "error",
        "canceled" => "idle",
        _ => "running",
    };
    let detail = match run.status.as_str() {
        "running" => format!(
            "Run {}: {} / {} cells",
            run.id, run.completed_cells, run.total_cells
        ),
        "completed" => format!("Run {} completed", run.id),
        "failed" => format!(
            "Run {} failed: {}",
            run.id,
            run.error_message.clone().unwrap_or_else(|| "unknown error".into())
        ),
        "canceled" => format!("Run {} canceled", run.id),
        _ => format!("Run {} in progress", run.id),
    };
    (phase, detail)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plan::PlanOperation;

    fn mk_step(id: &str, deps: &[&str]) -> PlanStep {
        PlanStep {
            id: id.to_string(),
            operation: PlanOperation::Generate,
            prompt_template: "x".into(),
            source_column_ids: vec![],
            target_column_ids: vec!["c".into()],
            depends_on_step_ids: deps.iter().map(|x| x.to_string()).collect(),
        }
    }

    #[test]
    fn topo_orders_dependencies() {
        let steps = vec![mk_step("s2", &["s1"]), mk_step("s1", &[])];
        let out = topologically_order_steps(&steps).unwrap();
        assert_eq!(out[0].id, "s1");
        assert_eq!(out[1].id, "s2");
    }

    #[test]
    fn topo_rejects_cycles() {
        let steps = vec![mk_step("s1", &["s2"]), mk_step("s2", &["s1"])];
        assert!(topologically_order_steps(&steps).is_err());
    }

    #[test]
    fn topo_rejects_unknown_dependency() {
        let steps = vec![mk_step("s1", &["missing"])];
        assert!(topologically_order_steps(&steps).is_err());
    }

    #[test]
    fn pipeline_summary_maps_terminal_states() {
        let run = PlanRunRow {
            id: "r1".into(),
            grid_id: "g1".into(),
            plan_json: "{}".into(),
            status: "failed".into(),
            total_steps: 1,
            completed_steps: 0,
            total_cells: 10,
            completed_cells: 3,
            canceled_cells: 0,
            failed_cells: 1,
            error_message: Some("boom".into()),
            started_at: None,
            completed_at: None,
            created_at: "".into(),
            updated_at: "".into(),
        };
        let (phase, detail) = pipeline_summary_for_run(&run);
        assert_eq!(phase, "error");
        assert!(detail.contains("boom"));
    }
}
