//! @Column mention parsing and row interpolation (P2-1 subset).

use std::collections::HashSet;

/// Column names referenced as `@Name` (not escaped as `\@`).
pub fn extract_mentions(prompt: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut i = 0;
    let chars: Vec<char> = prompt.chars().collect();
    while i < chars.len() {
        if chars[i] == '@' && (i == 0 || chars[i - 1] != '\\') {
            let start = i + 1;
            let mut j = start;
            while j < chars.len() {
                let c = chars[j];
                if c.is_whitespace() || c == '@' {
                    break;
                }
                if c.is_alphanumeric() || c == '_' {
                    j += 1;
                } else {
                    break;
                }
            }
            if j > start {
                let name: String = chars[start..j].iter().collect();
                if !out.iter().any(|s| s == &name) {
                    out.push(name);
                }
            }
            i = j;
            continue;
        }
        i += 1;
    }
    out
}

/// Replace `@Col` tokens using column name → display value (MVP: plain substitution).
pub fn interpolate_row_mentions(prompt: &str, columns: &[(String, String)]) -> String {
    let set: HashSet<&str> = columns.iter().map(|(n, _)| n.as_str()).collect();
    let mut i = 0;
    let chars: Vec<char> = prompt.chars().collect();
    let mut buf = String::new();
    while i < chars.len() {
        if chars[i] == '@' && (i == 0 || chars[i - 1] != '\\') {
            let start = i + 1;
            let mut j = start;
            while j < chars.len() {
                let c = chars[j];
                if c.is_whitespace() || c == '@' {
                    break;
                }
                if c.is_alphanumeric() || c == '_' {
                    j += 1;
                } else {
                    break;
                }
            }
            if j > start {
                let name: String = chars[start..j].iter().collect();
                if set.contains(name.as_str()) {
                    let val = columns
                        .iter()
                        .find(|(n, _)| n == &name)
                        .map(|(_, v)| v.as_str())
                        .unwrap_or("");
                    buf.push_str(val);
                    i = j;
                    continue;
                }
            }
        }
        buf.push(chars[i]);
        i += 1;
    }
    buf
}

/// Planner-friendly `{{Column}}` template (P2-1); names must match `known` column names.
pub fn to_double_brace_planner(prompt: &str, known: &[String]) -> String {
    let set: HashSet<&str> = known.iter().map(|s| s.as_str()).collect();
    let mut i = 0;
    let chars: Vec<char> = prompt.chars().collect();
    let mut buf = String::new();
    while i < chars.len() {
        if chars[i] == '@' && (i == 0 || chars[i - 1] != '\\') {
            let start = i + 1;
            let mut j = start;
            while j < chars.len() {
                let c = chars[j];
                if c.is_whitespace() || c == '@' {
                    break;
                }
                if c.is_alphanumeric() || c == '_' {
                    j += 1;
                } else {
                    break;
                }
            }
            if j > start {
                let name: String = chars[start..j].iter().collect();
                if set.contains(name.as_str()) {
                    buf.push_str("{{");
                    buf.push_str(&name);
                    buf.push_str("}}");
                    i = j;
                    continue;
                }
            }
        }
        buf.push(chars[i]);
        i += 1;
    }
    buf
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_unique_mentions() {
        let m = extract_mentions("Hi @A and @B plus @A");
        assert_eq!(m, vec!["A".to_string(), "B".to_string()]);
    }

    #[test]
    fn skips_escaped() {
        let m = extract_mentions(r"email \@foo @bar");
        assert_eq!(m, vec!["bar".to_string()]);
    }

    #[test]
    fn double_brace_planner() {
        let s = to_double_brace_planner(
            "Fill @Topic for @Notes",
            &["Topic".into(), "Notes".into()],
        );
        assert_eq!(s, "Fill {{Topic}} for {{Notes}}");
    }

    #[test]
    fn interpolates() {
        let cols = vec![
            ("Topic".into(), "X".into()),
            ("Notes".into(), "Y".into()),
        ];
        let s = interpolate_row_mentions("T=@Topic N=@Notes", &cols);
        assert_eq!(s, "T=X N=Y");
    }
}
