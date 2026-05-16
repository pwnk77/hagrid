//! Ollama OpenAI-compatible `/v1/chat/completions` (P4-3).

use serde::Deserialize;
use serde_json::json;

#[derive(Debug, Deserialize)]
struct ChatResponse {
    choices: Vec<Choice>,
    model: Option<String>,
}

#[derive(Debug, Deserialize)]
struct Choice {
    message: Msg,
}

#[derive(Debug, Deserialize)]
struct Msg {
    content: Option<String>,
    reasoning: Option<String>,
}

pub async fn chat(
    client: &reqwest::Client,
    base: &str,
    model: &str,
    system_prompt: &str,
    user_prompt: &str,
    temperature: f32,
    max_tokens: i32,
) -> Result<(String, Option<i64>, Option<f64>, String), String> {
    let url = format!(
        "{}/v1/chat/completions",
        base.trim_end_matches('/')
    );
    let body = json!({
        "model": model,
        "messages": [
            {"role": "system", "content": system_prompt},
            {"role": "user", "content": user_prompt}
        ],
        "temperature": temperature,
        "max_tokens": max_tokens,
        "stream": false,
    });

    let res = client
        .post(&url)
        .json(&body)
        .send()
        .await
        .map_err(|e| format!("Ollama HTTP: {}", e))?;

    let status = res.status();
    if !status.is_success() {
        let t = res.text().await.unwrap_or_default();
        return Err(format!("Ollama {}: {}", status, t));
    }

    let parsed: ChatResponse = res.json().await.map_err(|e| e.to_string())?;
    let choice = parsed
        .choices
        .first()
        .ok_or_else(|| "Ollama: no choices".to_string())?;
    let content = choice.message.content.clone().unwrap_or_default();
    let reasoning = choice.message.reasoning.clone().unwrap_or_default();
    let text = if content.trim().is_empty() {
        reasoning.trim().to_string()
    } else {
        content.trim().to_string()
    };
    if text.is_empty() {
        return Err("Empty Ollama response".into());
    }
    let model_used = parsed
        .model
        .clone()
        .unwrap_or_else(|| model.to_string());
    Ok((text, None, None, model_used))
}
