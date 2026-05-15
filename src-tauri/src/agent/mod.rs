//! HagridAgent: single-agent tool runtime for grid operations.
//!
//! This module replaces the previous three-agent architecture with one agent
//! that uses typed tools for planning, retrieval, and cell operations.

pub mod types;
pub mod hagrid_agent;
pub mod tools;

pub use hagrid_agent::HagridAgent;
pub use types::*;
