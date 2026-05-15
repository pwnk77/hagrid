//! Schema / plan validation (P2-3 subset).

use serde_json::Value;

use crate::error::AppError;

/// Ensure planner JSON references only known column names in `target_columns`.
pub fn validate_plan_columns(draft: &Value, column_ids_by_name: &[(String, String)]) -> Result<(), AppError> {
    let names: std::collections::HashSet<&str> =
        column_ids_by_name.iter().map(|(n, _)| n.as_str()).collect();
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
        let pairs = vec![
            ("A".into(), "id-a".into()),
            ("B".into(), "id-b".into()),
        ];
        validate_plan_columns(&draft, &pairs).unwrap();
    }
}
