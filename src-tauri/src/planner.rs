//! Planner agent JSON draft (P2-2) — goal + column-aware template.

use serde_json::json;

/// Build the user message for planner LLM from column names and user goal.
pub fn planner_user_message(column_names: &[String], goal: &str, double_brace_goal: &str) -> String {
    let cols = column_names.join(", ");
    json!({
        "columns": column_names,
        "goal_plain": goal,
        "goal_template": double_brace_goal,
        "columns_csv": cols,
    })
    .to_string()
}

/// System prompt: compact JSON plan only.
pub fn planner_system_prompt() -> &'static str {
    "You are PlannerAgent. Reply with ONLY compact JSON: \
     {\"summary\":string,\"steps\":[string],\"target_columns\":[string]}"
}
