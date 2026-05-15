//! Planning tools: prompt parsing, schema resolution, and run plan building.
//!
//! Wraps existing planner.rs and schema_resolver.rs behavior as typed tool operations.

use std::sync::Arc;

use libsql::Connection;
use serde_json::Value;
use tokio::sync::Mutex;

use crate::agent::types::{CellOutputSchema, CellTask, HagridRunPlan};
use crate::error::AppError;
use crate::mentions;
use crate::plan::{ExecutablePlan, PlanColumnRef};
use crate::planner;
use crate::schema_resolver::{
    build_executable_plan, load_column_catalog, normalize_row_range, ColumnCatalogEntry,
};

/// Planning tool for prompt parsing, schema resolution, and run planning.
pub struct PlanningTool {
    db: Arc<Mutex<Connection>>,
}

impl PlanningTool {
    pub fn new(db: Arc<Mutex<Connection>>) -> Self {
        Self { db }
    }

    /// Parse a prompt to extract column mentions.
    pub fn parse_prompt(&self, prompt: &str) -> Vec<String> {
        mentions::extract_mentions(prompt)
    }

    /// Load the schema map (column catalog) for a grid within a row range.
    pub async fn load_schema_map(
        &self,
        grid_id: &str,
        row_start: i64,
        row_end: i64,
    ) -> Result<Vec<ColumnCatalogEntry>, AppError> {
        let conn = self.db.lock().await;
        load_column_catalog(&conn, grid_id, row_start, row_end).await
    }

    /// Resolve columns from planner draft and catalog.
    pub fn resolve_columns(
        &self,
        grid_id: &str,
        prompt: &str,
        row_count: i64,
        row_start: Option<i64>,
        row_end: Option<i64>,
        selected_target_id: Option<&str>,
        allow_new_columns: bool,
        draft: &Value,
        catalog: &[ColumnCatalogEntry],
    ) -> ExecutablePlan {
        let range = normalize_row_range(row_count, row_start, row_end);
        build_executable_plan(
            grid_id,
            prompt,
            &range,
            selected_target_id,
            allow_new_columns,
            draft,
            catalog,
        )
    }

    /// Build a planner draft message from column names and goal.
    pub fn build_planner_message(&self, column_names: &[String], goal: &str) -> String {
        let double_brace = mentions::to_double_brace_planner(goal, column_names);
        planner::planner_user_message(column_names, goal, &double_brace)
    }

    /// Get the planner system prompt.
    pub fn planner_system_prompt(&self) -> &'static str {
        planner::planner_system_prompt()
    }

    /// Derive cell output schemas from target columns.
    pub fn derive_cell_schemas(&self, target_columns: &[PlanColumnRef]) -> Vec<CellOutputSchema> {
        target_columns
            .iter()
            .map(|col| CellOutputSchema {
                column_id: col.id.clone().unwrap_or_default(),
                column_name: col.name.clone(),
                column_type: col.col_type.clone(),
                expected_type: Self::column_type_to_expected(&col.col_type),
                validation_rules: None,
            })
            .collect()
    }

    /// Build cell tasks from an executable plan.
    pub fn build_cell_tasks(&self, plan: &ExecutablePlan) -> Vec<CellTask> {
        let mut tasks = Vec::new();
        for step in &plan.steps {
            let target_cols: Vec<&PlanColumnRef> = plan
                .target_columns
                .iter()
                .chain(plan.proposed_columns.iter())
                .filter(|c| {
                    c.id.as_ref().map_or(true, |id| step.target_column_ids.contains(id))
                })
                .collect();

            for row in plan.row_start..=plan.row_end {
                for col in &target_cols {
                    tasks.push(CellTask {
                        row_index: row,
                        column_id: col.id.clone().unwrap_or_default(),
                        column_name: col.name.clone(),
                        column_type: col.col_type.clone(),
                        prompt_template: step.prompt_template.clone(),
                        source_column_ids: step.source_column_ids.clone(),
                    });
                }
            }
        }
        tasks
    }

    /// Build a HagridRunPlan from an ExecutablePlan.
    pub fn build_run_plan(&self, run_id: &str, plan: &ExecutablePlan, use_context: bool) -> HagridRunPlan {
        let cell_tasks = self.build_cell_tasks(plan);
        let output_schemas = self.derive_cell_schemas(&plan.target_columns);

        HagridRunPlan {
            run_id: run_id.to_string(),
            grid_id: plan.grid_id.clone(),
            prompt: plan.prompt.clone(),
            row_start: plan.row_start,
            row_end: plan.row_end,
            cell_tasks,
            output_schemas,
            use_context,
            estimated_calls: plan.estimated_calls,
            estimated_cost_usd: plan.preflight.estimated_cost_usd,
        }
    }

    /// Map column type to expected output type for structured output.
    fn column_type_to_expected(col_type: &str) -> String {
        match col_type {
            "number" | "currency" | "percent" => "number".to_string(),
            "boolean" => "boolean".to_string(),
            "date" => "string".to_string(),
            "select" | "enum" => "string".to_string(),
            _ => "string".to_string(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mentions;

    #[test]
    fn parses_prompt_mentions() {
        let mentions = mentions::extract_mentions("Summarize @Notes into @Summary");
        assert!(mentions.contains(&"Notes".to_string()));
        assert!(mentions.contains(&"Summary".to_string()));
    }

    #[test]
    fn derives_cell_schemas_from_columns() {
        let cols = vec![
            PlanColumnRef {
                id: Some("c1".into()),
                name: "Budget".into(),
                col_type: "number".into(),
                exists: true,
            },
            PlanColumnRef {
                id: Some("c2".into()),
                name: "Active".into(),
                col_type: "boolean".into(),
                exists: true,
            },
        ];
        let schemas: Vec<CellOutputSchema> = cols
            .iter()
            .map(|col| CellOutputSchema {
                column_id: col.id.clone().unwrap_or_default(),
                column_name: col.name.clone(),
                column_type: col.col_type.clone(),
                expected_type: PlanningTool::column_type_to_expected(&col.col_type),
                validation_rules: None,
            })
            .collect();
        assert_eq!(schemas.len(), 2);
        assert_eq!(schemas[0].expected_type, "number");
        assert_eq!(schemas[1].expected_type, "boolean");
    }
}
