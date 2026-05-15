//! # OpenAI-Compatible Provider Client for Hagrid
//!
//! A lightweight, production-ready Rust client for any OpenAI-compatible LLM API provider,
//! including OpenCode Go, Together AI, Groq, Fireworks, Ollama, and LM Studio.
//!
//! ## Architecture
//!
//! ```text
//! ┌─────────────────────────────────────────────────────┐
//! │                    LlmRouter                        │
//! │  (HashMap<ProviderName, Box<dyn LlmProvider>>)      │
//! ├─────────────────────────────────────────────────────┤
//! │               LlmProvider trait                     │
//! │  ┌──────────────┐  ┌──────────────┐  ┌───────────┐ │
//! │  │ OpenRouter   │  │  OpenAIMsg   │  │  Ollama   │ │
//! │  │ (native)     │  │ (any OpenAI  │  │ (local)   │ │
//! │  │              │  │  compat)     │  │           │ │
//! │  └──────────────┘  └──────────────┘  └───────────┘ │
//! └─────────────────────────────────────────────────────┘
//! ```
//!
//! ## Usage
//!
//! ```rust,no_run
//! use hagrid_llm::provider::OpenAiCompatibleProvider;
//!
//! // Configure for OpenCode Go
//! let opencode = OpenAiCompatibleProvider::new(
//!     "https://opencode.ai/zen/go/v1".parse().unwrap(),
//!     Some("sk-6as...txLG"),
//!     "opencode/deepseek-v4-flash",
//!     30,
//! )?;
//!
//! // Configure for Together AI
//! let together = OpenAiCompatibleProvider::new(
//!     "https://api.together.xyz/v1".parse().unwrap(),
//!     Some("sk-..."),
//!     "meta-llama/Llama-3.3-70B-Instruct-Turbo",
//!     30,
//! )?;
//!
//! // Configure for local Ollama (no API key needed)
//! let ollama = OpenAiCompatibleProvider::new_anonymous(
//!     "http://localhost:11434/v1".parse().unwrap(),
//!     "llama3.2",
//! )?;
//!
//! // Use via the LlmProvider trait
//! let response = opencode.chat(my_request).await?;
//! let mut stream = opencode.chat_stream(my_request).await?;
//! ```

use async_trait::async_trait;
use futures::stream::{BoxStream, StreamExt};
use reqwest::{
    header::{AUTHORIZATION, CONTENT_TYPE},
    Client, ClientBuilder, Url,
};
use serde::{Deserialize, Serialize};
use std::time::Duration;
use thiserror::Error;
use tokio_util::codec::{FramedRead, LinesCodec};
use tokio_util::io::StreamReader;

// ─── Re-exports ──────────────────────────────────────────────────────────────

pub use serde_json::Value as JsonValue;

// ─── Error Types ─────────────────────────────────────────────────────────────

/// Errors that can occur when communicating with an OpenAI-compatible provider.
#[derive(Error, Debug)]
pub enum ProviderError {
    #[error("HTTP request failed: {0}")]
    Http(#[from] reqwest::Error),

    #[error("Stream read error: {0}")]
    Stream(String),

    #[error("Parse error: {0}")]
    Parse(#[from] serde_json::Error),

    #[error("API error: {code} — {message}")]
    Api { code: u16, message: String, error_type: Option<String> },

    #[error("Authentication failed: {0}")]
    Auth(String),

    #[error("Rate limited (retry after: {retry_after:?})")]
    RateLimited { retry_after: Option<Duration> },

    #[error("Context length exceeded for {model}: {message}")]
    ContextTooLong { model: String, message: String },

    #[error("Model not available: {0}")]
    ModelNotAvailable(String),

    #[error("Configuration error: {0}")]
    Config(String),

    #[error("No content in response")]
    EmptyResponse,

    #[error("Timeout after {duration}: {operation}")]
    Timeout { duration: Duration, operation: String },
}

impl ProviderError {
    /// Whether this error is likely retryable with backoff.
    pub fn is_retryable(&self) -> bool {
        matches!(
            self,
            Self::Http(_)
                | Self::RateLimited { .. }
                | Self::Api { code: 429 | 500 | 502 | 503 | 504, .. }
        )
    }
}

/// Result type for provider operations.
pub type ProviderResult<T> = Result<T, ProviderError>;

// ─── Provider Configuration ──────────────────────────────────────────────────

/// Configuration for an OpenAI-compatible LLM provider.
///
/// This struct is serializable for config file loading.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProviderConfig {
    /// Human-readable provider name (e.g. "opencode", "together", "groq").
    pub name: String,
    /// API base URL (e.g. "https://opencode.ai/zen/go/v1").
    pub base_url: String,
    /// API key. None for Ollama/LM Studio (anonymous).
    pub api_key: Option<String>,
    /// Default model ID for this provider.
    pub default_model: String,
    /// Request timeout in seconds.
    #[serde(default = "default_timeout")]
    pub timeout_secs: u64,
    /// Max retries on error.
    #[serde(default = "default_retries")]
    pub max_retries: u32,
    /// Max tokens to generate.
    pub max_tokens: Option<u32>,
    /// Default temperature.
    pub temperature: Option<f32>,
}

fn default_timeout() -> u64 { 30 }
fn default_retries() -> u32 { 3 }

impl ProviderConfig {
    /// Quick config for OpenCode Go.
    pub fn opencode(api_key: impl Into<String>) -> Self {
        Self {
            name: "opencode".into(),
            base_url: "https://opencode.ai/zen/go/v1".into(),
            api_key: Some(api_key.into()),
            default_model: "opencode/deepseek-v4-flash".into(),
            timeout_secs: 30,
            max_retries: 3,
            max_tokens: Some(2048),
            temperature: Some(0.3),
        }
    }

    /// Quick config for Together AI.
    pub fn together(api_key: impl Into<String>) -> Self {
        Self {
            name: "together".into(),
            base_url: "https://api.together.xyz/v1".into(),
            api_key: Some(api_key.into()),
            default_model: "meta-llama/Llama-3.3-70B-Instruct-Turbo".into(),
            timeout_secs: 60,
            max_retries: 3,
            max_tokens: Some(2048),
            temperature: Some(0.3),
        }
    }

    /// Quick config for Groq.
    pub fn groq(api_key: impl Into<String>) -> Self {
        Self {
            name: "groq".into(),
            base_url: "https://api.groq.com/openai/v1".into(),
            api_key: Some(api_key.into()),
            default_model: "llama3-70b-8192".into(),
            timeout_secs: 30,
            max_retries: 3,
            max_tokens: Some(2048),
            temperature: Some(0.3),
        }
    }

    /// Quick config for Fireworks.
    pub fn fireworks(api_key: impl Into<String>) -> Self {
        Self {
            name: "fireworks".into(),
            base_url: "https://api.fireworks.ai/inference/v1".into(),
            api_key: Some(api_key.into()),
            default_model: "accounts/fireworks/models/llama-v3p3-70b-instruct".into(),
            timeout_secs: 60,
            max_retries: 3,
            max_tokens: Some(2048),
            temperature: Some(0.3),
        }
    }

    /// Quick config for Ollama (local).
    pub fn ollama(model: impl Into<String>) -> Self {
        Self {
            name: "ollama".into(),
            base_url: "http://localhost:11434/v1".into(),
            api_key: None,
            default_model: model.into(),
            timeout_secs: 120,
            max_retries: 2,
            max_tokens: Some(4096),
            temperature: Some(0.7),
        }
    }

    /// Quick config for LM Studio (local).
    pub fn lm_studio(model: impl Into<String>) -> Self {
        Self {
            name: "lm-studio".into(),
            base_url: "http://localhost:1234/v1".into(),
            api_key: None,
            default_model: model.into(),
            timeout_secs: 120,
            max_retries: 2,
            max_tokens: Some(4096),
            temperature: Some(0.7),
        }
    }
}

// ─── Request/Response Types (OpenAI-Compatible) ──────────────────────────────

/// A chat message in the OpenAI format.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatMessage {
    pub role: ChatRole,
    pub content: String,
}

/// Role of a chat message.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum ChatRole {
    System,
    User,
    Assistant,
    Tool,
}

impl ChatRole {
    pub fn as_str(&self) -> &'static str {
        match self {
            ChatRole::System => "system",
            ChatRole::User => "user",
            ChatRole::Assistant => "assistant",
            ChatRole::Tool => "tool",
        }
    }
}

/// Response format configuration for structured output.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ResponseFormat {
    #[serde(rename = "text")]
    Text,
    JsonObject,
    JsonSchema { schema: JsonValue },
}

/// Request body for `POST /v1/chat/completions`.
#[derive(Debug, Clone, Serialize)]
pub struct ChatCompletionRequest {
    pub model: String,
    pub messages: Vec<ChatMessage>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stream: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_tokens: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub temperature: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub top_p: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stop: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub seed: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub response_format: Option<ResponseFormat>,
    /// Extra body fields for provider-specific parameters.
    #[serde(skip_serializing_if = "Option::is_none", flatten)]
    pub extra: Option<JsonValue>,
}

impl Default for ChatCompletionRequest {
    fn default() -> Self {
        Self {
            model: String::new(),
            messages: Vec::new(),
            stream: None,
            max_tokens: Some(2048),
            temperature: Some(0.3),
            top_p: None,
            stop: None,
            seed: None,
            response_format: None,
            extra: None,
        }
    }
}

/// Response from `POST /v1/chat/completions` (non-streaming).
#[derive(Debug, Deserialize)]
pub struct ChatCompletionResponse {
    pub id: String,
    pub object: String,
    pub created: i64,
    pub model: String,
    pub choices: Vec<Choice>,
    pub usage: Option<Usage>,
}

/// A single choice (non-streaming).
#[derive(Debug, Deserialize)]
pub struct Choice {
    pub index: u32,
    pub message: ChatMessage,
    pub finish_reason: Option<String>,
    pub logprobs: Option<JsonValue>,
}

/// Token usage information.
#[derive(Debug, Clone, Deserialize)]
pub struct Usage {
    pub prompt_tokens: u32,
    pub completion_tokens: u32,
    pub total_tokens: u32,
}

/// A streaming chunk from `POST /v1/chat/completions` with `stream: true`.
#[derive(Debug, Deserialize)]
pub struct ChatCompletionChunk {
    pub id: String,
    pub object: String,
    pub created: i64,
    pub model: String,
    pub choices: Vec<ChoiceStream>,
    pub usage: Option<Usage>,
}

/// A single streaming choice (carries delta, not full message).
#[derive(Debug, Deserialize)]
pub struct ChoiceStream {
    pub index: u32,
    pub delta: StreamDelta,
    pub finish_reason: Option<String>,
    pub logprobs: Option<JsonValue>,
}

/// The delta content in a streaming chunk.
#[derive(Debug, Deserialize)]
pub struct StreamDelta {
    #[serde(default)]
    pub role: Option<String>,
    #[serde(default)]
    pub content: Option<String>,
    /// Reasoning/thinking tokens (DeepSeek-R1, Claude extended thinking).
    #[serde(default)]
    pub reasoning: Option<String>,
}

/// Response from `GET /v1/models`.
#[derive(Debug, Deserialize)]
pub struct ModelsResponse {
    pub object: String,
    pub data: Vec<ModelInfo>,
}

#[derive(Debug, Deserialize)]
pub struct ModelInfo {
    pub id: String,
    pub object: String,
    pub created: i64,
    pub owned_by: String,
}

// ─── Stream Events ───────────────────────────────────────────────────────────

/// Events emitted during streaming chat completion.
#[derive(Debug, Clone)]
pub enum StreamEvent {
    /// A text delta chunk.
    Delta {
        text: String,
        accumulated: String,
    },
    /// Reasoning tokens (thinking section).
    Reasoning {
        text: String,
        accumulated: String,
    },
    /// Stream finished successfully.
    Done {
        full_text: String,
    },
    /// Token usage from final chunk.
    Usage {
        prompt_tokens: u32,
        completion_tokens: u32,
        total_tokens: u32,
    },
    /// Error during streaming.
    Error {
        message: String,
    },
}

// ─── Provider Trait ──────────────────────────────────────────────────────────

/// Common trait for all LLM providers.
///
/// Any OpenAI-compatible API can implement this via `OpenAiCompatibleProvider`.
#[async_trait]
pub trait LlmProvider: Send + Sync {
    /// Human-readable provider name.
    fn name(&self) -> &str;

    /// Default model ID for this provider.
    fn default_model(&self) -> &str;

    /// Non-streaming chat completion.
    async fn chat(
        &self,
        request: ChatCompletionRequest,
    ) -> ProviderResult<ChatCompletionResponse>;

    /// Streaming chat completion — returns a stream of `StreamEvent`s.
    async fn chat_stream(
        &self,
        request: ChatCompletionRequest,
    ) -> ProviderResult<BoxStream<'static, StreamEvent>>;

    /// List available models.
    async fn list_models(&self) -> ProviderResult<Vec<ModelInfo>>;
}

// ─── OpenAI-Compatible Provider Implementation ───────────────────────────────

/// A provider that speaks the standard OpenAI chat completion API.
///
/// Works with:
/// - OpenCode Go (`https://opencode.ai/zen/go/v1`)
/// - Together AI (`https://api.together.xyz/v1`)
/// - Groq (`https://api.groq.com/openai/v1`)
/// - Fireworks (`https://api.fireworks.ai/inference/v1`)
/// - Ollama (`http://localhost:11434/v1`)
/// - LM Studio (`http://localhost:1234/v1`)
/// - Any OpenAI-compatible endpoint
#[derive(Debug, Clone)]
pub struct OpenAiCompatibleProvider {
    /// Provider config.
    pub config: ProviderConfig,
    /// Inner reqwest client.
    client: Client,
}

impl OpenAiCompatibleProvider {
    /// Create a new provider from a `ProviderConfig`.
    pub fn from_config(config: ProviderConfig) -> ProviderResult<Self> {
        let base_url = Url::parse(&config.base_url).map_err(|e| {
            ProviderError::Config(format!("Invalid base URL '{}': {}", config.base_url, e))
        })?;

        let mut builder = ClientBuilder::new()
            .timeout(Duration::from_secs(config.timeout_secs))
            .tcp_keepalive(Duration::from_secs(60));

        // Build default headers
        let mut headers = reqwest::header::HeaderMap::new();
        headers.insert(
            CONTENT_TYPE,
            reqwest::header::HeaderValue::from_static("application/json"),
        );
        if let Some(ref api_key) = config.api_key {
            let auth_value = format!("Bearer {}", api_key);
            headers.insert(
                AUTHORIZATION,
                reqwest::header::HeaderValue::from_str(&auth_value)
                    .map_err(|e| ProviderError::Config(format!("Invalid auth header: {}", e)))?,
            );
        }
        builder = builder.default_headers(headers);

        let client = builder
            .build()
            .map_err(|e| ProviderError::Config(format!("Failed to build HTTP client: {}", e)))?;

        Ok(Self { config, client })
    }

    /// Create a new provider with API key authentication.
    ///
    /// ```rust,no_run
    /// # use hagrid_llm::provider::OpenAiCompatibleProvider;
    /// let provider = OpenAiCompatibleProvider::new(
    ///     "https://opencode.ai/zen/go/v1".parse().unwrap(),
    ///     Some("sk-..."),
    ///     "opencode/deepseek-v4-flash",
    ///     30,
    /// )?;
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn new(
        base_url: Url,
        api_key: Option<impl Into<String>>,
        default_model: impl Into<String>,
        timeout_secs: u64,
    ) -> ProviderResult<Self> {
        let config = ProviderConfig {
            name: default_model.as_ref().split('/').next().unwrap_or("unknown").to_string(),
            base_url: base_url.to_string(),
            api_key: api_key.map(|k| k.into()),
            default_model: default_model.into(),
            timeout_secs,
            max_retries: 3,
            max_tokens: Some(2048),
            temperature: Some(0.3),
        };
        Self::from_config(config)
    }

    /// Create a new anonymous provider (no API key — for Ollama, LM Studio).
    pub fn new_anonymous(
        base_url: Url,
        default_model: impl Into<String>,
    ) -> ProviderResult<Self> {
        Self::new(base_url, Option::<String>::None, default_model, 30)
    }

    /// Build the full URL for an API endpoint path.
    fn build_url(&self, path: &str) -> ProviderResult<Url> {
        let base = Url::parse(&self.config.base_url).map_err(|e| {
            ProviderError::Config(format!("Invalid base URL: {}", e))
        })?;
        base.join(path).map_err(|e| {
            ProviderError::Config(format!("Invalid URL path '{}': {}", path, e))
        })
    }

    /// Parse an OpenAI-compatible error response from the API.
    fn parse_api_error(status: reqwest::StatusCode, body: &str) -> ProviderError {
        // Try to parse structured error JSON
        if let Ok(err_body) = serde_json::from_str::<serde_json::Value>(body) {
            let error_obj = err_body.get("error");
            let message = error_obj
                .and_then(|e| e.get("message"))
                .and_then(|m| m.as_str())
                .unwrap_or(body)
                .to_string();
            let error_type = error_obj
                .and_then(|e| e.get("type"))
                .and_then(|t| t.as_str())
                .map(String::from);
            let code = error_obj
                .and_then(|e| e.get("code"))
                .and_then(|c| c.as_str())
                .map(String::from);

            match status.as_u16() {
                401 => ProviderError::Auth(message),
                429 => ProviderError::RateLimited {
                    retry_after: status
                        .headers()
                        .get(reqwest::header::RETRY_AFTER)
                        .and_then(|v| v.to_str().ok())
                        .and_then(|s| s.parse::<u64>().ok())
                        .map(Duration::from_secs),
                },
                _ => {
                    // Check for common OpenAI error types
                    if code.as_deref() == Some("context_length_exceeded") {
                        ProviderError::ContextTooLong {
                            model: String::new(),
                            message,
                        }
                    } else if code.as_deref() == Some("model_not_available") {
                        ProviderError::ModelNotAvailable(message)
                    } else {
                        ProviderError::Api {
                            code: status.as_u16(),
                            message,
                            error_type,
                        }
                    }
                }
            }
        } else {
            ProviderError::Api {
                code: status.as_u16(),
                message: body.to_string(),
                error_type: None,
            }
        }
    }
}

#[async_trait]
impl LlmProvider for OpenAiCompatibleProvider {
    fn name(&self) -> &str {
        &self.config.name
    }

    fn default_model(&self) -> &str {
        &self.config.default_model
    }

    /// Non-streaming chat completion.
    async fn chat(
        &self,
        request: ChatCompletionRequest,
    ) -> ProviderResult<ChatCompletionResponse> {
        let url = self.build_url("chat/completions")?;

        let response = self
            .client
            .post(url)
            .json(&request)
            .send()
            .await
            .map_err(|e| {
                if e.is_timeout() {
                    ProviderError::Timeout {
                        duration: Duration::from_secs(self.config.timeout_secs),
                        operation: "chat".to_string(),
                    }
                } else if e.is_connect() {
                    ProviderError::Http(e)
                } else if e.is_status() {
                    ProviderError::Http(e)
                } else {
                    ProviderError::Http(e)
                }
            })?;

        let status = response.status();
        let body = response.text().await.map_err(ProviderError::Http)?;

        if !status.is_success() {
            return Err(Self::parse_api_error(status, &body));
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

    /// Streaming chat completion — returns a boxed stream of `StreamEvent`s.
    async fn chat_stream(
        &self,
        request: ChatCompletionRequest,
    ) -> ProviderResult<BoxStream<'static, StreamEvent>> {
        let url = self.build_url("chat/completions")?;

        // Set stream=true on the request body
        let mut req_body = serde_json::to_value(&request).map_err(ProviderError::Parse)?;
        req_body["stream"] = serde_json::Value::Bool(true);

        let client = self.client.clone();
        let timeout = Duration::from_secs(self.config.timeout_secs);

        let stream = async_stream::try_stream! {
            // POST the streaming request
            let response = client
                .post(url)
                .json(&req_body)
                .send()
                .await
                .map_err(|e| ProviderError::Http(e))?;

            let status = response.status();
            if !status.is_success() {
                let body = response.text().await.map_err(ProviderError::Http)?;
                Err(Self::parse_api_error(status, &body))?;
            }

            // Process SSE stream using LinesCodec over the byte stream
            let byte_stream = response
                .bytes_stream()
                .map_err(std::io::Error::other);
            let stream_reader = StreamReader::new(byte_stream);
            let mut lines = FramedRead::new(
                stream_reader,
                LinesCodec::new_with_max_length(64 * 1024),
            );

            let mut accumulated = String::new();

            while let Some(line_result) = tokio::time::timeout(timeout, lines.next()).await {
                let line = line_result
                    .map_err(|e| ProviderError::Timeout {
                        duration: timeout,
                        operation: "stream read".to_string(),
                    })?;

                match line {
                    Ok(line) => {
                        let trimmed = line.trim();
                        if trimmed.is_empty() {
                            continue;
                        }

                        // SSE format: "data: <json>"
                        if trimmed.starts_with("data:") {
                            let data = trimmed.trim_start_matches("data:").trim();

                            // End-of-stream marker
                            if data == "[DONE]" {
                                yield StreamEvent::Done {
                                    full_text: accumulated.clone(),
                                };
                                break;
                            }

                            // Parse the chunk
                            match serde_json::from_str::<ChatCompletionChunk>(data) {
                                Ok(chunk) => {
                                    for choice in &chunk.choices {
                                        // Text delta
                                        if let Some(content) = &choice.delta.content {
                                            accumulated.push_str(content);
                                            yield StreamEvent::Delta {
                                                text: content.clone(),
                                                accumulated: accumulated.clone(),
                                            };
                                        }

                                        // Reasoning tokens (DeepSeek-R1, Claude thinking)
                                        if let Some(reasoning) = &choice.delta.reasoning {
                                            yield StreamEvent::Reasoning {
                                                text: reasoning.clone(),
                                                accumulated: reasoning.clone(),
                                            };
                                        }

                                        // Finish reason
                                        if choice.finish_reason.is_some() {
                                            yield StreamEvent::Done {
                                                full_text: accumulated.clone(),
                                            };
                                        }
                                    }

                                    // Usage from final chunk
                                    if let Some(usage) = &chunk.usage {
                                        yield StreamEvent::Usage {
                                            prompt_tokens: usage.prompt_tokens,
                                            completion_tokens: usage.completion_tokens,
                                            total_tokens: usage.total_tokens,
                                        };
                                    }
                                }
                                Err(_) => {
                                    // Skip malformed chunks (common during connection teardown)
                                    continue;
                                }
                            }
                        } else if trimmed.starts_with(':') {
                            // SSE comment line — ignore
                            continue;
                        }
                        // Non-SSE lines are ignored (can be heartbeat/ping)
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

    /// List available models from `GET /v1/models`.
    async fn list_models(&self) -> ProviderResult<Vec<ModelInfo>> {
        let url = self.build_url("models")?;

        let response = self.client.get(url).send().await.map_err(|e| {
            if e.is_timeout() {
                ProviderError::Timeout {
                    duration: Duration::from_secs(self.config.timeout_secs),
                    operation: "list_models".to_string(),
                }
            } else {
                ProviderError::Http(e)
            }
        })?;

        let status = response.status();
        let body = response.text().await.map_err(ProviderError::Http)?;

        if !status.is_success() {
            return Err(Self::parse_api_error(status, &body));
        }

        let models: ModelsResponse = serde_json::from_str(&body)?;
        Ok(models.data)
    }
}

// ─── Helper: Build Messages ──────────────────────────────────────────────────

pub mod messages {
    use super::{ChatMessage, ChatRole};

    /// Create a system message.
    pub fn system(content: impl Into<String>) -> ChatMessage {
        ChatMessage {
            role: ChatRole::System,
            content: content.into(),
        }
    }

    /// Create a user message.
    pub fn user(content: impl Into<String>) -> ChatMessage {
        ChatMessage {
            role: ChatRole::User,
            content: content.into(),
        }
    }

    /// Create an assistant message.
    pub fn assistant(content: impl Into<String>) -> ChatMessage {
        ChatMessage {
            role: ChatRole::Assistant,
            content: content.into(),
        }
    }
}

// ─── Tests ───────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_provider_config_opencode() {
        let config = ProviderConfig::opencode("sk-test-key");
        assert_eq!(config.name, "opencode");
        assert_eq!(config.base_url, "https://opencode.ai/zen/go/v1");
        assert_eq!(config.default_model, "opencode/deepseek-v4-flash");
        assert_eq!(config.api_key, Some("sk-test-key".into()));
    }

    #[test]
    fn test_provider_config_ollama() {
        let config = ProviderConfig::ollama("llama3.2");
        assert_eq!(config.name, "ollama");
        assert_eq!(config.base_url, "http://localhost:11434/v1");
        assert!(config.api_key.is_none());
        assert_eq!(config.default_model, "llama3.2");
    }

    #[test]
    fn test_url_construction() {
        let config = ProviderConfig::opencode("sk-test");
        let provider = OpenAiCompatibleProvider::from_config(config).unwrap();
        let url = provider.build_url("chat/completions").unwrap();
        assert_eq!(
            url.to_string(),
            "https://opencode.ai/zen/go/v1/chat/completions"
        );
    }

    #[test]
    fn test_provider_error_retryable() {
        let err = ProviderError::RateLimited { retry_after: Some(Duration::from_secs(5)) };
        assert!(err.is_retryable());

        let err = ProviderError::Api {
            code: 500,
            message: "Internal server error".into(),
            error_type: None,
        };
        assert!(err.is_retryable());

        let err = ProviderError::Auth("Invalid key".into());
        assert!(!err.is_retryable());

        let err = ProviderError::ModelNotAvailable("gpt-5".into());
        assert!(!err.is_retryable());
    }

    #[test]
    fn test_parse_usage_usage() {
        let json = r#"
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
                        "content": "Hello!"
                    },
                    "finish_reason": "stop",
                    "logprobs": null
                }
            ],
            "usage": {
                "prompt_tokens": 10,
                "completion_tokens": 5,
                "total_tokens": 15
            }
        }
        "#;

        let response: ChatCompletionResponse = serde_json::from_str(json).unwrap();
        assert_eq!(response.model, "opencode/deepseek-v4-flash");
        assert_eq!(response.choices.len(), 1);
        assert_eq!(response.choices[0].message.content, "Hello!");
        assert_eq!(response.usage.as_ref().unwrap().total_tokens, 15);
    }

    #[test]
    fn test_parse_streaming_chunk() {
        let json = r#"
        {
            "id": "chatcmpl-xyz",
            "object": "chat.completion.chunk",
            "created": 1747234567,
            "model": "opencode/deepseek-v4-flash",
            "choices": [
                {
                    "index": 0,
                    "delta": {
                        "content": "Hello"
                    },
                    "finish_reason": null
                }
            ]
        }
        "#;

        let chunk: ChatCompletionChunk = serde_json::from_str(json).unwrap();
        assert_eq!(chunk.id, "chatcmpl-xyz");
        assert_eq!(chunk.choices[0].delta.content.as_deref(), Some("Hello"));
        assert!(chunk.choices[0].finish_reason.is_none());
    }

    #[test]
    fn test_parse_streaming_chunk_with_reasoning() {
        let json = r#"
        {
            "id": "chatcmpl-r1",
            "object": "chat.completion.chunk",
            "created": 1747234567,
            "model": "opencode/deepseek-v4-flash",
            "choices": [
                {
                    "index": 0,
                    "delta": {
                        "reasoning": "Let me think about this..."
                    },
                    "finish_reason": null
                }
            ]
        }
        "#;

        let chunk: ChatCompletionChunk = serde_json::from_str(json).unwrap();
        assert_eq!(
            chunk.choices[0].delta.reasoning.as_deref(),
            Some("Let me think about this...")
        );
    }

    #[test]
    fn test_parse_error_response() {
        let json = r#"
        {
            "error": {
                "message": "Rate limit exceeded. Please try again later.",
                "type": "rate_limit_error",
                "param": null,
                "code": "rate_limit_exceeded"
            }
        }
        "#;

        let err = OpenAiCompatibleProvider::parse_api_error(
            reqwest::StatusCode::TOO_MANY_REQUESTS,
            json,
        );
        assert!(matches!(err, ProviderError::RateLimited { .. }));
    }

    #[test]
    fn test_parse_auth_error() {
        let json = r#"
        {
            "error": {
                "message": "Incorrect API key provided.",
                "type": "invalid_request_error",
                "param": null,
                "code": "invalid_api_key"
            }
        }
        "#;

        let err = OpenAiCompatibleProvider::parse_api_error(
            reqwest::StatusCode::UNAUTHORIZED,
            json,
        );
        assert!(matches!(err, ProviderError::Auth(_)));
    }
}

// ─── Feature flag note ───────────────────────────────────────────────────────
//
// This module requires the following Cargo.toml dependencies:
//
// ```toml
// [dependencies]
// reqwest = { version = "0.12", features = ["json", "stream"] }
// serde = { version = "1", features = ["derive"] }
// serde_json = "1"
// tokio = { version = "1", features = ["full"] }
// tokio-util = { version = "0.7", features = ["codec"] }
// futures = "0.3"
// thiserror = "2"
// async-trait = "0.1"
// async-stream = "0.3"
// url = "2"
// ```
