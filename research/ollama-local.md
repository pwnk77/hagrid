# Ollama Local LLM Inference — Research for Hagrid

## Overview

[Ollama](https://ollama.com) is a lightweight, open-source framework for running large language models locally. It wraps llama.cpp and supports a broad range of models (Llama, Mistral, DeepSeek, Qwen, Gemma, etc.). For Hagrid — a desktop app built with Tauri 2.0 — Ollama provides the critical "local-first" inference path: zero API cost, full data privacy, offline capability.

Ollama exposes **two API surfaces**:
1. **Native REST API** (`/api/*`) — full-featured, streaming-by-default
2. **OpenAI-compatible API** (`/v1/*`) — standard chat completions format, v0.5+

---

## 1. API Endpoints

### 1.1 Native API (`/api/*`)

| Endpoint | Method | Description |
|----------|--------|-------------|
| `/api/generate` | POST | Generate completion from a prompt (streaming-by-default) |
| `/api/chat` | POST | Chat completion with message array (streaming-by-default) |
| `/api/tags` | GET | List locally available models |
| `/api/pull` | POST | Download a model from Ollama library |
| `/api/push` | POST | Upload a model to a library |
| `/api/create` | POST | Create a model from another model, GGUF, or Safetensors |
| `/api/copy` | POST | Copy a model |
| `/api/delete` | DELETE | Delete a model |
| `/api/show` | POST | Show model details, modelfile, parameters |
| `/api/embed` | POST | Generate embeddings (supersedes `/api/embeddings`) |
| `/api/ps` | GET | List models currently loaded in memory |
| `/api/version` | GET | Retrieve Ollama server version |

#### `/api/chat` — Native Chat Completion

**Request:**
```json
{
  "model": "llama3.2",
  "messages": [
    { "role": "system", "content": "You extract structured data from text." },
    { "role": "user", "content": "Extract company name from: Acme Corp reported..." }
  ],
  "stream": false,
  "options": {
    "temperature": 0.1,
    "num_ctx": 4096
  },
  "format": "json"
}
```

**Response (non-streaming):**
```json
{
  "model": "llama3.2",
  "created_at": "2024-12-06T00:48:09.983619Z",
  "message": {
    "role": "assistant",
    "content": "{\"company\": \"Acme Corp\"}"
  },
  "done_reason": "stop",
  "done": true,
  "total_duration": 1075509083,
  "load_duration": 567678166,
  "prompt_eval_count": 28,
  "prompt_eval_duration": 236000000,
  "eval_count": 16,
  "eval_duration": 269000000
}
```

**Streaming response** (each chunk):
```json
{
  "model": "llama3.2",
  "created_at": "2024-12-06T00:48:09.983619Z",
  "message": { "role": "assistant", "content": "{\"com" },
  "done": false
}
```

Key differences from OpenAI format:
- Response wraps content in `message.content` (like OpenAI), not top-level `response`
- `total_duration`, `load_duration`, `prompt_eval_count`, `eval_count`, `eval_duration` in every final response
- `context` array for conversational memory (deprecated but available)
- `done_reason`: `"stop"`, `"length"`, `"load"`, `"unload"`

#### `/api/generate` — Native Completion

Same structure but uses `prompt` (string) instead of `messages` array. The response is:
```json
{
  "model": "llama3.2",
  "response": "The sky is blue because...",
  "done": true,
  ...
}
```

#### `/api/tags` — List Local Models

**Request:**
```
GET /api/tags
```

**Response:**
```json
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
```

#### `/api/pull` — Download Model

**Request:**
```json
POST /api/pull
{
  "model": "llama3.2",
  "stream": false
}
```

**Response (non-streaming):**
```json
{
  "status": "success"
}
```

**Streaming progress:**
```json
{"status": "pulling manifest"}
{"status": "pulling sha256:abc...", "digest": "sha256:abc...", "total": 2142590208, "completed": 241970}
{"status": "verifying sha256 digest"}
{"status": "writing manifest"}
{"status": "success"}
```

#### `/api/version` — Server Health

**Request:**
```
GET /api/version
```

**Response:**
```json
{
  "version": "0.5.1"
}
```

This is the simplest health check — returns 200 immediately if Ollama is running.

#### `/api/embed` — Embeddings

**Request:**
```json
{
  "model": "all-minilm",
  "input": "Text to embed"
}
```

**Response:**
```json
{
  "model": "all-minilm",
  "embeddings": [[0.010071029, -0.0017594862, ...]],
  "total_duration": 14143917
}
```

Supports multiple inputs in a single request via array.

### 1.2 OpenAI-Compatible API (`/v1/*`)

Since Ollama v0.5.0+, the server also exposes standard OpenAI endpoints.

| Endpoint | Method | Description |
|----------|--------|-------------|
| `/v1/chat/completions` | POST | Chat completion (OpenAI format) |
| `/v1/models` | GET | List models (OpenAI format) |
| `/v1/completions` | POST | Legacy text completion |

#### `/v1/chat/completions`

**Request:**
```json
{
  "model": "llama3.2",
  "messages": [
    { "role": "system", "content": "Extract structured data." },
    { "role": "user", "content": "Acme Corp reported earnings..." }
  ],
  "stream": false,
  "max_tokens": 1024,
  "temperature": 0.1
}
```

**Response (non-streaming):**
```json
{
  "id": "chatcmpl-abc123",
  "object": "chat.completion",
  "created": 1747300000,
  "model": "llama3.2",
  "choices": [
    {
      "index": 0,
      "message": {
        "role": "assistant",
        "content": "{\"company\": \"Acme Corp\"}"
      },
      "finish_reason": "stop",
      "logprobs": null
    }
  ],
  "usage": {
    "prompt_tokens": 28,
    "completion_tokens": 16,
    "total_tokens": 44
  }
}
```

**Streaming chunk:**
```json
{
  "id": "chatcmpl-abc123",
  "object": "chat.completion.chunk",
  "created": 1747300000,
  "model": "llama3.2",
  "choices": [
    {
      "index": 0,
      "delta": { "content": "{\"company" },
      "finish_reason": null
    }
  ]
}
```

#### `/v1/models`

**Response:**
```json
{
  "object": "list",
  "data": [
    {
      "id": "llama3.2:latest",
      "object": "model",
      "created": 1747300000,
      "owned_by": "ollama"
    }
  ]
}
```

### 1.3 OpenAI-Compatible vs Native API — Key Differences

| Aspect | OpenAI-Compatible (`/v1/*`) | Native (`/api/*`) |
|--------|---------------------------|-------------------|
| **Auth** | Bearer token optional | No auth |
| **Model list** | `GET /v1/models` | `GET /api/tags` |
| **Model names** | Same format | Same format |
| **Chat format** | Standard OpenAI messages | Messages array, same structure |
| **Streaming** | SSE with `data: ` prefix | Newline-delimited JSON |
| **Usage stats** | `usage.prompt_tokens` etc | `prompt_eval_count`, `eval_count` |
| **Duration info** | Not available | `total_duration`, `load_duration` |
| **JSON mode** | `response_format: { type: "json_object" }` | `format: "json"` or JSON schema |
| **Model pull** | Not available | `/api/pull` |
| **Model management** | Not available | `/api/create`, `/api/delete`, `/api/copy` |
| **Embeddings** | Not available | `/api/embed` |
| **Health check** | Not available | `GET /api/version` |
| **Complex options** | Limited to OpenAI subset | Full options (num_ctx, num_gpu, etc.) |

**Recommendation for Hagrid:**
- Use **OpenAI-compatible endpoint** for standard chat completions — it's the same trait as OpenRouter and OpenCode providers, meaning zero additional abstraction cost
- Use **native endpoints** for management operations (health check, model pull, model listing) and for performance metrics (duration tracking)
- The `OpenAiCompatibleProvider` already in `opencode-client.rs` works with Ollama's `/v1` endpoint with zero code changes

---

## 2. Rust Client Setup

### 2.1 Option A: Direct reqwest (Recommended for Hagrid)

The existing `OpenAiCompatibleProvider` in `opencode-client.rs` already supports Ollama via the `/v1` endpoint. For management operations (health check, model pull), we add a thin `OllamaProvider` wrapper.

**Cargo.toml dependencies:**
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
async-stream = "0.3"
url = "2"
```

### 2.2 Option B: ollama-rs crate

The [`ollama-rs`](https://crates.io/crates/ollama-rs) crate (v0.3.4, ~31K downloads) provides a Rust-native client for the Ollama API.

**Cargo.toml:**
```toml
[dependencies]
ollama-rs = "0.3.4"
```

**Features:**
- `stream` — streaming generation support (requires `tokio-stream`)
- `rustls` — use rustls instead of default-tls
- `headers` — HTTP header support
- `modelfile` — Modelfile parsing support
- `tool-implementations` — built-in tool implementations (calculator, scraper, etc.)

**Basic usage:**
```rust
use ollama_rs::Ollama;
use ollama_rs::generation::chat::{request::ChatMessageRequest, ChatMessage};

let ollama = Ollama::default(); // localhost:11434
// or: Ollama::new("http://localhost".to_string(), 11434)

let res = ollama.send_chat_messages(
    ChatMessageRequest::new(
        "llama3.2".to_string(),
        vec![ChatMessage::user("Hello!")],
    ),
).await?;

println!("{}", res.message.content);
```

**Why we recommend direct reqwest over ollama-rs:**
1. The existing `LlmProvider` trait and `OpenAiCompatibleProvider` already exist — adding a second client stack is unnecessary complexity
2. ollama-rs uses its own types — we'd need conversion from/To our `ChatCompletionRequest` types
3. The crate doesn't support OpenAI-compatible endpoint natively (it uses `/api/chat`)
4. We already have streaming working via reqwest + SSE parsing in `opencode-client.rs`
5. ollama-rs has 0.3.x version — still maturing

**However**: ollama-rs is useful as a reference implementation for native API features (pull, health check).

### 2.3 Connection Details

- **Default address**: `http://localhost:11434`
- **OpenAI-compatible URL**: `http://localhost:11434/v1`
- **Native API URL**: `http://localhost:11434/api`
- **Timeout**: 120-300 seconds (local inference can be slow on CPU/limited GPU)
- **Keep-alive**: TCP keepalive 60s
- **No TLS** (local) — plain HTTP is standard
- **No auth** (by default) — but can add basic auth or API key if configured

---

## 3. Health Check and Model Management

### 3.1 Health Check

The simplest, most reliable health check is `GET /api/version`:

```rust
async fn is_ollama_running(client: &reqwest::Client) -> bool {
    match client.get("http://localhost:11434/api/version").send().await {
        Ok(resp) if resp.status().is_success() => true,
        _ => false,
    }
}
```

Alternative: `GET /api/tags` — also returns 200 if running, with model list.

### 3.2 Model Listing

```rust
async fn list_models(client: &reqwest::Client) -> Result<Vec<OllamaModel>, OllamaError> {
    let resp = client.get("http://localhost:11434/api/tags").send().await?;
    let body: TagsResponse = resp.json().await?;
    Ok(body.models)
}
```

### 3.3 Model Verification

Check if a specific model is available:

```rust
async fn model_available(client: &reqwest::Client, model: &str) -> bool {
    let models = list_models(client).await.unwrap_or_default();
    models.iter().any(|m| m.name == model || m.name.starts_with(&format!("{}:", model)))
}
```

### 3.4 Auto-Pull

If a model is not found, automatically pull it:

```rust
async fn ensure_model(client: &reqwest::Client, model: &str) -> Result<(), OllamaError> {
    if model_available(client, model).await {
        return Ok(());
    }

    // Model not found — pull it
    let resp = client
        .post("http://localhost:11434/api/pull")
        .json(&serde_json::json!({ "model": model, "stream": false }))
        .send()
        .await?;

    if !resp.status().is_success() {
        return Err(OllamaError::PullFailed {
            model: model.to_string(),
            status: resp.status().as_u16(),
        });
    }

    Ok(())
}
```

For streaming progress (UI feedback during pull), use `stream: true` and process the progress JSON objects.

### 3.5 Model Unloading

To free GPU memory after batch jobs:

```rust
async fn unload_model(client: &reqwest::Client, model: &str) -> Result<(), OllamaError> {
    client
        .post("http://localhost:11434/api/generate")
        .json(&serde_json::json!({
            "model": model,
            "keep_alive": 0
        }))
        .send()
        .await?;
    Ok(())
}
```

---

## 4. Integration in Hagrid's Provider Abstraction

### 4.1 Current Architecture

The existing codebase has a clean provider abstraction:

```
LlmRouter
  └── HashMap<ProviderName, Box<dyn LlmProvider>>
        └── LlmProvider trait
              ├── OpenRouterProvider (native openrouter_api crate)
              └── OpenAiCompatibleProvider (reqwest + SSE)
                    ├── OpenCode Go
                    ├── Together AI
                    ├── Groq
                    ├── Fireworks
                    └── Ollama (/v1 endpoint)
```

### 4.2 Adding OllamaProvider

We create a `OllamaProvider` that:
1. **Implements `LlmProvider`** for chat completions via the `/v1/chat/completions` endpoint (same as `OpenAiCompatibleProvider`)
2. **Adds native API methods** for health check, model list, model pull
3. **Is used directly** in the router alongside other providers

```
LlmRouter
  └── HashMap<ProviderName, Box<dyn LlmProvider>>
        ├── OpenRouterProvider
        ├── OpenAiCompatibleProvider (OpenCode, Together, etc.)
        └── OllamaProvider
              ├── LlmProvider trait (uses /v1/chat/completions)
              ├── is_running() -> bool (GET /api/version)
              ├── list_local_models() (GET /api/tags)
              ├── ensure_model(model) (POST /api/pull)
              └── unload_model(model) (POST /api/generate with keep_alive=0)
```

### 4.3 Configuration

```rust
pub struct OllamaConfig {
    pub host: String,           // default: "http://localhost"
    pub port: u16,              // default: 11434
    pub default_model: String,  // default: "llama3.2"
    pub timeout_secs: u64,      // default: 120 (local is slower)
    pub auto_pull: bool,        // default: true
    pub keep_alive: String,     // default: "5m"
}
```

### 4.4 Fallback Chain Setup

The fallback chain goes: **Remote → Local fallback**

```
┌─────────────────────────────────────────────┐
│              LlmRouter                       │
│                                              │
│  generate_cell("enricher", prompt):          │
│                                              │
│  1. Try OpenRouter (primary)                 │
│     ├─ Success → return result               │
│     └─ Failure (timeout/rate limit/error) →  │
│                                              │
│  2. Try OpenCode Go (first fallback)         │
│     ├─ Success → return result               │
│     └─ Failure →                             │
│                                              │
│  3. Try Ollama local (last fallback)         │
│     ├─ Check if Ollama running               │
│     ├─ Ensure model available (auto-pull)    │
│     ├─ Success → return result               │
│     └─ Failure → return AllFallbacksError    │
└─────────────────────────────────────────────┘
```

**Implementation in LlmRouter:**
```rust
pub async fn generate_with_fallback(
    &self,
    provider_order: &[&str],
    request: ChatCompletionRequest,
) -> Result<ChatCompletionResponse, LlmError> {
    for provider_name in provider_order {
        if let Some(provider) = self.providers.get(*provider_name) {
            // Special handling for Ollama: health check first
            if provider_name == &"ollama" {
                if let Some(ollama) = provider.as_any().downcast_ref::<OllamaProvider>() {
                    if !ollama.is_running().await {
                        continue; // Skip — Ollama not available
                    }
                    ollama.ensure_model(request.model.clone()).await.ok();
                }
            }

            match provider.chat(request.clone()).await {
                Ok(response) => return Ok(response),
                Err(e) if e.is_retryable() && provider_name != provider_order.last() => {
                    continue; // Try next
                }
                Err(e) => return Err(LlmError::AllFallbacksExhausted {
                    agent: "enricher".into(),
                    source: Box::new(e),
                }),
            }
        }
    }
    Err(LlmError::NoProvidersConfigured)
}
```

---

## 5. Performance Considerations for Batch Generation

### 5.1 Ollama Performance Characteristics

| Factor | Impact | Mitigation |
|--------|--------|------------|
| **First-load latency** | 2-10s to load model into memory | Keep model loaded with `keep_alive` |
| **Prompt processing** | Varies by context length | Keep prompts concise; use `num_batch` for parallel processing |
| **Token generation** | 10-50 tok/s on CPU, 50-200+ on GPU | Use smallest model that meets quality needs |
| **Concurrent requests** | Ollama queues requests per model | Single-threaded generation per model; use separate models for concurrency |
| **Memory** | Model size + context overhead | Monitor via `/api/ps`; unload between batch jobs |
| **Disk** | Model files are 2-70GB | Pre-pull models; warn user if insufficient space |

### 5.2 Batch Optimization Strategy

**For cell-by-cell enrichment (parallel requests to same model):**
- Use `POST /api/chat` with a single model — Ollama handles queuing internally
- Set `keep_alive: "5m"` so the model stays loaded between requests
- With 1-3 concurrent requests, latency is roughly additive
- Not suitable for true parallel LLM calls — use smaller batch size (2-4 concurrent)

**For batch processing (multiple rows at once):**
- Use smaller models for batch: `llama3.2:3b` or `qwen2.5:3b` (faster generation)
- Consider batch prompting: send multiple rows in one request with structured output
- Monitor `total_duration` and `eval_duration` to estimate throughput
- Target: 5-15 seconds per batch of 5-10 cells on GPU; 30-60s on CPU

**Key Ollama options for batch:**
```json
{
  "num_ctx": 4096,
  "num_batch": 512,
  "num_gpu": 1,
  "main_gpu": 0,
  "num_thread": 8,
  "temperature": 0.1
}
```

### 5.3 Streaming for Progressive Cell Output

For progressive cell updates (show tokens as they arrive):

1. Use the OpenAI-compatible `/v1/chat/completions` with `stream: true`
2. Parse SSE events (same as existing `opencode-client.rs` streaming)
3. Emit `StreamEvent::Delta` to the frontend via Tauri events
4. This works identically to remote provider streaming — no UI changes needed

### 5.4 Caching

- Ollama caches the KV cache between requests with the same context
- To benefit: prompt engineering matters — keep identical system prompts across rows
- The `context` array from `/api/chat` can be used (though deprecated)
- For strict row independence (data enrichment), each request is standalone

### 5.5 Error Handling for Local Inference

| Error | Cause | Recovery |
|-------|-------|----------|
| Connection refused (111) | Ollama not running | Skip provider; show "Install Ollama" prompt |
| Model not found | Not pulled | Auto-pull if `auto_pull: true` |
| OOM (killed) | Model too large for GPU | Fall back to CPU or smaller model |
| Context length exceeded | Prompt too long | Truncate or increase `num_ctx` |
| Timeout (120s+) | Slow generation | Show progress; allow cancellation |
| GPU memory full | Multiple models loaded | Unload unused models |

---

## 6. Ollama Installation Detection

On startup, Hagrid should detect if Ollama is installed:

```rust
async fn detect_ollama() -> OllamaStatus {
    // Try default port
    if is_running("http://localhost:11434").await {
        return OllamaStatus::Running { host: "localhost".into(), port: 11434 };
    }

    // Check common alternative ports
    if is_running("http://localhost:11435").await {
        return OllamaStatus::Running { host: "localhost".into(), port: 11435 };
    }

    // Check if binary exists (Linux/macOS)
    if which("ollama").is_ok() {
        return OllamaStatus::InstalledButNotRunning;
    }

    // Check common install paths (macOS)
    if Path::new("/Applications/Ollama.app").exists() {
        return OllamaStatus::InstalledButNotRunning;
    }

    OllamaStatus::NotInstalled
}
```

---

## 7. Security Considerations

- **Local only**: Ollama binds to `127.0.0.1:11434` by default — safe from network access
- **No auth**: No API key means any local process can use Ollama — acceptable in desktop app
- **Model provenance**: Models from the official library are validated; warn about custom models
- **Data privacy**: All data stays local — no network egress beyond initial model pull

---

## 8. References

- Ollama API docs: https://github.com/ollama/ollama/blob/main/docs/api.md
- Ollama OpenAI compatibility: https://ollama.com/blog/openai-compatibility (v0.5.0+)
- ollama-rs crate: https://crates.io/crates/ollama-rs (v0.3.4)
- ollama-rs source: https://github.com/pepperoni21/ollama-rs
- Existing hagrid provider: `opencode-client.rs` — `OpenAiCompatibleProvider`
- Existing hagrid router: `openrouter-client.rs` — `LlmRouter`
