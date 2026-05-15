//! Model connection and structured output testing commands.

use serde::{Deserialize, Serialize};
use tauri::State;

use crate::error::AppError;
use crate::llm::LlmRouter;
use crate::state::AppState;
use crate::structured_output::{build_cell_schema, validate_structured_output};

/// Result from testing model connection.
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectionTestResult {
    pub success: bool,
    pub provider: String,
    pub model: String,
    pub message: String,
    pub latency_ms: Option<u64>,
}

/// Result from testing structured output support.
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StructuredOutputTestResult {
    pub success: bool,
    pub provider: String,
    pub model: String,
    pub message: String,
    pub validation_status: String,
    pub raw_output: Option<String>,
    pub parsed_value: Option<String>,
}

/// Test model connection by sending a minimal completion request.
#[tauri::command(rename_all = "snake_case")]
pub async fn test_model_connection(
    _state: State<'_, AppState>,
    provider: String,
    model: String,
) -> Result<ConnectionTestResult, AppError> {
    let router = LlmRouter::new()?;
    let start = std::time::Instant::now();

    let result = router
        .chat_completion(
            &provider,
            &model,
            "You are a test assistant.",
            "Reply with exactly: OK",
            0.0,
            10,
        )
        .await;

    let latency_ms = start.elapsed().as_millis() as u64;

    match result {
        Ok((response, _tokens, _cost, _model_used)) => {
            let trimmed = response.trim().to_lowercase();
            let success = trimmed.contains("ok");
            Ok(ConnectionTestResult {
                success,
                provider,
                model,
                message: if success {
                    format!("Connection successful ({} ms)", latency_ms)
                } else {
                    format!("Connected but unexpected response: {}", response.chars().take(50).collect::<String>())
                },
                latency_ms: Some(latency_ms),
            })
        }
        Err(e) => Ok(ConnectionTestResult {
            success: false,
            provider,
            model,
            message: e,
            latency_ms: None,
        }),
    }
}

/// Test structured output support by requesting a JSON response and validating it.
#[tauri::command(rename_all = "snake_case")]
pub async fn test_structured_output(
    _state: State<'_, AppState>,
    provider: String,
    model: String,
) -> Result<StructuredOutputTestResult, AppError> {
    let router = LlmRouter::new()?;
    
    let _schema = build_cell_schema("test_col", "TestColumn", "number");
    let system_prompt = r#"You are a data extraction assistant.
Always respond with valid JSON matching the schema.
Do not include any text outside the JSON object."#;
    
    let user_prompt = r#"Extract the number from: "The temperature is 25 degrees."

Respond with JSON:
{
  "value": <the number>,
  "confidence": <0.0-1.0>,
  "reason": "<brief explanation>"
}"#;

    let result = router
        .chat_completion(&provider, &model, system_prompt, user_prompt, 0.0, 150)
        .await;

    match result {
        Ok((response, _tokens, _cost, _model_used)) => {
            let validation = validate_structured_output(&response, "number");
            
            let success = validation.status.is_valid() || validation.status.is_coerced();
            let validation_status = format!("{:?}", validation.status).to_lowercase();
            
            Ok(StructuredOutputTestResult {
                success,
                provider,
                model,
                message: if success {
                    format!(
                        "Structured output working ({})",
                        if validation.status.is_coerced() { "with coercion" } else { "valid" }
                    )
                } else {
                    validation.message.unwrap_or_else(|| "Failed to parse structured output".to_string())
                },
                validation_status,
                raw_output: Some(response.chars().take(500).collect()),
                parsed_value: validation.clean_value,
            })
        }
        Err(e) => Ok(StructuredOutputTestResult {
            success: false,
            provider,
            model,
            message: e,
            validation_status: "error".to_string(),
            raw_output: None,
            parsed_value: None,
        }),
    }
}

/// List available models for the given provider.
#[tauri::command(rename_all = "snake_case")]
pub async fn list_available_models(
    provider: String,
) -> Result<Vec<String>, AppError> {
    match provider.to_lowercase().as_str() {
        "ollama" => {
            let client = reqwest::Client::new();
            let host = std::env::var("OLLAMA_HOST")
                .unwrap_or_else(|_| "http://127.0.0.1:11434".to_string());
            
            let response = client
                .get(format!("{}/api/tags", host))
                .send()
                .await
                .map_err(|e| AppError::Internal(format!("Failed to reach Ollama: {}", e)))?;
            
            if !response.status().is_success() {
                return Err(AppError::Internal("Ollama not available".to_string()));
            }
            
            #[derive(Deserialize)]
            struct OllamaModel {
                name: String,
            }
            #[derive(Deserialize)]
            struct OllamaResponse {
                models: Vec<OllamaModel>,
            }
            
            let data: OllamaResponse = response
                .json()
                .await
                .map_err(|e| AppError::Internal(format!("Failed to parse Ollama response: {}", e)))?;
            
            Ok(data.models.into_iter().map(|m| m.name).collect())
        }
        "openrouter" => {
            Ok(vec![
                "openai/gpt-4o-mini".to_string(),
                "openai/gpt-4o".to_string(),
                "anthropic/claude-3.5-sonnet".to_string(),
                "anthropic/claude-3-haiku".to_string(),
                "google/gemini-2.0-flash-exp".to_string(),
                "meta-llama/llama-3.1-70b-instruct".to_string(),
                "mistralai/mistral-large-latest".to_string(),
            ])
        }
        _ => Ok(vec![]),
    }
}
