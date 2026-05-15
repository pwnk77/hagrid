//! IPC: list @-mentions in a prompt string.

#[tauri::command(rename_all = "snake_case")]
pub fn parse_prompt_mentions(prompt: String) -> Vec<String> {
    crate::mentions::extract_mentions(&prompt)
}
