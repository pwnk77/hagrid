//! Grid and cell IPC commands.

use libsql::params;
use tauri::{AppHandle, Emitter, State};
use uuid::Uuid;

use crate::commands::types::{CellState, ColumnInput, ColumnState, GridState};
use crate::state::AppState;
use crate::error::AppError;
use crate::models::Grid;

const MVP_INITIAL_ROWS: i64 = 10;

#[tauri::command(rename_all = "snake_case")]
pub async fn list_grids(
    state: State<'_, AppState>,
    project_id: String,
) -> Result<Vec<Grid>, AppError> {
    let conn = state.db.lock().await;
    let mut rows = conn
        .query(
            "SELECT id, project_id, name, prompt_template, row_count,
                    column_count, status, created_at, updated_at
             FROM grids WHERE project_id = ?1 ORDER BY updated_at DESC",
            params![project_id],
        )
        .await?;

    let mut grids = Vec::new();
    while let Some(row) = rows.next().await? {
        grids.push(Grid {
            id: row.get(0)?,
            project_id: row.get(1)?,
            name: row.get(2)?,
            prompt_template: row.get(3)?,
            row_count: row.get(4)?,
            column_count: row.get(5)?,
            status: row.get(6)?,
            created_at: row.get(7)?,
            updated_at: row.get(8)?,
        });
    }
    Ok(grids)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn load_grid(state: State<'_, AppState>, id: String) -> Result<GridState, AppError> {
    let conn = state.db.lock().await;

    let mut grid_rows = conn
        .query(
            "SELECT id, project_id, name, prompt_template, row_count,
                    column_count, status, created_at, updated_at
             FROM grids WHERE id = ?1",
            params![id.clone()],
        )
        .await?;

    let grid_row = grid_rows
        .next()
        .await?
        .ok_or_else(|| AppError::NotFound {
            entity: "grid".into(),
            id,
        })?;

    let grid_id: String = grid_row.get(0)?;
    let project_id: String = grid_row.get(1)?;
    let name: String = grid_row.get(2)?;
    let prompt_template: Option<String> = grid_row.get(3)?;
    let row_count: i64 = grid_row.get(4)?;
    let column_count: i64 = grid_row.get(5)?;
    let status: String = grid_row.get(6)?;
    let created_at: String = grid_row.get(7)?;
    let updated_at: String = grid_row.get(8)?;

    let mut col_rows = conn
        .query(
            "SELECT id, grid_id, name, col_type, generation_prompt,
                    depends_on, display_order, width, visible, frozen,
                    validation_rules, sortable, filterable, editable,
                    created_at, updated_at
             FROM columns WHERE grid_id = ?1 ORDER BY display_order ASC",
            params![grid_id.clone()],
        )
        .await?;

    let mut columns = Vec::new();
    while let Some(row) = col_rows.next().await? {
        let depends_on_str: String = row.get(5)?;
        let depends_on: Vec<String> = serde_json::from_str(&depends_on_str).unwrap_or_default();
        let validation_str: String = row.get(10)?;
        let validation_rules: serde_json::Value =
            serde_json::from_str(&validation_str).unwrap_or_default();

        columns.push(ColumnState {
            id: row.get(0)?,
            grid_id: row.get(1)?,
            name: row.get(2)?,
            col_type: row.get(3)?,
            generation_prompt: row.get(4)?,
            depends_on,
            display_order: row.get(6)?,
            width: row.get(7)?,
            visible: row.get::<i64>(8)? != 0,
            frozen: row.get::<i64>(9)? != 0,
            validation_rules,
            sortable: row.get::<i64>(11)? != 0,
            filterable: row.get::<i64>(12)? != 0,
            editable: row.get::<i64>(13)? != 0,
            created_at: row.get(14)?,
            updated_at: row.get(15)?,
        });
    }

    Ok(GridState {
        id: grid_id,
        project_id,
        name,
        prompt_template,
        row_count,
        column_count,
        status,
        columns,
        created_at,
        updated_at,
    })
}

#[tauri::command(rename_all = "snake_case")]
pub async fn create_grid(
    state: State<'_, AppState>,
    project_id: String,
    name: String,
    columns: Vec<ColumnInput>,
) -> Result<Grid, AppError> {
    let name = name.trim().to_string();
    if name.is_empty() {
        return Err(AppError::Validation("Grid name cannot be empty".into()));
    }
    if columns.is_empty() {
        return Err(AppError::Validation("Grid must have at least one column".into()));
    }

    let conn = state.db.lock().await;
    let project_exists = conn
        .query(
            "SELECT 1 FROM projects WHERE id = ?1",
            params![project_id.clone()],
        )
        .await?
        .next()
        .await?
        .is_some();

    if !project_exists {
        return Err(AppError::NotFound {
            entity: "project".into(),
            id: project_id,
        });
    }

    let grid_id = Uuid::new_v4().to_string();
    let column_count = columns.len() as i64;

    conn.execute(
        "INSERT INTO grids (id, project_id, name, row_count, column_count,
                            status, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, 'active', datetime('now'), datetime('now'))",
        params![
            grid_id.clone(),
            project_id.clone(),
            name.clone(),
            MVP_INITIAL_ROWS,
            column_count
        ],
    )
    .await?;

    for (i, col) in columns.iter().enumerate() {
        let col_id = Uuid::new_v4().to_string();
        let depends_on = serde_json::to_string(&col.depends_on.clone().unwrap_or_default())
            .unwrap_or_else(|_| "[]".into());
        let validation_rules = serde_json::to_string(
            &col.validation_rules
                .clone()
                .unwrap_or(serde_json::Value::Object(Default::default())),
        )
        .unwrap_or_else(|_| "{}".into());
        let display_order = col.display_order.unwrap_or(i as i64);

        conn.execute(
            "INSERT INTO columns (id, grid_id, name, col_type, generation_prompt,
                                  depends_on, display_order, visible, frozen,
                                  validation_rules, sortable, filterable, editable,
                                  created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 1, 0, ?8, 1, 1, 1, datetime('now'), datetime('now'))",
            params![
                col_id,
                grid_id.clone(),
                col.name.clone(),
                col.col_type.clone(),
                col.generation_prompt.clone(),
                depends_on,
                display_order,
                validation_rules
            ],
        )
        .await?;
    }

    let now = chrono::Utc::now().to_rfc3339();
    Ok(Grid {
        id: grid_id,
        project_id,
        name,
        prompt_template: None,
        row_count: MVP_INITIAL_ROWS,
        column_count,
        status: "active".into(),
        created_at: now.clone(),
        updated_at: now,
    })
}

#[tauri::command(rename_all = "snake_case")]
pub async fn delete_grid(state: State<'_, AppState>, grid_id: String) -> Result<(), AppError> {
    let conn = state.db.lock().await;
    let exists = conn
        .query(
            "SELECT 1 FROM grids WHERE id = ?1",
            params![grid_id.clone()],
        )
        .await?
        .next()
        .await?
        .is_some();

    if !exists {
        return Err(AppError::NotFound {
            entity: "grid".into(),
            id: grid_id,
        });
    }

    conn.execute("DELETE FROM grids WHERE id = ?1", params![grid_id.clone()])
        .await?;
    Ok(())
}

#[tauri::command(rename_all = "snake_case")]
pub async fn save_cell(
    state: State<'_, AppState>,
    app: AppHandle,
    grid_id: String,
    row_index: i64,
    column_id: String,
    value: Option<String>,
) -> Result<CellState, AppError> {
    let conn = state.db.lock().await;

    let gid = grid_id.clone();
    let cid = column_id.clone();

    let grid_exists = conn
        .query("SELECT 1 FROM grids WHERE id = ?1", params![gid.clone()])
        .await?
        .next()
        .await?
        .is_some();

    if !grid_exists {
        return Err(AppError::NotFound {
            entity: "grid".into(),
            id: grid_id,
        });
    }

    let existing = conn
        .query(
            "SELECT id, value FROM cells WHERE grid_id = ?1 AND row_index = ?2 AND column_id = ?3",
            params![gid.clone(), row_index, cid.clone()],
        )
        .await?
        .next()
        .await?;

    let (cell_id, previous_value) = if let Some(row) = existing {
        (row.get::<String>(0)?, row.get::<Option<String>>(1)?)
    } else {
        (Uuid::new_v4().to_string(), None)
    };

    let status = if value.as_deref().map(|s| !s.is_empty()).unwrap_or(false) {
        "human_edit"
    } else {
        "empty"
    };

    conn.execute(
        "INSERT INTO cells (id, grid_id, row_index, column_id, value, status,
                            source, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'human', datetime('now'), datetime('now'))
         ON CONFLICT(grid_id, row_index, column_id)
         DO UPDATE SET
            value = excluded.value,
            status = excluded.status,
            source = 'human',
            updated_at = datetime('now')",
        params![
            cell_id.clone(),
            gid.clone(),
            row_index,
            cid.clone(),
            value.clone(),
            status
        ],
    )
    .await?;

    if previous_value != value {
        let history_id = Uuid::new_v4().to_string();
        conn.execute(
            "INSERT INTO cell_history (id, cell_id, previous_value, new_value, source, created_at)
             VALUES (?1, ?2, ?3, ?4, 'human', datetime('now'))",
            params![history_id, cell_id.clone(), previous_value, value.clone()],
        )
        .await?;
    }

    crate::graph_sync::mark_dependents_stale(&conn, &gid, row_index, &cid).await?;

    let final_row = conn
        .query(
            "SELECT id, grid_id, row_index, column_id, value, status,
                    source, prompt_used, model_used, token_count, cost_usd,
                    error_message, parent_cell_ids, checksum, generated_at,
                    created_at, updated_at
             FROM cells WHERE id = ?1",
            params![cell_id],
        )
        .await?
        .next()
        .await?
        .ok_or_else(|| AppError::Internal("Cell not found after save".into()))?;

    let cell = row_to_cell_state(&final_row)?;

    let _ = app.emit("hagrid:cell-updated", &crate::commands::types::CellUpdateEvent {
        grid_id: cell.grid_id.clone(),
        row_index: cell.row_index,
        column_id: cell.column_id.clone(),
        value: cell.value.clone(),
        status: cell.status.clone(),
        token_cost: cell.cost_usd,
        error: None,
    });

    Ok(cell)
}

fn row_to_cell_state(row: &libsql::Row) -> Result<CellState, AppError> {
    let parent_cell_ids_str: String = row.get(12)?;
    let parent_cell_ids: Vec<String> =
        serde_json::from_str(&parent_cell_ids_str).unwrap_or_default();
    Ok(CellState {
        id: row.get(0)?,
        grid_id: row.get(1)?,
        row_index: row.get(2)?,
        column_id: row.get(3)?,
        value: row.get(4)?,
        status: row.get(5)?,
        source: row.get(6)?,
        prompt_used: row.get(7)?,
        model_used: row.get(8)?,
        token_count: row.get(9)?,
        cost_usd: row.get(10)?,
        error_message: row.get(11)?,
        parent_cell_ids,
        checksum: row.get(13)?,
        generated_at: row.get(14)?,
        created_at: row.get(15)?,
        updated_at: row.get(16)?,
    })
}

#[tauri::command(rename_all = "snake_case")]
pub async fn load_cells(
    state: State<'_, AppState>,
    grid_id: String,
    row_start: Option<i64>,
    row_end: Option<i64>,
    _column_ids: Option<Vec<String>>,
) -> Result<Vec<CellState>, AppError> {
    let conn = state.db.lock().await;

    let (sql, params_vec): (&str, Vec<libsql::Value>) = match (row_start, row_end) {
        (Some(s), Some(e)) => (
            "SELECT id, grid_id, row_index, column_id, value, status,
                    source, prompt_used, model_used, token_count, cost_usd,
                    error_message, parent_cell_ids, checksum, generated_at,
                    created_at, updated_at
             FROM cells WHERE grid_id = ?1 AND row_index >= ?2 AND row_index <= ?3
             ORDER BY row_index ASC, column_id ASC",
            vec![
                libsql::Value::Text(grid_id.clone()),
                libsql::Value::Integer(s),
                libsql::Value::Integer(e),
            ],
        ),
        (Some(s), None) => (
            "SELECT id, grid_id, row_index, column_id, value, status,
                    source, prompt_used, model_used, token_count, cost_usd,
                    error_message, parent_cell_ids, checksum, generated_at,
                    created_at, updated_at
             FROM cells WHERE grid_id = ?1 AND row_index >= ?2
             ORDER BY row_index ASC, column_id ASC",
            vec![libsql::Value::Text(grid_id.clone()), libsql::Value::Integer(s)],
        ),
        (None, Some(e)) => (
            "SELECT id, grid_id, row_index, column_id, value, status,
                    source, prompt_used, model_used, token_count, cost_usd,
                    error_message, parent_cell_ids, checksum, generated_at,
                    created_at, updated_at
             FROM cells WHERE grid_id = ?1 AND row_index <= ?2
             ORDER BY row_index ASC, column_id ASC",
            vec![libsql::Value::Text(grid_id.clone()), libsql::Value::Integer(e)],
        ),
        (None, None) => (
            "SELECT id, grid_id, row_index, column_id, value, status,
                    source, prompt_used, model_used, token_count, cost_usd,
                    error_message, parent_cell_ids, checksum, generated_at,
                    created_at, updated_at
             FROM cells WHERE grid_id = ?1
             ORDER BY row_index ASC, column_id ASC",
            vec![libsql::Value::Text(grid_id.clone())],
        ),
    };

    let mut rows = conn
        .query(sql, libsql::params_from_iter(params_vec))
        .await?;

    let mut cells = Vec::new();
    while let Some(row) = rows.next().await? {
        cells.push(row_to_cell_state(&row)?);
    }
    Ok(cells)
}
