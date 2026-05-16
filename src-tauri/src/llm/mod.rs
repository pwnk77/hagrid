//! LLM routing: OpenRouter + Ollama OpenAI-compatible API.
//!
//! Provides provider-neutral LLM client with explicit call modes:
//! - `chat`: Basic chat completion
//! - `chat_with_tools`: Chat with tool definitions
//! - `chat_structured`: Chat with structured JSON output

mod client;
pub mod ollama_chat;
mod openrouter;
mod router;

pub use router::LlmRouter;
