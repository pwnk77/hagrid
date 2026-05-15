//! OpenRouter `/v1/chat/completions` (P1-1).

use serde::Deserialize;
use serde_json::json;

const OPENROUTER_URL: &str = "https://openrouter.ai/api/v1/chat/completions";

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
    total_tokens: Option<i64>,
}

pub async fn chat(
    client: &reqwest::Client,
    api_key: &str,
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

    let res = client
        .post(OPENROUTER_URL)
        .header("Authorization", format!("Bearer {}", api_key))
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
    Ok((text, tokens, None, model_used))
}
