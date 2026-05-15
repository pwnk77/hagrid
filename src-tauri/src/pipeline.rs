//! Enrichment pipeline DB state (P3-3 subset).

use libsql::params;
use libsql::Connection;

use crate::error::AppError;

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
