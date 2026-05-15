//! # Ollama Local LLM Provider for Hagrid
//!
//! A specialized provider for Ollama local inference that combines:
//! - **OpenAI-compatible endpoint** (`/v1/chat/completions`) for chat completions (reuses existing trait)
//! - **Native Ollama API** (`/api/*`) for health checks, model management, and auto-pull
//!
//! ## Architecture
//!
//! This provider implements the same `LlmProvider` trait as `OpenAiCompatibleProvider`,
//! ensuring drop-in compatibility with the existing `LlmRouter`. It adds Ollama-specific
//! capabilities:
//!
//! - `is_running()` — health check via `GET /api/version`
//! - `list_local_models()` — model listing via `GET /api/tags`
//! - `ensure_model()` — auto-pull via `POST /api/pull`
//! - `unload_model()` — free GPU memory via `keep_alive: 0`
//!
//! ## Usage
//!
//! ```rust,no_run
//! use hagrid_llm::ollama::{OllamaProvider, OllamaConfig};
//! use hagrid_llm::provider::LlmProvider;
//!
//! let provider = OllamaProvider::new(OllamaConfig::default())?;
//!
//! // Health check
//! if provider.is_running().await {
//!     println!("Ollama is running!");
//! }
//!
//! // Auto-ensure model
//! provider.ensure_model("llama3.2").await?;
//!
//! // Use via LlmProvider trait (same as any other provider)
//! let response = provider.chat(my_request).await?;
//! let stream = provider.chat_stream(my_request).await?;
//! ```
//!
//! ## Feature Flags
//!
//! This module requires:
//! - `reqwest` with `json` and `stream` features
//! - `serde` / `serde_json`
//! - `tokio`
//! - `thiserror`
//! - `async-trait`
//! - `futures`
//! - `url`
//! - `tokio-util` with `codec` feature (for streaming)

use async_trait::async_trait;
use futures::stream::BoxStream;
use reqwest::{
    header::CONTENT_TYPE,
    Client, ClientBuilder,
};
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::time::Duration;
use thiserror::Error;
use tokio::process::Command;

// ─── Re-exports ──────────────────────────────────────────────────────────────

/// Re-export the provider types from the shared provider module.
pub use super::{
    ChatCompletionChunk, ChatCompletionRequest, ChatCompletionResponse,
    ChatMessage, ChatRole, LlmProvider, ModelInfo, ProviderResult,
    StreamEvent,
};

// ─── Error Types ─────────────────────────────────────────────────────────────

/// Errors specific to Ollama local inference.
#[derive(Error, Debug)]
pub enum OllamaError {
    /// HTTP request to Ollama failed (server not running, connection refused).
    #[error("Ollama connection failed: {0}")]
    Connection(#[from] reqwest::Error),

    /// Server responded with an error status.
    #[error("Ollama API error: {status} — {message}")]
    Api {
        status: u16,
        message: String,
    },

    /// Model not available locally.
    #[error("Model '{model}' not found locally")]
    ModelNotFound {
        model: String,
    },

    /// Failed to pull a model from the library.
    #[error("Failed to pull model '{model}': {details}")]
    PullFailed {
        model: String,
        details: String,
    },

    /// Model pull was interrupted or cancelled.
    #[error("Model pull cancelled for '{model}'")]
    PullCancelled {
        model: String,
    },

    /// Insufficient disk space for model pull.
    #[error("Insufficient disk space to pull model '{model}'")]
    InsufficientDiskSpace {
        model: String,
    },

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
    Timeout {
        operation: String,
    },

    /// Stream error.
    #[error("Stream error: {0}")]
    Stream(String),
}

/// Result type for Ollama operations.
pub type OllamaResult<T> = Result<T, OllamaError>;

// ─── Configuration ──────────────────────────────────────────────────────────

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

// ─── Request/Response Types (Native API) ────────────────────────────────────

/// Response from `GET /api/tags`.
#[derive(Debug, Deserialize)]
pub struct TagsResponse {
    pub models: Vec<LocalModelInfo>,
}

/// A model entry from the `/api/tags` response.
#[derive(Debug, Clone, Deserialize)]
pub struct LocalModelInfo {
    pub name: String,
    pub model: String,
    pub modified_at: String,
    pub size: u64,
    pub digest: String,
    pub details: ModelDetails,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ModelDetails {
    pub parent_model: String,
    pub format: String,
    pub family: String,
    pub families: Vec<String>,
    pub parameter_size: String,
    pub quantization_level: String,
}

/// Response from `GET /api/version`.
#[derive(Debug, Deserialize)]
pub struct VersionResponse {
    pub version: String,
}

/// A progress event during model pull (streaming mode).
#[derive(Debug, Deserialize)]
#[serde(untagged)]
pub enum PullEvent {
    /// Status update (pulling manifest, verifying digest, etc.)
    Status {
        status: String,
    },
    /// Download progress
    Progress {
        status: String,
        digest: Option<String>,
        total: Option<u64>,
        completed: Option<u64>,
    },
}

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
    pub size_vram: u64,
    pub digest: String,
    pub expires_at: String,
    pub details: ModelDetails,
}

// ─── Ollama Status ──────────────────────────────────────────────────────────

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

// ─── Ollama Provider ────────────────────────────────────────────────────────

/// A provider for Ollama local inference.
///
/// Combines:
/// - `LlmProvider` trait methods (chat completions via `/v1/chat/completions`)
/// - Ollama-specific management (health check, model listing, auto-pull)
///
/// This is designed to be used alongside `OpenAiCompatibleProvider` and
/// `OpenRouterProvider` in the `LlmRouter` fallback chain.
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
            .map_err(|e| OllamaError::Connection(e))?;

        Ok(Self { config, client })
    }

    /// Create a new Ollama provider with default settings.
    pub fn default() -> Self {
        Self::new(OllamaConfig::default()).expect("default Ollama config is valid")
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

    // ── Health Check ─────────────────────────────────────────────────────

    /// Check if Ollama is running and reachable.
    ///
    /// Uses `GET /api/version` — the simplest health check endpoint that
    /// returns immediately when the server is up.
    pub async fn is_running(&self) -> bool {
        match self.client.get(self.api_url("version")).send().await {
            Ok(resp) => resp.status().is_success(),
            Err(_) => false,
        }
    }

    /// Get the Ollama server version string.
    ///
    /// Returns `None` if the server is not reachable.
    pub async fn version(&self) -> Option<String> {
        let resp = self.client.get(self.api_url("version")).send().await.ok()?;
        if !resp.status().is_success() {
            return None;
        }
        let body: VersionResponse = resp.json().await.ok()?;
        Some(body.version)
    }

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
        if Path::new("/Applications/Ollama.app").exists() {
            return OllamaStatus::InstalledButNotRunning;
        }

        #[cfg(target_os = "linux")]
        {
            // Check if the binary exists in common locations
            if Path::new("/usr/local/bin/ollama").exists()
                || Path::new("/usr/bin/ollama").exists()
            {
                return OllamaStatus::InstalledButNotRunning;
            }
        }

        #[cfg(target_os = "windows")]
        {
            // Check for Ollama in Program Files
            let program_files = std::env::var("ProgramFiles").unwrap_or_default();
            if Path::new(&format!("{}\\Ollama\\ollama.exe", program_files)).exists() {
                return OllamaStatus::InstalledButNotRunning;
            }
        }

        // Check if `ollama` is in PATH
        if Command::new("which").arg("ollama").output().await.is_ok() {
            return OllamaStatus::InstalledButNotRunning;
        }

        OllamaStatus::NotInstalled
    }

    // ── Model Management ─────────────────────────────────────────────────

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
    /// This matches by exact name (`model:tag`) and by prefix (`model` → `model:latest`).
    pub async fn model_available(&self, model: &str) -> bool {
        let models = match self.list_local_models().await {
            Ok(m) => m,
            Err(_) => return false,
        };

        // Exact match or prefix match (model → model:latest)
        models.iter().any(|m| {
            m.name == model
                || m.model == model
                || format!("{}:latest", model) == m.name
                || m.name.starts_with(&format!("{}:", model))
        })
    }

    /// Ensure a model is available locally, auto-pulling if necessary.
    ///
    /// If `auto_pull` is enabled in config and the model is not found,
    /// this will download it from the Ollama library.
    ///
    /// Returns `true` if the model is available, `false` if it couldn't be obtained.
    pub async fn ensure_model(&self, model: &str) -> bool {
        if self.model_available(model).await {
            return true;
        }

        if !self.config.auto_pull {
            return false;
        }

        // Attempt to pull the model
        match self.pull_model(model).await {
            Ok(_) => true,
            Err(_) => false,
        }
    }

    /// Pull (download) a model from the Ollama library.
    ///
    /// This is a blocking (non-streaming) pull — returns when the model is ready.
    /// For progress feedback, use `pull_model_streaming()` instead.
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
                        message: format!("Cannot connect to Ollama to pull model '{}'", model),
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
    ///
    /// Each event is a `PullEvent` that can be used to show download progress
    /// in the UI (progress bar, status text).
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
            .map_err(|e| OllamaError::Connection(e))?;

        let status = response.status();
        if !status.is_success() {
            let body = response.text().await.unwrap_or_default();
            return Err(OllamaError::PullFailed {
                model: model.to_string(),
                details: body,
            });
        }

        let byte_stream = response
            .bytes_stream()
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

    /// Get the list of currently running models (loaded in memory).
    pub async fn list_running_models(&self) -> OllamaResult<Vec<RunningModelInfo>> {
        let resp = self.client
            .get(self.api_url("ps"))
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

        let ps: PsResponse = resp.json().await?;
        Ok(ps.models)
    }

    /// Unload a model from memory to free GPU/CPU resources.
    ///
    /// Uses `POST /api/generate` with `keep_alive: 0` to signal Ollama
    /// to unload the model immediately after the (empty) request.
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

    /// Get model information via `POST /api/show`.
    pub async fn show_model(&self, model: &str) -> OllamaResult<serde_json::Value> {
        let resp = self.client
            .post(self.api_url("show"))
            .json(&serde_json::json!({ "model": model }))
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

        Ok(resp.json().await?)
    }

    // ── Native Chat (via /api/chat) ──────────────────────────────────────

    /// Chat completion using Ollama's native `/api/chat` endpoint.
    ///
    /// This provides access to Ollama-specific features like:
    /// - Full model options (num_ctx, num_gpu, etc.)
    /// - Duration metrics (total_duration, load_duration)
    /// - Format parameter (JSON mode or JSON schema)
    ///
    /// For standard OpenAI-compatible usage, use the `LlmProvider::chat()` trait method instead.
    pub async fn native_chat(
        &self,
        model: impl Into<String>,
        messages: Vec<ChatMessage>,
        options: Option<serde_json::Value>,
        format: Option<serde_json::Value>,
    ) -> OllamaResult<NativeChatResponse> {
        let model = model.into();

        let mut body = serde_json::json!({
            "model": model,
            "messages": messages,
            "stream": false,
            "keep_alive": self.config.keep_alive,
        });

        if let Some(opts) = options {
            body["options"] = opts;
        }
        if let Some(fmt) = format {
            body["format"] = fmt;
        }

        let resp = self.client
            .post(self.api_url("chat"))
            .json(&body)
            .send()
            .await?;

        let status = resp.status();
        let text = resp.text().await?;

        if !status.is_success() {
            return Err(OllamaError::Api {
                status: status.as_u16(),
                message: text,
            });
        }

        Ok(serde_json::from_str(&text)?)
    }
}

// ─── Native Chat Response ──────────────────────────────────────────────────

/// Response from Ollama's native `/api/chat` endpoint.
#[derive(Debug, Deserialize)]
pub struct NativeChatResponse {
    pub model: String,
    pub created_at: String,
    pub message: NativeMessage,
    pub done: bool,
    pub done_reason: Option<String>,
    pub total_duration: Option<u64>,
    pub load_duration: Option<u64>,
    pub prompt_eval_count: Option<u32>,
    pub prompt_eval_duration: Option<u64>,
    pub eval_count: Option<u32>,
    pub eval_duration: Option<u64>,
    pub context: Option<Vec<i32>>,
}

#[derive(Debug, Deserialize)]
pub struct NativeMessage {
    pub role: String,
    pub content: String,
}

// ─── LlmProvider Trait Implementation ──────────────────────────────────────

#[async_trait]
impl LlmProvider for OllamaProvider {
    fn name(&self) -> &str {
        "ollama"
    }

    fn default_model(&self) -> &str {
        &self.config.default_model
    }

    /// Non-streaming chat completion via the OpenAI-compatible `/v1/chat/completions` endpoint.
    ///
    /// Before making the request, it optionally ensures the model is available
    /// (auto-pull if enabled and model missing).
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
                    super::ProviderError::Api {
                        code: 0,
                        message: format!(
                            "Cannot connect to Ollama at {}. Is it running?",
                            self.config.base_url()
                        ),
                        error_type: Some("connection_error".into()),
                    }
                } else if e.is_timeout() {
                    super::ProviderError::Timeout {
                        duration: Duration::from_secs(self.config.timeout_secs),
                        operation: "ollama_chat".to_string(),
                    }
                } else {
                    super::ProviderError::Http(e)
                }
            })?;

        let status = response.status();
        let body = response.text().await.map_err(super::ProviderError::Http)?;

        if !status.is_success() {
            return Err(self.parse_api_error(status, &body));
        }

        serde_json::from_str::<ChatCompletionResponse>(&body)
            .map_err(|e| {
                if body.trim().is_empty() {
                    super::ProviderError::EmptyResponse
                } else {
                    super::ProviderError::Parse(e)
                }
            })
    }

    /// Streaming chat completion via the OpenAI-compatible `/v1/chat/completions` endpoint.
    ///
    /// Uses SSE parsing identical to `OpenAiCompatibleProvider::chat_stream`.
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
        let mut req_body = serde_json::to_value(&request).map_err(super::ProviderError::Parse)?;
        req_body["stream"] = serde_json::Value::Bool(true);

        let client = self.client.clone();
        let timeout = Duration::from_secs(self.config.timeout_secs);

        let stream = async_stream::try_stream! {
            let response = client
                .post(&url)
                .json(&req_body)
                .send()
                .await
                .map_err(|e| super::ProviderError::Http(e))?;

            let status = response.status();
            if !status.is_success() {
                let body = response.text().await.map_err(super::ProviderError::Http)?;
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

            while let Some(line_result) = tokio::time::timeout(timeout, lines.next()).await {
                let line = line_result
                    .map_err(|_| super::ProviderError::Timeout {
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
                super::ProviderError::Timeout {
                    duration: Duration::from_secs(self.config.timeout_secs),
                    operation: "ollama_list_models".to_string(),
                }
            } else {
                super::ProviderError::Http(e)
            }
        })?;

        let status = response.status();
        let body = response.text().await.map_err(super::ProviderError::Http)?;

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

// ─── OllamaProvider-specific methods (not on trait) ─────────────────────────

impl OllamaProvider {
    /// Parse an API error response (static version for use in async_stream).
    fn parse_api_error(&self, status: reqwest::StatusCode, body: &str) -> super::ProviderError {
        parse_api_error_static(status, body)
    }
}

/// Parse an Ollama API error response into a `ProviderError`.
fn parse_api_error_static(status: reqwest::StatusCode, body: &str) -> super::ProviderError {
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
            429 => super::ProviderError::RateLimited {
                retry_after: status
                    .headers()
                    .get(reqwest::header::RETRY_AFTER)
                    .and_then(|v| v.to_str().ok())
                    .and_then(|s| s.parse::<u64>().ok())
                    .map(Duration::from_secs),
            },
            _ => {
                if code.as_deref() == Some("context_length_exceeded") {
                    super::ProviderError::ContextTooLong {
                        model: String::new(),
                        message,
                    }
                } else if code.as_deref() == Some("model_not_available") {
                    super::ProviderError::ModelNotAvailable(message)
                } else {
                    super::ProviderError::Api {
                        code: status.as_u16(),
                        message,
                        error_type,
                    }
                }
            }
        }
    } else {
        super::ProviderError::Api {
            code: status.as_u16(),
            message: body.to_string(),
            error_type: None,
        }
    }
}

// ─── Convenience: Convert OllamaError → ProviderError ──────────────────────

impl From<OllamaError> for super::ProviderError {
    fn from(err: OllamaError) -> Self {
        match err {
            OllamaError::Connection(e) => super::ProviderError::Http(e),
            OllamaError::Api { status, message } => super::ProviderError::Api {
                code: status,
                message,
                error_type: Some("ollama_error".into()),
            },
            OllamaError::ModelNotFound { model } => {
                super::ProviderError::ModelNotAvailable(format!(
                    "Model '{}' not found locally. Pull it first or enable auto_pull.",
                    model
                ))
            }
            OllamaError::PullFailed { model, details } => super::ProviderError::Api {
                code: 0,
                message: format!("Failed to pull model '{}': {}", model, details),
                error_type: Some("pull_failed".into()),
            },
            OllamaError::Serde(e) => super::ProviderError::Parse(e),
            OllamaError::Timeout { operation } => super::ProviderError::Timeout {
                duration: Duration::from_secs(120),
                operation,
            },
            OllamaError::Stream(e) => super::ProviderError::Stream(e),
            // These are Ollama-specific and don't map directly — use generic API error
            err @ (OllamaError::PullCancelled { .. }
            | OllamaError::InsufficientDiskSpace { .. }
            | OllamaError::OutOfMemory { .. }
            | OllamaError::NotInstalled) => super::ProviderError::Api {
                code: 0,
                message: err.to_string(),
                error_type: Some("ollama_specific".into()),
            },
        }
    }
}

// ─── Tests ─────────────────────────────────────────────────────────────────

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
        let config = OllamaConfig::custom("http://192.168.1.100", 11435, "deepseek-r1:7b");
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
    fn test_deserialize_native_chat_response() {
        let json = r#"
        {
            "model": "llama3.2",
            "created_at": "2024-12-06T00:48:09.983619Z",
            "message": {
                "role": "assistant",
                "content": "Hello! How can I help you today?"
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
        "#;

        let resp: NativeChatResponse = serde_json::from_str(json).unwrap();
        assert_eq!(resp.model, "llama3.2");
        assert_eq!(resp.message.content, "Hello! How can I help you today?");
        assert_eq!(resp.prompt_eval_count, Some(28));
        assert_eq!(resp.eval_count, Some(16));
        assert!(resp.done);
    }

    #[test]
    fn test_ollama_error_conversion() {
        let err = OllamaError::ModelNotFound { model: "llama3.2".into() };
        let provider_err: super::ProviderError = err.into();
        assert!(matches!(provider_err, super::ProviderError::ModelNotAvailable(_)));

        let err = OllamaError::Connection(
            reqwest::Client::builder().build().unwrap()
                .get("http://invalid").send().await.unwrap_err()
        );
        // Can't easily test connection error conversion in unit test without network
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
    fn test_parse_openai_compatible_error() {
        let json = r#"{"error": {"message": "Model 'llama3.2' not found", "type": "not_found", "code": "model_not_available"}}"#;
        let err = parse_api_error_static(
            reqwest::StatusCode::NOT_FOUND,
            json,
        );
        assert!(matches!(err, super::ProviderError::ModelNotAvailable(_)));
    }

    #[test]
    fn test_parse_rate_limit_error() {
        let json = r#"{"error": {"message": "Rate limit exceeded", "type": "rate_limit_error", "code": "rate_limit_exceeded"}}"#;
        let err = parse_api_error_static(
            reqwest::StatusCode::TOO_MANY_REQUESTS,
            json,
        );
        assert!(matches!(err, super::ProviderError::RateLimited { .. }));
    }
}
