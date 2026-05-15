//! Structured output handling for cell generation.
//!
//! Provides schema building, validation, and coercion for model-generated
//! cell outputs to ensure clean, typed values in the grid.

pub mod schema;
pub mod validate;
pub mod coerce;

pub use schema::{CellOutputSchema, StructuredCellOutput, build_cell_schema};
pub use validate::{ValidationResult, ValidationStatus, validate_structured_output};
pub use coerce::{coerce_to_column_type, CoercionResult};
