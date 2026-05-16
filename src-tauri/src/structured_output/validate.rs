//! Validation for structured cell outputs.
//!
//! Parses model responses as JSON and validates against expected schema.

#![allow(dead_code)]

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::schema::StructuredCellOutput;

/// Validation status for a structured output.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ValidationStatus {
    /// Output is valid and matches expected type.
    Valid,
    /// Output was coerced to match expected type.
    Coerced,
    /// Output is invalid (wrong type, missing fields).
    Invalid,
    /// Error during parsing or validation.
    Error,
}

impl ValidationStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            ValidationStatus::Valid => "valid",
            ValidationStatus::Coerced => "coerced",
            ValidationStatus::Invalid => "invalid",
            ValidationStatus::Error => "error",
        }
    }

    pub fn from_str(s: &str) -> Option<Self> {
        match s {
            "valid" => Some(ValidationStatus::Valid),
            "coerced" => Some(ValidationStatus::Coerced),
            "invalid" => Some(ValidationStatus::Invalid),
            "error" => Some(ValidationStatus::Error),
            _ => None,
        }
    }

    pub fn is_valid(&self) -> bool {
        matches!(self, ValidationStatus::Valid)
    }

    pub fn is_coerced(&self) -> bool {
        matches!(self, ValidationStatus::Coerced)
    }

    pub fn is_invalid(&self) -> bool {
        matches!(self, ValidationStatus::Invalid)
    }

    pub fn is_error(&self) -> bool {
        matches!(self, ValidationStatus::Error)
    }
}

/// Result of validating a structured output.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ValidationResult {
    pub status: ValidationStatus,
    pub message: Option<String>,
    pub output: Option<StructuredCellOutput>,
    pub raw_json: String,
    pub clean_value: Option<String>,
}

impl ValidationResult {
    pub fn valid(output: StructuredCellOutput, raw_json: String) -> Self {
        let clean_value = Some(output.display_value.clone());
        Self {
            status: ValidationStatus::Valid,
            message: None,
            clean_value,
            output: Some(output),
            raw_json,
        }
    }

    pub fn coerced(output: StructuredCellOutput, raw_json: String, message: &str) -> Self {
        let clean_value = Some(output.display_value.clone());
        Self {
            status: ValidationStatus::Coerced,
            message: Some(message.to_string()),
            clean_value,
            output: Some(output),
            raw_json,
        }
    }

    pub fn invalid(raw_json: String, message: &str) -> Self {
        Self {
            status: ValidationStatus::Invalid,
            message: Some(message.to_string()),
            clean_value: None,
            output: None,
            raw_json,
        }
    }

    pub fn error(raw_json: String, message: &str) -> Self {
        Self {
            status: ValidationStatus::Error,
            message: Some(message.to_string()),
            clean_value: None,
            output: None,
            raw_json,
        }
    }
}

/// Parse and validate a model response as structured output.
pub fn validate_structured_output(response: &str, column_type: &str) -> ValidationResult {
    let trimmed = response.trim();
    
    // Try to extract JSON from the response
    let json_str = extract_json(trimmed);
    
    // Parse as JSON
    let parsed: Value = match serde_json::from_str(&json_str) {
        Ok(v) => v,
        Err(e) => {
            return ValidationResult::error(
                response.to_string(),
                &format!("Failed to parse JSON: {}", e),
            );
        }
    };

    // Check required fields
    let obj = match parsed.as_object() {
        Some(o) => o,
        None => {
            return ValidationResult::invalid(
                json_str,
                "Response is not a JSON object",
            );
        }
    };

    // Check for displayValue (required)
    let display_value = match obj.get("displayValue").or(obj.get("display_value")) {
        Some(Value::String(s)) => s.clone(),
        Some(v) => v.to_string().trim_matches('"').to_string(),
        None => {
            // Try to extract from value field
            match obj.get("value") {
                Some(v) => value_to_display_string(v),
                None => {
                    return ValidationResult::invalid(
                        json_str,
                        "Missing required field: displayValue",
                    );
                }
            }
        }
    };

    // Get value field
    let value = obj.get("value").cloned().unwrap_or(Value::String(display_value.clone()));

    // Validate value matches expected column type
    let (valid_value, was_coerced, coercion_msg) = validate_value_type(&value, column_type);

    // Extract optional fields
    let confidence = obj.get("confidence").and_then(|v| v.as_f64());
    let reason = obj.get("reason").and_then(|v| v.as_str()).map(String::from);
    let sources = extract_string_array(obj.get("sources"));
    let warnings = extract_string_array(obj.get("warnings"));

    let output = StructuredCellOutput {
        value: valid_value,
        display_value,
        confidence,
        reason,
        sources,
        warnings,
    };

    if was_coerced {
        ValidationResult::coerced(output, json_str, &coercion_msg)
    } else {
        ValidationResult::valid(output, json_str)
    }
}

/// Extract JSON from a response that may have surrounding text.
fn extract_json(response: &str) -> String {
    // Try to find JSON object boundaries
    if let Some(start) = response.find('{') {
        if let Some(end) = response.rfind('}') {
            if end > start {
                return response[start..=end].to_string();
            }
        }
    }
    response.to_string()
}

/// Convert a JSON value to a display string.
fn value_to_display_string(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        Value::Bool(b) => if *b { "Yes" } else { "No" }.to_string(),
        Value::Null => String::new(),
        _ => value.to_string(),
    }
}

/// Validate and optionally coerce a value to match the expected column type.
fn validate_value_type(value: &Value, column_type: &str) -> (Value, bool, String) {
    match column_type {
        "number" | "currency" | "percent" => {
            match value {
                Value::Number(_) => (value.clone(), false, String::new()),
                Value::String(s) => {
                    if let Ok(n) = parse_number(s) {
                        (Value::Number(serde_json::Number::from_f64(n).unwrap_or_else(|| serde_json::Number::from(0))), true, format!("Coerced string '{}' to number", s))
                    } else {
                        (value.clone(), true, format!("Could not coerce '{}' to number", s))
                    }
                }
                _ => (value.clone(), true, format!("Expected number, got {:?}", value)),
            }
        }
        "boolean" => {
            match value {
                Value::Bool(_) => (value.clone(), false, String::new()),
                Value::String(s) => {
                    let lower = s.to_lowercase();
                    let b = matches!(lower.as_str(), "true" | "yes" | "1" | "on" | "y");
                    (Value::Bool(b), true, format!("Coerced string '{}' to boolean", s))
                }
                Value::Number(n) => {
                    let b = n.as_f64().map(|f| f != 0.0).unwrap_or(false);
                    (Value::Bool(b), true, format!("Coerced number to boolean"))
                }
                _ => (Value::Bool(false), true, format!("Expected boolean, got {:?}", value)),
            }
        }
        "date" => {
            match value {
                Value::String(s) => {
                    if is_valid_date(s) {
                        (value.clone(), false, String::new())
                    } else {
                        (value.clone(), true, format!("Date format may be non-standard: {}", s))
                    }
                }
                _ => (Value::String(value.to_string()), true, format!("Expected date string, got {:?}", value)),
            }
        }
        _ => {
            // String type - accept anything but convert to string
            match value {
                Value::String(_) => (value.clone(), false, String::new()),
                _ => (Value::String(value_to_display_string(value)), true, "Converted to string".to_string()),
            }
        }
    }
}

/// Parse a string as a number, handling common formats.
fn parse_number(s: &str) -> Result<f64, ()> {
    let cleaned: String = s.chars()
        .filter(|c| c.is_ascii_digit() || *c == '.' || *c == '-' || *c == '+')
        .collect();
    cleaned.parse().map_err(|_| ())
}

/// Check if a string is a valid ISO 8601 date.
fn is_valid_date(s: &str) -> bool {
    // Simple check for YYYY-MM-DD format
    let parts: Vec<&str> = s.split('-').collect();
    if parts.len() == 3 {
        return parts[0].len() == 4 && parts[1].len() == 2 && parts[2].len() >= 2;
    }
    // Also accept other common formats
    s.contains('-') || s.contains('/')
}

/// Extract a string array from a JSON value.
fn extract_string_array(value: Option<&Value>) -> Vec<String> {
    value
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_str().map(String::from))
                .collect()
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_complete_output() {
        let json = r#"{"value": "Test", "displayValue": "Test", "confidence": 0.9}"#;
        let result = validate_structured_output(json, "string");
        assert_eq!(result.status, ValidationStatus::Valid);
        assert!(result.output.is_some());
    }

    #[test]
    fn extracts_json_from_markdown() {
        let response = "Here is the result:\n```json\n{\"value\": \"test\", \"displayValue\": \"test\"}\n```";
        let result = validate_structured_output(response, "string");
        assert_eq!(result.status, ValidationStatus::Valid);
    }

    #[test]
    fn coerces_string_to_number() {
        let json = r#"{"value": "$1,234.56", "displayValue": "$1,234.56"}"#;
        let result = validate_structured_output(json, "number");
        assert_eq!(result.status, ValidationStatus::Coerced);
        let output = result.output.unwrap();
        assert!(output.value.is_number());
    }

    #[test]
    fn coerces_string_to_boolean() {
        let json = r#"{"value": "yes", "displayValue": "Yes"}"#;
        let result = validate_structured_output(json, "boolean");
        assert_eq!(result.status, ValidationStatus::Coerced);
        let output = result.output.unwrap();
        assert_eq!(output.value, Value::Bool(true));
    }

    #[test]
    fn handles_missing_display_value() {
        let json = r#"{"value": 42}"#;
        let result = validate_structured_output(json, "number");
        assert_eq!(result.status, ValidationStatus::Valid);
        let output = result.output.unwrap();
        assert_eq!(output.display_value, "42");
    }

    #[test]
    fn rejects_invalid_json() {
        let response = "This is not JSON";
        let result = validate_structured_output(response, "string");
        assert_eq!(result.status, ValidationStatus::Error);
    }

    #[test]
    fn validation_status_roundtrips() {
        for status in [
            ValidationStatus::Valid,
            ValidationStatus::Coerced,
            ValidationStatus::Invalid,
            ValidationStatus::Error,
        ] {
            let s = status.as_str();
            let parsed = ValidationStatus::from_str(s).unwrap();
            assert_eq!(status, parsed);
        }
    }
}
