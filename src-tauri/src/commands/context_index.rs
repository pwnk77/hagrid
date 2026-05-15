//! Context chunk indexing and retrieval commands.

use libsql::params;
use serde::Serialize;
use tauri::State;
use uuid::Uuid;

use crate::context::chunk::split_into_chunks;
use crate::context::retrieve::{build_rag_snippet, retrieve_chunks, RetrievedChunk};
use crate::embeddings;
use crate::error::AppError;
use crate::state::AppState;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ContextIndexStatusRow {
    pub source_id: String,
    pub source_name: String,
    pub status: String,
    pub chunk_count: i64,
    pub retrieval_mode: String,
    pub error_message: Option<String>,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IndexContextSourceResult {
    pub source_id: String,
    pub status: String,
    pub chunk_count: i64,
    pub retrieval_mode: String,
    pub error_message: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RetrievedContextPreview {
    pub mode: String,
    pub chunks: Vec<RetrievedChunk>,
    pub rag_snippet: String,
}

pub async fn index_context_source_inner(
    state: &AppState,
    source_id: &str,
) -> Result<IndexContextSourceResult, AppError> {
    let conn = state.db.lock().await;
    let mut rows = conn
        .query(
            "SELECT id, project_id, name, content
             FROM context_sources
             WHERE id = ?1",
            params![source_id.to_string()],
        )
        .await?;
    let source = rows
        .next()
        .await?
        .ok_or_else(|| AppError::NotFound {
            entity: "context_source".into(),
            id: source_id.to_string(),
        })?;
    let source_id: String = source.get(0)?;
    let project_id: String = source.get(1)?;
    let source_name: String = source.get(2)?;
    let content: String = source.get(3)?;
    let chunks = split_into_chunks(&source_id, &content);

    let job_id = Uuid::new_v4().to_string();
    conn.execute(
        "INSERT INTO embedding_jobs (
            id, source_id, project_id, status, total_chunks, processed_chunks, error_message,
            retrieval_mode, started_at, completed_at, created_at, updated_at
         ) VALUES (?1, ?2, ?3, 'indexing', ?4, 0, NULL, 'fallback', datetime('now'), NULL, datetime('now'), datetime('now'))",
        params![job_id, source_id.clone(), project_id.clone(), chunks.len() as i64],
    )
    .await?;
    conn.execute(
        "DELETE FROM context_chunks WHERE source_id = ?1",
        params![source_id.clone()],
    )
    .await?;
    for c in &chunks {
        conn.execute(
            "INSERT INTO context_chunks (
                id, source_id, project_id, chunk_index, text, embedding_json, token_count, start_pos, end_pos, metadata, created_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, NULL, ?6, ?7, ?8, '{}', datetime('now'))",
            params![
                c.id.clone(),
                source_id.clone(),
                project_id.clone(),
                c.chunk_index,
                c.text.clone(),
                c.token_count,
                c.start_pos,
                c.end_pos
            ],
        )
        .await?;
    }

    let provider = crate::commands::settings::read_json_string_setting(&conn, "provider", "openrouter")
        .await?;
    let model = crate::commands::settings::read_json_string_setting(
        &conn,
        "embedding_model",
        if provider.eq_ignore_ascii_case("ollama") {
            "nomic-embed-text"
        } else {
            "openai/text-embedding-3-small"
        },
    )
    .await?;
    drop(rows);

    let mut processed: i64 = 0;
    let mut retrieval_mode = "fallback_keyword".to_string();
    let mut final_status = if chunks.is_empty() {
        "failed".to_string()
    } else {
        "fallback_ready".to_string()
    };
    let mut error_message = if chunks.is_empty() {
        Some("No chunks extracted from source.".to_string())
    } else {
        None
    };

    if !chunks.is_empty()
        && (provider.eq_ignore_ascii_case("ollama") || provider.eq_ignore_ascii_case("openrouter"))
    {
        let mut had_embedding = false;
        for c in &chunks {
            match embeddings::embed_text_for_indexing(&provider, &model, &c.text).await {
                Ok(vec) => {
                    had_embedding = true;
                    processed += 1;
                    conn.execute(
                        "UPDATE context_chunks SET embedding_json = ?1 WHERE id = ?2",
                        params![serde_json::to_string(&vec)?, c.id.clone()],
                    )
                    .await?;
                }
                Err(err) => {
                    error_message = Some(err);
                    break;
                }
            }
        }
        if had_embedding {
            final_status = "indexed".to_string();
            retrieval_mode = "vector".to_string();
            error_message = None;
        }
    }

    conn.execute(
        "UPDATE embedding_jobs
         SET status = ?1,
             processed_chunks = ?2,
             retrieval_mode = ?3,
             error_message = ?4,
             completed_at = datetime('now'),
             updated_at = datetime('now')
         WHERE source_id = ?5",
        params![
            final_status.clone(),
            processed,
            retrieval_mode.clone(),
            error_message.clone(),
            source_id.clone()
        ],
    )
    .await?;

    let _ = source_name; // retained for possible future event payloads.
    Ok(IndexContextSourceResult {
        source_id,
        status: final_status,
        chunk_count: chunks.len() as i64,
        retrieval_mode,
        error_message,
    })
}

#[tauri::command(rename_all = "snake_case")]
pub async fn index_context_source(
    state: State<'_, AppState>,
    source_id: String,
) -> Result<IndexContextSourceResult, AppError> {
    index_context_source_inner(state.inner(), &source_id).await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn get_context_index_status(
    state: State<'_, AppState>,
    project_id: String,
) -> Result<Vec<ContextIndexStatusRow>, AppError> {
    let conn = state.db.lock().await;
    let mut rows = conn
        .query(
            "SELECT s.id, s.name,
                    COALESCE(j.status, 'not_indexed') AS status,
                    (SELECT COUNT(*) FROM context_chunks c WHERE c.source_id = s.id) AS chunk_count,
                    COALESCE(j.retrieval_mode, 'fallback_keyword') AS retrieval_mode,
                    j.error_message,
                    COALESCE(j.updated_at, s.created_at) AS updated_at
             FROM context_sources s
             LEFT JOIN (
                 SELECT source_id, status, retrieval_mode, error_message, updated_at
                 FROM embedding_jobs
                 WHERE project_id = ?1
                 ORDER BY updated_at DESC
             ) j ON j.source_id = s.id
             WHERE s.project_id = ?1
             GROUP BY s.id
             ORDER BY updated_at DESC",
            params![project_id],
        )
        .await?;
    let mut out = Vec::new();
    while let Some(r) = rows.next().await? {
        out.push(ContextIndexStatusRow {
            source_id: r.get(0)?,
            source_name: r.get(1)?,
            status: r.get(2)?,
            chunk_count: r.get(3)?,
            retrieval_mode: r.get(4)?,
            error_message: r.get(5)?,
            updated_at: r.get(6)?,
        });
    }
    Ok(out)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn search_context_chunks(
    state: State<'_, AppState>,
    project_id: String,
    query: String,
    limit: Option<i64>,
) -> Result<Vec<RetrievedChunk>, AppError> {
    let conn = state.db.lock().await;
    retrieve_chunks(&conn, &project_id, &query, limit.unwrap_or(12)).await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn preview_retrieved_context(
    state: State<'_, AppState>,
    grid_id: String,
    prompt: String,
    row_index: Option<i64>,
    limit: Option<i64>,
) -> Result<RetrievedContextPreview, AppError> {
    let _ = row_index;
    let conn = state.db.lock().await;
    let mut rows = conn
        .query(
            "SELECT project_id FROM grids WHERE id = ?1 LIMIT 1",
            params![grid_id.clone()],
        )
        .await?;
    let r = rows
        .next()
        .await?
        .ok_or_else(|| AppError::NotFound {
            entity: "grid".into(),
            id: grid_id,
        })?;
    let project_id: String = r.get(0)?;
    let chunks = retrieve_chunks(&conn, &project_id, &prompt, limit.unwrap_or(5)).await?;
    let mode = chunks
        .first()
        .map(|c| c.retrieval_mode.clone())
        .unwrap_or_else(|| "none".into());
    let rag_snippet = build_rag_snippet(&chunks);
    Ok(RetrievedContextPreview {
        mode,
        chunks,
        rag_snippet,
    })
}
