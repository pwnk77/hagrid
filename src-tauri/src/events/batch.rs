//! Batched event emission for reduced IPC pressure.
//!
//! Groups cell updates into chunks to reduce the number of individual
//! Tauri events emitted during execution.

#![allow(dead_code)]

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter};

/// A single cell update in a batch.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CellUpdate {
    pub cell_id: String,
    pub row_index: i64,
    pub column_id: String,
    pub value: Option<String>,
    pub status: String,
    pub validation_status: Option<String>,
    pub confidence: Option<f64>,
    pub token_count: Option<i64>,
    pub cost_usd: Option<f64>,
}

/// Batch of cell updates for a single emit.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CellUpdateBatch {
    pub grid_id: String,
    pub run_id: String,
    pub updates: Vec<CellUpdate>,
    pub batch_index: i64,
    pub total_batches: Option<i64>,
}

impl CellUpdateBatch {
    pub fn new(grid_id: impl Into<String>, run_id: impl Into<String>) -> Self {
        Self {
            grid_id: grid_id.into(),
            run_id: run_id.into(),
            updates: Vec::new(),
            batch_index: 0,
            total_batches: None,
        }
    }

    pub fn with_batch_index(mut self, index: i64) -> Self {
        self.batch_index = index;
        self
    }

    pub fn with_total_batches(mut self, total: i64) -> Self {
        self.total_batches = Some(total);
        self
    }

    pub fn add(&mut self, update: CellUpdate) {
        self.updates.push(update);
    }

    pub fn len(&self) -> usize {
        self.updates.len()
    }

    pub fn is_empty(&self) -> bool {
        self.updates.is_empty()
    }
}

/// Batched event emitter that groups updates and emits in chunks.
pub struct BatchedEventEmitter {
    app: AppHandle,
    grid_id: String,
    run_id: String,
    batch_size: usize,
    pending: Vec<CellUpdate>,
    batch_count: i64,
}

impl BatchedEventEmitter {
    /// Create a new batched emitter with default batch size of 15.
    pub fn new(app: AppHandle, grid_id: impl Into<String>, run_id: impl Into<String>) -> Self {
        Self {
            app,
            grid_id: grid_id.into(),
            run_id: run_id.into(),
            batch_size: 15,
            pending: Vec::new(),
            batch_count: 0,
        }
    }

    /// Set the batch size.
    pub fn with_batch_size(mut self, size: usize) -> Self {
        self.batch_size = size.max(1);
        self
    }

    /// Queue a cell update. Emits batch if threshold is reached.
    pub fn queue(&mut self, update: CellUpdate) {
        self.pending.push(update);
        if self.pending.len() >= self.batch_size {
            self.flush();
        }
    }

    /// Emit the pending batch.
    pub fn flush(&mut self) {
        if self.pending.is_empty() {
            return;
        }

        let batch = CellUpdateBatch {
            grid_id: self.grid_id.clone(),
            run_id: self.run_id.clone(),
            updates: std::mem::take(&mut self.pending),
            batch_index: self.batch_count,
            total_batches: None,
        };

        let _ = self.app.emit("hagrid:cell-updates", &batch);
        self.batch_count += 1;
    }

    /// Get the number of pending updates.
    pub fn pending_count(&self) -> usize {
        self.pending.len()
    }

    /// Get the total number of batches emitted.
    pub fn batch_count(&self) -> i64 {
        self.batch_count
    }
}

impl Drop for BatchedEventEmitter {
    fn drop(&mut self) {
        self.flush();
    }
}

/// Emit a batch of cell updates.
pub fn emit_cell_updates(app: &AppHandle, batch: &CellUpdateBatch) {
    let _ = app.emit("hagrid:cell-updates", batch);
}

/// Emit a single cell update (for backwards compatibility).
pub fn emit_cell_update(app: &AppHandle, grid_id: &str, update: &CellUpdate) {
    let _ = app.emit(
        "hagrid:cell-updated",
        serde_json::json!({
            "gridId": grid_id,
            "rowIndex": update.row_index,
            "columnId": update.column_id,
            "value": update.value,
            "status": update.status,
            "validationStatus": update.validation_status,
            "confidence": update.confidence,
            "tokenCost": update.cost_usd
        }),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cell_update_serializes_correctly() {
        let update = CellUpdate {
            cell_id: "c1".into(),
            row_index: 0,
            column_id: "col1".into(),
            value: Some("test".into()),
            status: "ai_done".into(),
            validation_status: Some("valid".into()),
            confidence: Some(0.95),
            token_count: Some(100),
            cost_usd: Some(0.001),
        };
        let json = serde_json::to_string(&update).unwrap();
        assert!(json.contains("ai_done"));
        assert!(json.contains("valid"));
    }

    #[test]
    fn cell_update_batch_serializes_correctly() {
        let batch = CellUpdateBatch::new("grid1", "run1")
            .with_batch_index(0);
        let json = serde_json::to_string(&batch).unwrap();
        assert!(json.contains("grid1"));
        assert!(json.contains("run1"));
    }
}
