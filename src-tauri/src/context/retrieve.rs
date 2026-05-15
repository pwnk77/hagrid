//! Chunk retrieval: vector similarity with keyword fallback.

use libsql::params;
use serde::Serialize;

use crate::embeddings;
use crate::error::AppError;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RetrievedChunk {
    pub chunk_id: String,
    pub source_id: String,
    pub source_name: String,
    pub text: String,
    pub score: f64,
    pub retrieval_mode: String,
}

fn parse_embedding(json_text: &str) -> Option<Vec<f32>> {
    serde_json::from_str::<Vec<f32>>(json_text).ok()
}

pub async fn retrieve_chunks(
    conn: &libsql::Connection,
    project_id: &str,
    query: &str,
    limit: i64,
) -> Result<Vec<RetrievedChunk>, AppError> {
    let q = query.trim();
    if q.is_empty() {
        return Ok(vec![]);
    }
    let topn = limit.clamp(1, 20) as usize;
    let query_embedding = embeddings::embed_query_for_retrieval(conn, q).await;

    if let Ok(qvec) = query_embedding {
        let mut rows = conn
            .query(
                "SELECT c.id, c.source_id, s.name, c.text, c.embedding_json
                 FROM context_chunks c
                 JOIN context_sources s ON s.id = c.source_id
                 WHERE c.project_id = ?1 AND c.embedding_json IS NOT NULL
                 LIMIT 1000",
                params![project_id.to_string()],
            )
            .await?;
        let mut scored = Vec::new();
        while let Some(r) = rows.next().await? {
            let emb_json: Option<String> = r.get(4)?;
            let Some(ej) = emb_json else { continue };
            let Some(cvec) = parse_embedding(&ej) else { continue };
            let score = embeddings::cosine_similarity(&qvec, &cvec);
            if score.is_finite() {
                scored.push(RetrievedChunk {
                    chunk_id: r.get(0)?,
                    source_id: r.get(1)?,
                    source_name: r.get(2)?,
                    text: r.get(3)?,
                    score,
                    retrieval_mode: "vector".into(),
                });
            }
        }
        if !scored.is_empty() {
            scored.sort_by(|a, b| b.score.total_cmp(&a.score));
            scored.truncate(topn);
            return Ok(scored);
        }
    }

    let needle = format!("%{}%", q.replace('%', "\\%"));
    let mut rows = conn
        .query(
            "SELECT c.id, c.source_id, s.name, c.text
             FROM context_chunks c
             JOIN context_sources s ON s.id = c.source_id
             WHERE c.project_id = ?1
               AND lower(c.text) LIKE lower(?2) ESCAPE '\\'
             LIMIT 200",
            params![project_id.to_string(), needle],
        )
        .await?;
    let mut out = Vec::new();
    while let Some(r) = rows.next().await? {
        let text: String = r.get(3)?;
        let denom = (text.len() as f64).max(1.0);
        let base = (q.len() as f64) / denom;
        out.push(RetrievedChunk {
            chunk_id: r.get(0)?,
            source_id: r.get(1)?,
            source_name: r.get(2)?,
            text,
            score: base,
            retrieval_mode: "fallback_keyword".into(),
        });
    }
    out.sort_by(|a, b| b.score.total_cmp(&a.score));
    out.truncate(topn);
    Ok(out)
}

pub fn build_rag_snippet(chunks: &[RetrievedChunk]) -> String {
    chunks
        .iter()
        .enumerate()
        .map(|(i, c)| {
            format!(
                "[{}] {} ({:.3}, {}):\n{}",
                i + 1,
                c.source_name,
                c.score,
                c.retrieval_mode,
                c.text
            )
        })
        .collect::<Vec<_>>()
        .join("\n\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rag_snippet_contains_source_and_mode() {
        let chunks = vec![RetrievedChunk {
            chunk_id: "c1".into(),
            source_id: "s1".into(),
            source_name: "Doc A".into(),
            text: "some snippet".into(),
            score: 0.9,
            retrieval_mode: "fallback_keyword".into(),
        }];
        let out = build_rag_snippet(&chunks);
        assert!(out.contains("Doc A"));
        assert!(out.contains("fallback_keyword"));
    }
}
