//! Project-level context digest for lightweight RAG (P3-2 subset).

use std::env;

use libsql::params;
use libsql::Connection;
use serde::Deserialize;
use serde_json::json;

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

#[derive(Debug, Deserialize)]
struct OllamaEmbeddingResponse {
    embedding: Vec<f32>,
}

#[derive(Debug, Deserialize)]
struct OpenRouterEmbData {
    embedding: Vec<f32>,
}

#[derive(Debug, Deserialize)]
struct OpenRouterEmbResponse {
    data: Vec<OpenRouterEmbData>,
}

async fn embed_with_ollama(input: &str, model: &str) -> Result<Vec<f32>, String> {
    let base = env::var("OLLAMA_HOST").unwrap_or_else(|_| "http://127.0.0.1:11434".into());
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(8))
        .build()
        .map_err(|e| e.to_string())?;
    let url = format!("{}/api/embeddings", base.trim_end_matches('/'));
    let res = client
        .post(url)
        .json(&json!({ "model": model, "prompt": input }))
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !res.status().is_success() {
        return Err(format!("ollama embeddings status {}", res.status()));
    }
    let parsed = res
        .json::<OllamaEmbeddingResponse>()
        .await
        .map_err(|e| e.to_string())?;
    Ok(parsed.embedding)
}

async fn embed_with_openrouter(input: &str, model: &str) -> Result<Vec<f32>, String> {
    let key = env::var("OPENROUTER_API_KEY")
        .or_else(|_| env::var("OR_API_KEY"))
        .map_err(|_| "missing OPENROUTER_API_KEY".to_string())?;
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(12))
        .build()
        .map_err(|e| e.to_string())?;
    let res = client
        .post("https://openrouter.ai/api/v1/embeddings")
        .header("Authorization", format!("Bearer {}", key))
        .header("HTTP-Referer", "https://github.com/hagrid")
        .header("X-Title", "Hagrid")
        .json(&json!({ "model": model, "input": input }))
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !res.status().is_success() {
        return Err(format!("openrouter embeddings status {}", res.status()));
    }
    let parsed = res
        .json::<OpenRouterEmbResponse>()
        .await
        .map_err(|e| e.to_string())?;
    parsed
        .data
        .first()
        .map(|d| d.embedding.clone())
        .ok_or_else(|| "openrouter returned no embedding".to_string())
}

pub async fn embed_text_for_indexing(
    provider: &str,
    model: &str,
    text: &str,
) -> Result<Vec<f32>, String> {
    if provider.eq_ignore_ascii_case("ollama") {
        return embed_with_ollama(text, model).await;
    }
    if provider.eq_ignore_ascii_case("openrouter") {
        return embed_with_openrouter(text, model).await;
    }
    Err(format!("unsupported embedding provider '{}'", provider))
}

pub async fn embed_query_for_retrieval(
    conn: &Connection,
    query: &str,
) -> Result<Vec<f32>, AppError> {
    let provider = crate::commands::settings::read_json_string_setting(conn, "provider", "openrouter")
        .await?;
    let model = crate::commands::settings::read_json_string_setting(
        conn,
        "embedding_model",
        if provider.eq_ignore_ascii_case("ollama") {
            "nomic-embed-text"
        } else {
            "openai/text-embedding-3-small"
        },
    )
    .await?;
    embed_text_for_indexing(&provider, &model, query)
        .await
        .map_err(AppError::Internal)
}

pub fn cosine_similarity(a: &[f32], b: &[f32]) -> f64 {
    if a.is_empty() || b.is_empty() || a.len() != b.len() {
        return f64::NAN;
    }
    let mut dot = 0.0_f64;
    let mut na = 0.0_f64;
    let mut nb = 0.0_f64;
    for (x, y) in a.iter().zip(b.iter()) {
        let xf = *x as f64;
        let yf = *y as f64;
        dot += xf * yf;
        na += xf * xf;
        nb += yf * yf;
    }
    if na == 0.0 || nb == 0.0 {
        return f64::NAN;
    }
    dot / (na.sqrt() * nb.sqrt())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cosine_similarity_handles_basic_vectors() {
        let a = vec![1.0_f32, 0.0, 0.0];
        let b = vec![1.0_f32, 0.0, 0.0];
        let c = vec![0.0_f32, 1.0, 0.0];
        assert!((cosine_similarity(&a, &b) - 1.0).abs() < 1e-6);
        assert!(cosine_similarity(&a, &c).abs() < 1e-6);
    }
}
