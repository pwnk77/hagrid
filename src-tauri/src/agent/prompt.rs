//! Prompt composition for the HagridAgent.
//!
//! Builds prompts with priority-ordered sections:
//! 1. Core role description
//! 2. Grid schema context
//! 3. Run policy constraints
//! 4. Memory/context from retrieval
//! 5. Tool definitions
//! 6. Output contract
//!
//! Note: This is infrastructure code for expanded harness integration.

#![allow(dead_code)]

use crate::agent::{ToolDefinition, ToolRegistry};
use crate::agent::types::{AgentToolKind, CellOutputSchema};

/// Priority levels for prompt sections.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum SectionPriority {
    Core = 0,
    Schema = 1,
    Policy = 2,
    Context = 3,
    Tools = 4,
    Output = 5,
}

/// A named section of a prompt with priority ordering.
#[derive(Debug, Clone)]
pub struct PromptSection {
    pub name: String,
    pub priority: SectionPriority,
    pub content: String,
}

impl PromptSection {
    pub fn new(name: impl Into<String>, priority: SectionPriority, content: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            priority,
            content: content.into(),
        }
    }
}

/// Builder for composing agent prompts with ordered sections.
pub struct PromptBuilder {
    sections: Vec<PromptSection>,
}

impl PromptBuilder {
    pub fn new() -> Self {
        Self { sections: Vec::new() }
    }

    /// Add the core Hagrid agent role.
    pub fn with_core_role(mut self) -> Self {
        self.sections.push(PromptSection::new(
            "core_role",
            SectionPriority::Core,
            CORE_ROLE_PROMPT,
        ));
        self
    }

    /// Add grid schema information.
    pub fn with_grid_schema(mut self, columns: &[(String, String)]) -> Self {
        if columns.is_empty() {
            return self;
        }

        let schema_lines: Vec<String> = columns
            .iter()
            .map(|(name, col_type)| format!("- {}: {}", name, col_type))
            .collect();

        let content = format!(
            "## Grid Schema\nThe grid has the following columns:\n{}",
            schema_lines.join("\n")
        );

        self.sections.push(PromptSection::new("grid_schema", SectionPriority::Schema, content));
        self
    }

    /// Add output schemas for target columns.
    pub fn with_output_schemas(mut self, schemas: &[CellOutputSchema]) -> Self {
        if schemas.is_empty() {
            return self;
        }

        let schema_lines: Vec<String> = schemas
            .iter()
            .map(|s| format!("- {} ({}): expects {}", s.column_name, s.column_type, s.expected_type))
            .collect();

        let content = format!(
            "## Output Schemas\nTarget columns and their expected types:\n{}",
            schema_lines.join("\n")
        );

        self.sections.push(PromptSection::new("output_schemas", SectionPriority::Output, content));
        self
    }

    /// Add run policy constraints.
    pub fn with_policy(mut self, max_retries: u32, cost_limit: f64) -> Self {
        let content = format!(
            "## Run Policy\n- Maximum retries per cell: {}\n- Cost limit: ${:.2} USD",
            max_retries, cost_limit
        );

        self.sections.push(PromptSection::new("policy", SectionPriority::Policy, content));
        self
    }

    /// Add retrieval context.
    pub fn with_context(mut self, rag_snippet: &str) -> Self {
        if rag_snippet.is_empty() {
            return self;
        }

        let content = format!(
            "## Retrieved Context\nUse the following context to inform your responses:\n\n{}",
            rag_snippet
        );

        self.sections.push(PromptSection::new("context", SectionPriority::Context, content));
        self
    }

    /// Add tool definitions from a registry.
    pub fn with_tools_from_registry(self, registry: &ToolRegistry, kind: Option<AgentToolKind>) -> Self {
        let definitions = match kind {
            Some(k) => registry.list_by_kind(k),
            None => registry.list_definitions(),
        };

        if definitions.is_empty() {
            return self;
        }

        self.with_tools(&definitions)
    }

    /// Add explicit tool definitions.
    pub fn with_tools(mut self, tools: &[ToolDefinition]) -> Self {
        if tools.is_empty() {
            return self;
        }

        let tool_lines: Vec<String> = tools
            .iter()
            .map(|t| {
                format!(
                    "### {}\n{}\nInput: {}\nOutput: {}",
                    t.name,
                    t.description,
                    serde_json::to_string_pretty(&t.input_schema).unwrap_or_default(),
                    serde_json::to_string_pretty(&t.output_schema).unwrap_or_default()
                )
            })
            .collect();

        let content = format!("## Available Tools\n\n{}", tool_lines.join("\n\n"));

        self.sections.push(PromptSection::new("tools", SectionPriority::Tools, content));
        self
    }

    /// Add structured output contract.
    pub fn with_output_contract(mut self, schema: &serde_json::Value) -> Self {
        let content = format!(
            "## Output Contract\nYou MUST respond with valid JSON matching this schema:\n```json\n{}\n```\n\nRespond ONLY with the JSON object, no additional text.",
            serde_json::to_string_pretty(schema).unwrap_or_default()
        );

        self.sections.push(PromptSection::new("output_contract", SectionPriority::Output, content));
        self
    }

    /// Add a custom section.
    pub fn with_section(mut self, name: impl Into<String>, priority: SectionPriority, content: impl Into<String>) -> Self {
        self.sections.push(PromptSection::new(name, priority, content));
        self
    }

    /// Build the final prompt string with sections in priority order.
    pub fn build(mut self) -> String {
        self.sections.sort_by_key(|s| s.priority);

        self.sections
            .iter()
            .map(|s| s.content.as_str())
            .collect::<Vec<_>>()
            .join("\n\n")
    }

    /// Build and return both system and user prompts.
    pub fn build_with_user(self, user_prompt: &str) -> (String, String) {
        (self.build(), user_prompt.to_string())
    }
}

impl Default for PromptBuilder {
    fn default() -> Self {
        Self::new()
    }
}

const CORE_ROLE_PROMPT: &str = r#"You are Hagrid, a data enrichment agent that helps users fill and transform spreadsheet-like grids.

Your capabilities:
- Parse user prompts to understand their data transformation intent
- Plan multi-step operations across grid columns
- Generate values for cells using available context
- Validate outputs match expected schemas

You operate on one grid at a time and always respect column types and dependencies."#;

/// Build a cell generation prompt with row context.
pub fn build_cell_prompt(
    base_prompt: &str,
    column_name: &str,
    column_type: &str,
    row_context: &[(String, String)],
    rag_snippet: Option<&str>,
) -> String {
    let mut sections = vec![base_prompt.to_string()];

    if !row_context.is_empty() {
        let context_lines: Vec<String> = row_context
            .iter()
            .map(|(name, value)| format!("{}: {}", name, value))
            .collect();
        sections.push(format!("Row context:\n{}", context_lines.join("\n")));
    }

    if let Some(snippet) = rag_snippet {
        if !snippet.is_empty() {
            sections.push(format!("Retrieved context:\n{}", snippet));
        }
    }

    sections.push(format!(
        "Generate a value for the '{}' column (type: {}). Respond with ONLY the value.",
        column_name, column_type
    ));

    sections.join("\n\n")
}

/// Build a planning prompt for analyzing user intent.
pub fn build_planning_prompt(
    user_prompt: &str,
    column_names: &[String],
    grid_description: Option<&str>,
) -> String {
    let mut builder = PromptBuilder::new().with_core_role();

    if !column_names.is_empty() {
        let cols_with_types: Vec<(String, String)> = column_names
            .iter()
            .map(|n| (n.clone(), "string".to_string()))
            .collect();
        builder = builder.with_grid_schema(&cols_with_types);
    }

    if let Some(desc) = grid_description {
        builder = builder.with_section("description", SectionPriority::Schema, desc);
    }

    let task = format!(
        "## Task\nAnalyze the following user request and determine the appropriate grid operations:\n\n\"{}\"",
        user_prompt
    );
    builder = builder.with_section("task", SectionPriority::Output, task);

    builder.build()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prompt_builder_orders_by_priority() {
        let prompt = PromptBuilder::new()
            .with_section("output", SectionPriority::Output, "Output section")
            .with_section("core", SectionPriority::Core, "Core section")
            .with_section("context", SectionPriority::Context, "Context section")
            .build();

        let core_pos = prompt.find("Core section").unwrap();
        let context_pos = prompt.find("Context section").unwrap();
        let output_pos = prompt.find("Output section").unwrap();

        assert!(core_pos < context_pos);
        assert!(context_pos < output_pos);
    }

    #[test]
    fn prompt_builder_with_core_role() {
        let prompt = PromptBuilder::new().with_core_role().build();
        assert!(prompt.contains("Hagrid"));
        assert!(prompt.contains("data enrichment"));
    }

    #[test]
    fn prompt_builder_with_grid_schema() {
        let cols = vec![
            ("Name".to_string(), "string".to_string()),
            ("Age".to_string(), "number".to_string()),
        ];
        let prompt = PromptBuilder::new().with_grid_schema(&cols).build();
        assert!(prompt.contains("Name: string"));
        assert!(prompt.contains("Age: number"));
    }

    #[test]
    fn prompt_builder_skips_empty_context() {
        let prompt = PromptBuilder::new()
            .with_core_role()
            .with_context("")
            .build();

        assert!(!prompt.contains("Retrieved Context"));
    }

    #[test]
    fn build_cell_prompt_includes_context() {
        let prompt = build_cell_prompt(
            "Summarize the description",
            "Summary",
            "string",
            &[("Description".to_string(), "A long text".to_string())],
            Some("Additional context here"),
        );

        assert!(prompt.contains("Description: A long text"));
        assert!(prompt.contains("Additional context here"));
        assert!(prompt.contains("'Summary' column"));
    }

    #[test]
    fn build_planning_prompt_includes_columns() {
        let prompt = build_planning_prompt(
            "Generate summaries",
            &["Title".to_string(), "Content".to_string()],
            None,
        );

        assert!(prompt.contains("Title"));
        assert!(prompt.contains("Content"));
        assert!(prompt.contains("Generate summaries"));
    }
}
