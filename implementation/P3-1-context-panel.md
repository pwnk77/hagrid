# P3-1: Context Panel (File Drop, URL, Paste)

> **Priority:** P3 (Important — RAG context injection)  
> **Status:** Implementation Guide  
> **Created:** May 14, 2026  
> **Last Updated:** May 14, 2026  
> **Depends on:** P0-1 (Tauri scaffold), P0-2 (UI patterns + dark theme), P0-3 (Tauri IPC commands — existing context source CRUD)

This guide provides production-ready, copy-pasteable code for the **hagrid** context panel: a slide-out sidebar that lets users add files, URLs, and pasted text as RAG context sources, with content extraction, preview, and prompt injection.

---

## Table of Contents

1. [Overview & Architecture](#1-overview--architecture)
2. [Database Schema: `context_sources` Table](#2-database-schema-context_sources-table)
3. [Rust Backend — Content Extraction](#3-rust-backend--content-extraction)
4. [Rust Backend — Tauri Commands](#4-rust-backend--tauri-commands)
5. [TypeScript Types](#5-typescript-types)
6. [Zustand Store: `contextStore`](#6-zustand-store-contextstore)
7. [UI: ContextPanel Component](#7-ui-contextpanel-component)
8. [UI: FileDropZone Component](#8-ui-filedropzone-component)
9. [UI: URLInput Component](#9-ui-urlinput-component)
10. [UI: PasteText Component](#10-ui-pastetext-component)
11. [UI: ContextPreview Component](#11-ui-contextpreview-component)
12. [UI: ContextSourceCard Component](#12-ui-contextsourcecard-component)
13. [Context Injection into Generation Prompts](#13-context-injection-into-generation-prompts)
14. [CSS Styles](#14-css-styles)
15. [Performance & Limits](#15-performance--limits)
16. [File Map](#16-file-map)

---

## 1. Overview & Architecture

The Context Panel is a slide-out sidebar with 3 tabs:

| Tab | Purpose |
|-----|---------|
| **Files** | Drag-and-drop or file-picker for PDF, TXT, CSV, HTML, JSON |
| **URLs** | Paste a URL, fetches and extracts readable content |
| **Pasted Text** | Textarea with character limit, live markdown preview |

**Data flow:**

```
┌──────────────┐     ┌──────────────────┐     ┌───────────────────┐
│ Frontend UI  │────▶│ Tauri IPC Cmd    │────▶│ Content Extractor │
│ (drop/paste) │     │ add_context_*    │     │ (pdf-extract,     │
└──────────────┘     └──────────────────┘     │  reqwest + html2text)│
                                               └────────┬──────────┘
                                                        │
                                               ┌────────▼──────────┐
                                               │  libSQL INSERT    │
                                               │  context_sources  │
                                               └────────┬──────────┘
                                                        │
                                               ┌────────▼──────────┐
                                               │ Prompt Builder    │
                                               │ injects context   │
                                               │ into generation   │
                                               └───────────────────┘
```

**Supported file types:** PDF, TXT, CSV, HTML, JSON (max 50MB each).

---

## 2. Database Schema: `context_sources` Table

The canonical schema from `database-schema.html`:

```sql
CREATE TABLE context_sources (
    id TEXT PRIMARY KEY,                                -- UUID v4
    project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    source_type TEXT NOT NULL,                          -- pdf | text | csv | html | json | url | pasted
    content TEXT NOT NULL,
    embedding F32_BLOB($EMBEDDING_DIM) DEFAULT NULL,    -- libSQL vector column
    metadata TEXT DEFAULT '{}',
    token_count INTEGER DEFAULT NULL,
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);
```

### 2.1 Required Schema Additions for This Feature

We need an `is_active` flag and `grid_id` for per-grid context scoping. Add via migration:

```sql
-- Migration: add is_active and grid_id to context_sources
ALTER TABLE context_sources ADD COLUMN is_active INTEGER NOT NULL DEFAULT 1;
ALTER TABLE context_sources ADD COLUMN grid_id TEXT REFERENCES grids(id) ON DELETE SET NULL;
ALTER TABLE context_sources ADD COLUMN source_uri TEXT DEFAULT NULL;  -- For URL sources
ALTER TABLE context_sources ADD COLUMN word_count INTEGER DEFAULT NULL;

CREATE INDEX IF NOT EXISTS idx_context_sources_active ON context_sources(is_active);
CREATE INDEX IF NOT EXISTS idx_context_sources_grid ON context_sources(grid_id);
```

### 2.2 Migration Rust Code

```rust
// src-tauri/src/db/migrations.rs — add to migration sequence

let migration_sql = r#"
    ALTER TABLE context_sources ADD COLUMN is_active INTEGER NOT NULL DEFAULT 1;
    ALTER TABLE context_sources ADD COLUMN grid_id TEXT REFERENCES grids(id) ON DELETE SET NULL;
    ALTER TABLE context_sources ADD COLUMN source_uri TEXT DEFAULT NULL;
    ALTER TABLE context_sources ADD COLUMN word_count INTEGER DEFAULT NULL;
    CREATE INDEX IF NOT EXISTS idx_context_sources_active ON context_sources(is_active);
    CREATE INDEX IF NOT EXISTS idx_context_sources_grid ON context_sources(grid_id);
"#;
```

---

## 3. Rust Backend — Content Extraction

### 3.1 Dependencies (`src-tauri/Cargo.toml`)

```toml
# Add to [dependencies]
pdf-extract = "0.7"
readability = "0.3"
html2text = "0.12"
reqwest = { version = "0.12", features = ["json", "gzip", "brotli"] }
serde_json = "1.0"
chardetng = "0.1"           # charset detection for scraped content
```

### 3.2 Content Extractor Module

```rust
// src-tauri/src/extractor/mod.rs

mod pdf;
mod html;
mod text;
mod url_fetcher;

pub use pdf::extract_pdf;
pub use html::extract_html;
pub use text::extract_text;
pub use url_fetcher::fetch_and_extract_url;

/// Result of content extraction
#[derive(Debug, Clone)]
pub struct ExtractedContent {
    pub text: String,
    pub word_count: usize,
    pub token_estimate: usize,  // rough: word_count * 1.3
}

/// Supported source types
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SourceType {
    Pdf,
    Text,
    Csv,
    Html,
    Json,
    Url,
    Pasted,
}

impl std::fmt::Display for SourceType {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SourceType::Pdf => write!(f, "pdf"),
            SourceType::Text => write!(f, "text"),
            SourceType::Csv => write!(f, "csv"),
            SourceType::Html => write!(f, "html"),
            SourceType::Json => write!(f, "json"),
            SourceType::Url => write!(f, "url"),
            SourceType::Pasted => write!(f, "pasted"),
        }
    }
}

impl std::str::FromStr for SourceType {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "pdf" => Ok(SourceType::Pdf),
            "text" | "txt" | "md" => Ok(SourceType::Text),
            "csv" => Ok(SourceType::Csv),
            "html" | "htm" => Ok(SourceType::Html),
            "json" => Ok(SourceType::Json),
            "url" => Ok(SourceType::Url),
            "pasted" => Ok(SourceType::Pasted),
            _ => Err(format!("Unknown source type: {}", s)),
        }
    }
}
```

### 3.3 PDF Extraction (`src-tauri/src/extractor/pdf.rs`)

```rust
// src-tauri/src/extractor/pdf.rs

use pdf_extract::{output_doc, PlainTextOutput};
use std::io::Cursor;

use super::ExtractedContent;

/// Extract text content from a PDF file (bytes).
///
/// Uses pdf-extract crate to read the document structure and
/// extract plain text from all pages.
pub fn extract_pdf(data: &[u8]) -> Result<ExtractedContent, String> {
    let doc = pdf_extract::Document::load_from(Cursor::new(data))
        .map_err(|e| format!("Failed to parse PDF: {}", e))?;

    let mut output = Vec::new();
    let mut plain_text = PlainTextOutput::new(&mut output as &mut dyn std::io::Write);

    output_doc(&doc, &mut plain_text)
        .map_err(|e| format!("Failed to extract PDF text: {}", e))?;

    let text = String::from_utf8_lossy(&output).to_string();
    let cleaned = clean_text(&text);

    Ok(ExtractedContent {
        word_count: count_words(&cleaned),
        token_estimate: estimate_tokens(&cleaned),
        text: cleaned,
    })
}

fn clean_text(text: &str) -> String {
    // Collapse multiple newlines, trim whitespace
    text.split('\n')
        .map(|line| line.trim())
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

fn count_words(text: &str) -> usize {
    text.split_whitespace().count()
}

fn estimate_tokens(text: &str) -> usize {
    // Rough estimate: ~1.3 tokens per word for English
    (count_words(text) as f64 * 1.3) as usize
}
```

### 3.4 HTML/Readability Extraction (`src-tauri/src/extractor/html.rs`)

```rust
// src-tauri/src/extractor/html.rs

use super::ExtractedContent;

/// Extract readable text from HTML content.
///
/// Uses readability crate to extract the main article content,
/// then html2text to convert to plain text.
pub fn extract_html(html: &str) -> Result<ExtractedContent, String> {
    // Parse and extract the readable content
    let readability_result = readability::extract(html, &[])
        .map_err(|e| format!("Readability extraction failed: {}", e))?;

    let title = readability_result.title.unwrap_or_default();
    let body_html = readability_result.content;

    // Convert HTML body to plain text
    let plain_text = html2text::config::plain()
        .string_from_read(body_html.as_bytes(), 80)
        .map_err(|e| format!("HTML to text conversion failed: {}", e))?;

    let full_text = if !title.is_empty() {
        format!("{}\n\n{}", title, plain_text)
    } else {
        plain_text
    };

    let cleaned = full_text.trim().to_string();

    Ok(ExtractedContent {
        word_count: count_words(&cleaned),
        token_estimate: (count_words(&cleaned) as f64 * 1.3) as usize,
        text: cleaned,
    })
}

fn count_words(text: &str) -> usize {
    text.split_whitespace().count()
}
```

### 3.5 Plain Text/CSV/JSON Extraction (`src-tauri/src/extractor/text.rs`)

```rust
// src-tauri/src/extractor/text.rs

use super::ExtractedContent;

/// Extract content from plain text files (TXT, MD).
pub fn extract_text(content: &str) -> ExtractedContent {
    ExtractedContent {
        word_count: content.split_whitespace().count(),
        token_estimate: (content.split_whitespace().count() as f64 * 1.3) as usize,
        text: content.to_string(),
    }
}

/// Extract content from CSV files — returns as formatted text with headers.
pub fn extract_csv(content: &str) -> ExtractedContent {
    let mut reader = csv::ReaderBuilder::new()
        .has_headers(true)
        .flexible(true)
        .from_reader(content.as_bytes());

    let mut lines = Vec::new();

    // Collect headers
    if let Some(headers) = reader.headers().ok() {
        lines.push(headers.iter().cloned().collect::<Vec<_>>().join(" | "));
    }

    // Collect rows (limit to first 500 rows for context)
    let mut row_count = 0;
    for result in reader.records() {
        if row_count >= 500 {
            lines.push(format!("... ({} more rows)", reader.records().count()));
            break;
        }
        if let Ok(record) = result {
            lines.push(record.iter().cloned().collect::<Vec<_>>().join(" | "));
            row_count += 1;
        }
    }

    let text = lines.join("\n");
    ExtractedContent {
        word_count: text.split_whitespace().count(),
        token_estimate: (text.split_whitespace().count() as f64 * 1.3) as usize,
        text,
    }
}

/// Extract content from JSON files — pretty-formatted.
pub fn extract_json(content: &str) -> Result<ExtractedContent, String> {
    let parsed: serde_json::Value = serde_json::from_str(content)
        .map_err(|e| format!("Invalid JSON: {}", e))?;

    let formatted = serde_json::to_string_pretty(&parsed)
        .map_err(|e| format!("Failed to format JSON: {}", e))?;

    Ok(ExtractedContent {
        word_count: formatted.split_whitespace().count(),
        token_estimate: (formatted.split_whitespace().count() as f64 * 1.3) as usize,
        text: formatted,
    })
}
```

### 3.6 URL Fetcher (`src-tauri/src/extractor/url_fetcher.rs`)

```rust
// src-tauri/src/extractor/url_fetcher.rs

use reqwest::Client;

use super::ExtractedContent;
use super::html::extract_html;

/// Fetch a URL and extract readable content.
///
/// Uses reqwest for HTTP fetching and readability + html2text
/// for content extraction. Handles common errors gracefully.
pub async fn fetch_and_extract_url(url: &str) -> Result<ExtractedContent, String> {
    let client = Client::builder()
        .timeout(std::time::Duration::from_secs(30))
        .user_agent("hagrid/1.0 (context-fetcher)")
        .build()
        .map_err(|e| format!("Failed to create HTTP client: {}", e))?;

    // Fetch the page
    let response = client
        .get(url)
        .send()
        .await
        .map_err(|e| format!("Failed to fetch URL: {}", e))?;

    if !response.status().is_success() {
        return Err(format!("HTTP {} from {}", response.status(), url));
    }

    let html = response
        .text()
        .await
        .map_err(|e| format!("Failed to read response body: {}", e))?;

    // Try readability extraction first
    match extract_html(&html) {
        Ok(content) if !content.text.is_empty() => Ok(content),
        _ => {
            // Fallback: strip HTML tags manually
            Ok(ExtractedContent {
                word_count: html.split_whitespace().count(),
                token_estimate: (html.split_whitespace().count() as f64 * 1.3) as usize,
                text: strip_tags(&html),
            })
        }
    }
}

/// Simple HTML tag stripping as fallback.
fn strip_tags(html: &str) -> String {
    let mut in_tag = false;
    let mut result = String::with_capacity(html.len());

    for c in html.chars() {
        match c {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => result.push(c),
            _ => {}
        }
    }

    // Clean up whitespace
    result
        .split('\n')
        .map(|line| line.trim())
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}
```

---

## 4. Rust Backend — Tauri Commands

All context panel commands live in `src-tauri/src/commands/context_panel.rs`. These complement the existing context source commands from P0-3.

### 4.1 Shared Types

```rust
// src-tauri/src/commands/types.rs — add these structs

use serde::{Deserialize, Serialize};

/// Response for a context source
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContextSourceInfo {
    pub id: String,
    pub project_id: String,
    pub grid_id: Option<String>,
    pub name: String,
    pub source_type: String,          // pdf | text | csv | html | json | url | pasted
    pub preview: String,              // First 200 chars
    pub word_count: usize,
    pub token_count: Option<usize>,
    pub is_active: bool,
    pub source_uri: Option<String>,   // URL for url sources, file path for files
    pub created_at: String,
}

/// Input for adding a file as context
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AddContextFileInput {
    pub project_id: String,
    pub grid_id: Option<String>,
    pub file_name: String,
    pub file_data: Vec<u8>,           // Base64-decoded bytes from frontend
    pub source_type: String,          // pdf | text | csv | html | json
}

/// Input for adding a URL as context
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AddContextUrlInput {
    pub project_id: String,
    pub grid_id: Option<String>,
    pub url: String,
    pub name: Option<String>,         // Optional display name
}

/// Input for adding pasted text as context
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AddContextTextInput {
    pub project_id: String,
    pub grid_id: Option<String>,
    pub name: String,
    pub content: String,
}

/// Input for toggling context source active state
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToggleContextInput {
    pub source_id: String,
    pub is_active: bool,
}
```

### 4.2 Command: `add_context_file`

```rust
// src-tauri/src/commands/context_panel.rs

use libsql::params;
use tauri::{AppHandle, State};
use uuid::Uuid;

use crate::db::AppState;
use crate::error::AppError;
use crate::commands::types::{AddContextFileInput, ContextSourceInfo};
use crate::extractor::{extract_pdf, extract_html, extract_text, extract_csv, extract_json, SourceType};

/// Maximum file size: 50MB
const MAX_FILE_SIZE: usize = 50 * 1024 * 1024;

/// Add a file as a context source.
///
/// Validates file size, extracts content based on file type,
/// and stores in context_sources table.
#[tauri::command(rename_all = "snake_case")]
pub async fn add_context_file(
    _app: AppHandle,
    state: State<'_, AppState>,
    input: AddContextFileInput,
) -> Result<ContextSourceInfo, AppError> {
    // Validate file size
    if input.file_data.len() > MAX_FILE_SIZE {
        return Err(AppError::Validation(
            format!("File too large: {} bytes (max: {} bytes)", input.file_data.len(), MAX_FILE_SIZE).into()
        ));
    }

    // Validate project exists
    let conn = state.db.lock().await;
    let project_exists = conn
        .query("SELECT 1 FROM projects WHERE id = ?1", params![input.project_id])
        .await?
        .next()
        .await?
        .is_some();

    if !project_exists {
        return Err(AppError::NotFound {
            entity: "project".into(),
            id: input.project_id.clone(),
        });
    }

    // Determine source type
    let source_type = SourceType::from_str(&input.source_type)
        .map_err(|e| AppError::Validation(e.into()))?;

    match &source_type {
        SourceType::Url | SourceType::Pasted => {
            return Err(AppError::Validation("Invalid source type for file upload".into()));
        }
        _ => {}
    }

    // Extract content based on type
    let extracted = match source_type {
        SourceType::Pdf => extract_pdf(&input.file_data)
            .map_err(|e| AppError::Internal(e))?,
        SourceType::Html => {
            let html = String::from_utf8_lossy(&input.file_data);
            extract_html(&html)
                .map_err(|e| AppError::Internal(e))?
        }
        SourceType::Text => {
            let text = String::from_utf8_lossy(&input.file_data);
            extract_text(&text)
        }
        SourceType::Csv => {
            let text = String::from_utf8_lossy(&input.file_data);
            extract_csv(&text)
        }
        SourceType::Json => {
            let text = String::from_utf8_lossy(&input.file_data);
            extract_json(&text)
                .map_err(|e| AppError::Validation(e.into()))?
        }
        _ => return Err(AppError::Validation("Unsupported file type".into())),
    };

    // Build metadata
    let metadata = serde_json::json!({
        "file_name": input.file_name,
        "file_size_bytes": input.file_data.len(),
        "word_count": extracted.word_count,
    });

    let source_id = Uuid::new_v4().to_string();
    let preview = build_preview(&extracted.text, 200);

    conn.execute(
        "INSERT INTO context_sources (id, project_id, grid_id, name, source_type, content, \
         metadata, token_count, word_count, is_active, source_uri, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, 1, NULL, datetime('now'))",
        params![
            source_id,
            input.project_id,
            input.grid_id,
            input.file_name,
            source_type.to_string(),
            extracted.text,
            metadata.to_string(),
            extracted.token_estimate as i64,
            extracted.word_count as i64,
        ],
    ).await?;

    Ok(ContextSourceInfo {
        id: source_id,
        project_id: input.project_id,
        grid_id: input.grid_id,
        name: input.file_name,
        source_type: source_type.to_string(),
        preview,
        word_count: extracted.word_count,
        token_count: Some(extracted.token_estimate),
        is_active: true,
        source_uri: None,
        created_at: chrono::Utc::now().to_rfc3339(),
    })
}
```

### 4.3 Command: `add_context_url`

```rust
use crate::commands::types::AddContextUrlInput;
use crate::extractor::fetch_and_extract_url;

/// Add a URL as a context source.
///
/// Fetches the URL, extracts readable content, and stores
/// in context_sources table.
#[tauri::command(rename_all = "snake_case")]
pub async fn add_context_url(
    _app: AppHandle,
    state: State<'_, AppState>,
    input: AddContextUrlInput,
) -> Result<ContextSourceInfo, AppError> {
    // Validate URL format
    let _url = url::Url::parse(&input.url)
        .map_err(|_| AppError::Validation("Invalid URL format".into()))?;

    // Validate project exists
    let conn = state.db.lock().await;
    let project_exists = conn
        .query("SELECT 1 FROM projects WHERE id = ?1", params![input.project_id])
        .await?
        .next()
        .await?
        .is_some();

    if !project_exists {
        return Err(AppError::NotFound {
            entity: "project".into(),
            id: input.project_id.clone(),
        });
    }

    // Fetch and extract
    let extracted = fetch_and_extract_url(&input.url)
        .await
        .map_err(|e| AppError::Internal(e))?;

    if extracted.text.is_empty() {
        return Err(AppError::Validation("No readable content found at URL".into()));
    }

    let display_name = input.name.unwrap_or_else(|| {
        // Derive name from URL host + path
        if let Ok(parsed) = url::Url::parse(&input.url) {
            let host = parsed.host_str().unwrap_or("unknown");
            format!("{} (URL)", host)
        } else {
            "URL".to_string()
        }
    });

    let metadata = serde_json::json!({
        "url": input.url,
        "word_count": extracted.word_count,
    });

    let source_id = Uuid::new_v4().to_string();
    let preview = build_preview(&extracted.text, 200);

    conn.execute(
        "INSERT INTO context_sources (id, project_id, grid_id, name, source_type, content, \
         metadata, token_count, word_count, is_active, source_uri, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, 1, ?10, datetime('now'))",
        params![
            source_id,
            input.project_id,
            input.grid_id,
            display_name,
            "url",
            extracted.text,
            metadata.to_string(),
            extracted.token_estimate as i64,
            extracted.word_count as i64,
            input.url,
        ],
    ).await?;

    Ok(ContextSourceInfo {
        id: source_id,
        project_id: input.project_id,
        grid_id: input.grid_id,
        name: display_name,
        source_type: "url".to_string(),
        preview,
        word_count: extracted.word_count,
        token_count: Some(extracted.token_estimate),
        is_active: true,
        source_uri: Some(input.url),
        created_at: chrono::Utc::now().to_rfc3339(),
    })
}
```

### 4.4 Command: `add_context_text`

```rust
use crate::commands::types::AddContextTextInput;

/// Add pasted text as a context source.
///
/// Validates content length, stores directly in context_sources.
#[tauri::command(rename_all = "snake_case")]
pub async fn add_context_text(
    _app: AppHandle,
    state: State<'_, AppState>,
    input: AddContextTextInput,
) -> Result<ContextSourceInfo, AppError> {
    if input.content.is_empty() {
        return Err(AppError::Validation("Content cannot be empty".into()));
    }

    // Max 100,000 characters for pasted text
    if input.content.len() > 100_000 {
        return Err(AppError::Validation(
            "Content too long: max 100,000 characters".into()
        ));
    }

    // Validate project exists
    let conn = state.db.lock().await;
    let project_exists = conn
        .query("SELECT 1 FROM projects WHERE id = ?1", params![input.project_id])
        .await?
        .next()
        .await?
        .is_some();

    if !project_exists {
        return Err(AppError::NotFound {
            entity: "project".into(),
            id: input.project_id.clone(),
        });
    }

    let word_count = input.content.split_whitespace().count();
    let token_estimate = (word_count as f64 * 1.3) as usize;
    let preview = build_preview(&input.content, 200);

    let metadata = serde_json::json!({
        "word_count": word_count,
        "is_pasted": true,
    });

    let source_id = Uuid::new_v4().to_string();

    conn.execute(
        "INSERT INTO context_sources (id, project_id, grid_id, name, source_type, content, \
         metadata, token_count, word_count, is_active, source_uri, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, 1, NULL, datetime('now'))",
        params![
            source_id,
            input.project_id,
            input.grid_id,
            input.name,
            "pasted",
            input.content,
            metadata.to_string(),
            token_estimate as i64,
            word_count as i64,
        ],
    ).await?;

    Ok(ContextSourceInfo {
        id: source_id,
        project_id: input.project_id,
        grid_id: input.grid_id,
        name: input.name,
        source_type: "pasted".to_string(),
        preview,
        word_count,
        token_count: Some(token_estimate),
        is_active: true,
        source_uri: None,
        created_at: chrono::Utc::now().to_rfc3339(),
    })
}
```

### 4.5 Command: `list_contexts`

```rust
/// List all context sources for a project (with optional grid filter).
///
/// Returns lightweight info (preview, not full content) for the sidebar list.
#[tauri::command(rename_all = "snake_case")]
pub async fn list_contexts(
    state: State<'_, AppState>,
    project_id: String,
    grid_id: Option<String>,
) -> Result<Vec<ContextSourceInfo>, AppError> {
    let conn = state.db.lock().await;

    let query = if let Some(gid) = &grid_id {
        "SELECT id, project_id, grid_id, name, source_type, content, \
         metadata, token_count, word_count, is_active, source_uri, created_at
         FROM context_sources
         WHERE project_id = ?1 AND (grid_id = ?2 OR grid_id IS NULL)
         ORDER BY created_at DESC"
    } else {
        "SELECT id, project_id, grid_id, name, source_type, content, \
         metadata, token_count, word_count, is_active, source_uri, created_at
         FROM context_sources
         WHERE project_id = ?1
         ORDER BY created_at DESC"
    };

    let mut rows = if grid_id.is_some() {
        conn.query(query, params![project_id, grid_id.unwrap()]).await?
    } else {
        conn.query(query, params![project_id]).await?
    };

    let mut sources = Vec::new();
    while let Some(row) = rows.next().await? {
        let id: String = row.get(0)?;
        let project_id: String = row.get(1)?;
        let grid_id: Option<String> = row.get(2)?;
        let name: String = row.get(3)?;
        let source_type: String = row.get(4)?;
        let content: String = row.get(5)?;
        let metadata: String = row.get(6)?;
        let token_count: Option<i64> = row.get(7)?;
        let word_count: i64 = row.get(8).unwrap_or(0);
        let is_active: i64 = row.get(9).unwrap_or(1);
        let source_uri: Option<String> = row.get(10)?;
        let created_at: String = row.get(11)?;

        sources.push(ContextSourceInfo {
            id,
            project_id,
            grid_id,
            name,
            source_type,
            preview: build_preview(&content, 200),
            word_count: word_count as usize,
            token_count: token_count.map(|t| t as usize),
            is_active: is_active != 0,
            source_uri,
            created_at,
        });
    }

    Ok(sources)
}
```

### 4.6 Command: `remove_context`

```rust
/// Remove a context source by ID.
#[tauri::command(rename_all = "snake_case")]
pub async fn remove_context(
    state: State<'_, AppState>,
    source_id: String,
) -> Result<(), AppError> {
    let conn = state.db.lock().await;

    let rows = conn
        .execute("DELETE FROM context_sources WHERE id = ?1", params![source_id])
        .await?;

    if rows == 0 {
        return Err(AppError::NotFound {
            entity: "context source".into(),
            id: source_id,
        });
    }

    Ok(())
}
```

### 4.7 Command: `toggle_context`

```rust
use crate::commands::types::ToggleContextInput;

/// Toggle a context source active/inactive.
///
/// Inactive sources remain in the database but are excluded from
/// prompt injection.
#[tauri::command(rename_all = "snake_case")]
pub async fn toggle_context(
    state: State<'_, AppState>,
    input: ToggleContextInput,
) -> Result<ContextSourceInfo, AppError> {
    let conn = state.db.lock().await;

    conn.execute(
        "UPDATE context_sources SET is_active = ?1 WHERE id = ?2",
        params![if input.is_active { 1 } else { 0 }, input.source_id],
    ).await?;

    // Fetch updated source
    let mut rows = conn.query(
        "SELECT id, project_id, grid_id, name, source_type, content, \
         metadata, token_count, word_count, is_active, source_uri, created_at
         FROM context_sources WHERE id = ?1",
        params![input.source_id],
    ).await?;

    if let Some(row) = rows.next().await? {
        let id: String = row.get(0)?;
        let project_id: String = row.get(1)?;
        let grid_id: Option<String> = row.get(2)?;
        let name: String = row.get(3)?;
        let source_type: String = row.get(4)?;
        let content: String = row.get(5)?;
        let word_count: i64 = row.get(8).unwrap_or(0);
        let is_active: i64 = row.get(9).unwrap_or(1);
        let source_uri: Option<String> = row.get(10)?;
        let token_count: Option<i64> = row.get(7)?;
        let created_at: String = row.get(11)?;

        Ok(ContextSourceInfo {
            id,
            project_id,
            grid_id,
            name,
            source_type,
            preview: build_preview(&content, 200),
            word_count: word_count as usize,
            token_count: token_count.map(|t| t as usize),
            is_active: is_active != 0,
            source_uri,
            created_at,
        })
    } else {
        Err(AppError::NotFound {
            entity: "context source".into(),
            id: input.source_id,
        })
    }
}
```

### 4.8 Helper: `build_preview`

```rust
/// Build a truncated preview of content for sidebar display.
fn build_preview(content: &str, max_chars: usize) -> String {
    if content.len() <= max_chars {
        return content.trim().to_string();
    }

    // Truncate at word boundary
    let truncated = &content[..max_chars];
    if let Some(last_space) = truncated.rfind(' ') {
        format!("{}...", &truncated[..last_space])
    } else {
        format!("{}...", truncated)
    }
}
```

### 4.9 Register Commands (`src-tauri/src/main.rs`)

```rust
// Add to .invoke_handler()
.invoke_handler(tauri::generate_handler![
    // ... existing commands ...
    crate::commands::context_panel::add_context_file,
    crate::commands::context_panel::add_context_url,
    crate::commands::context_panel::add_context_text,
    crate::commands::context_panel::list_contexts,
    crate::commands::context_panel::remove_context,
    crate::commands::context_panel::toggle_context,
])
```

---

## 5. TypeScript Types

```typescript
// src/lib/context/types.ts

/** Supported context source types */
export type ContextSourceType = 'pdf' | 'text' | 'csv' | 'html' | 'json' | 'url' | 'pasted';

/** Lightweight context source info for sidebar display */
export interface ContextSource {
  id: string;
  projectId: string;
  gridId: string | null;
  name: string;
  sourceType: ContextSourceType;
  preview: string;          // First ~200 chars
  wordCount: number;
  tokenCount: number | null;
  isActive: boolean;
  sourceUri: string | null; // URL or file path
  createdAt: string;
}

/** Full context source content (loaded on demand) */
export interface ContextSourceFull extends ContextSource {
  content: string;          // Full extracted text
}

/** Tab types for the context panel */
export type ContextTab = 'files' | 'urls' | 'pasted';

/** File type metadata for icons */
export interface FileTypeIcon {
  type: ContextSourceType;
  label: string;
  color: string;
  icon: string;
}

/** Panel state */
export interface ContextPanelState {
  isOpen: boolean;
  selectedTab: ContextTab;
  selectedSourceId: string | null;
  sources: ContextSource[];
  isLoading: boolean;
  error: string | null;
  isDragging: boolean;
}
```

---

## 6. Zustand Store: `contextStore`

```typescript
// src/stores/contextStore.ts

import { create } from 'zustand';
import { invoke } from '@tauri-apps/api/core';
import type { ContextSource, ContextTab, ContextPanelState } from '@/lib/context/types';

interface ContextStore extends ContextPanelState {
  // Actions
  togglePanel: () => void;
  openPanel: () => void;
  closePanel: () => void;
  setTab: (tab: ContextTab) => void;
  selectSource: (id: string | null) => void;
  setDragging: (isDragging: boolean) => void;

  // Data actions
  loadSources: (projectId: string, gridId?: string) => Promise<void>;
  addFile: (projectId: string, file: File, gridId?: string) => Promise<void>;
  addUrl: (projectId: string, url: string, gridId?: string) => Promise<void>;
  addText: (projectId: string, name: string, content: string, gridId?: string) => Promise<void>;
  removeSource: (sourceId: string) => Promise<void>;
  toggleSource: (sourceId: string, isActive: boolean) => Promise<void>;

  // Computed
  activeSources: () => ContextSource[];
  totalActiveTokens: () => number;
}

export const useContextStore = create<ContextStore>((set, get) => ({
  // Initial state
  isOpen: false,
  selectedTab: 'files',
  selectedSourceId: null,
  sources: [],
  isLoading: false,
  error: null,
  isDragging: false,

  // Panel actions
  togglePanel: () => set((s) => ({ isOpen: !s.isOpen })),
  openPanel: () => set({ isOpen: true }),
  closePanel: () => set({ isOpen: false }),
  setTab: (tab) => set({ selectedTab: tab }),
  selectSource: (id) => set({ selectedSourceId: id }),
  setDragging: (isDragging) => set({ isDragging }),

  // Load sources
  loadSources: async (projectId: string, gridId?: string) => {
    set({ isLoading: true, error: null });
    try {
      const sources = await invoke<ContextSource[]>('list_contexts', {
        projectId,
        gridId: gridId || null,
      });
      set({ sources, isLoading: false });
    } catch (err) {
      set({ error: String(err), isLoading: false });
    }
  },

  // Add file
  addFile: async (projectId: string, file: File, gridId?: string) => {
    // Validate file size (50MB)
    if (file.size > 50 * 1024 * 1024) {
      set({ error: `File too large: ${(file.size / 1024 / 1024).toFixed(1)}MB (max 50MB)` });
      return;
    }

    // Validate extension
    const ext = file.name.split('.').pop()?.toLowerCase();
    const allowed = ['pdf', 'txt', 'md', 'csv', 'html', 'htm', 'json'];
    if (!ext || !allowed.includes(ext)) {
      set({ error: `Unsupported file type: .${ext}` });
      return;
    }

    // Map extension to source type
    const sourceType: Record<string, string> = {
      pdf: 'pdf', txt: 'text', md: 'text', csv: 'csv',
      html: 'html', htm: 'html', json: 'json',
    };

    set({ isLoading: true, error: null });
    try {
      const bytes = await file.arrayBuffer();
      const source = await invoke<ContextSource>('add_context_file', {
        input: {
          projectId,
          gridId: gridId || null,
          fileName: file.name,
          fileData: Array.from(new Uint8Array(bytes)),
          sourceType: sourceType[ext] || 'text',
        },
      });
      set((s) => ({
        sources: [source, ...s.sources],
        isLoading: false,
      }));
    } catch (err) {
      set({ error: String(err), isLoading: false });
    }
  },

  // Add URL
  addUrl: async (projectId: string, url: string, gridId?: string) => {
    set({ isLoading: true, error: null });
    try {
      const source = await invoke<ContextSource>('add_context_url', {
        input: { projectId, gridId: gridId || null, url },
      });
      set((s) => ({
        sources: [source, ...s.sources],
        isLoading: false,
      }));
    } catch (err) {
      set({ error: String(err), isLoading: false });
    }
  },

  // Add pasted text
  addText: async (projectId: string, name: string, content: string, gridId?: string) => {
    if (content.length > 100_000) {
      set({ error: 'Content too long: max 100,000 characters' });
      return;
    }

    set({ isLoading: true, error: null });
    try {
      const source = await invoke<ContextSource>('add_context_text', {
        input: {
          projectId,
          gridId: gridId || null,
          name,
          content,
        },
      });
      set((s) => ({
        sources: [source, ...s.sources],
        isLoading: false,
      }));
    } catch (err) {
      set({ error: String(err), isLoading: false });
    }
  },

  // Remove source
  removeSource: async (sourceId: string) => {
    try {
      await invoke('remove_context', { sourceId });
      set((s) => ({
        sources: s.sources.filter((s) => s.id !== sourceId),
        selectedSourceId: s.selectedSourceId === sourceId ? null : s.selectedSourceId,
      }));
    } catch (err) {
      set({ error: String(err) });
    }
  },

  // Toggle active state
  toggleSource: async (sourceId: string, isActive: boolean) => {
    try {
      const updated = await invoke<ContextSource>('toggle_context', {
        input: { sourceId, isActive },
      });
      set((s) => ({
        sources: s.sources.map((src) =>
          src.id === sourceId ? updated : src
        ),
      }));
    } catch (err) {
      set({ error: String(err) });
    }
  },

  // Computed
  activeSources: () => {
    const { sources } = get();
    return sources.filter((s) => s.isActive);
  },

  totalActiveTokens: () => {
    const { sources } = get();
    return sources
      .filter((s) => s.isActive)
      .reduce((sum, s) => sum + (s.tokenCount ?? 0), 0);
  },
}));
```

---

## 7. UI: ContextPanel Component

The main slide-out sidebar wrapper.

```tsx
// src/components/context/ContextPanel.tsx

import React, { useEffect, useCallback } from 'react';
import { useContextStore } from '@/stores/contextStore';
import { FileDropZone } from './FileDropZone';
import { URLInput } from './URLInput';
import { PasteText } from './PasteText';
import { ContextSourceCard } from './ContextSourceCard';
import { ContextPreview } from './ContextPreview';
import './ContextPanel.css';

const TABS = [
  { key: 'files' as const, label: 'Files', icon: '📁' },
  { key: 'urls' as const, label: 'URLs', icon: '🔗' },
  { key: 'pasted' as const, label: 'Pasted', icon: '📝' },
];

export const ContextPanel: React.FC = () => {
  const {
    isOpen, selectedTab, selectedSourceId,
    sources, isLoading, error,
    togglePanel, setTab, selectSource,
    loadSources,
  } = useContextStore();

  // Active project/grid ID would come from your app's project store
  const projectId = useCurrentProjectId(); // your app-specific hook
  const gridId = useCurrentGridId();

  // Load sources when panel opens or project changes
  useEffect(() => {
    if (isOpen && projectId) {
      loadSources(projectId, gridId);
    }
  }, [isOpen, projectId, gridId]);

  // Close on Escape
  const handleKeyDown = useCallback((e: KeyboardEvent) => {
    if (e.key === 'Escape' && isOpen) {
      togglePanel();
    }
  }, [isOpen, togglePanel]);

  useEffect(() => {
    window.addEventListener('keydown', handleKeyDown);
    return () => window.removeEventListener('keydown', handleKeyDown);
  }, [handleKeyDown]);

  if (!isOpen) return null;

  const selectedSource = sources.find((s) => s.id === selectedSourceId) || null;

  return (
    <>
      {/* Backdrop */}
      <div className="context-panel-backdrop" onClick={togglePanel} />

      {/* Sidebar */}
      <div className="context-panel" role="dialog" aria-label="Context Panel">
        {/* Header */}
        <div className="context-panel-header">
          <h2 className="context-panel-title">Context Sources</h2>
          <button className="context-panel-close" onClick={togglePanel} aria-label="Close panel">
            ✕
          </button>
        </div>

        {/* Tabs */}
        <div className="context-panel-tabs">
          {TABS.map((tab) => (
            <button
              key={tab.key}
              className={`context-tab ${selectedTab === tab.key ? 'active' : ''}`}
              onClick={() => setTab(tab.key)}
            >
              <span className="tab-icon">{tab.icon}</span>
              {tab.label}
            </button>
          ))}
        </div>

        {/* Tab Content */}
        <div className="context-panel-content">
          {selectedTab === 'files' && <FileDropZone />}
          {selectedTab === 'urls' && <URLInput />}
          {selectedTab === 'pasted' && <PasteText />}
        </div>

        {/* Error */}
        {error && (
          <div className="context-panel-error">
            {error}
            <button onClick={() => useContextStore.setState({ error: null })}>Dismiss</button>
          </div>
        )}

        {/* Source List */}
        <div className="context-panel-list">
          {isLoading && sources.length === 0 ? (
            <div className="context-loading">Loading sources...</div>
          ) : sources.length === 0 ? (
            <div className="context-empty">
              No context sources yet. Add files, URLs, or paste text above.
            </div>
          ) : (
            sources.map((source) => (
              <ContextSourceCard
                key={source.id}
                source={source}
                isSelected={source.id === selectedSourceId}
                onSelect={() => selectSource(source.id === selectedSourceId ? null : source.id)}
              />
            ))
          )}
        </div>

        {/* Footer — token count */}
        <div className="context-panel-footer">
          <span className="token-count">
            {useContextStore.getState().activeSources().length} active source(s)
            {' · '}
            ~{useContextStore.getState().totalActiveTokens().toLocaleString()} tokens
          </span>
        </div>
      </div>

      {/* Full preview modal */}
      {selectedSource && (
        <ContextPreview source={selectedSource} onClose={() => selectSource(null)} />
      )}
    </>
  );
};

// Helper hooks — implement these in your project store
function useCurrentProjectId(): string | undefined {
  // Placeholder: replace with your actual project context
  return undefined;
}

function useCurrentGridId(): string | undefined {
  // Placeholder: replace with your actual grid context
  return undefined;
}
```

---

## 8. UI: FileDropZone Component

Drag-and-drop zone with file picker fallback.

```tsx
// src/components/context/FileDropZone.tsx

import React, { useRef, useCallback } from 'react';
import { useContextStore } from '@/stores/contextStore';

const ALLOWED_EXTENSIONS = ['.pdf', '.txt', '.md', '.csv', '.html', '.htm', '.json'];
const MAX_FILE_SIZE = 50 * 1024 * 1024; // 50MB

export const FileDropZone: React.FC = () => {
  const { isDragging, setDragging, addFile } = useContextStore();
  const fileInputRef = useRef<HTMLInputElement>(null);

  const projectId = useCurrentProjectId();
  const gridId = useCurrentGridId();

  const handleDragOver = useCallback((e: React.DragEvent) => {
    e.preventDefault();
    e.stopPropagation();
    setDragging(true);
  }, [setDragging]);

  const handleDragLeave = useCallback((e: React.DragEvent) => {
    e.preventDefault();
    e.stopPropagation();
    setDragging(false);
  }, [setDragging]);

  const handleDrop = useCallback((e: React.DragEvent) => {
    e.preventDefault();
    e.stopPropagation();
    setDragging(false);

    if (!projectId) return;

    const files = Array.from(e.dataTransfer.files);
    files.forEach((file) => {
      const ext = '.' + file.name.split('.').pop()?.toLowerCase();
      if (ALLOWED_EXTENSIONS.includes(ext) && file.size <= MAX_FILE_SIZE) {
        addFile(projectId, file, gridId);
      }
    });
  }, [projectId, gridId, addFile, setDragging]);

  const handleFileSelect = useCallback((e: React.ChangeEvent<HTMLInputElement>) => {
    if (!projectId || !e.target.files) return;

    const files = Array.from(e.target.files);
    files.forEach((file) => {
      const ext = '.' + file.name.split('.').pop()?.toLowerCase();
      if (ALLOWED_EXTENSIONS.includes(ext) && file.size <= MAX_FILE_SIZE) {
        addFile(projectId, file, gridId);
      }
    });

    // Reset input
    e.target.value = '';
  }, [projectId, gridId, addFile]);

  return (
    <div className="file-drop-zone">
      <div
        className={`file-drop-area ${isDragging ? 'dragging' : ''}`}
        onDragOver={handleDragOver}
        onDragLeave={handleDragLeave}
        onDrop={handleDrop}
        onClick={() => fileInputRef.current?.click()}
      >
        <div className="drop-icon">📂</div>
        <p className="drop-text">
          {isDragging ? 'Drop files here' : 'Drag & drop files here'}
        </p>
        <p className="drop-hint">
          PDF, TXT, MD, CSV, HTML, JSON — max 50MB
        </p>
        <button
          className="browse-btn"
          onClick={(e) => {
            e.stopPropagation();
            fileInputRef.current?.click();
          }}
        >
          Browse Files
        </button>
      </div>
      <input
        ref={fileInputRef}
        type="file"
        multiple
        accept={ALLOWED_EXTENSIONS.join(',')}
        onChange={handleFileSelect}
        style={{ display: 'none' }}
      />
    </div>
  );
};
```

---

## 9. UI: URLInput Component

URL input with validation and fetch button.

```tsx
// src/components/context/URLInput.tsx

import React, { useState, useCallback } from 'react';
import { useContextStore } from '@/stores/contextStore';

export const URLInput: React.FC = () => {
  const [url, setUrl] = useState('');
  const [isValid, setIsValid] = useState(true);
  const { addUrl, isLoading } = useContextStore();

  const projectId = useCurrentProjectId();
  const gridId = useCurrentGridId();

  const validateUrl = useCallback((value: string) => {
    try {
      new URL(value);
      setIsValid(true);
    } catch {
      setIsValid(value.length === 0);
    }
  }, []);

  const handleSubmit = useCallback((e: React.FormEvent) => {
    e.preventDefault();
    if (!projectId || !isValid || isLoading || !url) return;
    addUrl(projectId, url, gridId);
    setUrl('');
  }, [projectId, url, isValid, isLoading, addUrl, gridId]);

  return (
    <form className="url-input-form" onSubmit={handleSubmit}>
      <div className="url-input-group">
        <input
          type="url"
          className={`url-input ${!isValid ? 'invalid' : ''}`}
          placeholder="https://example.com/article"
          value={url}
          onChange={(e) => {
            setUrl(e.target.value);
            validateUrl(e.target.value);
          }}
          onKeyDown={(e) => {
            if (e.key === 'Enter') handleSubmit(e);
          }}
        />
        {!isValid && url.length > 0 && (
          <span className="url-error">Please enter a valid URL</span>
        )}
      </div>
      <button
        type="submit"
        className="url-submit-btn"
        disabled={!isValid || isLoading || !url}
      >
        {isLoading ? 'Fetching...' : 'Fetch'}
      </button>
    </form>
  );
};
```

---

## 10. UI: PasteText Component

Textarea with character limit and live markdown preview toggle.

```tsx
// src/components/context/PasteText.tsx

import React, { useState, useCallback } from 'react';
import { useContextStore } from '@/stores/contextStore';

const MAX_CHARS = 100_000;

export const PasteText: React.FC = () => {
  const [name, setName] = useState('');
  const [content, setContent] = useState('');
  const [showPreview, setShowPreview] = useState(false);
  const { addText, isLoading } = useContextStore();

  const projectId = useCurrentProjectId();
  const gridId = useCurrentGridId();

  const charCount = content.length;
  const charLimit = MAX_CHARS;
  const isOverLimit = charCount > charLimit;

  const handleSubmit = useCallback((e: React.FormEvent) => {
    e.preventDefault();
    if (!projectId || isOverLimit || !content.trim() || isLoading) return;

    const displayName = name.trim() || `Pasted text (${new Date().toLocaleDateString()})`;
    addText(projectId, displayName, content, gridId);
    setContent('');
    setName('');
    setShowPreview(false);
  }, [projectId, name, content, isOverLimit, isLoading, addText, gridId]);

  // Simple markdown → HTML preview (use react-markdown in production)
  const previewHtml = React.useMemo(() => {
    if (!showPreview) return '';
    // Basic: convert newlines to <br>, code blocks, bold, italic
    return content
      .replace(/```([\s\S]*?)```/g, '<pre><code>$1</code></pre>')
      .replace(/`([^`]+)`/g, '<code>$1</code>')
      .replace(/\*\*(.+?)\*\*/g, '<strong>$1</strong>')
      .replace(/\*(.+?)\*/g, '<em>$1</em>')
      .replace(/\n/g, '<br>');
  }, [content, showPreview]);

  return (
    <form className="paste-text-form" onSubmit={handleSubmit}>
      <input
        type="text"
        className="paste-name-input"
        placeholder="Name (optional)"
        value={name}
        onChange={(e) => setName(e.target.value)}
        maxLength={200}
      />

      <div className="paste-textarea-wrapper">
        {showPreview ? (
          <div
            className="paste-preview"
            dangerouslySetInnerHTML={{ __html: previewHtml }}
          />
        ) : (
          <textarea
            className="paste-textarea"
            placeholder="Paste your text here..."
            value={content}
            onChange={(e) => setContent(e.target.value)}
            maxLength={charLimit + 1000} // slight buffer for validation message
          />
        )}
      </div>

      <div className="paste-controls">
        <div className="paste-char-count">
          <span className={isOverLimit ? 'over-limit' : ''}>
            {charCount.toLocaleString()} / {charLimit.toLocaleString()} chars
          </span>
        </div>
        <button
          type="button"
          className="preview-toggle"
          onClick={() => setShowPreview(!showPreview)}
        >
          {showPreview ? 'Edit' : 'Preview'}
        </button>
      </div>

      <button
        type="submit"
        className="paste-submit-btn"
        disabled={isOverLimit || !content.trim() || isLoading}
      >
        {isLoading ? 'Saving...' : 'Add as Context'}
      </button>
    </form>
  );
};
```

---

## 11. UI: ContextPreview Component

Modal for viewing full context source content.

```tsx
// src/components/context/ContextPreview.tsx

import React from 'react';
import type { ContextSource } from '@/lib/context/types';
import { useContextStore } from '@/stores/contextStore';

interface ContextPreviewProps {
  source: ContextSource;
  onClose: () => void;
}

export const ContextPreview: React.FC<ContextPreviewProps> = ({ source, onClose }) => {
  // In a real app, you'd fetch full content via a separate command
  // For now, preview uses the 200-char preview. Expand with full content fetch.
  const [fullContent, setFullContent] = React.useState<string | null>(null);
  const [loading, setLoading] = React.useState(true);

  React.useEffect(() => {
    // Fetch full content from backend
    setLoading(true);
    // TODO: invoke('get_context_source_full', { sourceId: source.id })
    // For now, use preview as placeholder
    setFullContent(source.preview);
    setLoading(false);
  }, [source]);

  const handleKeyDown = React.useCallback((e: KeyboardEvent) => {
    if (e.key === 'Escape') onClose();
  }, [onClose]);

  React.useEffect(() => {
    window.addEventListener('keydown', handleKeyDown);
    document.body.style.overflow = 'hidden';
    return () => {
      window.removeEventListener('keydown', handleKeyDown);
      document.body.style.overflow = '';
    };
  }, [handleKeyDown]);

  return (
    <div className="context-preview-overlay" onClick={onClose}>
      <div className="context-preview-modal" onClick={(e) => e.stopPropagation()}>
        {/* Header */}
        <div className="context-preview-header">
          <div className="context-preview-title-group">
            <span className={`type-badge type-${source.sourceType}`}>
              {getTypeIcon(source.sourceType)}
            </span>
            <h3 className="context-preview-name">{source.name}</h3>
          </div>
          <button className="context-preview-close" onClick={onClose}>✕</button>
        </div>

        {/* Metadata */}
        <div className="context-preview-meta">
          <span>{source.wordCount.toLocaleString()} words</span>
          <span>{source.tokenCount?.toLocaleString() ?? '~'} tokens</span>
          <span>{source.sourceType}</span>
          {source.sourceUri && (
            <span className="preview-uri" title={source.sourceUri}>
              {truncate(source.sourceUri, 60)}
            </span>
          )}
        </div>

        {/* Content */}
        <div className="context-preview-content">
          {loading ? (
            <div className="preview-loading">Loading content...</div>
          ) : (
            <pre className="preview-text">{fullContent || source.preview}</pre>
          )}
        </div>

        {/* Actions */}
        <div className="context-preview-actions">
          <button
            className="action-btn"
            onClick={() => {
              navigator.clipboard.writeText(fullContent || source.preview);
            }}
          >
            📋 Copy
          </button>
          <button
            className="action-btn danger"
            onClick={() => {
              useContextStore.getState().removeSource(source.id);
              onClose();
            }}
          >
            🗑️ Delete
          </button>
        </div>
      </div>
    </div>
  );
};

function getTypeIcon(type: string): string {
  const icons: Record<string, string> = {
    pdf: '📄', text: '📝', csv: '📊', html: '🌐',
    json: '{}', url: '🔗', pasted: '📋',
  };
  return icons[type] || '📄';
}

function truncate(str: string, len: number): string {
  return str.length > len ? str.slice(0, len) + '...' : str;
}
```

---

## 12. UI: ContextSourceCard Component

Individual source item in the sidebar list with type icon, word count, and active toggle.

```tsx
// src/components/context/ContextSourceCard.tsx

import React from 'react';
import type { ContextSource } from '@/lib/context/types';
import { useContextStore } from '@/stores/contextStore';

interface ContextSourceCardProps {
  source: ContextSource;
  isSelected: boolean;
  onSelect: () => void;
}

export const ContextSourceCard: React.FC<ContextSourceCardProps> = ({
  source,
  isSelected,
  onSelect,
}) => {
  const { toggleSource, removeSource } = useContextStore();

  return (
    <div
      className={`context-source-card ${isSelected ? 'selected' : ''} ${!source.isActive ? 'inactive' : ''}`}
      onClick={onSelect}
    >
      {/* Type icon */}
      <div className={`source-icon source-icon-${source.sourceType}`}>
        {getTypeIcon(source.sourceType)}
      </div>

      {/* Info */}
      <div className="source-info">
        <div className="source-name" title={source.name}>
          {source.name}
        </div>
        <div className="source-meta">
          <span className="source-type">{source.sourceType}</span>
          <span className="source-words">{source.wordCount.toLocaleString()} words</span>
          {source.tokenCount != null && (
            <span className="source-tokens">~{source.tokenCount.toLocaleString()} tokens</span>
          )}
        </div>
        <div className="source-preview" title={source.preview}>
          {source.preview}
        </div>
      </div>

      {/* Actions */}
      <div className="source-actions">
        {/* Active toggle */}
        <button
          className={`toggle-btn ${source.isActive ? 'active' : 'inactive'}`}
          title={source.isActive ? 'Deactivate' : 'Activate'}
          onClick={(e) => {
            e.stopPropagation();
            toggleSource(source.id, !source.isActive);
          }}
        >
          <span className="toggle-track">
            <span className={`toggle-thumb ${source.isActive ? 'on' : 'off'}`} />
          </span>
        </button>

        {/* Delete */}
        <button
          className="delete-btn"
          title="Remove source"
          onClick={(e) => {
            e.stopPropagation();
            removeSource(source.id);
          }}
        >
          ✕
        </button>
      </div>
    </div>
  );
};

function getTypeIcon(type: string): string {
  const icons: Record<string, string> = {
    pdf: '📄', text: '📝', csv: '📊', html: '🌐',
    json: '{}', url: '🔗', pasted: '📋',
  };
  return icons[type] || '📄';
}
```

---

## 13. Context Injection into Generation Prompts

This section covers how active `context_sources` content gets injected into the LLM generation prompt. The injection happens in the **Batch Executor** (P2-4), but the context panel provides the sources.

### 13.1 Prompt Assembly Flow

```
Generation Request
        │
        ▼
┌─────────────────────────────┐
│ 1. Fetch active context     │
│    sources for project/grid │
│    (is_active = 1)          │
└──────────┬──────────────────┘
           │
           ▼
┌─────────────────────────────┐
│ 2. Build context block:     │
│    <context>                │
│    [source 1]: content      │
│    [source 2]: content      │
│    </context>               │
└──────────┬──────────────────┘
           │
           ▼
┌─────────────────────────────┐
│ 3. Inject into prompt       │
│    template at {{context}}  │
│    placeholder              │
└──────────┬──────────────────┘
           │
           ▼
┌─────────────────────────────┐
│ 4. Send to LLM with full    │
│    prompt                   │
└─────────────────────────────┘
```

### 13.2 Rust: Context Injection in Batch Executor

```rust
// src-tauri/src/executor/context_injector.rs

use libsql::params;
use crate::db::AppState;

/// Fetch active context sources for a project/grid.
///
/// Returns a list of (name, content) tuples ready for prompt injection.
pub async fn get_active_context(
    state: &AppState,
    project_id: &str,
    grid_id: Option<&str>,
    max_tokens: usize,
) -> Result<Vec<(String, String)>, String> {
    let conn = state.db.lock().await;

    let query = if let Some(gid) = grid_id {
        "SELECT name, content, token_count
         FROM context_sources
         WHERE project_id = ?1 AND is_active = 1
           AND (grid_id = ?2 OR grid_id IS NULL)
         ORDER BY created_at"
    } else {
        "SELECT name, content, token_count
         FROM context_sources
         WHERE project_id = ?1 AND is_active = 1
         ORDER BY created_at"
    };

    let mut rows = if grid_id.is_some() {
        conn.query(query, params![project_id, grid_id.unwrap()]).await
    } else {
        conn.query(query, params![project_id]).await
    }.map_err(|e| format!("Database error: {}", e))?;

    let mut sources = Vec::new();
    let mut total_tokens = 0;

    while let Some(row) = rows.next().await.map_err(|e| e.to_string())? {
        let name: String = row.get(0).map_err(|e| e.to_string())?;
        let content: String = row.get(1).map_err(|e| e.to_string())?;
        let token_count: Option<i64> = row.get(2).ok();

        let tokens = token_count.unwrap_or((content.len() / 4) as i64) as usize;

        // Enforce total context budget
        if total_tokens + tokens > max_tokens {
            // Skip this source if it would exceed budget
            continue;
        }

        sources.push((name, content));
        total_tokens += tokens;
    }

    Ok(sources)
}

/// Build the context block for injection into the prompt.
///
/// Format:
/// <context>
/// [Source: filename.pdf]
/// content...
///
/// [Source: Example URL]
/// content...
/// </context>
pub fn build_context_block(sources: &[(String, String)]) -> String {
    if sources.is_empty() {
        return String::new();
    }

    let mut block = String::from("<context>\n");

    for (name, content) in sources {
        block.push_str(&format!("[Source: {}]\n{}\n\n", name, content));
    }

    block.push_str("</context>");
    block
}

/// Inject context into a prompt template.
///
/// Replaces {{context}} placeholder with the context block.
/// If no context sources are active, removes the placeholder entirely.
pub fn inject_context(prompt_template: &str, context_block: &str) -> String {
    if context_block.is_empty() {
        // No context — remove the placeholder and surrounding instruction
        return prompt_template
            .replace("\n\n{{context}}\n\n", "\n")
            .replace("{{context}}\n\n", "")
            .replace("\n\n{{context}}", "")
            .replace("{{context}}", "");
    }

    prompt_template.replace("{{context}}", context_block)
}
```

### 13.3 Integration with Batch Executor

```rust
// In src-tauri/src/executor/batch_executor.rs — modify prompt assembly

// Before building per-cell prompts:
let context_sources = context_injector::get_active_context(
    &app_state,
    &project_id,
    grid_id.as_deref(),
    30_000, // max 30K tokens for context (reserve rest for prompt + output)
).await?;

let context_block = context_injector::build_context_block(&context_sources);

// When assembling the per-cell prompt:
let final_prompt = context_injector::inject_context(&prompt_template, &context_block);
```

### 13.4 Frontend: Displaying Active Context Token Budget

The Zustand store's `totalActiveTokens()` selector feeds into the prompt bar to show users how much context budget is consumed:

```tsx
// In your PromptBar component
const totalTokens = useContextStore.getState().totalActiveTokens();
const contextBudget = 30_000;
const budgetPercent = (totalTokens / contextBudget) * 100;

<div className="context-budget">
  <div className="budget-bar">
    <div
      className="budget-fill"
      style={{ width: `${Math.min(budgetPercent, 100)}%` }}
    />
  </div>
  <span>{totalTokens.toLocaleString()} / {contextBudget.toLocaleString()} tokens</span>
</div>
```

---

## 14. CSS Styles

```css
/* src/components/context/ContextPanel.css */

/* ============================================================
   Context Panel — Slide-out Sidebar
   Uses hagrid dark theme design system
   ============================================================ */

/* --- Backdrop --- */
.context-panel-backdrop {
  position: fixed;
  inset: 0;
  background: rgba(0, 0, 0, 0.5);
  z-index: 999;
  animation: fadeIn 0.2s ease;
}

/* --- Panel --- */
.context-panel {
  position: fixed;
  top: 0;
  right: 0;
  width: 380px;
  max-width: 90vw;
  height: 100vh;
  background: #0d0d0d;
  border-left: 1px solid #222222;
  z-index: 1000;
  display: flex;
  flex-direction: column;
  animation: slideInRight 0.25s ease;
}

@keyframes slideInRight {
  from { transform: translateX(100%); }
  to   { transform: translateX(0); }
}

@keyframes fadeIn {
  from { opacity: 0; }
  to   { opacity: 1; }
}

/* --- Header --- */
.context-panel-header {
  display: flex;
  align-items: center;
  justify-content: space-between;
  padding: 16px 20px;
  border-bottom: 1px solid #222222;
}

.context-panel-title {
  font-size: 1rem;
  font-weight: 600;
  color: #e8e8e8;
  margin: 0;
}

.context-panel-close {
  background: none;
  border: none;
  color: #a0a0a0;
  font-size: 1.1rem;
  cursor: pointer;
  padding: 4px 8px;
  border-radius: 4px;
  transition: background 0.15s;
}

.context-panel-close:hover {
  background: #1a1a1a;
  color: #e8e8e8;
}

/* --- Tabs --- */
.context-panel-tabs {
  display: flex;
  border-bottom: 1px solid #222222;
  padding: 0 12px;
}

.context-tab {
  flex: 1;
  padding: 10px 0;
  background: none;
  border: none;
  color: #a0a0a0;
  font-size: 0.85rem;
  font-weight: 500;
  cursor: pointer;
  border-bottom: 2px solid transparent;
  transition: all 0.15s;
  display: flex;
  align-items: center;
  justify-content: center;
  gap: 6px;
}

.context-tab:hover {
  color: #e8e8e8;
}

.context-tab.active {
  color: #f59e0b;
  border-bottom-color: #f59e0b;
}

.tab-icon {
  font-size: 0.95rem;
}

/* --- Tab Content --- */
.context-panel-content {
  padding: 16px 20px;
  border-bottom: 1px solid #222222;
}

/* --- File Drop Zone --- */
.file-drop-area {
  border: 2px dashed #2a2a2a;
  border-radius: 8px;
  padding: 32px 20px;
  text-align: center;
  cursor: pointer;
  transition: all 0.2s;
}

.file-drop-area:hover {
  border-color: #f59e0b;
  background: rgba(245, 158, 11, 0.03);
}

.file-drop-area.dragging {
  border-color: #f59e0b;
  background: rgba(245, 158, 11, 0.08);
  border-style: solid;
}

.drop-icon {
  font-size: 2.5rem;
  margin-bottom: 12px;
}

.drop-text {
  color: #e8e8e8;
  font-size: 0.95rem;
  font-weight: 500;
  margin: 0 0 4px;
}

.drop-hint {
  color: #555555;
  font-size: 0.78rem;
  margin: 0 0 16px;
}

.browse-btn {
  background: #141414;
  border: 1px solid #2a2a2a;
  color: #e8e8e8;
  padding: 8px 20px;
  border-radius: 6px;
  font-size: 0.85rem;
  cursor: pointer;
  transition: all 0.15s;
}

.browse-btn:hover {
  background: #1a1a1a;
  border-color: #f59e0b;
}

/* --- URL Input --- */
.url-input-form {
  display: flex;
  gap: 8px;
}

.url-input-group {
  flex: 1;
  display: flex;
  flex-direction: column;
  gap: 4px;
}

.url-input {
  background: #141414;
  border: 1px solid #2a2a2a;
  color: #e8e8e8;
  padding: 10px 14px;
  border-radius: 6px;
  font-size: 0.9rem;
  outline: none;
  transition: border-color 0.15s;
}

.url-input:focus {
  border-color: #f59e0b;
}

.url-input.invalid {
  border-color: #f87171;
}

.url-error {
  color: #f87171;
  font-size: 0.75rem;
}

.url-submit-btn {
  background: #f59e0b;
  border: none;
  color: #0a0a0a;
  padding: 10px 20px;
  border-radius: 6px;
  font-size: 0.85rem;
  font-weight: 600;
  cursor: pointer;
  white-space: nowrap;
  transition: background 0.15s;
}

.url-submit-btn:hover:not(:disabled) {
  background: #fbbf24;
}

.url-submit-btn:disabled {
  opacity: 0.5;
  cursor: not-allowed;
}

/* --- Paste Text --- */
.paste-text-form {
  display: flex;
  flex-direction: column;
  gap: 10px;
}

.paste-name-input {
  background: #141414;
  border: 1px solid #2a2a2a;
  color: #e8e8e8;
  padding: 8px 14px;
  border-radius: 6px;
  font-size: 0.85rem;
  outline: none;
}

.paste-name-input:focus {
  border-color: #f59e0b;
}

.paste-textarea-wrapper {
  position: relative;
}

.paste-textarea {
  width: 100%;
  min-height: 160px;
  max-height: 300px;
  background: #141414;
  border: 1px solid #2a2a2a;
  color: #e8e8e8;
  padding: 12px 14px;
  border-radius: 6px;
  font-size: 0.85rem;
  font-family: "SF Mono", "JetBrains Mono", monospace;
  resize: vertical;
  outline: none;
  line-height: 1.5;
}

.paste-textarea:focus {
  border-color: #f59e0b;
}

.paste-preview {
  min-height: 160px;
  max-height: 300px;
  overflow-y: auto;
  background: #141414;
  border: 1px solid #2a2a2a;
  border-radius: 6px;
  padding: 12px 14px;
  font-size: 0.85rem;
  line-height: 1.6;
  color: #e8e8e8;
}

.paste-preview code {
  background: #1a1a1a;
  padding: 2px 6px;
  border-radius: 3px;
  font-size: 0.82rem;
}

.paste-preview pre {
  background: #1a1a1a;
  padding: 12px;
  border-radius: 4px;
  overflow-x: auto;
  margin: 8px 0;
}

.paste-controls {
  display: flex;
  justify-content: space-between;
  align-items: center;
}

.paste-char-count {
  font-size: 0.78rem;
  color: #a0a0a0;
}

.paste-char-count .over-limit {
  color: #f87171;
  font-weight: 600;
}

.preview-toggle {
  background: none;
  border: 1px solid #2a2a2a;
  color: #a0a0a0;
  padding: 4px 12px;
  border-radius: 4px;
  font-size: 0.78rem;
  cursor: pointer;
  transition: all 0.15s;
}

.preview-toggle:hover {
  color: #e8e8e8;
  border-color: #f59e0b;
}

.paste-submit-btn {
  background: #f59e0b;
  border: none;
  color: #0a0a0a;
  padding: 10px 20px;
  border-radius: 6px;
  font-size: 0.85rem;
  font-weight: 600;
  cursor: pointer;
  transition: background 0.15s;
}

.paste-submit-btn:hover:not(:disabled) {
  background: #fbbf24;
}

.paste-submit-btn:disabled {
  opacity: 0.5;
  cursor: not-allowed;
}

/* --- Source List --- */
.context-panel-list {
  flex: 1;
  overflow-y: auto;
  padding: 8px 12px;
}

.context-loading,
.context-empty {
  text-align: center;
  color: #555555;
  font-size: 0.85rem;
  padding: 40px 20px;
}

/* --- Source Card --- */
.context-source-card {
  display: flex;
  align-items: flex-start;
  gap: 10px;
  padding: 12px;
  border-radius: 8px;
  cursor: pointer;
  transition: background 0.15s;
  border: 1px solid transparent;
  margin-bottom: 4px;
}

.context-source-card:hover {
  background: #141414;
}

.context-source-card.selected {
  background: #141414;
  border-color: #f59e0b;
}

.context-source-card.inactive {
  opacity: 0.5;
}

.source-icon {
  width: 36px;
  height: 36px;
  display: flex;
  align-items: center;
  justify-content: center;
  border-radius: 6px;
  font-size: 1.1rem;
  flex-shrink: 0;
}

.source-icon-pdf { background: rgba(248, 113, 113, 0.1); }
.source-icon-text { background: rgba(96, 165, 250, 0.1); }
.source-icon-csv { background: rgba(52, 211, 153, 0.1); }
.source-icon-html { background: rgba(251, 191, 36, 0.1); }
.source-icon-json { background: rgba(251, 146, 60, 0.1); }
.source-icon-url { background: rgba(96, 165, 250, 0.1); }
.source-icon-pasted { background: rgba(167, 139, 250, 0.1); }

.source-info {
  flex: 1;
  min-width: 0;
}

.source-name {
  font-size: 0.85rem;
  font-weight: 600;
  color: #e8e8e8;
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}

.source-meta {
  display: flex;
  gap: 8px;
  margin-top: 2px;
  font-size: 0.72rem;
  color: #666666;
}

.source-type {
  text-transform: uppercase;
  font-weight: 600;
}

.source-preview {
  font-size: 0.78rem;
  color: #a0a0a0;
  margin-top: 4px;
  display: -webkit-box;
  -webkit-line-clamp: 2;
  -webkit-box-orient: vertical;
  overflow: hidden;
  line-height: 1.4;
}

.source-actions {
  display: flex;
  align-items: center;
  gap: 4px;
  flex-shrink: 0;
}

/* --- Toggle Switch --- */
.toggle-btn {
  background: none;
  border: none;
  cursor: pointer;
  padding: 4px;
}

.toggle-track {
  display: block;
  width: 32px;
  height: 18px;
  background: #2a2a2a;
  border-radius: 9px;
  position: relative;
  transition: background 0.2s;
}

.toggle-thumb {
  display: block;
  width: 14px;
  height: 14px;
  background: #666;
  border-radius: 50%;
  position: absolute;
  top: 2px;
  left: 2px;
  transition: all 0.2s;
}

.toggle-thumb.on {
  left: 16px;
  background: #34d399;
}

.toggle-thumb.off {
  left: 2px;
  background: #666;
}

.toggle-btn.active .toggle-track {
  background: rgba(52, 211, 153, 0.2);
}

/* --- Delete Button --- */
.delete-btn {
  background: none;
  border: none;
  color: #555;
  font-size: 0.85rem;
  cursor: pointer;
  padding: 4px 6px;
  border-radius: 4px;
  transition: all 0.15s;
}

.delete-btn:hover {
  color: #f87171;
  background: rgba(248, 113, 113, 0.1);
}

/* --- Footer --- */
.context-panel-footer {
  padding: 12px 20px;
  border-top: 1px solid #222222;
  font-size: 0.78rem;
  color: #666666;
}

.token-count {
  font-family: "SF Mono", "JetBrains Mono", monospace;
}

/* --- Error --- */
.context-panel-error {
  margin: 0 20px 8px;
  padding: 10px 14px;
  background: rgba(248, 113, 113, 0.08);
  border: 1px solid rgba(248, 113, 113, 0.2);
  border-radius: 6px;
  color: #f87171;
  font-size: 0.82rem;
  display: flex;
  justify-content: space-between;
  align-items: center;
}

.context-panel-error button {
  background: none;
  border: none;
  color: #f87171;
  font-size: 0.78rem;
  cursor: pointer;
  text-decoration: underline;
}

/* --- Context Preview Modal --- */
.context-preview-overlay {
  position: fixed;
  inset: 0;
  background: rgba(0, 0, 0, 0.7);
  z-index: 1100;
  display: flex;
  align-items: center;
  justify-content: center;
  animation: fadeIn 0.15s ease;
}

.context-preview-modal {
  background: #0d0d0d;
  border: 1px solid #222222;
  border-radius: 12px;
  width: 700px;
  max-width: 90vw;
  max-height: 80vh;
  display: flex;
  flex-direction: column;
  animation: scaleIn 0.2s ease;
}

@keyframes scaleIn {
  from { transform: scale(0.95); opacity: 0; }
  to   { transform: scale(1); opacity: 1; }
}

.context-preview-header {
  display: flex;
  align-items: center;
  justify-content: space-between;
  padding: 16px 20px;
  border-bottom: 1px solid #222222;
}

.context-preview-title-group {
  display: flex;
  align-items: center;
  gap: 10px;
}

.type-badge {
  font-size: 1.2rem;
}

.context-preview-name {
  font-size: 1rem;
  font-weight: 600;
  color: #e8e8e8;
  margin: 0;
}

.context-preview-close {
  background: none;
  border: none;
  color: #a0a0a0;
  font-size: 1.2rem;
  cursor: pointer;
  padding: 4px 8px;
  border-radius: 4px;
}

.context-preview-close:hover {
  background: #1a1a1a;
}

.context-preview-meta {
  padding: 10px 20px;
  display: flex;
  gap: 16px;
  font-size: 0.78rem;
  color: #a0a0a0;
  border-bottom: 1px solid #222222;
  font-family: "SF Mono", "JetBrains Mono", monospace;
}

.preview-uri {
  color: #60a5fa;
  max-width: 300px;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.context-preview-content {
  flex: 1;
  overflow-y: auto;
  padding: 16px 20px;
}

.preview-text {
  margin: 0;
  font-size: 0.85rem;
  line-height: 1.6;
  color: #e8e8e8;
  white-space: pre-wrap;
  word-break: break-word;
  font-family: inherit;
}

.preview-loading {
  text-align: center;
  color: #555;
  padding: 40px;
}

.context-preview-actions {
  display: flex;
  gap: 8px;
  padding: 12px 20px;
  border-top: 1px solid #222222;
}

.action-btn {
  background: #141414;
  border: 1px solid #2a2a2a;
  color: #e8e8e8;
  padding: 8px 16px;
  border-radius: 6px;
  font-size: 0.82rem;
  cursor: pointer;
  transition: all 0.15s;
}

.action-btn:hover {
  background: #1a1a1a;
  border-color: #f59e0b;
}

.action-btn.danger {
  color: #f87171;
  border-color: rgba(248, 113, 113, 0.2);
}

.action-btn.danger:hover {
  background: rgba(248, 113, 113, 0.08);
}
```

---

## 15. Performance & Limits

### 15.1 File Size Limits

| Setting | Value | Location |
|---------|-------|----------|
| Max file size | 50 MB | `add_context_file` (Rust) + FileDropZone (TS) |
| Max pasted text | 100,000 chars | `add_context_text` (Rust) + PasteText (TS) |
| Max content stored | 500 KB (soft cap) | Content truncation in extractor |
| Max URL timeout | 30 seconds | `fetch_and_extract_url` (Rust) |
| Max CSV rows | 500 | `extract_csv` (Rust) |
| Max context tokens per generation | 30,000 | `get_active_context` (Rust) |

### 15.2 Lazy Loading for Large Files

For files > 100KB, only load the preview in the sidebar list. Full content is fetched on-demand when the user clicks to expand:

```rust
// src-tauri/src/commands/context_panel.rs — additional command

/// Get full content of a context source (for preview modal).
///
/// Returns full content only if under 1MB. Larger files return
/// a truncated version with a note.
#[tauri::command(rename_all = "snake_case")]
pub async fn get_context_source_full(
    state: State<'_, AppState>,
    source_id: String,
) -> Result<ContextSourceFullInfo, AppError> {
    let conn = state.db.lock().await;

    let mut rows = conn.query(
        "SELECT id, project_id, grid_id, name, source_type, content, \
         metadata, token_count, word_count, is_active, source_uri, created_at
         FROM context_sources WHERE id = ?1",
        params![source_id],
    ).await?;

    if let Some(row) = rows.next().await? {
        let content: String = row.get(5)?;
        let word_count: i64 = row.get(8).unwrap_or(0);
        let is_truncated = content.len() > 1_000_000; // 1MB

        let display_content = if is_truncated {
            let truncated = &content[..1_000_000];
            format!("{}\n\n--- Content truncated (file too large) ---", truncated)
        } else {
            content
        };

        Ok(ContextSourceFullInfo {
            id: row.get(0)?,
            project_id: row.get(1)?,
            grid_id: row.get(2)?,
            name: row.get(3)?,
            source_type: row.get(4)?,
            content: display_content,
            word_count: word_count as usize,
            token_count: row.get(7).ok().map(|t: i64| t as usize),
            is_active: row.get(9).unwrap_or(1i64) != 0,
            source_uri: row.get(10)?,
            created_at: row.get(11)?,
            is_truncated,
        })
    } else {
        Err(AppError::NotFound {
            entity: "context source".into(),
            id: source_id,
        })
    }
}

/// Full context source with content
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContextSourceFullInfo {
    pub id: String,
    pub project_id: String,
    pub grid_id: Option<String>,
    pub name: String,
    pub source_type: String,
    pub content: String,
    pub word_count: usize,
    pub token_count: Option<usize>,
    pub is_active: bool,
    pub source_uri: Option<String>,
    pub created_at: String,
    pub is_truncated: bool,
}
```

### 15.3 Memory Safety

- File bytes are read into memory, processed, then dropped immediately after extraction
- Content is stored in libSQL, not held in Rust memory
- The `list_contexts` command returns only the 200-char preview, not full content
- Large file content (>1MB) is truncated at display time, not at storage time

---

## 16. File Map

```
src-tauri/
├── Cargo.toml                          # Add pdf-extract, readability, reqwest, html2text, chardetng
├── src/
│   ├── main.rs                         # Register context_panel commands
│   ├── db/
│   │   └── migrations.rs               # Add is_active, grid_id, source_uri, word_count columns
│   ├── extractor/
│   │   ├── mod.rs                      # ExtractedContent, SourceType enum
│   │   ├── pdf.rs                      # extract_pdf() via pdf-extract
│   │   ├── html.rs                     # extract_html() via readability + html2text
│   │   ├── text.rs                     # extract_text(), extract_csv(), extract_json()
│   │   └── url_fetcher.rs              # fetch_and_extract_url() via reqwest
│   ├── commands/
│   │   ├── types.rs                    # Add ContextSourceInfo, *Input structs
│   │   └── context_panel.rs            # All 6 Tauri commands + helpers
│   └── executor/
│       └── context_injector.rs         # get_active_context(), build_context_block(), inject_context()
│
src/
├── lib/
│   └── context/
│       └── types.ts                    # TypeScript types
├── stores/
│   └── contextStore.ts                 # Zustand store
└── components/
    └── context/
        ├── ContextPanel.tsx            # Main sidebar component
        ├── ContextPanel.css            # All CSS styles
        ├── FileDropZone.tsx            # Drag-and-drop + file picker
        ├── URLInput.tsx                # URL fetch form
        ├── PasteText.tsx               # Textarea + markdown preview
        ├── ContextSourceCard.tsx       # Source list item with toggle
        └── ContextPreview.tsx          # Full content modal
```

---

## Summary of Commands

| Tauri Command | Input | Output | Purpose |
|---|---|---|---|
| `add_context_file` | `AddContextFileInput` | `ContextSourceInfo` | Upload + extract file content |
| `add_context_url` | `AddContextUrlInput` | `ContextSourceInfo` | Fetch + extract URL content |
| `add_context_text` | `AddContextTextInput` | `ContextSourceInfo` | Store pasted text |
| `list_contexts` | `projectId`, `gridId?` | `Vec<ContextSourceInfo>` | List sources for sidebar |
| `remove_context` | `sourceId` | `()` | Delete a source |
| `toggle_context` | `ToggleContextInput` | `ContextSourceInfo` | Activate/deactivate source |
| `get_context_source_full` | `sourceId` | `ContextSourceFullInfo` | Load full content for preview modal |

---

## Design Decisions

1. **UUID string IDs** — Consistent with existing hagrid schema (database-schema.html uses `TEXT PRIMARY KEY` with UUID v4).
2. **`is_active` flag** — Sources are soft-deleted (toggled off) rather than hard-deleted, allowing users to keep sources without them consuming token budget.
3. **Preview-first loading** — `list_contexts` returns truncated previews only; full content is fetched on-demand via `get_context_source_full`.
4. **30K token context budget** — Hard limit on how much context can be injected into a single generation prompt, reserving remaining tokens for the prompt template and LLM output.
5. **reqwest with 30s timeout** — URL fetching is capped at 30 seconds to prevent UI hangs on slow/unresponsive sites.
6. **Content stored in full** — Even large files are stored completely in libSQL; truncation only happens at display time (1MB limit for preview modal).
7. **Per-grid scoping via `grid_id`** — Context sources can be project-wide (`grid_id IS NULL`) or specific to a single grid. Both are included when listing contexts for a grid.
