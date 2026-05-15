//! LLM routing: OpenRouter + Ollama OpenAI-compatible API.

mod ollama_chat;
mod openrouter;
mod router;

pub use router::LlmRouter;
