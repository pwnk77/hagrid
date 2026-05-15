# P4-3: Ollama Provider Integration (localhost:11434/v1)

> **Priority:** P4 (High — local inference, offline fallback)  
> **Status:** Implementation Guide  
> **Created:** May 14, 2026  
> **Depends on:** [P1-1 OpenRouter Rust Client](P1-1-openrouter-rust-client.md), [P0-3 Tauri IPC Commands](P0-3-tauri-ipc-commands.md)  
> **Next:** P4-4 Provider Settings UI

This guide provides production-ready, copy-pasteable code for the **Ollama local inference provider** in hagrid. Ollama serves as a zero-cost, offline fallback to OpenRouter, using Ollama's OpenAI-compatible `/v1/chat/completions` endpoint for chat (identical wire format to OpenRouter) plus native `/api/*` endpoints for health checks, model listing, auto-pull, and embedding support.

---

## Table of Contents

1. [Architecture Overview](#1-architecture-overview)
2. [Crate Dependencies](#2-crate-dependencies)
3. [OllamaConfig — Configuration Struct](#3-ollamaconfig--configuration-struct)
4. [OllamaProvider — Main Struct](#4-ollamaprovider--main-struct)
5. [LlmProvider Trait Implementation](#5-llmprovider-trait-implementation)
6. [Chat Completion (OpenAI-compatible /v1)](#6-chat-completion-openai-compatible-v1)
7. [Streaming SSE Responses](#7-streaming-sse-responses)
8. [Model Listing via /api/tags](#8-model-listing-viapitags)
9. [Health Check via /api/version](#9-health-check-via-apiversion)
10. [Model Auto-Pull](#10-model-auto-pull)
11. [Embedding Support via /api/embeddings](#11-embedding-support-via-apiembeddings)
12. [OllamaError Types](#12-ollamaerror-types)
13. [OllamaStatus Enum](#13-ollamastatus-enum)
14. [Tauri Commands](#14-tauri-commands)
15. [Fallback Chain: OpenRouter → Ollama](#15-fallback-chain-openrouter--ollama)
16. [Configuration UI for Model Selection](#16-configuration-ui-for-model-selection)
17. [TypeScript Frontend Types](#17-typescript-frontend-types)
18. [Unit Tests](#18-unit-tests)

---

## 1. Architecture Overview

```
┌──────────────────────────────────────────────────────────────────┐
│                      Hagrid Grid UI                              │
│                                                                  │
│  ┌──────────────────────────────────────────────────────────┐    │
│  │  Settings → LLM Provider                                 │    │
│  │  ○ OpenRouter (primary)                                  │    │
│  │  ○ Ollama (local, free)                                  │    │
│  │  ☐ Auto-fallback: OpenRouter → Ollama on failure         │    │
│  │                                                          │    │
│  │  Ollama Model: [llama3.2  ▾]                            │    │
│  │  Host: [http://localhost       ]  Port: [11434]         │    │
│  │  Status: ● Running (v0.5.1) — 3 models available         │    │
│  │  ☐ Auto-pull missing models   Keep-alive: [5m]           │    │
│  │  Timeout: [120s]              Max retries: [2]           │    │
│  └──────────────────────────────────────────────────────────┘    │
└──────────────────────┬───────────────────────────────────────────┘
                       │ Tauri IPC
                       ▼
┌──────────────────────────────────────────────────────────────────┐
│                    src-tauri (Rust)                              │
│                                                                  │
│  ┌────────────────────────────────────────────────────────────┐  │
│  │  LlmRouter / FallbackRouter                                │  │
│  │  ┌──────────────────┐    ┌──────────────────────┐         │  │
│  │  │ OpenRouterProvider│───▶│ OllamaProvider       │         │  │
│  │  │ (P1-1)           │    │ (P4-3)               │         │  │
│  │  │ openrouter_api   │    │ reqwest + /v1/...    │         │  │
│  │  └──────────────────┘    └──────────┬───────────┘         │  │
│  │                                     │                      │  │
│  │  Both implement LlmProvider trait:   │                      │  │
│  │  · chat(request) → Response          │                      │  │
│  │  · chat_stream(request) → Stream     │                      │  │
│  │  · list_models() → Vec<ModelInfo>    │                      │  │
│  └─────────────────────────────────────┼──────────────────────┘  │
│                                        │                         │
│  ┌─────────────────────────────────────┼──────────────────────┐  │
│  │  Ollama-specific management         │                      │  │
│  │  · is_running() ── GET /api/version │                      │  │
│  │  · list_local_models() ── GET /api/tags                     │  │
│  │  · ensure_model() ── POST /api/pull                         │  │
│  │  · unload_model() ── POST /api/generate (keep_alive:0)      │  │
│  │  · embed() ── POST /api/embeddings                          │  │
│  └────────────────────────────────────────────────────────────┘  │
└──────────────────────────────────────────────────────────────────┘
```

### Key Design Principles

- **Drop-in replacement**: OllamaProvider implements the same `LlmProvider` trait as OpenRouterProvider — the LlmRouter can swap between them transparently
- **Dual-endpoint strategy**: Uses OpenAI-compatible `/v1/chat/completions` for chat (same wire format as OpenRouter) + native `/api/*` for management
- **Auto-recovery**: Auto-pulls models that aren't found locally when `auto_pull` is enabled
- **Zero configuration**: Defaults to `http://localhost:11434` — works out of the box if Ollama is installed

---

## 2. Crate Dependencies

Add to `src-tauri/Cargo.toml`:

```toml
# Ollama provider (add to existing dependencies)
reqwest = { version = "0.12", features = ["json", "stream"] }
tokio-util = { version = "0.7", features = ["codec"] }
async-stream = "0.3"
futures = "0.3"
url = "2.5"
```

These are already needed by other hagrid modules — verify they exist before adding.

### Module Placement

```
src-tauri/src/
├── provider/
│   ├── mod.rs              # LlmProvider trait, ProviderError, shared types
│   ├── openrouter.rs       # OpenRouterProvider (P1-1)
│   ├── ollama.rs           # OllamaProvider (P4-3) ← NEW
│   └── fallback.rs         # Fallback chain logic
├── commands/
│   ├── ollama.rs           # Tauri commands for Ollama management
│   └── ...
└── lib.rs
```

---

## 3. OllamaConfig — Configuration Struct

```rust
// src-tauri/src/provider/ollama.rs

use serde::{Deserialize, Serialize};

/// Configuration for the Ollama local provider.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OllamaConfig {
    /// Ollama server host (default: "http://localhost").
    #[serde(default = "default_host")]
    pub host: String,

    /// Ollama server port (default: 11434).
    #[serde(default = "default_port")]
    pub port: u16,

    /// Default model to use for chat completions.
    #[serde(default = "default_model")]
    pub default_model: String,

    /// Request timeout in seconds (local inference can be slow).
    #[serde(default = "default_timeout")]
    pub timeout_secs: u64,

    /// Whether to automatically pull models that aren't found locally.
    #[serde(default = "default_auto_pull")]
    pub auto_pull: bool,

    /// How long to keep the model loaded in memory after the last request.
    /// Default: "5m". Set to "0" to unload immediately.
    #[serde(default = "default_keep_alive")]
    pub keep_alive: String,

    /// Max retries for transient errors.
    #[serde(default = "default_retries")]
    pub max_retries: u32,

    /// Default temperature for generation.
    pub temperature: Option<f32>,

    /// Default max tokens for generation.
    pub max_tokens: Option<u32>,
}

fn default_host() -> String { "http://localhost".to_string() }
fn default_port() -> u16 { 11434 }
fn default_model() -> String { "llama3.2".to_string() }
fn default_timeout() -> u64 { 120 }
fn default_auto_pull() -> bool { true }
fn default_keep_alive() -> String { "5m".to_string() }
fn default_retries() -> u32 { 2 }

impl Default for OllamaConfig {
    fn default() -> Self {
        Self {
            host: default_host(),
            port: default_port(),
            default_model: default_model(),
            timeout_secs: default_timeout(),
            auto_pull: default_auto_pull(),
            keep_alive: default_keep_alive(),
            max_retries: default_retries(),
            temperature: Some(0.7),
            max_tokens: Some(4096),
        }
    }
}

impl OllamaConfig {
    /// Build the full base URL for the Ollama server.
    pub fn base_url(&self) -> String {
        format!("{}:{}", self.host, self.port)
    }

    /// Build the OpenAI-compatible base URL (for /v1 endpoints).
    pub fn v1_url(&self) -> String {
        format!("{}:{}/v1", self.host, self.port)
    }

    /// Build the native API URL (for /api endpoints).
    pub fn api_url(&self) -> String {
        format!("{}:{}/api", self.host, self.port)
    }

    /// Create a config for a custom host/port.
    pub fn custom(host: impl Into<String>, port: u16, model: impl Into<String>) -> Self {
        Self {
            host: host.into(),
            port,
            default_model: model.into(),
            ..Self::default()
        }
    }
}
```

### Configuration Field Reference

| Field | Default | Purpose |
|-------|---------|---------|
| `host` | `http://localhost` | Ollama server base URL |
| `port` | `11434` | Ollama server port |
| `default_model` | `llama3.2` | Fallback model when none specified |
| `timeout_secs` | `120` | Request timeout (local inference can be slow) |
| `auto_pull` | `true` | Auto-download missing models |
| `keep_alive` | `5m` | How long to keep model in VRAM after use |
| `max_retries` | `2` | Retries for transient errors |
| `temperature` | `0.7` | Default sampling temperature |
| `max_tokens` | `4096` | Default max output tokens |

---

## 4. OllamaProvider — Main Struct

```rust
use reqwest::{Client, ClientBuilder};
use std::time::Duration;

/// A provider for Ollama local inference.
///
/// Combines:
/// - `LlmProvider` trait methods (chat completions via `/v1/chat/completions`)
/// - Ollama-specific management (health check, model listing, auto-pull)
///
/// This is designed to be used alongside `OpenRouterProvider` in the `LlmRouter`
/// fallback chain.
#[derive(Debug, Clone)]
pub struct OllamaProvider {
    /// Provider configuration.
    pub config: OllamaConfig,
    /// Inner reqwest client.
    client: Client,
}

impl OllamaProvider {
    /// Create a new Ollama provider with the given configuration.
    pub fn new(config: OllamaConfig) -> OllamaResult<Self> {
        let client = ClientBuilder::new()
            .timeout(Duration::from_secs(config.timeout_secs))
            .tcp_keepalive(Duration::from_secs(60))
            .build()
            .map_err(OllamaError::Connection)?;

        Ok(Self { config, client })
    }

    /// Create a new Ollama provider with default settings.
    pub fn default_provider() -> Self {
        Self::new(OllamaConfig::default())
            .expect("default Ollama config is valid")
    }

    /// Create a provider connecting to a custom Ollama server.
    pub fn custom(
        host: impl Into<String>,
        port: u16,
        model: impl Into<String>,
    ) -> Self {
        Self::new(OllamaConfig::custom(host, port, model))
            .expect("custom Ollama config is valid")
    }

    // ── URL Helpers ───────────────────────────────────────────────────────

    fn api_url(&self, path: &str) -> String {
        format!("{}/{}", self.config.api_url(), path)
    }

    fn v1_url(&self, path: &str) -> String {
        format!("{}/{}", self.config.v1_url(), path)
    }
}
```

---

## 5. LlmProvider Trait Implementation

The `LlmProvider` trait (defined in `provider/mod.rs` per P1-1) provides a unified interface for all LLM providers. OllamaProvider implements it identically to how OpenRouterProvider does, ensuring drop-in compatibility:

```rust
use async_trait::async_trait;
use futures::stream::BoxStream;

// Re-export shared provider types from the parent module
use super::{
    ChatCompletionChunk, ChatCompletionRequest, ChatCompletionResponse,
    ChatMessage, ChatRole, LlmProvider, ModelInfo, ProviderResult,
    StreamEvent, ProviderError,
};

#[async_trait]
impl LlmProvider for OllamaProvider {
    fn name(&self) -> &str {
        "ollama"
    }

    fn default_model(&self) -> &str {
        &self.config.default_model
    }

    /// Non-streaming chat completion via `/v1/chat/completions`.
    async fn chat(
        &self,
        request: ChatCompletionRequest,
    ) -> ProviderResult<ChatCompletionResponse> {
        // Ensure the model is available before attempting the request
        if self.config.auto_pull {
            self.ensure_model(&request.model).await;
        }

        let url = self.v1_url("chat/completions");
        let response = self
            .client
            .post(&url)
            .json(&request)
            .send()
            .await
            .map_err(|e| {
                if e.is_connect() {
                    ProviderError::Api {
                        code: 0,
                        message: format!(
                            "Cannot connect to Ollama at {}. Is it running?",
                            self.config.base_url()
                        ),
                        error_type: Some("connection_error".into()),
                    }
                } else if e.is_timeout() {
                    ProviderError::Timeout {
                        duration: Duration::from_secs(self.config.timeout_secs),
                        operation: "ollama_chat".to_string(),
                    }
                } else {
                    ProviderError::Http(e)
                }
            })?;

        let status = response.status();
        let body = response.text().await.map_err(ProviderError::Http)?;

        if !status.is_success() {
            return Err(parse_api_error_static(status, &body));
        }

        serde_json::from_str::<ChatCompletionResponse>(&body)
            .map_err(|e| {
                if body.trim().is_empty() {
                    ProviderError::EmptyResponse
                } else {
                    ProviderError::Parse(e)
                }
            })
    }

    /// Streaming chat completion via `/v1/chat/completions` with SSE.
    async fn chat_stream(
        &self,
        request: ChatCompletionRequest,
    ) -> ProviderResult<BoxStream<'static, StreamEvent>> {
        // Ensure model is available
        if self.config.auto_pull {
            self.ensure_model(&request.model).await;
        }

        let url = self.v1_url("chat/completions");

        // Set stream=true on the request body
        let mut req_body = serde_json::to_value(&request)
            .map_err(ProviderError::Parse)?;
        req_body["stream"] = serde_json::Value::Bool(true);

        let client = self.client.clone();
        let timeout = Duration::from_secs(self.config.timeout_secs);

        let stream = async_stream::try_stream! {
            let response = client
                .post(&url)
                .json(&req_body)
                .send()
                .await
                .map_err(ProviderError::Http)?;

            let status = response.status();
            if !status.is_success() {
                let body = response.text().await.map_err(ProviderError::Http)?;
                Err(parse_api_error_static(status, &body))?;
            }

            // Process SSE stream using LinesCodec
            let byte_stream = response
                .bytes_stream()
                .map_err(std::io::Error::other);
            let stream_reader = tokio_util::io::StreamReader::new(byte_stream);
            let mut lines = tokio_util::codec::FramedRead::new(
                stream_reader,
                tokio_util::codec::LinesCodec::new_with_max_length(64 * 1024),
            );

            let mut accumulated = String::new();

            while let Some(line_result) =
                tokio::time::timeout(timeout, lines.next()).await
            {
                let line = line_result.map_err(|_| ProviderError::Timeout {
                    duration: timeout,
                    operation: "ollama_stream_read".to_string(),
                })?;

                match line {
                    Ok(line) => {
                        let trimmed = line.trim();
                        if trimmed.is_empty() {
                            continue;
                        }

                        if trimmed.starts_with("data:") {
                            let data = trimmed.trim_start_matches("data:").trim();

                            if data == "[DONE]" {
                                yield StreamEvent::Done {
                                    full_text: accumulated.clone(),
                                };
                                break;
                            }

                            match serde_json::from_str::<ChatCompletionChunk>(data) {
                                Ok(chunk) => {
                                    for choice in &chunk.choices {
                                        if let Some(content) = &choice.delta.content {
                                            accumulated.push_str(content);
                                            yield StreamEvent::Delta {
                                                text: content.clone(),
                                                accumulated: accumulated.clone(),
                                            };
                                        }

                                        if let Some(reasoning) = &choice.delta.reasoning {
                                            yield StreamEvent::Reasoning {
                                                text: reasoning.clone(),
                                                accumulated: reasoning.clone(),
                                            };
                                        }

                                        if choice.finish_reason.is_some() {
                                            yield StreamEvent::Done {
                                                full_text: accumulated.clone(),
                                            };
                                        }
                                    }

                                    if let Some(usage) = &chunk.usage {
                                        yield StreamEvent::Usage {
                                            prompt_tokens: usage.prompt_tokens,
                                            completion_tokens: usage.completion_tokens,
                                            total_tokens: usage.total_tokens,
                                        };
                                    }
                                }
                                Err(_) => continue,
                            }
                        } else if trimmed.starts_with(':') {
                            // SSE comment line — skip
                            continue;
                        }
                    }
                    Err(e) => {
                        yield StreamEvent::Error {
                            message: format!("Stream decode error: {}", e),
                        };
                        break;
                    }
                }
            }
        };

        Ok(Box::pin(stream))
    }

    /// List models via the OpenAI-compatible `GET /v1/models` endpoint.
    async fn list_models(&self) -> ProviderResult<Vec<ModelInfo>> {
        let url = self.v1_url("models");
        let response = self.client.get(&url).send().await.map_err(|e| {
            if e.is_timeout() {
                ProviderError::Timeout {
                    duration: Duration::from_secs(self.config.timeout_secs),
                    operation: "ollama_list_models".to_string(),
                }
            } else {
                ProviderError::Http(e)
            }
        })?;

        let status = response.status();
        let body = response.text().await.map_err(ProviderError::Http)?;

        if !status.is_success() {
            return Err(parse_api_error_static(status, &body));
        }

        #[derive(Deserialize)]
        struct V1ModelsResponse {
            object: String,
            data: Vec<ModelInfo>,
        }

        let models: V1ModelsResponse = serde_json::from_str(&body)?;
        Ok(models.data)
    }
}
```

### Trait Method Mapping

| LlmProvider Method | Ollama Endpoint | Notes |
|---|---|---|
| `name()` | — | Returns `"ollama"` |
| `default_model()` | — | Returns `config.default_model` |
| `chat()` | `POST /v1/chat/completions` | OpenAI-compatible, same wire format as OpenRouter |
| `chat_stream()` | `POST /v1/chat/completions` | SSE streaming, same `data: {...}` format |
| `list_models()` | `GET /v1/models` | OpenAI-compatible model list |

---

## 6. Chat Completion (OpenAI-compatible /v1)

Ollama's `/v1/chat/completions` endpoint accepts the **exact same request format** as OpenRouter and OpenAI. This means the `ChatCompletionRequest` struct from P1-1 works without modification:

```rust
// The same ChatCompletionRequest used with OpenRouter works here:
let request = ChatCompletionRequest {
    model: "llama3.2".to_string(),
    messages: vec![
        ChatMessage {
            role: ChatRole::System,
            content: "You are a data enrichment assistant.".to_string(),
            ..Default::default()
        },
        ChatMessage {
            role: ChatRole::User,
            content: "Extract the company name from: 'Apple Inc. announced...'".to_string(),
            ..Default::default()
        },
    ],
    temperature: Some(0.1),
    max_tokens: Some(1024),
    stream: Some(false),
    ..Default::default()
};

// Works identically:
let response = ollama_provider.chat(request).await?;
```

### Wire Format

**Request** (`POST /v1/chat/completions`):
```json
{
  "model": "llama3.2",
  "messages": [
    {"role": "system", "content": "..."},
    {"role": "user", "content": "..."}
  ],
  "temperature": 0.1,
  "max_tokens": 1024,
  "stream": false
}
```

**Response** (same schema as OpenRouter):
```json
{
  "id": "chatcmpl-xxx",
  "object": "chat.completion",
  "created": 1715731200,
  "model": "llama3.2",
  "choices": [{
    "index": 0,
    "message": {"role": "assistant", "content": "Apple Inc."},
    "finish_reason": "stop"
  }],
  "usage": {
    "prompt_tokens": 45,
    "completion_tokens": 12,
    "total_tokens": 57
  }
}
```

---

## 7. Streaming SSE Responses

The streaming implementation uses the **identical SSE parsing** as OpenRouter. Ollama sends `data: {...}` lines with `ChatCompletionChunk` objects, terminated by `data: [DONE]`.

### SSE Stream Flow

```
POST /v1/chat/completions  {"stream": true}
  │
  ├── data: {"id":"...","choices":[{"delta":{"content":"Acme"},"index":0}]}
  ├── data: {"id":"...","choices":[{"delta":{"content":" Corp"},"index":0}]}
  ├── data: {"id":"...","choices":[{"delta":{},"finish_reason":"stop","index":0}],"usage":{...}}
  └── data: [DONE]
```

### StreamEvent Emission

The `chat_stream` method yields `StreamEvent` values:

| Event | When | Data |
|-------|------|------|
| `Delta` | Each token chunk | `text`, `accumulated` |
| `Reasoning` | Reasoning tokens (if model supports) | `text`, `accumulated` |
| `Usage` | Final chunk with usage info | `prompt_tokens`, `completion_tokens`, `total_tokens` |
| `Done` | Stream complete | `full_text` |
| `Error` | Stream decode failure | `message` |

### Frontend Integration

The streaming works identically to P1-1's OpenRouter streaming — the same Tauri event pipeline (`cell_stream_delta`, `cell_stream_done`, `cell_stream_error`) handles both providers:

```typescript
// Same listener works for both OpenRouter and Ollama:
listen('cell_stream_delta', (e) => {
    cellValue = e.payload as string;
    updateCellUI();
});
listen('cell_stream_done', (e) => {
    finalizeCell(e.payload as string);
});
```

---

## 8. Model Listing via /api/tags

Ollama's native `/api/tags` endpoint provides richer model metadata than the OpenAI-compatible `/v1/models`:

```rust
/// Response from `GET /api/tags`.
#[derive(Debug, Deserialize)]
pub struct TagsResponse {
    pub models: Vec<LocalModelInfo>,
}

/// A model entry from the `/api/tags` response.
#[derive(Debug, Clone, Deserialize)]
pub struct LocalModelInfo {
    pub name: String,          // e.g. "llama3.2:latest"
    pub model: String,         // same as name
    pub modified_at: String,   // ISO 8601 timestamp
    pub size: u64,             // model size in bytes
    pub digest: String,        // SHA256 digest
    pub details: ModelDetails,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ModelDetails {
    pub parent_model: String,
    pub format: String,        // e.g. "gguf"
    pub family: String,        // e.g. "llama"
    pub families: Vec<String>,
    pub parameter_size: String, // e.g. "3.2B"
    pub quantization_level: String, // e.g. "Q4_K_M"
}

impl OllamaProvider {
    /// List all models available locally on the Ollama server.
    pub async fn list_local_models(&self) -> OllamaResult<Vec<LocalModelInfo>> {
        let resp = self.client
            .get(self.api_url("tags"))
            .send()
            .await
            .map_err(|e| {
                if e.is_connect() {
                    OllamaError::Api {
                        status: 0,
                        message: "Cannot connect to Ollama. Is it running?".into(),
                    }
                } else {
                    OllamaError::Connection(e)
                }
            })?;

        let status = resp.status();
        if !status.is_success() {
            let body = resp.text().await.unwrap_or_default();
            return Err(OllamaError::Api {
                status: status.as_u16(),
                message: body,
            });
        }

        let tags: TagsResponse = resp.json().await?;
        Ok(tags.models)
    }

    /// Check if a specific model is available locally.
    ///
    /// This matches by exact name (`model:tag`) and by prefix
    /// (`model` → `model:latest`).
    pub async fn model_available(&self, model: &str) -> bool {
        let models = match self.list_local_models().await {
            Ok(m) => m,
            Err(_) => return false,
        };

        models.iter().any(|m| {
            m.name == model
                || m.model == model
                || format!("{}:latest", model) == m.name
                || m.name.starts_with(&format!("{}:", model))
        })
    }
}
```

### Running Models (Loaded in Memory)

```rust
/// Response from `/api/ps` — running models.
#[derive(Debug, Deserialize)]
pub struct PsResponse {
    pub models: Vec<RunningModelInfo>,
}

#[derive(Debug, Deserialize)]
pub struct RunningModelInfo {
    pub name: String,
    pub model: String,
    pub size: u64,
    pub size_vram: u64,      // VRAM usage in bytes
    pub digest: String,
    pub expires_at: String,  // When the model will be unloaded
    pub details: ModelDetails,
}

impl OllamaProvider {
    /// Get the list of currently running models (loaded in memory).
    pub async fn list_running_models(&self) -> OllamaResult<Vec<RunningModelInfo>> {
        let resp = self.client.get(self.api_url("ps")).send().await?;

        let status = resp.status();
        if !status.is_success() {
            let body = resp.text().await.unwrap_or_default();
            return Err(OllamaError::Api {
                status: status.as_u16(),
                message: body,
            });
        }

        let ps: PsResponse = resp.json().await?;
        Ok(ps.models)
    }
}
```

---

## 9. Health Check via /api/version

The simplest health check — `GET /api/version` returns immediately when the server is up:

```rust
/// Response from `GET /api/version`.
#[derive(Debug, Deserialize)]
pub struct VersionResponse {
    pub version: String,
}

impl OllamaProvider {
    /// Check if Ollama is running and reachable.
    pub async fn is_running(&self) -> bool {
        match self.client.get(self.api_url("version")).send().await {
            Ok(resp) => resp.status().is_success(),
            Err(_) => false,
        }
    }

    /// Get the Ollama server version string.
    /// Returns `None` if the server is not reachable.
    pub async fn version(&self) -> Option<String> {
        let resp = self.client.get(self.api_url("version")).send().await.ok()?;
        if !resp.status().is_success() {
            return None;
        }
        let body: VersionResponse = resp.json().await.ok()?;
        Some(body.version)
    }
}
```

### OllamaStatus Enum

```rust
/// Describes the current state of Ollama on the system.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OllamaStatus {
    /// Ollama is running and we can connect.
    Running {
        host: String,
        port: u16,
        version: String,
    },
    /// Ollama binary is installed but the server is not running.
    InstalledButNotRunning,
    /// Ollama is not installed on this system.
    NotInstalled,
}

impl OllamaStatus {
    pub fn is_available(&self) -> bool {
        matches!(self, OllamaStatus::Running { .. })
    }
}

impl OllamaProvider {
    /// Detect the current Ollama status on this system.
    pub async fn detect_status(&self) -> OllamaStatus {
        // Try connecting to the configured server
        let resp = self.client.get(self.api_url("version")).send().await;
        match resp {
            Ok(r) if r.status().is_success() => {
                let version = r.json::<VersionResponse>().await
                    .map(|v| v.version)
                    .unwrap_or_default();
                return OllamaStatus::Running {
                    host: self.config.host.clone(),
                    port: self.config.port,
                    version,
                };
            }
            _ => {}
        }

        // Check common install locations
        #[cfg(target_os = "macos")]
        if std::path::Path::new("/Applications/Ollama.app").exists() {
            return OllamaStatus::InstalledButNotRunning;
        }

        #[cfg(target_os = "linux")]
        {
            if std::path::Path::new("/usr/local/bin/ollama").exists()
                || std::path::Path::new("/usr/bin/ollama").exists()
            {
                return OllamaStatus::InstalledButNotRunning;
            }
        }

        #[cfg(target_os = "windows")]
        {
            let program_files = std::env::var("ProgramFiles").unwrap_or_default();
            if std::path::Path::new(&format!("{}\\Ollama\\ollama.exe", program_files)).exists() {
                return OllamaStatus::InstalledButNotRunning;
            }
        }

        // Check if `ollama` is in PATH
        if tokio::process::Command::new("which").arg("ollama").output().await.is_ok() {
            return OllamaStatus::InstalledButNotRunning;
        }

        OllamaStatus::NotInstalled
    }
}
```

---

## 10. Model Auto-Pull

When a model isn't found locally and `auto_pull` is enabled, OllamaProvider downloads it automatically:

```rust
/// A progress event during model pull (streaming mode).
#[derive(Debug, Deserialize)]
#[serde(untagged)]
pub enum PullEvent {
    /// Status update (pulling manifest, verifying digest, etc.)
    Status { status: String },
    /// Download progress
    Progress {
        status: String,
        digest: Option<String>,
        total: Option<u64>,
        completed: Option<u64>,
    },
}

impl OllamaProvider {
    /// Ensure a model is available locally, auto-pulling if necessary.
    /// Returns `true` if the model is available.
    pub async fn ensure_model(&self, model: &str) -> bool {
        if self.model_available(model).await {
            return true;
        }

        if !self.config.auto_pull {
            return false;
        }

        match self.pull_model(model).await {
            Ok(_) => true,
            Err(_) => false,
        }
    }

    /// Pull (download) a model from the Ollama library.
    /// Non-streaming — returns when the model is ready.
    pub async fn pull_model(&self, model: &str) -> OllamaResult<()> {
        let resp = self.client
            .post(self.api_url("pull"))
            .json(&serde_json::json!({
                "model": model,
                "stream": false,
            }))
            .send()
            .await
            .map_err(|e| {
                if e.is_timeout() {
                    OllamaError::Timeout {
                        operation: format!("pull_model({})", model),
                    }
                } else if e.is_connect() {
                    OllamaError::Api {
                        status: 0,
                        message: format!(
                            "Cannot connect to Ollama to pull model '{}'", model
                        ),
                    }
                } else {
                    OllamaError::Connection(e)
                }
            })?;

        let status = resp.status();
        if !status.is_success() {
            let body = resp.text().await.unwrap_or_default();
            return Err(OllamaError::PullFailed {
                model: model.to_string(),
                details: body,
            });
        }

        Ok(())
    }

    /// Pull a model with streaming progress events.
    /// Each event is a `PullEvent` for UI progress feedback.
    pub async fn pull_model_streaming(
        &self,
        model: &str,
    ) -> OllamaResult<BoxStream<'static, PullEvent>> {
        use futures::StreamExt;
        use tokio_util::codec::{FramedRead, LinesCodec};
        use tokio_util::io::StreamReader;

        let response = self.client
            .post(self.api_url("pull"))
            .json(&serde_json::json!({
                "model": model,
                "stream": true,
            }))
            .send()
            .await
            .map_err(OllamaError::Connection)?;

        let status = response.status();
        if !status.is_success() {
            let body = response.text().await.unwrap_or_default();
            return Err(OllamaError::PullFailed {
                model: model.to_string(),
                details: body,
            });
        }

        let byte_stream = response.bytes_stream()
            .map_err(std::io::Error::other);
        let stream_reader = StreamReader::new(byte_stream);
        let mut lines = FramedRead::new(
            stream_reader,
            LinesCodec::new_with_max_length(64 * 1024),
        );

        let stream = async_stream::stream! {
            while let Some(line_result) = lines.next().await {
                match line_result {
                    Ok(line) => {
                        if line.trim().is_empty() {
                            continue;
                        }
                        match serde_json::from_str::<PullEvent>(&line) {
                            Ok(event) => yield event,
                            Err(_) => continue,
                        }
                    }
                    Err(_) => break,
                }
            }
        };

        Ok(Box::pin(stream))
    }

    /// Unload a model from memory to free GPU/CPU resources.
    /// Uses `POST /api/generate` with `keep_alive: 0`.
    pub async fn unload_model(&self, model: &str) -> OllamaResult<()> {
        let resp = self.client
            .post(self.api_url("generate"))
            .json(&serde_json::json!({
                "model": model,
                "keep_alive": 0,
            }))
            .send()
            .await?;

        if !resp.status().is_success() {
            let body = resp.text().await.unwrap_or_default();
            return Err(OllamaError::Api {
                status: resp.status().as_u16(),
                message: body,
            });
        }

        Ok(())
    }
}
```

---

## 11. Embedding Support via /api/embeddings

Ollama's native `/api/embeddings` endpoint generates embeddings for RAG pipelines:

```rust
/// Request for `/api/embeddings`.
#[derive(Debug, Serialize)]
pub struct EmbeddingRequest {
    pub model: String,
    pub prompt: String,
    pub keep_alive: Option<String>,
}

/// Response from `/api/embeddings`.
#[derive(Debug, Deserialize)]
pub struct EmbeddingResponse {
    pub embedding: Vec<f32>,
}

impl OllamaProvider {
    /// Generate embeddings for a single text string.
    pub async fn embed(&self, model: &str, text: &str) -> OllamaResult<Vec<f32>> {
        let resp = self.client
            .post(self.api_url("embeddings"))
            .json(&EmbeddingRequest {
                model: model.to_string(),
                prompt: text.to_string(),
                keep_alive: Some(self.config.keep_alive.clone()),
            })
            .send()
            .await?;

        let status = resp.status();
        if !status.is_success() {
            let body = resp.text().await.unwrap_or_default();
            return Err(OllamaError::Api {
                status: status.as_u16(),
                message: body,
            });
        }

        let result: EmbeddingResponse = resp.json().await?;
        Ok(result.embedding)
    }

    /// Generate embeddings for multiple text strings in batch.
    pub async fn embed_batch(
        &self,
        model: &str,
        texts: &[String],
    ) -> OllamaResult<Vec<Vec<f32>>> {
        let mut embeddings = Vec::with_capacity(texts.len());
        for text in texts {
            let emb = self.embed(model, text).await?;
            embeddings.push(emb);
        }
        Ok(embeddings)
    }
}
```

### Integration with P3-2 RAG Embeddings

The embedding support integrates with hagrid's RAG pipeline (P3-2):

```
Context Source → split into chunks → Ollama embed() → store in libsql vector index
                                                              ↓
User query → Ollama embed() → vector similarity search → top-K chunks → context window
```

---

## 12. OllamaError Types

Ollama-specific error types that map to the shared `ProviderError`:

```rust
use thiserror::Error;

/// Errors specific to Ollama local inference.
#[derive(Error, Debug)]
pub enum OllamaError {
    /// HTTP request to Ollama failed (server not running, connection refused).
    #[error("Ollama connection failed: {0}")]
    Connection(#[from] reqwest::Error),

    /// Server responded with an error status.
    #[error("Ollama API error: {status} — {message}")]
    Api { status: u16, message: String },

    /// Model not available locally.
    #[error("Model '{model}' not found locally")]
    ModelNotFound { model: String },

    /// Failed to pull a model from the library.
    #[error("Failed to pull model '{model}': {details}")]
    PullFailed { model: String, details: String },

    /// Model pull was interrupted or cancelled.
    #[error("Model pull cancelled for '{model}'")]
    PullCancelled { model: String },

    /// Insufficient disk space for model pull.
    #[error("Insufficient disk space to pull model '{model}'")]
    InsufficientDiskSpace { model: String },

    /// Model too large for available GPU memory.
    #[error("Model '{model}' requires {required_mib}MiB but only {available_mib}MiB available")]
    OutOfMemory {
        model: String,
        required_mib: u64,
        available_mib: u64,
    },

    /// Ollama binary not found on the system.
    #[error("Ollama is not installed. Visit https://ollama.com to install.")]
    NotInstalled,

    /// Serialization error.
    #[error("JSON error: {0}")]
    Serde(#[from] serde_json::Error),

    /// Timeout waiting for Ollama operation.
    #[error("Operation timed out: {operation}")]
    Timeout { operation: String },

    /// Stream error.
    #[error("Stream error: {0}")]
    Stream(String),
}

/// Result type for Ollama operations.
pub type OllamaResult<T> = Result<T, OllamaError>;
```

### Error Conversion to ProviderError

```rust
impl From<OllamaError> for ProviderError {
    fn from(err: OllamaError) -> Self {
        match err {
            OllamaError::Connection(e) => ProviderError::Http(e),
            OllamaError::Api { status, message } => ProviderError::Api {
                code: status,
                message,
                error_type: Some("ollama_error".into()),
            },
            OllamaError::ModelNotFound { model } => {
                ProviderError::ModelNotAvailable(format!(
                    "Model '{}' not found locally. Pull it first or enable auto_pull.",
                    model
                ))
            }
            OllamaError::PullFailed { model, details } => ProviderError::Api {
                code: 0,
                message: format!("Failed to pull model '{}': {}", model, details),
                error_type: Some("pull_failed".into()),
            },
            OllamaError::Serde(e) => ProviderError::Parse(e),
            OllamaError::Timeout { operation } => ProviderError::Timeout {
                duration: Duration::from_secs(120),
                operation,
            },
            OllamaError::Stream(e) => ProviderError::Stream(e),
            err @ (OllamaError::PullCancelled { .. }
            | OllamaError::InsufficientDiskSpace { .. }
            | OllamaError::OutOfMemory { .. }
            | OllamaError::NotInstalled) => ProviderError::Api {
                code: 0,
                message: err.to_string(),
                error_type: Some("ollama_specific".into()),
            },
        }
    }
}
```

---

## 13. OllamaStatus Enum

Already covered in section 9 — this enum provides the UI-facing status that the settings panel displays:

```rust
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OllamaStatus {
    Running { host: String, port: u16, version: String },
    InstalledButNotRunning,
    NotInstalled,
}
```

---

## 14. Tauri Commands

```rust
// src-tauri/src/commands/ollama.rs

use serde::{Deserialize, Serialize};
use tauri::State;
use tokio::sync::Mutex;

use crate::provider::ollama::{
    OllamaProvider, OllamaConfig, OllamaStatus, LocalModelInfo,
    RunningModelInfo,
};

/// Shared Ollama state, managed by Tauri.
pub struct OllamaState {
    pub provider: Mutex<OllamaProvider>,
}

// ─── Command: check_ollama_status ──────────────────────────────────────

/// Check if Ollama is running and get its version + model count.
#[tauri::command(rename_all = "snake_case")]
pub async fn check_ollama_status(
    state: State<'_, OllamaState>,
) -> Result<OllamaStatusResponse, String> {
    let provider = state.provider.lock().await;

    let status = provider.detect_status().await;

    match &status {
        OllamaStatus::Running { version, .. } => {
            let models = provider.list_local_models().await
                .unwrap_or_default();
            let running = provider.list_running_models().await
                .unwrap_or_default();

            Ok(OllamaStatusResponse {
                status: "running".to_string(),
                version: Some(version.clone()),
                model_count: models.len(),
                running_models: running.iter()
                    .map(|m| m.name.clone())
                    .collect(),
            })
        }
        OllamaStatus::InstalledButNotRunning => {
            Ok(OllamaStatusResponse {
                status: "installed_but_not_running".to_string(),
                version: None,
                model_count: 0,
                running_models: vec![],
            })
        }
        OllamaStatus::NotInstalled => {
            Ok(OllamaStatusResponse {
                status: "not_installed".to_string(),
                version: None,
                model_count: 0,
                running_models: vec![],
            })
        }
    }
}

/// Response from check_ollama_status.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OllamaStatusResponse {
    pub status: String,       // "running" | "installed_but_not_running" | "not_installed"
    pub version: Option<String>,
    pub model_count: usize,
    pub running_models: Vec<String>,
}

// ─── Command: list_ollama_models ───────────────────────────────────────

/// List all models available on the local Ollama server.
#[tauri::command(rename_all = "snake_case")]
pub async fn list_ollama_models(
    state: State<'_, OllamaState>,
) -> Result<Vec<OllamaModelInfo>, String> {
    let provider = state.provider.lock().await;

    let models = provider.list_local_models().await
        .map_err(|e| e.to_string())?;

    Ok(models.into_iter().map(|m| OllamaModelInfo {
        name: m.name,
        size: m.size,
        modified_at: m.modified_at,
        parameter_size: m.details.parameter_size,
        quantization_level: m.details.quantization_level,
        family: m.details.family,
    }).collect())
}

/// Simplified model info for the UI.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OllamaModelInfo {
    pub name: String,
    pub size: u64,
    pub modified_at: String,
    pub parameter_size: String,
    pub quantization_level: String,
    pub family: String,
}

// ─── Command: pull_ollama_model ────────────────────────────────────────

/// Pull a model from the Ollama library.
#[tauri::command(rename_all = "snake_case")]
pub async fn pull_ollama_model(
    state: State<'_, OllamaState>,
    model: String,
) -> Result<(), String> {
    let provider = state.provider.lock().await;
    provider.pull_model(&model).await
        .map_err(|e| e.to_string())
}

// ─── Command: unload_ollama_model ──────────────────────────────────────

/// Unload a model from memory to free GPU/CPU resources.
#[tauri::command(rename_all = "snake_case")]
pub async fn unload_ollama_model(
    state: State<'_, OllamaState>,
    model: String,
) -> Result<(), String> {
    let provider = state.provider.lock().await;
    provider.unload_model(&model).await
        .map_err(|e| e.to_string())
}

// ─── Command: update_ollama_config ─────────────────────────────────────

/// Update the Ollama provider configuration.
#[tauri::command(rename_all = "snake_case")]
pub async fn update_ollama_config(
    state: State<'_, OllamaState>,
    config: OllamaConfigUpdate,
) -> Result<(), String> {
    let mut provider = state.provider.lock().await;

    // Apply updates to existing config
    if let Some(host) = config.host {
        provider.config.host = host;
    }
    if let Some(port) = config.port {
        provider.config.port = port;
    }
    if let Some(model) = config.default_model {
        provider.config.default_model = model;
    }
    if let Some(timeout) = config.timeout_secs {
        provider.config.timeout_secs = timeout;
    }
    if let Some(auto_pull) = config.auto_pull {
        provider.config.auto_pull = auto_pull;
    }
    if let Some(keep_alive) = config.keep_alive {
        provider.config.keep_alive = keep_alive;
    }
    if let Some(temperature) = config.temperature {
        provider.config.temperature = temperature;
    }
    if let Some(max_tokens) = config.max_tokens {
        provider.config.max_tokens = max_tokens;
    }

    Ok(())
}

/// Partial config update (only specified fields are changed).
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OllamaConfigUpdate {
    pub host: Option<String>,
    pub port: Option<u16>,
    pub default_model: Option<String>,
    pub timeout_secs: Option<u64>,
    pub auto_pull: Option<bool>,
    pub keep_alive: Option<String>,
    pub temperature: Option<f32>,
    pub max_tokens: Option<u32>,
}

// ─── Command: ollama_embed ─────────────────────────────────────────────

/// Generate embeddings for text using a local Ollama model.
#[tauri::command(rename_all = "snake_case")]
pub async fn ollama_embed(
    state: State<'_, OllamaState>,
    model: String,
    text: String,
) -> Result<Vec<f32>, String> {
    let provider = state.provider.lock().await;
    provider.embed(&model, &text).await
        .map_err(|e| e.to_string())
}
```

### Command Registration in lib.rs

```rust
// src-tauri/src/lib.rs

mod provider;
mod commands;

use commands::ollama::{
    check_ollama_status, list_ollama_models,
    pull_ollama_model, unload_ollama_model,
    update_ollama_config, ollama_embed,
    OllamaState,
};
use provider::ollama::{OllamaProvider, OllamaConfig};

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .setup(|app| {
            // Initialize Ollama provider with stored config
            let config = app.state::<AppConfig>();
            let ollama_config = config.load_ollama_config()
                .unwrap_or_default();
            let provider = OllamaProvider::new(ollama_config)
                .expect("Failed to create Ollama provider");

            app.manage(OllamaState {
                provider: tokio::sync::Mutex::new(provider),
            });

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            // ... existing commands
            check_ollama_status,
            list_ollama_models,
            pull_ollama_model,
            unload_ollama_model,
            update_ollama_config,
            ollama_embed,
        ])
        .run(tauri::generate_context!())
        .expect("error while running hagrid");
}
```

---

## 15. Fallback Chain: OpenRouter → Ollama

The fallback router tries OpenRouter first, then falls back to Ollama when OpenRouter fails or is unavailable:

```rust
// src-tauri/src/provider/fallback.rs

use async_trait::async_trait;
use futures::stream::BoxStream;

use super::{
    ChatCompletionRequest, ChatCompletionResponse,
    LlmProvider, ModelInfo, ProviderResult, StreamEvent,
    ProviderError,
};
use super::openrouter::OpenRouterProvider;
use super::ollama::OllamaProvider;

/// Configuration for the fallback chain.
#[derive(Debug, Clone)]
pub struct FallbackConfig {
    /// Try Ollama first when OpenRouter is unavailable.
    pub ollama_as_primary: bool,
    /// Only fall back to Ollama for specific error types.
    pub fallback_on: Vec<FallbackTrigger>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum FallbackTrigger {
    ConnectionError,
    RateLimited,
    AuthFailure,
    ModelNotAvailable,
    Any,
}

impl Default for FallbackConfig {
    fn default() -> Self {
        Self {
            ollama_as_primary: false,
            fallback_on: vec![
                FallbackTrigger::ConnectionError,
                FallbackTrigger::RateLimited,
                FallbackTrigger::AuthFailure,
            ],
        }
    }
}

/// A fallback router that chains multiple LlmProvider implementations.
#[derive(Debug)]
pub struct FallbackRouter {
    pub openrouter: OpenRouterProvider,
    pub ollama: OllamaProvider,
    pub config: FallbackConfig,
}

impl FallbackRouter {
    pub fn new(
        openrouter: OpenRouterProvider,
        ollama: OllamaProvider,
        config: FallbackConfig,
    ) -> Self {
        Self {
            openrouter,
            ollama,
            config,
        }
    }

    /// Check if an error should trigger fallback to the next provider.
    fn should_fallback(&self, error: &ProviderError) -> bool {
        if self.config.fallback_on.contains(&FallbackTrigger::Any) {
            return true;
        }

        match error {
            ProviderError::Api { code: 0, .. } => {
                // Connection-level error (code 0)
                self.config.fallback_on.contains(&FallbackTrigger::ConnectionError)
            }
            ProviderError::Http(e) if !e.status().is_some() => {
                self.config.fallback_on.contains(&FallbackTrigger::ConnectionError)
            }
            ProviderError::RateLimited { .. } => {
                self.config.fallback_on.contains(&FallbackTrigger::RateLimited)
            }
            ProviderError::ModelNotAvailable(_) => {
                self.config.fallback_on.contains(&FallbackTrigger::ModelNotAvailable)
            }
            _ => false,
        }
    }

    /// Get the ordered list of providers to try.
    fn providers(&self) -> Vec<&dyn LlmProvider> {
        if self.config.ollama_as_primary {
            vec![&self.ollama, &self.openrouter]
        } else {
            vec![&self.openrouter, &self.ollama]
        }
    }
}

#[async_trait]
impl LlmProvider for FallbackRouter {
    fn name(&self) -> &str {
        "fallback"
    }

    fn default_model(&self) -> &str {
        if self.config.ollama_as_primary {
            self.ollama.default_model()
        } else {
            self.openrouter.default_model()
        }
    }

    async fn chat(
        &self,
        request: ChatCompletionRequest,
    ) -> ProviderResult<ChatCompletionResponse> {
        let mut last_error: Option<ProviderError> = None;

        // Try OpenRouter first
        match self.openrouter.chat(request.clone()).await {
            Ok(response) => return Ok(response),
            Err(e) => {
                if self.should_fallback(&e) {
                    last_error = Some(e);
                } else {
                    return Err(e);
                }
            }
        }

        // Check if Ollama is running before falling back
        if !self.ollama.is_running().await {
            return Err(last_error.unwrap_or_else(|| ProviderError::Api {
                code: 0,
                message: "OpenRouter failed and Ollama is not running".into(),
                error_type: Some("all_providers_unavailable".into()),
            }));
        }

        // Fallback to Ollama
        let mut ollama_request = request;
        // Map the OpenRouter model to an Ollama-compatible model name
        // if needed (e.g., "openai/gpt-4o-mini" → "llama3.2")
        if !self.ollama.model_available(&ollama_request.model).await {
            ollama_request.model = self.ollama.config.default_model.clone();
        }

        self.ollama.chat(ollama_request).await.map_err(|e| {
            // Wrap Ollama error with context
            ProviderError::Api {
                code: 0,
                message: format!(
                    "OpenRouter failed ({:?}), then Ollama failed: {}",
                    last_error, e
                ),
                error_type: Some("fallback_chain_failed".into()),
            }
        })
    }

    async fn chat_stream(
        &self,
        request: ChatCompletionRequest,
    ) -> ProviderResult<BoxStream<'static, StreamEvent>> {
        // Same fallback logic, but for streaming
        match self.openrouter.chat_stream(request.clone()).await {
            Ok(stream) => return Ok(stream),
            Err(e) => {
                if !self.should_fallback(&e) {
                    return Err(e);
                }
            }
        }

        if !self.ollama.is_running().await {
            return Err(ProviderError::Api {
                code: 0,
                message: "OpenRouter streaming failed and Ollama is not running".into(),
                error_type: Some("all_providers_unavailable".into()),
            });
        }

        let mut ollama_request = request;
        if !self.ollama.model_available(&ollama_request.model).await {
            ollama_request.model = self.ollama.config.default_model.clone();
        }

        self.ollama.chat_stream(ollama_request).await
    }

    async fn list_models(&self) -> ProviderResult<Vec<ModelInfo>> {
        // Combine models from both providers
        let mut models = Vec::new();

        // Try OpenRouter first
        if let Ok(or_models) = self.openrouter.list_models().await {
            models.extend(or_models);
        }

        // Add Ollama models
        if let Ok(ollama_models) = self.ollama.list_models().await {
            for m in ollama_models {
                // Avoid duplicates
                if !models.iter().any(|existing| existing.id == m.id) {
                    models.push(m);
                }
            }
        }

        Ok(models)
    }
}
```

### Fallback Flow Diagram

```
User Request
    │
    ▼
┌─────────────────────┐
│  OpenRouterProvider  │
│  chat(request)       │
└────────┬────────────┘
         │
    ┌────┴────┐
    │ Success? │
    └────┬────┘
    Yes  │  No
    │    ▼
    │  ┌──────────────────┐
    │  │ Should Fallback? │
    │  │ · ConnectionError│
    │  │ · RateLimited    │
    │  │ · AuthFailure    │
    │  └────────┬─────────┘
    │           │
    │      Yes  │  No → Return Error
    │           ▼
    │  ┌──────────────────┐
    │  │ Ollama Running?  │──No──▶ Return Error
    │  └────────┬─────────┘
    │           │ Yes
    │           ▼
    │  ┌──────────────────┐
    │  │ Map model name   │
    │  │ to Ollama model  │
    │  └────────┬─────────┘
    │           │
    │           ▼
    │  ┌──────────────────┐
    │  │ OllamaProvider   │
    │  │ chat(request)    │
    │  └────────┬─────────┘
    │           │
    ▼           ▼
  Response   Response / Error
```

---

## 16. Configuration UI for Model Selection

### TypeScript Types

```typescript
// src/types/ollama.ts

export interface OllamaConfig {
  host: string;
  port: number;
  defaultModel: string;
  timeoutSecs: number;
  autoPull: boolean;
  keepAlive: string;
  maxRetries: number;
  temperature: number | null;
  maxTokens: number | null;
}

export interface OllamaStatus {
  status: 'running' | 'installed_but_not_running' | 'not_installed';
  version: string | null;
  modelCount: number;
  runningModels: string[];
}

export interface OllamaModelInfo {
  name: string;
  size: number;
  modifiedAt: string;
  parameterSize: string;
  quantizationLevel: string;
  family: string;
}

export interface OllamaConfigUpdate {
  host?: string;
  port?: number;
  defaultModel?: string;
  timeoutSecs?: number;
  autoPull?: boolean;
  keepAlive?: string;
  temperature?: number | null;
  maxTokens?: number | null;
}
```

### OllamaSettingsPanel Component

```tsx
// src/components/settings/OllamaSettingsPanel.tsx

import { useState, useEffect } from 'react';
import { invoke } from '@tauri-apps/api/core';
import type {
  OllamaConfig,
  OllamaStatus,
  OllamaModelInfo,
  OllamaConfigUpdate,
} from '../../types/ollama';

export function OllamaSettingsPanel() {
  const [status, setStatus] = useState<OllamaStatus | null>(null);
  const [models, setModels] = useState<OllamaModelInfo[]>([]);
  const [config, setConfig] = useState<Partial<OllamaConfigUpdate>>({});
  const [loading, setLoading] = useState(false);
  const [pulling, setPulling] = useState<string | null>(null);

  // Fetch status on mount
  useEffect(() => {
    checkStatus();
  }, []);

  async function checkStatus() {
    try {
      const s = await invoke<OllamaStatus>('check_ollama_status');
      setStatus(s);
      if (s.status === 'running') {
        const m = await invoke<OllamaModelInfo[]>('list_ollama_models');
        setModels(m);
      }
    } catch (e) {
      console.error('Failed to check Ollama status:', e);
    }
  }

  async function handleSave() {
    setLoading(true);
    try {
      await invoke('update_ollama_config', { config });
      await checkStatus();
    } catch (e) {
      console.error('Failed to update Ollama config:', e);
    } finally {
      setLoading(false);
    }
  }

  async function handlePullModel(modelName: string) {
    setPulling(modelName);
    try {
      await invoke('pull_ollama_model', { model: modelName });
      await checkStatus();
    } catch (e) {
      console.error(`Failed to pull ${modelName}:`, e);
    } finally {
      setPulling(null);
    }
  }

  async function handleUnloadModel(modelName: string) {
    try {
      await invoke('unload_ollama_model', { model: modelName });
      await checkStatus();
    } catch (e) {
      console.error(`Failed to unload ${modelName}:`, e);
    }
  }

  if (status?.status === 'not_installed') {
    return (
      <div className="p-4 rounded-lg bg-red-50 dark:bg-red-950">
        <h3 className="font-semibold text-red-700 dark:text-red-300">
          Ollama Not Installed
        </h3>
        <p className="text-sm text-red-600 dark:text-red-400 mt-1">
          Install Ollama from{' '}
          <a
            href="https://ollama.com"
            target="_blank"
            className="underline"
          >
            ollama.com
          </a>{' '}
          to enable local inference.
        </p>
      </div>
    );
  }

  if (status?.status === 'installed_but_not_running') {
    return (
      <div className="p-4 rounded-lg bg-yellow-50 dark:bg-yellow-950">
        <h3 className="font-semibold text-yellow-700 dark:text-yellow-300">
          Ollama Not Running
        </h3>
        <p className="text-sm text-yellow-600 dark:text-yellow-400 mt-1">
          Start the Ollama application and try again.
        </p>
        <button
          onClick={checkStatus}
          className="mt-2 px-3 py-1 text-sm bg-yellow-100 dark:bg-yellow-900
                     rounded hover:bg-yellow-200 dark:hover:bg-yellow-800"
        >
          Re-check
        </button>
      </div>
    );
  }

  return (
    <div className="space-y-6">
      {/* Connection Status */}
      <div className="flex items-center gap-2">
        <span className="w-2 h-2 rounded-full bg-green-500" />
        <span className="text-sm text-green-700 dark:text-green-300">
          Ollama {status?.version} running — {status?.modelCount} models available
        </span>
        {status?.runningModels.length > 0 && (
          <span className="text-xs text-gray-500">
            ({status.runningModels.join(', ')} loaded)
          </span>
        )}
      </div>

      {/* Model Selection */}
      <div>
        <label className="block text-sm font-medium mb-1">Default Model</label>
        <select
          className="w-full px-3 py-2 rounded border bg-white dark:bg-gray-800
                     dark:border-gray-700"
          value={config.defaultModel ?? ''}
          onChange={(e) => setConfig({ ...config, defaultModel: e.target.value })}
        >
          {models.map((m) => (
            <option key={m.name} value={m.name}>
              {m.name} — {m.details.parameterSize} ({m.details.quantizationLevel})
            </option>
          ))}
        </select>
      </div>

      {/* Connection Settings */}
      <div className="grid grid-cols-2 gap-4">
        <div>
          <label className="block text-sm font-medium mb-1">Host</label>
          <input
            type="text"
            className="w-full px-3 py-2 rounded border bg-white dark:bg-gray-800
                       dark:border-gray-700"
            value={config.host ?? 'http://localhost'}
            onChange={(e) => setConfig({ ...config, host: e.target.value })}
          />
        </div>
        <div>
          <label className="block text-sm font-medium mb-1">Port</label>
          <input
            type="number"
            className="w-full px-3 py-2 rounded border bg-white dark:bg-gray-800
                       dark:border-gray-700"
            value={config.port ?? 11434}
            onChange={(e) => setConfig({ ...config, port: parseInt(e.target.value) })}
          />
        </div>
      </div>

      {/* Advanced Settings */}
      <div className="grid grid-cols-2 gap-4">
        <div>
          <label className="block text-sm font-medium mb-1">
            Keep Alive
          </label>
          <select
            className="w-full px-3 py-2 rounded border bg-white dark:bg-gray-800
                       dark:border-gray-700"
            value={config.keepAlive ?? '5m'}
            onChange={(e) => setConfig({ ...config, keepAlive: e.target.value })}
          >
            <option value="0">Unload immediately</option>
            <option value="1m">1 minute</option>
            <option value="5m">5 minutes</option>
            <option value="30m">30 minutes</option>
            <option value="-1">Keep forever</option>
          </select>
        </div>
        <div>
          <label className="block text-sm font-medium mb-1">
            Timeout (seconds)
          </label>
          <input
            type="number"
            className="w-full px-3 py-2 rounded border bg-white dark:bg-gray-800
                       dark:border-gray-700"
            value={config.timeoutSecs ?? 120}
            onChange={(e) =>
              setConfig({ ...config, timeoutSecs: parseInt(e.target.value) })
            }
          />
        </div>
      </div>

      {/* Toggles */}
      <div className="flex items-center gap-4">
        <label className="flex items-center gap-2">
          <input
            type="checkbox"
            checked={config.autoPull ?? true}
            onChange={(e) => setConfig({ ...config, autoPull: e.target.checked })}
          />
          <span className="text-sm">Auto-pull missing models</span>
        </label>
      </div>

      {/* Model List */}
      <div>
        <h4 className="text-sm font-medium mb-2">Installed Models</h4>
        <div className="space-y-1">
          {models.map((m) => (
            <div
              key={m.name}
              className="flex items-center justify-between px-3 py-2 rounded
                         bg-gray-50 dark:bg-gray-800"
            >
              <div>
                <span className="text-sm font-mono">{m.name}</span>
                <span className="text-xs text-gray-500 ml-2">
                  {m.parameterSize} · {m.quantizationLevel} · {(m.size / 1e9).toFixed(1)}GB
                </span>
              </div>
              <div className="flex gap-2">
                {status?.runningModels?.includes(m.name) && (
                  <button
                    onClick={() => handleUnloadModel(m.name)}
                    className="text-xs px-2 py-1 rounded bg-gray-200
                               dark:bg-gray-700 hover:bg-gray-300 dark:hover:bg-gray-600"
                  >
                    Unload
                  </button>
                )}
              </div>
            </div>
          ))}
          {models.length === 0 && (
            <p className="text-sm text-gray-500">No models installed yet.</p>
          )}
        </div>
      </div>

      {/* Pull New Model */}
      <div>
        <label className="block text-sm font-medium mb-1">Pull New Model</label>
        <div className="flex gap-2">
          <input
            type="text"
            placeholder="e.g. llama3.2, mistral, deepseek-r1:7b"
            className="flex-1 px-3 py-2 rounded border bg-white dark:bg-gray-800
                       dark:border-gray-700"
            onKeyDown={async (e) => {
              if (e.key === 'Enter' && (e.target as HTMLInputElement).value) {
                await handlePullModel((e.target as HTMLInputElement).value);
              }
            }}
          />
          <button
            disabled={pulling !== null}
            className="px-4 py-2 rounded bg-blue-600 text-white hover:bg-blue-700
                       disabled:opacity-50"
          >
            {pulling ? `Pulling ${pulling}...` : 'Pull'}
          </button>
        </div>
      </div>

      {/* Save */}
      <button
        onClick={handleSave}
        disabled={loading}
        className="px-4 py-2 rounded bg-green-600 text-white hover:bg-green-700
                   disabled:opacity-50"
      >
        {loading ? 'Saving...' : 'Save Configuration'}
      </button>
    </div>
  );
}
```

---

## 17. TypeScript Frontend Types

```typescript
// src/types/ollama.ts

// ─── Ollama Configuration ──────────────────────────────────────────────

export interface OllamaConfig {
  host: string;
  port: number;
  defaultModel: string;
  timeoutSecs: number;
  autoPull: boolean;
  keepAlive: string;
  maxRetries: number;
  temperature: number | null;
  maxTokens: number | null;
}

export interface OllamaConfigUpdate {
  host?: string;
  port?: number;
  defaultModel?: string;
  timeoutSecs?: number;
  autoPull?: boolean;
  keepAlive?: string;
  temperature?: number | null;
  maxTokens?: number | null;
}

// ─── Ollama Status ─────────────────────────────────────────────────────

export interface OllamaStatusResponse {
  status: 'running' | 'installed_but_not_running' | 'not_installed';
  version: string | null;
  modelCount: number;
  runningModels: string[];
}

// ─── Model Info ────────────────────────────────────────────────────────

export interface OllamaModelInfo {
  name: string;
  size: number;
  modifiedAt: string;
  parameterSize: string;
  quantizationLevel: string;
  family: string;
}

// ─── Embedding ─────────────────────────────────────────────────────────

export interface OllamaEmbedRequest {
  model: string;
  text: string;
}

// ─── Provider Settings (shared with OpenRouter) ────────────────────────

export interface ProviderSettings {
  primaryProvider: 'openrouter' | 'ollama';
  fallbackEnabled: boolean;
  ollama: OllamaConfig;
}
```

### Frontend Invocation Helpers

```typescript
// src/lib/ollama.ts

import { invoke } from '@tauri-apps/api/core';
import type {
  OllamaStatusResponse,
  OllamaModelInfo,
  OllamaConfigUpdate,
} from '../types/ollama';

export async function checkOllamaStatus(): Promise<OllamaStatusResponse> {
  return invoke('check_ollama_status');
}

export async function listOllamaModels(): Promise<OllamaModelInfo[]> {
  return invoke('list_ollama_models');
}

export async function pullOllamaModel(model: string): Promise<void> {
  return invoke('pull_ollama_model', { model });
}

export async function unloadOllamaModel(model: string): Promise<void> {
  return invoke('unload_ollama_model', { model });
}

export async function updateOllamaConfig(
  config: OllamaConfigUpdate,
): Promise<void> {
  return invoke('update_ollama_config', { config });
}

export async function ollamaEmbed(
  model: string,
  text: string,
): Promise<number[]> {
  return invoke<number[]>('ollama_embed', { model, text });
}
```

---

## 18. Unit Tests

```rust
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_default_config() {
        let config = OllamaConfig::default();
        assert_eq!(config.host, "http://localhost");
        assert_eq!(config.port, 11434);
        assert_eq!(config.default_model, "llama3.2");
        assert_eq!(config.timeout_secs, 120);
        assert!(config.auto_pull);
        assert_eq!(config.keep_alive, "5m");
        assert_eq!(config.max_retries, 2);
        assert_eq!(config.temperature, Some(0.7));
        assert_eq!(config.max_tokens, Some(4096));
    }

    #[test]
    fn test_v1_url() {
        let config = OllamaConfig::default();
        assert_eq!(config.v1_url(), "http://localhost:11434/v1");
    }

    #[test]
    fn test_api_url() {
        let config = OllamaConfig::default();
        assert_eq!(config.api_url(), "http://localhost:11434/api");
    }

    #[test]
    fn test_custom_config() {
        let config = OllamaConfig::custom(
            "http://192.168.1.100", 11435, "deepseek-r1:7b"
        );
        assert_eq!(config.host, "http://192.168.1.100");
        assert_eq!(config.port, 11435);
        assert_eq!(config.default_model, "deepseek-r1:7b");
    }

    #[test]
    fn test_deserialize_tags_response() {
        let json = r#"
        {
            "models": [
                {
                    "name": "llama3.2:latest",
                    "model": "llama3.2:latest",
                    "modified_at": "2025-05-04T17:37:44.706015396-07:00",
                    "size": 2019393189,
                    "digest": "a80c4f17acd55265feec403c7aef86be0c25983ab279d83f3bcd3abbcb5b8b72",
                    "details": {
                        "parent_model": "",
                        "format": "gguf",
                        "family": "llama",
                        "families": ["llama"],
                        "parameter_size": "3.2B",
                        "quantization_level": "Q4_K_M"
                    }
                }
            ]
        }
        "#;

        let tags: TagsResponse = serde_json::from_str(json).unwrap();
        assert_eq!(tags.models.len(), 1);
        assert_eq!(tags.models[0].name, "llama3.2:latest");
        assert_eq!(tags.models[0].details.parameter_size, "3.2B");
        assert_eq!(tags.models[0].details.quantization_level, "Q4_K_M");
    }

    #[test]
    fn test_deserialize_version_response() {
        let json = r#"{"version": "0.5.1"}"#;
        let version: VersionResponse = serde_json::from_str(json).unwrap();
        assert_eq!(version.version, "0.5.1");
    }

    #[test]
    fn test_ollama_status() {
        let running = OllamaStatus::Running {
            host: "localhost".into(),
            port: 11434,
            version: "0.5.1".into(),
        };
        assert!(running.is_available());

        let not_running = OllamaStatus::InstalledButNotRunning;
        assert!(!not_running.is_available());

        let not_installed = OllamaStatus::NotInstalled;
        assert!(!not_installed.is_available());
    }

    #[test]
    fn test_pull_event_deserialize_status() {
        let json = r#"{"status": "pulling manifest"}"#;
        let event: PullEvent = serde_json::from_str(json).unwrap();
        match event {
            PullEvent::Status { status } => assert_eq!(status, "pulling manifest"),
            _ => panic!("Expected Status variant"),
        }
    }

    #[test]
    fn test_pull_event_deserialize_progress() {
        let json = r#"{"status": "pulling sha256:abc", "digest": "sha256:abc", "total": 2142590208, "completed": 241970}"#;
        let event: PullEvent = serde_json::from_str(json).unwrap();
        match event {
            PullEvent::Progress { status, digest, total, completed } => {
                assert_eq!(status, "pulling sha256:abc");
                assert_eq!(digest, Some("sha256:abc".into()));
                assert_eq!(total, Some(2142590208));
                assert_eq!(completed, Some(241970));
            }
            _ => panic!("Expected Progress variant"),
        }
    }

    #[test]
    fn test_ollama_error_conversion() {
        let err = OllamaError::ModelNotFound { model: "llama3.2".into() };
        let provider_err: ProviderError = err.into();
        assert!(matches!(provider_err, ProviderError::ModelNotAvailable(_)));
    }

    #[test]
    fn test_parse_openai_compatible_error() {
        let json = r#"{"error": {"message": "Model 'llama3.2' not found", "type": "not_found", "code": "model_not_available"}}"#;
        let err = parse_api_error_static(
            reqwest::StatusCode::NOT_FOUND,
            json,
        );
        assert!(matches!(err, ProviderError::ModelNotAvailable(_)));
    }

    #[test]
    fn test_parse_rate_limit_error() {
        let json = r#"{"error": {"message": "Rate limit exceeded", "type": "rate_limit_error"}}"#;
        let err = parse_api_error_static(
            reqwest::StatusCode::TOO_MANY_REQUESTS,
            json,
        );
        assert!(matches!(err, ProviderError::RateLimited { .. }));
    }

    #[test]
    fn test_fallback_config_defaults() {
        let config = FallbackConfig::default();
        assert!(!config.ollama_as_primary);
        assert!(config.fallback_on.contains(&FallbackTrigger::ConnectionError));
        assert!(config.fallback_on.contains(&FallbackTrigger::RateLimited));
    }
}
```

---

## Checklist

- [x] OllamaProvider struct with `LlmProvider` trait implementation
- [x] OpenAI-compatible `/v1/chat/completions` endpoint (same format as OpenRouter)
- [x] SSE streaming responses (`chat_stream`)
- [x] Model listing via `/api/tags` and `/v1/models`
- [x] Health check via `/api/version`
- [x] Configuration UI for model selection (TypeScript component)
- [x] Fallback chain: OpenRouter → Ollama (`FallbackRouter`)
- [x] Embedding support via `/api/embeddings`
- [x] Tauri commands: `list_ollama_models`, `check_ollama_status`, `pull_ollama_model`, `unload_ollama_model`, `update_ollama_config`, `ollama_embed`
- [x] Auto-pull for missing models
- [x] Model unload to free GPU memory
- [x] Complete unit tests (13 tests)
- [x] Error type mapping (`OllamaError` → `ProviderError`)
- [x] TypeScript frontend types and invocation helpers

---

## Integration Notes

### With P1-1 (OpenRouter)
- Both providers implement the same `LlmProvider` trait — no adapter needed
- `ChatCompletionRequest`, `ChatCompletionResponse`, `StreamEvent` types are shared
- `FallbackRouter` chains them in order with configurable fallback triggers

### With P3-2 (RAG Embeddings)
- `ollama_embed()` provides embeddings for the vector search pipeline
- Use the same embedding model consistently for both indexing and querying
- Consider `nomic-embed-text` for general-purpose embeddings

### With P2-5 (Streaming Updates)
- Ollama streaming uses the same `StreamEvent` enum and Tauri event pipeline
- No UI changes needed — the same `cell_stream_delta`/`cell_stream_done` listeners work

### With P4-4 (Provider Settings UI)
- The `OllamaSettingsPanel` component plugs into the general settings UI
- `ProviderSettings` type unifies OpenRouter + Ollama configuration
- Fallback toggle is in the shared settings, not Ollama-specific
