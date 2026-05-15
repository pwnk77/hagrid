# openrouter_api Crate — Comprehensive Research for Hagrid

## Overview

`openrouter_api` v0.7.0 is a Rust client library for the [OpenRouter API](https://openrouter.ai/), providing unified access to 100+ LLM providers through a single endpoint. It supports chat completions, streaming, structured output (JSON Schema), provider routing/fallbacks, tool calling, MCP (Model Coverage Profiles), token tracking, and cost estimation.

- **Crates.io**: <https://crates.io/crates/openrouter_api>
- **Docs**: <https://docs.rs/openrouter_api/0.7.0/openrouter_api/>
- **Repository**: <https://github.com/socrates8300/openrouter_api>
- **License**: MIT OR Apache-2.0
- **Stats**: ~5,756 total downloads, ~309 recent downloads (as of 2026-05-14)

---

## 1. Cargo.toml Dependency Entry

### Basic (default: rustls TLS, no tracing)

```toml
[dependencies]
openrouter_api = "0.7"
```

### With tracing for internal logging

```toml
[dependencies]
openrouter_api = { version = "0.7", features = ["tracing"] }
```

### With native-tls (system OpenSSL)

```toml
[dependencies]
openrouter_api = { version = "0.7", default-features = false, features = ["tls-native-tls"] }
```

### Features Table

| Feature | Description | Default |
|---|---|---|
| `tls-rustls` | Rustls TLS (pure Rust, statically linked) | ✅ Yes |
| `tls-native-tls` | System OpenSSL/native TLS | No |
| `tracing` | Internal trace logging via `tracing` crate | No |
| `allow-http` | Allow HTTP (non-HTTPS) connections | No |

> ⚠️ `tls-rustls` and `tls-native-tls` are mutually exclusive — the crate has a `compile_error!` guard.

### Transitive Dependencies

| Crate | Version | Purpose |
|---|---|---|
| `reqwest` | 0.12 | HTTP client (json, rustls-tls, stream features) |
| `serde` / `serde_json` | 1.0 | Serialization |
| `tokio` | 1 | Async runtime (full features) |
| `thiserror` | 2.0 | Error derive macros |
| `url` | 2.3 | URL parsing |
| `futures` | 0.3 | Stream combinators |
| `async-stream` | 0.3 | `try_stream!` macro for streaming |
| `fastrand` | 2.0 | Jitter for retry backoff |
| `tokio-util` | 0.7 | FramedRead + LinesCodec for SSE parsing |
| `uuid` | 1.16 | v4 UUIDs |
| `zeroize` | 1.8 | Secure memory zeroing for API keys |
| `regex` | 1.11 | Pattern matching |
| `chrono` | 0.4 | Timestamps (serde feature) |
| `urlencoding` | 2.1 | URL encoding |
| `httpdate` | 1.0 | Retry-After header parsing |

---

## 2. Client Initialization Patterns

The crate uses a **type-state builder pattern** with three states:

```
Unconfigured ──► NoAuth ──► Ready
     │                │
     └── new()        └── with_api_key()
                      └── configure()
```

### Pattern A: Direct API key (simplest)

```rust
use openrouter_api::OpenRouterClient;

let client = OpenRouterClient::from_api_key("sk-or-v1-...")?;
```

### Pattern B: Environment variable

```rust
// Looks for OPENROUTER_API_KEY or OR_API_KEY
let client = OpenRouterClient::from_env()?;
```

### Pattern C: Full builder (recommended for production)

```rust
use openrouter_api::OpenRouterClient;
use std::time::Duration;

let client = OpenRouterClient::new()
    .with_base_url("https://openrouter.ai/api/v1/")?
    .with_timeout(Duration::from_secs(60))
    .with_http_referer("https://hagrid.app")
    .with_site_title("Hagrid Data Enrichment")
    .with_retries(3, 500)  // max_retries, initial_backoff_ms
    .with_api_key("sk-or-v1-...")?;
```

### Pattern D: Production-ready helper

```rust
let client = OpenRouterClient::production(
    "sk-or-v1-...",
    "Hagrid",
    "https://hagrid.app",
)?;
// Sets: 60s timeout, 5 retries with 1s initial backoff
```

### Pattern E: From env with custom config

```rust
let client = OpenRouterClient::from_env_with_config(
    Some("https://hagrid.app"),
    Some("Hagrid"),
)?;
```

### Pattern F: With Model Coverage Profile

```rust
use openrouter_api::{OpenRouterClient, PredefinedModelCoverageProfile, ModelGroups};

let client = OpenRouterClient::new()
    .with_base_url("https://openrouter.ai/api/v1/")?
    .with_timeout(Duration::from_secs(60))
    .with_model_coverage_profile(
        PredefinedModelCoverageProfile::Custom(ModelGroups::general())
    )
    .with_api_key("sk-or-v1-...")?;
```

### Security Features

- `SecureApiKey` — API key wrapper that **zeroes memory on drop** via `ZeroizeOnDrop`
- `Debug` impl redacts key as `[REDACTED]`
- Key validation: non-empty, min 20 chars, `sk-` or `or-` prefix
- `ClientConfig` does NOT implement `Clone` to prevent key duplication
- HTTP headers built once and cached in `ApiConfig` (wrapped in `Arc`)

---

## 3. Chat Completion Request/Response Types

### ChatCompletionRequest

```rust
use openrouter_api::types::chat::{
    ChatCompletionRequest, ChatRole, Message, MessageContent,
    StopSequence, RouteStrategy, ReasoningConfig, Plugin
};

let request = ChatCompletionRequest {
    model: "openai/gpt-4o".to_string(),
    messages: vec![
        Message::text(ChatRole::System, "You are a data enrichment assistant"),
        Message::text(ChatRole::User, "Extract company info from this text"),
    ],
    max_tokens: Some(4096),
    temperature: Some(0.1),
    top_p: Some(0.95),
    ..Default::default()
};
```

**Key request fields:**

| Field | Type | Description |
|---|---|---|
| `model` | `String` | Model ID (e.g. `"openai/gpt-4o"`) |
| `messages` | `Vec<Message>` | Conversation messages |
| `stream` | `Option<StreamingStatus>` | Enable streaming |
| `response_format` | `Option<ResponseFormatConfig>` | JSON Schema structured output |
| `provider` | `Option<ProviderPreferences>` | Provider routing preferences |
| `models` | `Option<Vec<String>>` | Fallback model list |
| `max_tokens` | `Option<u32>` | Max tokens to generate |
| `temperature` | `Option<f32>` | Sampling temperature (0.0–2.0) |
| `top_p` | `Option<f32>` | Nucleus sampling |
| `tools` | `Option<Vec<Tool>>` | Tool definitions |
| `route` | `Option<RouteStrategy>` | Route strategy (Fallback) |
| `reasoning` | `Option<ReasoningConfig>` | Extended thinking config |
| `plugins` | `Option<Vec<Plugin>>` | Server plugins (web search, etc.) |

### Message Construction

```rust
// Simple text
let msg = Message::text(ChatRole::User, "Hello");

// With system prompt
let sys = Message::text(ChatRole::System, "You are helpful");

// Multimodal (text + image)
let parts = vec![
    ContentPart::Text(TextContent {
        content_type: ContentType::Text,
        text: "What's in this image?".into(),
    }),
    ContentPart::Image(ImageContent {
        content_type: ContentType::ImageUrl,
        image_url: ImageUrl {
            url: "https://example.com/image.jpg".into(),
            detail: Some(ImageDetail::Auto),
        },
    }),
];
let multimodal = Message::multimodal(ChatRole::User, parts);

// Tool result
let tool_msg = Message::tool("Function result", tool_call_id);

// Assistant with tool calls
let asst = Message::assistant_with_tools(
    Some("I'll call a function"),
    vec![tool_call],
);
```

### ChatCompletionResponse

```rust
pub struct ChatCompletionResponse {
    pub id: String,
    pub choices: Vec<Choice>,
    pub created: i64,
    pub model: String,
    pub object: String,
    pub system_fingerprint: Option<String>,
    pub usage: Option<Usage>,
}

pub struct Choice {
    pub message: Message,
    pub finish_reason: Option<String>,
    pub native_finish_reason: Option<String>,
    pub index: Option<u32>,
    pub logprobs: Option<LogProbs>,
}
```

### Usage / Cost Tracking

```rust
pub struct Usage {
    pub prompt_tokens: u32,
    pub completion_tokens: u32,
    pub total_tokens: u32,
    pub cost: Option<f64>,             // Cost in USD credits
    pub is_byok: Option<bool>,         // Bring Your Own Key?
    pub server_tool_use: Option<ServerToolUse>,
    pub prompt_tokens_details: Option<PromptTokensDetails>,
    pub completion_tokens_details: Option<CompletionTokensDetails>,
}

// Token breakdowns:
pub struct PromptTokensDetails {
    pub cached_tokens: Option<u32>,
    pub audio_tokens: Option<u32>,
    pub text_tokens: Option<u32>,
    pub image_tokens: Option<u32>,
    pub cache_write_tokens: Option<u32>,
    pub video_tokens: Option<u32>,
}

pub struct CompletionTokensDetails {
    pub reasoning_tokens: Option<u32>,
    pub audio_tokens: Option<u32>,
    pub accepted_prediction_tokens: Option<u32>,
    pub rejected_prediction_tokens: Option<u32>,
}
```

### Sending a Chat Completion

```rust
let client = OpenRouterClient::from_env()?;

// Send request
let response = client.chat()?.chat_completion(request).await?;

// Extract text
let text = match &response.choices[0].message.content {
    MessageContent::Text(t) => t.clone(),
    _ => panic!("unexpected content type"),
};

// Track costs
if let Some(usage) = &response.usage {
    println!("Cost: ${:.6}", usage.cost.unwrap_or(0.0));
    println!("Tokens: {} in / {} out / {} total",
        usage.prompt_tokens,
        usage.completion_tokens,
        usage.total_tokens,
    );
}
```

### Simple completion helper

```rust
let response_text = client.chat()?
    .simple_completion("openai/gpt-4o-mini", "Extract JSON from this")
    .await?;
```

---

## 4. Structured Output with JSON Schema

### Via StructuredApi (recommended for Hagrid)

```rust
use openrouter_api::models::structured::JsonSchemaConfig;
use serde::{Deserialize, Serialize};

#[derive(Debug, Serialize, Deserialize)]
struct CellValue {
    value: String,
    confidence: f64,
    source: String,
}

let schema = JsonSchemaConfig {
    name: "CellValue".to_string(),
    strict: true,
    schema: serde_json::from_value(serde_json::json!({
        "type": "object",
        "properties": {
            "value": { "type": "string" },
            "confidence": { "type": "number", "minimum": 0.0, "maximum": 1.0 },
            "source": { "type": "string" }
        },
        "required": ["value", "confidence", "source"]
    }))?,
};

let result: CellValue = client.structured()?
    .generate("openai/gpt-4o-mini", messages, schema)
    .await?;
```

### Via RequestBuilder (for more control)

```rust
use openrouter_api::api::request::RequestBuilder;
use serde_json::json;

let builder = RequestBuilder::new("openai/gpt-4o", messages, json!({}))
    .with_structured_output(schema_config, true, false)
    .with_provider_preferences(preferences)?;

let payload = builder.build();
// Then send via low-level API...
```

### JsonSchemaConfig Definition

```rust
pub struct JsonSchemaConfig {
    pub name: String,              // Schema name for identification
    pub strict: bool,              // Enforce strict schema adherence
    pub schema: JsonSchemaDefinition,
}

pub struct JsonSchemaDefinition {
    pub schema_type: String,                    // e.g. "object"
    pub properties: Map<String, Value>,         // Property definitions
    pub required: Option<Vec<String>>,
    pub additional_properties: Option<bool>,
}
```

### For Hagrid Use Case

The `structured()` API is ideal for cell-level data enrichment where each cell needs to be parsed into a typed struct. The `strict: true` mode ensures the model returns exactly the fields you request.

```rust
// Batch enrichment schema
#[derive(Debug, Deserialize)]
struct BatchCell {
    row_index: usize,
    column: String,
    enriched_value: String,
    enrichment_type: String,
    confidence: f64,
    explanation: String,
}
```

---

## 5. Provider Routing and Fallback Configuration

### ProviderPreferences

```rust
use openrouter_api::models::provider_preferences::{
    ProviderPreferences, DataCollection, ProviderSort, Quantization
};

let preferences = ProviderPreferences::new()
    .with_order(vec![
        "OpenAI".to_string(),
        "Anthropic".to_string(),
        "Google".to_string(),
        "Mistral".to_string(),
    ])
    .with_allow_fallbacks(true)
    .with_require_parameters(true)
    .with_data_collection(DataCollection::Deny)  // ZDR
    .with_quantizations(vec![Quantization::Fp16, Quantization::Bf16])
    .with_sort(ProviderSort::Price);
```

**How to attach to a request:**

```rust
// Option A: Via ChatCompletionRequest
let mut request = ChatCompletionRequest { model, messages, ..Default::default() };
request.provider = Some(preferences);

// Option B: Via RequestBuilder
let builder = RequestBuilder::new(model, messages, json!({}))
    .with_provider_preferences(preferences)?;

// Option C: Via client-level RouterConfig
let client = OpenRouterClient::new()
    .skip_url_configuration()
    .with_model_coverage_profile(
        PredefinedModelCoverageProfile::Custom(ModelCoverageProfile {
            primary: "openai/gpt-4o".into(),
            fallbacks: Some(vec![
                "anthropic/claude-3.5-sonnet".into(),
                "google/gemini-1.5-pro".into(),
            ]),
            auto_fallback: Some(true),
            latency_threshold_ms: Some(10000),
            fail_fast: Some(false),
            provider_options: None,
        })
    )
    .with_api_key(api_key)?;
```

### ProviderPreferences Fields

| Field | Type | Description |
|---|---|---|
| `order` | `Option<Vec<String>>` | Ordered list of preferred providers |
| `allow` | `Option<Vec<String>>` | Explicit allowlist (intersection with `order`) |
| `allow_fallbacks` | `Option<bool>` | Allow fallback providers |
| `require_parameters` | `Option<bool>` | Require all parameter support |
| `data_collection` | `Option<DataCollection>` | `Allow` or `Deny` data collection |
| `ignore` | `Option<Vec<String>>` | Providers to ignore/exclude |
| `quantizations` | `Option<Vec<Quantization>>` | Filter by quantization level |
| `sort` | `Option<ProviderSort>` | `Price` or `Throughput` sorting |

### Model Coverage Profiles

```rust
pub enum PredefinedModelCoverageProfile {
    LowestLatency,  // → openai/gpt-3.5-turbo
    LowestCost,     // → openai/gpt-3.5-turbo
    HighestQuality, // → anthropic/claude-3-opus
    Custom(ModelCoverageProfile),
}

pub struct ModelCoverageProfile {
    pub primary: String,
    pub fallbacks: Option<Vec<String>>,
    pub auto_fallback: Option<bool>,
    pub latency_threshold_ms: Option<u32>,
    pub fail_fast: Option<bool>,
    pub provider_options: Option<HashMap<String, Value>>,
}
```

### Predefined Model Groups

```rust
use openrouter_api::ModelGroups;

// General purpose
ModelGroups::general();
// → primary: openai/gpt-4o
// → fallbacks: claude-3-opus, claude-3-sonnet, gemini-1.5-pro

// Code generation
ModelGroups::code();
// → primary: claude-3-opus
// → fallbacks: gpt-4o, gemini-1.5-pro

// Long context
ModelGroups::long_context();
// → primary: claude-3-opus
// → fallbacks: gemini-1.5-pro, gpt-4-turbo
```

### Routing Shortcuts (append to model ID)

```rust
use openrouter_api::client::{ROUTING_NITRO, ROUTING_FLOOR, ROUTING_ONLINE};

let model = OpenRouterClient::model_with_shortcut("openai/gpt-4o", ROUTING_NITRO);
// → "openai/gpt-4o:nitro"

// Shortcuts:
// :nitro   — High-throughput routing
// :floor   — Lowest-price routing
// :online  — Web search enabled
```

---

## 6. Streaming for Real-Time Cell Updates

```rust
use futures::StreamExt;
use openrouter_api::types::chat::{ChatCompletionChunk, StreamingStatus};

// Enable streaming in request
let mut request = ChatCompletionRequest { model, messages, ..Default::default() };
request.stream = Some(StreamingStatus::NotStarted);

// Get streaming response
let mut stream = client.chat()?.chat_completion_stream(request).await;

let mut full_text = String::new();
let mut cell_id: Option<String> = None;

while let Some(chunk_result) = stream.next().await {
    match chunk_result {
        Ok(chunk) => {
            // Extract delta content
            for choice in &chunk.choices {
                if let Some(content) = &choice.delta.content {
                    match content {
                        MessageContent::Text(t) => {
                            full_text.push_str(t);
                            // Progressive cell update
                            if let Some(id) = &cell_id {
                                update_cell_progressively(id, t).await;
                            }
                        }
                        _ => {}
                    }
                }
                // Final usage in last chunk
                if let Some(usage) = &chunk.usage {
                    track_token_usage(usage);
                }
            }
        }
        Err(e) => {
            log_error("Stream error", e);
            break;
        }
    }
}
```

### Streaming Chunk Type

```rust
pub struct ChatCompletionChunk {
    pub id: String,
    pub object: String,         // "chat.completion.chunk"
    pub created: i64,
    pub model: String,
    pub choices: Vec<ChoiceStream>,
    pub usage: Option<Usage>,    // Usually in final chunk only
    pub system_fingerprint: Option<String>,
}

pub struct ChoiceStream {
    pub index: u32,
    pub delta: StreamDelta,
    pub finish_reason: Option<String>,
    // ...
}

pub struct StreamDelta {
    pub role: Option<String>,
    pub content: Option<MessageContent>,
    pub tool_calls: Option<Vec<ToolCallChunk>>,
    pub reasoning: Option<String>,         // Thinking model reasoning
}
```

### Streaming Safety Limits (built-in)

- Max line length: 64 KB per SSE line
- Max total chunks: 10,000 per stream
- Malformed chunks are silently skipped (logged via `tracing`)

---

## 7. Error Types and Handling Patterns

### Error Enum

```rust
use openrouter_api::error::Error;

pub enum Error {
    HttpError(reqwest::Error),
    ApiError { code: u16, message: String, metadata: Option<Value> },
    RateLimitExceeded(String),
    ConfigError(String),
    StructuredOutputNotSupported,
    SchemaValidationError(String),
    ValidationError(String),
    SerializationError(serde_json::Error),
    ModelNotAvailable(String),
    MissingCredential(String),
    StreamingError(String),
    ContextLengthExceeded { model: String, message: String },
    TimeoutError(String),
    ResponseTooLarge(usize, usize),
    ResourceExhausted(String),
    DeserializationError { message: String, status_code: u16 },
    Unknown,
}
```

### Retry Logic (Exponential Backoff)

The crate uses `execute_with_retry_builder()` in `src/utils/retry.rs`:

```rust
// Default RetryConfig
RetryConfig {
    max_retries: 3,
    initial_backoff_ms: 500,    // 500ms
    max_backoff_ms: 10000,      // 10s cap
    retry_on_status_codes: vec![429, 500, 502, 503, 504],
    total_timeout: Duration::from_secs(120),     // 2 min overall
    max_retry_interval: Duration::from_secs(30), // 30s per wait
}
```

**Key properties:**
- **Exponential backoff**: doubles each retry (500ms → 1s → 2s → ... capped at 10s)
- **Jitter**: random ±25% on each sleep to avoid thundering herd
- **Retry-After support**: parses both `delta-seconds` and RFC 1123 HTTP-date headers
- **Network error retry**: retries on timeouts and connection errors
- **Total timeout cap**: all retry attempts combined cannot exceed `total_timeout`
- **Individual cap**: no single sleep exceeds 5 minutes

### Custom Retry Configuration

```rust
let client = OpenRouterClient::new()
    .skip_url_configuration()
    .with_retries(5, 1000)           // 5 retries, 1s initial
    .with_retry_config(
        RetryConfig::default()
            .with_total_timeout(Duration::from_secs(300))
            .with_max_retry_interval(Duration::from_secs(60))
    )
    .with_api_key(api_key)?;
```

### Rate Limit Handling

- 429 status is detected and `Error::RateLimitExceeded` is returned
- Retry logic auto-retries on 429 with Retry-After header parsing
- The `retry_on_status_codes` includes 429 by default

### Error Handling Best Practices

```rust
match client.chat()?.chat_completion(request).await {
    Ok(response) => { /* process */ }
    Err(Error::RateLimitExceeded(msg)) => {
        // Wait and retry at application level if needed
        tokio::time::sleep(Duration::from_secs(30)).await;
    }
    Err(Error::ContextLengthExceeded { model, message }) => {
        // Truncate context and retry
        log_warn!("Context too long for {}", model);
    }
    Err(Error::ModelNotAvailable(model)) => {
        // Fallback to different model
        fallback_to_model(model, &messages).await?;
    }
    Err(Error::ApiError { code, message, .. }) if code == 400 => {
        // Bad request — log and abort
        log_error!("Bad request: {}", message);
    }
    Err(e) => {
        log_error!("Unexpected error: {}", e);
    }
}
```

---

## 8. Token Usage and Cost Tracking

### From Chat Response

```rust
let response = client.chat()?.chat_completion(request).await?;

if let Some(usage) = &response.usage {
    let cost = usage.cost.unwrap_or(0.0);
    let prompt_tokens = usage.prompt_tokens;
    let completion_tokens = usage.completion_tokens;
    let total_tokens = usage.total_tokens;

    // Detailed breakdown
    if let Some(details) = &usage.prompt_tokens_details {
        let cached = details.cached_tokens.unwrap_or(0);
        let reasoning = usage.completion_tokens_details
            .as_ref()
            .and_then(|d| d.reasoning_tokens)
            .unwrap_or(0);
    }
}
```

### Credit Balance

```rust
let credits = client.credits()?.get_balance().await?;
println!("Remaining: ${:.2}", credits.remaining_credits());
println!("Usage: {:.1}%", credits.usage_percentage() * 100.0);
```

### Cost Estimation Helper Pattern

Since cost is returned per-request in `usage.cost`, you can accumulate:

```rust
struct CostTracker {
    total_cost: f64,
    total_prompt_tokens: u64,
    total_completion_tokens: u64,
}

impl CostTracker {
    fn track(&mut self, usage: &Usage) {
        self.total_cost += usage.cost.unwrap_or(0.0);
        self.total_prompt_tokens += usage.prompt_tokens as u64;
        self.total_completion_tokens += usage.completion_tokens as u64;
    }

    fn estimated_cost_for_model(model: &str, prompt_tokens: u32, completion_tokens: u32) -> f64 {
        // Approximate costs — check OpenRouter pricing for exact rates
        match model {
            m if m.contains("gpt-4o") => {
                prompt_tokens as f64 * 0.0000025 + completion_tokens as f64 * 0.00001
            }
            m if m.contains("gpt-4o-mini") => {
                prompt_tokens as f64 * 0.00000015 + completion_tokens as f64 * 0.0000006
            }
            m if m.contains("claude-3.5-sonnet") => {
                prompt_tokens as f64 * 0.000003 + completion_tokens as f64 * 0.000015
            }
            _ => 0.0,
        }
    }
}
```

---

## 9. Model Listing and Provider Information

### List Available Models

```rust
use openrouter_api::types::models::{ModelCapability, ModelsRequest};

let models = client.models()?.list_models(None).await?;
for model in &models.data {
    println!("{} — context: {}", model.id, model.context_length);
    println!("  Pricing: ${:.6}/prompt, ${:.6}/completion",
        model.pricing.prompt.as_f64(),
        model.pricing.completion.as_f64());
}

// Filtered
let chat_models = client.models()?.list_models(
    Some(ModelsRequest {
        capability: Some(ModelCapability::Chat),
        provider: None,
    })
).await?;
```

### Get Provider Information

```rust
let providers = client.providers()?.get_providers().await?;
println!("{} providers available", providers.count());

// Find specific provider
if let Some(openai) = providers.find_by_slug("openai") {
    println!("OpenAI: privacy_policy={}", openai.has_privacy_policy());
}

// Group by domain
let by_domain = providers.group_by_domain();
```

---

## 10. Best Practices for Hagrid

### Architecture Proposal

```
hagrid-backend/
├── src/
│   ├── llm/
│   │   ├── mod.rs
│   │   ├── router.rs           ← LlmRouter wrapper
│   │   ├── providers.rs        ← Per-agent model config
│   │   ├── structured.rs       ← Schema-based cell enrichment
│   │   ├── streaming.rs        ← Progressive cell updates
│   │   ├── costs.rs            ← Token/cost tracking
│   │   └── retry.rs            ← Exponential backoff helpers
│   └── ...
```

### Per-Agent Model Selection Strategy

| Agent | Model | Provider Prefs | Rationale |
|---|---|---|---|
| **Planner** (schema inference) | `anthropic/claude-3.5-sonnet` | Quality-first, no fallbacks | Needs strong reasoning for schema design |
| **Enricher** (cell fill) | `openai/gpt-4o-mini` | Price-first, fallbacks to Mistral/Cohere | High volume, cost-sensitive |
| **Batch** (bulk enrichment) | `openai/gpt-4o-mini:nitro` | Throughput-first | Maximum parallel throughput |
| **Validator** (confidence check) | `openai/gpt-4o` | Quality + fallbacks | Needs highest accuracy |

### Recommended Client Configuration

```rust
use openrouter_api::{
    OpenRouterClient, PredefinedModelCoverageProfile,
    ModelCoverageProfile, ModelGroups,
    models::provider_preferences::*,
};

fn build_hagrid_client(api_key: &str) -> Result<OpenRouterClient<Ready>> {
    OpenRouterClient::new()
        .skip_url_configuration()
        .with_timeout_secs(120)
        .with_retries(5, 500)
        .with_http_referer("https://hagrid.app")
        .with_site_title("Hagrid Data Enrichment")
        .with_max_response_bytes(20 * 1024 * 1024)  // 20MB
        .with_api_key(api_key)
}

// Provider configs for different agents
fn planner_provider_prefs() -> ProviderPreferences {
    ProviderPreferences::new()
        .with_order(vec!["Anthropic".into(), "OpenAI".into()])
        .with_allow_fallbacks(true)
        .with_data_collection(DataCollection::Deny)
}

fn enricher_provider_prefs() -> ProviderPreferences {
    ProviderPreferences::new()
        .with_sort(ProviderSort::Price)
        .with_allow_fallbacks(true)
        .with_quantizations(vec![Quantization::Fp16, Quantization::Int8])
}
```

### Cost Optimization Tips

1. **Use `gpt-4o-mini` for high-volume cell enrichment** — ~60× cheaper than GPT-4o
2. **Enable quantization filtering** — `Quantization::Int8` or `Fp16` for lower cost
3. **Cache provider/model lists** — crate already caches providers for 5 min
4. **Use routing shortcuts** — `:floor` for cheapest, `:nitro` for fastest
5. **Monitor credits** — check `client.credits()?.get_balance()` before batch jobs
6. **Batch cells together** — reduce per-request overhead by packing multiple cells into one prompt
7. **Use streaming for progressive UI** — provide real-time feedback while cells fill in
8. **Set per-request timeouts** — avoid hanging on stuck providers

### Error Recovery Strategy

```rust
// Retry with model fallback chain
async fn generate_with_fallback(
    client: &OpenRouterClient<Ready>,
    primary: &str,
    fallbacks: &[&str],
    messages: Vec<Message>,
    schema: JsonSchemaConfig,
) -> Result<CellValue> {
    let models = std::iter::once(primary)
        .chain(fallbacks.iter().copied());

    for model in models {
        match client.structured()?.generate::<CellValue>(model, messages.clone(), schema.clone()).await {
            Ok(result) => return Ok(result),
            Err(Error::ModelNotAvailable(_)) => continue,
            Err(Error::RateLimitExceeded(_)) => {
                tokio::time::sleep(Duration::from_secs(5)).await;
                continue;
            }
            Err(e) => {
                log_warn!("Model {} failed: {}", model, e);
                continue;
            }
        }
    }
    Err(Error::ModelNotAvailable("All fallbacks exhausted".into()))
}
```

---

## 11. Quick Reference — Common Patterns

```rust
// ─── Client Init ───
let c = OpenRouterClient::from_env()?;
let c = OpenRouterClient::from_api_key("sk-...")?;
let c = OpenRouterClient::production("sk-...", "App", "https://app.com")?;

// ─── Chat ───
let r = c.chat()?.chat_completion(req).await?;
let t = c.chat()?.simple_completion("model", "msg").await?;
let s = c.chat()?.chat_completion_stream(req).await;

// ─── Structured ───
let v: MyType = c.structured()?.generate("model", msgs, schema).await?;

// ─── Models ───
let models = c.models()?.list_models(None).await?;

// ─── Providers ───
let providers = c.providers()?.get_providers().await?;
let provider = c.providers()?.get_provider_by_slug("openai").await?;

// ─── Credits ───
let balance = c.credits()?.get_balance().await?;

// ─── RequestBuilder (advanced) ───
let payload = c.chat_request_builder(messages)
    .with_structured_output(schema, true, true)
    .build();

// ─── Provider Prefs ───
ProviderPreferences::new()
    .with_order(vec!["OpenAI".into()])
    .with_allow_fallbacks(true)
    .with_data_collection(DataCollection::Deny);

// ─── Routing Shortcuts ───
let model = "openai/gpt-4o:nitro";  // High throughput
let model = "openai/gpt-4o:floor";  // Lowest cost
let model = "openai/gpt-4o:online"; // Web search
```
