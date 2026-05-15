//! Assembles prompts and delegates to `LlmRouter`.

use crate::commands::types::{AgentConfig, AgentType};
use crate::llm::LlmRouter;

pub struct Orchestrator {
    pub llm: std::sync::Arc<LlmRouter>,
}

impl Orchestrator {
    pub fn new(llm: std::sync::Arc<LlmRouter>) -> Self {
        Self { llm }
    }

    pub async fn generate_single(
        &self,
        prompt: &str,
        config: &AgentConfig,
        row_context: &[String],
    ) -> Result<(String, Option<i64>, Option<f64>, String), String> {
        let system = self.build_single_cell_system_prompt(config);
        let user = self.build_single_cell_user_prompt(prompt, row_context, config);
        let max_tok = config.max_tokens.unwrap_or(2048);
        self.llm
            .chat_completion(
                &config.llm_provider,
                &config.model,
                &system,
                &user,
                config.temperature,
                max_tok,
            )
            .await
    }

    fn build_single_cell_system_prompt(&self, config: &AgentConfig) -> String {
        let base = match config.agent_type {
            AgentType::SingleCellGenerate => {
                "You are a precise data assistant. Output only the cell value requested, no markdown fences or explanations."
            }
            AgentType::SingleCellTransform => {
                "You transform an existing cell value. Output only the new value, no markdown or commentary."
            }
        };
        let type_hint = config
            .column_type
            .as_deref()
            .map(|t| format!(" Column type: {}.", t))
            .unwrap_or_default();
        format!("{}{}", base, type_hint)
    }

    fn build_single_cell_user_prompt(
        &self,
        prompt: &str,
        row_context: &[String],
        config: &AgentConfig,
    ) -> String {
        let mut body = if row_context.is_empty() {
            prompt.to_string()
        } else {
            let ctx = row_context.join("\n");
            format!(
                "Row context (other columns in this row):\n{}\n\nTask:\n{}",
                ctx, prompt
            )
        };
        if config.use_context {
            if let Some(ref rag) = config.rag_snippet {
                if !rag.trim().is_empty() {
                    body.push_str("\n\nExternal context (RAG):\n");
                    body.push_str(rag);
                }
            }
        }
        body
    }
}
