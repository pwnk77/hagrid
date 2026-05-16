//! Agent harness: trait-based tools with schema-derived contracts and a typed registry.
//!
//! This module provides the core abstractions for Hagrid's single-agent runtime:
//! - `Tool` trait for typed tool implementations
//! - `ToolDefinition` with JSON Schema input/output contracts
//! - `ToolRegistry` for scoped tool lookup
//! - `ToolContext` with run state and DB access
//! - `ToolExecution` for tracking tool call lifecycle
//!
//! Note: This is infrastructure code that will be fully integrated when
//! the harness-based execution path is expanded.

#![allow(dead_code)]

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Instant;

use async_trait::async_trait;
use libsql::Connection;
use schemars::{schema_for, JsonSchema};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use thiserror::Error;
use tokio::sync::Mutex;

use crate::agent::types::AgentToolKind;

/// Errors that can occur during tool execution.
#[derive(Debug, Error)]
pub enum ToolError {
    #[error("Invalid input: {0}")]
    InvalidInput(String),

    #[error("Execution failed: {0}")]
    ExecutionFailed(String),

    #[error("Timeout after {0}ms")]
    Timeout(u64),

    #[error("Validation failed: {0}")]
    ValidationFailed(String),

    #[error("Database error: {0}")]
    Database(String),

    #[error("LLM error: {0}")]
    Llm(String),

    #[error("Retry exhausted after {attempts} attempts: {message}")]
    RetryExhausted { attempts: u32, message: String },
}

impl From<crate::error::AppError> for ToolError {
    fn from(err: crate::error::AppError) -> Self {
        ToolError::Database(err.to_string())
    }
}

/// Definition of a tool including its JSON Schema contracts.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolDefinition {
    pub name: String,
    pub description: String,
    pub kind: AgentToolKind,
    pub input_schema: serde_json::Value,
    pub output_schema: serde_json::Value,
}

impl ToolDefinition {
    /// Create a new tool definition with schemas derived from types.
    pub fn new<I: JsonSchema, O: JsonSchema>(
        name: impl Into<String>,
        description: impl Into<String>,
        kind: AgentToolKind,
    ) -> Self {
        Self {
            name: name.into(),
            description: description.into(),
            kind,
            input_schema: serde_json::to_value(schema_for!(I)).unwrap_or_default(),
            output_schema: serde_json::to_value(schema_for!(O)).unwrap_or_default(),
        }
    }

    /// Create from raw JSON schemas.
    pub fn from_schemas(
        name: impl Into<String>,
        description: impl Into<String>,
        kind: AgentToolKind,
        input_schema: serde_json::Value,
        output_schema: serde_json::Value,
    ) -> Self {
        Self {
            name: name.into(),
            description: description.into(),
            kind,
            input_schema,
            output_schema,
        }
    }
}

/// Output from a tool execution with optional summary for context compression.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolOutput {
    pub data: serde_json::Value,
    pub summary: Option<String>,
}

impl ToolOutput {
    pub fn new(data: serde_json::Value) -> Self {
        Self { data, summary: None }
    }

    pub fn with_summary(data: serde_json::Value, summary: impl Into<String>) -> Self {
        Self {
            data,
            summary: Some(summary.into()),
        }
    }

    /// Create from a typed value.
    pub fn from_value<T: Serialize>(value: &T) -> Result<Self, ToolError> {
        Ok(Self {
            data: serde_json::to_value(value)
                .map_err(|e| ToolError::ExecutionFailed(e.to_string()))?,
            summary: None,
        })
    }

    pub fn from_value_with_summary<T: Serialize>(
        value: &T,
        summary: impl Into<String>,
    ) -> Result<Self, ToolError> {
        Ok(Self {
            data: serde_json::to_value(value)
                .map_err(|e| ToolError::ExecutionFailed(e.to_string()))?,
            summary: Some(summary.into()),
        })
    }
}

/// Context provided to tools during execution.
#[derive(Clone)]
pub struct ToolContext {
    pub run_id: String,
    pub grid_id: String,
    pub db: Arc<Mutex<Connection>>,
    pub model: String,
    pub provider: String,
    pub temperature: f32,
    pub max_retries: u32,
}

impl ToolContext {
    pub fn new(
        run_id: impl Into<String>,
        grid_id: impl Into<String>,
        db: Arc<Mutex<Connection>>,
        model: impl Into<String>,
        provider: impl Into<String>,
        temperature: f32,
        max_retries: u32,
    ) -> Self {
        Self {
            run_id: run_id.into(),
            grid_id: grid_id.into(),
            db,
            model: model.into(),
            provider: provider.into(),
            temperature,
            max_retries,
        }
    }
}

/// Core trait for agent tools with typed input/output and schema metadata.
#[async_trait]
pub trait Tool: Send + Sync {
    /// Get the tool definition including name, description, and schemas.
    fn definition(&self) -> ToolDefinition;

    /// Execute the tool with JSON input and context.
    async fn execute(
        &self,
        ctx: &ToolContext,
        input: serde_json::Value,
    ) -> Result<ToolOutput, ToolError>;
}

/// Wrapper for typed tool implementations.
pub struct TypedTool<I, O, F>
where
    I: DeserializeOwned + Send + Sync + 'static,
    O: Serialize + Send + Sync + 'static,
    F: Fn(&ToolContext, I) -> futures_util::future::BoxFuture<'static, Result<O, ToolError>>
        + Send
        + Sync
        + 'static,
{
    definition: ToolDefinition,
    handler: F,
    _phantom: std::marker::PhantomData<(I, O)>,
}

impl<I, O, F> TypedTool<I, O, F>
where
    I: DeserializeOwned + JsonSchema + Send + Sync + 'static,
    O: Serialize + JsonSchema + Send + Sync + 'static,
    F: Fn(&ToolContext, I) -> futures_util::future::BoxFuture<'static, Result<O, ToolError>>
        + Send
        + Sync
        + 'static,
{
    pub fn new(
        name: impl Into<String>,
        description: impl Into<String>,
        kind: AgentToolKind,
        handler: F,
    ) -> Self {
        Self {
            definition: ToolDefinition::new::<I, O>(name, description, kind),
            handler,
            _phantom: std::marker::PhantomData,
        }
    }
}

#[async_trait]
impl<I, O, F> Tool for TypedTool<I, O, F>
where
    I: DeserializeOwned + Send + Sync + 'static,
    O: Serialize + Send + Sync + 'static,
    F: Fn(&ToolContext, I) -> futures_util::future::BoxFuture<'static, Result<O, ToolError>>
        + Send
        + Sync
        + 'static,
{
    fn definition(&self) -> ToolDefinition {
        self.definition.clone()
    }

    async fn execute(
        &self,
        ctx: &ToolContext,
        input: serde_json::Value,
    ) -> Result<ToolOutput, ToolError> {
        let typed_input: I = serde_json::from_value(input)
            .map_err(|e| ToolError::InvalidInput(e.to_string()))?;
        let result = (self.handler)(ctx, typed_input).await?;
        ToolOutput::from_value(&result)
    }
}

/// Registry for scoped tool lookup by name or kind.
pub struct ToolRegistry {
    tools: HashMap<String, Arc<dyn Tool>>,
    by_kind: HashMap<AgentToolKind, Vec<String>>,
}

impl ToolRegistry {
    pub fn new() -> Self {
        Self {
            tools: HashMap::new(),
            by_kind: HashMap::new(),
        }
    }

    /// Register a tool. Returns error if name is already registered.
    pub fn register(&mut self, tool: Arc<dyn Tool>) -> Result<(), ToolError> {
        let def = tool.definition();
        if self.tools.contains_key(&def.name) {
            return Err(ToolError::InvalidInput(format!(
                "Tool '{}' is already registered",
                def.name
            )));
        }
        self.by_kind
            .entry(def.kind)
            .or_default()
            .push(def.name.clone());
        self.tools.insert(def.name, tool);
        Ok(())
    }

    /// Get a tool by name.
    pub fn get(&self, name: &str) -> Option<Arc<dyn Tool>> {
        self.tools.get(name).cloned()
    }

    /// List all tool definitions.
    pub fn list_definitions(&self) -> Vec<ToolDefinition> {
        self.tools.values().map(|t| t.definition()).collect()
    }

    /// List tool definitions by kind.
    pub fn list_by_kind(&self, kind: AgentToolKind) -> Vec<ToolDefinition> {
        self.by_kind
            .get(&kind)
            .map(|names| {
                names
                    .iter()
                    .filter_map(|n| self.tools.get(n))
                    .map(|t| t.definition())
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Get all tool names.
    pub fn tool_names(&self) -> Vec<String> {
        self.tools.keys().cloned().collect()
    }

    /// Check if a tool is registered.
    pub fn contains(&self, name: &str) -> bool {
        self.tools.contains_key(name)
    }
}

impl Default for ToolRegistry {
    fn default() -> Self {
        Self::new()
    }
}

/// Tracks the execution lifecycle of a tool call.
#[derive(Debug, Clone)]
pub struct ToolExecution {
    pub tool_call_id: String,
    pub tool_name: String,
    pub tool_kind: AgentToolKind,
    pub started_at: Instant,
    pub retry_count: u32,
}

impl ToolExecution {
    pub fn new(tool_call_id: String, tool_name: String, tool_kind: AgentToolKind) -> Self {
        Self {
            tool_call_id,
            tool_name,
            tool_kind,
            started_at: Instant::now(),
            retry_count: 0,
        }
    }

    pub fn elapsed_ms(&self) -> i64 {
        self.started_at.elapsed().as_millis() as i64
    }

    pub fn increment_retry(&mut self) {
        self.retry_count += 1;
    }
}

/// Helper to derive JSON Schema from a type and return as Value.
pub fn derive_schema<T: JsonSchema>() -> serde_json::Value {
    serde_json::to_value(schema_for!(T)).unwrap_or_default()
}

/// Truncate a string for summary purposes.
pub fn summarize_string(s: &str, max_len: usize) -> String {
    if s.len() <= max_len {
        s.to_string()
    } else {
        format!("{}...", &s[..max_len.saturating_sub(3)])
    }
}

/// Build a short summary from a JSON value for context compression.
pub fn summarize_json(value: &serde_json::Value, max_len: usize) -> String {
    match value {
        serde_json::Value::String(s) => summarize_string(s, max_len),
        serde_json::Value::Array(arr) => {
            format!("[{} items]", arr.len())
        }
        serde_json::Value::Object(obj) => {
            let keys: Vec<&str> = obj.keys().map(|s| s.as_str()).take(3).collect();
            if keys.len() < obj.len() {
                format!("{{{},...}}", keys.join(", "))
            } else {
                format!("{{{}}}", keys.join(", "))
            }
        }
        _ => {
            let s = value.to_string();
            summarize_string(&s, max_len)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
    struct TestInput {
        message: String,
    }

    #[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
    struct TestOutput {
        result: String,
    }

    struct MockTool {
        def: ToolDefinition,
    }

    #[async_trait]
    impl Tool for MockTool {
        fn definition(&self) -> ToolDefinition {
            self.def.clone()
        }

        async fn execute(
            &self,
            _ctx: &ToolContext,
            input: serde_json::Value,
        ) -> Result<ToolOutput, ToolError> {
            Ok(ToolOutput::new(input))
        }
    }

    #[test]
    fn tool_definition_derives_schema() {
        let def = ToolDefinition::new::<TestInput, TestOutput>(
            "test_tool",
            "A test tool",
            AgentToolKind::Planning,
        );
        assert_eq!(def.name, "test_tool");
        assert!(def.input_schema.is_object());
        assert!(def.output_schema.is_object());
    }

    #[test]
    fn registry_prevents_duplicate_tools() {
        let mut registry = ToolRegistry::new();
        let tool1 = Arc::new(MockTool {
            def: ToolDefinition::new::<TestInput, TestOutput>(
                "duplicate",
                "Tool 1",
                AgentToolKind::Planning,
            ),
        });
        let tool2 = Arc::new(MockTool {
            def: ToolDefinition::new::<TestInput, TestOutput>(
                "duplicate",
                "Tool 2",
                AgentToolKind::Planning,
            ),
        });

        assert!(registry.register(tool1).is_ok());
        assert!(registry.register(tool2).is_err());
    }

    #[test]
    fn registry_lists_by_kind() {
        let mut registry = ToolRegistry::new();
        registry
            .register(Arc::new(MockTool {
                def: ToolDefinition::new::<TestInput, TestOutput>(
                    "plan1",
                    "Planning tool",
                    AgentToolKind::Planning,
                ),
            }))
            .unwrap();
        registry
            .register(Arc::new(MockTool {
                def: ToolDefinition::new::<TestInput, TestOutput>(
                    "retrieve1",
                    "Retrieval tool",
                    AgentToolKind::Retrieval,
                ),
            }))
            .unwrap();

        let planning = registry.list_by_kind(AgentToolKind::Planning);
        assert_eq!(planning.len(), 1);
        assert_eq!(planning[0].name, "plan1");

        let retrieval = registry.list_by_kind(AgentToolKind::Retrieval);
        assert_eq!(retrieval.len(), 1);
        assert_eq!(retrieval[0].name, "retrieve1");
    }

    #[test]
    fn summarize_json_handles_arrays() {
        let arr = serde_json::json!([1, 2, 3, 4, 5]);
        assert_eq!(summarize_json(&arr, 100), "[5 items]");
    }

    #[test]
    fn summarize_json_handles_objects() {
        let obj = serde_json::json!({"a": 1, "b": 2});
        let summary = summarize_json(&obj, 100);
        assert!(summary.contains("a"));
        assert!(summary.contains("b"));
    }

    #[test]
    fn tool_output_with_summary() {
        let output = ToolOutput::with_summary(serde_json::json!({"result": "ok"}), "Operation succeeded");
        assert_eq!(output.summary, Some("Operation succeeded".to_string()));
    }
}
