//! CSV preview and grid import (ingest manual).

use std::io::Cursor;

use csv::ReaderBuilder;
use libsql::params;
use serde::Serialize;
use tauri::State;
use uuid::Uuid;

use crate::error::AppError;
use crate::models::Grid;
use crate::state::AppState;

const MAX_IMPORT_ROWS: usize = 10_000;
const MAX_IMPORT_COLS: usize = 64;
const MAX_PREVIEW_ROWS: usize = 50;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CsvPreview {
    pub headers: Vec<String>,
    pub rows: Vec<Vec<String>>,
    pub total_data_rows: usize,
}

fn parse_csv_records(csv_text: &str, has_headers: bool) -> Result<(Vec<String>, Vec<Vec<String>>), AppError> {
    let mut rdr = ReaderBuilder::new()
        .has_headers(false)
        .flexible(true)
        .from_reader(Cursor::new(csv_text.as_bytes()));

    let mut raw: Vec<Vec<String>> = Vec::new();
    for rec in rdr.records() {
        let rec = rec.map_err(|e| AppError::Validation(format!("CSV parse error: {}", e)))?;
        let row: Vec<String> = rec.iter().map(|s| s.to_string()).collect();
        if row.iter().all(|c| c.trim().is_empty()) {
            continue;
        }
        if raw.len() >= MAX_IMPORT_ROWS {
            return Err(AppError::Validation(format!(
                "CSV exceeds maximum of {} data rows",
                MAX_IMPORT_ROWS
            )));
        }
        raw.push(row);
    }

    if raw.is_empty() {
        return Err(AppError::Validation("CSV has no rows".into()));
    }

    let max_w = raw.iter().map(|r| r.len()).max().unwrap_or(0).clamp(1, MAX_IMPORT_COLS);

    for row in &mut raw {
        row.resize(max_w, String::new());
    }

    let headers = if has_headers {
        let first = raw.remove(0);
        first
            .into_iter()
            .enumerate()
            .map(|(i, h)| {
                let t = h.trim();
                if t.is_empty() {
                    format!("Column {}", i + 1)
                } else {
                    t.to_string()
                }
            })
            .collect()
    } else {
        (1..=max_w).map(|i| format!("Column {}", i)).collect()
    };

    if raw.is_empty() {
        return Err(AppError::Validation("CSV has no data rows after headers".into()));
    }

    Ok((headers, raw))
}

#[tauri::command(rename_all = "snake_case")]
pub fn preview_csv(
    csv_text: String,
    has_headers: bool,
    max_rows: Option<i64>,
) -> Result<CsvPreview, AppError> {
    let limit = max_rows
        .map(|n| (n as usize).clamp(1, MAX_PREVIEW_ROWS))
        .unwrap_or(MAX_PREVIEW_ROWS);
    let (headers, rows) = parse_csv_records(&csv_text, has_headers)?;
    let total = rows.len();
    let preview: Vec<Vec<String>> = rows.into_iter().take(limit).collect();
    Ok(CsvPreview {
        headers,
        rows: preview,
        total_data_rows: total,
    })
}

#[tauri::command(rename_all = "snake_case")]
pub async fn import_csv_grid(
    state: State<'_, AppState>,
    project_id: String,
    name: String,
    csv_text: String,
    has_headers: bool,
) -> Result<Grid, AppError> {
    let name = name.trim().to_string();
    if name.is_empty() {
        return Err(AppError::Validation("Grid name cannot be empty".into()));
    }

    let (headers, data_rows) = parse_csv_records(&csv_text, has_headers)?;
    let row_count = data_rows.len() as i64;
    let column_count = headers.len() as i64;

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

    conn.execute(
        "INSERT INTO grids (id, project_id, name, row_count, column_count,
                            status, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, 'active', datetime('now'), datetime('now'))",
        params![
            grid_id.clone(),
            project_id.clone(),
            name.clone(),
            row_count,
            column_count
        ],
    )
    .await?;

    let mut col_ids: Vec<String> = Vec::new();
    for (i, h) in headers.iter().enumerate() {
        let col_id = Uuid::new_v4().to_string();
        col_ids.push(col_id.clone());
        let depends_on = "[]".to_string();
        let validation_rules = "{}".to_string();
        conn.execute(
            "INSERT INTO columns (id, grid_id, name, col_type, generation_prompt,
                                  depends_on, display_order, visible, frozen,
                                  validation_rules, sortable, filterable, editable,
                                  created_at, updated_at)
             VALUES (?1, ?2, ?3, 'string', NULL, ?4, ?5, 1, 0, ?6, 1, 1, 1, datetime('now'), datetime('now'))",
            params![
                col_id,
                grid_id.clone(),
                h.clone(),
                depends_on,
                i as i64,
                validation_rules
            ],
        )
        .await?;
    }

    for (ri, row_vals) in data_rows.iter().enumerate() {
        for (ci, val) in row_vals.iter().enumerate().take(col_ids.len()) {
            let cell_id = Uuid::new_v4().to_string();
            let cid = col_ids[ci].clone();
            let trimmed = val.trim();
            let (status, value_opt): (&str, Option<String>) = if trimmed.is_empty() {
                ("empty", None)
            } else {
                ("human_edit", Some(trimmed.to_string()))
            };

            conn.execute(
                "INSERT INTO cells (id, grid_id, row_index, column_id, value, status,
                                    source, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'human', datetime('now'), datetime('now'))",
                params![cell_id, grid_id.clone(), ri as i64, cid, value_opt, status],
            )
            .await?;
        }
    }

    let now = chrono::Utc::now().to_rfc3339();
    Ok(Grid {
        id: grid_id,
        project_id,
        name,
        prompt_template: None,
        row_count,
        column_count,
        status: "active".into(),
        created_at: now.clone(),
        updated_at: now,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_headers_and_rows() {
        let p = preview_csv(
            "A,B\n1,2\n3,4\n".to_string(),
            true,
            Some(10),
        )
        .unwrap();
        assert_eq!(p.headers, vec!["A", "B"]);
        assert_eq!(p.rows.len(), 2);
        assert_eq!(p.total_data_rows, 2);
    }

    #[test]
    fn rejects_empty_csv() {
        assert!(preview_csv("   \n".to_string(), false, None).is_err());
    }

    #[test]
    fn normalizes_blank_headers() {
        let p = preview_csv("A,\n1,2\n".to_string(), true, None).unwrap();
        assert_eq!(p.headers, vec!["A", "Column 2"]);
    }
}
