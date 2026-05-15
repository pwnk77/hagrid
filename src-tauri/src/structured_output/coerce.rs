//! Type coercion for structured cell outputs.
//!
//! Converts validated values to the appropriate column type format.

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Result of coercing a value to a column type.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CoercionResult {
    pub success: bool,
    pub clean_value: String,
    pub typed_value: Value,
    pub message: Option<String>,
}

impl CoercionResult {
    pub fn success(clean_value: String, typed_value: Value) -> Self {
        Self {
            success: true,
            clean_value,
            typed_value,
            message: None,
        }
    }

    pub fn with_warning(clean_value: String, typed_value: Value, message: &str) -> Self {
        Self {
            success: true,
            clean_value,
            typed_value,
            message: Some(message.to_string()),
        }
    }

    pub fn failure(original: &str, message: &str) -> Self {
        Self {
            success: false,
            clean_value: original.to_string(),
            typed_value: Value::String(original.to_string()),
            message: Some(message.to_string()),
        }
    }
}

/// Coerce a value and display string to match the column type.
pub fn coerce_to_column_type(
    value: &Value,
    display_value: &str,
    column_type: &str,
) -> CoercionResult {
    match column_type {
        "string" => coerce_string(value, display_value),
        "number" => coerce_number(value, display_value),
        "currency" => coerce_currency(value, display_value),
        "percent" => coerce_percent(value, display_value),
        "boolean" => coerce_boolean(value, display_value),
        "date" => coerce_date(value, display_value),
        "select" | "enum" => coerce_string(value, display_value),
        _ => coerce_string(value, display_value),
    }
}

fn coerce_string(value: &Value, display_value: &str) -> CoercionResult {
    let clean = display_value.trim().to_string();
    CoercionResult::success(clean, value.clone())
}

fn coerce_number(value: &Value, display_value: &str) -> CoercionResult {
    // First try to get from the value field
    if let Some(n) = value.as_f64() {
        let clean = format_number(n);
        return CoercionResult::success(clean, value.clone());
    }

    // Try to parse from display value
    let cleaned: String = display_value
        .chars()
        .filter(|c| c.is_ascii_digit() || *c == '.' || *c == '-' || *c == '+')
        .collect();

    if let Ok(n) = cleaned.parse::<f64>() {
        let clean = format_number(n);
        let typed = serde_json::Number::from_f64(n)
            .map(Value::Number)
            .unwrap_or(Value::String(clean.clone()));
        return CoercionResult::with_warning(
            clean,
            typed,
            &format!("Parsed number from '{}'", display_value),
        );
    }

    CoercionResult::failure(display_value, "Could not parse as number")
}

fn coerce_currency(value: &Value, display_value: &str) -> CoercionResult {
    // First try to get from the value field
    if let Some(n) = value.as_f64() {
        let clean = format_currency(n);
        return CoercionResult::success(clean, value.clone());
    }

    // Try to parse from display value
    let cleaned: String = display_value
        .chars()
        .filter(|c| c.is_ascii_digit() || *c == '.' || *c == '-')
        .collect();

    if let Ok(n) = cleaned.parse::<f64>() {
        let clean = format_currency(n);
        let typed = serde_json::Number::from_f64(n)
            .map(Value::Number)
            .unwrap_or(Value::String(clean.clone()));
        return CoercionResult::with_warning(
            clean,
            typed,
            &format!("Parsed currency from '{}'", display_value),
        );
    }

    CoercionResult::failure(display_value, "Could not parse as currency")
}

fn coerce_percent(value: &Value, display_value: &str) -> CoercionResult {
    // First try to get from the value field
    if let Some(n) = value.as_f64() {
        let clean = format_percent(n);
        return CoercionResult::success(clean, value.clone());
    }

    // Try to parse from display value
    let cleaned: String = display_value
        .chars()
        .filter(|c| c.is_ascii_digit() || *c == '.' || *c == '-')
        .collect();

    if let Ok(n) = cleaned.parse::<f64>() {
        let clean = format_percent(n);
        let typed = serde_json::Number::from_f64(n)
            .map(Value::Number)
            .unwrap_or(Value::String(clean.clone()));
        return CoercionResult::with_warning(
            clean,
            typed,
            &format!("Parsed percent from '{}'", display_value),
        );
    }

    CoercionResult::failure(display_value, "Could not parse as percent")
}

fn coerce_boolean(value: &Value, display_value: &str) -> CoercionResult {
    // First try to get from the value field
    if let Some(b) = value.as_bool() {
        let clean = if b { "Yes" } else { "No" }.to_string();
        return CoercionResult::success(clean, value.clone());
    }

    // Try to interpret from display value
    let lower = display_value.to_lowercase();
    let is_true = matches!(
        lower.trim(),
        "true" | "yes" | "1" | "on" | "y" | "t" | "active" | "enabled"
    );
    let is_false = matches!(
        lower.trim(),
        "false" | "no" | "0" | "off" | "n" | "f" | "inactive" | "disabled"
    );

    if is_true {
        CoercionResult::success("Yes".to_string(), Value::Bool(true))
    } else if is_false {
        CoercionResult::success("No".to_string(), Value::Bool(false))
    } else {
        CoercionResult::with_warning(
            display_value.to_string(),
            Value::Bool(false),
            &format!("Defaulted to false for ambiguous value '{}'", display_value),
        )
    }
}

fn coerce_date(value: &Value, display_value: &str) -> CoercionResult {
    let date_str = match value.as_str() {
        Some(s) => s,
        None => display_value,
    };

    // Try to normalize to ISO format
    if let Some(normalized) = normalize_date(date_str) {
        CoercionResult::success(normalized.clone(), Value::String(normalized))
    } else {
        // Keep original if we can't normalize
        CoercionResult::with_warning(
            display_value.to_string(),
            Value::String(display_value.to_string()),
            "Could not normalize date format",
        )
    }
}

fn format_number(n: f64) -> String {
    if n.fract() == 0.0 && n.abs() < 1e15 {
        format!("{:.0}", n)
    } else {
        format!("{:.2}", n)
    }
}

fn format_currency(n: f64) -> String {
    format!("${:.2}", n)
}

fn format_percent(n: f64) -> String {
    if n <= 1.0 && n >= -1.0 {
        format!("{:.1}%", n * 100.0)
    } else {
        format!("{:.1}%", n)
    }
}

fn normalize_date(s: &str) -> Option<String> {
    let trimmed = s.trim();
    
    // Already ISO format
    if trimmed.len() == 10 && trimmed.chars().nth(4) == Some('-') && trimmed.chars().nth(7) == Some('-') {
        return Some(trimmed.to_string());
    }

    // Try MM/DD/YYYY
    if trimmed.contains('/') {
        let parts: Vec<&str> = trimmed.split('/').collect();
        if parts.len() == 3 {
            let (month, day, year) = if parts[2].len() == 4 {
                (parts[0], parts[1], parts[2])
            } else if parts[0].len() == 4 {
                (parts[1], parts[2], parts[0])
            } else {
                return None;
            };
            return Some(format!("{}-{:0>2}-{:0>2}", year, month, day));
        }
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn coerces_string() {
        let result = coerce_to_column_type(&json!("test"), "  test  ", "string");
        assert!(result.success);
        assert_eq!(result.clean_value, "test");
    }

    #[test]
    fn coerces_number_from_value() {
        let result = coerce_to_column_type(&json!(42.5), "$42.50", "number");
        assert!(result.success);
        assert_eq!(result.clean_value, "42.50");
    }

    #[test]
    fn coerces_number_from_string() {
        let result = coerce_to_column_type(&json!("$1,234"), "$1,234", "number");
        assert!(result.success);
        assert_eq!(result.clean_value, "1234");
    }

    #[test]
    fn coerces_currency() {
        let result = coerce_to_column_type(&json!(99.99), "99.99", "currency");
        assert!(result.success);
        assert_eq!(result.clean_value, "$99.99");
    }

    #[test]
    fn coerces_percent() {
        let result = coerce_to_column_type(&json!(0.75), "75%", "percent");
        assert!(result.success);
        assert_eq!(result.clean_value, "75.0%");
    }

    #[test]
    fn coerces_boolean_true() {
        let result = coerce_to_column_type(&json!(true), "Yes", "boolean");
        assert!(result.success);
        assert_eq!(result.clean_value, "Yes");
    }

    #[test]
    fn coerces_boolean_from_string() {
        let result = coerce_to_column_type(&json!("active"), "active", "boolean");
        assert!(result.success);
        assert_eq!(result.clean_value, "Yes");
    }

    #[test]
    fn coerces_date_iso() {
        let result = coerce_to_column_type(&json!("2024-01-15"), "2024-01-15", "date");
        assert!(result.success);
        assert_eq!(result.clean_value, "2024-01-15");
    }

    #[test]
    fn coerces_date_us_format() {
        let result = coerce_to_column_type(&json!("01/15/2024"), "01/15/2024", "date");
        assert!(result.success);
        assert_eq!(result.clean_value, "2024-01-15");
    }

    #[test]
    fn handles_invalid_number() {
        let result = coerce_to_column_type(&json!("not a number"), "not a number", "number");
        assert!(!result.success);
        assert!(result.message.is_some());
    }
}
