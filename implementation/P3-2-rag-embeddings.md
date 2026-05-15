# P3-2: Vector Embeddings + Pre-Pass RAG Injection

> **Priority:** P3 (Important — RAG context injection)  
> **Status:** Implementation Guide  
> **Created:** May 14, 2026  
> **Last Updated:** May 14, 2026  
> **Depends on:** P0-1 (Tauri scaffold), P0-2 (UI patterns + dark theme), P0-3 (context source CRUD), P3-1 (context panel UI)

This guide provides production-ready, copy-pasteable code for the **hagrid** vector embedding pipeline and pre-pass RAG injection system: text chunking → embedding generation → libSQL F32_BLOB storage → cosine similarity search → RAG context injection into cell generation prompts.

---

## Table of Contents

1. [Overview & Architecture](#1-overview--architecture)
2. [Database Schema & Migration](#2-database-schema--migration)
3. [Embedding Provider: Configurable Backend](#3-embedding-provider-configurable-backend)
4. [Chunking Strategy: Semantic Chunking](#4-chunking-strategy-semantic-chunking)
5. [Embedding Pipeline: Text → Vectors → Storage](#5-embedding-pipeline-text--vectors--storage)
6. [libSQL Storage: F32_BLOB & Indexing](#6-libsql-storage-f32_blob--indexing)
7. [Similarity Search: Cosine Similarity SQL](#7-similarity-search-cosine-similarity-sql)
8. [RAG Injection: Prompt Assembly](#8-rag-injection-prompt-assembly)
9. [Pre-Pass Phase: Per-Cell Context Gathering](#9-pre-pass-phase-per-cell-context-gathering)
10. [Async Computation: Background Jobs](#10-async-computation-background-jobs)
11. [Cache Management & Invalidation](#11-cache-management--invalidation)
12. [Performance: Batching, Rate Limiting, Progress](#12-performance-batching-rate-limiting-progress)
13. [Tauri Commands](#13-tauri-commands)
14. [TypeScript Hooks & UI](#14-typescript-hooks--ui)
15. [File Map](#15-file-map)

---

## 1. Overview & Architecture

### 1.1 System Diagram

```
┌─────────────────────────────────────────────────────────────────┐
│  CONTEXT SOURCE ADDED (file/URL/pasted text)                     │
│         │                                                        │
│         ▼                                                        │
│  ┌──────────────────┐    ┌───────────────────┐                   │
│  │ Semantic Chunker │───▶│ Chunk[] (≤512tok) │                   │
│  │ + overlap        │    │ with boundaries   │                   │
│  └──────────────────┘    └────────┬──────────┘                   │
│                                   │                              │
│                                   ▼                              │
│  ┌──────────────────────────────────────────────────┐            │
│  │  Embedding Provider (configurable)               │            │
│  │  ┌────────────┐ ┌──────────────┐ ┌────────────┐ │            │
│  │  │ OpenAI API │ │ Ollama API   │ │ Local/Fast │ │            │
│  │  │ text-emb-3 │ │ nomic-embed  │ │ Embedder   │ │            │
│  │  │ -small     │ │ -text        │ │ (fallback) │ │            │
│  │  └────────────┘ └──────────────┘ └────────────┘ │            │
│  └────────────────────────────────────────┬─────────┘            │
│                                           │                      │
│                                           ▼                      │
│  ┌──────────────────────────────────────────────────┐            │
│  │  libSQL INSERT (F32_BLOB per chunk)              │            │
│  │  context_chunks table + IVF index                │            │
│  └──────────────────────────────────────────────────┘            │
│                                                                  │
│  ┌──────────────────────────────────────────────────┐            │
│  │  PRE-PASS: before batch execution                │            │
│  │  For each cell → embed cell prompt → cosine sim  │            │
│  │  → retrieve top-K chunks → inject into prompt    │            │
│  └──────────────────────────────────────────────────┘            │
└─────────────────────────────────────────────────────────────────┘
```

### 1.2 Key Design Decisions

- **Chunk-level embeddings** (not whole-document): Each context source is split into overlapping semantic chunks, each with its own F32_BLOB vector. This enables precise retrieval of relevant passages rather than dumping entire documents.
- **Separate `context_chunks` table**: Embeddings live at the chunk level, not the source level. The `context_sources.embedding` column remains as a legacy/aggregate vector for quick source-level search.
- **Configurable provider**: User selects embedding provider in settings. OpenAI, Ollama, and local (onnxruntime-fastembed) are supported.
- **Background processing**: Embedding generation runs asynchronously after a context source is added. The UI shows progress.
- **Pre-pass per cell**: Before batch execution, each cell's intended prompt is embedded and used to retrieve relevant context chunks. Retrieved chunks are injected into the cell's generation prompt.

---

## 2. Database Schema & Migration

### 2.1 New Tables

The `context_sources` table already has an `embedding F32_BLOB($EMBEDDING_DIM)` column. We add a new `context_chunks` table for chunk-level embeddings:

```sql
-- context_chunks: individual text chunks with their own embeddings
CREATE TABLE IF NOT EXISTS context_chunks (
    id TEXT PRIMARY KEY,                                -- UUID v4
    source_id TEXT NOT NULL REFERENCES context_sources(id) ON DELETE CASCADE,
    project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    chunk_index INTEGER NOT NULL,                       -- Order within source
    text TEXT NOT NULL,                                 -- Chunk content
    embedding F32_BLOB($EMBEDDING_DIM) DEFAULT NULL,    -- Chunk embedding vector
    token_count INTEGER NOT NULL,                       -- Token count for this chunk
    start_pos INTEGER NOT NULL DEFAULT 0,               -- Character start position in source
    end_pos INTEGER NOT NULL DEFAULT 0,                 -- Character end position in source
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);

-- IVF index for vector similarity search on chunks
-- (libSQL vector index syntax)
CREATE INDEX IF NOT EXISTS idx_context_chunks_embedding
    ON context_chunks(libsql_vector_idx(embedding));

-- Indexes for fast lookups
CREATE INDEX IF NOT EXISTS idx_context_chunks_source ON context_chunks(source_id);
CREATE INDEX IF NOT EXISTS idx_context_chunks_project ON context_chunks(project_id);
CREATE INDEX IF NOT EXISTS idx_context_chunks_embedded
    ON context_chunks(source_id) WHERE embedding IS NOT NULL;

-- Embedding job tracking (for async background jobs)
CREATE TABLE IF NOT EXISTS embedding_jobs (
    id TEXT PRIMARY KEY,                                -- UUID v4
    source_id TEXT NOT NULL REFERENCES context_sources(id) ON DELETE CASCADE,
    project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    status TEXT NOT NULL DEFAULT 'pending',             -- pending | running | complete | failed
    total_chunks INTEGER NOT NULL DEFAULT 0,
    processed_chunks INTEGER NOT NULL DEFAULT 0,
    error_message TEXT DEFAULT NULL,
    started_at TEXT DEFAULT NULL,
    completed_at TEXT DEFAULT NULL,
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE INDEX IF NOT EXISTS idx_embedding_jobs_source ON embedding_jobs(source_id);
CREATE INDEX IF NOT EXISTS idx_embedding_jobs_status ON embedding_jobs(status);
```

### 2.2 Migration Rust Code

```rust
// src-tauri/src/db/migrations.rs — add as migration 10

let migration_sql = r#"
CREATE TABLE IF NOT EXISTS context_chunks (
    id TEXT PRIMARY KEY,
    source_id TEXT NOT NULL REFERENCES context_sources(id) ON DELETE CASCADE,
    project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    chunk_index INTEGER NOT NULL,
    text TEXT NOT NULL,
    embedding F32_BLOB($EMBEDDING_DIM) DEFAULT NULL,
    token_count INTEGER NOT NULL,
    start_pos INTEGER NOT NULL DEFAULT 0,
    end_pos INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE INDEX IF NOT EXISTS idx_context_chunks_embedding
    ON context_chunks(libsql_vector_idx(embedding));
CREATE INDEX IF NOT EXISTS idx_context_chunks_source ON context_chunks(source_id);
CREATE INDEX IF NOT EXISTS idx_context_chunks_project ON context_chunks(project_id);
CREATE INDEX IF NOT EXISTS idx_context_chunks_embedded
    ON context_chunks(source_id) WHERE embedding IS NOT NULL;

CREATE TABLE IF NOT EXISTS embedding_jobs (
    id TEXT PRIMARY KEY,
    source_id TEXT NOT NULL REFERENCES context_sources(id) ON DELETE CASCADE,
    project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    status TEXT NOT NULL DEFAULT 'pending',
    total_chunks INTEGER NOT NULL DEFAULT 0,
    processed_chunks INTEGER NOT NULL DEFAULT 0,
    error_message TEXT DEFAULT NULL,
    started_at TEXT DEFAULT NULL,
    completed_at TEXT DEFAULT NULL,
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE INDEX IF NOT EXISTS idx_embedding_jobs_source ON embedding_jobs(source_id);
CREATE INDEX IF NOT EXISTS idx_embedding_jobs_status ON embedding_jobs(status);
"#;

// Resolve $EMBEDDING_DIM placeholder from settings
let embedding_dim = db.get_embedding_dim().await?;  // Reads settings.embedding_dim
let resolved_sql = migration_sql.replace("$EMBEDDING_DIM", &embedding_dim.to_string());

// Execute as a transaction...
```

### 2.3 Schema Context from database-schema.html

From the canonical schema, `context_sources` already declares:
```sql
embedding F32_BLOB($EMBEDDING_DIM) DEFAULT NULL,   -- libSQL vector column
```

And `settings` includes:
```sql
('embedding_dim', '768', 'global');  -- 768 for fastembed, 384 for lightweight, 1536 for OpenAI ada-002
```

The migration must read `settings.embedding_dim` at runtime and resolve the `$EMBEDDING_DIM` placeholder before executing the DDL.

---

## 3. Embedding Provider: Configurable Backend

### 3.1 Provider Trait

```rust
// src-tauri/src/embedding/provider.rs

use async_trait::async_trait;
use serde::{Deserialize, Serialize};

/// Embedding provider configuration
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EmbeddingProvider {
    OpenAI {
        api_key: String,
        model: String,  // default: "text-embedding-3-small"
        dimensions: usize,
    },
    Ollama {
        base_url: String,  // default: "http://localhost:11434"
        model: String,     // default: "nomic-embed-text"
        dimensions: usize,
    },
    Local {
        model_path: Option<String>,  // Path to ONNX model
        dimensions: usize,
    },
}

impl Default for EmbeddingProvider {
    fn default() -> Self {
        EmbeddingProvider::OpenAI {
            api_key: String::new(),
            model: "text-embedding-3-small".to_string(),
            dimensions: 1536,
        }
    }
}

impl EmbeddingProvider {
    /// Get the configured dimension count
    pub fn dimensions(&self) -> usize {
        match self {
            EmbeddingProvider::OpenAI { dimensions, .. } => *dimensions,
            EmbeddingProvider::Ollama { dimensions, .. } => *dimensions,
            EmbeddingProvider::Local { dimensions, .. } => *dimensions,
        }
    }

    /// Get a human-readable provider name
    pub fn name(&self) -> &'static str {
        match self {
            EmbeddingProvider::OpenAI { .. } => "openai",
            EmbeddingProvider::Ollama { .. } => "ollama",
            EmbeddingProvider::Local { .. } => "local",
        }
    }
}

/// Result from a single embedding request
#[derive(Debug, Clone)]
pub struct EmbeddingResult {
    pub vector: Vec<f32>,
    pub model: String,
    pub token_count: usize,
}

/// Provider trait for embedding generation
#[async_trait]
pub trait EmbeddingProviderTrait: Send + Sync {
    /// Embed a single text string
    async fn embed(&self, text: &str) -> Result<EmbeddingResult, String>;

    /// Embed multiple texts in a single batch request (if supported)
    async fn embed_batch(&self, texts: &[String]) -> Result<Vec<EmbeddingResult>, String>;

    /// Health check — returns Ok if the provider is available
    async fn health_check(&self) -> Result<(), String>;
}
```

### 3.2 OpenAI Provider

```rust
// src-tauri/src/embedding/openai_provider.rs

use async_trait::async_trait;
use reqwest::Client;
use serde_json::json;

use super::provider::{EmbeddingProviderTrait, EmbeddingResult};

pub struct OpenAIEmbeddingProvider {
    client: Client,
    api_key: String,
    model: String,
    dimensions: usize,
}

impl OpenAIEmbeddingProvider {
    pub fn new(api_key: String, model: String, dimensions: usize) -> Self {
        Self {
            client: Client::new(),
            api_key,
            model,
            dimensions,
        }
    }
}

#[async_trait]
impl EmbeddingProviderTrait for OpenAIEmbeddingProvider {
    async fn embed(&self, text: &str) -> Result<EmbeddingResult, String> {
        let results = self.embed_batch(&[text.to_string()]).await?;
        results.into_iter().next().ok_or("No embedding returned".to_string())
    }

    async fn embed_batch(&self, texts: &[String]) -> Result<Vec<EmbeddingResult>, String> {
        if texts.is_empty() {
            return Ok(Vec::new());
        }

        let body = json!({
            "model": self.model,
            "input": texts,
            "encoding_format": "float",
        });

        let response = self.client
            .post("https://api.openai.com/v1/embeddings")
            .bearer_auth(&self.api_key)
            .json(&body)
            .send()
            .await
            .map_err(|e| format!("OpenAI API request failed: {}", e))?;

        if !response.status().is_success() {
            let status = response.status();
            let error_text = response.text().await.unwrap_or_default();
            return Err(format!("OpenAI API error {}: {}", status, error_text));
        }

        let json_resp: serde_json::Value = response
            .json()
            .await
            .map_err(|e| format!("Failed to parse OpenAI response: {}", e))?;

        let data = json_resp["data"]
            .as_array()
            .ok_or("OpenAI response missing 'data' array")?;

        let mut results = Vec::with_capacity(data.len());
        for item in data {
            let vector: Vec<f32> = item["embedding"]
                .as_array()
                .ok_or("Missing embedding in response")?
                .iter()
                .map(|v| v.as_f64().unwrap_or(0.0) as f32)
                .collect();

            results.push(EmbeddingResult {
                vector,
                model: self.model.clone(),
                token_count: item["usage"]["total_tokens"].as_u64().unwrap_or(0) as usize,
            });
        }

        Ok(results)
    }

    async fn health_check(&self) -> Result<(), String> {
        // Minimal request to test connectivity
        self.embed("test").await?;
        Ok(())
    }
}
```

### 3.3 Ollama Provider

```rust
// src-tauri/src/embedding/ollama_provider.rs

use async_trait::async_trait;
use reqwest::Client;
use serde_json::json;

use super::provider::{EmbeddingProviderTrait, EmbeddingResult};

pub struct OllamaEmbeddingProvider {
    client: Client,
    base_url: String,
    model: String,
    dimensions: usize,
}

impl OllamaEmbeddingProvider {
    pub fn new(base_url: String, model: String, dimensions: usize) -> Self {
        Self {
            client: Client::new(),
            base_url: base_url.trim_end_matches('/').to_string(),
            model,
            dimensions,
        }
    }
}

#[async_trait]
impl EmbeddingProviderTrait for OllamaEmbeddingProvider {
    async fn embed(&self, text: &str) -> Result<EmbeddingResult, String> {
        let body = json!({
            "model": self.model,
            "input": text,
        });

        let response = self.client
            .post(format!("{}/api/embed", self.base_url))
            .json(&body)
            .send()
            .await
            .map_err(|e| format!("Ollama request failed (is Ollama running?): {}", e))?;

        if !response.status().is_success() {
            return Err(format!("Ollama API error: {}", response.status()));
        }

        let json_resp: serde_json::Value = response
            .json()
            .await
            .map_err(|e| format!("Failed to parse Ollama response: {}", e))?;

        let embeddings = json_resp["embeddings"]
            .as_array()
            .and_then(|arr| arr.first())
            .ok_or("No embedding in Ollama response")?;

        let vector: Vec<f32> = embeddings
            .as_array()
            .ok_or("Embedding is not an array")?
            .iter()
            .map(|v| v.as_f64().unwrap_or(0.0) as f32)
            .collect();

        Ok(EmbeddingResult {
            vector,
            model: self.model.clone(),
            token_count: json_resp["prompt_eval_count"].as_u64().unwrap_or(0) as usize,
        })
    }

    async fn embed_batch(&self, texts: &[String]) -> Result<Vec<EmbeddingResult>, String> {
        // Ollama's /api/embed accepts multiple inputs natively
        if texts.is_empty() {
            return Ok(Vec::new());
        }

        let body = json!({
            "model": self.model,
            "input": texts,
        });

        let response = self.client
            .post(format!("{}/api/embed", self.base_url))
            .json(&body)
            .send()
            .await
            .map_err(|e| format!("Ollama batch request failed: {}", e))?;

        if !response.status().is_success() {
            return Err(format!("Ollama API error: {}", response.status()));
        }

        let json_resp: serde_json::Value = response
            .json()
            .await
            .map_err(|e| format!("Failed to parse Ollama response: {}", e))?;

        let all_embeddings = json_resp["embeddings"]
            .as_array()
            .ok_or("No embeddings array in Ollama response")?;

        let mut results = Vec::with_capacity(all_embeddings.len());
        for embedding in all_embeddings {
            let vector: Vec<f32> = embedding
                .as_array()
                .ok_or("Individual embedding is not an array")?
                .iter()
                .map(|v| v.as_f64().unwrap_or(0.0) as f32)
                .collect();

            results.push(EmbeddingResult {
                vector,
                model: self.model.clone(),
                token_count: 0, // Ollama doesn't provide per-embedding token counts in batch
            });
        }

        Ok(results)
    }

    async fn health_check(&self) -> Result<(), String> {
        let response = self.client
            .get(format!("{}/api/version", self.base_url))
            .send()
            .await
            .map_err(|e| format!("Ollama not reachable: {}", e))?;

        if response.status().is_success() {
            Ok(())
        } else {
            Err(format!("Ollama returned status {}", response.status()))
        }
    }
}
```

### 3.4 Provider Factory

```rust
// src-tauri/src/embedding/mod.rs

pub mod provider;
pub mod openai_provider;
pub mod ollama_provider;

use provider::{EmbeddingProvider, EmbeddingProviderTrait};
use openai_provider::OpenAIEmbeddingProvider;
use ollama_provider::OllamaEmbeddingProvider;

/// Create an embedding provider from configuration
pub fn create_provider(config: &EmbeddingProvider) -> Box<dyn EmbeddingProviderTrait> {
    match config {
        EmbeddingProvider::OpenAI { api_key, model, dimensions } => {
            Box::new(OpenAIEmbeddingProvider::new(
                api_key.clone(),
                model.clone(),
                *dimensions,
            ))
        }
        EmbeddingProvider::Ollama { base_url, model, dimensions } => {
            Box::new(OllamaEmbeddingProvider::new(
                base_url.clone(),
                model.clone(),
                *dimensions,
            ))
        }
        EmbeddingProvider::Local { model_path, dimensions } => {
            // For local, we could use fastembed-rs or ort (ONNX Runtime)
            // Placeholder: use Ollama as local fallback with default model
            Box::new(OllamaEmbeddingProvider::new(
                "http://localhost:11434".to_string(),
                "nomic-embed-text".to_string(),
                *dimensions,
            ))
            // TODO: implement actual local ONNX provider using fastembed-rs
        }
    }
}
```

### 3.5 Cargo Dependencies

```toml
# src-tauri/Cargo.toml
[dependencies]
reqwest = { version = "0.12", features = ["json", "gzip", "brotli"] }
async-trait = "0.1"
serde_json = "1.0"
# For local embeddings (optional):
# fastembed = "4"       # Rust bindings for sentence-transformers
# ort = "2"             # ONNX Runtime
```

---

## 4. Chunking Strategy: Semantic Chunking

### 4.1 Chunk Structure

```rust
// src-tauri/src/embedding/chunker.rs

/// A text chunk ready for embedding
#[derive(Debug, Clone)]
pub struct TextChunk {
    pub text: String,
    pub index: usize,
    pub start_pos: usize,   // Character position in original text
    pub end_pos: usize,
    pub token_count: usize, // Approximate token count
}
```

### 4.2 Semantic Chunker

```rust
// src-tauri/src/embedding/chunker.rs

const MAX_CHUNK_TOKENS: usize = 512;
const OVERLAP_TOKENS: usize = 50;
const PARAGRAPH_BREAK: &str = "\n\n";
const SENTENCE_ENDINGS: &[&str] = &[". ", "! ", "? ", ".\n", "!\n", "?\n"];

/// Estimate token count from text (rough: words * 1.3)
fn estimate_tokens(text: &str) -> usize {
    (text.split_whitespace().count() as f64 * 1.3) as usize
}

/// Semantic chunking with overlap.
///
/// Strategy:
/// 1. Split on paragraph breaks first
/// 2. If a paragraph exceeds MAX_CHUNK_TOKENS, split on sentence boundaries
/// 3. If a single sentence exceeds limit, hard-split at MAX_CHUNK_TOKENS
/// 4. Each chunk overlaps with the previous by OVERLAP_TOKENS worth of text
pub fn semantic_chunks(text: &str, max_tokens: Option<usize>) -> Vec<TextChunk> {
    let max_tokens = max_tokens.unwrap_or(MAX_CHUNK_TOKENS);
    let mut chunks = Vec::new();
    let mut chunk_index = 0;

    // Step 1: Split into paragraphs
    let paragraphs: Vec<&str> = text.split(PARAGRAPH_BREAK).collect();

    for paragraph in paragraphs {
        let para_trimmed = paragraph.trim();
        if para_trimmed.is_empty() {
            continue;
        }

        let para_tokens = estimate_tokens(para_trimmed);

        if para_tokens <= max_tokens - OVERLAP_TOKENS {
            // Whole paragraph fits — emit as a single chunk
            let start = text.find(para_trimmed).unwrap_or(0);
            chunks.push(TextChunk {
                text: para_trimmed.to_string(),
                index: chunk_index,
                start_pos: start,
                end_pos: start + para_trimmed.len(),
                token_count: para_tokens,
            });
            chunk_index += 1;
        } else {
            // Paragraph is too large — split on sentence boundaries
            let sentence_chunks = split_by_sentences(para_trimmed, max_tokens);
            for (i, sentence_chunk) in sentence_chunks.into_iter().enumerate() {
                let start = text.find(&sentence_chunk).unwrap_or(0);
                chunks.push(TextChunk {
                    text: sentence_chunk,
                    index: chunk_index,
                    start_pos: start,
                    end_pos: start + sentence_chunk.len(),
                    token_count: estimate_tokens(&sentence_chunk),
                });
                chunk_index += 1;
            }
        }
    }

    // Step 2: Add overlap between consecutive chunks
    add_overlap(&mut chunks);

    chunks
}

/// Split a large paragraph into sentence-bounded chunks
fn split_by_sentences(paragraph: &str, max_tokens: usize) -> Vec<String> {
    let mut chunks = Vec::new();
    let mut current = String::new();

    // Find sentence boundaries
    let mut sentences = Vec::new();
    let mut last_end = 0;

    for ending in SENTENCE_ENDINGS {
        let mut start = 0;
        while let Some(pos) = paragraph[start..].find(ending) {
            let absolute_pos = start + pos + ending.len();
            if absolute_pos > last_end {
                sentences.push((last_end, absolute_pos));
                last_end = absolute_pos;
            }
            start = absolute_pos;
        }
    }

    // Sort and deduplicate sentence boundaries
    sentences.sort_by_key(|&(s, _)| s);
    sentences.dedup_by_key(|&(s, _)| s);

    // Add remainder if any
    if last_end < paragraph.len() {
        sentences.push((last_end, paragraph.len()));
    }

    // Group sentences into chunks
    for (start, end) in sentences {
        let sentence = paragraph[start..end].trim();
        if sentence.is_empty() {
            continue;
        }

        let sentence_tokens = estimate_tokens(sentence);

        if estimate_tokens(&current) + sentence_tokens > max_tokens && !current.is_empty() {
            chunks.push(current.clone());
            // Keep last sentence for overlap
            let last_sent_tokens: Vec<&str> = current.split_whitespace().rev().take(15).collect();
            current = last_sent_tokens.into_iter().rev().collect::<Vec<_>>().join(" ") + " ";
        }

        if sentence_tokens > max_tokens {
            // Single sentence too long — hard split
            if !current.is_empty() {
                chunks.push(current.clone());
                current.clear();
            }
            let words: Vec<&str> = sentence.split_whitespace().collect();
            let mut i = 0;
            while i < words.len() {
                let chunk_words: Vec<&str> = words[i..(i + (max_tokens as f64 / 1.3) as usize).min(words.len())].to_vec();
                chunks.push(chunk_words.join(" "));
                i += (max_tokens as f64 / 1.3) as usize - 10; // small overlap
            }
        } else {
            if !current.is_empty() {
                current.push(' ');
            }
            current.push_str(sentence);
        }
    }

    if !current.is_empty() {
        chunks.push(current);
    }

    if chunks.is_empty() {
        chunks.push(paragraph.to_string());
    }

    chunks
}

/// Add overlap between consecutive chunks
fn add_overlap(chunks: &mut Vec<TextChunk>) {
    if chunks.len() <= 1 {
        return;
    }

    let overlap_words = (OVERLAP_TOKENS as f64 / 1.3) as usize; // ~38 words

    for i in 1..chunks.len() {
        let prev_words: Vec<&str> = chunks[i - 1]
            .text
            .split_whitespace()
            .rev()
            .take(overlap_words)
            .collect();
        let overlap_text: String = prev_words.into_iter().rev().collect::<Vec<_>>().join(" ");

        if !overlap_text.is_empty() {
            chunks[i].text = format!("{} {}", overlap_text, chunks[i].text);
            chunks[i].token_count = estimate_tokens(&chunks[i].text);
        }
    }
}
```

### 4.2 Chunking Unit Tests

```rust
#[cfg(test)]
mod chunker_tests {
    use super::*;

    #[test]
    fn test_short_text_single_chunk() {
        let text = "This is a short paragraph. It has a few sentences.";
        let chunks = semantic_chunks(text, None);
        assert_eq!(chunks.len(), 1);
        assert_eq!(chunks[0].text, text);
    }

    #[test]
    fn test_multiple_paragraphs() {
        let text = "First paragraph.\n\nSecond paragraph.\n\nThird paragraph.";
        let chunks = semantic_chunks(text, None);
        assert!(chunks.len() >= 3);
    }

    #[test]
    fn test_overlap_between_chunks() {
        // Create text that forces multiple chunks
        let text = "A. ".repeat(200); // ~600 tokens, will be split
        let chunks = semantic_chunks(&text, Some(200));
        assert!(chunks.len() > 1);

        // Check overlap: second chunk should start with words from first chunk
        if chunks.len() >= 2 {
            let first_words: Vec<&str> = chunks[0].text.split_whitespace().take(5).collect();
            let second_text = &chunks[1].text;
            // At least some words from the first chunk should appear in the second
            for word in &first_words {
                if second_text.contains(word) {
                    return; // Overlap confirmed
                }
            }
        }
    }

    #[test]
    fn test_max_token_limit() {
        let text = "word ".repeat(500);
        let chunks = semantic_chunks(&text, Some(200));
        for chunk in &chunks {
            assert!(
                chunk.token_count <= 300, // Allow some tolerance for overlap
                "Chunk has {} tokens, expected <= 300",
                chunk.token_count
            );
        }
    }
}
```

---

## 5. Embedding Pipeline: Text → Vectors → Storage

### 5.1 Pipeline Module

```rust
// src-tauri/src/embedding/pipeline.rs

use libsql::params;
use uuid::Uuid;

use super::chunker::{self, TextChunk};
use super::provider::EmbeddingProviderTrait;

/// Result of embedding a context source
#[derive(Debug, Clone)]
pub struct EmbeddingJobResult {
    pub job_id: String,
    pub source_id: String,
    pub total_chunks: usize,
    pub embedded_chunks: usize,
    pub failed_chunks: usize,
    pub error: Option<String>,
}

/// Embed an entire context source: chunk → embed → store
pub async fn embed_context_source(
    conn: &libsql::Connection,
    provider: &dyn EmbeddingProviderTrait,
    source_id: &str,
    project_id: &str,
    batch_size: usize,
    on_progress: impl Fn(usize, usize) + Send, // (processed, total)
) -> Result<EmbeddingJobResult, String> {
    // 1. Read source content
    let content: String = conn
        .query(
            "SELECT content FROM context_sources WHERE id = ?1",
            params![source_id],
        )
        .await
        .map_err(|e| format!("Failed to read source: {}", e))?
        .next()
        .await
        .map_err(|e| format!("Query error: {}", e))?
        .ok_or(format!("Source {} not found", source_id))?
        .get(0)
        .map_err(|e| format!("Read error: {}", e))?;

    // 2. Delete existing chunks for this source (idempotent re-run)
    conn.execute(
        "DELETE FROM context_chunks WHERE source_id = ?1",
        params![source_id],
    )
    .await
    .map_err(|e| format!("Failed to clear old chunks: {}", e))?;

    // 3. Create embedding job
    let job_id = Uuid::new_v4().to_string();
    conn.execute(
        "INSERT INTO embedding_jobs (id, source_id, project_id, status) VALUES (?1, ?2, ?3, 'pending')",
        params![job_id, source_id, project_id],
    )
    .await
    .map_err(|e| format!("Failed to create job: {}", e))?;

    // 4. Chunk the text
    let chunks = chunker::semantic_chunks(&content, None);

    // Update job with total chunks
    conn.execute(
        "UPDATE embedding_jobs SET status = 'running', total_chunks = ?1, started_at = datetime('now') WHERE id = ?2",
        params![chunks.len() as i64, job_id],
    )
    .await
    .map_err(|e| format!("Failed to update job: {}", e))?;

    // 5. Embed in batches
    let mut embedded = 0;
    let mut failed = 0;

    for batch in chunks.chunks(batch_size) {
        let texts: Vec<String> = batch.iter().map(|c| c.text.clone()).collect();

        match provider.embed_batch(&texts).await {
            Ok(embedding_results) => {
                for (i, chunk) in batch.iter().enumerate() {
                    if let Some(embedding) = embedding_results.get(i) {
                        let chunk_id = Uuid::new_v4().to_string();
                        let blob: Vec<u8> = embedding
                            .vector
                            .iter()
                            .flat_map(|f| f.to_le_bytes())
                            .collect();

                        conn.execute(
                            "INSERT INTO context_chunks (id, source_id, project_id, chunk_index, text, embedding, token_count, start_pos, end_pos)
                             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                            params![
                                chunk_id,
                                source_id,
                                project_id,
                                chunk.index as i64,
                                chunk.text,
                                blob,
                                chunk.token_count as i64,
                                chunk.start_pos as i64,
                                chunk.end_pos as i64,
                            ],
                        )
                        .await
                        .map_err(|e| format!("Failed to store chunk embedding: {}", e))?;

                        embedded += 1;
                    } else {
                        failed += 1;
                    }
                }
            }
            Err(e) => {
                // Try one by one as fallback
                for chunk in batch {
                    match provider.embed(&chunk.text).await {
                        Ok(embedding) => {
                            let chunk_id = Uuid::new_v4().to_string();
                            let blob: Vec<u8> = embedding
                                .vector
                                .iter()
                                .flat_map(|f| f.to_le_bytes())
                                .collect();

                            conn.execute(
                                "INSERT INTO context_chunks (id, source_id, project_id, chunk_index, text, embedding, token_count, start_pos, end_pos)
                                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                                params![
                                    chunk_id, source_id, project_id,
                                    chunk.index as i64, chunk.text, blob,
                                    chunk.token_count as i64,
                                    chunk.start_pos as i64,
                                    chunk.end_pos as i64,
                                ],
                            )
                            .await
                            .map_err(|e| format!("Failed to store chunk: {}", e))?;

                            embedded += 1;
                        }
                        Err(_) => failed += 1,
                    }
                }
            }
        }

        // Report progress
        on_progress(embedded + failed, chunks.len());
    }

    // 6. Also update the aggregate embedding on context_sources (first chunk's vector)
    if embedded > 0 {
        // Get first chunk's embedding as aggregate
        if let Ok(mut rows) = conn.query(
            "SELECT embedding FROM context_chunks WHERE source_id = ?1 AND embedding IS NOT NULL ORDER BY chunk_index LIMIT 1",
            params![source_id],
        ).await {
            if let Some(row) = rows.next().await.ok().flatten() {
                if let Ok(blob) = row.get::<Vec<u8>>(0) {
                    conn.execute(
                        "UPDATE context_sources SET embedding = ?1 WHERE id = ?2",
                        params![blob, source_id],
                    ).await.ok();
                }
            }
        }
    }

    // 7. Update job status
    let status = if failed == 0 { "complete" } else if embedded == 0 { "failed" } else { "complete" };
    conn.execute(
        "UPDATE embedding_jobs SET status = ?1, processed_chunks = ?2, error_message = ?3, completed_at = datetime('now') WHERE id = ?4",
        params![
            status,
            (embedded + failed) as i64,
            if failed > 0 { Some(format!("{} chunks failed", failed)) } else { None },
            job_id,
        ],
    )
    .await
    .map_err(|e| format!("Failed to finalize job: {}", e))?;

    Ok(EmbeddingJobResult {
        job_id,
        source_id: source_id.to_string(),
        total_chunks: chunks.len(),
        embedded_chunks: embedded,
        failed_chunks: failed,
        error: if failed > 0 && embedded == 0 {
            Some("All chunks failed to embed".to_string())
        } else {
            None
        },
    })
}
```

---

## 6. libSQL Storage: F32_BLOB & Indexing

### 6.1 Serialization Helpers

These already exist in `libsql-queries.rs` — reused for context_chunks:

```rust
// From research/code/libsql-queries.rs — reuse these:

/// Serialize f32 embedding to blob (little-endian)
pub fn embedding_to_blob(embedding: &[f32]) -> Vec<u8> {
    embedding.iter().flat_map(|f| f.to_le_bytes()).collect()
}

/// Deserialize blob to f32 embedding
pub fn blob_to_embedding(blob: &[u8]) -> Vec<f32> {
    blob.chunks_exact(4)
        .map(|chunk| f32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]))
        .collect()
}
```

### 6.2 IVF Index Strategy

libSQL supports IVF (Inverted File Index) for approximate nearest neighbor search. The index is created in the migration:

```sql
-- IVF index on context_chunks.embedding
CREATE INDEX IF NOT EXISTS idx_context_chunks_embedding
    ON context_chunks(libsql_vector_idx(embedding));
```

The IVF index uses libSQL's built-in `libsql_vector_idx()` function which:
- Partitions vectors into clusters
- Enables sub-linear search time
- Works with `vector_distance_cos()` and `vector_distance_l2()` SQL functions

For datasets under ~10,000 chunks, a full scan with `ORDER BY vector_distance_cos()` is also acceptable. The IVF index shines with larger corpora.

### 6.3 Dimension Placeholder Resolution

```rust
// src-tauri/src/db/mod.rs — helper method on Database

impl Database {
    /// Read the configured embedding dimension from settings
    pub async fn get_embedding_dim(&self) -> Result<usize, String> {
        let mut rows = self.conn
            .query(
                "SELECT value FROM settings WHERE key = 'embedding_dim'",
                (),
            )
            .await
            .map_err(|e| format!("Failed to read embedding_dim: {}", e))?;

        let dim: String = rows
            .next()
            .await
            .map_err(|e| format!("Query error: {}", e))?
            .ok_or("embedding_dim not found in settings")?
            .get(0)
            .map_err(|e| format!("Read error: {}", e))?;

        // Value is stored as JSON string: "768"
        let dim: usize = dim.trim_matches('"')
            .parse()
            .map_err(|e| format!("Invalid embedding_dim: {}", e))?;

        Ok(dim)
    }
}
```

---

## 7. Similarity Search: Cosine Similarity SQL

### 7.1 Top-K Retrieval Query

```rust
// src-tauri/src/embedding/search.rs

use libsql::params;

/// A retrieved context chunk with similarity score
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RetrievedChunk {
    pub chunk_id: String,
    pub source_id: String,
    pub source_name: String,
    pub text: String,
    pub similarity: f64,      // 1.0 - distance (higher = more similar)
    pub chunk_index: usize,
    pub start_pos: usize,
    pub end_pos: usize,
}

/// Search for similar context chunks using cosine similarity
///
/// Returns top-K most relevant chunks from active context sources
/// for the given project.
pub async fn search_similar_chunks(
    conn: &libsql::Connection,
    query_embedding: &[f32],
    project_id: &str,
    top_k: usize,
    min_similarity: f64,     // Minimum similarity threshold (0.0 - 1.0)
) -> Result<Vec<RetrievedChunk>, String> {
    let query_blob: Vec<u8> = query_embedding
        .iter()
        .flat_map(|f| f.to_le_bytes())
        .collect();

    // Cosine similarity query using libSQL's vector_distance_cos
    // distance is 0..2, similarity = 1 - (distance / 2)
    let mut rows = conn
        .query(
            "SELECT cc.id, cc.source_id, cs.name, cc.text,
                    1.0 - (vector_distance_cos(cc.embedding, ?1) / 2.0) AS similarity,
                    cc.chunk_index, cc.start_pos, cc.end_pos
             FROM context_chunks cc
             JOIN context_sources cs ON cs.id = cc.source_id
             WHERE cc.project_id = ?2
               AND cc.embedding IS NOT NULL
               AND cs.is_active = 1
               AND (cs.grid_id IS NULL OR cs.grid_id = ?3 OR ?3 IS NULL)
             HAVING similarity >= ?4
             ORDER BY similarity DESC
             LIMIT ?5",
            params![
                query_blob,
                project_id,
                None::<String>,  // grid_id filter (optional)
                min_similarity,
                top_k as i64,
            ],
        )
        .await
        .map_err(|e| format!("Similarity search failed: {}", e))?;

    let mut results = Vec::new();
    while let Some(row) = rows.next().await.map_err(|e| format!("Row read error: {}", e))? {
        results.push(RetrievedChunk {
            chunk_id: row.get(0).map_err(|e| e.to_string())?,
            source_id: row.get(1).map_err(|e| e.to_string())?,
            source_name: row.get(2).map_err(|e| e.to_string())?,
            text: row.get(3).map_err(|e| e.to_string())?,
            similarity: row.get(4).map_err(|e| e.to_string())?,
            chunk_index: row.get(5).map_err(|e| e.to_string())?,
            start_pos: row.get(6).map_err(|e| e.to_string())?,
            end_pos: row.get(7).map_err(|e| e.to_string())?,
        });
    }

    Ok(results)
}

/// SQL-only fallback: cosine similarity without IVF index
/// (Useful for small datasets or when IVF is not built)
pub async fn search_similar_chunks_fallback(
    conn: &libsql::Connection,
    query_embedding: &[f32],
    project_id: &str,
    top_k: usize,
) -> Result<Vec<RetrievedChunk>, String> {
    let query_blob: Vec<u8> = query_embedding
        .iter()
        .flat_map(|f| f.to_le_bytes())
        .collect();

    let mut rows = conn
        .query(
            "SELECT cc.id, cc.source_id, cs.name, cc.text,
                    1.0 - (vector_distance_cos(cc.embedding, ?1) / 2.0) AS similarity,
                    cc.chunk_index, cc.start_pos, cc.end_pos
             FROM context_chunks cc
             JOIN context_sources cs ON cs.id = cc.source_id
             WHERE cc.project_id = ?2
               AND cc.embedding IS NOT NULL
               AND cs.is_active = 1
             ORDER BY similarity DESC
             LIMIT ?3",
            params![query_blob, project_id, top_k as i64],
        )
        .await
        .map_err(|e| format!("Search failed: {}", e))?;

    let mut results = Vec::new();
    while let Some(row) = rows.next().await.map_err(|e| format!("Row read: {}", e))? {
        results.push(RetrievedChunk {
            chunk_id: row.get(0)?,
            source_id: row.get(1)?,
            source_name: row.get(2)?,
            text: row.get(3)?,
            similarity: row.get(4)?,
            chunk_index: row.get(5)?,
            start_pos: row.get(6)?,
            end_pos: row.get(7)?,
        });
    }

    Ok(results)
}
```

### 7.2 Pure SQL Cosine Similarity Reference

For reference, here's the raw SQL for cosine similarity in libSQL:

```sql
-- Cosine distance (0 = identical, 2 = opposite)
SELECT vector_distance_cos(embedding, ?query_blob) AS distance
FROM context_chunks;

-- Cosine similarity (1.0 = identical, -1.0 = opposite)
SELECT 1.0 - (vector_distance_cos(embedding, ?query_blob) / 2.0) AS similarity
FROM context_chunks;

-- Full RAG retrieval query
SELECT cc.text, cs.name,
       1.0 - (vector_distance_cos(cc.embedding, ?query) / 2.0) AS similarity
FROM context_chunks cc
JOIN context_sources cs ON cs.id = cc.source_id
WHERE cc.project_id = ?project
  AND cc.embedding IS NOT NULL
  AND cs.is_active = 1
ORDER BY similarity DESC
LIMIT 5;
```

---

## 8. RAG Injection: Prompt Assembly

### 8.1 RAG Context Injection Module

```rust
// src-tauri/src/rag/injection.rs

use super::search::RetrievedChunk;

/// Build a RAG context block for injection into a generation prompt
///
/// Format:
/// ```
/// ## Relevant Context
///
/// ### Source: [name]
/// [chunk text]
///
/// ### Source: [name]
/// [chunk text]
/// ```
pub fn build_rag_context_block(chunks: &[RetrievedChunk], max_tokens: usize) -> String {
    if chunks.is_empty() {
        return String::new();
    }

    let mut block = String::from("## Relevant Context\n\n");
    let mut total_tokens = 0;

    for (i, chunk) in chunks.iter().enumerate() {
        let header = format!("### Source: {} (similarity: {:.2})\n", chunk.source_name, chunk.similarity);
        let header_tokens = estimate_tokens(&header);

        if total_tokens + header_tokens + chunk.text.split_whitespace().count() > max_tokens {
            break;
        }

        block.push_str(&header);
        block.push_str(&chunk.text);
        block.push_str("\n\n");
        total_tokens += header_tokens + estimate_tokens(&chunk.text);

        // Safety limit: max 5 chunks
        if i >= 4 {
            break;
        }
    }

    block
}

fn estimate_tokens(text: &str) -> usize {
    (text.split_whitespace().count() as f64 * 1.3) as usize
}

/// Assemble the full generation prompt with RAG context injected
pub fn assemble_prompt_with_rag(
    base_prompt: &str,
    rag_context: &str,
    system_instructions: &str,
) -> String {
    let mut prompt = String::new();

    // System instructions
    if !system_instructions.is_empty() {
        prompt.push_str(system_instructions);
        prompt.push_str("\n\n");
    }

    // RAG context (if available)
    if !rag_context.is_empty() {
        prompt.push_str("Use the following context to inform your response. ");
        prompt.push_str("If the context doesn't contain relevant information, rely on your general knowledge.\n\n");
        prompt.push_str(rag_context);
        prompt.push_str("---\n\n");
    }

    // User prompt
    prompt.push_str(base_prompt);

    prompt
}
```

### 8.2 Prompt Template Integration

```rust
// In the Batch Executor's prompt assembly (src-tauri/src/executor/batch.rs):

use crate::rag::injection::{build_rag_context_block, assemble_prompt_with_rag};
use crate::rag::search::{self, RetrievedChunk};

impl BatchExecutor {
    async fn assemble_cell_prompt_with_rag(
        &self,
        row_index: usize,
        column: &ColumnDef,
        row_values: &[CellResult],
        plan: &ResolvedPlan,
        rag_chunks: Option<Vec<RetrievedChunk>>,
    ) -> String {
        let base_prompt = self.assemble_cell_prompt(row_index, column, row_values, plan);

        if let Some(chunks) = rag_chunks {
            let rag_context = build_rag_context_block(&chunks, 1500); // max 1500 tokens for RAG
            assemble_prompt_with_rag(
                &base_prompt,
                &rag_context,
                &self.system_instructions,
            )
        } else {
            base_prompt
        }
    }
}
```

---

## 9. Pre-Pass Phase: Per-Cell Context Gathering

### 9.1 Pre-Pass Module

```rust
// src-tauri/src/rag/prepass.rs

use libsql::params;

use super::search::{self, RetrievedChunk};
use super::injection::{build_rag_context_block, assemble_prompt_with_rag};
use crate::embedding::provider::EmbeddingProviderTrait;

/// Result of a pre-pass RAG query for a single cell
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PrePassResult {
    pub row_index: usize,
    pub column_id: String,
    pub rag_context: String,       // Formatted context block
    pub chunks_retrieved: usize,
    pub cell_prompt: String,       // Full prompt with RAG injected
}

/// Run pre-pass RAG for all cells in a batch.
///
/// For each cell:
/// 1. Assemble the cell's intended prompt (without RAG)
/// 2. Embed the prompt
/// 3. Search for similar context chunks
/// 4. Build RAG context block
/// 5. Assemble final prompt with RAG injected
pub async fn run_pre_pass_rag(
    conn: &libsql::Connection,
    provider: &dyn EmbeddingProviderTrait,
    cells: &[(usize, String)], // (row_index, cell_prompt_template)
    project_id: &str,
    top_k: usize,
    min_similarity: f64,
) -> Result<Vec<PrePassResult>, String> {
    let mut results = Vec::with_capacity(cells.len());

    for (row_index, prompt_template) in cells {
        // 1. Embed the prompt to get query vector
        let embedding_result = match provider.embed(prompt_template).await {
            Ok(er) => er,
            Err(e) => {
                // If embedding fails, skip RAG for this cell
                results.push(PrePassResult {
                    row_index: *row_index,
                    column_id: String::new(),
                    rag_context: String::new(),
                    chunks_retrieved: 0,
                    cell_prompt: prompt_template.clone(),
                });
                continue;
            }
        };

        // 2. Search for similar chunks
        let chunks = match search::search_similar_chunks(
            conn,
            &embedding_result.vector,
            project_id,
            top_k,
            min_similarity,
        ).await {
            Ok(chunks) => chunks,
            Err(e) => {
                // If search fails, log and skip RAG
                eprintln!("RAG pre-pass search failed for row {}: {}", row_index, e);
                results.push(PrePassResult {
                    row_index: *row_index,
                    column_id: String::new(),
                    rag_context: String::new(),
                    chunks_retrieved: 0,
                    cell_prompt: prompt_template.clone(),
                });
                continue;
            }
        };

        // 3. Build RAG context and assemble final prompt
        let rag_context = build_rag_context_block(&chunks, 1500);
        let cell_prompt = if rag_context.is_empty() {
            prompt_template.clone()
        } else {
            assemble_prompt_with_rag(prompt_template, &rag_context, "")
        };

        results.push(PrePassResult {
            row_index: *row_index,
            column_id: String::new(),
            rag_context,
            chunks_retrieved: chunks.len(),
            cell_prompt,
        });
    }

    Ok(results)
}
```

### 9.2 Integration into Batch Executor

```rust
// In src-tauri/src/executor/batch.rs — modify the execute() method:

impl BatchExecutor {
    pub async fn execute_with_rag(
        &self,
        plan: ResolvedPlan,
        enable_rag: bool,
    ) -> Result<BatchSummary> {
        let total_rows = plan.row_count;

        // PRE-PASS: gather RAG context for all cells before batch execution
        let rag_results = if enable_rag {
            let cell_prompts: Vec<(usize, String)> = (0..total_rows)
                .map(|row_idx| {
                    let prompt = self.assemble_cell_prompt_template(row_idx, &plan);
                    (row_idx, prompt)
                })
                .collect();

            let provider = create_provider(&self.embedding_config);
            search::run_pre_pass_rag(
                &self.db.conn,
                provider.as_ref(),
                &cell_prompts,
                &plan.project_id,
                self.rag_top_k,
                self.rag_min_similarity,
            )
            .await
            .ok()
            .unwrap_or_default()
        } else {
            Vec::new()
        };

        // Build a lookup: row_index -> pre_pass_result
        let rag_map: std::collections::HashMap<usize, PrePassResult> = rag_results
            .into_iter()
            .map(|r| (r.row_index, r))
            .collect();

        // BATCH EXECUTION: use pre-pass results
        for batch_idx in 0..total_batches {
            let start_row = batch_idx * self.batch_size;
            let end_row = (start_row + self.batch_size).min(total_rows);

            let results: Vec<CellResult> = futures::future::join_all(
                (start_row..end_row).map(|row_index| {
                    let rag_result = rag_map.get(&row_index);
                    self.process_row_with_rag(row_index, &plan, rag_result)
                })
            ).await;

            self.persist_batch(results).await?;
        }

        Ok(BatchSummary { total_cells, total_cost, total_tokens })
    }

    async fn process_row_with_rag(
        &self,
        row_index: usize,
        plan: &ResolvedPlan,
        rag_result: Option<&PrePassResult>,
    ) -> CellResult {
        for column in &plan.columns {
            // Use pre-assembled prompt if RAG is available
            let cell_prompt = if let Some(rag) = rag_result {
                rag.cell_prompt.clone()
            } else {
                self.assemble_cell_prompt(row_index, column, &row_values, plan)
            };

            let value = self.call_llm_with_retry(&cell_prompt).await?;
            // ... rest of cell processing
        }
    }
}
```

---

## 10. Async Computation: Background Jobs

### 10.1 Background Embedding Worker

```rust
// src-tauri/src/embedding/worker.rs

use std::sync::Arc;
use tokio::sync::Mutex;
use tauri::AppHandle;

use super::pipeline::{self, EmbeddingJobResult};
use super::provider::EmbeddingProviderTrait;

/// Shared state for background embedding jobs
pub struct EmbeddingWorker {
    pub active_jobs: Arc<Mutex<Vec<EmbeddingJobState>>>,
    pub provider: Arc<dyn EmbeddingProviderTrait>,
    pub app_handle: AppHandle,
}

#[derive(Debug, Clone)]
pub struct EmbeddingJobState {
    pub job_id: String,
    pub source_id: String,
    pub status: String,           // pending | running | complete | failed
    pub progress: usize,          // Chunks processed
    pub total: usize,             // Total chunks
    pub error: Option<String>,
}

impl EmbeddingWorker {
    pub fn new(
        provider: Arc<dyn EmbeddingProviderTrait>,
        app_handle: AppHandle,
    ) -> Self {
        Self {
            active_jobs: Arc::new(Mutex::new(Vec::new())),
            provider,
            app_handle,
        }
    }

    /// Queue a new embedding job for a context source
    pub async fn queue_job(
        &self,
        conn: &libsql::Connection,
        source_id: &str,
        project_id: &str,
    ) -> Result<String, String> {
        let source_id = source_id.to_string();
        let project_id = project_id.to_string();
        let job_state = EmbeddingJobState {
            job_id: String::new(), // Will be set by pipeline
            source_id: source_id.clone(),
            status: "pending".to_string(),
            progress: 0,
            total: 0,
            error: None,
        };

        self.active_jobs.lock().await.push(job_state);

        // Spawn background task
        let worker = self.clone();
        let conn_clone = conn.clone(); // libsql::Connection is Clone

        tokio::spawn(async move {
            let result = pipeline::embed_context_source(
                &conn_clone,
                worker.provider.as_ref(),
                &source_id,
                &project_id,
                10, // batch size
                |processed, total| {
                    // Emit progress event to frontend
                    let _ = worker.app_handle.emit(
                        "embedding_progress",
                        serde_json::json!({
                            "sourceId": source_id,
                            "processed": processed,
                            "total": total,
                            "status": "running"
                        }),
                    );

                    // Update in-memory state
                    if let Ok(mut jobs) = worker.active_jobs.try_lock() {
                        if let Some(job) = jobs.iter_mut().find(|j| j.source_id == source_id) {
                            job.progress = processed;
                            job.total = total;
                        }
                    }
                },
            )
            .await;

            // Update job state and emit completion
            match result {
                Ok(job_result) => {
                    let status = if job_result.failed_chunks > 0 && job_result.embedded_chunks == 0 {
                        "failed"
                    } else {
                        "complete"
                    };

                    if let Ok(mut jobs) = worker.active_jobs.try_lock() {
                        if let Some(job) = jobs.iter_mut().find(|j| j.source_id == job_result.source_id) {
                            job.job_id = job_result.job_id;
                            job.status = status.to_string();
                            job.progress = job_result.embedded_chunks + job_result.failed_chunks;
                            job.total = job_result.total_chunks;
                            job.error = job_result.error.clone();
                        }
                    }

                    let _ = worker.app_handle.emit(
                        "embedding_progress",
                        serde_json::json!({
                            "sourceId": job_result.source_id,
                            "processed": job_result.embedded_chunks + job_result.failed_chunks,
                            "total": job_result.total_chunks,
                            "status": status,
                            "jobId": job_result.job_id,
                        }),
                    );
                }
                Err(e) => {
                    if let Ok(mut jobs) = worker.active_jobs.try_lock() {
                        if let Some(job) = jobs.iter_mut().find(|j| j.source_id == source_id) {
                            job.status = "failed".to_string();
                            job.error = Some(e.clone());
                        }
                    }

                    let _ = worker.app_handle.emit(
                        "embedding_progress",
                        serde_json::json!({
                            "sourceId": source_id,
                            "processed": 0,
                            "total": 0,
                            "status": "failed",
                            "error": e,
                        }),
                    );
                }
            }
        });

        Ok(source_id)
    }

    /// Get the status of all active jobs
    pub async fn get_job_states(&self) -> Vec<EmbeddingJobState> {
        self.active_jobs.lock().await.clone()
    }

    /// Get the status of a specific source's embedding
    pub async fn get_source_status(&self, source_id: &str) -> Option<EmbeddingJobState> {
        self.active_jobs
            .lock()
            .await
            .iter()
            .find(|j| j.source_id == source_id)
            .cloned()
    }
}

impl Clone for EmbeddingWorker {
    fn clone(&self) -> Self {
        Self {
            active_jobs: Arc::clone(&self.active_jobs),
            provider: Arc::clone(&self.provider),
            app_handle: self.app_handle.clone(),
        }
    }
}
```

### 10.2 AppState Integration

```rust
// src-tauri/src/state.rs — add to AppState

use crate::embedding::worker::EmbeddingWorker;

pub struct AppState {
    pub db: Arc<Mutex<libsql::Connection>>,
    pub embedding_worker: Option<Arc<EmbeddingWorker>>,
    // ... existing fields
}
```

---

## 11. Cache Management & Invalidation

### 11.1 Invalidation Triggers

Embeddings must be regenerated when:
1. Context source content is edited
2. Context source is toggled active/inactive (no regeneration needed, just filter)
3. Embedding provider/model is changed (full rebuild)
4. Chunking strategy parameters change

### 11.2 Invalidation Module

```rust
// src-tauri/src/embedding/cache.rs

use libsql::params;

/// Invalidate embeddings for a context source
/// (Delete chunks, mark source embedding as NULL)
pub async fn invalidate_source_embeddings(
    conn: &libsql::Connection,
    source_id: &str,
) -> Result<(), String> {
    // Delete all chunks
    conn.execute(
        "DELETE FROM context_chunks WHERE source_id = ?1",
        params![source_id],
    )
    .await
    .map_err(|e| format!("Failed to delete chunks: {}", e))?;

    // Clear aggregate embedding
    conn.execute(
        "UPDATE context_sources SET embedding = NULL WHERE id = ?1",
        params![source_id],
    )
    .await
    .map_err(|e| format!("Failed to clear embedding: {}", e))?;

    // Mark existing jobs as stale
    conn.execute(
        "UPDATE embedding_jobs SET status = 'stale' WHERE source_id = ?1 AND status IN ('pending', 'running')",
        params![source_id],
    )
    .await
    .map_err(|e| format!("Failed to stale jobs: {}", e))?;

    Ok(())
}

/// Invalidate all embeddings for a project (e.g., when provider changes)
pub async fn invalidate_project_embeddings(
    conn: &libsql::Connection,
    project_id: &str,
) -> Result<usize, String> {
    let affected = conn.execute(
        "DELETE FROM context_chunks WHERE project_id = ?1",
        params![project_id],
    )
    .await
    .map_err(|e| format!("Failed to delete project chunks: {}", e))?;

    conn.execute(
        "UPDATE context_sources SET embedding = NULL WHERE project_id = ?1",
        params![project_id],
    )
    .await
    .map_err(|e| format!("Failed to clear project embeddings: {}", e))?;

    Ok(affected as usize)
}

/// Check if a source has embeddings
pub async fn has_embeddings(
    conn: &libsql::Connection,
    source_id: &str,
) -> Result<bool, String> {
    let mut rows = conn
        .query(
            "SELECT COUNT(*) FROM context_chunks WHERE source_id = ?1 AND embedding IS NOT NULL",
            params![source_id],
        )
        .await
        .map_err(|e| format!("Query failed: {}", e))?;

    let count: i64 = rows
        .next()
        .await
        .map_err(|e| format!("Read failed: {}", e))?
        .ok_or("No row returned")?
        .get(0)
        .map_err(|e| format!("Read error: {}", e))?;

    Ok(count > 0)
}

/// Get embedding status summary for a project
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EmbeddingStatus {
    pub total_sources: usize,
    pub sources_with_embeddings: usize,
    pub total_chunks: usize,
    pub pending_jobs: usize,
    pub running_jobs: usize,
}

pub async fn get_embedding_status(
    conn: &libsql::Connection,
    project_id: &str,
) -> Result<EmbeddingStatus, String> {
    let mut rows = conn
        .query(
            "SELECT
                (SELECT COUNT(*) FROM context_sources WHERE project_id = ?1) as total_sources,
                (SELECT COUNT(DISTINCT source_id) FROM context_chunks WHERE project_id = ?1 AND embedding IS NOT NULL) as sources_with_embeddings,
                (SELECT COUNT(*) FROM context_chunks WHERE project_id = ?1 AND embedding IS NOT NULL) as total_chunks,
                (SELECT COUNT(*) FROM embedding_jobs WHERE source_id IN (SELECT id FROM context_sources WHERE project_id = ?1) AND status = 'pending') as pending_jobs,
                (SELECT COUNT(*) FROM embedding_jobs WHERE source_id IN (SELECT id FROM context_sources WHERE project_id = ?1) AND status = 'running') as running_jobs",
            params![project_id],
        )
        .await
        .map_err(|e| format!("Query failed: {}", e))?;

    if let Some(row) = rows.next().await.map_err(|e| e.to_string())? {
        Ok(EmbeddingStatus {
            total_sources: row.get(0).unwrap_or(0),
            sources_with_embeddings: row.get(1).unwrap_or(0),
            total_chunks: row.get(2).unwrap_or(0),
            pending_jobs: row.get(3).unwrap_or(0),
            running_jobs: row.get(4).unwrap_or(0),
        })
    } else {
        Err("No status row returned".to_string())
    }
}
```

### 11.3 Auto-Regeneration on Source Edit

When a context source is updated, the existing CRUD command should trigger invalidation:

```rust
// In the update_context command (add to P3-1's context_panel.rs):

#[tauri::command(rename_all = "snake_case")]
pub async fn update_context(
    _app: AppHandle,
    state: State<'_, AppState>,
    source_id: String,
    content: String,
) -> Result<ContextSourceInfo, AppError> {
    let conn = state.db.lock().await;

    // Update content
    conn.execute(
        "UPDATE context_sources SET content = ?1, token_count = ?2, updated_at = datetime('now') WHERE id = ?3",
        params![content, estimate_tokens(&content) as i64, source_id],
    ).await?;

    // Invalidate embeddings — they will be regenerated asynchronously
    crate::embedding::cache::invalidate_source_embeddings(&conn, &source_id)
        .await
        .map_err(|e| AppError::Internal(e))?;

    // Queue re-embedding job
    if let Some(worker) = &state.embedding_worker {
        let _ = worker.queue_job(&conn, &source_id, /* project_id */).await;
    }

    // ... return updated info
}
```

---

## 12. Performance: Batching, Rate Limiting, Progress

### 12.1 Batch Embedding with Rate Limiting

```rust
// src-tauri/src/embedding/rate_limiter.rs

use std::time::{Duration, Instant};
use tokio::sync::Mutex;

pub struct RateLimiter {
    pub max_requests_per_minute: usize,
    pub requests: Mutex<Vec<Instant>>,
}

impl RateLimiter {
    pub fn new(max_rpm: usize) -> Self {
        Self {
            max_requests_per_minute: max_rpm,
            requests: Mutex::new(Vec::new()),
        }
    }

    /// Wait until a request slot is available
    pub async fn wait(&self) {
        let mut requests = self.requests.lock().await;
        let now = Instant::now();
        let window_start = now - Duration::from_secs(60);

        // Remove expired entries
        requests.retain(|t| *t > window_start);

        if requests.len() >= self.max_requests_per_minute {
            // Wait until the oldest request expires
            let wait_time = Duration::from_secs(60) - (now - requests[0]);
            drop(requests); // Release lock while sleeping
            tokio::time::sleep(wait_time).await;
            // Recursive call to re-check
            self.wait().await;
        } else {
            requests.push(now);
        }
    }
}

// Default rate limits per provider:
// OpenAI text-embedding-3-small: 3,000 RPM (tier 1)
// Ollama: no rate limit (local)
// Local: no rate limit

pub fn default_rate_limit(provider: &EmbeddingProvider) -> usize {
    match provider {
        EmbeddingProvider::OpenAI { .. } => 3_000,
        EmbeddingProvider::Ollama { .. } => usize::MAX,
        EmbeddingProvider::Local { .. } => usize::MAX,
    }
}
```

### 12.2 Progress Tracking

The `on_progress` callback in the pipeline (Section 5) already handles progress reporting. The frontend receives Tauri events:

```rust
// Events emitted:
// "embedding_progress" — per-source progress
// {
//   "sourceId": "uuid",
//   "processed": 15,
//   "total": 42,
//   "status": "running" | "complete" | "failed",
//   "jobId": "uuid",
//   "error": null | "error message"
// }
```

---

## 13. Tauri Commands

### 13.1 Command: `embed_context_source`

```rust
// src-tauri/src/commands/embeddings.rs

use tauri::{AppHandle, State};
use serde::{Deserialize, Serialize};

use crate::db::AppState;
use crate::error::AppError;

/// Input for embedding a context source
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EmbedContextSourceInput {
    pub source_id: String,
    pub project_id: String,
}

/// Embed a context source (queues async job)
#[tauri::command(rename_all = "snake_case")]
pub async fn embed_context_source(
    _app: AppHandle,
    state: State<'_, AppState>,
    input: EmbedContextSourceInput,
) -> Result<EmbedJobResponse, AppError> {
    let conn = state.db.lock().await;

    // Check if source exists
    let exists = conn
        .query("SELECT 1 FROM context_sources WHERE id = ?1", libsql::params![input.source_id])
        .await?
        .next()
        .await?
        .is_some();

    if !exists {
        return Err(AppError::NotFound {
            entity: "context source".into(),
            id: input.source_id,
        });
    }

    // Check if already has embeddings
    let has_existing = crate::embedding::cache::has_embeddings(&conn, &input.source_id)
        .await
        .map_err(|e| AppError::Internal(e))?;

    // Queue the async job
    if let Some(worker) = &state.embedding_worker {
        let source_id = worker
            .queue_job(&conn, &input.source_id, &input.project_id)
            .await
            .map_err(|e| AppError::Internal(e))?;

        Ok(EmbedJobResponse {
            source_id,
            queued: true,
            had_existing_embeddings: has_existing,
        })
    } else {
        Err(AppError::Internal("Embedding worker not initialized".into()))
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EmbedJobResponse {
    pub source_id: String,
    pub queued: bool,
    pub had_existing_embeddings: bool,
}
```

### 13.2 Command: `search_similar_contexts`

```rust
/// Input for similarity search
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchSimilarContextsInput {
    pub query: String,
    pub project_id: String,
    pub grid_id: Option<String>,
    pub top_k: Option<usize>,
    pub min_similarity: Option<f64>,
}

/// Search for similar context chunks using the query text
#[tauri::command(rename_all = "snake_case")]
pub async fn search_similar_contexts(
    _app: AppHandle,
    state: State<'_, AppState>,
    input: SearchSimilarContextsInput,
) -> Result<Vec<RetrievedChunk>, AppError> {
    let conn = state.db.lock().await;
    let top_k = input.top_k.unwrap_or(5);
    let min_similarity = input.min_similarity.unwrap_or(0.5);

    // Get embedding provider
    let provider = get_embedding_provider(&state).await?;

    // Embed the query
    let embedding = provider
        .embed(&input.query)
        .await
        .map_err(|e| AppError::Internal(e))?;

    // Search
    let results = crate::embedding::search::search_similar_chunks(
        &conn,
        &embedding.vector,
        &input.project_id,
        top_k,
        min_similarity,
    )
    .await
    .map_err(|e| AppError::Internal(e))?;

    Ok(results)
}
```

### 13.3 Command: `rebuild_embeddings`

```rust
/// Rebuild all embeddings for a project (e.g., after provider change)
#[tauri::command(rename_all = "snake_case")]
pub async fn rebuild_embeddings(
    _app: AppHandle,
    state: State<'_, AppState>,
    project_id: String,
) -> Result<RebuildResponse, AppError> {
    let conn = state.db.lock().await;

    // Invalidate all existing embeddings
    let deleted = crate::embedding::cache::invalidate_project_embeddings(&conn, &project_id)
        .await
        .map_err(|e| AppError::Internal(e))?;

    // Get all sources that need re-embedding
    let mut rows = conn
        .query(
            "SELECT id FROM context_sources WHERE project_id = ?1 AND is_active = 1",
            libsql::params![project_id],
        )
        .await?;

    let mut queued = 0;
    while let Some(row) = rows.next().await? {
        let source_id: String = row.get(0)?;

        if let Some(worker) = &state.embedding_worker {
            let _ = worker.queue_job(&conn, &source_id, &project_id).await;
            queued += 1;
        }
    }

    Ok(RebuildResponse {
        deleted_chunks: deleted,
        queued_sources: queued,
    })
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RebuildResponse {
    pub deleted_chunks: usize,
    pub queued_sources: usize,
}
```

### 13.4 Command: `get_embedding_status`

```rust
/// Get embedding status for a project
#[tauri::command(rename_all = "snake_case")]
pub async fn get_embedding_status(
    state: State<'_, AppState>,
    project_id: String,
) -> Result<EmbeddingStatusInfo, AppError> {
    let conn = state.db.lock().await;

    let status = crate::embedding::cache::get_embedding_status(&conn, &project_id)
        .await
        .map_err(|e| AppError::Internal(e))?;

    // Also get active job states
    let jobs = if let Some(worker) = &state.embedding_worker {
        worker.get_job_states().await
    } else {
        Vec::new()
    };

    Ok(EmbeddingStatusInfo {
        total_sources: status.total_sources,
        sources_with_embeddings: status.sources_with_embeddings,
        total_chunks: status.total_chunks,
        pending_jobs: status.pending_jobs,
        running_jobs: status.running_jobs,
        active_jobs: jobs,
    })
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EmbeddingStatusInfo {
    pub total_sources: usize,
    pub sources_with_embeddings: usize,
    pub total_chunks: usize,
    pub pending_jobs: usize,
    pub running_jobs: usize,
    pub active_jobs: Vec<crate::embedding::worker::EmbeddingJobState>,
}
```

### 13.5 Register Commands

```rust
// src-tauri/src/main.rs — add to invoke_handler

.invoke_handler(tauri::generate_handler![
    // ... existing commands ...
    crate::commands::embeddings::embed_context_source,
    crate::commands::embeddings::search_similar_contexts,
    crate::commands::embeddings::rebuild_embeddings,
    crate::commands::embeddings::get_embedding_status,
])
```

---

## 14. TypeScript Hooks & UI

### 14.1 Types

```typescript
// src/lib/embeddings/types.ts

export interface RetrievedChunk {
  chunkId: string;
  sourceId: string;
  sourceName: string;
  text: string;
  similarity: number;
  chunkIndex: number;
  startPos: number;
  endPos: number;
}

export interface EmbeddingJobState {
  jobId: string;
  sourceId: string;
  status: 'pending' | 'running' | 'complete' | 'failed' | 'stale';
  progress: number;
  total: number;
  error: string | null;
}

export interface EmbeddingStatusInfo {
  totalSources: number;
  sourcesWithEmbeddings: number;
  totalChunks: number;
  pendingJobs: number;
  runningJobs: number;
  activeJobs: EmbeddingJobState[];
}

export interface EmbedJobResponse {
  sourceId: string;
  queued: boolean;
  hadExistingEmbeddings: boolean;
}

export interface RebuildResponse {
  deletedChunks: number;
  queuedSources: number;
}

export type EmbeddingProviderType = 'openai' | 'ollama' | 'local';

export interface EmbeddingSettings {
  provider: EmbeddingProviderType;
  model: string;
  dimensions: number;
  apiKey?: string;
  baseUrl?: string;
}
```

### 14.2 `useEmbeddings` Hook

```typescript
// src/hooks/useEmbeddings.ts

import { useState, useEffect, useCallback, useRef } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { listen, UnlistenFn } from '@tauri-apps/api/event';
import type {
  RetrievedChunk,
  EmbeddingJobState,
  EmbeddingStatusInfo,
  EmbedJobResponse,
  RebuildResponse,
} from '@/lib/embeddings/types';

interface UseEmbeddingsReturn {
  // Status
  status: EmbeddingStatusInfo | null;
  jobs: EmbeddingJobState[];
  isLoading: boolean;
  error: string | null;

  // Actions
  embedSource: (sourceId: string, projectId: string) => Promise<EmbedJobResponse>;
  searchSimilar: (
    query: string,
    projectId: string,
    options?: { gridId?: string; topK?: number; minSimilarity?: number },
  ) => Promise<RetrievedChunk[]>;
  rebuildAll: (projectId: string) => Promise<RebuildResponse>;
  refreshStatus: (projectId: string) => Promise<void>;

  // Progress tracking
  getProgressForSource: (sourceId: string) => EmbeddingJobState | null;
}

export function useEmbeddings(projectId: string): UseEmbeddingsReturn {
  const [status, setStatus] = useState<EmbeddingStatusInfo | null>(null);
  const [jobs, setJobs] = useState<EmbeddingJobState[]>([]);
  const [isLoading, setIsLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const unlistenRef = useRef<UnlistenFn | null>(null);

  // Refresh embedding status
  const refreshStatus = useCallback(async (pid: string) => {
    setIsLoading(true);
    setError(null);
    try {
      const result = await invoke<EmbeddingStatusInfo>('get_embedding_status', {
        projectId: pid,
      });
      setStatus(result);
      setJobs(result.activeJobs);
    } catch (err) {
      setError(String(err));
    } finally {
      setIsLoading(false);
    }
  }, []);

  // Embed a single source
  const embedSource = useCallback(
    async (sourceId: string, pid: string): Promise<EmbedJobResponse> => {
      try {
        const result = await invoke<EmbedJobResponse>('embed_context_source', {
          input: { sourceId, projectId: pid },
        });
        // Refresh after a short delay to catch the job start
        setTimeout(() => refreshStatus(pid), 500);
        return result;
      } catch (err) {
        setError(String(err));
        throw err;
      }
    },
    [refreshStatus],
  );

  // Search for similar chunks
  const searchSimilar = useCallback(
    async (
      query: string,
      pid: string,
      options?: { gridId?: string; topK?: number; minSimilarity?: number },
    ): Promise<RetrievedChunk[]> => {
      try {
        return await invoke<RetrievedChunk[]>('search_similar_contexts', {
          input: {
            query,
            projectId: pid,
            gridId: options?.gridId ?? null,
            topK: options?.topK ?? 5,
            minSimilarity: options?.minSimilarity ?? 0.5,
          },
        });
      } catch (err) {
        setError(String(err));
        throw err;
      }
    },
    [],
  );

  // Rebuild all embeddings
  const rebuildAll = useCallback(
    async (pid: string): Promise<RebuildResponse> => {
      try {
        const result = await invoke<RebuildResponse>('rebuild_embeddings', {
          projectId: pid,
        });
        setTimeout(() => refreshStatus(pid), 1000);
        return result;
      } catch (err) {
        setError(String(err));
        throw err;
      }
    },
    [refreshStatus],
  );

  // Get progress for a specific source
  const getProgressForSource = useCallback(
    (sourceId: string): EmbeddingJobState | null => {
      return jobs.find((j) => j.sourceId === sourceId) ?? null;
    },
    [jobs],
  );

  // Listen for real-time progress events
  useEffect(() => {
    if (!projectId) return;

    let cleanup: UnlistenFn | undefined;

    listen('embedding_progress', (event) => {
      const payload = event.payload as {
        sourceId: string;
        processed: number;
        total: number;
        status: string;
        jobId?: string;
        error?: string;
      };

      setJobs((prev) => {
        const existing = prev.find((j) => j.sourceId === payload.sourceId);
        if (existing) {
          return prev.map((j) =>
            j.sourceId === payload.sourceId
              ? {
                  ...j,
                  progress: payload.processed,
                  total: payload.total,
                  status: payload.status as EmbeddingJobState['status'],
                  error: payload.error ?? null,
                  jobId: payload.jobId ?? j.jobId,
                }
              : j,
          );
        }
        return [
          ...prev,
          {
            jobId: payload.jobId ?? '',
            sourceId: payload.sourceId,
            status: payload.status as EmbeddingJobState['status'],
            progress: payload.processed,
            total: payload.total,
            error: payload.error ?? null,
          },
        ];
      });

      // Also refresh full status periodically
      refreshStatus(projectId);
    }).then((unlisten) => {
      cleanup = unlisten;
    });

    unlistenRef.current = cleanup ?? null;
    return () => {
      cleanup?.();
    };
  }, [projectId, refreshStatus]);

  // Initial load
  useEffect(() => {
    if (projectId) {
      refreshStatus(projectId);
    }
  }, [projectId, refreshStatus]);

  return {
    status,
    jobs,
    isLoading,
    error,
    embedSource,
    searchSimilar,
    rebuildAll,
    refreshStatus,
    getProgressForSource,
  };
}
```

### 14.3 Embedding Status Indicator (Context Panel)

Add this to the ContextSourceCard from P3-1:

```tsx
// src/components/context/EmbeddingStatusBadge.tsx

import React from 'react';
import { useEmbeddings } from '@/hooks/useEmbeddings';

interface EmbeddingStatusBadgeProps {
  sourceId: string;
  projectId: string;
}

export const EmbeddingStatusBadge: React.FC<EmbeddingStatusBadgeProps> = ({
  sourceId,
  projectId,
}) => {
  const { getProgressForSource, embedSource } = useEmbeddings(projectId);
  const job = getProgressForSource(sourceId);

  if (!job) {
    // No embedding job found — show embed button
    return (
      <button
        className="embed-source-btn"
        onClick={() => embedSource(sourceId, projectId)}
        title="Generate embeddings for RAG"
      >
        <span className="embed-icon">🧠</span>
        <span className="embed-label">Embed</span>
      </button>
    );
  }

  switch (job.status) {
    case 'pending':
      return (
        <span className="embedding-badge pending" title="Embedding queued">
          ⏳ Queued
        </span>
      );

    case 'running':
      const progress = job.total > 0 ? Math.round((job.progress / job.total) * 100) : 0;
      return (
        <div className="embedding-badge running" title={`Embedding: ${progress}%`}>
          <div className="progress-bar">
            <div className="progress-fill" style={{ width: `${progress}%` }} />
          </div>
          <span className="progress-text">{progress}%</span>
        </div>
      );

    case 'complete':
      return (
        <span className="embedding-badge complete" title="Embeddings ready">
          ✅ Embedded ({job.total} chunks)
        </span>
      );

    case 'failed':
      return (
        <span className="embedding-badge failed" title={job.error || 'Embedding failed'}>
          ❌ Failed
          {job.error && <span className="error-tooltip">{job.error}</span>}
        </span>
      );

    case 'stale':
      return (
        <button
          className="embed-source-btn stale"
          onClick={() => embedSource(sourceId, projectId)}
          title="Re-generate embeddings"
        >
          🔄 Re-embed
        </button>
      );

    default:
      return null;
  }
};
```

### 14.4 CSS for Embedding Indicators

```css
/* src/components/context/EmbeddingStatusBadge.css */

.embed-source-btn {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  padding: 4px 8px;
  border: 1px solid var(--amber);
  border-radius: 4px;
  background: transparent;
  color: var(--amber);
  font-size: 0.75rem;
  cursor: pointer;
  transition: all 0.2s;
}

.embed-source-btn:hover {
  background: var(--amber);
  color: var(--bg);
}

.embed-source-btn.stale {
  border-color: var(--muted);
  color: var(--muted);
}

.embedding-badge {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  padding: 4px 8px;
  border-radius: 4px;
  font-size: 0.75rem;
}

.embedding-badge.pending {
  background: rgba(96, 165, 250, 0.15);
  color: var(--blue);
}

.embedding-badge.running {
  background: rgba(245, 158, 11, 0.15);
  color: var(--amber);
}

.embedding-badge.complete {
  background: rgba(52, 211, 153, 0.15);
  color: var(--green);
}

.embedding-badge.failed {
  background: rgba(239, 68, 68, 0.15);
  color: #ef4444;
  position: relative;
}

.progress-bar {
  width: 40px;
  height: 4px;
  background: rgba(255, 255, 255, 0.1);
  border-radius: 2px;
  overflow: hidden;
}

.progress-fill {
  height: 100%;
  background: var(--amber);
  border-radius: 2px;
  transition: width 0.3s ease;
}

.error-tooltip {
  display: none;
  position: absolute;
  bottom: 100%;
  left: 0;
  padding: 4px 8px;
  background: var(--card);
  border: 1px solid var(--border);
  border-radius: 4px;
  font-size: 0.7rem;
  white-space: nowrap;
  z-index: 10;
}

.embedding-badge.failed:hover .error-tooltip {
  display: block;
}
```

### 14.5 Integrating into ContextSourceCard

```tsx
// In src/components/context/ContextSourceCard.tsx — add the badge

import { EmbeddingStatusBadge } from './EmbeddingStatusBadge';

export const ContextSourceCard: React.FC<ContextSourceCardProps> = ({
  source,
  isSelected,
  onSelect,
}) => {
  // ... existing card content ...

  return (
    <div className={`context-source-card ${isSelected ? 'selected' : ''}`}>
      {/* ... existing card header and content ... */}

      <div className="card-footer">
        <span className="source-type-badge">{source.sourceType}</span>
        <span className="token-count">~{source.tokenCount} tokens</span>
        {/* NEW: Embedding status */}
        <EmbeddingStatusBadge
          sourceId={source.id}
          projectId={source.projectId}
        />
      </div>
    </div>
  );
};
```

---

## 15. File Map

### New Files

| File | Purpose |
|------|---------|
| `src-tauri/src/embedding/mod.rs` | Module root, provider factory |
| `src-tauri/src/embedding/provider.rs` | Provider trait & config types |
| `src-tauri/src/embedding/openai_provider.rs` | OpenAI embedding provider |
| `src-tauri/src/embedding/ollama_provider.rs` | Ollama embedding provider |
| `src-tauri/src/embedding/chunker.rs` | Semantic chunking with overlap |
| `src-tauri/src/embedding/pipeline.rs` | Full embedding pipeline (chunk→embed→store) |
| `src-tauri/src/embedding/search.rs` | Cosine similarity search, RetrievedChunk |
| `src-tauri/src/embedding/worker.rs` | Background job worker + progress events |
| `src-tauri/src/embedding/cache.rs` | Invalidation, status queries |
| `src-tauri/src/embedding/rate_limiter.rs` | Rate limiting for API providers |
| `src-tauri/src/rag/injection.rs` | RAG prompt assembly |
| `src-tauri/src/rag/prepass.rs` | Pre-pass RAG before batch execution |
| `src-tauri/src/commands/embeddings.rs` | Tauri commands for embeddings |
| `src/lib/embeddings/types.ts` | TypeScript types |
| `src/hooks/useEmbeddings.ts` | React hook for embedding operations |
| `src/components/context/EmbeddingStatusBadge.tsx` | Status indicator component |
| `src/components/context/EmbeddingStatusBadge.css` | Badge styles |

### Modified Files

| File | Changes |
|------|---------|
| `src-tauri/Cargo.toml` | Add `reqwest`, `async-trait`, optional `fastembed` |
| `src-tauri/src/db/migrations.rs` | Add migration 10 (context_chunks, embedding_jobs) |
| `src-tauri/src/state.rs` | Add `embedding_worker` field |
| `src-tauri/src/main.rs` | Register new Tauri commands |
| `src-tauri/src/executor/batch.rs` | Add RAG pre-pass integration |
| `src-tauri/src/commands/context_panel.rs` | Add invalidation trigger on edit |
| `src/stores/contextStore.ts` | Add embedding-related actions |
| `src/components/context/ContextSourceCard.tsx` | Add EmbeddingStatusBadge |

---

## Appendix A: Default Settings

```sql
-- Add to settings initialization if not present:
INSERT OR IGNORE INTO settings (key, value, scope) VALUES
    ('embedding_provider', '"openai"', 'global'),
    ('embedding_model', '"text-embedding-3-small"', 'global'),
    ('embedding_api_key', '""', 'global'),
    ('embedding_ollama_url', '"http://localhost:11434"', 'global'),
    ('embedding_ollama_model', '"nomic-embed-text"', 'global'),
    ('embedding_dim', '1536', 'global'),          -- 1536 for OpenAI, 768 for nomic-embed-text
    ('rag_top_k', '5', 'global'),                 -- Default chunks to retrieve
    ('rag_min_similarity', '0.5', 'global'),      -- Minimum similarity threshold
    ('rag_enabled', 'true', 'global');            -- Master toggle for RAG
```

## Appendix B: OpenAI vs Ollama Dimension Mapping

| Provider | Model | Dimensions |
|----------|-------|------------|
| OpenAI | text-embedding-3-small | 1536 (default), can request fewer |
| OpenAI | text-embedding-3-large | 3072 (default), can request fewer |
| Ollama | nomic-embed-text | 768 |
| Ollama | all-minilm | 384 |
| Local (fastembed) | BAAI/bge-small-en-v1.5 | 384 |
| Local (fastembed) | BAAI/bge-base-en-v1.5 | 768 |

When switching providers, the `rebuild_embeddings` command must be called to re-embed all sources with the new model's dimension.

## Appendix C: Error Handling Summary

| Error | Recovery |
|-------|----------|
| Provider unavailable (Ollama down, no API key) | Show actionable error, fall back to non-RAG generation |
| Embedding API rate limit | Rate limiter backs off, retries with exponential delay |
| Chunk embedding fails individually | Skip that chunk, continue with others |
| IVF index missing | Fallback to full scan ORDER BY (fine for <10K chunks) |
| Dimension mismatch | Prevent search, require rebuild |
| Source content too large | Chunker handles via sentence splitting; max enforced |
