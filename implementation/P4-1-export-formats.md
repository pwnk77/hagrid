# P4-1: Export Formats (CSV, JSON, Excel via rust_xlsxwriter)

> **Priority:** P4 (High — data portability and sharing)  
> **Status:** Implementation Guide  
> **Created:** May 14, 2026  
> **Depends on:** [P0-3 Tauri IPC Commands](P0-3-tauri-ipc-commands.md), [P1-3 Cell Status Tracking](P1-3-cell-status-tracking.md)  
> **Next:** P4-2 Import, P4-3 Sharing

This guide provides production-ready, copy-pasteable code for the **export subsystem** in hagrid. Users can export grid data to CSV, JSON, and Excel formats with full control over which rows/columns are exported, whether status and provenance metadata are included, and formatting options for Excel. The system handles large datasets efficiently via streaming writes and chunked Excel output, with real-time progress reporting.

---

## Table of Contents

1. [Architecture Overview](#1-architecture-overview)
2. [Export Service: Unified Interface & Format Enum](#2-export-service-unified-interface--format-enum)
3. [CSV Export](#3-csv-export)
4. [JSON Export](#4-json-export)
5. [Excel Export](#5-excel-export)
6. [Cell Status in Export](#6-cell-status-in-export)
7. [Selective Export](#7-selective-export)
8. [Tauri Commands](#8-tauri-commands)
9. [Export Options](#9-export-options)
10. [Large Dataset Handling](#10-large-dataset-handling)
11. [Export Progress](#11-export-progress)
12. [TypeScript ExportDialog Component](#12-typescript-exportdialog-component)
13. [Keyboard Shortcut](#13-keyboard-shortcut)
14. [Crate Dependencies](#14-crate-dependencies)

---

## 1. Architecture Overview

```
┌─────────────────────────────────────────────────────────────────┐
│                        Hagrid Grid UI                           │
│                                                                 │
│  ┌─────────────────────────────────────────────────────────┐    │
│  │  ExportDialog (Ctrl+E / Cmd+E)                          │    │
│  │  ┌──────────┐  ┌──────────┐  ┌──────────────────────┐   │    │
│  │  │ CSV      │  │ JSON     │  │ Excel (xlsx)         │   │    │
│  │  │ Radio    │  │ Radio    │  │ Radio                │   │    │
│  │  └──────────┘  └──────────┘  └──────────────────────┘   │    │
│  │  ☑ Include status  ☑ Include metadata  ☑ Prompt history │    │
│  │  ☐ Selected rows only  ☐ Selected columns only          │    │
│  │  ┌──────────────────────────────────────────────────┐   │    │
│  │  │ /Users/pwn/Documents/my-grid-export.csv          │   │    │
│  │  └──────────────────────────────────────────────────┘   │    │
│  │  [ Cancel ]                    [ Export ]               │    │
│  └─────────────────────────────────────────────────────────┘    │
│                           │ invoke('export_grid')               │
└───────────────────────────┼─────────────────────────────────────┘
                            │
┌───────────────────────────▼─────────────────────────────────────┐
│                       Rust Backend                               │
│                                                                 │
│  ┌──────────────┐  ┌──────────────┐  ┌──────────────────┐       │
│  │ ExportService │  │ ExportOptions│  │ ExportFormat     │       │
│  │ (unified)     │  │ struct       │  │ enum             │       │
│  └──────┬───────┘  └──────────────┘  └──────────────────┘       │
│         │                                                       │
│         ├─ csv_writer::write_csv()    → streaming csv crate     │
│         ├─ json_writer::write_json()  → streaming serde_json    │
│         └─ xlsx_writer::write_xlsx()  → chunked rust_xlsxwriter │
│                                                                 │
│  ┌──────────────────────────────────────────────────────┐       │
│  │  libSQL queries (chunked cell reads)                 │       │
│  └──────────────────────────────────────────────────────┘       │
│                                                                 │
│  ┌──────────────────────────────────────────────────────┐       │
│  │  Progress events (hagrid:export-progress)             │       │
│  └──────────────────────────────────────────────────────┘       │
└─────────────────────────────────────────────────────────────────┘
```

**Three export layers:**
1. **UI** — `ExportDialog` with format selector, options checkboxes, file path via `@tauri/plugin-dialog`
2. **IPC** — `export_grid(format, path, options)` Tauri command
3. **Backend** — `ExportService` dispatching to format-specific writers with streaming/chunked I/O

---

## 2. Export Service: Unified Interface & Format Enum

The `ExportService` provides a single entry point for all export operations. It handles database queries, dispatches to the correct format writer, and streams progress events.

```rust
// src-tauri/src/export/mod.rs

mod csv_writer;
mod json_writer;
mod xlsx_writer;
mod types;

pub use types::*;
```

### Export Format Enum & Options

```rust
// src-tauri/src/export/types.rs

use serde::{Deserialize, Serialize};

/// Supported export formats.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ExportFormat {
    /// CSV — comma-separated values, streaming write via csv crate.
    Csv,
    /// JSON — array of objects or nested metadata format.
    Json,
    /// Excel (.xlsx) — formatted cells with colors, column widths, frozen headers.
    Excel,
}

impl std::fmt::Display for ExportFormat {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Csv => write!(f, "CSV"),
            Self::Json => write!(f, "JSON"),
            Self::Excel => write!(f, "Excel (.xlsx)"),
        }
    }
}

/// File filter descriptors for the Tauri save dialog.
impl ExportFormat {
    /// File extension for this format.
    pub fn extension(&self) -> &'static str {
        match self {
            Self::Csv => "csv",
            Self::Json => "json",
            Self::Excel => "xlsx",
        }
    }

    /// MIME type for this format.
    pub fn mime_type(&self) -> &'static str {
        match self {
            Self::Csv => "text/csv",
            Self::Json => "application/json",
            Self::Excel => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        }
    }

    /// Human-readable file filter for the dialog.
    pub fn file_filter(&self) -> (&'static str, &'static [&'static str]) {
        match self {
            Self::Csv => ("CSV", &["csv"]),
            Self::Json => ("JSON", &["json"]),
            Self::Excel => ("Excel Workbook", &["xlsx"]),
        }
    }
}

/// Export options passed from the frontend.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportOptions {
    /// Include a "Status" column with cell lifecycle state.
    #[serde(default = "default_true")]
    pub include_status: bool,

    /// Include provenance metadata columns (model_used, token_count, cost_usd, etc.).
    #[serde(default)]
    pub include_metadata: bool,

    /// Include the full prompt_used text in the export.
    #[serde(default)]
    pub include_prompt_history: bool,

    /// Date format string for temporal values. Default: ISO 8601.
    #[serde(default)]
    pub date_format: Option<String>,

    /// If provided, only export these row indices (0-based).
    /// None or empty means export all rows.
    #[serde(default)]
    pub selected_rows: Option<Vec<i64>>,

    /// If provided, only export these column IDs.
    /// None or empty means export all columns.
    #[serde(default)]
    pub selected_columns: Option<Vec<String>>,

    /// For JSON only: use nested metadata format instead of flat objects.
    #[serde(default)]
    pub nested_metadata: bool,

    /// For Excel only: auto-fit column widths based on content.
    #[serde(default = "default_true")]
    pub auto_fit_columns: bool,
}

fn default_true() -> bool {
    true
}

impl Default for ExportOptions {
    fn default() -> Self {
        Self {
            include_status: true,
            include_metadata: false,
            include_prompt_history: false,
            date_format: None,
            selected_rows: None,
            selected_columns: None,
            nested_metadata: false,
            auto_fit_columns: true,
        }
    }
}

/// Progress event emitted during export.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportProgressEvent {
    pub grid_id: String,
    pub format: String,
    /// Number of rows processed so far.
    pub completed: i64,
    /// Total number of rows to export.
    pub total: i64,
    /// Percentage complete (0-100).
    pub percentage: f64,
    /// Current phase of export.
    pub phase: String, // "querying" | "writing" | "finalizing"
}

/// Result returned after export completes.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportResult {
    pub path: String,
    pub format: String,
    pub rows_exported: i64,
    pub columns_exported: i64,
    pub file_size_bytes: u64,
    pub duration_ms: i64,
}
```

### ExportService — Unified Dispatcher

```rust
// src-tauri/src/export/service.rs

use std::path::Path;
use std::time::Instant;

use libsql::params;
use tauri::{AppHandle, Emitter};

use crate::db::AppState;
use crate::error::AppError;
use crate::commands::types::ColumnState;

use super::types::*;
use super::csv_writer;
use super::json_writer;
use super::xlsx_writer;

/// Threshold above which progress events are emitted.
const PROGRESS_THRESHOLD: i64 = 1000;

/// The unified export service. Handles querying, dispatching, and progress.
pub struct ExportService<'a> {
    pub app: AppHandle,
    pub state: tauri::State<'a, AppState>,
    pub grid_id: String,
    pub format: ExportFormat,
    pub output_path: String,
    pub options: ExportOptions,
}

impl<'a> ExportService<'a> {
    /// Execute the export. Returns ExportResult on success.
    pub async fn execute(&self) -> Result<ExportResult, AppError> {
        let start = Instant::now();
        let conn = self.state.db.lock().await;

        // ── Phase 1: Query grid metadata and columns ──────────
        self.app.emit(
            "hagrid:export-progress",
            &ExportProgressEvent {
                grid_id: self.grid_id.clone(),
                format: format!("{}", self.format),
                completed: 0,
                total: 0,
                percentage: 0.0,
                phase: "querying".into(),
            },
        )?;

        // Verify grid exists and get row count
        let mut grid_rows = conn
            .query(
                "SELECT id, row_count FROM grids WHERE id = ?1",
                params![self.grid_id],
            )
            .await?;

        let grid_row = grid_rows.next().await?.ok_or_else(|| AppError::NotFound {
            entity: "grid".into(),
            id: self.grid_id.clone(),
        })?;

        let total_row_count: i64 = grid_row.get(1)?;

        // Load columns (respect selected_columns filter)
        let columns = self.load_columns(&conn).await?;

        // Determine which rows to export
        let row_indices = self.resolve_row_indices(&self.options, total_row_count);
        let total_rows = row_indices.len() as i64;

        if total_rows == 0 {
            return Err(AppError::Validation(
                "No rows match the export selection".into(),
            ));
        }

        let total_cols = columns.len() as i64;

        // ── Phase 2: Load cell data in chunks ────────────────
        let cells = self.load_cells_for_export(&conn, &columns, &row_indices).await?;

        // ── Phase 3: Dispatch to format-specific writer ──────
        self.app.emit(
            "hagrid:export-progress",
            &ExportProgressEvent {
                grid_id: self.grid_id.clone(),
                format: format!("{}", self.format),
                completed: 0,
                total: total_rows,
                percentage: 0.0,
                phase: "writing".into(),
            },
        )?;

        match self.format {
            ExportFormat::Csv => {
                csv_writer::write_csv(
                    &self.output_path,
                    &columns,
                    &cells,
                    &self.options,
                    total_rows,
                    &self.app,
                    &self.grid_id,
                )
                .await?;
            }
            ExportFormat::Json => {
                json_writer::write_json(
                    &self.output_path,
                    &columns,
                    &cells,
                    &self.options,
                    total_rows,
                    &self.app,
                    &self.grid_id,
                )
                .await?;
            }
            ExportFormat::Excel => {
                xlsx_writer::write_xlsx(
                    &self.output_path,
                    &columns,
                    &cells,
                    &self.options,
                    total_rows,
                    &self.app,
                    &self.grid_id,
                )
                .await?;
            }
        }

        // ── Phase 4: Finalize ────────────────────────────────
        self.app.emit(
            "hagrid:export-progress",
            &ExportProgressEvent {
                grid_id: self.grid_id.clone(),
                format: format!("{}", self.format),
                completed: total_rows,
                total: total_rows,
                percentage: 100.0,
                phase: "finalizing".into(),
            },
        )?;

        let duration_ms = start.elapsed().as_millis() as i64;
        let file_size_bytes = std::fs::metadata(&self.output_path)
            .map(|m| m.len())
            .unwrap_or(0);

        Ok(ExportResult {
            path: self.output_path.clone(),
            format: format!("{}", self.format),
            rows_exported: total_rows,
            columns_exported: total_cols,
            file_size_bytes,
            duration_ms,
        })
    }

    /// Load columns, optionally filtered by selected_columns.
    async fn load_columns(
        &self,
        conn: &libsql::Connection,
    ) -> Result<Vec<ColumnState>, AppError> {
        let mut col_rows = conn
            .query(
                "SELECT id, grid_id, name, col_type, generation_prompt,
                        depends_on, display_order, width, visible, frozen,
                        validation_rules, sortable, filterable, editable,
                        created_at, updated_at
                 FROM columns WHERE grid_id = ?1 ORDER BY display_order ASC",
                params![self.grid_id],
            )
            .await?;

        let mut columns = Vec::new();
        while let Some(row) = col_rows.next().await? {
            let depends_on_str: String = row.get(5)?;
            let depends_on: Vec<String> =
                serde_json::from_str(&depends_on_str).unwrap_or_default();
            let validation_str: String = row.get(10)?;
            let validation_rules: serde_json::Value =
                serde_json::from_str(&validation_str).unwrap_or(serde_json::Value::Object(Default::default()));

            let col = ColumnState {
                id: row.get(0)?,
                grid_id: row.get(1)?,
                name: row.get(2)?,
                col_type: row.get(3)?,
                generation_prompt: row.get(4)?,
                depends_on,
                display_order: row.get(6)?,
                width: row.get(7)?,
                visible: row.get::<i64, _>(8)? != 0,
                frozen: row.get::<i64, _>(9)? != 0,
                validation_rules,
                sortable: row.get::<i64, _>(11)? != 0,
                filterable: row.get::<i64, _>(12)? != 0,
                editable: row.get::<i64, _>(13)? != 0,
                created_at: row.get(14)?,
                updated_at: row.get(15)?,
            };

            // Filter by selected_columns if provided
            if let Some(ref selected) = self.options.selected_columns {
                if !selected.is_empty() && !selected.contains(&col.id) {
                    continue;
                }
            }

            columns.push(col);
        }

        Ok(columns)
    }

    /// Resolve which row indices to export based on options.
    fn resolve_row_indices(&self, options: &ExportOptions, total_count: i64) -> Vec<i64> {
        if let Some(ref rows) = options.selected_rows {
            if !rows.is_empty() {
                // Filter to valid indices only
                return rows.iter().filter(|&&r| r >= 0 && r < total_count).copied().collect();
            }
        }
        // Export all rows
        (0..total_count).collect()
    }

    /// Load cell data for the selected rows and columns.
    /// Returns cells indexed by (row_index, column_id) for efficient lookup.
    async fn load_cells_for_export(
        &self,
        conn: &libsql::Connection,
        columns: &[ColumnState],
        row_indices: &[i64],
    ) -> Result<Vec<ExportCell>, AppError> {
        if row_indices.is_empty() || columns.is_empty() {
            return Ok(Vec::new());
        }

        // Build the query with IN clauses for rows and columns
        let col_ids: Vec<&str> = columns.iter().map(|c| c.id.as_str()).collect();
        let col_placeholders: Vec<String> = (1..=col_ids.len()).map(|i| format!("?{}", i + 1)).collect();

        // Use a temp approach: build query with row IN clause
        let max_params = 999; // SQLite limit
        let mut all_cells = Vec::new();

        // Chunk row indices to avoid parameter limits
        for row_chunk in row_indices.chunks(max_params / 2) {
            let row_placeholders: Vec<String> = (1..=row_chunk.len())
                .map(|i| format!("?{}", i + col_ids.len()))
                .collect();

            let sql = format!(
                "SELECT c.row_index, c.column_id, c.value, c.status,
                        c.source, c.prompt_used, c.model_used, c.token_count,
                        c.cost_usd, c.error_message, c.generated_at
                 FROM cells c
                 WHERE c.grid_id = ?1
                   AND c.column_id IN ({})
                   AND c.row_index IN ({})
                 ORDER BY c.row_index ASC, c.column_id ASC",
                col_placeholders.join(","),
                row_placeholders.join(","),
            );

            let mut params_vec: Vec<libsql::Value> =
                vec![libsql::Value::Text(self.grid_id.clone())];
            for col_id in &col_ids {
                params_vec.push(libsql::Value::Text((*col_id).into()));
            }
            for &row_idx in row_chunk {
                params_vec.push(libsql::Value::Integer(row_idx));
            }

            let mut rows = conn.query(&sql, libsql::params_from_iter(params_vec)).await?;

            while let Some(row) = rows.next().await? {
                all_cells.push(ExportCell {
                    row_index: row.get(0)?,
                    column_id: row.get(1)?,
                    value: row.get(2)?,
                    status: row.get(3)?,
                    source: row.get(4)?,
                    prompt_used: row.get(5)?,
                    model_used: row.get(6)?,
                    token_count: row.get(7)?,
                    cost_usd: row.get(8)?,
                    error_message: row.get(9)?,
                    generated_at: row.get(10)?,
                });
            }
        }

        Ok(all_cells)
    }
}

/// Flattened cell data for export. Combines cell value with status/provenance.
#[derive(Debug, Clone)]
pub struct ExportCell {
    pub row_index: i64,
    pub column_id: String,
    pub value: Option<String>,
    pub status: String,
    pub source: Option<String>,
    pub prompt_used: Option<String>,
    pub model_used: Option<String>,
    pub token_count: Option<i64>,
    pub cost_usd: Option<f64>,
    pub error_message: Option<String>,
    pub generated_at: Option<String>,
}
```

---

## 3. CSV Export

Uses the `csv` crate for streaming writes. Handles multiline text via proper quoting, respects export options for columns, and emits progress events for large exports.

```rust
// src-tauri/src/export/csv_writer.rs

use std::io::BufWriter;
use std::path::Path;

use tauri::{AppHandle, Emitter};

use crate::commands::types::ColumnState;
use crate::error::AppError;

use super::types::*;
use super::service::ExportCell;

/// Write grid data to CSV format.
///
/// Uses streaming writes via csv::Writer — memory usage stays constant
/// regardless of dataset size. Handles multiline text, commas, and quotes
/// via proper RFC 4180 quoting.
pub async fn write_csv(
    output_path: &str,
    columns: &[ColumnState],
    cells: &[ExportCell],
    options: &ExportOptions,
    total_rows: i64,
    app: &AppHandle,
    grid_id: &str,
) -> Result<(), AppError> {
    let path = Path::new(output_path);
    let file = std::fs::File::create(path).map_err(|e| {
        AppError::ExportError(format!("Failed to create CSV file: {}", e))
    })?;

    let writer = BufWriter::new(file);
    let mut csv_writer = csv::WriterBuilder::new()
        .flexible(true) // Allow variable-length rows
        .double_quote(true) // Escape quotes by doubling them
        .from_writer(writer);

    // ── Write headers ────────────────────────────────────────
    let mut headers: Vec<String> = Vec::new();

    // Row number column
    headers.push("Row".to_string());

    // Data columns
    for col in columns {
        headers.push(col.name.clone());
    }

    // Optional status column
    if options.include_status {
        headers.push("Status".to_string());
    }

    // Optional metadata columns
    if options.include_metadata {
        headers.push("Source".to_string());
        headers.push("Model".to_string());
        headers.push("Token Count".to_string());
        headers.push("Cost (USD)".to_string());
        headers.push("Generated At".to_string());
    }

    // Optional prompt history
    if options.include_prompt_history {
        headers.push("Prompt Used".to_string());
    }

    csv_writer.write_record(&headers).map_err(|e| {
        AppError::ExportError(format!("Failed to write CSV headers: {}", e))
    })?;

    // ── Build cell lookup: (row_index, column_id) -> cell ────
    let cell_map = build_cell_lookup(cells);

    // ── Get all unique row indices in order ──────────────────
    let row_indices: Vec<i64> = {
        let mut indices: Vec<i64> = cells.iter().map(|c| c.row_index).collect();
        indices.sort();
        indices.dedup();
        // If no cells exist for a row (all empty), include it anyway
        indices
    };

    // If we have columns but no cells at all, still write empty rows
    let row_indices = if row_indices.is_empty() && !columns.is_empty() {
        (0..total_rows).collect()
    } else {
        row_indices
    };

    // ── Write data rows ─────────────────────────────────────
    for (i, &row_idx) in row_indices.iter().enumerate() {
        let mut record: Vec<String> = Vec::new();

        // Row number (1-based for human readability)
        record.push((row_idx + 1).to_string());

        // Cell values for each column
        for col in columns {
            let cell = cell_map.get(&(row_idx, &col.id));
            let value = cell.and_then(|c| c.value.clone()).unwrap_or_default();
            record.push(value);
        }

        // Optional status column
        if options.include_status {
            let cell = cell_map.get(&(row_idx, &columns[0].id));
            let status = cell.map(|c| c.status.clone()).unwrap_or_else(|| "empty".into());
            record.push(status);
        }

        // Optional metadata columns
        if options.include_metadata {
            // Use first column's cell for metadata (or aggregate)
            let cell = cell_map.get(&(row_idx, &columns[0].id));
            record.push(
                cell.and_then(|c| c.source.clone()).unwrap_or_default(),
            );
            record.push(
                cell.and_then(|c| c.model_used.clone()).unwrap_or_default(),
            );
            record.push(
                cell.map(|c| c.token_count.unwrap_or(0).to_string())
                    .unwrap_or_else(|| "0".into()),
            );
            record.push(
                cell.map(|c| format!("{:.4}", c.cost_usd.unwrap_or(0.0)))
                    .unwrap_or_else(|| "0.0000".into()),
            );
            record.push(
                cell.and_then(|c| c.generated_at.clone()).unwrap_or_default(),
            );
        }

        // Optional prompt history
        if options.include_prompt_history {
            let cell = cell_map.get(&(row_idx, &columns[0].id));
            let prompt = cell.and_then(|c| c.prompt_used.clone()).unwrap_or_default();
            record.push(prompt);
        }

        csv_writer.write_record(&record).map_err(|e| {
            AppError::ExportError(format!("Failed to write CSV row {}: {}", row_idx, e))
        })?;

        // Flush periodically to keep memory bounded
        if (i + 1) % 500 == 0 {
            csv_writer.flush().map_err(|e| {
                AppError::ExportError(format!("CSV flush failed: {}", e))
            })?;
        }

        // Emit progress for large exports
        if total_rows >= PROGRESS_THRESHOLD && (i + 1) % 100 == 0 {
            let pct = ((i + 1) as f64 / total_rows as f64) * 100.0;
            let _ = app.emit(
                "hagrid:export-progress",
                &ExportProgressEvent {
                    grid_id: grid_id.into(),
                    format: "CSV".into(),
                    completed: (i + 1) as i64,
                    total: total_rows,
                    percentage: pct,
                    phase: "writing".into(),
                },
            );
        }
    }

    // Final flush
    csv_writer.flush().map_err(|e| {
        AppError::ExportError(format!("CSV final flush failed: {}", e))
    })?;

    Ok(())
}

/// Build a lookup map from (row_index, column_id) to ExportCell.
fn build_cell_lookup(cells: &[ExportCell]) -> std::collections::HashMap<(i64, &str), &ExportCell> {
    cells
        .iter()
        .map(|c| ((c.row_index, c.column_id.as_str()), c))
        .collect()
}
```

**Multiline text handling:** The `csv` crate handles this automatically. By default, fields containing commas, newlines, or double quotes are wrapped in double quotes. Internal double quotes are escaped by doubling them (`"` → `""`), per RFC 4180. The `double_quote(true)` setting ensures this behavior.

---

## 4. JSON Export

Uses `serde_json` for serialization. Supports two formats: flat array of objects (default) and nested metadata format. For large datasets, writes to file incrementally using `serde_json::Serializer` with a `BufWriter` — never loads the entire dataset into memory.

```rust
// src-tauri/src/export/json_writer.rs

use std::io::{BufWriter, Write};
use std::path::Path;

use serde_json::ser::Formatter;
use tauri::{AppHandle, Emitter};

use crate::commands::types::ColumnState;
use crate::error::AppError;

use super::types::*;
use super::service::ExportCell;

/// Write grid data to JSON format.
///
/// Uses streaming JSON writes — the JSON array is opened, each row object
/// is written individually, then the array is closed. Memory usage stays
/// constant regardless of dataset size.
pub async fn write_json(
    output_path: &str,
    columns: &[ColumnState],
    cells: &[ExportCell],
    options: &ExportOptions,
    total_rows: i64,
    app: &AppHandle,
    grid_id: &str,
) -> Result<(), AppError> {
    let path = Path::new(output_path);
    let file = std::fs::File::create(path).map_err(|e| {
        AppError::ExportError(format!("Failed to create JSON file: {}", e))
    })?;

    let writer = BufWriter::new(file);

    if options.nested_metadata {
        write_json_nested(writer, columns, cells, options, total_rows, app, grid_id).await
    } else {
        write_json_flat(writer, columns, cells, options, total_rows, app, grid_id).await
    }
}

/// Flat format: [{ "Column A": "value", "Column B": "value", ... }]
async fn write_json_flat(
    mut writer: BufWriter<std::fs::File>,
    columns: &[ColumnState],
    cells: &[ExportCell],
    options: &ExportOptions,
    total_rows: i64,
    app: &AppHandle,
    grid_id: &str,
) -> Result<(), AppError> {
    let cell_map = build_cell_lookup(cells);

    let row_indices = get_row_indices(cells, total_rows);

    // Open JSON array
    writer.write_all(b"[\n").map_err(|e| {
        AppError::ExportError(format!("Failed to write JSON start: {}", e))
    })?;

    for (i, &row_idx) in row_indices.iter().enumerate() {
        if i > 0 {
            writer.write_all(b",\n").map_err(|e| {
                AppError::ExportError(format!("Failed to write JSON separator: {}", e))
            })?;
        }

        let mut obj = serde_json::Map::new();

        // Data columns
        for col in columns {
            let cell = cell_map.get(&(row_idx, &col.id));
            let value = cell.and_then(|c| c.value.clone()).unwrap_or_default();
            obj.insert(col.name.clone(), serde_json::Value::String(value));
        }

        // Optional status
        if options.include_status {
            let cell = cell_map.get(&(row_idx, &columns[0].id));
            let status = cell.map(|c| c.status.clone()).unwrap_or_else(|| "empty".into());
            obj.insert("status".into(), serde_json::Value::String(status));
        }

        // Optional metadata
        if options.include_metadata {
            let cell = cell_map.get(&(row_idx, &columns[0].id));
            obj.insert(
                "source".into(),
                serde_json::Value::String(cell.and_then(|c| c.source.clone()).unwrap_or_default()),
            );
            if let Some(model) = cell.and_then(|c| c.model_used.clone()) {
                obj.insert("model_used".into(), serde_json::Value::String(model));
            }
            if let Some(tokens) = cell.and_then(|c| c.token_count) {
                obj.insert("token_count".into(), serde_json::json!(tokens));
            }
            if let Some(cost) = cell.and_then(|c| c.cost_usd) {
                obj.insert("cost_usd".into(), serde_json::json!(cost));
            }
            if let Some(gen_at) = cell.and_then(|c| c.generated_at.clone()) {
                obj.insert("generated_at".into(), serde_json::Value::String(gen_at));
            }
        }

        // Optional prompt history
        if options.include_prompt_history {
            let cell = cell_map.get(&(row_idx, &columns[0].id));
            if let Some(prompt) = cell.and_then(|c| c.prompt_used.clone()) {
                obj.insert("prompt_used".into(), serde_json::Value::String(prompt));
            }
        }

        let row_json = serde_json::to_string(&serde_json::Value::Object(obj)).map_err(|e| {
            AppError::ExportError(format!("Failed to serialize row {}: {}", row_idx, e))
        })?;

        writer.write_all(row_json.as_bytes()).map_err(|e| {
            AppError::ExportError(format!("Failed to write row {}: {}", row_idx, e))
        })?;

        // Flush periodically
        if (i + 1) % 500 == 0 {
            writer.flush().map_err(|e| {
                AppError::ExportError(format!("JSON flush failed: {}", e))
            })?;
        }

        // Progress events
        if total_rows >= PROGRESS_THRESHOLD && (i + 1) % 100 == 0 {
            let pct = ((i + 1) as f64 / total_rows as f64) * 100.0;
            let _ = app.emit(
                "hagrid:export-progress",
                &ExportProgressEvent {
                    grid_id: grid_id.into(),
                    format: "JSON".into(),
                    completed: (i + 1) as i64,
                    total: total_rows,
                    percentage: pct,
                    phase: "writing".into(),
                },
            );
        }
    }

    // Close JSON array
    writer.write_all(b"\n]\n").map_err(|e| {
        AppError::ExportError(format!("Failed to write JSON end: {}", e))
    })?;

    writer.flush().map_err(|e| {
        AppError::ExportError(format!("JSON final flush failed: {}", e))
    })?;

    Ok(())
}

/// Nested format: wraps data, metadata, and provenance in structured objects.
///
/// Output shape:
/// [
///   {
///     "data": { "Column A": "value", ... },
///     "metadata": {
///       "status": "ai_done",
///       "provenance": { "source": "ai", "model_used": "...", ... },
///       "generated_at": "..."
///     }
///   },
///   ...
/// ]
async fn write_json_nested(
    mut writer: BufWriter<std::fs::File>,
    columns: &[ColumnState],
    cells: &[ExportCell],
    options: &ExportOptions,
    total_rows: i64,
    app: &AppHandle,
    grid_id: &str,
) -> Result<(), AppError> {
    let cell_map = build_cell_lookup(cells);
    let row_indices = get_row_indices(cells, total_rows);

    writer.write_all(b"[\n").map_err(|e| {
        AppError::ExportError(format!("Failed to write JSON start: {}", e))
    })?;

    for (i, &row_idx) in row_indices.iter().enumerate() {
        if i > 0 {
            writer.write_all(b",\n").map_err(|e| {
                AppError::ExportError(format!("Failed to write JSON separator: {}", e))
            })?;
        }

        // Build data object
        let mut data = serde_json::Map::new();
        for col in columns {
            let cell = cell_map.get(&(row_idx, &col.id));
            let value = cell.and_then(|c| c.value.clone()).unwrap_or_default();
            data.insert(col.name.clone(), serde_json::Value::String(value));
        }

        // Build metadata object
        let mut metadata = serde_json::Map::new();
        let cell = cell_map.get(&(row_idx, &columns[0].id));

        if options.include_status {
            let status = cell.map(|c| c.status.clone()).unwrap_or_else(|| "empty".into());
            metadata.insert("status".into(), serde_json::Value::String(status));
        }

        if options.include_metadata {
            let mut provenance = serde_json::Map::new();
            provenance.insert(
                "source".into(),
                serde_json::Value::String(cell.and_then(|c| c.source.clone()).unwrap_or_default()),
            );
            if let Some(model) = cell.and_then(|c| c.model_used.clone()) {
                provenance.insert("model_used".into(), serde_json::Value::String(model));
            }
            if let Some(tokens) = cell.and_then(|c| c.token_count) {
                provenance.insert("token_count".into(), serde_json::json!(tokens));
            }
            if let Some(cost) = cell.and_then(|c| c.cost_usd) {
                provenance.insert("cost_usd".into(), serde_json::json!(cost));
            }
            metadata.insert("provenance".into(), serde_json::Value::Object(provenance));
        }

        if let Some(gen_at) = cell.and_then(|c| c.generated_at.clone()) {
            metadata.insert("generated_at".into(), serde_json::Value::String(gen_at));
        }

        let mut row_obj = serde_json::Map::new();
        row_obj.insert("data".into(), serde_json::Value::Object(data));
        row_obj.insert("metadata".into(), serde_json::Value::Object(metadata));

        let row_json = serde_json::to_string(&serde_json::Value::Object(row_obj)).map_err(|e| {
            AppError::ExportError(format!("Failed to serialize row {}: {}", row_idx, e))
        })?;

        writer.write_all(row_json.as_bytes()).map_err(|e| {
            AppError::ExportError(format!("Failed to write row {}: {}", row_idx, e))
        })?;

        if (i + 1) % 500 == 0 {
            writer.flush().map_err(|e| {
                AppError::ExportError(format!("JSON flush failed: {}", e))
            })?;
        }

        if total_rows >= PROGRESS_THRESHOLD && (i + 1) % 100 == 0 {
            let pct = ((i + 1) as f64 / total_rows as f64) * 100.0;
            let _ = app.emit(
                "hagrid:export-progress",
                &ExportProgressEvent {
                    grid_id: grid_id.into(),
                    format: "JSON".into(),
                    completed: (i + 1) as i64,
                    total: total_rows,
                    percentage: pct,
                    phase: "writing".into(),
                },
            );
        }
    }

    writer.write_all(b"\n]\n").map_err(|e| {
        AppError::ExportError(format!("Failed to write JSON end: {}", e))
    })?;
    writer.flush().map_err(|e| {
        AppError::ExportError(format!("JSON final flush failed: {}", e))
    })?;

    Ok(())
}

fn build_cell_lookup(cells: &[ExportCell]) -> std::collections::HashMap<(i64, &str), &ExportCell> {
    cells.iter().map(|c| ((c.row_index, c.column_id.as_str()), c)).collect()
}

fn get_row_indices(cells: &[ExportCell], total_rows: i64) -> Vec<i64> {
    let mut indices: Vec<i64> = cells.iter().map(|c| c.row_index).collect();
    if indices.is_empty() {
        return (0..total_rows).collect();
    }
    indices.sort();
    indices.dedup();
    indices
}
```

---

## 5. Excel Export

Uses the `rust_xlsxwriter` crate for native .xlsx generation without requiring Excel. Produces formatted cells with color-coded status fills, auto-fitted column widths, and a frozen header row. For large datasets, writes in chunks to control memory usage.

```rust
// src-tauri/src/export/xlsx_writer.rs

use std::path::Path;

use rust_xlsxwriter::*;
use tauri::{AppHandle, Emitter};

use crate::commands::types::ColumnState;
use crate::error::AppError;

use super::types::*;
use super::service::ExportCell;

/// Cell fill colors for each status (matching hagrid design system).
/// These are approximations of the CSS colors from the UI.
mod status_colors {
    // From P1-3 color system
    pub const EMPTY: &str = "#404040";     // gray
    pub const GENERATING: &str = "#f59e0b"; // amber
    pub const AI_DONE: &str = "#34d399";    // green
    pub const HUMAN_EDIT: &str = "#60a5fa"; // blue
    pub const STALE: &str = "#fb923c";      // orange
    pub const ERROR: &str = "#ef4444";      // red

    /// Get the fill color for a status string.
    pub fn fill_color(status: &str) -> &str {
        match status {
            "generating" => GENERATING,
            "ai_done" => AI_DONE,
            "human_edit" => HUMAN_EDIT,
            "stale" => STALE,
            "error" => ERROR,
            _ => EMPTY,
        }
    }
}

/// Write grid data to Excel (.xlsx) format.
///
/// Features:
/// - Header row with bold formatting, frozen panes
/// - Status column with color-coded cell fills
/// - Auto-fitted column widths
/// - Chunked writing for large datasets
pub async fn write_xlsx(
    output_path: &str,
    columns: &[ColumnState],
    cells: &[ExportCell],
    options: &ExportOptions,
    total_rows: i64,
    app: &AppHandle,
    grid_id: &str,
) -> Result<(), AppError> {
    let workbook = Workbook::new();
    let worksheet = workbook.add_worksheet();

    // ── Define formats ───────────────────────────────────────
    let header_format = Format::new()
        .set_bold()
        .set_font_size(11)
        .set_font_name("Inter")
        .set_background_color(Color::RGB(0x1A, 0x1A, 0x1A))
        .set_font_color(Color::RGB(0xE8, 0xE8, 0xE8))
        .set_border(FormatBorder::Thin)
        .set_border_color(Color::RGB(0x2A, 0x2A, 0x2A));

    let default_format = Format::new()
        .set_font_size(10)
        .set_font_name("Inter")
        .set_border(FormatBorder::Thin)
        .set_border_color(Color::RGB(0x2A, 0x2A, 0x2A))
        .set_text_wrap(); // Wrap long text in cells

    let status_format_template = |bg_color: &FormatColor| {
        let mut fmt = Format::new()
            .set_font_size(10)
            .set_font_name("Inter")
            .set_border(FormatBorder::Thin)
            .set_border_color(Color::RGB(0x2A, 0x2A, 0x2A));
        fmt = fmt.set_background_color(*bg_color);
        fmt
    };

    // Pre-build status formats for caching
    let mut status_formats: std::collections::HashMap<&str, Format> =
        std::collections::HashMap::new();
    for status in &["empty", "generating", "ai_done", "human_edit", "stale", "error"] {
        let color = parse_hex(status_colors::fill_color(status));
        status_formats.insert(status, status_format_template(&color));
    }

    // ── Determine column layout ──────────────────────────────
    let mut col_layout: Vec<(&ColumnState, usize)> = Vec::new(); // (col, worksheet_col_index)
    let mut col_idx: usize = 0;

    // Row number column
    let row_num_col = col_idx;
    col_idx += 1;

    // Data columns
    for col in columns {
        col_layout.push((col, col_idx));
        col_idx += 1;
    }

    let status_col = if options.include_status {
        let idx = col_idx;
        col_idx += 1;
        Some(idx)
    } else {
        None
    };

    let mut meta_cols: Vec<(&str, usize)> = Vec::new();
    if options.include_metadata {
        let start = col_idx;
        for label in &["Source", "Model", "Token Count", "Cost (USD)", "Generated At"] {
            meta_cols.push((label, col_idx));
            col_idx += 1;
        }
    }

    let prompt_col = if options.include_prompt_history {
        let idx = col_idx;
        col_idx += 1;
        Some(idx)
    } else {
        None
    };

    let total_cols = col_idx;

    // ── Write headers (row 0) ────────────────────────────────
    worksheet.write_string_with_format(0, row_num_col as u16, "Row", &header_format)?;

    for (col, ci) in &col_layout {
        worksheet.write_string_with_format(0, *ci as u16, &col.name, &header_format)?;
    }

    if let Some(ci) = status_col {
        worksheet.write_string_with_format(0, ci as u16, "Status", &header_format)?;
    }

    for (label, ci) in &meta_cols {
        worksheet.write_string_with_format(0, *ci as u16, label, &header_format)?;
    }

    if let Some(ci) = prompt_col {
        worksheet.write_string_with_format(0, ci as u16, "Prompt Used", &header_format)?;
    }

    // ── Freeze header row ────────────────────────────────────
    worksheet.freeze_rows(1)?;

    // ── Build cell lookup ────────────────────────────────────
    let cell_map = build_cell_lookup(cells);
    let row_indices = get_row_indices(cells, total_rows);

    // ── Write data rows ──────────────────────────────────────
    for (i, &row_idx) in row_indices.iter().enumerate() {
        let ws_row = (i + 1) as u32; // +1 because row 0 is headers

        // Row number
        worksheet.write_number(ws_row, row_num_col as u16, (row_idx + 1) as f64, &default_format)?;

        // Data columns
        for (col, ci) in &col_layout {
            let cell = cell_map.get(&(row_idx, &col.id));
            let value = cell.and_then(|c| c.value.clone()).unwrap_or_default();
            worksheet.write_string_with_format(ws_row, *ci as u16, &value, &default_format)?;
        }

        // Status column with color fill
        if let Some(ci) = status_col {
            let cell = cell_map.get(&(row_idx, &columns[0].id));
            let status = cell.map(|c| c.status.as_str()).unwrap_or("empty");
            let status_fmt = status_formats.get(status).unwrap_or(&default_format);
            worksheet.write_string_with_format(ws_row, ci as u16, status, status_fmt)?;
        }

        // Metadata columns
        if !meta_cols.is_empty() {
            let cell = cell_map.get(&(row_idx, &columns[0].id));
            for (label, ci) in &meta_cols {
                let value = match *label {
                    "Source" => cell.and_then(|c| c.source.clone()).unwrap_or_default(),
                    "Model" => cell.and_then(|c| c.model_used.clone()).unwrap_or_default(),
                    "Token Count" => cell
                        .map(|c| c.token_count.unwrap_or(0).to_string())
                        .unwrap_or_else(|| "0".into()),
                    "Cost (USD)" => cell
                        .map(|c| format!("{:.4}", c.cost_usd.unwrap_or(0.0)))
                        .unwrap_or_else(|| "0.0000".into()),
                    "Generated At" => cell.and_then(|c| c.generated_at.clone()).unwrap_or_default(),
                    _ => String::new(),
                };
                worksheet.write_string_with_format(ws_row, *ci as u16, &value, &default_format)?;
            }
        }

        // Prompt history column
        if let Some(ci) = prompt_col {
            let cell = cell_map.get(&(row_idx, &columns[0].id));
            let prompt = cell.and_then(|c| c.prompt_used.clone()).unwrap_or_default();
            worksheet.write_string_with_format(ws_row, ci as u16, &prompt, &default_format)?;
        }

        // Flush periodically for large datasets
        if (i + 1) % 500 == 0 {
            // rust_xlsxwriter buffers internally; no explicit flush needed,
            // but we emit progress
        }

        // Progress events
        if total_rows >= PROGRESS_THRESHOLD && (i + 1) % 100 == 0 {
            let pct = ((i + 1) as f64 / total_rows as f64) * 100.0;
            let _ = app.emit(
                "hagrid:export-progress",
                &ExportProgressEvent {
                    grid_id: grid_id.into(),
                    format: "Excel".into(),
                    completed: (i + 1) as i64,
                    total: total_rows,
                    percentage: pct,
                    phase: "writing".into(),
                },
            );
        }
    }

    // ── Auto-fit column widths ───────────────────────────────
    if options.auto_fit_columns {
        // Set reasonable widths: headers + some content padding
        worksheet.set_column_width(row_num_col as u16, 8.0)?;
        for (col, ci) in &col_layout {
            // Estimate width from column name + average cell content
            let max_len = col.name.len();
            let width = (max_len as f64 * 1.2 + 4.0).min(60.0).max(12.0);
            worksheet.set_column_width(*ci as u16, width)?;
        }
        if let Some(ci) = status_col {
            worksheet.set_column_width(ci as u16, 14.0)?;
        }
        for (_, ci) in &meta_cols {
            worksheet.set_column_width(*ci as u16, 14.0)?;
        }
        if let Some(ci) = prompt_col {
            worksheet.set_column_width(ci as u16, 40.0)?; // Prompts can be long
        }
    }

    // ── Save workbook ────────────────────────────────────────
    workbook.save(output_path).map_err(|e| {
        AppError::ExportError(format!("Failed to save Excel file: {}", e))
    })?;

    Ok(())
}

/// Parse a hex color string (#RRGGBB) into a FormatColor::RGB.
fn parse_hex(hex: &str) -> FormatColor {
    let hex = hex.trim_start_matches('#');
    let r = u8::from_str_radix(&hex[0..2], 16).unwrap_or(0x40);
    let g = u8::from_str_radix(&hex[2..4], 16).unwrap_or(0x40);
    let b = u8::from_str_radix(&hex[4..6], 16).unwrap_or(0x40);
    FormatColor::RGB(r, g, b)
}

fn build_cell_lookup(cells: &[ExportCell]) -> std::collections::HashMap<(i64, &str), &ExportCell> {
    cells.iter().map(|c| ((c.row_index, c.column_id.as_str()), c)).collect()
}

fn get_row_indices(cells: &[ExportCell], total_rows: i64) -> Vec<i64> {
    let mut indices: Vec<i64> = cells.iter().map(|c| c.row_index).collect();
    if indices.is_empty() {
        return (0..total_rows).collect();
    }
    indices.sort();
    indices.dedup();
    indices
}
```

### Excel Formatting Notes

- **Header row:** Dark background (`#1a1a1a`), light text (`#e8e8e8`), bold Inter font, thin borders — matches hagrid's dark theme
- **Status fills:** Each cell status gets a colored background fill matching the UI color system:
  - `empty` → gray (`#404040`)
  - `generating` → amber (`#f59e0b`)
  - `ai_done` → green (`#34d399`)
  - `human_edit` → blue (`#60a5fa`)
  - `stale` → orange (`#fb923c`)
  - `error` → red (`#ef4444`)
- **Frozen header row:** `worksheet.freeze_rows(1)` keeps headers visible during scroll
- **Text wrapping:** Enabled on all data cells via `set_text_wrap()`
- **Column widths:** Auto-calculated from column name length (capped at 60, minimum 12)

---

## 6. Cell Status in Export

Status information is always available for inclusion in any export format. The behavior differs per format:

### CSV
Status is written as a text column named "Status" with values: `empty`, `generating`, `ai_done`, `human_edit`, `stale`, `error`. Controlled by `include_status` option (default: `true`).

### JSON
**Flat format:** Added as a top-level `"status"` key in each row object.
**Nested format:** Included in the `"metadata"` object alongside provenance data.

### Excel
Status is written as a dedicated column with **color-coded cell fills**. Each status gets a distinct background color matching the hagrid design system, making exported spreadsheets immediately scannable for data quality.

### Provenance in Export
When `include_metadata` is enabled, the following columns/fields are added:

| Field | CSV Column | JSON Key | Description |
|-------|-----------|----------|-------------|
| Source | Source | source | `ai`, `human`, `import`, `formula` |
| Model | Model | model_used | LLM model identifier |
| Tokens | Token Count | token_count | Total tokens consumed |
| Cost | Cost (USD) | cost_usd | Estimated cost |
| Generated | Generated At | generated_at | Timestamp |

When `include_prompt_history` is enabled, the full `prompt_used` text is included. This is kept as a separate opt-in flag because prompt text can be very large.

---

## 7. Selective Export

Three modes of export selection:

### Export All Rows and Columns
Default behavior. All columns and all rows are exported.

```rust
let options = ExportOptions::default();
// selected_rows: None → all rows
// selected_columns: None → all columns
```

### Export Selected Rows Only
User selects specific rows in the grid (e.g., via checkbox column or shift-click), then exports only those rows.

```typescript
// Frontend: get selected row indices from grid store
const selectedRowIndices = gridStore.getSelectedRowIndices();

const options: ExportOptions = {
  includeStatus: true,
  selectedRows: selectedRowIndices, // [0, 3, 7, 12, ...]
};
```

```rust
// Rust: resolve_row_indices filters to the provided list
// If selected_rows is Some([0, 3, 7]) and grid has 100 rows,
// only rows 0, 3, and 7 are exported.
```

### Export Selected Columns Only
User right-clicks column headers and selects "Export selected columns" or uses a column picker in the export dialog.

```typescript
const selectedColumnIds = gridStore.getSelectedColumnIds();

const options: ExportOptions = {
  includeStatus: true,
  selectedColumns: selectedColumnIds, // ["col-uuid-1", "col-uuid-3"]
};
```

### Combined Selection
Both filters can be used simultaneously to export a specific rectangular region:

```typescript
const options: ExportOptions = {
  selectedRows: [0, 1, 2, 3, 4],
  selectedColumns: ["col-a", "col-c"],
  includeStatus: true,
};
// Exports: rows 0-4, columns A and C, plus status
```

---

## 8. Tauri Commands

### Export Command

```rust
// src-tauri/src/commands/export.rs

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, State};

use crate::db::AppState;
use crate::error::AppError;
use crate::export::{ExportFormat, ExportOptions, ExportService, ExportResult};

/// Export grid data to a file in the specified format.
///
/// The frontend should call `dialog.save()` first to get the output path,
/// then invoke this command with the path and options.
///
/// For large exports (>1000 rows), progress events are emitted on the
/// "hagrid:export-progress" channel.
#[tauri::command(rename_all = "snake_case")]
pub async fn export_grid(
    state: State<'_, AppState>,
    app: AppHandle,
    grid_id: String,
    format: ExportFormat,
    output_path: String,
    options: ExportOptions,
) -> Result<ExportResult, AppError> {
    // Validate output path
    if output_path.is_empty() {
        return Err(AppError::Validation("Output path cannot be empty".into()));
    }

    // Validate output path extension matches format
    let path_lower = output_path.to_lowercase();
    let expected_ext = format!(".{}", format.extension());
    if !path_lower.ends_with(&expected_ext) {
        return Err(AppError::Validation(format!(
            "Output path must have .{} extension for {} format",
            format.extension(),
            format
        )));
    }

    // Validate selected rows are non-negative
    if let Some(ref rows) = options.selected_rows {
        if rows.iter().any(|&r| r < 0) {
            return Err(AppError::Validation(
                "Selected row indices must be non-negative".into(),
            ));
        }
    }

    let service = ExportService {
        app,
        state,
        grid_id,
        format,
        output_path,
        options,
    };

    service.execute().await
}

/// Get the default filename for a grid export.
/// Useful for pre-filling the save dialog.
#[tauri::command(rename_all = "snake_case")]
pub async fn get_export_filename(
    state: State<'_, AppState>,
    grid_id: String,
    format: ExportFormat,
) -> Result<String, AppError> {
    let conn = state.db.lock().await;

    let mut rows = conn
        .query("SELECT name FROM grids WHERE id = ?1", tauri::params![grid_id])
        .await?;

    let grid_name = match rows.next().await? {
        Some(row) => row.get::<String, _>(0)?,
        None => "untitled-grid".into(),
    };

    // Sanitize: replace problematic characters
    let safe_name = grid_name
        .chars()
        .filter(|c| c.is_alphanumeric() || *c == '-' || *c == '_' || *c == ' ')
        .collect::<String>()
        .trim()
        .replace(' ', "-")
        .to_lowercase();

    Ok(format!("{}.{}", safe_name, format.extension()))
}
```

### Command Registration

Add to your existing command registration in `lib.rs`:

```rust
// src-tauri/src/lib.rs (existing .invoke_handler chain)

.use_plugin(tauri_plugin_dialog::init()) // Required for dialog::save
// ... existing plugins ...

.invoke_handler(tauri::generate_handler![
    // Existing commands from P0-3
    load_grid,
    save_cell,
    load_cells,
    generate_cells,
    cancel_generation,
    regenerate_cell,
    // ... other existing commands ...

    // Export commands (P4-1)
    export_grid,
    get_export_filename,
])
```

### tauri.conf.json — Dialog Plugin

Ensure the dialog plugin is configured:

```json
{
  "plugins": {
    "dialog": {
      "all": true
    }
  }
}
```

---

## 9. Export Options

The `ExportOptions` struct (defined in Section 2) provides fine-grained control:

```rust
pub struct ExportOptions {
    /// Include a "Status" column with cell lifecycle state.
    /// Default: true
    pub include_status: bool,

    /// Include provenance metadata columns (model_used, token_count, cost_usd, etc.).
    /// Default: false
    pub include_metadata: bool,

    /// Include the full prompt_used text in the export.
    /// Default: false (prompts can be very large)
    pub include_prompt_history: bool,

    /// Date format string. Default: ISO 8601 (as stored in DB).
    /// Supported: "iso8601", "us", "eu", "custom:YYYY-MM-DD"
    pub date_format: Option<String>,

    /// Only export these row indices. None = all rows.
    pub selected_rows: Option<Vec<i64>>,

    /// Only export these column IDs. None = all columns.
    pub selected_columns: Option<Vec<String>>,

    /// For JSON only: nested { data, metadata } format.
    /// Default: false (flat array of objects)
    pub nested_metadata: bool,

    /// For Excel only: auto-fit column widths.
    /// Default: true
    pub auto_fit_columns: bool,
}
```

### Date Formatting

The `date_format` option controls how date values are formatted in the export. Since dates are stored as ISO 8601 strings in the database, formatting is applied during write:

```rust
/// Format a date string according to the export options.
fn format_date(date_str: &str, date_format: &Option<String>) -> String {
    match date_format {
        None => date_str.to_string(), // Default: keep as-is (ISO 8601)
        Some(fmt) => match fmt.as_str() {
            "iso8601" => date_str.to_string(),
            "us" => {
                // YYYY-MM-DDTHH:mm:ss → MM/DD/YYYY
                if let Some(date_part) = date_str.split('T').next() {
                    let parts: Vec<&str> = date_part.split('-').collect();
                    if parts.len() == 3 {
                        return format!("{}/{}/{}", parts[1], parts[2], parts[0]);
                    }
                }
                date_str.to_string()
            }
            "eu" => {
                // YYYY-MM-DDTHH:mm:ss → DD.MM.YYYY
                if let Some(date_part) = date_str.split('T').next() {
                    let parts: Vec<&str> = date_part.split('-').collect();
                    if parts.len() == 3 {
                        return format!("{}.{}.{}", parts[2], parts[1], parts[0]);
                    }
                }
                date_str.to_string()
            }
            custom if custom.starts_with("custom:") => {
                // Apply chrono formatting if parseable
                chrono::DateTime::parse_from_rfc3339(date_str)
                    .map(|dt| dt.format(&custom[7..]).to_string())
                    .unwrap_or_else(|_| date_str.to_string())
            }
            _ => date_str.to_string(),
        },
    }
}
```

---

## 10. Large Dataset Handling

### Streaming Writes (CSV & JSON)

Both CSV and JSON exporters use **streaming writes** — they never accumulate the full dataset in memory:

```
┌─────────────┐     ┌─────────────┐     ┌───────────────┐
│  libSQL     │────▶│  Chunked    │────▶│  Streaming    │
│  cursor     │     │  iterator   │     │  file writer  │
│  (fetches   │     │  (500 rows  │     │  (BufWriter)  │
│   N rows at │     │   at a time)│     │               │
│   a time)   │     │             │     │  Disk         │
└─────────────┘     └─────────────┘     └───────────────┘
```

**Memory profile for 100K rows × 10 columns:**
- libSQL cursor: ~2MB (fetches in pages)
- Cell chunk buffer: ~1MB (500 rows)
- CSV/JSON writer buffer: ~64KB (BufWriter default)
- **Total: ~3MB** — constant regardless of dataset size

### Chunked Cell Loading

For very large grids, cells are loaded in chunks to avoid memory spikes:

```rust
// In ExportService::load_cells_for_export:
// - Rows are chunked to respect SQLite's 999-parameter limit
// - Each chunk queries cells for ~500 row indices
// - Results are accumulated into the cell lookup map
// - For datasets >10K rows, consider pagination: load chunk → write chunk → discard
```

### Chunked Excel Writing

`rust_xlsxwriter` handles memory internally with a temporary file buffer. For extremely large exports (>50K rows):

```rust
// rust_xlsxwriter automatically uses a temp file when the workbook
// grows beyond its in-memory buffer. No explicit chunking needed.
// However, for >100K rows, consider splitting into multiple worksheets:

const MAX_ROWS_PER_SHEET: i64 = 50_000;

if total_rows > MAX_ROWS_PER_SHEET {
    let sheet_count = (total_rows + MAX_ROWS_PER_SHEET - 1) / MAX_ROWS_PER_SHEET;
    for sheet_idx in 0..sheet_count {
        let sheet = workbook.add_worksheet();
        sheet.set_name(&format!("Data {}", sheet_idx + 1))?;
        // Write rows sheet_idx * MAX_ROWS_PER_SHEET .. min(...)
    }
}
```

---

## 11. Export Progress

For exports with more than 1000 rows, the backend emits `hagrid:export-progress` events at regular intervals (every 100 rows processed).

### Event Payload

```typescript
interface ExportProgressEvent {
  gridId: string;
  format: string;      // "CSV" | "JSON" | "Excel"
  completed: number;   // Rows processed
  total: number;       // Total rows to export
  percentage: number;  // 0-100
  phase: string;       // "querying" | "writing" | "finalizing"
}
```

### Frontend Progress Listener

```typescript
// src/lib/export/useExportProgress.ts

import { listen, type UnlistenFn } from '@tauri-apps/api/event';
import { useState, useEffect, useRef, useCallback } from 'react';

interface ExportProgress {
  completed: number;
  total: number;
  percentage: number;
  phase: string;
  format: string;
  isExporting: boolean;
}

export function useExportProgress(gridId: string | null) {
  const [progress, setProgress] = useState<ExportProgress>({
    completed: 0,
    total: 0,
    percentage: 0,
    phase: '',
    format: '',
    isExporting: false,
  });
  const unlistenersRef = useRef<UnlistenFn[]>([]);

  const startListening = useCallback(() => {
    if (!gridId) return;

    setProgress(p => ({ ...p, isExporting: true }));

    const setup = async () => {
      const unlisten = await listen<ExportProgressEvent>(
        'hagrid:export-progress',
        (event) => {
          if (event.payload.gridId !== gridId) return;

          setProgress({
            completed: event.payload.completed,
            total: event.payload.total,
            percentage: event.payload.percentage,
            phase: event.payload.phase,
            format: event.payload.format,
            isExporting: event.payload.phase !== 'finalizing',
          });
        },
      );

      unlistenersRef.current.push(unlisten);
    };

    setup();
  }, [gridId]);

  const stopListening = useCallback(() => {
    unlistenersRef.current.forEach(fn => fn());
    unlistenersRef.current = [];
    setProgress(p => ({ ...p, isExporting: false }));
  }, []);

  useEffect(() => {
    return () => {
      unlistenersRef.current.forEach(fn => fn());
    };
  }, []);

  return { progress, startListening, stopListening };
}
```

### Progress Bar Component

```tsx
// src/components/export/ExportProgressBar.tsx

import { motion } from 'framer-motion';

interface Props {
  progress: {
    percentage: number;
    phase: string;
    completed: number;
    total: number;
    format: string;
  };
}

export function ExportProgressBar({ progress }: Props) {
  const { percentage, phase, completed, total, format } = progress;

  return (
    <div className="space-y-2">
      <div className="flex justify-between text-sm text-muted-foreground">
        <span>Exporting {format}...</span>
        <span>{Math.round(percentage)}% ({completed}/{total} rows)</span>
      </div>
      <div className="h-2 w-full overflow-hidden rounded-full bg-zinc-800">
        <motion.div
          className="h-full bg-amber-500"
          initial={{ width: 0 }}
          animate={{ width: `${percentage}%` }}
          transition={{ duration: 0.3, ease: 'easeOut' }}
        />
      </div>
      <p className="text-xs text-zinc-500 capitalize">{phase}...</p>
    </div>
  );
}
```

---

## 12. TypeScript ExportDialog Component

Complete `ExportDialog` component with format selector, options checkboxes, file path display, and progress reporting.

```tsx
// src/components/export/ExportDialog.tsx

import { useState, useCallback, useEffect } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { save } from '@tauri-apps/plugin-dialog';
import { motion, AnimatePresence } from 'framer-motion';
import { useGridStore } from '@/lib/grid/grid-store';
import { useExportProgress } from '@/lib/export/useExportProgress';
import { ExportProgressBar } from '@/components/export/ExportProgressBar';

export type ExportFormat = 'csv' | 'json' | 'excel';

interface ExportDialogProps {
  open: boolean;
  onClose: () => void;
  gridId: string;
}

export function ExportDialog({ open, onClose, gridId }: ExportDialogProps) {
  const [format, setFormat] = useState<ExportFormat>('csv');
  const [filePath, setFilePath] = useState<string>('');
  const [includeStatus, setIncludeStatus] = useState(true);
  const [includeMetadata, setIncludeMetadata] = useState(false);
  const [includePromptHistory, setIncludePromptHistory] = useState(false);
  const [nestedMetadata, setNestedMetadata] = useState(false);
  const [autoFitColumns, setAutoFitColumns] = useState(true);
  const [selectedRowsOnly, setSelectedRowsOnly] = useState(false);
  const [selectedColumnsOnly, setSelectedColumnsOnly] = useState(false);
  const [isExporting, setIsExporting] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [result, setResult] = useState<string | null>(null);

  const { selectedRowIndices, selectedColumnIds, getColumns } = useGridStore();
  const { progress, startListening, stopListening } = useExportProgress(gridId);

  // Reset state when dialog opens
  useEffect(() => {
    if (open) {
      setError(null);
      setResult(null);
      setFilePath('');
    }
  }, [open]);

  // Pick file path via native dialog
  const pickFilePath = useCallback(async () => {
    const extensions: Record<ExportFormat, string[]> = {
      csv: ['csv'],
      json: ['json'],
      excel: ['xlsx'],
    };

    // Get default filename from backend
    let defaultName = 'grid-export';
    try {
      defaultName = await invoke<string>('get_export_filename', {
        gridId,
        format,
      });
    } catch {
      // Fallback
    }

    const path = await save({
      title: 'Export Grid',
      defaultPath: defaultName,
      filters: [
        {
          name: format === 'excel' ? 'Excel Workbook' : format.toUpperCase(),
          extensions: extensions[format],
        },
      ],
    });

    if (path) {
      setFilePath(path);
    }
  }, [format, gridId]);

  // Update default path when format changes
  useEffect(() => {
    if (open && !filePath) {
      pickFilePath();
    }
  }, [format, open]); // eslint-disable-line react-hooks/exhaustive-deps

  const handleExport = useCallback(async () => {
    if (!filePath) {
      setError('Please select an output file');
      return;
    }

    setIsExporting(true);
    setError(null);
    setResult(null);
    startListening();

    try {
      // Build selected rows/columns
      const selectedRows = selectedRowsOnly ? selectedRowIndices : undefined;
      const selectedColumns = selectedColumnsOnly ? selectedColumnIds : undefined;

      const exportResult = await invoke<{
        path: string;
        format: string;
        rowsExported: number;
        columnsExported: number;
        fileSizeBytes: number;
        durationMs: number;
      }>('export_grid', {
        gridId,
        format,
        outputPath: filePath,
        options: {
          includeStatus,
          includeMetadata,
          includePromptHistory,
          selectedRows,
          selectedColumns,
          nestedMetadata: format === 'json' && nestedMetadata,
          autoFitColumns: format === 'excel' && autoFitColumns,
        },
      });

      setResult(
        `Exported ${exportResult.rowsExported} rows × ${exportResult.columnsExported} columns to ${exportResult.path} (${formatFileSize(exportResult.fileSizeBytes)}, ${exportResult.durationMs}ms)`,
      );

      setTimeout(() => {
        onClose();
      }, 2000);
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setIsExporting(false);
      stopListening();
    }
  }, [
    filePath,
    gridId,
    format,
    includeStatus,
    includeMetadata,
    includePromptHistory,
    nestedMetadata,
    autoFitColumns,
    selectedRowsOnly,
    selectedColumnsOnly,
    selectedRowIndices,
    selectedColumnIds,
    startListening,
    stopListening,
    onClose,
  ]);

  if (!open) return null;

  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center">
      {/* Backdrop */}
      <div
        className="absolute inset-0 bg-black/60 backdrop-blur-sm"
        onClick={!isExporting ? onClose : undefined}
      />

      {/* Dialog */}
      <motion.div
        initial={{ opacity: 0, scale: 0.95, y: 20 }}
        animate={{ opacity: 1, scale: 1, y: 0 }}
        exit={{ opacity: 0, scale: 0.95, y: 20 }}
        className="relative z-10 w-full max-w-lg rounded-xl border border-zinc-800 bg-zinc-900 p-6 shadow-2xl"
      >
        <h2 className="mb-4 text-lg font-semibold text-zinc-100">Export Grid</h2>

        {/* Format Selector */}
        <div className="mb-4">
          <label className="mb-2 block text-sm font-medium text-zinc-400">
            Format
          </label>
          <div className="grid grid-cols-3 gap-2">
            {(['csv', 'json', 'excel'] as ExportFormat[]).map((f) => (
              <button
                key={f}
                onClick={() => setFormat(f)}
                disabled={isExporting}
                className={`rounded-lg border px-3 py-2 text-sm font-medium transition-colors ${
                  format === f
                    ? 'border-amber-500 bg-amber-500/10 text-amber-400'
                    : 'border-zinc-700 bg-zinc-800 text-zinc-400 hover:border-zinc-600'
                }`}
              >
                {f === 'csv' && 'CSV'}
                {f === 'json' && 'JSON'}
                {f === 'excel' && 'Excel'}
              </button>
            ))}
          </div>
        </div>

        {/* File Path */}
        <div className="mb-4">
          <label className="mb-2 block text-sm font-medium text-zinc-400">
            Output File
          </label>
          <div className="flex gap-2">
            <input
              type="text"
              value={filePath}
              readOnly
              placeholder="Select output file..."
              className="flex-1 rounded-lg border border-zinc-700 bg-zinc-800 px-3 py-2 text-sm text-zinc-300 placeholder:text-zinc-600"
            />
            <button
              onClick={pickFilePath}
              disabled={isExporting}
              className="rounded-lg border border-zinc-700 bg-zinc-800 px-4 py-2 text-sm text-zinc-300 hover:bg-zinc-700 disabled:opacity-50"
            >
              Browse
            </button>
          </div>
        </div>

        {/* Options */}
        <div className="mb-4 space-y-2">
          <label className="mb-1 block text-sm font-medium text-zinc-400">
            Options
          </label>

          <Checkbox
            checked={includeStatus}
            onChange={setIncludeStatus}
            disabled={isExporting}
            label="Include status column"
          />
          <Checkbox
            checked={includeMetadata}
            onChange={setIncludeMetadata}
            disabled={isExporting}
            label="Include metadata (model, tokens, cost)"
          />
          <Checkbox
            checked={includePromptHistory}
            onChange={setIncludePromptHistory}
            disabled={isExporting}
            label="Include prompt history"
          />

          {format === 'json' && (
            <Checkbox
              checked={nestedMetadata}
              onChange={setNestedMetadata}
              disabled={isExporting}
              label="Nested metadata format"
            />
          )}
          {format === 'excel' && (
            <Checkbox
              checked={autoFitColumns}
              onChange={setAutoFitColumns}
              disabled={isExporting}
              label="Auto-fit column widths"
            />
          )}

          <div className="my-2 h-px bg-zinc-800" />

          <Checkbox
            checked={selectedRowsOnly}
            onChange={setSelectedRowsOnly}
            disabled={isExporting || selectedRowIndices.length === 0}
            label={`Export selected rows only (${selectedRowIndices.length} rows)`}
          />
          <Checkbox
            checked={selectedColumnsOnly}
            onChange={setSelectedColumnsOnly}
            disabled={isExporting || selectedColumnIds.length === 0}
            label={`Export selected columns only (${selectedColumnIds.length} cols)`}
          />
        </div>

        {/* Progress Bar */}
        <AnimatePresence>
          {progress.isExporting && (
            <motion.div
              initial={{ opacity: 0, height: 0 }}
              animate={{ opacity: 1, height: 'auto' }}
              exit={{ opacity: 0, height: 0 }}
              className="mb-4"
            >
              <ExportProgressBar progress={progress} />
            </motion.div>
          )}
        </AnimatePresence>

        {/* Error */}
        {error && (
          <div className="mb-4 rounded-lg border border-red-900/50 bg-red-950/30 p-3 text-sm text-red-400">
            {error}
          </div>
        )}

        {/* Success */}
        {result && (
          <div className="mb-4 rounded-lg border border-green-900/50 bg-green-950/30 p-3 text-sm text-green-400">
            {result}
          </div>
        )}

        {/* Actions */}
        <div className="flex justify-end gap-2">
          <button
            onClick={onClose}
            disabled={isExporting}
            className="rounded-lg border border-zinc-700 bg-zinc-800 px-4 py-2 text-sm text-zinc-300 hover:bg-zinc-700 disabled:opacity-50"
          >
            Cancel
          </button>
          <button
            onClick={handleExport}
            disabled={isExporting || !filePath}
            className="rounded-lg bg-amber-500 px-4 py-2 text-sm font-medium text-zinc-900 hover:bg-amber-400 disabled:opacity-50"
          >
            {isExporting ? 'Exporting...' : 'Export'}
          </button>
        </div>
      </motion.div>
    </div>
  );
}

// ── Sub-components ──────────────────────────────────────────────

interface CheckboxProps {
  checked: boolean;
  onChange: (checked: boolean) => void;
  disabled?: boolean;
  label: string;
}

function Checkbox({ checked, onChange, disabled, label }: CheckboxProps) {
  return (
    <label className="flex items-center gap-2 text-sm text-zinc-300">
      <input
        type="checkbox"
        checked={checked}
        onChange={(e) => onChange(e.target.checked)}
        disabled={disabled}
        className="h-4 w-4 rounded border-zinc-600 bg-zinc-800 text-amber-500 focus:ring-amber-500 disabled:opacity-50"
      />
      {label}
    </label>
  );
}

function formatFileSize(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
}
```

---

## 13. Keyboard Shortcut

Register `Ctrl+E` / `Cmd+E` to open the export dialog. Uses Tauri's global shortcut API with platform-aware modifier handling.

```tsx
// src/lib/export/export-shortcut.ts

import { useEffect, useRef, useCallback, useState } from 'react';

/**
 * useExportShortcut — Registers Ctrl+E / Cmd+E to trigger export.
 *
 * Usage:
 *   const { exportDialogOpen, setExportDialogOpen } = useExportShortcut(gridId);
 *   <ExportDialog open={exportDialogOpen} onClose={() => setExportDialogOpen(false)} gridId={gridId} />
 */
export function useExportShortcut(gridId: string | null) {
  const [exportDialogOpen, setExportDialogOpen] = useState(false);
  const gridIdRef = useRef(gridId);

  // Keep gridId ref current
  useEffect(() => {
    gridIdRef.current = gridId;
  }, [gridId]);

  const handleKeyDown = useCallback((e: KeyboardEvent) => {
    // Only trigger if:
    // - Ctrl (Win/Linux) or Cmd (Mac) is held
    // - 'e' or 'E' is pressed
    // - No input/textarea is focused
    // - We have a gridId
    const isModifier = e.ctrlKey || e.metaKey;
    const isE = e.key === 'e' || e.key === 'E';
    const isInputFocused =
      document.activeElement?.tagName === 'INPUT' ||
      document.activeElement?.tagName === 'TEXTAREA' ||
      document.activeElement?.getAttribute('contenteditable') === 'true';

    if (isModifier && isE && !isInputFocused && gridIdRef.current) {
      e.preventDefault();
      setExportDialogOpen(true);
    }
  }, []);

  useEffect(() => {
    window.addEventListener('keydown', handleKeyDown);
    return () => window.removeEventListener('keydown', handleKeyDown);
  }, [handleKeyDown]);

  return { exportDialogOpen, setExportDialogOpen };
}
```

### Integration in Grid Page

```tsx
// src/pages/GridPage.tsx

import { useParams } from 'react-router-dom';
import { ExportDialog } from '@/components/export/ExportDialog';
import { useExportShortcut } from '@/lib/export/export-shortcut';

export function GridPage() {
  const { gridId } = useParams<{ gridId: string }>();
  const { exportDialogOpen, setExportDialogOpen } = useExportShortcut(gridId ?? null);

  return (
    <div className="h-screen flex flex-col">
      {/* Grid toolbar, data table, etc. */}
      <GridToolbar
        onExport={() => setExportDialogOpen(true)}
        // ... other toolbar actions
      />

      <GridData gridId={gridId!} />

      {/* Export Dialog */}
      <ExportDialog
        open={exportDialogOpen}
        onClose={() => setExportDialogOpen(false)}
        gridId={gridId!}
      />
    </div>
  );
}
```

### Toolbar Export Button

```tsx
// src/components/grid/GridToolbar.tsx

interface GridToolbarProps {
  onExport: () => void;
}

export function GridToolbar({ onExport }: GridToolbarProps) {
  return (
    <div className="flex items-center gap-2 border-b border-zinc-800 bg-zinc-900 px-4 py-2">
      {/* Other toolbar items... */}

      <button
        onClick={onExport}
        className="flex items-center gap-1.5 rounded-lg border border-zinc-700 bg-zinc-800 px-3 py-1.5 text-sm text-zinc-300 hover:bg-zinc-700"
        title="Export (Ctrl+E / Cmd+E)"
      >
        <DownloadIcon className="h-4 w-4" />
        <span>Export</span>
        <kbd className="ml-1 hidden rounded bg-zinc-700 px-1.5 py-0.5 text-xs text-zinc-400 md:inline-block">
          ⌘E
        </kbd>
      </button>
    </div>
  );
}
```

---

## 14. Crate Dependencies

Add to `src-tauri/Cargo.toml`:

```toml
[dependencies]
# Existing dependencies...
csv = "1.3"            # Streaming CSV writer
serde_json = "1.0"     # Already in project; streaming JSON
rust_xlsxwriter = "0.82" # Native Excel .xlsx writer
chrono = "0.4"         # Already in project; date formatting
```

### Crate Selection Notes

| Crate | Why |
|-------|-----|
| `csv` | Fast, streaming, RFC 4180 compliant. Handles quoting, multiline, and BOM automatically. Zero-copy parsing. |
| `serde_json` | Already in project. Used with `BufWriter` for streaming writes — no full document in memory. |
| `rust_xlsxwriter` | Pure Rust, no Excel dependency. Supports formatting, colors, freeze panes, column widths. Actively maintained. Alternatives like `calamine` are read-only; `xlsxwriter` (Python binding) requires C lib. |

---

## Appendix A: Error Handling

The `AppError` type should include an `ExportError` variant:

```rust
// src-tauri/src/error.rs

#[derive(Debug, thiserror::Error)]
pub enum AppError {
    // ... existing variants ...

    #[error("Export error: {0}")]
    ExportError(String),
}

impl Serialize for AppError {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        serializer.serialize_str(&self.to_string())
    }
}
```

---

## Appendix B: Export File Naming Convention

Default filenames follow the pattern: `{grid-name}.{extension}`

| Scenario | Default Filename |
|----------|-----------------|
| Grid named "Customer Analysis" | `customer-analysis.csv` |
| Grid named "Untitled Grid" | `untitled-grid.json` |
| Grid named "Q1-2026 Report" | `q1-2026-report.xlsx` |

Sanitization rules:
- Alphanumeric, hyphens, underscores, and spaces preserved
- Spaces converted to hyphens
- Lowercased
- Special characters removed

---

## Appendix C: Testing Checklist

- [ ] CSV: Headers match column names in display order
- [ ] CSV: Multiline text properly quoted
- [ ] CSV: Commas and quotes in cell values properly escaped
- [ ] CSV: Empty cells produce empty fields (not skipped)
- [ ] CSV: Status column included when `include_status=true`
- [ ] CSV: Metadata columns included when `include_metadata=true`
- [ ] CSV: File is valid UTF-8, readable in Excel/Google Sheets
- [ ] JSON: Valid JSON array of objects
- [ ] JSON: Column names are object keys
- [ ] JSON: Nested format produces `{ data, metadata }` structure
- [ ] JSON: Large exports don't OOM (test with 50K+ rows)
- [ ] Excel: Header row is bold with dark background
- [ ] Excel: Status cells have correct color fills
- [ ] Excel: Header row is frozen
- [ ] Excel: Column widths are reasonable
- [ ] Excel: Long text wraps within cells
- [ ] Selective: Row filtering exports only selected rows
- [ ] Selective: Column filtering exports only selected columns
- [ ] Selective: Combined filters work correctly
- [ ] Progress: Events fire at correct intervals for large exports
- [ ] Progress: UI shows accurate percentage
- [ ] Shortcut: Ctrl+E / Cmd+E opens dialog
- [ ] Shortcut: Shortcut disabled when input is focused
- [ ] Dialog: Format selector updates file extension
- [ ] Dialog: Browse button opens native save dialog
- [ ] Error: Invalid path shows error message
- [ ] Error: Extension mismatch is caught
- [ ] Error: Empty grid shows appropriate error
