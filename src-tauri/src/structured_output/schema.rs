//! Schema definitions for structured cell outputs.
//!
//! Builds JSON schemas based on column type for requesting structured
//! outputs from LLMs and validating responses.

#![allow(dead_code)]

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

/// Schema for requesting structured cell output from an LLM.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CellOutputSchema {
    pub column_id: String,
    pub column_name: String,
    pub column_type: String,
    pub json_schema: Value,
}

/// Structured output from a model for a single cell.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StructuredCellOutput {
    /// The raw/typed value for storage and computation.
    pub value: Value,
    /// The display-friendly string value for the grid.
    pub display_value: String,
    /// Model confidence in the output (0.0 to 1.0).
    #[serde(default)]
    pub confidence: Option<f64>,
    /// Reasoning behind the generated value.
    #[serde(default)]
    pub reason: Option<String>,
    /// Source references used to generate the value.
    #[serde(default)]
    pub sources: Vec<String>,
    /// Warnings or caveats about the generated value.
    #[serde(default)]
    pub warnings: Vec<String>,
}

impl StructuredCellOutput {
    /// Extract the clean display value for cell storage.
    pub fn clean_value(&self) -> String {
        self.display_value.clone()
    }

    /// Check if confidence is below a threshold.
    pub fn is_low_confidence(&self, threshold: f64) -> bool {
        self.confidence.map(|c| c < threshold).unwrap_or(false)
    }
}

/// Build a JSON schema for structured output based on column type.
pub fn build_cell_schema(column_id: &str, column_name: &str, column_type: &str) -> CellOutputSchema {
    let value_schema = match column_type {
        "number" | "currency" | "percent" => json!({
            "type": "number"
        }),
        "boolean" => json!({
            "type": "boolean"
        }),
        "date" => json!({
            "type": "string",
            "description": "ISO 8601 date string (YYYY-MM-DD)"
        }),
        "select" | "enum" => json!({
            "type": "string",
            "description": "One of the allowed values for this column"
        }),
        _ => json!({
            "type": "string"
        }),
    };

    let json_schema = json!({
        "type": "object",
        "required": ["value", "displayValue"],
        "properties": {
            "value": value_schema,
            "displayValue": {
                "type": "string",
                "description": "Human-readable display value for the cell"
            },
            "confidence": {
                "type": "number",
                "minimum": 0,
                "maximum": 1,
                "description": "Confidence in the generated value (0.0 to 1.0)"
            },
            "reason": {
                "type": "string",
                "description": "Brief explanation of why this value was generated"
            },
            "sources": {
                "type": "array",
                "items": { "type": "string" },
                "description": "References to source material used"
            },
            "warnings": {
                "type": "array",
                "items": { "type": "string" },
                "description": "Any caveats or warnings about this value"
            }
        },
        "additionalProperties": false
    });

    CellOutputSchema {
        column_id: column_id.to_string(),
        column_name: column_name.to_string(),
        column_type: column_type.to_string(),
        json_schema,
    }
}

/// Build a prompt suffix instructing the model to return structured JSON.
pub fn build_structured_output_prompt(schema: &CellOutputSchema) -> String {
    format!(
        r#"
You MUST respond with ONLY a valid JSON object matching this schema:
{}

The "value" field should contain the {} value.
The "displayValue" field should contain a clean, human-readable string for display.
Include "confidence" (0.0-1.0) if you can estimate certainty.
Include "reason" to explain your answer briefly.
Include "sources" if you used specific references.
Include "warnings" for any caveats.

Do NOT include any text before or after the JSON object.
"#,
        serde_json::to_string_pretty(&schema.json_schema).unwrap_or_default(),
        schema.column_type
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_string_schema() {
        let schema = build_cell_schema("c1", "Name", "string");
        assert_eq!(schema.column_type, "string");
        let props = schema.json_schema.get("properties").unwrap();
        let value_type = props.get("value").unwrap().get("type").unwrap();
        assert_eq!(value_type, "string");
    }

    #[test]
    fn builds_number_schema() {
        let schema = build_cell_schema("c2", "Budget", "number");
        let props = schema.json_schema.get("properties").unwrap();
        let value_type = props.get("value").unwrap().get("type").unwrap();
        assert_eq!(value_type, "number");
    }

    #[test]
    fn builds_boolean_schema() {
        let schema = build_cell_schema("c3", "Active", "boolean");
        let props = schema.json_schema.get("properties").unwrap();
        let value_type = props.get("value").unwrap().get("type").unwrap();
        assert_eq!(value_type, "boolean");
    }

    #[test]
    fn structured_output_deserializes() {
        let json = r#"{
            "value": 42,
            "displayValue": "$42.00",
            "confidence": 0.95,
            "reason": "Based on market data",
            "sources": ["source1"],
            "warnings": []
        }"#;
        let output: StructuredCellOutput = serde_json::from_str(json).unwrap();
        assert_eq!(output.display_value, "$42.00");
        assert_eq!(output.confidence, Some(0.95));
        assert_eq!(output.sources.len(), 1);
    }

    #[test]
    fn structured_output_minimal() {
        let json = r#"{"value": "test", "displayValue": "test"}"#;
        let output: StructuredCellOutput = serde_json::from_str(json).unwrap();
        assert_eq!(output.display_value, "test");
        assert!(output.confidence.is_none());
        assert!(output.sources.is_empty());
    }

    #[test]
    fn low_confidence_detection() {
        let output = StructuredCellOutput {
            value: json!("test"),
            display_value: "test".to_string(),
            confidence: Some(0.3),
            reason: None,
            sources: vec![],
            warnings: vec![],
        };
        assert!(output.is_low_confidence(0.5));
        assert!(!output.is_low_confidence(0.2));
    }
}
