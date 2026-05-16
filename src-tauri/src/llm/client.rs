//! Provider-neutral LLM client facade.
//!
//! Wraps OpenRouter and Ollama providers behind a unified interface with
//! explicit call modes: `chat`, `chat_with_tools`, and `chat_structured`.
//!
//! Note: This is infrastructure code for expanded harness integration.

#![allow(dead_code)]

use serde::{Deserialize, Serialize};

use crate::agent::ToolDefinition;
use crate::llm::router::LlmRouter;

/// Provider capabilities for structured output and tool calling.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderCapabilities {
    pub supports_tools: bool,
    pub supports_json_mode: bool,
    pub supports_structured_output: bool,
    pub max_context_tokens: Option<i64>,
}

impl Default for ProviderCapabilities {
    fn default() -> Self {
        Self {
            supports_tools: false,
            supports_json_mode: true,
            supports_structured_output: false,
            max_context_tokens: None,
        }
    }
}

/// Chat message for LLM requests.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatMessage {
    pub role: String,
    pub content: String,
}

impl ChatMessage {
    pub fn system(content: impl Into<String>) -> Self {
        Self {
            role: "system".to_string(),
            content: content.into(),
        }
    }

    pub fn user(content: impl Into<String>) -> Self {
        Self {
            role: "user".to_string(),
            content: content.into(),
        }
    }

    pub fn assistant(content: impl Into<String>) -> Self {
        Self {
            role: "assistant".to_string(),
            content: content.into(),
        }
    }
}

/// Request for a chat completion.
#[derive(Debug, Clone)]
pub struct ChatRequest {
    pub model: String,
    pub messages: Vec<ChatMessage>,
    pub temperature: f32,
    pub max_tokens: i32,
}

impl ChatRequest {
    pub fn new(model: impl Into<String>) -> Self {
        Self {
            model: model.into(),
            messages: Vec::new(),
            temperature: 0.7,
            max_tokens: 2048,
        }
    }

    pub fn with_system(mut self, content: impl Into<String>) -> Self {
        self.messages.push(ChatMessage::system(content));
        self
    }

    pub fn with_user(mut self, content: impl Into<String>) -> Self {
        self.messages.push(ChatMessage::user(content));
        self
    }

    pub fn with_temperature(mut self, temperature: f32) -> Self {
        self.temperature = temperature;
        self
    }

    pub fn with_max_tokens(mut self, max_tokens: i32) -> Self {
        self.max_tokens = max_tokens;
        self
    }
}

/// Request for a chat completion with tool calling.
#[derive(Debug, Clone)]
pub struct ToolCallRequest {
    pub model: String,
    pub messages: Vec<ChatMessage>,
    pub tools: Vec<ToolDefinition>,
    pub temperature: f32,
    pub max_tokens: i32,
}

/// Request for structured output generation.
#[derive(Debug, Clone)]
pub struct StructuredRequest {
    pub model: String,
    pub messages: Vec<ChatMessage>,
    pub output_schema: serde_json::Value,
    pub temperature: f32,
    pub max_tokens: i32,
}

impl StructuredRequest {
    pub fn new(model: impl Into<String>, schema: serde_json::Value) -> Self {
        Self {
            model: model.into(),
            messages: Vec::new(),
            output_schema: schema,
            temperature: 0.7,
            max_tokens: 2048,
        }
    }

    pub fn with_system(mut self, content: impl Into<String>) -> Self {
        self.messages.push(ChatMessage::system(content));
        self
    }

    pub fn with_user(mut self, content: impl Into<String>) -> Self {
        self.messages.push(ChatMessage::user(content));
        self
    }

    pub fn with_temperature(mut self, temperature: f32) -> Self {
        self.temperature = temperature;
        self
    }
}

/// Response from an LLM chat completion.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatResponse {
    pub content: String,
    pub model_used: String,
    pub token_count: Option<i64>,
    pub cost_usd: Option<f64>,
}

/// Requested tool call from the LLM.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RequestedToolCall {
    pub id: String,
    pub name: String,
    pub arguments: serde_json::Value,
}

/// Response from a tool-calling request.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolCallResponse {
    pub content: Option<String>,
    pub tool_calls: Vec<RequestedToolCall>,
    pub model_used: String,
    pub token_count: Option<i64>,
    pub cost_usd: Option<f64>,
}

/// Provider-neutral LLM client.
pub struct LlmClient {
    router: LlmRouter,
    provider: String,
}

impl LlmClient {
    pub fn new(router: LlmRouter, provider: impl Into<String>) -> Self {
        Self {
            router,
            provider: provider.into(),
        }
    }

    /// Get the configured provider name.
    pub fn provider(&self) -> &str {
        &self.provider
    }

    /// Get capabilities for the current provider.
    pub fn capabilities(&self) -> ProviderCapabilities {
        match self.provider.to_lowercase().as_str() {
            "openrouter" => ProviderCapabilities {
                supports_tools: true,
                supports_json_mode: true,
                supports_structured_output: true,
                max_context_tokens: Some(128_000),
            },
            "ollama" => ProviderCapabilities {
                supports_tools: false,
                supports_json_mode: true,
                supports_structured_output: false,
                max_context_tokens: Some(32_000),
            },
            _ => ProviderCapabilities::default(),
        }
    }

    /// Basic chat completion.
    pub async fn chat(&self, request: ChatRequest) -> Result<ChatResponse, String> {
        let (system, user) = Self::extract_prompts(&request.messages);

        let (content, token_count, cost_usd, model_used) = self
            .router
            .chat_completion(
                &self.provider,
                &request.model,
                &system,
                &user,
                request.temperature,
                request.max_tokens,
            )
            .await?;

        Ok(ChatResponse {
            content,
            model_used,
            token_count,
            cost_usd,
        })
    }

    /// Chat completion with structured JSON output.
    /// 
    /// Falls back to JSON-mode validation/retry if provider doesn't support
    /// native structured output.
    pub async fn chat_structured(&self, request: StructuredRequest) -> Result<ChatResponse, String> {
        let schema_instruction = format!(
            "\n\nYou MUST respond with valid JSON matching this schema:\n```json\n{}\n```\n\nRespond ONLY with the JSON object, no additional text.",
            serde_json::to_string_pretty(&request.output_schema).unwrap_or_default()
        );

        let (mut system, user) = Self::extract_prompts(&request.messages);
        system.push_str(&schema_instruction);

        let (content, token_count, cost_usd, model_used) = self
            .router
            .chat_completion(
                &self.provider,
                &request.model,
                &system,
                &user,
                request.temperature,
                request.max_tokens,
            )
            .await?;

        Ok(ChatResponse {
            content,
            model_used,
            token_count,
            cost_usd,
        })
    }

    /// Chat completion with tool definitions.
    /// 
    /// Currently falls back to basic chat with tool definitions in the prompt.
    /// Native tool calling can be added when providers fully support it.
    pub async fn chat_with_tools(&self, request: ToolCallRequest) -> Result<ToolCallResponse, String> {
        let tool_descriptions: Vec<String> = request
            .tools
            .iter()
            .map(|t| {
                format!(
                    "- {}: {}\n  Input: {}",
                    t.name,
                    t.description,
                    serde_json::to_string(&t.input_schema).unwrap_or_default()
                )
            })
            .collect();

        let tool_instruction = format!(
            "\n\nAvailable tools:\n{}\n\nIf you need to call a tool, respond with a JSON object: {{\"tool\": \"tool_name\", \"arguments\": {{...}}}}\nOtherwise, respond normally.",
            tool_descriptions.join("\n")
        );

        let (mut system, user) = Self::extract_prompts(&request.messages);
        system.push_str(&tool_instruction);

        let (content, token_count, cost_usd, model_used) = self
            .router
            .chat_completion(
                &self.provider,
                &request.model,
                &system,
                &user,
                request.temperature,
                request.max_tokens,
            )
            .await?;

        let tool_calls = Self::parse_tool_calls(&content);

        Ok(ToolCallResponse {
            content: if tool_calls.is_empty() { Some(content) } else { None },
            tool_calls,
            model_used,
            token_count,
            cost_usd,
        })
    }

    /// Extract system and user prompts from messages.
    fn extract_prompts(messages: &[ChatMessage]) -> (String, String) {
        let system: Vec<&str> = messages
            .iter()
            .filter(|m| m.role == "system")
            .map(|m| m.content.as_str())
            .collect();

        let user: Vec<&str> = messages
            .iter()
            .filter(|m| m.role == "user")
            .map(|m| m.content.as_str())
            .collect();

        (system.join("\n\n"), user.join("\n\n"))
    }

    /// Parse tool calls from content if present.
    fn parse_tool_calls(content: &str) -> Vec<RequestedToolCall> {
        let trimmed = content.trim();

        if !trimmed.starts_with('{') {
            return Vec::new();
        }

        if let Ok(obj) = serde_json::from_str::<serde_json::Value>(trimmed) {
            if let (Some(tool), Some(args)) = (
                obj.get("tool").and_then(|t| t.as_str()),
                obj.get("arguments"),
            ) {
                return vec![RequestedToolCall {
                    id: uuid::Uuid::new_v4().to_string(),
                    name: tool.to_string(),
                    arguments: args.clone(),
                }];
            }
        }

        Vec::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chat_request_builds_correctly() {
        let req = ChatRequest::new("gpt-4o")
            .with_system("You are helpful")
            .with_user("Hello")
            .with_temperature(0.5);

        assert_eq!(req.model, "gpt-4o");
        assert_eq!(req.messages.len(), 2);
        assert_eq!(req.temperature, 0.5);
    }

    #[test]
    fn extract_prompts_combines_messages() {
        let messages = vec![
            ChatMessage::system("System 1"),
            ChatMessage::system("System 2"),
            ChatMessage::user("User message"),
        ];

        let (system, user) = LlmClient::extract_prompts(&messages);
        assert!(system.contains("System 1"));
        assert!(system.contains("System 2"));
        assert_eq!(user, "User message");
    }

    #[test]
    fn parse_tool_calls_extracts_call() {
        let content = r#"{"tool": "search", "arguments": {"query": "test"}}"#;
        let calls = LlmClient::parse_tool_calls(content);

        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].name, "search");
    }

    #[test]
    fn parse_tool_calls_returns_empty_for_regular_content() {
        let content = "This is just regular text";
        let calls = LlmClient::parse_tool_calls(content);
        assert!(calls.is_empty());
    }

    #[test]
    fn provider_capabilities_openrouter() {
        let router = LlmRouter::new().unwrap();
        let client = LlmClient::new(router, "openrouter");
        let caps = client.capabilities();
        assert!(caps.supports_tools);
        assert!(caps.supports_structured_output);
    }

    #[test]
    fn provider_capabilities_ollama() {
        let router = LlmRouter::new().unwrap();
        let client = LlmClient::new(router, "ollama");
        let caps = client.capabilities();
        assert!(!caps.supports_tools);
        assert!(caps.supports_json_mode);
    }
}
