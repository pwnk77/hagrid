//! Typed plan contract shared by planner preview and UI.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum PlanOperation {
    Generate,
    Enrich,
    Transform,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PlanColumnRef {
    pub id: Option<String>,
    pub name: String,
    pub col_type: String,
    pub exists: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PlanStep {
    pub id: String,
    pub operation: PlanOperation,
    pub prompt_template: String,
    pub source_column_ids: Vec<String>,
    pub target_column_ids: Vec<String>,
    pub depends_on_step_ids: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PlanWarning {
    pub code: String,
    pub message: String,
    pub blocking: bool,
    pub suggestion: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanPreflight {
    pub row_count: i64,
    pub target_count: i64,
    pub total_cell_calls: i64,
    pub provider: String,
    pub model: String,
    pub cost_limit_usd: f64,
    pub spent_usd: f64,
    pub estimated_cost_usd: f64,
    pub budget_warning: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExecutablePlan {
    pub version: u8,
    pub grid_id: String,
    pub prompt: String,
    pub operation: PlanOperation,
    pub row_start: i64,
    pub row_end: i64,
    pub source_columns: Vec<PlanColumnRef>,
    pub target_columns: Vec<PlanColumnRef>,
    pub proposed_columns: Vec<PlanColumnRef>,
    pub steps: Vec<PlanStep>,
    pub warnings: Vec<PlanWarning>,
    pub estimated_calls: i64,
    pub preflight: PlanPreflight,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
#[allow(dead_code)]
pub struct PlanResolutionInput {
    pub grid_id: String,
    pub prompt: String,
    pub row_start: Option<i64>,
    pub row_end: Option<i64>,
    pub target_column_id: Option<String>,
    pub allow_new_columns: bool,
    pub use_context: bool,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn executable_plan_serializes_to_expected_shape() {
        let plan = ExecutablePlan {
            version: 1,
            grid_id: "g-1".into(),
            prompt: "summarize @Notes into Summary".into(),
            operation: PlanOperation::Enrich,
            row_start: 0,
            row_end: 9,
            source_columns: vec![PlanColumnRef {
                id: Some("c-notes".into()),
                name: "Notes".into(),
                col_type: "string".into(),
                exists: true,
            }],
            target_columns: vec![PlanColumnRef {
                id: Some("c-summary".into()),
                name: "Summary".into(),
                col_type: "string".into(),
                exists: true,
            }],
            proposed_columns: vec![],
            steps: vec![PlanStep {
                id: "step-1".into(),
                operation: PlanOperation::Enrich,
                prompt_template: "summarize {{Notes}} into Summary".into(),
                source_column_ids: vec!["c-notes".into()],
                target_column_ids: vec!["c-summary".into()],
                depends_on_step_ids: vec![],
            }],
            warnings: vec![PlanWarning {
                code: "budget_near_limit".into(),
                message: "Planned calls may exceed budget.".into(),
                blocking: false,
                suggestion: Some("Narrow row range.".into()),
            }],
            estimated_calls: 10,
            preflight: PlanPreflight {
                row_count: 10,
                target_count: 1,
                total_cell_calls: 10,
                provider: "openrouter".into(),
                model: "openai/gpt-4o-mini".into(),
                cost_limit_usd: 10.0,
                spent_usd: 3.5,
                estimated_cost_usd: 2.0,
                budget_warning: false,
            },
        };

        let v = serde_json::to_value(plan).unwrap();
        assert_eq!(v.get("version"), Some(&json!(1)));
        assert_eq!(
            v.get("sourceColumns")
                .and_then(|s| s.as_array())
                .map(|a| a.len()),
            Some(1)
        );
        assert_eq!(
            v.get("steps")
                .and_then(|s| s.as_array())
                .and_then(|arr| arr.first())
                .and_then(|step| step.get("promptTemplate"))
                .and_then(|x| x.as_str()),
            Some("summarize {{Notes}} into Summary")
        );
    }
}
