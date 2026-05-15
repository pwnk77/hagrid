//! OpenRouter chat completion (MVP). Full `LlmRouter` from P1-1 can extend this module.

use std::env;

use serde::Deserialize;
use serde_json::json;

use crate::error::AppError;

const OPENROUTER_URL: &str = "https://openrouter.ai/api/v1/chat/completions";

#[derive(Clone)]
pub struct LlmRouter {
    client: reqwest::Client,
    api_key: String,
}

#[derive(Debug, Deserialize)]
struct OrResponse {
    choices: Vec<OrChoice>,
    usage: Option<OrUsage>,
    model: Option<String>,
}

#[derive(Debug, Deserialize)]
struct OrChoice {
    message: OrMessage,
}

#[derive(Debug, Deserialize)]
struct OrMessage {
    content: Option<String>,
}

#[derive(Debug, Deserialize)]
struct OrUsage {
    #[allow(dead_code)]
    prompt_tokens: Option<i64>,
    #[allow(dead_code)]
    completion_tokens: Option<i64>,
    total_tokens: Option<i64>,
}

impl LlmRouter {
    pub fn from_env() -> Result<Self, AppError> {
        let api_key = env::var("OPENROUTER_API_KEY")
            .or_else(|_| env::var("OR_API_KEY"))
            .map_err(|_| {
                AppError::Config(
                    "Set OPENROUTER_API_KEY (or OR_API_KEY) for AI cell generation.".into(),
                )
            })?;
        let client = reqwest::Client::builder()
            .user_agent("hagrid/0.1")
            .build()
            .map_err(|e| AppError::Internal(e.to_string()))?;
        Ok(Self { client, api_key })
    }

    /// Non-streaming chat completion; returns (text, total_tokens_estimate, model_id).
    pub async fn chat_completion(
        &self,
        model: &str,
        system_prompt: &str,
        user_prompt: &str,
        temperature: f32,
        max_tokens: i32,
    ) -> Result<(String, Option<i64>, Option<f64>, String), String> {
        let body = json!({
            "model": model,
            "messages": [
                {"role": "system", "content": system_prompt},
                {"role": "user", "content": user_prompt}
            ],
            "temperature": temperature,
            "max_tokens": max_tokens,
        });

        let res = self
            .client
            .post(OPENROUTER_URL)
            .header("Authorization", format!("Bearer {}", self.api_key))
            .header("HTTP-Referer", "https://github.com/hagrid")
            .header("X-Title", "Hagrid")
            .json(&body)
            .send()
            .await
            .map_err(|e| format!("HTTP: {}", e))?;

        let status = res.status();
        if !status.is_success() {
            let txt = res.text().await.unwrap_or_default();
            return Err(format!("OpenRouter {}: {}", status, txt));
        }

        let parsed: OrResponse = res.json().await.map_err(|e| e.to_string())?;
        let choice = parsed
            .choices
            .first()
            .ok_or_else(|| "No choices in response".to_string())?;
        let text = choice
            .message
            .content
            .clone()
            .unwrap_or_default()
            .trim()
            .to_string();
        if text.is_empty() {
            return Err("Empty model response".into());
        }

        let tokens = parsed.usage.as_ref().and_then(|u| u.total_tokens);
        let model_used = parsed
            .model
            .clone()
            .unwrap_or_else(|| model.to_string());
        // OpenRouter may include cost in extensions; MVP leaves cost None from HTTP layer.
        Ok((text, tokens, None, model_used))
    }
}
