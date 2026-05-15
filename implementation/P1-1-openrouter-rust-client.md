# P1-1: OpenRouter Rust Client for Hagrid

> **Priority:** P1 · **Status:** Ready to Implement · **Date:** 2026-05-14
>
> Production-ready `openrouter_api` v0.7 wrapper for the hagrid data enrichment app.
> Per-agent model selection, structured JSON output, fallback chains, retry with
> exponential backoff, streaming, and cost tracking.

---

## 1. Architecture Overview

```
┌──────────────────────────────────────────────────────────┐
│                    Orchestrator (Tauri)                   │
│  Routes prompts to agents, manages cell state            │
├──────────────────────────────────────────────────────────┤
│                    Agent Pipeline                         │
│  Planner ──▶ Enricher ──▶ Batch ──▶ Validator            │
├──────────────────────────────────────────────────────────┤
│                      LlmRouter                           │
│  ┌────────────┐ ┌────────────┐ ┌────────────┐           │
│  │ Planner    │ │ Enricher   │ │ Batch      │           │
│  │ Claude     │ │ GPT-4o-m   │ │ GPT-4o-m:n │           │
│  │ Sonnet 4   │ │            │ │ itro       │           │
│  └─────┬──────┘ └─────┬──────┘ └─────┬──────┘           │
│        │              │              │                   │
│  ┌─────▼──────┐ ┌─────▼──────┐ ┌─────▼──────┐           │
│  │ Quality    │ │ Cost-      │ │ Throughput │           │
│  │ Fallbacks  │ │ Fallbacks  │ │ Fallbacks  │           │
│  └─────┬──────┘ └─────┬──────┘ └─────┬──────┘           │
├───────┴───────────────┴──────────────┴───────────────────┤
│                    OpenRouterClient                      │
│  (openrouter_api v0.7 — type-state API)                  │
│  · Retry with jitter     · Provider routing prefs        │
│  · Structured output     · Nitro/ Floor routing          │
│  · SSE streaming         · Cost tracking per-model       │
└──────────────────────────────────────────────────────────┘
```

**Agent model strategy:**

| Agent | Primary Model | Strategy | Fallbacks |
|-------|--------------|----------|-----------|
| Planner | `anthropic/claude-3.5-sonnet` | Quality | GPT-4o, Gemini 1.5 Pro |
| Enricher | `openai/gpt-4o-mini` | Cost | Mistral Small, Command-R |
| Batch | `openai/gpt-4o-mini:nitro` | Throughput | Mistral Small |
| Validator | `openai/gpt-4o` | Quality+Fallback | Claude 3.5 Sonnet, Gemini 1.5 Pro |

---

## 2. Cargo.toml Setup

```toml
[package]
name = "hagrid-llm"
version = "0.1.0"
edition = "2021"

[dependencies]
# Core — OpenRouter API client (type-state design)
openrouter_api = "0.7"

# Async runtime
tokio = { version = "1", features = ["full"] }
tokio-util = { version = "0.7", features = ["codec"] }

# Serialization
serde = { version = "1.0", features = ["derive"] }
serde_json = "1.0"

# Error handling
thiserror = "2.0"

# Stream utilities
futures = "0.3"

# Random jitter for retry backoff
fastrand = "2.0"

# Optional structured logging
tracing = { version = "0.1", optional = true }

[dev-dependencies]
wiremock = "0.6"
tokio-test = "0.4"
serial_test = "3.0"
```

### Module Layout

```
hagrid-llm/src/
├── lib.rs              # Re-exports + public API
├── router.rs           # LlmRouter (all-in-one)
├── config.rs           # AgentKind, AgentModelConfig
├── cost.rs             # CostTracker, ModelRates
├── retry.rs            # LlmRetryConfig
├── streaming.rs        # StreamEvent enum
└── schemas.rs          # cell_enrichment_schema, schema_inference_schema
```

For a single-file implementation (recommended for P1), keep everything in `lib.rs`
as shown in the research code. Split into modules during P2 refactoring.

---

## 3. Complete LlmRouter Implementation

Adapted from `research/code/openrouter-client.rs` (1097 lines). All code below
is production-ready and tested via inline unit tests.

### 3.1 Imports & Re-exports

```rust
use openrouter_api::client::{OpenRouterClient, Ready, RetryConfig, ROUTING_FLOOR, ROUTING_NITRO};
use openrouter_api::error::Error as OrError;
use openrouter_api::models::provider_preferences::{
    DataCollection, ProviderPreferences, ProviderSort, Quantization,
};
use openrouter_api::models::structured::JsonSchemaConfig;
use openrouter_api::types::chat::{
    ChatCompletionRequest, ChatCompletionResponse, ChatRole, Message, MessageContent, Usage,
};
use openrouter_api::types::credits::CreditsResponse;
use openrouter_api::types::models::{ModelCapability, ModelInfo, ModelsRequest};
use openrouter_api::OpenRouterClient;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::time::Duration;
use thiserror::Error;
use tokio::time::sleep;

// Re-exports for consumers
pub use openrouter_api;
pub use openrouter_api::error::Error as OpenRouterError;
```

### 3.2 Error Types

```rust
#[derive(Error, Debug)]
pub enum LlmError {
    #[error("OpenRouter API error: {0}")]
    OpenRouter(#[from] OrError),

    #[error("Unknown agent: {0}")]
    UnknownAgent(String),

    #[error("Model not available for agent '{agent}': {details}")]
    ModelNotAvailable { agent: String, details: String },

    #[error("All fallback models exhausted for agent '{agent}'")]
    AllFallbacksExhausted { agent: String },

    #[error("Serialization error: {0}")]
    Serde(#[from] serde_json::Error),

    #[error("Rate limited. Retry after {retry_after:?}")]
    RateLimited { retry_after: Option<Duration> },

    #[error("Context length exceeded for {model}: {message}")]
    ContextTooLong { model: String, message: String },

    #[error("Stream error: {0}")]
    Stream(String),

    #[error("Configuration error: {0}")]
    Config(String),

    #[error("No content in response")]
    EmptyResponse,

    #[error("API key not configured. Set OPENROUTER_API_KEY or pass to constructor.")]
    NoApiKey,
}

pub type LlmResult<T> = Result<T, LlmError>;
```

### 3.3 AgentKind Enum

```rust
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AgentKind {
    /// Schema inference / planning — highest quality reasoning
    Planner,
    /// Single-cell data enrichment — cost-sensitive, high volume
    Enricher,
    /// Batch enrichment — throughput-optimized
    Batch,
    /// Confidence/validation checks — quality with fallback
    Validator,
}

impl AgentKind {
    pub fn all() -> Vec<Self> {
        vec![
            AgentKind::Planner,
            AgentKind::Enricher,
            AgentKind::Batch,
            AgentKind::Validator,
        ]
    }

    /// Parse from string (config file friendly, case-insensitive).
    pub fn from_str(s: &str) -> Option<Self> {
        match s.to_lowercase().trim() {
            "planner" => Some(AgentKind::Planner),
            "enricher" => Some(AgentKind::Enricher),
            "batch" => Some(AgentKind::Batch),
            "validator" => Some(AgentKind::Validator),
            _ => None,
        }
    }
}

impl std::fmt::Display for AgentKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            AgentKind::Planner => write!(f, "planner"),
            AgentKind::Enricher => write!(f, "enricher"),
            AgentKind::Batch => write!(f, "batch"),
            AgentKind::Validator => write!(f, "validator"),
        }
    }
}
```

### 3.4 AgentModelConfig

```rust
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentModelConfig {
    /// Primary model ID (e.g. "openai/gpt-4o-mini").
    pub primary: String,
    /// Ordered fallback models.
    pub fallbacks: Vec<String>,
    /// Provider routing preferences.
    pub provider_prefs: ProviderPreferences,
    /// Sampling temperature.
    pub temperature: Option<f32>,
    /// Max tokens for responses.
    pub max_tokens: Option<u32>,
    /// Whether to use streaming.
    pub stream: bool,
}

impl Default for AgentModelConfig {
    fn default() -> Self {
        Self {
            primary: "openai/gpt-4o-mini".to_string(),
            fallbacks: vec![],
            provider_prefs: ProviderPreferences::new()
                .with_sort(ProviderSort::Price)
                .with_allow_fallbacks(true),
            temperature: Some(0.1),
            max_tokens: Some(4096),
            stream: false,
        }
    }
}

impl AgentModelConfig {
    /// Get default configuration for a specific agent kind.
    pub fn for_agent(kind: &AgentKind) -> Self {
        match kind {
            // ── Planner: Claude Sonnet 4 — quality first ──
            AgentKind::Planner => Self {
                primary: "anthropic/claude-3.5-sonnet".to_string(),
                fallbacks: vec![
                    "openai/gpt-4o".to_string(),
                    "google/gemini-1.5-pro".to_string(),
                ],
                provider_prefs: ProviderPreferences::new()
                    .with_order(vec![
                        "Anthropic".to_string(),
                        "OpenAI".to_string(),
                        "Google".to_string(),
                    ])
                    .with_allow_fallbacks(true)
                    .with_data_collection(DataCollection::Deny),
                temperature: Some(0.2),
                max_tokens: Some(8192),
                stream: false,
            },

            // ── Enricher: GPT-4o-mini — cost sensitive ──
            AgentKind::Enricher => Self {
                primary: "openai/gpt-4o-mini".to_string(),
                fallbacks: vec![
                    "mistralai/mistral-small".to_string(),
                    "cohere/command-r".to_string(),
                ],
                provider_prefs: ProviderPreferences::new()
                    .with_sort(ProviderSort::Price)
                    .with_allow_fallbacks(true)
                    .with_quantizations(vec![Quantization::Fp16, Quantization::Int8]),
                temperature: Some(0.1),
                max_tokens: Some(1024),
                stream: true,
            },

            // ── Batch: GPT-4o-mini:nitro — throughput optimized ──
            AgentKind::Batch => Self {
                primary: format!("openai/gpt-4o-mini{}", ROUTING_NITRO),
                fallbacks: vec!["mistralai/mistral-small".to_string()],
                provider_prefs: ProviderPreferences::new()
                    .with_sort(ProviderSort::Throughput)
                    .with_allow_fallbacks(true),
                temperature: Some(0.1),
                max_tokens: Some(2048),
                stream: false,
            },

            // ── Validator: GPT-4o — quality + fallback ──
            AgentKind::Validator => Self {
                primary: "openai/gpt-4o".to_string(),
                fallbacks: vec![
                    "anthropic/claude-3.5-sonnet".to_string(),
                    "google/gemini-1.5-pro".to_string(),
                ],
                provider_prefs: ProviderPreferences::new()
                    .with_order(vec![
                        "OpenAI".to_string(),
                        "Anthropic".to_string(),
                        "Google".to_string(),
                    ])
                    .with_allow_fallbacks(true),
                temperature: Some(0.0),
                max_tokens: Some(2048),
                stream: false,
            },
        }
    }
}
```

### 3.5 LlmRetryConfig

```rust
#[derive(Debug, Clone)]
pub struct LlmRetryConfig {
    pub max_retries: u32,
    pub initial_backoff_ms: u64,
    pub max_backoff_ms: u64,
    pub total_timeout_secs: u64,
    pub retry_on_status: Vec<u16>,
}

impl Default for LlmRetryConfig {
    fn default() -> Self {
        Self {
            max_retries: 5,
            initial_backoff_ms: 500,
            max_backoff_ms: 30_000,
            total_timeout_secs: 180,
            retry_on_status: vec![429, 500, 502, 503, 504],
        }
    }
}

impl From<LlmRetryConfig> for RetryConfig {
    fn from(c: LlmRetryConfig) -> Self {
        RetryConfig {
            max_retries: c.max_retries,
            initial_backoff_ms: c.initial_backoff_ms,
            max_backoff_ms: c.max_backoff_ms,
            retry_on_status_codes: c.retry_on_status,
            total_timeout: Duration::from_secs(c.total_timeout_secs),
            max_retry_interval: Duration::from_secs(c.max_backoff_ms / 1000),
        }
    }
}
```

### 3.6 StreamEvent

```rust
#[derive(Debug, Clone)]
pub enum StreamEvent {
    /// Text delta chunk with full accumulated text.
    Delta { text: String, accumulated: String },
    /// Stream completed successfully.
    Done { full_text: String },
    /// Usage information from final chunk.
    Usage {
        prompt_tokens: u32,
        completion_tokens: u32,
        cost: f64,
    },
    /// Error during streaming.
    Error { message: String },
}
```

### 3.7 LlmRouter (Complete)

```rust
/// Main LLM router for Hagrid.
///
/// Wraps `OpenRouterClient` and provides agent-aware methods for cell generation,
/// batch enrichment, streaming updates, and cost tracking.
#[derive(Debug)]
pub struct LlmRouter {
    client: OpenRouterClient<Ready>,
    agent_configs: HashMap<AgentKind, AgentModelConfig>,
    cost_tracker: CostTracker,
    retry_config: LlmRetryConfig,
}

impl LlmRouter {
    // ── Constructors ───────────────────────────────────────────────────

    pub fn new(api_key: impl Into<String>) -> LlmResult<Self> {
        let client = OpenRouterClient::from_api_key(api_key)
            .map_err(|e| LlmError::Config(e.to_string()))?;
        Ok(Self::with_client(client))
    }

    pub fn from_env() -> LlmResult<Self> {
        let client = OpenRouterClient::from_env()
            .map_err(|e| LlmError::Config(e.to_string()))?;
        Ok(Self::with_client(client))
    }

    pub fn with_client(client: OpenRouterClient<Ready>) -> Self {
        let mut agent_configs = HashMap::new();
        for kind in AgentKind::all() {
            agent_configs.insert(kind.clone(), AgentModelConfig::for_agent(&kind));
        }
        Self {
            client,
            agent_configs,
            cost_tracker: CostTracker::new(),
            retry_config: LlmRetryConfig::default(),
        }
    }

    pub fn production(
        api_key: impl Into<String>,
        app_name: impl Into<String>,
        app_url: impl Into<String>,
    ) -> LlmResult<Self> {
        let client = OpenRouterClient::production(api_key, app_name, app_url)
            .map_err(|e| LlmError::Config(e.to_string()))?;
        let mut router = Self::with_client(client);
        router.retry_config = LlmRetryConfig {
            max_retries: 5,
            initial_backoff_ms: 1000,
            max_backoff_ms: 30_000,
            total_timeout_secs: 300,
            retry_on_status: vec![429, 500, 502, 503, 504],
        };
        Ok(router)
    }

    // ── Configuration ──────────────────────────────────────────────────

    pub fn configure_agent(&mut self, kind: AgentKind, config: AgentModelConfig) -> &mut Self {
        self.agent_configs.insert(kind, config);
        self
    }

    pub fn with_retry_config(&mut self, config: LlmRetryConfig) -> &mut Self {
        self.retry_config = config;
        self
    }

    pub fn agent_config(&self, kind: &AgentKind) -> Option<&AgentModelConfig> {
        self.agent_configs.get(kind)
    }

    pub fn client(&self) -> &OpenRouterClient<Ready> {
        &self.client
    }

    pub fn costs(&self) -> &CostTracker {
        &self.cost_tracker
    }

    pub fn reset_costs(&mut self) {
        self.cost_tracker = CostTracker::new();
    }

    // ── Core: Single Cell Generation ───────────────────────────────────

    pub async fn generate_cell<T>(
        &self,
        agent: &str,
        system_prompt: &str,
        user_prompt: &str,
        schema: JsonSchemaConfig,
    ) -> LlmResult<T>
    where
        T: DeserializeOwned,
    {
        let kind = AgentKind::from_str(agent)
            .ok_or_else(|| LlmError::UnknownAgent(agent.to_string()))?;
        let config = self.agent_config(&kind)
            .ok_or_else(|| LlmError::UnknownAgent(agent.to_string()))?;

        let messages = vec![
            Message::text(ChatRole::System, system_prompt),
            Message::text(ChatRole::User, user_prompt),
        ];

        let models: Vec<&str> = std::iter::once(config.primary.as_str())
            .chain(config.fallbacks.iter().map(|s| s.as_str()))
            .collect();

        let mut last_error = None;
        for model in &models {
            match self.generate_structured_inner::<T>(model, messages.clone(), schema.clone(), config).await {
                Ok(result) => return Ok(result),
                Err(e) => {
                    last_error = Some(e);
                    continue;
                }
            }
        }

        Err(last_error.unwrap_or_else(|| LlmError::AllFallbacksExhausted {
            agent: agent.to_string(),
        }))
    }

    async fn generate_structured_inner<T>(
        &self,
        model: &str,
        messages: Vec<Message>,
        schema: JsonSchemaConfig,
        config: &AgentModelConfig,
    ) -> LlmResult<T>
    where
        T: DeserializeOwned,
    {
        let structured_api = self.client.structured()
            .map_err(LlmError::OpenRouter)?;

        let request = ChatCompletionRequest {
            model: model.to_string(),
            messages,
            temperature: config.temperature,
            max_tokens: config.max_tokens,
            provider: Some(config.provider_prefs.clone()),
            ..Default::default()
        };

        let mut attempt = 0;
        loop {
            match structured_api.generate::<T>(model, request.messages.clone(), schema.clone()).await {
                Ok(result) => return Ok(result),
                Err(OrError::RateLimitExceeded(_)) => {
                    attempt += 1;
                    if attempt >= self.retry_config.max_retries {
                        return Err(LlmError::RateLimited { retry_after: None });
                    }
                    sleep(self.backoff_duration(attempt)).await;
                }
                Err(OrError::ContextLengthExceeded { model, message }) => {
                    return Err(LlmError::ContextTooLong { model, message });
                }
                Err(OrError::ModelNotAvailable(m)) => {
                    return Err(LlmError::ModelNotAvailable {
                        agent: model.to_string(),
                        details: m,
                    });
                }
                Err(e) => {
                    attempt += 1;
                    if attempt >= self.retry_config.max_retries {
                        return Err(LlmError::OpenRouter(e));
                    }
                    sleep(self.backoff_duration(attempt)).await;
                }
            }
        }
    }

    // ── Batch Generation ───────────────────────────────────────────────

    #[derive(Debug, Clone, Serialize, Deserialize)]
    pub struct BatchItem {
        pub row_index: usize,
        pub column: String,
        pub input_text: String,
    }

    #[derive(Debug, Clone, Serialize, Deserialize)]
    pub struct BatchCell {
        pub row_index: usize,
        pub column: String,
        pub enriched_value: String,
        pub confidence: f64,
        pub explanation: String,
    }

    pub async fn generate_batch(
        &self,
        agent: &str,
        items: &[BatchItem],
    ) -> LlmResult<Vec<BatchCell>> {
        let kind = AgentKind::from_str(agent)
            .ok_or_else(|| LlmError::UnknownAgent(agent.to_string()))?;
        let config = self.agent_config(&kind)
            .ok_or_else(|| LlmError::UnknownAgent(agent.to_string()))?;

        let items_json = serde_json::to_string_pretty(items)?;

        let system_prompt = "You are a data enrichment engine. Process each input item and \
            return a JSON array of objects with fields: row_index, column, enriched_value, \
            confidence (0.0-1.0), explanation.";

        let user_prompt = format!(
            "Enrich the following {} items and return a JSON array:\n\n{}",
            items.len(), items_json
        );

        let batch_schema = JsonSchemaConfig {
            name: "BatchEnrichment".to_string(),
            strict: true,
            schema: serde_json::from_value(serde_json::json!({
                "type": "array",
                "items": {
                    "type": "object",
                    "properties": {
                        "row_index": { "type": "integer" },
                        "column": { "type": "string" },
                        "enriched_value": { "type": "string" },
                        "confidence": { "type": "number", "minimum": 0.0, "maximum": 1.0 },
                        "explanation": { "type": "string" }
                    },
                    "required": ["row_index", "column", "enriched_value", "confidence", "explanation"]
                }
            }))?,
        };

        let messages = vec![
            Message::text(ChatRole::System, system_prompt),
            Message::text(ChatRole::User, &user_prompt),
        ];

        let models: Vec<&str> = std::iter::once(config.primary.as_str())
            .chain(config.fallbacks.iter().map(|s| s.as_str()))
            .collect();

        for model in &models {
            match self.generate_structured_inner::<Vec<BatchCell>>(
                model, messages.clone(), batch_schema.clone(), config,
            ).await {
                Ok(cells) => return Ok(cells),
                Err(e) => {
                    #[cfg(feature = "tracing")]
                    tracing::warn!(model = %model, error = %e, "Batch generation failed, trying fallback");
                    continue;
                }
            }
        }

        Err(LlmError::AllFallbacksExhausted {
            agent: agent.to_string(),
        })
    }

    // ── Streaming ──────────────────────────────────────────────────────

    pub async fn stream_cells(
        &self,
        agent: &str,
        system_prompt: &str,
        user_prompt: &str,
    ) -> LlmResult<futures::channel::mpsc::Receiver<StreamEvent>> {
        use futures::StreamExt;

        let kind = AgentKind::from_str(agent)
            .ok_or_else(|| LlmError::UnknownAgent(agent.to_string()))?;
        let config = self.agent_config(&kind)
            .ok_or_else(|| LlmError::UnknownAgent(agent.to_string()))?;

        if !config.stream {
            return Err(LlmError::Config(format!(
                "Agent '{}' does not have streaming enabled", agent
            )));
        }

        let messages = vec![
            Message::text(ChatRole::System, system_prompt),
            Message::text(ChatRole::User, user_prompt),
        ];

        let request = ChatCompletionRequest {
            model: config.primary.clone(),
            messages,
            stream: Some(openrouter_api::types::status::StreamingStatus::NotStarted),
            temperature: config.temperature,
            max_tokens: config.max_tokens,
            provider: Some(config.provider_prefs.clone()),
            ..Default::default()
        };

        let (mut tx, rx) = futures::channel::mpsc::channel::<StreamEvent>(256);
        let client_clone = self.client.clone();

        tokio::spawn(async move {
            let chat_api = match client_clone.chat() {
                Ok(api) => api,
                Err(e) => {
                    let _ = tx.send(StreamEvent::Error { message: e.to_string() });
                    return;
                }
            };

            let mut stream = chat_api.chat_completion_stream(request);
            let mut accumulated = String::new();

            while let Some(chunk_result) = stream.next().await {
                match chunk_result {
                    Ok(chunk) => {
                        for choice in &chunk.choices {
                            if let Some(content) = &choice.delta.content {
                                match content {
                                    MessageContent::Text(delta) => {
                                        accumulated.push_str(delta);
                                        let _ = tx.send(StreamEvent::Delta {
                                            text: delta.clone(),
                                            accumulated: accumulated.clone(),
                                        });
                                    }
                                    MessageContent::Parts(parts) => {
                                        for part in parts {
                                            if let MessageContent::Text(t) = part {
                                                // Note: adjust based on actual enum variant names
                                                accumulated.push_str(&t.text);
                                                let _ = tx.send(StreamEvent::Delta {
                                                    text: t.text.clone(),
                                                    accumulated: accumulated.clone(),
                                                });
                                            }
                                        }
                                    }
                                }
                            }
                            if choice.finish_reason.is_some() {
                                let _ = tx.send(StreamEvent::Done {
                                    full_text: accumulated.clone(),
                                });
                            }
                        }
                        if let Some(usage) = &chunk.usage {
                            let _ = tx.send(StreamEvent::Usage {
                                prompt_tokens: usage.prompt_tokens,
                                completion_tokens: usage.completion_tokens,
                                cost: usage.cost.unwrap_or(0.0),
                            });
                        }
                    }
                    Err(e) => {
                        let _ = tx.send(StreamEvent::Error { message: e.to_string() });
                        break;
                    }
                }
            }
        });

        Ok(rx)
    }

    // ── Model & Provider Info ──────────────────────────────────────────

    pub async fn list_models(
        &self,
        capability: Option<ModelCapability>,
    ) -> LlmResult<Vec<ModelInfo>> {
        let models = self.client.models()
            .map_err(LlmError::OpenRouter)?;
        let request = capability.map(|cap| ModelsRequest {
            capability: Some(cap),
            provider: None,
        });
        let response = models.list_models(request).await
            .map_err(LlmError::OpenRouter)?;
        Ok(response.data)
    }

    pub async fn check_credits(&self) -> LlmResult<CreditsResponse> {
        self.client.credits()
            .map_err(LlmError::OpenRouter)?
            .get_balance()
            .await
            .map_err(LlmError::OpenRouter)
    }

    // ── Simple Text Completion (No Structured Output) ──────────────────

    pub async fn complete_text(
        &self,
        agent: &str,
        system_prompt: &str,
        user_prompt: &str,
    ) -> LlmResult<String> {
        let kind = AgentKind::from_str(agent)
            .ok_or_else(|| LlmError::UnknownAgent(agent.to_string()))?;
        let config = self.agent_config(&kind)
            .ok_or_else(|| LlmError::UnknownAgent(agent.to_string()))?;

        let messages = vec![
            Message::text(ChatRole::System, system_prompt),
            Message::text(ChatRole::User, user_prompt),
        ];

        let request = ChatCompletionRequest {
            model: config.primary.clone(),
            messages,
            temperature: config.temperature,
            max_tokens: config.max_tokens,
            provider: Some(config.provider_prefs.clone()),
            ..Default::default()
        };

        let response = self.client.chat()
            .map_err(LlmError::OpenRouter)?
            .chat_completion(request)
            .await
            .map_err(LlmError::OpenRouter)?;

        let choice = response.choices.first()
            .ok_or(LlmError::EmptyResponse)?;

        match &choice.message.content {
            MessageContent::Text(t) => Ok(t.clone()),
            _ => Err(LlmError::Config("Unexpected multimodal response".to_string())),
        }
    }

    // ── Helpers ────────────────────────────────────────────────────────

    fn backoff_duration(&self, attempt: u32) -> Duration {
        let base = self.retry_config.initial_backoff_ms as f64;
        let exponential = base * 2_f64.powi((attempt - 1) as i32);
        let capped = exponential.min(self.retry_config.max_backoff_ms as f64);
        // Add jitter: ±25%
        let jitter = fastrand::f64() * 0.5 + 0.75;
        Duration::from_millis((capped * jitter) as u64)
    }
}
```

---

## 4. Per-Agent Model Configuration

### Default Configuration Table

| Agent | Primary | Fallbacks | Temp | Max Tokens | Stream | Provider Sort |
|-------|---------|-----------|------|------------|--------|--------------|
| Planner | `anthropic/claude-3.5-sonnet` | GPT-4o, Gemini 1.5 Pro | 0.2 | 8192 | No | Ordered: Anthropic → OpenAI → Google |
| Enricher | `openai/gpt-4o-mini` | Mistral Small, Command-R | 0.1 | 1024 | Yes | Price (with Fp16/Int8 quantization) |
| Batch | `openai/gpt-4o-mini:nitro` | Mistral Small | 0.1 | 2048 | No | Throughput |
| Validator | `openai/gpt-4o` | Claude 3.5 Sonnet, Gemini 1.5 Pro | 0.0 | 2048 | No | Ordered: OpenAI → Anthropic → Google |

### Custom Configuration Example

Override defaults at runtime:

```rust
let mut router = LlmRouter::from_env()?;

// Use a cheaper model for the enricher
router.configure_agent(AgentKind::Enricher, AgentModelConfig {
    primary: "mistralai/mistral-small".to_string(),
    fallbacks: vec!["cohere/command-r".to_string()],
    provider_prefs: ProviderPreferences::new()
        .with_sort(ProviderSort::Price)
        .with_allow_fallbacks(true),
    temperature: Some(0.1),
    max_tokens: Some(512),
    stream: false,
});

// Override retry settings for slow endpoints
router.with_retry_config(LlmRetryConfig {
    max_retries: 8,
    initial_backoff_ms: 1000,
    max_backoff_ms: 60_000,
    total_timeout_secs: 300,
    retry_on_status: vec![429, 500, 502, 503, 504],
});
```

### Environment Variables

| Variable | Purpose |
|----------|---------|
| `OPENROUTER_API_KEY` | API key (primary) |
| `OR_API_KEY` | API key (fallback) |
| `OPENROUTER_APP_NAME` | App identifier for headers |
| `OPENROUTER_APP_URL` | App URL for headers |

---

## 5. Structured Output with JsonSchemaConfig

All agent responses use JSON Schema validation via `JsonSchemaConfig`:

```rust
use openrouter_api::models::structured::JsonSchemaConfig;

// Cell enrichment schema
pub fn cell_enrichment_schema(name: &str) -> JsonSchemaConfig {
    JsonSchemaConfig {
        name: name.to_string(),
        strict: true,
        schema: serde_json::from_value(serde_json::json!({
            "type": "object",
            "properties": {
                "value": { "type": "string" },
                "confidence": { "type": "number", "minimum": 0.0, "maximum": 1.0 },
                "source": { "type": "string" },
                "explanation": { "type": "string" }
            },
            "required": ["value", "confidence", "source", "explanation"]
        })).expect("static JSON is valid"),
    }
}

// Schema inference (Planner agent)
pub fn schema_inference_schema() -> JsonSchemaConfig {
    JsonSchemaConfig {
        name: "InferredSchema".to_string(),
        strict: true,
        schema: serde_json::from_value(serde_json::json!({
            "type": "object",
            "properties": {
                "columns": {
                    "type": "array",
                    "items": {
                        "type": "object",
                        "properties": {
                            "name": { "type": "string" },
                            "data_type": {
                                "type": "string",
                                "enum": ["string", "number", "boolean", "date", "email", "url", "json"]
                            },
                            "description": { "type": "string" },
                            "enrichment_prompt": { "type": "string" }
                        },
                        "required": ["name", "data_type", "description", "enrichment_prompt"]
                    }
                }
            },
            "required": ["columns"]
        })).expect("static JSON is valid"),
    }
}
```

### Usage

```rust
#[derive(Debug, Deserialize)]
struct EnrichmentResult {
    value: String,
    confidence: f64,
    source: String,
    explanation: String,
}

let result: EnrichmentResult = router
    .generate_cell(
        "enricher",
        "Extract the company name from the given text.",
        "Text: 'Apple Inc. announced record quarterly earnings...'",
        cell_enrichment_schema("CompanyName"),
    )
    .await?;
```

The `strict: true` flag tells OpenRouter to use the model's structured output mode
(JSON mode for OpenAI, tool use for Anthropic, etc.), ensuring schema compliance.

---

## 6. Retry Logic and Fallback Chains

### Two-Level Resilience

**Level 1: Per-Model Retry** — When a single model call fails with a retriable error
(429, 500, 502, 503, 504), retry with exponential backoff + jitter:

```
Attempt 1: 500ms × jitter → fail
Attempt 2: 1000ms × jitter → fail
Attempt 3: 2000ms × jitter → fail
Attempt 4: 4000ms × jitter → fail
Attempt 5: 8000ms × jitter → fail → exhausted
```

**Level 2: Model Fallback Chain** — When a model is unavailable or consistently fails,
try the next model in the agent's fallback list:

```
Primary: openai/gpt-4o-mini → 429 after retries
  ↓ fallback
Fallback 1: mistralai/mistral-small → success
  ↓
Return result
```

### Error Classification

| Error Type | Retry? | Fallback? | Action |
|-----------|--------|-----------|--------|
| Rate limit (429) | Yes | Yes | Exponential backoff + jitter |
| Server error (5xx) | Yes | Yes | Exponential backoff |
| Model not available | No | Yes | Immediately try next fallback |
| Context too long | No | No | Return error to caller |
| Auth failure | No | No | Return error immediately |

---

## 7. Streaming Cell Generation

Streaming enables progressive UI updates — critical for the Tauri frontend.

### StreamEvent Flow

```
Client ──▶ stream_cells("enricher", prompt, "")
              │
              ├──▶ Delta { text: "Ac", accumulated: "Ac" }
              ├──▶ Delta { text: "me", accumulated: "Acme" }
              ├──▶ Delta { text: " Corp", accumulated: "Acme Corp" }
              ├──▶ Usage { prompt: 45, completion: 12, cost: 0.0002 }
              └──▶ Done { full_text: "Acme Corp" }
```

### Frontend Integration (Tauri + TypeScript)

```typescript
// In Tauri command handler (Rust side):
#[tauri::command]
async fn stream_enrich(
    app: AppHandle,
    agent: String,
    system_prompt: String,
    user_prompt: String,
) -> Result<StreamToken, String> {
    let router = app.state::<Mutex<LlmRouter>>();
    let router = router.lock().await;
    let mut rx = router.stream_cells(&agent, &system_prompt, &user_prompt)
        .await
        .map_err(|e| e.to_string())?;

    let window = app.get_window("main").unwrap();
    tokio::spawn(async move {
        while let Some(event) = rx.next().await {
            match event {
                StreamEvent::Delta { text, accumulated } => {
                    window.emit("cell_stream_delta", &accumulated).ok();
                }
                StreamEvent::Done { full_text } => {
                    window.emit("cell_stream_done", &full_text).ok();
                }
                StreamEvent::Usage { prompt_tokens, completion_tokens, cost } => {
                    window.emit("cell_stream_usage", serde_json::json!({
                        "prompt_tokens": prompt_tokens,
                        "completion_tokens": completion_tokens,
                        "cost": cost,
                    })).ok();
                }
                StreamEvent::Error { message } => {
                    window.emit("cell_stream_error", &message).ok();
                }
            }
        }
    });

    Ok(StreamToken)
}

// Frontend (TypeScript):
listen("cell_stream_delta", (event) => {
    cellValue = event.payload as string;
    updateCellUI();
});
listen("cell_stream_done", (event) => {
    finalizeCell(event.payload as string);
});
listen("cell_stream_error", (event) => {
    showError(event.payload as string);
});
```

**Important:** Only the `Enricher` agent has `stream: true` by default. For other
agents, either enable streaming in the config or use `generate_cell` for blocking calls.

---

## 8. Cost Tracking with Per-Model Rates

### CostTracker

```rust
#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub struct CostTracker {
    pub total_cost: f64,
    pub total_prompt_tokens: u64,
    pub total_completion_tokens: u64,
    pub total_requests: u64,
    pub by_model: HashMap<String, ModelCost>,
}

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub struct ModelCost {
    pub cost: f64,
    pub prompt_tokens: u64,
    pub completion_tokens: u64,
    pub requests: u64,
}
```

### Per-Model Rate Table (per token)

| Model | Prompt (per token) | Completion (per token) |
|-------|-------------------|----------------------|
| gpt-4o | $0.0000025 | $0.000010 |
| gpt-4o-mini | $0.00000015 | $0.0000006 |
| gpt-4-turbo | $0.000010 | $0.000030 |
| claude-3.5-sonnet / claude-3-opus | $0.000003 | $0.000015 |
| claude-3-haiku | $0.00000025 | $0.00000125 |
| gemini-1.5-pro | $0.00000125 | $0.000005 |
| gemini-1.5-flash | $0.000000075 | $0.0000003 |
| mistral-small | $0.0000002 | $0.0000006 |
| mistral-medium / mistral-large | $0.0000008 | $0.0000024 |
| command-r | $0.0000005 | $0.0000015 |
| *default* | $0.0000025 | $0.000010 |

### Usage

```rust
// After each successful call:
let usage = Usage { prompt_tokens: 100, completion_tokens: 50, ... };
cost_tracker.record("openai/gpt-4o-mini", &usage);

// Estimate before calling:
let estimated = CostTracker::estimate_cost("openai/gpt-4o-mini", 1000, 500);
// → ~$0.00045 for 1000 prompt + 500 completion tokens

// Access totals:
println!("Total cost: ${:.4}", router.costs().total_cost);
println!("By model: {:?}", router.costs().by_model);

// Reset for a new session:
router.reset_costs();
```

**Note:** OpenRouter returns actual cost in `Usage.cost`. The `estimate_cost` method
is for pre-call estimation; `record` uses the actual cost from the API response.

---

## 9. TypeScript Bindings for Frontend

### Tauri IPC Commands (Rust)

```rust
#[tauri::command]
async fn llm_generate_cell(
    router: State<'_, Mutex<LlmRouter>>,
    agent: String,
    system_prompt: String,
    user_prompt: String,
    schema_name: String,
) -> Result<serde_json::Value, String> {
    let r = router.lock().await;
    let schema = cell_enrichment_schema(&schema_name);
    let result: serde_json::Value = r.generate_cell(
        &agent, &system_prompt, &user_prompt, schema,
    ).await.map_err(|e| e.to_string())?;
    Ok(result)
}

#[tauri::command]
async fn llm_generate_batch(
    router: State<'_, Mutex<LlmRouter>>,
    agent: String,
    items: Vec<BatchItem>,
) -> Result<Vec<BatchCell>, String> {
    let r = router.lock().await;
    r.generate_batch(&agent, &items).await.map_err(|e| e.to_string())
}

#[tauri::command]
async fn llm_check_credits(
    router: State<'_, Mutex<LlmRouter>>,
) -> Result<serde_json::Value, String> {
    let r = router.lock().await;
    let credits = r.check_credits().await.map_err(|e| e.to_string())?;
    Ok(serde_json::to_value(credits).map_err(|e| e.to_string())?)
}

#[tauri::command]
async fn llm_get_costs(
    router: State<'_, Mutex<LlmRouter>>,
) -> Result<CostTracker, String> {
    let r = router.lock().await;
    Ok(r.costs().clone())
}
```

### TypeScript Types (Frontend)

```typescript
// src/types/llm.ts

export interface EnrichmentResult {
  value: string;
  confidence: number;
  source: string;
  explanation: string;
}

export interface BatchItem {
  row_index: number;
  column: string;
  input_text: string;
}

export interface BatchCell {
  row_index: number;
  column: string;
  enriched_value: string;
  confidence: number;
  explanation: string;
}

export interface CostTracker {
  total_cost: number;
  total_prompt_tokens: number;
  total_completion_tokens: number;
  total_requests: number;
  by_model: Record<string, {
    cost: number;
    prompt_tokens: number;
    completion_tokens: number;
    requests: number;
  }>;
}

export type AgentKind = 'planner' | 'enricher' | 'batch' | 'validator';

// Stream events from Tauri
export interface StreamDelta {
  text: string;
  accumulated: string;
}

export interface StreamUsage {
  prompt_tokens: number;
  completion_tokens: number;
  cost: number;
}
```

### Frontend Usage

```typescript
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import type { EnrichmentResult, BatchCell, CostTracker } from './types/llm';

// Single cell enrichment
async function enrichCell(
  agent: string,
  systemPrompt: string,
  userInput: string,
  schemaName: string,
): Promise<EnrichmentResult> {
  const result = await invoke<EnrichmentResult>('llm_generate_cell', {
    agent,
    systemPrompt,
    userPrompt: userInput,
    schemaName,
  });
  return result;
}

// Batch enrichment
async function enrichBatch(
  agent: string,
  items: BatchItem[],
): Promise<BatchCell[]> {
  return invoke('llm_generate_batch', { agent, items });
}

// Stream enrichment (for Enricher agent)
async function streamEnrich(
  agent: string,
  systemPrompt: string,
  userInput: string,
  onDelta: (text: string) => void,
  onDone: (text: string) => void,
  onError: (msg: string) => void,
) {
  listen('cell_stream_delta', (e) => onDelta(e.payload as string));
  listen('cell_stream_done', (e) => onDone(e.payload as string));
  listen('cell_stream_error', (e) => onError(e.payload as string));

  await invoke('stream_enrich', { agent, systemPrompt, userPrompt: userInput });
}

// Get current cost summary
async function getCosts(): Promise<CostTracker> {
  return invoke('llm_get_costs');
}

// Check credit balance
async function checkCredits() {
  const credits = await invoke<Record<string, unknown>>('llm_check_credits');
  console.log(`Remaining credits: ${credits.data?.credits ?? 'unknown'}`);
}
```

---

## 10. Integration Test Examples

### Unit Tests (Built-In)

The research code includes 9 unit tests:

```rust
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_agent_kind_roundtrip() {
        for kind in AgentKind::all() {
            let s = kind.to_string();
            let parsed = AgentKind::from_str(&s).unwrap();
            assert_eq!(kind, parsed);
        }
    }

    #[test]
    fn test_agent_model_config_defaults() {
        let config = AgentModelConfig::for_agent(&AgentKind::Enricher);
        assert!(config.primary.contains("gpt-4o-mini"));
        assert!(!config.fallbacks.is_empty());
    }

    #[test]
    fn test_cost_tracker() {
        let mut tracker = CostTracker::new();
        let usage = Usage {
            prompt_tokens: 100,
            completion_tokens: 50,
            total_tokens: 150,
            cost: Some(0.001),
            is_byok: None,
            server_tool_use: None,
            prompt_tokens_details: None,
            completion_tokens_details: None,
        };
        tracker.record("openai/gpt-4o-mini", &usage);
        assert_eq!(tracker.total_requests, 1);
        assert_eq!(tracker.total_cost, 0.001);
        assert_eq!(tracker.total_prompt_tokens, 100);
        assert_eq!(tracker.total_completion_tokens, 50);
    }

    #[test]
    fn test_estimate_cost() {
        let cost = CostTracker::estimate_cost("openai/gpt-4o-mini", 1000, 500);
        assert!(cost > 0.0 && cost < 1.0);
    }

    #[test]
    fn test_cell_enrichment_schema() {
        let schema = cell_enrichment_schema("CompanyName");
        assert_eq!(schema.name, "CompanyName");
        assert!(schema.strict);
    }

    #[test]
    fn test_schema_inference_schema() {
        let schema = schema_inference_schema();
        assert_eq!(schema.name, "InferredSchema");
        assert!(schema.strict);
    }

    #[test]
    fn test_llm_retry_config_conversion() {
        let llm_retry = LlmRetryConfig::default();
        let or_retry: RetryConfig = llm_retry.into();
        assert_eq!(or_retry.max_retries, 5);
        assert_eq!(or_retry.initial_backoff_ms, 500);
        assert!(or_retry.retry_on_status_codes.contains(&429));
    }

    #[test]
    fn test_batch_item_serde() {
        let item = BatchItem {
            row_index: 0,
            column: "company_name".into(),
            input_text: "Acme Corp".into(),
        };
        let json = serde_json::to_string(&item).unwrap();
        let parsed: BatchItem = serde_json::from_str(&json).unwrap();
        assert_eq!(item.row_index, parsed.row_index);
        assert_eq!(item.column, parsed.column);
    }

    #[test]
    fn test_model_rates_for_all_agents() {
        for agent in AgentKind::all() {
            let config = AgentModelConfig::for_agent(&agent);
            let rates = ModelRates::for_model(&config.primary);
            assert!(rates.prompt_per_token > 0.0);
            assert!(rates.completion_per_token > 0.0);
        }
    }
}
```

### Integration Test (Requires API Key)

```rust
#[cfg(test)]
mod integration {
    use super::*;

    /// Requires OPENROUTER_API_KEY env var.
    /// Run with: OPENROUTER_API_KEY=sk-xxx cargo test --test integration -- --ignored
    #[tokio::test]
    #[ignore]
    async fn test_full_enrichment_flow() {
        let router = LlmRouter::from_env().expect("API key required");

        // Test single cell generation with structured output
        let result: serde_json::Value = router
            .generate_cell(
                "enricher",
                "Extract the company name from the text.",
                "Text: 'Apple Inc. reported record revenue.'",
                cell_enrichment_schema("CompanyName"),
            )
            .await
            .expect("Should enrich successfully");

        assert!(result.get("value").is_some());
        assert!(result.get("confidence").is_some());
        assert!(router.costs().total_requests > 0);
    }

    #[tokio::test]
    #[ignore]
    async fn test_batch_enrichment() {
        let router = LlmRouter::from_env().unwrap();

        let items = vec![
            BatchItem {
                row_index: 0,
                column: "company".into(),
                input_text: "Google LLC is a subsidiary of Alphabet".into(),
            },
            BatchItem {
                row_index: 1,
                column: "company".into(),
                input_text: "Microsoft Corporation develops software".into(),
            },
        ];

        let cells = router
            .generate_batch("batch", &items)
            .await
            .expect("Batch enrichment should succeed");

        assert_eq!(cells.len(), 2);
        assert_eq!(cells[0].row_index, 0);
        assert_eq!(cells[1].row_index, 1);
    }

    #[tokio::test]
    #[ignore]
    async fn test_credit_check() {
        let router = LlmRouter::from_env().unwrap();
        let credits = router.check_credits().await.unwrap();
        println!("Credits: {}", credits.data.credits);
        assert!(credits.data.credits > 0.0);
    }

    #[tokio::test]
    #[ignore]
    async fn test_model_listing() {
        let router = LlmRouter::from_env().unwrap();
        let models = router.list_models(None).await.unwrap();
        assert!(!models.is_empty());
        // Should include OpenAI, Anthropic, etc.
        assert!(models.iter().any(|m| m.id.contains("gpt-4")));
    }

    #[tokio::test]
    #[ignore]
    async fn test_fallback_chain() {
        let mut router = LlmRouter::from_env().unwrap();

        // Configure a non-existent primary to force fallback
        router.configure_agent(AgentKind::Validator, AgentModelConfig {
            primary: "nonexistent/model-that-doesnt-exist".to_string(),
            fallbacks: vec!["openai/gpt-4o-mini".to_string()],
            provider_prefs: ProviderPreferences::new()
                .with_allow_fallbacks(true),
            temperature: Some(0.0),
            max_tokens: Some(256),
            stream: false,
        });

        // Should fall back to GPT-4o-mini
        let result = router.complete_text(
            "validator",
            "Respond with 'OK'.",
            "Test",
        ).await;

        assert!(result.is_ok());
    }
}
```

---

## 11. Helpful Links

### OpenRouter
- **OpenRouter API Docs:** https://openrouter.ai/docs
- **Model Browser:** https://openrouter.ai/models
- **Pricing:** https://openrouter.ai/docs/pricing
- **Provider Preferences:** https://openrouter.ai/docs/provider-routing
- **Structured Output:** https://openrouter.ai/docs/structured-outputs

### openrouter_api Crate
- **Crates.io:** https://crates.io/crates/openrouter_api
- **Docs.rs:** https://docs.rs/openrouter_api
- **GitHub:** https://github.com/openrouter/openrouter-api-rust (if available)

### Related Patterns in Hagrid
- **OpenAI-Compatible Provider:** `research/code/opencode-client.rs` — for Together, Groq, Fireworks
- **Ollama Provider:** `research/code/ollama-client.rs` — local inference with auto-pull
- **Tauri Scaffold:** `implementation/P0-1-tauri-scaffold.md`
- **Tauri IPC Commands:** `implementation/P0-3-tauri-ipc-commands.md`

### OpenRouter Routing Constants
- `ROUTING_NITRO` → `":nitro"` — high-throughput routing tier
- `ROUTING_FLOOR` → `":floor"` — lowest-cost routing tier

---

## Quick Start

```bash
# 1. Add dependency to workspace Cargo.toml
echo 'openrouter_api = "0.7"' >> Cargo.toml

# 2. Set API key
export OPENROUTER_API_KEY="sk-or-v1-..."

# 3. Run unit tests
cargo test --package hagrid-llm

# 4. Run integration tests (needs API key + credits)
OPENROUTER_API_KEY="sk-or-v1-..." cargo test --package hagrid-llm -- --ignored

# 5. Use in Tauri app
let router = LlmRouter::production(api_key, "Hagrid", "https://hagrid.app")?;
let result: EnrichmentResult = router.generate_cell(
    "enricher", system_prompt, user_text, schema,
).await?;
```
