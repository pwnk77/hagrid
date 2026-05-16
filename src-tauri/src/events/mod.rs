//! Event types for streaming and batch updates.
//!
//! Provides batched event emission for reduced IPC pressure during execution.

pub mod batch;

pub use batch::{BatchedEventEmitter, CellUpdate};
