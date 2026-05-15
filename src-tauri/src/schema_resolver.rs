//! Deterministic resolver for planner draft -> executable plan.

use std::collections::{HashMap, HashSet, VecDeque};

use libsql::params;
use serde_json::Value;

use crate::error::AppError;
use crate::mentions;
use crate::plan::{ExecutablePlan, PlanColumnRef, PlanOperation, PlanStep, PlanWarning};

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub struct ColumnCatalogEntry {
    pub id: String,
    pub name: String,
    pub col_type: String,
    pub generation_prompt: Option<String>,
    pub depends_on: Vec<String>,
    pub display_order: i64,
    pub sample_values: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedRange {
    pub start: i64,
    pub end: i64,
    pub row_count: i64,
}

pub async fn load_column_catalog(
    conn: &libsql::Connection,
    grid_id: &str,
    row_start: i64,
    row_end: i64,
) -> Result<Vec<ColumnCatalogEntry>, AppError> {
    let mut rows = conn
        .query(
            "SELECT c.id, c.name, c.col_type, c.generation_prompt, c.depends_on, c.display_order,
                    COALESCE((
                        SELECT json_group_array(v.value) FROM (
                            SELECT cel.value
                            FROM cells cel
                            WHERE cel.grid_id = c.grid_id
                              AND cel.column_id = c.id
                              AND cel.row_index >= ?2
                              AND cel.row_index <= ?3
                              AND cel.value IS NOT NULL
                              AND trim(cel.value) != ''
                            LIMIT 3
                        ) AS v
                    ), '[]')
             FROM columns c
             WHERE c.grid_id = ?1
             ORDER BY c.display_order ASC",
            params![grid_id.to_string(), row_start, row_end],
        )
        .await?;

    let mut out = Vec::new();
    while let Some(r) = rows.next().await? {
        let depends_on_json: String = r.get(4)?;
        let sample_values_json: String = r.get(6)?;
        out.push(ColumnCatalogEntry {
            id: r.get(0)?,
            name: r.get(1)?,
            col_type: r.get(2)?,
            generation_prompt: r.get(3)?,
            depends_on: serde_json::from_str(&depends_on_json).unwrap_or_default(),
            display_order: r.get(5)?,
            sample_values: serde_json::from_str(&sample_values_json).unwrap_or_default(),
        });
    }
    Ok(out)
}

pub fn normalize_row_range(row_count: i64, row_start: Option<i64>, row_end: Option<i64>) -> ResolvedRange {
    if row_count <= 0 {
        return ResolvedRange {
            start: 0,
            end: -1,
            row_count: 0,
        };
    }
    let max = row_count - 1;
    let mut start = row_start.unwrap_or(0).clamp(0, max);
    let mut end = row_end.unwrap_or(max.min(9)).clamp(0, max);
    if end < start {
        std::mem::swap(&mut start, &mut end);
    }
    ResolvedRange {
        start,
        end,
        row_count: end - start + 1,
    }
}

fn strings_at(value: &Value, key: &str) -> Vec<String> {
    value
        .get(key)
        .and_then(|x| x.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_str())
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect()
        })
        .unwrap_or_default()
}

fn planner_hint_strings(draft: &Value, snake: &str, camel: &str) -> Vec<String> {
    let mut out = strings_at(draft, snake);
    out.extend(strings_at(draft, camel));
    out
}

fn infer_operation(prompt: &str, has_sources: bool, target_name: Option<&str>) -> PlanOperation {
    let p = prompt.to_ascii_lowercase();
    if p.contains("transform")
        || p.contains("rewrite")
        || p.contains("reformat")
        || p.contains("normalize")
    {
        return PlanOperation::Transform;
    }
    if has_sources {
        if let Some(name) = target_name {
            let lname = name.to_ascii_lowercase();
            if p.contains(&format!("into {}", lname)) || p.contains(&format!("to {}", lname)) {
                return PlanOperation::Enrich;
            }
        }
        return PlanOperation::Transform;
    }
    PlanOperation::Generate
}

fn infer_proposed_name(prompt: &str, fallback: &str) -> String {
    let lowered = prompt.to_ascii_lowercase();
    if let Some(pos) = lowered.rfind(" into ") {
        let suffix = prompt[(pos + 6)..].trim();
        let cleaned: String = suffix
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == ' ')
            .collect();
        if !cleaned.trim().is_empty() {
            return cleaned.trim().replace(' ', "_");
        }
    }
    fallback.to_string()
}

fn infer_proposed_type(operation: &PlanOperation) -> String {
    match operation {
        PlanOperation::Generate | PlanOperation::Enrich | PlanOperation::Transform => "string".into(),
    }
}

fn path_exists(prereq_to_dependents: &HashMap<String, Vec<String>>, from: &str, to: &str) -> bool {
    if from == to {
        return true;
    }
    let mut q = VecDeque::from([from.to_string()]);
    let mut seen: HashSet<String> = HashSet::from([from.to_string()]);
    while let Some(cur) = q.pop_front() {
        if let Some(nexts) = prereq_to_dependents.get(&cur) {
            for n in nexts {
                if n == to {
                    return true;
                }
                if seen.insert(n.clone()) {
                    q.push_back(n.clone());
                }
            }
        }
    }
    false
}

pub fn build_executable_plan(
    grid_id: &str,
    prompt: &str,
    range: &ResolvedRange,
    selected_target_id: Option<&str>,
    allow_new_columns: bool,
    draft: &Value,
    catalog: &[ColumnCatalogEntry],
) -> ExecutablePlan {
    let mut warnings: Vec<PlanWarning> = Vec::new();
    if range.row_count == 0 {
        warnings.push(PlanWarning {
            code: "empty_row_range".into(),
            message: "Selected row range has no rows.".into(),
            blocking: true,
            suggestion: Some("Adjust row start/end to include at least one row.".into()),
        });
    }

    let mut by_name: HashMap<String, &ColumnCatalogEntry> = HashMap::new();
    let mut by_id: HashMap<String, &ColumnCatalogEntry> = HashMap::new();
    for c in catalog {
        by_name.insert(c.name.to_ascii_lowercase(), c);
        by_id.insert(c.id.clone(), c);
    }

    let mut source_names = mentions::extract_mentions(prompt);
    source_names.extend(planner_hint_strings(draft, "source_columns", "sourceColumns"));
    source_names.sort();
    source_names.dedup();

    let mut source_columns = Vec::new();
    let mut source_ids = Vec::new();
    for src in source_names {
        if let Some(col) = by_name.get(&src.to_ascii_lowercase()) {
            source_columns.push(PlanColumnRef {
                id: Some(col.id.clone()),
                name: col.name.clone(),
                col_type: col.col_type.clone(),
                exists: true,
            });
            source_ids.push(col.id.clone());
        } else {
            warnings.push(PlanWarning {
                code: "unknown_source_mention".into(),
                message: format!("Unknown source mention: @{}", src),
                blocking: true,
                suggestion: Some("Use an existing column mention or fix casing/typo.".into()),
            });
        }
    }
    source_ids.sort();
    source_ids.dedup();

    let planner_targets = planner_hint_strings(draft, "target_columns", "targetColumns");
    let mut known_targets = Vec::new();
    let mut unknown_targets = Vec::new();
    for t in planner_targets {
        if let Some(col) = by_name.get(&t.to_ascii_lowercase()) {
            known_targets.push(*col);
        } else {
            unknown_targets.push(t);
        }
    }
    known_targets.sort_by_key(|c| c.display_order);
    known_targets.dedup_by_key(|c| c.id.clone());

    let mut target_columns = Vec::new();
    let mut proposed_columns = Vec::new();
    if let Some(tid) = selected_target_id {
        if let Some(col) = by_id.get(tid) {
            target_columns.push(PlanColumnRef {
                id: Some(col.id.clone()),
                name: col.name.clone(),
                col_type: col.col_type.clone(),
                exists: true,
            });
        } else {
            warnings.push(PlanWarning {
                code: "unknown_selected_target".into(),
                message: "Selected target column no longer exists in this grid.".into(),
                blocking: true,
                suggestion: Some("Re-select a target column.".into()),
            });
        }
    } else if known_targets.len() == 1 {
        let col = known_targets[0];
        target_columns.push(PlanColumnRef {
            id: Some(col.id.clone()),
            name: col.name.clone(),
            col_type: col.col_type.clone(),
            exists: true,
        });
    } else if known_targets.len() > 1 {
        warnings.push(PlanWarning {
            code: "ambiguous_targets".into(),
            message: "Planner references multiple possible target columns.".into(),
            blocking: true,
            suggestion: Some("Select one target column explicitly.".into()),
        });
    } else if unknown_targets.len() > 1 {
        warnings.push(PlanWarning {
            code: "multiple_unresolved_targets".into(),
            message: "Planner suggested multiple unknown target columns.".into(),
            blocking: true,
            suggestion: Some("Choose one target or refine the prompt.".into()),
        });
    } else {
        let inferred_name = unknown_targets
            .first()
            .cloned()
            .unwrap_or_else(|| infer_proposed_name(prompt, "Generated_Output"));
        let operation = infer_operation(prompt, !source_ids.is_empty(), Some(&inferred_name));
        let proposed = PlanColumnRef {
            id: None,
            name: inferred_name,
            col_type: infer_proposed_type(&operation),
            exists: false,
        };
        if allow_new_columns {
            proposed_columns.push(proposed);
        } else {
            warnings.push(PlanWarning {
                code: "confirmation_required_new_column".into(),
                message: "Plan requires creating a new target column.".into(),
                blocking: true,
                suggestion: Some("Confirm proposed column creation before running.".into()),
            });
            proposed_columns.push(proposed);
        }
    }

    let operation = infer_operation(
        prompt,
        !source_ids.is_empty(),
        target_columns
            .first()
            .or_else(|| proposed_columns.first())
            .map(|x| x.name.as_str()),
    );

    let mut prereq_to_dependents: HashMap<String, Vec<String>> = HashMap::new();
    for c in catalog {
        for dep in &c.depends_on {
            prereq_to_dependents
                .entry(dep.clone())
                .or_default()
                .push(c.id.clone());
        }
    }

    for target in &target_columns {
        if let Some(tid) = &target.id {
            for sid in &source_ids {
                if path_exists(&prereq_to_dependents, tid, sid) {
                    warnings.push(PlanWarning {
                        code: "cycle_risk".into(),
                        message: format!(
                            "Target '{}' is an upstream dependency of source '{}'; this plan may create a cycle.",
                            target.name, sid
                        ),
                        blocking: true,
                        suggestion: Some("Choose a different target or source set.".into()),
                    });
                    break;
                }
            }
        }
    }

    if target_columns.is_empty() && proposed_columns.is_empty() {
        warnings.push(PlanWarning {
            code: "no_target_resolved".into(),
            message: "Resolver could not determine a target column.".into(),
            blocking: true,
            suggestion: Some("Select a target column manually.".into()),
        });
    }

    let mut target_ids: Vec<String> = target_columns.iter().filter_map(|x| x.id.clone()).collect();
    if target_ids.is_empty() && !proposed_columns.is_empty() {
        target_ids.push("__proposed__".into());
    }

    let step_prompt = if source_columns.is_empty() {
        prompt.to_string()
    } else {
        let known_names: Vec<String> = catalog.iter().map(|c| c.name.clone()).collect();
        mentions::to_double_brace_planner(prompt, &known_names)
    };
    let steps = vec![PlanStep {
        id: "step-1".into(),
        operation: operation.clone(),
        prompt_template: step_prompt,
        source_column_ids: source_ids.clone(),
        target_column_ids: target_ids,
        depends_on_step_ids: vec![],
    }];

    let target_count = (target_columns.len() as i64) + (proposed_columns.len() as i64);
    let estimated_calls = range.row_count.max(0) * target_count.max(0);
    ExecutablePlan {
        version: 1,
        grid_id: grid_id.to_string(),
        prompt: prompt.to_string(),
        operation,
        row_start: range.start,
        row_end: range.end,
        source_columns,
        target_columns,
        proposed_columns,
        steps,
        warnings,
        estimated_calls,
        preflight: crate::plan::PlanPreflight {
            row_count: range.row_count,
            target_count,
            total_cell_calls: estimated_calls,
            provider: String::new(),
            model: String::new(),
            cost_limit_usd: 0.0,
            spent_usd: 0.0,
            estimated_cost_usd: 0.0,
            budget_warning: false,
        },
    }
}

/// Ensure planner JSON references only known column names in `target_columns`.
pub fn validate_plan_columns(draft: &Value, column_ids_by_name: &[(String, String)]) -> Result<(), AppError> {
    let names: HashSet<&str> = column_ids_by_name.iter().map(|(n, _)| n.as_str()).collect();
    if let Some(arr) = draft.get("target_columns").and_then(|v| v.as_array()) {
        for v in arr {
            if let Some(s) = v.as_str() {
                if !names.contains(s) {
                    return Err(AppError::Validation(format!(
                        "Plan references unknown column: {}",
                        s
                    )));
                }
            }
        }
    }
    Ok(())
}

/// Merge resolver metadata into the draft (pass-through with `resolved: true`).
pub fn attach_resolution_meta(mut draft: Value) -> Value {
    if let Some(obj) = draft.as_object_mut() {
        obj.insert("resolved".into(), true.into());
    }
    draft
}

#[cfg(test)]
mod validate_tests {
    use super::*;
    use serde_json::json;

    fn sample_catalog() -> Vec<ColumnCatalogEntry> {
        vec![
            ColumnCatalogEntry {
                id: "c-topic".into(),
                name: "Topic".into(),
                col_type: "string".into(),
                generation_prompt: None,
                depends_on: vec![],
                display_order: 0,
                sample_values: vec![],
            },
            ColumnCatalogEntry {
                id: "c-notes".into(),
                name: "Notes".into(),
                col_type: "string".into(),
                generation_prompt: None,
                depends_on: vec!["c-topic".into()],
                display_order: 1,
                sample_values: vec![],
            },
        ]
    }

    #[test]
    fn row_range_is_normalized() {
        assert_eq!(
            normalize_row_range(10, Some(9), Some(1)),
            ResolvedRange {
                start: 1,
                end: 9,
                row_count: 9
            }
        );
        assert_eq!(
            normalize_row_range(0, Some(1), Some(2)),
            ResolvedRange {
                start: 0,
                end: -1,
                row_count: 0
            }
        );
    }

    #[test]
    fn rejects_unknown_target_column() {
        let draft = json!({ "target_columns": ["A", "Ghost"] });
        let pairs = vec![("A".into(), "id-a".into())];
        let err = validate_plan_columns(&draft, &pairs).unwrap_err();
        assert!(err.to_string().contains("Ghost"));
    }

    #[test]
    fn accepts_known_target_columns() {
        let draft = json!({ "target_columns": ["A", "B"] });
        let pairs = vec![("A".into(), "id-a".into()), ("B".into(), "id-b".into())];
        validate_plan_columns(&draft, &pairs).unwrap();
    }

    #[test]
    fn known_target_is_selected() {
        let plan = build_executable_plan(
            "g-1",
            "Summarize @Topic into Notes",
            &normalize_row_range(10, Some(0), Some(9)),
            None,
            false,
            &json!({"target_columns": ["Notes"]}),
            &sample_catalog(),
        );
        assert_eq!(plan.target_columns.len(), 1);
        assert!(plan.warnings.iter().all(|w| !w.blocking));
    }

    #[test]
    fn unknown_target_proposes_column() {
        let plan = build_executable_plan(
            "g-1",
            "Summarize @Topic into Summary",
            &normalize_row_range(10, Some(0), Some(9)),
            None,
            true,
            &json!({"target_columns": ["Summary"]}),
            &sample_catalog(),
        );
        assert_eq!(plan.proposed_columns.len(), 1);
        assert_eq!(plan.proposed_columns[0].name, "Summary");
        assert!(plan.warnings.iter().all(|w| !w.blocking));
    }

    #[test]
    fn proposed_target_requires_confirmation_when_disallowed() {
        let plan = build_executable_plan(
            "g-1",
            "Summarize @Topic into Summary",
            &normalize_row_range(10, Some(0), Some(9)),
            None,
            false,
            &json!({"target_columns": ["Summary"]}),
            &sample_catalog(),
        );
        assert_eq!(plan.proposed_columns.len(), 1);
        assert!(plan
            .warnings
            .iter()
            .any(|w| w.code == "confirmation_required_new_column" && w.blocking));
    }

    #[test]
    fn multiple_targets_are_blocking() {
        let plan = build_executable_plan(
            "g-1",
            "Fill things",
            &normalize_row_range(10, Some(0), Some(9)),
            None,
            true,
            &json!({"target_columns": ["A", "B"]}),
            &sample_catalog(),
        );
        assert!(plan.warnings.iter().any(|w| w.code == "multiple_unresolved_targets" && w.blocking));
    }

    #[test]
    fn unknown_source_mentions_are_blocking() {
        let plan = build_executable_plan(
            "g-1",
            "Use @Missing into Notes",
            &normalize_row_range(10, Some(0), Some(9)),
            None,
            true,
            &json!({"target_columns": ["Notes"]}),
            &sample_catalog(),
        );
        assert!(plan.warnings.iter().any(|w| w.code == "unknown_source_mention" && w.blocking));
    }
}
