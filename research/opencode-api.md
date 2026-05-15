# OpenCode Go (OpenAI-Compatible) API — Integration Guide for Hagrid

## Overview

OpenCode Go is a high-performance inference gateway serving open-weight models. It exposes a **standard OpenAI-compatible API** at `https://opencode.ai/zen/go/v1`, meaning any existing OpenAI API client code works with zero or minimal changes.

- **Base URL**: `https://opencode.ai/zen/go/v1`
- **Auth**: Bearer token in `Authorization` header (standard OpenAI format)
- **Model format**: `opencode/<model-id>` (e.g. `opencode/deepseek-v4-flash`)
- **Env var**: `OPENCODE_API_KEY` (uses `sk-...` prefix, just like OpenAI)
- **API Compatibility**: Same HTTP method, JSON body schema, SSE streaming format as `api.openai.com/v1`

---

## 1. OpenCode Go REST Endpoints

### `POST /v1/chat/completions` — Chat Completion

**Request** (standard OpenAI format):

```json
{
  "model": "opencode/deepseek-v4-flash",
  "messages": [
    {"role": "system", "content": "You are a data enrichment assistant."},
    {"role": "user", "content": "Extract company name from: Acme Corp Inc."}
  ],
  "temperature": 0.3,
  "max_tokens": 1024,
  "stream": false,
  "response_format": {
    "type": "json_object"
  }
}
```

**Response** (non-streaming):

```json
{
  "id": "chatcmpl-abc123",
  "object": "chat.completion",
  "created": 1747234567,
  "model": "opencode/deepseek-v4-flash",
  "choices": [
    {
      "index": 0,
      "message": {
        "role": "assistant",
        "content": "{\"value\": \"Acme Corp Inc.\", \"confidence\": 0.98, \"source\": \"extracted_from_text\"}"
      },
      "finish_reason": "stop",
      "logprobs": null
    }
  ],
  "usage": {
    "prompt_tokens": 45,
    "completion_tokens": 32,
    "total_tokens": 77
  }
}
```

**Key fields:**

| Field | Type | Description |
|-------|------|-------------|
| `model` | `String` | Model ID with `opencode/` prefix |
| `messages` | `Vec<Message>` | Array of role/content objects |
| `stream` | `bool` | Enable SSE streaming |
| `max_tokens` | `u32` | Maximum tokens to generate |
| `temperature` | `f32` | Sampling temperature (0.0–2.0) |
| `top_p` | `f32` | Nucleus sampling |
| `response_format` | `Object` | JSON mode: `{ "type": "json_object" }` |
| `stop` | `String \| Vec<String>` | Stop sequences |
| `seed` | `u64` | Deterministic sampling seed |

**Authentication:**

```http
Authorization: Bearer sk-6as...txLG
Content-Type: application/json
```

### `GET /v1/models` — Model Listing

```json
{
  "object": "list",
  "data": [
    {
      "id": "opencode/deepseek-v4-flash",
      "object": "model",
      "created": 1747000000,
      "owned_by": "opencode"
    },
    {
      "id": "opencode/deepseek-v4-pro",
      "object": "model",
      "created": 1747000001,
      "owned_by": "opencode"
    }
  ]
}
```

---

## 2. Streaming Chat Completion with SSE

OpenCode Go uses standard **Server-Sent Events (SSE)** format, identical to OpenAI's streaming API.

### SSE Stream Format

```
data: {"id":"chatcmpl-...","object":"chat.completion.chunk","created":1747234567,"model":"opencode/deepseek-v4-flash","choices":[{"index":0,"delta":{"role":"assistant","content":""},"finish_reason":null}]}

data: {"id":"chatcmpl-...","object":"chat.completion.chunk","created":1747234567,"model":"opencode/deepseek-v4-flash","choices":[{"index":0,"delta":{"content":"{\\\"value\\\": \\\""},"finish_reason":null}]}

data: {"id":"chatcmpl-...","object":"chat.completion.chunk","created":1747234567,"model":"opencode/deepseek-v4-flash","choices":[{"index":0,"delta":{"content":"Acme"},"finish_reason":null}]}

data: [DONE]
```

### Chunk Structure

```rust
pub struct ChatCompletionChunk {
    pub id: String,                    // e.g. "chatcmpl-xxx"
    pub object: String,                // "chat.completion.chunk"
    pub created: i64,                  // Unix timestamp
    pub model: String,                 // e.g. "opencode/deepseek-v4-flash"
    pub choices: Vec<ChoiceStream>,    // Array of deltas (usually 1)
    pub usage: Option<Usage>,          // Only on final chunk (some providers)
}

pub struct ChoiceStream {
    pub index: u32,                    // Choice index (0 for single)
    pub delta: StreamDelta,            // The content delta
    pub finish_reason: Option<String>, // "stop", "length", null during stream
}

pub struct StreamDelta {
    pub role: Option<String>,          // "assistant" on first chunk only
    pub content: Option<String>,       // The text delta chunk (can be empty)
    pub reasoning: Option<String>,     // Reasoning/thinking tokens (deepseek-r1 style)
}
```

### SSE Parsing Rules

1. Lines starting with `data:` contain the payload
2. Trim the `data:` prefix and parse the remainder as JSON
3. `data: [DONE]` signals stream end
4. Lines starting with `:` are SSE comments — ignore them
5. Empty lines are separators — safe to skip
6. Some providers emit `usage` on the **final chunk** or as a separate non-delta chunk

### Rust SSE Parsing (reqwest + tokio_util)

```rust
use tokio_util::codec::{FramedRead, LinesCodec};
use tokio_util::io::StreamReader;

let response = client
    .post("https://opencode.ai/zen/go/v1/chat/completions")
    .header("Authorization", "Bearer sk-...")
    .json(&request_body)
    .send()
    .await?;

let byte_stream = response.bytes_stream().map_err(std::io::Error::other);
let stream_reader = StreamReader::new(byte_stream);
let mut lines = FramedRead::new(stream_reader, LinesCodec::new_with_max_length(65536));

while let Some(line_result) = lines.next().await {
    let line = line_result?;
    if line.trim().is_empty() { continue; }
    if !line.starts_with("data:") { continue; }

    let data = line.trim_start_matches("data:").trim();
    if data == "[DONE]" { break; }

    if let Ok(chunk) = serde_json::from_str::<ChatCompletionChunk>(data) {
        // Process chunk — extract delta.content fragments
    }
}
```

---

## 3. Provider Abstraction Pattern

### Common Trait for OpenAI-Compatible Providers

```rust
#[async_trait]
pub trait LlmProvider: Send + Sync {
    /// Provider display name
    fn name(&self) -> &str;

    /// Available models for this provider
    fn supported_models(&self) -> Vec<String>;

    /// Non-streaming chat completion
    async fn chat(
        &self,
        request: ProviderChatRequest,
    ) -> Result<ProviderChatResponse, ProviderError>;

    /// Streaming chat — yields text deltas
    async fn chat_stream(
        &self,
        request: ProviderChatRequest,
    ) -> Result<BoxStream<'static, StreamEvent>, ProviderError>;

    /// List models from the provider's API
    async fn list_models(&self) -> Result<Vec<ProviderModelInfo>, ProviderError>;
}
```

### Provider Implementations

| Provider | Base URL | Auth Header | Model Prefix | Notes |
|----------|----------|-------------|--------------|-------|
| **OpenCode Go** | `https://opencode.ai/zen/go/v1` | `Bearer $OPENCODE_API_KEY` | `opencode/` | Fast open-weight inference |
| **Together AI** | `https://api.together.xyz/v1` | `Bearer $TOGETHER_API_KEY` | `meta-llama/`, `mistralai/`, etc. | Good availability |
| **Groq** | `https://api.groq.com/openai/v1` | `Bearer $GROQ_API_KEY` | `llama3-`, `mixtral-`, etc. | Best latency |
| **Fireworks** | `https://api.fireworks.ai/inference/v1` | `Bearer $FIREWORKS_API_KEY` | `accounts/fireworks/` | Strong throughput |
| **Ollama** | `http://localhost:11434/v1` | None (key optional) | `llama3.2`, `qwen2.5`, etc. | Local only |
| **LM Studio** | `http://localhost:1234/v1` | None | Local model filename | Local only |

### ProviderConfig

```rust
/// Configuration for any OpenAI-compatible provider.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProviderConfig {
    /// Human-readable name (e.g. "opencode", "together", "groq")
    pub name: String,
    /// API base URL (e.g. "https://opencode.ai/zen/go/v1")
    pub base_url: String,
    /// API key (optional — Ollama/LM Studio don't need one)
    pub api_key: Option<String>,
    /// Default model ID for this provider
    pub default_model: String,
    /// Request timeout
    #[serde(default = "default_timeout")]
    pub timeout_secs: u64,
    /// Max retries on failure
    #[serde(default = "default_retries")]
    pub max_retries: u32,
}
```

---

## 4. Comparison: OpenRouter vs Direct OpenAI-Compatible Providers

| Aspect | OpenRouter | Direct (OpenCode Go, Together, etc.) |
|--------|-----------|--------------------------------------|
| **Models** | 300+ from 60+ providers | Single provider's models only |
| **Auth** | Single API key | Provider-specific API keys |
| **Cost** | Aggregated billing (pay per model) | Direct provider pricing |
| **Fallback** | Built-in provider fallback | Must implement fallback yourself |
| **Routing** | Route, Nitro, Floor shortcuts | N/A |
| **Structured Output** | Native JSON Schema support | JSON mode only (no schema enforcement) |
| **Streaming** | Standard SSE | Standard SSE |
| **Latency** | ~50ms overhead per call | Direct connection, lowest latency |
| **Reliability** | Auto-retry + fallback | Provider-dependent |
| **Configuration** | Complex (provider prefs, routing) | Simple (base_url + api_key) |

### When to Use Which for Hagrid

| Agent | Recommended Provider | Rationale |
|-------|--------------------|-----------|
| **Planner** | OpenRouter (Claude Sonnet 4) | Needs strongest reasoning, fallback critical |
| **Schema Resolver** | OpenRouter (GPT-4o mini) | Needs cost optimization + reliable structured output |
| **Batch Executor** | OpenCode Go (DeepSeek V4 Flash/Pro) | **Highest throughput, lowest latency.** Direct connection avoids OpenRouter overhead. Batch ops are tolerant of individual cell failures — retry on error. |
| **Validator** | OpenRouter (GPT-4o) | Needs quality + fallback for production-grade validation |
| **Local Fallback** | Ollama / LM Studio | Offline operation, privacy-sensitive data |

### Best Practices for Hagrid

1. **Batch Executor → Direct provider (OpenCode Go)**
   - The batch executor makes hundreds of parallel calls per session.
   - OpenCode Go's direct connection saves ~50ms per call vs OpenRouter.
   - At 200 cells, that's 10 seconds saved _per batch_.
   - Failure recovery: catch provider errors, retry individual cells, fall back to OpenRouter.

2. **Planner/Schema → OpenRouter**
   - These need structured output with JSON Schema enforcement.
   - OpenRouter's native schema support = zero parsing errors.
   - Provider fallback ensures the plan never fails.

3. **Model naming convention:**
   - OpenRouter: `provider/model` (e.g. `openai/gpt-4o-mini`)
   - OpenCode Go: `opencode/model` (e.g. `opencode/deepseek-v4-flash`)
   - Together: `meta-llama/Llama-3.3-70B-Instruct-Turbo`
   - Groq: `llama3-70b-8192`

4. **Streaming for real-time updates:**
   - Use streaming for the Batch Executor's `process_row()` to show progressive cell fills.
   - Use non-streaming for Planner and Schema Resolver (single response, needs full JSON parse).

5. **Provider architecture in code:**
   - A `LlmRouter` that holds HashMap of `ProviderName → Box<dyn LlmProvider>`
   - Agent configs reference a provider + model, Router resolves which provider to call
   - This allows per-agent provider selection without code changes

---

## 5. OpenCode Go-Specific Notes

### Model Availability (as of May 2026)

| Model ID | Purpose | Speed | Quality |
|----------|---------|-------|---------|
| `opencode/deepseek-v4-flash` | Batch enrichment (default) | ★★★★★ | ★★★☆☆ |
| `opencode/deepseek-v4-pro` | High-quality batch (fallback) | ★★★☆☆ | ★★★★★ |

### Authentication

```bash
# Environment variable
export OPENCODE_API_KEY="sk-6as...txLG"

# Or pass directly in ProviderConfig
ProviderConfig {
    base_url: "https://opencode.ai/zen/go/v1",
    api_key: Some("sk-6as...txLG"),
    default_model: "opencode/deepseek-v4-flash",
    ...
}
```

### Rate Limits

OpenCode Go typically has generous rate limits for direct API access. For the batch executor, it's safe to run 10-20 concurrent workers. If you hit 429s, implement exponential backoff.

### Error Response Format (OpenAI-compatible)

```json
{
  "error": {
    "message": "Rate limit exceeded. Please try again later.",
    "type": "rate_limit_error",
    "param": null,
    "code": "rate_limit_exceeded"
  }
}
```

**Common error codes:**

| HTTP Status | Type | Meaning |
|-------------|------|---------|
| 400 | `invalid_request_error` | Malformed request JSON |
| 401 | `authentication_error` | Invalid/missing API key |
| 429 | `rate_limit_error` | Too many requests |
| 500 | `api_error` | Server error (retryable) |
| 503 | `api_error` | Service unavailable (retryable) |

---

## 6. Rust Project Integration

### Dependencies for a direct OpenAI-compatible client

```toml
[dependencies]
reqwest = { version = "0.12", features = ["json", "stream"] }
serde = { version = "1", features = ["derive"] }
serde_json = "1"
tokio = { version = "1", features = ["full"] }
tokio-util = { version = "0.7", features = ["codec"] }
futures = "0.3"
thiserror = "2"
async-trait = "0.1"
url = "2"
# Optional but recommended for SSE parsing
async-stream = "0.3"
```

### Base URL and Endpoint Construction

The openrouter_api crate appends endpoint paths to the base URL:
```
base_url.join("chat/completions")  → https://opencode.ai/zen/go/v1/chat/completions
base_url.join("models")            → https://opencode.ai/zen/go/v1/models
```

For maximum compatibility, ensure the base URL has a trailing slash:
- ✅ `https://opencode.ai/zen/go/v1/` (trailing slash — `Url::join` works correctly)
- ✅ `https://opencode.ai/zen/go/v1` (no slash — `Url::join` replaces last path segment)

In code, always normalize: `base_url.trim_end_matches('/')` or ensure trailing `/` before `Url::join`.

### Retry Strategy (for direct providers)

Unlike OpenRouter which has built-in provider fallback, direct providers need manual retry:

```rust
pub enum ProviderError {
    // These are retryable
    RateLimited { retry_after: Option<Duration> },
    ServerError { status: u16, message: String },
    Timeout,
    // These are not retryable
    AuthError(String),
    InvalidRequest(String),
    ModelNotAvailable(String),
    ContextTooLong { model: String, message: String },
    // Catch-all
    TransportError(String),
}

impl ProviderError {
    pub fn is_retryable(&self) -> bool {
        matches!(self, Self::RateLimited { .. } | Self::ServerError { .. } | Self::Timeout)
    }
}
```

**Retry policy:** Exponential backoff with jitter, max 5 retries, retry on 429, 500, 502, 503, 504.

For the Batch Executor specifically: retry individual cell calls, not the entire batch row. If 3 consecutive retries on a cell fail, emit a null/error cell value and continue — batch execution should degrade gracefully.

---

## 7. Summary

| Concept | Implementation |
|---------|---------------|
| **REST client** | `reqwest::Client` with `base_url` + `Authorization: Bearer` header |
| **Chat completion** | `POST /v1/chat/completions` with JSON body |
| **Streaming** | SSE via `reqwest::Response::bytes_stream()` + `LinesCodec` |
| **Chunk parsing** | `data:` prefix → `serde_json::from_str<ChatCompletionChunk>` |
| **Provider abstraction** | `trait LlmProvider` with `chat()` / `chat_stream()` / `list_models()` |
| **Config** | `ProviderConfig { name, base_url, api_key, default_model, ... }` |
| **Model mapping** | None needed — API accepts model IDs directly |
| **Error handling** | Standard OpenAI error JSON format |
| **Batch strategy** | Direct provider for throughput, OpenRouter fallback for reliability |
