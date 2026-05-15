//! Shared grid export (CSV / JSON / XLSX) with optional row/column filters and extra fields.

use std::collections::HashMap;

use libsql::params;
use serde::Deserialize;
use serde_json::{json, Value};

use crate::error::AppError;

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GridExportOptions {
    #[serde(default)]
    pub include_status: bool,
    #[serde(default)]
    pub include_metadata: bool,
    pub row_start: Option<i64>,
    pub row_end: Option<i64>,
    pub column_ids: Option<Vec<String>>,
}

pub struct ExportColumn {
    pub id: String,
    pub name: String,
}

#[derive(Clone, Default)]
pub struct CellExport {
    pub value: String,
    pub status: String,
    pub source: Option<String>,
    pub model_used: Option<String>,
    pub updated_at: Option<String>,
}

pub fn escape_csv(s: &str) -> String {
    if s.contains(',') || s.contains('"') || s.contains('\n') {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

pub async fn load_export_columns(
    conn: &libsql::Connection,
    grid_id: &str,
    filter_ids: Option<&Vec<String>>,
) -> Result<Vec<ExportColumn>, AppError> {
    let mut rows = conn
        .query(
            "SELECT id, name FROM columns WHERE grid_id = ?1 ORDER BY display_order",
            params![grid_id.to_string()],
        )
        .await?;
    let mut all: Vec<ExportColumn> = Vec::new();
    while let Some(r) = rows.next().await? {
        all.push(ExportColumn {
            id: r.get(0)?,
            name: r.get(1)?,
        });
    }
    if let Some(ids) = filter_ids {
        if !ids.is_empty() {
            let set: std::collections::HashSet<&str> = ids.iter().map(|s| s.as_str()).collect();
            all.retain(|c| set.contains(c.id.as_str()));
        }
    }
    if all.is_empty() {
        return Err(AppError::Validation(
            "No columns selected for export".into(),
        ));
    }
    Ok(all)
}

pub async fn grid_row_count(conn: &libsql::Connection, grid_id: &str) -> Result<i64, AppError> {
    let row_count: i64 = conn
        .query(
            "SELECT row_count FROM grids WHERE id = ?1",
            params![grid_id.to_string()],
        )
        .await?
        .next()
        .await?
        .ok_or_else(|| AppError::NotFound {
            entity: "grid".into(),
            id: grid_id.to_string(),
        })?
        .get(0)?;
    Ok(row_count)
}

pub fn export_row_range(row_count: i64, opts: Option<&GridExportOptions>) -> (i64, i64) {
    let max = (row_count - 1).max(0);
    let mut r0 = opts.and_then(|o| o.row_start).unwrap_or(0).clamp(0, max);
    let mut r1 = opts
        .and_then(|o| o.row_end)
        .unwrap_or(max)
        .clamp(0, max);
    if r1 < r0 {
        std::mem::swap(&mut r0, &mut r1);
    }
    (r0, r1)
}

pub async fn load_cell_map(
    conn: &libsql::Connection,
    grid_id: &str,
    r0: i64,
    r1: i64,
) -> Result<HashMap<(i64, String), CellExport>, AppError> {
    let mut rows = conn
        .query(
            "SELECT row_index, column_id, value, status, source, model_used, updated_at
             FROM cells WHERE grid_id = ?1 AND row_index >= ?2 AND row_index <= ?3",
            params![grid_id.to_string(), r0, r1],
        )
        .await?;
    let mut m: HashMap<(i64, String), CellExport> = HashMap::new();
    while let Some(r) = rows.next().await? {
        let ri: i64 = r.get(0)?;
        let cid: String = r.get(1)?;
        let val: Option<String> = r.get(2)?;
        let status: String = r.get(3)?;
        let source: Option<String> = r.get(4)?;
        let model_used: Option<String> = r.get(5)?;
        let updated_at: Option<String> = r.get(6)?;
        m.insert(
            (ri, cid),
            CellExport {
                value: val.unwrap_or_default(),
                status,
                source,
                model_used,
                updated_at,
            },
        );
    }
    Ok(m)
}

pub fn cell_lookup(
    m: &HashMap<(i64, String), CellExport>,
    ri: i64,
    cid: &str,
) -> CellExport {
    m.get(&(ri, cid.to_string()))
        .cloned()
        .unwrap_or_default()
}

pub fn build_csv(
    headers: &[ExportColumn],
    r0: i64,
    r1: i64,
    cell_map: &HashMap<(i64, String), CellExport>,
    opts: Option<&GridExportOptions>,
) -> String {
    let inc_s = opts.map(|o| o.include_status).unwrap_or(false);
    let inc_m = opts.map(|o| o.include_metadata).unwrap_or(false);

    let mut header_line: Vec<String> = Vec::new();
    for h in headers {
        header_line.push(escape_csv(&h.name));
        if inc_s {
            header_line.push(escape_csv(&format!("{}__status", h.name)));
        }
        if inc_m {
            header_line.push(escape_csv(&format!("{}__meta", h.name)));
        }
    }
    let mut csv = header_line.join(",");
    csv.push('\n');

    for ri in r0..=r1 {
        let mut parts: Vec<String> = Vec::new();
        for h in headers {
            let c = cell_lookup(cell_map, ri, &h.id);
            parts.push(escape_csv(&c.value));
            if inc_s {
                parts.push(escape_csv(&c.status));
            }
            if inc_m {
                let meta = json!({
                    "source": c.source,
                    "modelUsed": c.model_used,
                    "updatedAt": c.updated_at,
                })
                .to_string();
                parts.push(escape_csv(&meta));
            }
        }
        csv.push_str(&parts.join(","));
        csv.push('\n');
    }
    csv
}

pub fn build_json_rows(
    headers: &[ExportColumn],
    r0: i64,
    r1: i64,
    cell_map: &HashMap<(i64, String), CellExport>,
    opts: Option<&GridExportOptions>,
) -> Vec<Value> {
    let inc_s = opts.map(|o| o.include_status).unwrap_or(false);
    let inc_m = opts.map(|o| o.include_metadata).unwrap_or(false);
    let mut rows_json: Vec<Value> = Vec::new();
    for ri in r0..=r1 {
        let mut row = serde_json::Map::new();
        for h in headers {
            let c = cell_lookup(cell_map, ri, &h.id);
            row.insert(h.name.clone(), json!(c.value));
            if inc_s {
                row.insert(format!("{}__status", h.name), json!(c.status));
            }
            if inc_m {
                row.insert(
                    format!("{}__meta", h.name),
                    json!({
                        "source": c.source,
                        "modelUsed": c.model_used,
                        "updatedAt": c.updated_at,
                    }),
                );
            }
        }
        rows_json.push(Value::Object(row));
    }
    rows_json
}

#[cfg(test)]
mod export_row_tests {
    use super::*;

    #[test]
    fn row_range_clamps_and_orders() {
        let (a, b) = export_row_range(5, None);
        assert_eq!((a, b), (0, 4));
        let mut o = GridExportOptions::default();
        o.row_start = Some(3);
        o.row_end = Some(1);
        let (a, b) = export_row_range(5, Some(&o));
        assert_eq!((a, b), (1, 3));
    }

    #[test]
    fn json_export_includes_status_and_meta() {
        let headers = vec![ExportColumn {
            id: "c1".into(),
            name: "Topic".into(),
        }];
        let mut map = HashMap::new();
        map.insert(
            (0, "c1".into()),
            CellExport {
                value: "Robotics".into(),
                status: "ai_done".into(),
                source: Some("ai".into()),
                model_used: Some("m".into()),
                updated_at: Some("now".into()),
            },
        );
        let opts = GridExportOptions {
            include_status: true,
            include_metadata: true,
            ..Default::default()
        };
        let rows = build_json_rows(&headers, 0, 0, &map, Some(&opts));
        let obj = rows[0].as_object().unwrap();
        assert_eq!(obj.get("Topic").and_then(|v| v.as_str()), Some("Robotics"));
        assert!(obj.contains_key("Topic__status"));
        assert!(obj.contains_key("Topic__meta"));
    }
}
