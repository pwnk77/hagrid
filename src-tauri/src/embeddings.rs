//! Project-level context digest for lightweight RAG (P3-2 subset).

use libsql::params;
use libsql::Connection;

use crate::error::AppError;

const MAX_DIGEST_CHARS: usize = 12_000;

/// Concatenate recent context source bodies for a project (bounded size).
pub async fn project_context_digest(
    conn: &Connection,
    project_id: &str,
) -> Result<String, AppError> {
    let mut rows = conn
        .query(
            "SELECT content FROM context_sources \
             WHERE project_id = ?1 ORDER BY created_at DESC LIMIT 32",
            params![project_id.to_string()],
        )
        .await?;
    let mut buf = String::new();
    while let Some(r) = rows.next().await? {
        let c: String = r.get(0)?;
        if buf.len() >= MAX_DIGEST_CHARS {
            break;
        }
        let room = MAX_DIGEST_CHARS.saturating_sub(buf.len());
        let slice: String = c.chars().take(room).collect();
        if !buf.is_empty() {
            buf.push_str("\n---\n");
        }
        buf.push_str(&slice);
    }
    Ok(buf.trim().to_string())
}
