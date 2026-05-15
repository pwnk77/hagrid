//! URL / plain fetch helpers for context ingestion (P3-1 subset).

use reqwest::Client;

use crate::error::AppError;

const MAX_BYTES: usize = 1_500_000;

/// Fetch remote URL as UTF-8 text (best-effort; HTML returned as-is for MVP).
pub async fn fetch_url_text(client: &Client, url: &str) -> Result<String, AppError> {
    let res = client
        .get(url)
        .send()
        .await
        .map_err(|e| AppError::Io(format!("URL fetch: {}", e)))?;
    if !res.status().is_success() {
        return Err(AppError::Io(format!(
            "URL {} returned {}",
            url,
            res.status()
        )));
    }
    let bytes = res
        .bytes()
        .await
        .map_err(|e| AppError::Io(e.to_string()))?;
    if bytes.len() > MAX_BYTES {
        return Err(AppError::Validation(format!(
            "Response too large ({} bytes)",
            bytes.len()
        )));
    }
    let lossy = String::from_utf8_lossy(&bytes).into_owned();
    Ok(lossy.trim().to_string())
}
