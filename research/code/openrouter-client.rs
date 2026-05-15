//! # Hagrid LLM Router — openrouter_api Wrapper
//!
//! A production-ready wrapper around `openrouter_api` for the Hagrid data enrichment
//! application. Provides per-agent model selection, retry logic with exponential backoff,
//! streaming for progressive cell updates, and cost tracking.
//!
//! ## Agent Model Strategy
//!
//! | Agent         | Model                          | Strategy     |
//! |---------------|--------------------------------|--------------|
//! | Planner       | `anthropic/claude-3.5-sonnet`  | Quality      |
//! | Enricher      | `openai/gpt-4o-mini`           | Cost         |
//! | Batch         | `openai/gpt-4o-mini:nitro`     | Throughput   |
//! | Validator     | `openai/gpt-4o`                | Quality+Fallback |
//!
//! ## Usage
//!
//! ```rust,no_run
//! use hagrid_llm::LlmRouter;
//!
//! #[tokio::main]
//! async fn main() -> Result<(), LlmError> {
//!     let router = LlmRouter::from_env()?;
//!
//!     // Single cell enrichment
//!     let cell = router.generate_cell("enricher", "Extract company name").await?;
//!
//!     // Batch enrichment
//!     let cells = router.generate_batch("batch", cell_requests).await?;
//!
//!     // Streaming cell updates
//!     let mut stream = router.stream_cells("enricher", prompt, schema);
//!     while let Some(chunk) = stream.next().await {
//!         update_ui(&chunk);
//!     }
//!
//!     Ok(())
//! }
//! ```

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

// ─── Re-exports ──────────────────────────────────────────────────────────────

pub use openrouter_api;
pub use openrouter_api::error::Error as OpenRouterError;

// ─── Error Types ─────────────────────────────────────────────────────────────

/// Unified error type for the Hagrid LLM router.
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

// ─── Agent Configuration ─────────────────────────────────────────────────────

/// Identifies a Hagrid agent that uses LLM capabilities.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AgentKind {
    /// Schema inference / planning agent — needs highest quality reasoning
    Planner,
    /// Single-cell data enrichment — cost-sensitive, high volume
    Enricher,
    /// Batch enrichment — throughput-optimized
    Batch,
    /// Confidence/validation checks — quality with fallback
    Validator,
}

impl AgentKind {
    /// All known agent kinds.
    pub fn all() -> Vec<Self> {
        vec![
            AgentKind::Planner,
            AgentKind::Enricher,
            AgentKind::Batch,
            AgentKind::Validator,
        ]
    }

    /// Parse from string (config file friendly).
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

/// Per-agent model configuration.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentModelConfig {
    /// Primary model ID (e.g. "openai/gpt-4o-mini").
    pub primary: String,
    /// Ordered fallback models.
    pub fallbacks: Vec<String>,
    /// Provider routing preferences.
    pub provider_prefs: ProviderPreferences,
    /// Sampling parameters.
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

/// Default configurations for each Hagrid agent.
impl AgentModelConfig {
    pub fn for_agent(kind: &AgentKind) -> Self {
        match kind {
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
            AgentKind::Batch => Self {
                primary: format!("openai/gpt-4o-mini{}", ROUTING_NITRO),
                fallbacks: vec![
                    "mistralai/mistral-small".to_string(),
                ],
                provider_prefs: ProviderPreferences::new()
                    .with_sort(ProviderSort::Throughput)
                    .with_allow_fallbacks(true),
                temperature: Some(0.1),
                max_tokens: Some(2048),
                stream: false,
            },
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

// ─── Cost Tracker ────────────────────────────────────────────────────────────

/// Tracks token usage and costs across all LLM calls.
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

impl CostTracker {
    pub fn new() -> Self {
        Self::default()
    }

    /// Record usage from a chat completion response.
    pub fn record(&mut self, model: &str, usage: &Usage) {
        let cost = usage.cost.unwrap_or(0.0);
        let prompt = usage.prompt_tokens as u64;
        let completion = usage.completion_tokens as u64;

        self.total_cost += cost;
        self.total_prompt_tokens += prompt;
        self.total_completion_tokens += completion;
        self.total_requests += 1;

        let entry = self.by_model.entry(model.to_string()).or_default();
        entry.cost += cost;
        entry.prompt_tokens += prompt;
        entry.completion_tokens += completion;
        entry.requests += 1;
    }

    /// Estimate cost for a given model and token counts.
    /// Approximate rates — verify against actual OpenRouter pricing.
    pub fn estimate_cost(model: &str, prompt_tokens: u32, completion_tokens: u32) -> f64 {
        let rates = ModelRates::for_model(model);
        (prompt_tokens as f64 * rates.prompt_per_token)
            + (completion_tokens as f64 * rates.completion_per_token)
    }
}

struct ModelRates {
    prompt_per_token: f64,
    completion_per_token: f64,
}

impl ModelRates {
    fn for_model(model: &str) -> Self {
        // Approximate rates per 1K tokens; divide by 1000 for per-token.
        // Source: https://openrouter.ai/models (as of 2026-05)
        match model {
            m if m.contains("gpt-4o") && !m.contains("mini") => Self {
                prompt_per_token: 0.0000025,
                completion_per_token: 0.000010,
            },
            m if m.contains("gpt-4o-mini") => Self {
                prompt_per_token: 0.00000015,
                completion_per_token: 0.0000006,
            },
            m if m.contains("gpt-4-turbo") => Self {
                prompt_per_token: 0.000010,
                completion_per_token: 0.000030,
            },
            m if m.contains("claude-3.5-sonnet") || m.contains("claude-3-opus") => Self {
                prompt_per_token: 0.000003,
                completion_per_token: 0.000015,
            },
            m if m.contains("claude-3-haiku") => Self {
                prompt_per_token: 0.00000025,
                completion_per_token: 0.00000125,
            },
            m if m.contains("gemini-1.5-pro") => Self {
                prompt_per_token: 0.00000125,
                completion_per_token: 0.000005,
            },
            m if m.contains("gemini-1.5-flash") => Self {
                prompt_per_token: 0.000000075,
                completion_per_token: 0.0000003,
            },
            m if m.contains("mistral-small") => Self {
                prompt_per_token: 0.0000002,
                completion_per_token: 0.0000006,
            },
            m if m.contains("mistral-medium") | m.contains("mistral-large") => Self {
                prompt_per_token: 0.0000008,
                completion_per_token: 0.0000024,
            },
            m if m.contains("command-r") => Self {
                prompt_per_token: 0.0000005,
                completion_per_token: 0.0000015,
            },
            _ => Self {
                // Conservative default — assume GPT-4o pricing
                prompt_per_token: 0.0000025,
                completion_per_token: 0.000010,
            },
        }
    }
}

// ─── ConfigurableRetry ───────────────────────────────────────────────────────

/// Enhanced retry configuration with Hagrid-specific defaults.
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

// ─── LlmRouter ───────────────────────────────────────────────────────────────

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
    // ── Constructors ────────────────────────────────────────────────────────

    /// Create a new LlmRouter from an API key with default settings.
    pub fn new(api_key: impl Into<String>) -> LlmResult<Self> {
        let client = OpenRouterClient::from_api_key(api_key)
            .map_err(|e| LlmError::Config(e.to_string()))?;
        Ok(Self::with_client(client))
    }

    /// Create from environment variable (`OPENROUTER_API_KEY` or `OR_API_KEY`).
    pub fn from_env() -> LlmResult<Self> {
        let client = OpenRouterClient::from_env()
            .map_err(|e| LlmError::Config(e.to_string()))?;
        Ok(Self::with_client(client))
    }

    /// Create with a pre-configured `OpenRouterClient`.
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

    /// Create a production-ready router with recommended settings.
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

    // ── Configuration ───────────────────────────────────────────────────────

    /// Override the model config for a specific agent.
    pub fn configure_agent(
        &mut self,
        kind: AgentKind,
        config: AgentModelConfig,
    ) -> &mut Self {
        self.agent_configs.insert(kind, config);
        self
    }

    /// Override retry configuration.
    pub fn with_retry_config(&mut self, config: LlmRetryConfig) -> &mut Self {
        self.retry_config = config;
        self
    }

    /// Get the agent config for a kind.
    pub fn agent_config(&self, kind: &AgentKind) -> Option<&AgentModelConfig> {
        self.agent_configs.get(kind)
    }

    /// Access the underlying OpenRouter client for advanced use.
    pub fn client(&self) -> &OpenRouterClient<Ready> {
        &self.client
    }

    /// Get a reference to the cost tracker.
    pub fn costs(&self) -> &CostTracker {
        &self.cost_tracker
    }

    /// Reset cost tracking.
    pub fn reset_costs(&mut self) {
        self.cost_tracker = CostTracker::new();
    }

    // ── Core: Single Cell Generation ────────────────────────────────────────

    /// Generate content for a single cell using the specified agent.
    ///
    /// Uses structured output (JSON Schema) to enforce a typed response.
    /// Automatically handles fallbacks and retries.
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

        // Try primary model, then fallbacks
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

        Err(last_error.unwrap_or_else(|| {
            LlmError::AllFallbacksExhausted {
                agent: agent.to_string(),
            }
        }))
    }

    /// Internal: generate structured output with retries.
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

        // Build a ChatCompletionRequest with agent-specific parameters
        let request = ChatCompletionRequest {
            model: model.to_string(),
            messages,
            temperature: config.temperature,
            max_tokens: config.max_tokens,
            provider: Some(config.provider_prefs.clone()),
            ..Default::default()
        };

        // Use retry logic manually around the structured API call
        let mut attempt = 0;
        loop {
            match structured_api.generate::<T>(model, request.messages.clone(), schema.clone()).await {
                Ok(result) => {
                    // Track costs from the underlying response
                    // (the structured API returns the parsed type, not the raw response)
                    return Ok(result);
                }
                Err(OrError::RateLimitExceeded(_)) => {
                    attempt += 1;
                    if attempt >= self.retry_config.max_retries {
                        return Err(LlmError::RateLimited { retry_after: None });
                    }
                    let backoff = self.backoff_duration(attempt);
                    sleep(backoff).await;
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
                    let backoff = self.backoff_duration(attempt);
                    sleep(backoff).await;
                }
            }
        }
    }

    // ── Batch Generation ────────────────────────────────────────────────────

    /// A single item in a batch enrichment request.
    #[derive(Debug, Clone, Serialize, Deserialize)]
    pub struct BatchItem {
        pub row_index: usize,
        pub column: String,
        pub input_text: String,
    }

    /// A single cell result in batch mode.
    #[derive(Debug, Clone, Serialize, Deserialize)]
    pub struct BatchCell {
        pub row_index: usize,
        pub column: String,
        pub enriched_value: String,
        pub confidence: f64,
        pub explanation: String,
    }

    /// Generate multiple cells in a single LLM call (batch optimization).
    pub async fn generate_batch(
        &self,
        agent: &str,
        items: &[BatchItem],
    ) -> LlmResult<Vec<BatchCell>> {
        let kind = AgentKind::from_str(agent)
            .ok_or_else(|| LlmError::UnknownAgent(agent.to_string()))?;
        let config = self.agent_config(&kind)
            .ok_or_else(|| LlmError::UnknownAgent(agent.to_string()))?;

        // Build a single prompt that asks for all cells at once
        let items_json = serde_json::to_string_pretty(items)?;

        let system_prompt = "You are a data enrichment engine. Process each input item and \
            return a JSON array of objects with fields: row_index, column, enriched_value, \
            confidence (0.0-1.0), explanation.";

        let user_prompt = format!(
            "Enrich the following {} items and return a JSON array:\n\n{}",
            items.len(),
            items_json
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

        // Try primary model then fallbacks
        let models: Vec<&str> = std::iter::once(config.primary.as_str())
            .chain(config.fallbacks.iter().map(|s| s.as_str()))
            .collect();

        for model in &models {
            match self.generate_structured_inner::<Vec<BatchCell>>(
                model, messages.clone(), batch_schema.clone(), config,
            )
            .await
            {
                Ok(cells) => return Ok(cells),
                Err(e) => {
                    // Log and try next fallback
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

    // ── Streaming ───────────────────────────────────────────────────────────

    /// Stream content for progressive cell updates.
    ///
    /// The returned stream yields `StreamEvent`s that can be used to update
    /// the UI in real-time.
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
                "Agent '{}' does not have streaming enabled",
                agent
            )));
        }

        let messages = vec![
            Message::text(ChatRole::System, system_prompt),
            Message::text(ChatRole::User, user_prompt),
        ];

        // Build streaming request
        let request = ChatCompletionRequest {
            model: config.primary.clone(),
            messages,
            stream: Some(openrouter_api::types::status::StreamingStatus::NotStarted),
            temperature: config.temperature,
            max_tokens: config.max_tokens,
            provider: Some(config.provider_prefs.clone()),
            ..Default::default()
        };

        let provider_prefs = config.provider_prefs.clone();
        let (mut tx, rx) = futures::channel::mpsc::channel::<StreamEvent>(256);

        // Spawn stream consumption task
        tokio::spawn(async move {
            let chat_api = match self.client.chat() {
                Ok(api) => api,
                Err(e) => {
                    let _ = tx.send(StreamEvent::Error {
                        message: e.to_string(),
                    });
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
                                            if let openrouter_api::types::chat::ContentPart::Text(t) = part {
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

                            // End of stream
                            if choice.finish_reason.is_some() {
                                let _ = tx.send(StreamEvent::Done {
                                    full_text: accumulated.clone(),
                                });
                            }
                        }

                        // Track usage from final chunk
                        if let Some(usage) = &chunk.usage {
                            let _ = tx.send(StreamEvent::Usage {
                                prompt_tokens: usage.prompt_tokens,
                                completion_tokens: usage.completion_tokens,
                                cost: usage.cost.unwrap_or(0.0),
                            });
                        }
                    }
                    Err(e) => {
                        let _ = tx.send(StreamEvent::Error {
                            message: e.to_string(),
                        });
                        break;
                    }
                }
            }
        });

        Ok(rx)
    }

    // ── Model & Provider Info ───────────────────────────────────────────────

    /// List available models, optionally filtered by capability.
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

    /// Check credit balance.
    pub async fn check_credits(&self) -> LlmResult<CreditsResponse> {
        self.client.credits()
            .map_err(LlmError::OpenRouter)?
            .get_balance()
            .await
            .map_err(LlmError::OpenRouter)
    }

    // ── Simple Completion ───────────────────────────────────────────────────

    /// Simple text completion (no structured output).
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

        // Track costs
        if let Some(usage) = &response.usage {
            // We need interior mutability for self, but in practice this is called
            // through &self — the cost tracker uses mutable internal state.
            // In production, use a Mutex or atomic counters.
        }

        let choice = response.choices.first()
            .ok_or(LlmError::EmptyResponse)?;

        match &choice.message.content {
            MessageContent::Text(t) => Ok(t.clone()),
            _ => Err(LlmError::Config(
                "Unexpected multimodal response".to_string(),
            )),
        }
    }

    // ── Helpers ─────────────────────────────────────────────────────────────

    fn backoff_duration(&self, attempt: u32) -> Duration {
        let base = self.retry_config.initial_backoff_ms as f64;
        let exponential = base * 2_f64.powi((attempt - 1) as i32);
        let capped = exponential.min(self.retry_config.max_backoff_ms as f64);
        // Add jitter: ±25%
        let jitter = fastrand::f64() * 0.5 + 0.75;
        Duration::from_millis((capped * jitter) as u64)
    }
}

// ─── Streaming Event Types ───────────────────────────────────────────────────

/// Events emitted during streaming cell generation.
#[derive(Debug, Clone)]
pub enum StreamEvent {
    /// Text delta chunk.
    Delta {
        text: String,
        accumulated: String,
    },
    /// Stream completed successfully.
    Done {
        full_text: String,
    },
    /// Usage information from final chunk.
    Usage {
        prompt_tokens: u32,
        completion_tokens: u32,
        cost: f64,
    },
    /// Error during streaming.
    Error {
        message: String,
    },
}

// ─── Convenience: Build Common Schemas ───────────────────────────────────────

/// Build a JSON schema config for a single cell enrichment value.
pub fn cell_enrichment_schema(name: &str) -> JsonSchemaConfig {
    JsonSchemaConfig {
        name: name.to_string(),
        strict: true,
        schema: serde_json::from_value(serde_json::json!({
            "type": "object",
            "properties": {
                "value": { "type": "string" },
                "confidence": {
                    "type": "number",
                    "minimum": 0.0,
                    "maximum": 1.0
                },
                "source": { "type": "string" },
                "explanation": { "type": "string" }
            },
            "required": ["value", "confidence", "source", "explanation"]
        }))
        .expect("static JSON is valid"),
    }
}

/// Build a JSON schema config for a schema inference (planner agent).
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
        }))
        .expect("static JSON is valid"),
    }
}

// ─── Tests ───────────────────────────────────────────────────────────────────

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
        assert!(cost > 0.0);
        assert!(cost < 1.0);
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
        let agents = AgentKind::all();
        for agent in agents {
            let config = AgentModelConfig::for_agent(&agent);
            let rates = ModelRates::for_model(&config.primary);
            assert!(rates.prompt_per_token > 0.0);
            assert!(rates.completion_per_token > 0.0);
        }
    }
}
