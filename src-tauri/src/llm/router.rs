//! Routes chat to OpenRouter and/or Ollama with simple retries (P1-1 + P4-3).

use std::env;

use crate::error::AppError;
use crate::llm::ollama_chat;
use crate::llm::openrouter;

const MAX_ATTEMPTS: u32 = 3;

#[derive(Clone)]
pub struct LlmRouter {
    client: reqwest::Client,
    openrouter_key: Option<String>,
    ollama_base: String,
}

impl LlmRouter {
    pub fn new() -> Result<Self, AppError> {
        let client = reqwest::Client::builder()
            .user_agent("hagrid/0.1")
            .build()
            .map_err(|e| AppError::Internal(e.to_string()))?;
        let openrouter_key = env::var("OPENROUTER_API_KEY")
            .or_else(|_| env::var("OR_API_KEY"))
            .ok();
        let ollama_base =
            env::var("OLLAMA_HOST").unwrap_or_else(|_| "http://127.0.0.1:11434".into());
        Ok(Self {
            client,
            openrouter_key,
            ollama_base,
        })
    }

    /// `provider`: `"openrouter"` or `"ollama"` (from settings).
    pub async fn chat_completion(
        &self,
        provider: &str,
        model: &str,
        system_prompt: &str,
        user_prompt: &str,
        temperature: f32,
        max_tokens: i32,
    ) -> Result<(String, Option<i64>, Option<f64>, String), String> {
        let use_ollama = provider.eq_ignore_ascii_case("ollama")
            || (provider.eq_ignore_ascii_case("openrouter") && self.openrouter_key.is_none());

        let mut last_err = String::new();
        for attempt in 1..=MAX_ATTEMPTS {
            let res = if use_ollama {
                ollama_chat::chat(
                    &self.client,
                    &self.ollama_base,
                    model,
                    system_prompt,
                    user_prompt,
                    temperature,
                    max_tokens,
                )
                .await
            } else if let Some(ref key) = self.openrouter_key {
                openrouter::chat(
                    &self.client,
                    key,
                    model,
                    system_prompt,
                    user_prompt,
                    temperature,
                    max_tokens,
                )
                .await
            } else {
                return Err(
                    "No OPENROUTER_API_KEY and provider is not ollama — set a key or switch provider to Ollama in Settings.".into(),
                );
            };

            match res {
                Ok(v) => return Ok(v),
                Err(e) => {
                    last_err = e;
                    if attempt < MAX_ATTEMPTS {
                        tokio::time::sleep(std::time::Duration::from_millis(200 * u64::from(attempt)))
                            .await;
                    }
                }
            }
        }
        Err(last_err)
    }
}
