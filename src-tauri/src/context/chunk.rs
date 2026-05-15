//! Chunking for context source indexing.

use serde::Serialize;

const DEFAULT_CHUNK_CHARS: usize = 900;
const DEFAULT_OVERLAP_CHARS: usize = 160;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ContextChunk {
    pub id: String,
    pub chunk_index: i64,
    pub text: String,
    pub token_count: i64,
    pub start_pos: i64,
    pub end_pos: i64,
}

fn estimate_tokens(text: &str) -> i64 {
    (text.chars().count() as i64 / 4).max(1)
}

pub fn split_into_chunks(source_id: &str, content: &str) -> Vec<ContextChunk> {
    let chars: Vec<char> = content.chars().collect();
    if chars.is_empty() {
        return vec![];
    }
    let mut chunks = Vec::new();
    let mut idx: i64 = 0;
    let mut start: usize = 0;
    while start < chars.len() {
        let mut end = (start + DEFAULT_CHUNK_CHARS).min(chars.len());
        // Prefer whitespace boundary for cleaner snippets.
        if end < chars.len() {
            let mut back = end;
            while back > start + (DEFAULT_CHUNK_CHARS / 2) && !chars[back - 1].is_whitespace() {
                back -= 1;
            }
            if back > start + (DEFAULT_CHUNK_CHARS / 2) {
                end = back;
            }
        }
        let text: String = chars[start..end].iter().collect();
        let trimmed = text.trim();
        if !trimmed.is_empty() {
            chunks.push(ContextChunk {
                id: format!("{}:{}", source_id, idx),
                chunk_index: idx,
                text: trimmed.to_string(),
                token_count: estimate_tokens(trimmed),
                start_pos: start as i64,
                end_pos: end as i64,
            });
            idx += 1;
        }
        if end >= chars.len() {
            break;
        }
        start = end.saturating_sub(DEFAULT_OVERLAP_CHARS);
    }
    chunks
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chunks_have_stable_ids_and_overlap() {
        let text = "A".repeat(1200);
        let chunks = split_into_chunks("src-1", &text);
        assert!(chunks.len() >= 2);
        assert_eq!(chunks[0].id, "src-1:0");
        assert_eq!(chunks[1].id, "src-1:1");
        assert!(chunks[0].end_pos > chunks[1].start_pos);
    }

    #[test]
    fn empty_text_yields_no_chunks() {
        assert!(split_into_chunks("src-1", "   ").is_empty());
    }
}
