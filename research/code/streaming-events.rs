//! Streaming event module for Tauri 2.0 cell generation in the hagrid app.
//!
//! This module provides:
//! - Event payload structs for all generation event types
//! - StreamingManager that coordinates batch execution + event emission
//! - Configurable per-cell vs batch emission strategies
//! - Progress aggregation (cells, tokens, cost)
//!
//! Dependencies needed in Cargo.toml:
//!   tauri = "2"
//!   serde = { version = "1", features = ["derive"] }
//!   serde_json = "1"
//!   tokio = { version = "1", features = ["full"] }
//!   uuid = { version = "1", features = ["v4", "serde"] }
//!   chrono = { version = "0.4", features = ["serde"] }
//!   futures-util = "0.3"
//!   thiserror = "2"

use std::sync::Arc;
use std::time::Duration;

use chrono::Utc;
use serde::Serialize;
use tauri::{AppHandle, Emitter, ipc::Channel, Manager};
use tokio::sync::Mutex;

// ──────────────────────────────────────────────
// Event Payload Structs
// ──────────────────────────────────────────────

/// Status of an individual cell in the grid.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub enum CellStatus {
    Empty,
    Editing,
    Generating,
    Generated,
    Failed,
}

/// A single cell update event — emitted when an LLM response is received
/// for a specific cell.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CellUpdateData {
    pub grid_id: String,
    pub row: usize,
    pub col_key: String,
    /// The structured/parsed value extracted from the LLM output.
    pub value: String,
    /// The raw LLM response text before parsing.
    pub raw_value: String,
    /// Status of this cell after generation.
    pub status: CellStatus,
    /// Token usage for this single cell's LLM call.
    pub tokens_used: Option<u32>,
    /// Duration of this single cell's LLM call in milliseconds.
    pub duration_ms: Option<u64>,
    /// Optional error message if status is Failed.
    pub error: Option<String>,
}

/// Progress event — sent to report overall generation progress.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProgressData {
    pub task_id: String,
    pub grid_id: String,
    pub completed: usize,
    pub total: usize,
    /// Human-readable description of the current cell being processed.
    pub current_cell: Option<String>,
    /// Total tokens consumed across all completed cells so far.
    pub total_tokens_used: u64,
    /// Estimated cost in USD so far.
    pub estimated_cost: Option<f64>,
}

/// Completion event — sent when all cells in the task have been processed.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CompleteData {
    pub task_id: String,
    pub grid_id: String,
    pub total_cells: usize,
    pub successful: usize,
    pub failed: usize,
    pub total_duration_ms: u64,
    pub total_tokens_used: u64,
    pub estimated_cost: Option<f64>,
    pub completed_at: String,
}

/// Error event — sent when a cell generation fails or the task is cancelled.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ErrorData {
    pub task_id: String,
    pub grid_id: String,
    /// Row of the cell that failed, if applicable.
    pub row: Option<usize>,
    /// Column key of the cell that failed, if applicable.
    pub col_key: Option<String>,
    /// Human-readable error message.
    pub message: String,
    /// Machine-readable error kind for frontend handling.
    pub error_kind: ErrorKind,
}

/// Categorised error kinds for frontend branching.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub enum ErrorKind {
    LlmError,
    RateLimited,
    Timeout,
    InvalidResponse,
    Cancelled,
    Internal,
}

impl ErrorKind {
    fn as_str(&self) -> &'static str {
        match self {
            Self::LlmError => "llmError",
            Self::RateLimited => "rateLimited",
            Self::Timeout => "timeout",
            Self::InvalidResponse => "invalidResponse",
            Self::Cancelled => "cancelled",
            Self::Internal => "internal",
        }
    }
}

/// Batch of cell updates — used when batching strategy is enabled.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BatchCellUpdateData {
    pub grid_id: String,
    pub cells: Vec<CellUpdateData>,
}

/// Global notification payload — lightweight, emitted via the event system
/// to notify other components of a cell state change.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CellUpdatedNotification {
    pub grid_id: String,
    pub row: usize,
    pub col_key: String,
    pub status: String,
}

/// Global notification for generation completion.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GenerationCompleteNotification {
    pub task_id: String,
    pub grid_id: String,
    pub status: String,
    pub summary: String,
}

// ──────────────────────────────────────────────
// Unified Channel Event Enum
// ──────────────────────────────────────────────

/// Tagged union enum for streaming generation events via Channel.
///
/// Frontend receives this as a discriminated union on the `event` field:
/// ```typescript
/// type GenerationStreamEvent =
///   | { event: 'cellUpdate'; data: CellUpdateData }
///   | { event: 'batchCellUpdate'; data: BatchCellUpdateData }
///   | { event: 'progress'; data: ProgressData }
///   | { event: 'complete'; data: CompleteData }
///   | { event: 'error'; data: ErrorData };
/// ```
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase", tag = "event", content = "data")]
pub enum GenerationStreamEvent {
    CellUpdate(CellUpdateData),
    BatchCellUpdate(BatchCellUpdateData),
    Progress(ProgressData),
    Complete(CompleteData),
    Error(ErrorData),
}

// ──────────────────────────────────────────────
// Emission Strategy Configuration
// ──────────────────────────────────────────────

/// Strategy for emitting cell update events to the frontend.
///
/// Controls the latency-vs-throughput tradeoff for cell streaming.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum EmissionStrategy {
    /// Emit every cell update immediately as it completes.
    /// Best for small grids (< 50 cells) where real-time UX is paramount.
    PerCell,

    /// Emit cell updates in batches of the given size.
    /// Best for medium grids (50–500 cells) to reduce IPC overhead.
    Batch(usize),

    /// Emit cell updates when either the batch size is reached OR
    /// the time interval has elapsed — whichever comes first.
    /// Best for large grids (> 500 cells) where LLM latency varies.
    Adaptive {
        batch_size: usize,
        max_interval_ms: u64,
    },
}

impl Default for EmissionStrategy {
    fn default() -> Self {
        Self::PerCell
    }
}

// ──────────────────────────────────────────────
// Progress Tracker
// ──────────────────────────────────────────────

/// Tracks cumulative progress across a generation task.
#[derive(Debug, Clone)]
pub struct ProgressTracker {
    pub task_id: String,
    pub grid_id: String,
    pub total: usize,
    pub completed: usize,
    pub successful: usize,
    pub failed: usize,
    pub total_tokens_used: u64,
    pub total_duration_ms: u64,
    pub start_time: std::time::Instant,
    last_notification_time: std::time::Instant,
}

impl ProgressTracker {
    pub fn new(task_id: String, grid_id: String, total: usize) -> Self {
        let now = std::time::Instant::now();
        Self {
            task_id,
            grid_id,
            total,
            completed: 0,
            successful: 0,
            failed: 0,
            total_tokens_used: 0,
            total_duration_ms: 0,
            start_time: now,
            last_notification_time: now,
        }
    }

    /// Record a successful cell generation.
    pub fn record_success(&mut self, cell_duration_ms: u64, tokens_used: u32) {
        self.completed += 1;
        self.successful += 1;
        self.total_tokens_used += tokens_used as u64;
        self.total_duration_ms += cell_duration_ms;
    }

    /// Record a failed cell generation.
    pub fn record_failure(&mut self) {
        self.completed += 1;
        self.failed += 1;
    }

    /// Check if we should send a progress notification (throttled at most every 150ms).
    pub fn should_notify_progress(&mut self) -> bool {
        let now = std::time::Instant::now();
        if now.duration_since(self.last_notification_time) >= Duration::from_millis(150) {
            self.last_notification_time = now;
            true
        } else {
            false
        }
    }

    /// Build a ProgressData struct from current state.
    pub fn to_progress(&self, current_cell: Option<String>) -> ProgressData {
        ProgressData {
            task_id: self.task_id.clone(),
            grid_id: self.grid_id.clone(),
            completed: self.completed,
            total: self.total,
            current_cell,
            total_tokens_used: self.total_tokens_used,
            estimated_cost: self.estimate_cost(),
        }
    }

    /// Build a CompleteData struct from final state.
    pub fn to_complete(&self) -> CompleteData {
        CompleteData {
            task_id: self.task_id.clone(),
            grid_id: self.grid_id.clone(),
            total_cells: self.total,
            successful: self.successful,
            failed: self.failed,
            total_duration_ms: self.start_time.elapsed().as_millis() as u64,
            total_tokens_used: self.total_tokens_used,
            estimated_cost: self.estimate_cost(),
            completed_at: Utc::now().to_rfc3339(),
        }
    }

    /// Rough cost estimation based on token usage.
    fn estimate_cost(&self) -> Option<f64> {
        // Estimate using GPT-4o pricing: $2.50 / 1M input tokens, $10.00 / 1M output tokens
        // This is a rough estimate; make configurable in production.
        const INPUT_COST_PER_TOKEN: f64 = 2.50 / 1_000_000.0;
        const OUTPUT_COST_PER_TOKEN: f64 = 10.00 / 1_000_000.0;
        let total = self.total_tokens_used as f64;
        // Approximate: assume 40% input, 60% output tokens
        let cost = total * (0.4 * INPUT_COST_PER_TOKEN + 0.6 * OUTPUT_COST_PER_TOKEN);
        Some(cost)
    }

    /// Total elapsed time in milliseconds since start.
    pub fn elapsed_ms(&self) -> u64 {
        self.start_time.elapsed().as_millis() as u64
    }
}

// ──────────────────────────────────────────────
// StreamingManager
// ──────────────────────────────────────────────

/// Coordinates batch execution, progress tracking, and event emission
/// for LLM-powered cell generation.
///
/// # Architecture
///
/// ```text
/// StreamingManager
/// ├── BatchExecutor (concurrency control via semaphore)
/// ├── ProgressTracker (tokens, cost, counts)
/// ├── ChannelEmitter (on_event.send — fast, ordered)
/// └── EventEmitter (app.emit — global notifications)
/// ```
pub struct StreamingManager {
    /// The Tauri app handle for global event emission.
    app: AppHandle,
    /// The streaming channel to the command caller.
    channel: Channel<GenerationStreamEvent>,
    /// Emission strategy configuration.
    strategy: EmissionStrategy,
    /// Progress tracker for this generation task.
    progress: Arc<Mutex<ProgressTracker>>,
    /// Accumulated cell updates for batched emission.
    batch_buffer: Arc<Mutex<Vec<CellUpdateData>>>,
}

impl StreamingManager {
    /// Create a new StreamingManager.
    ///
    /// - `app`: AppHandle for global event emission
    /// - `channel`: Channel for streaming to the command caller
    /// - `strategy`: Emission strategy (PerCell, Batch, Adaptive)
    /// - `task_id`: Unique identifier for this generation task
    /// - `grid_id`: The grid being processed
    /// - `total`: Total number of cells to generate
    pub fn new(
        app: AppHandle,
        channel: Channel<GenerationStreamEvent>,
        strategy: EmissionStrategy,
        task_id: String,
        grid_id: String,
        total: usize,
    ) -> Self {
        Self {
            app,
            channel,
            strategy,
            progress: Arc::new(Mutex::new(ProgressTracker::new(task_id, grid_id, total))),
            batch_buffer: Arc::new(Mutex::new(Vec::new())),
        }
    }

    /// Emit a single cell update event.
    ///
    /// Delegates to the configured strategy:
    /// - `PerCell`: emits immediately via channel
    /// - `Batch(N)`: accumulates, flushes when batch is full
    /// - `Adaptive`: accumulates, flushes when batch is full (caller must also
    ///   call `flush_batch()` on a timer)
    pub async fn emit_cell_update(&self, data: CellUpdateData) {
        match self.strategy {
            EmissionStrategy::PerCell => {
                let _ = self
                    .channel
                    .send(GenerationStreamEvent::CellUpdate(data));
            }
            EmissionStrategy::Batch(batch_size) | EmissionStrategy::Adaptive { batch_size, .. } => {
                let mut buffer = self.batch_buffer.lock().await;
                buffer.push(data);
                if buffer.len() >= batch_size {
                    let batch = buffer.drain(..).collect();
                    let _ = self
                        .channel
                        .send(GenerationStreamEvent::BatchCellUpdate(
                            BatchCellUpdateData {
                                grid_id: self.grid_id().await,
                                cells: batch,
                            },
                        ));
                }
            }
        }
    }

    /// Force-flush any accumulated batch buffer.
    ///
    /// Call this after each cell even in batch mode to ensure the last
    /// partial batch is sent. For Adaptive mode, call this on a timer.
    pub async fn flush_batch(&self) {
        let mut buffer = self.batch_buffer.lock().await;
        if !buffer.is_empty() {
            let batch = buffer.drain(..).collect();
            let _ = self
                .channel
                .send(GenerationStreamEvent::BatchCellUpdate(
                    BatchCellUpdateData {
                        grid_id: self.grid_id().await,
                        cells: batch,
                    },
                ));
        }
    }

    /// Emit a progress event via the channel.
    ///
    /// Also sends a global notification event `hagrid:generation-progress`.
    /// Internal throttling ensures progress isn't sent more than once per 150ms.
    pub async fn emit_progress(&self, current_cell: Option<String>) {
        let should_send = {
            let mut progress = self.progress.lock().await;
            progress.should_notify_progress()
        };

        if should_send {
            let progress_data = {
                let progress = self.progress.lock().await;
                progress.to_progress(current_cell)
            };

            // Send via channel (to caller)
            let _ = self
                .channel
                .send(GenerationStreamEvent::Progress(progress_data.clone()));

            // Send global notification (to all listeners)
            let _ = self.app.emit(
                "hagrid:generation-progress",
                &progress_data,
            );
        }
    }

    /// Emit a completion event both via channel (to caller) and
    /// global event (to all listeners).
    pub async fn emit_complete(&self) {
        // Flush any remaining batched cells
        self.flush_batch().await;

        let complete_data = {
            let progress = self.progress.lock().await;
            progress.to_complete()
        };

        // Send via channel
        let _ = self
            .channel
            .send(GenerationStreamEvent::Complete(complete_data.clone()));

        // Send global notification
        let _ = self.app.emit(
            "hagrid:generation-complete",
            GenerationCompleteNotification {
                task_id: complete_data.task_id.clone(),
                grid_id: complete_data.grid_id.clone(),
                status: if complete_data.failed == 0 {
                    "completed".into()
                } else {
                    "completed_with_errors".into()
                },
                summary: format!(
                    "Generated {} of {} cells ({} failed)",
                    complete_data.successful,
                    complete_data.total_cells,
                    complete_data.failed,
                ),
            },
        );
    }

    /// Emit an error event via the channel.
    ///
    /// Also sends a global `hagrid:cell-updated` notification if row/col are known.
    pub async fn emit_error(&self, row: Option<usize>, col_key: Option<String>, message: String, kind: ErrorKind) {
        let task_id;
        let grid_id;

        {
            let progress = self.progress.lock().await;
            task_id = progress.task_id.clone();
            grid_id = progress.grid_id.clone();
        }

        let error_data = ErrorData {
            task_id,
            grid_id: grid_id.clone(),
            row,
            col_key: col_key.clone(),
            message,
            error_kind: kind,
        };

        // Send via channel
        let _ = self
            .channel
            .send(GenerationStreamEvent::Error(error_data));

        // Send global cell notification if coordinates known
        if let (Some(r), Some(c)) = (row, col_key) {
            let _ = self.app.emit(
                "hagrid:cell-updated",
                CellUpdatedNotification {
                    grid_id,
                    row: r,
                    col_key: c,
                    status: "failed".into(),
                },
            );
        }
    }

    /// Record a successful cell generation in the progress tracker.
    pub async fn record_success(&self, cell_duration_ms: u64, tokens_used: u32) {
        let mut progress = self.progress.lock().await;
        progress.record_success(cell_duration_ms, tokens_used);
    }

    /// Record a failed cell generation in the progress tracker.
    pub async fn record_failure(&self) {
        let mut progress = self.progress.lock().await;
        progress.record_failure();
    }

    /// Get the current progress data.
    pub async fn progress_data(&self) -> ProgressData {
        let progress = self.progress.lock().await;
        progress.to_progress(None)
    }

    /// Get the grid ID from progress tracker.
    async fn grid_id(&self) -> String {
        let progress = self.progress.lock().await;
        progress.grid_id.clone()
    }
}

// ──────────────────────────────────────────────
// Configurable Generation Parameters
// ──────────────────────────────────────────────

/// Configuration for a cell generation run.
#[derive(Debug, Clone)]
pub struct GenerationConfig {
    /// Max number of concurrent LLM API calls.
    pub max_concurrency: usize,
    /// Emission strategy for cell updates.
    pub emission_strategy: EmissionStrategy,
    /// Model name/ID to use for generation.
    pub model: String,
    /// Temperature for LLM sampling.
    pub temperature: f64,
    /// Max tokens per LLM response.
    pub max_tokens: u32,
    /// Whether to abort on first error (default: false — continue on error).
    pub abort_on_error: bool,
}

impl Default for GenerationConfig {
    fn default() -> Self {
        Self {
            max_concurrency: 5,
            emission_strategy: EmissionStrategy::PerCell,
            model: "gpt-4o".into(),
            temperature: 0.3,
            max_tokens: 1024,
            abort_on_error: false,
        }
    }
}

// ──────────────────────────────────────────────
// Helper: Token Counting & Cost Estimation
// ──────────────────────────────────────────────

/// Estimate token count from text (rough approximation: 1 token ≈ 4 chars).
pub fn estimate_tokens(text: &str) -> u32 {
    (text.len() / 4).max(1) as u32
}

/// Estimate cost for a given number of tokens and model.
pub fn estimate_cost(tokens_used: u64, model: &str) -> f64 {
    match model {
        "gpt-4o" | "gpt-4o-mini" | _ => {
            // GPT-4o pricing
            const INPUT_COST_PER_TOKEN: f64 = 2.50 / 1_000_000.0;
            const OUTPUT_COST_PER_TOKEN: f64 = 10.00 / 1_000_000.0;
            let total = tokens_used as f64;
            total * (0.4 * INPUT_COST_PER_TOKEN + 0.6 * OUTPUT_COST_PER_TOKEN)
        }
    }
}

// ──────────────────────────────────────────────
// Example: Full Generation Flow
// ──────────────────────────────────────────────

/// Example of how to use StreamingManager in a Tauri command.
///
/// This demonstrates the full flow:
/// 1. Create StreamingManager
/// 2. Send initial progress
/// 3. For each cell: call LLM, emit result via manager
/// 4. Send final progress + complete
///
/// ```ignore
/// use tauri::ipc::Channel;
///
/// #[tauri::command]
/// pub async fn generate_cells(
///     state: State<'_, AppState>,
///     app: AppHandle,
///     grid_id: String,
///     rows: Vec<usize>,
///     columns: Vec<String>,
///     prompt: String,
///     on_event: Channel<GenerationStreamEvent>,
/// ) -> Result<String, String> {
///     let total = rows.len() * columns.len();
///     let task_id = uuid::Uuid::new_v4().to_string();
///
///     // Create streaming manager with per-cell strategy
///     let manager = StreamingManager::new(
///         app,
///         on_event,
///         EmissionStrategy::PerCell,
///         task_id.clone(),
///         grid_id.clone(),
///         total,
///     );
///
///     // Send initial progress
///     manager.emit_progress(None).await;
///
///     // Process each cell
///     for &row in &rows {
///         for col in &columns {
///             // Check cancellation logic here...
///
///             let start = std::time::Instant::now();
///
///             // Call LLM (replace with actual API call)
///             let result = llm_call(&prompt, row, col).await;
///
///             match result {
///                 Ok(value) => {
///                     let duration = start.elapsed().as_millis() as u64;
///                     let tokens = estimate_tokens(&value);
///
///                     manager.emit_cell_update(CellUpdateData {
///                         grid_id: grid_id.clone(),
///                         row,
///                         col_key: col.clone(),
///                         value: value.clone(),
///                         raw_value: value,
///                         status: CellStatus::Generated,
///                         tokens_used: Some(tokens),
///                         duration_ms: Some(duration),
///                         error: None,
///                     }).await;
///
///                     manager.record_success(duration, tokens).await;
///                 }
///                 Err(e) => {
///                     manager.record_failure().await;
///                     manager.emit_error(
///                         Some(row),
///                         Some(col.clone()),
///                         e,
///                         ErrorKind::LlmError,
///                     ).await;
///
///                     if config.abort_on_error {
///                         break;
///                     }
///                 }
///             }
///
///             manager.emit_progress(Some(format!("Row {}, Col '{}'", row, col))).await;
///         }
///     }
///
///     // Flush any remaining batched cells
///     manager.flush_batch().await;
///
///     // Send final progress
///     manager.emit_progress(None).await;
///
///     // Send completion
///     manager.emit_complete().await;
///
///     Ok(task_id)
/// }
/// ```
///
/// For the frontend Channel usage:
/// ```typescript
/// import { invoke, Channel } from '@tauri-apps/api/core';
///
/// const onEvent = new Channel<GenerationStreamEvent>();
/// onEvent.onmessage = (msg) => {
///   switch (msg.event) {
///     case 'cellUpdate':
///     case 'batchCellUpdate':
///     case 'progress':
///     case 'complete':
///     case 'error':
///   }
/// };
///
/// const taskId = await invoke('generate_cells', {
///   gridId, rows, columns, prompt, onEvent,
/// });
/// ```

// ──────────────────────────────────────────────
// Tests
// ──────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_progress_tracker_new() {
        let tracker = ProgressTracker::new(
            "task-1".into(),
            "grid-1".into(),
            100,
        );
        assert_eq!(tracker.total, 100);
        assert_eq!(tracker.completed, 0);
        assert_eq!(tracker.successful, 0);
        assert_eq!(tracker.failed, 0);
        assert_eq!(tracker.total_tokens_used, 0);
    }

    #[test]
    fn test_progress_tracker_record_success() {
        let mut tracker = ProgressTracker::new(
            "task-1".into(),
            "grid-1".into(),
            10,
        );
        tracker.record_success(100, 50);
        assert_eq!(tracker.completed, 1);
        assert_eq!(tracker.successful, 1);
        assert_eq!(tracker.failed, 0);
        assert_eq!(tracker.total_tokens_used, 50);
        assert_eq!(tracker.total_duration_ms, 100);
    }

    #[test]
    fn test_progress_tracker_record_failure() {
        let mut tracker = ProgressTracker::new(
            "task-1".into(),
            "grid-1".into(),
            10,
        );
        tracker.record_failure();
        assert_eq!(tracker.completed, 1);
        assert_eq!(tracker.successful, 0);
        assert_eq!(tracker.failed, 1);
    }

    #[test]
    fn test_progress_tracker_mixed() {
        let mut tracker = ProgressTracker::new(
            "task-1".into(),
            "grid-1".into(),
            10,
        );
        tracker.record_success(50, 30);
        tracker.record_success(75, 45);
        tracker.record_failure();
        tracker.record_success(60, 20);

        assert_eq!(tracker.completed, 4);
        assert_eq!(tracker.successful, 3);
        assert_eq!(tracker.failed, 1);
        assert_eq!(tracker.total_tokens_used, 95);
        assert_eq!(tracker.total_duration_ms, 185);
    }

    #[test]
    fn test_progress_to_progress() {
        let tracker = ProgressTracker::new(
            "task-1".into(),
            "grid-1".into(),
            50,
        );
        let progress = tracker.to_progress(Some("Row 5, Col 'email'".into()));
        assert_eq!(progress.task_id, "task-1");
        assert_eq!(progress.grid_id, "grid-1");
        assert_eq!(progress.completed, 0);
        assert_eq!(progress.total, 50);
        assert_eq!(progress.current_cell, Some("Row 5, Col 'email'".into()));
    }

    #[test]
    fn test_progress_to_complete() {
        let mut tracker = ProgressTracker::new(
            "task-1".into(),
            "grid-1".into(),
            10,
        );
        tracker.record_success(100, 50);
        tracker.record_success(200, 75);
        tracker.record_failure();

        let complete = tracker.to_complete();
        assert_eq!(complete.task_id, "task-1");
        assert_eq!(complete.total_cells, 10);
        assert_eq!(complete.successful, 2);
        assert_eq!(complete.failed, 1);
        assert!(complete.total_duration_ms > 0);
        // completed_at should be non-empty ISO 8601
        assert!(complete.completed_at.contains('T'));
    }

    #[test]
    fn test_estimate_tokens() {
        assert_eq!(estimate_tokens("hello"), 1);
        assert_eq!(estimate_tokens("A longer sentence with more words in it"), 10);
    }

    #[test]
    fn test_estimate_cost() {
        let cost = estimate_cost(1000, "gpt-4o");
        assert!(cost > 0.0);
        assert!(cost < 1.0); // 1000 tokens should cost less than $1
    }

    #[test]
    fn test_emission_strategy_default() {
        let strategy = EmissionStrategy::default();
        assert_eq!(strategy, EmissionStrategy::PerCell);
    }

    #[test]
    fn test_emission_strategy_batch_sizes() {
        match EmissionStrategy::Batch(10) {
            EmissionStrategy::Batch(size) => assert_eq!(size, 10),
            _ => panic!("Expected Batch variant"),
        }
        match EmissionStrategy::Adaptive { batch_size: 20, max_interval_ms: 200 } {
            EmissionStrategy::Adaptive { batch_size, max_interval_ms } => {
                assert_eq!(batch_size, 20);
                assert_eq!(max_interval_ms, 200);
            }
            _ => panic!("Expected Adaptive variant"),
        }
    }

    #[test]
    fn test_error_kind_as_str() {
        assert_eq!(ErrorKind::LlmError.as_str(), "llmError");
        assert_eq!(ErrorKind::Cancelled.as_str(), "cancelled");
        assert_eq!(ErrorKind::RateLimited.as_str(), "rateLimited");
    }

    #[test]
    fn test_generation_config_default() {
        let config = GenerationConfig::default();
        assert_eq!(config.max_concurrency, 5);
        assert_eq!(config.emission_strategy, EmissionStrategy::PerCell);
        assert_eq!(config.model, "gpt-4o");
        assert_eq!(config.temperature, 0.3);
        assert_eq!(config.max_tokens, 1024);
        assert!(!config.abort_on_error);
    }

    #[test]
    fn test_cell_update_data_serialization() {
        let data = CellUpdateData {
            grid_id: "grid-1".into(),
            row: 0,
            col_key: "name".into(),
            value: "Harry".into(),
            raw_value: "The name is Harry".into(),
            status: CellStatus::Generated,
            tokens_used: Some(10),
            duration_ms: Some(500),
            error: None,
        };

        let json = serde_json::to_value(&data).unwrap();
        assert_eq!(json["gridId"], "grid-1");
        assert_eq!(json["row"], 0);
        assert_eq!(json["colKey"], "name");
        assert_eq!(json["value"], "Harry");
        assert_eq!(json["status"], "generated");

        // Verify camelCase rename
        assert!(json.get("grid_id").is_none());
        assert!(json.get("col_key").is_none());
        assert!(json.get("rawValue").is_some());
        assert!(json.get("tokensUsed").is_some());
    }

    #[test]
    fn test_stream_event_tagged_union() {
        let event = GenerationStreamEvent::Progress(ProgressData {
            task_id: "t1".into(),
            grid_id: "g1".into(),
            completed: 5,
            total: 10,
            current_cell: None,
            total_tokens_used: 100,
            estimated_cost: Some(0.0025),
        });

        let json = serde_json::to_value(&event).unwrap();
        assert_eq!(json["event"], "progress");
        assert_eq!(json["data"]["completed"], 5);
        assert_eq!(json["data"]["total"], 10);
    }

    #[test]
    fn test_complete_notification() {
        let notification = GenerationCompleteNotification {
            task_id: "t1".into(),
            grid_id: "g1".into(),
            status: "completed_with_errors".into(),
            summary: "Generated 8 of 10 cells (2 failed)".into(),
        };

        let json = serde_json::to_value(&notification).unwrap();
        assert_eq!(json["taskId"], "t1");
        assert_eq!(json["summary"], "Generated 8 of 10 cells (2 failed)");
    }

    #[test]
    fn test_cell_updated_notification() {
        let notification = CellUpdatedNotification {
            grid_id: "g1".into(),
            row: 3,
            col_key: "email".into(),
            status: "generated".into(),
        };

        let json = serde_json::to_value(&notification).unwrap();
        assert_eq!(json["row"], 3);
        assert_eq!(json["colKey"], "email");
        assert_eq!(json["status"], "generated");
    }

    #[test]
    fn test_batch_cell_update_data() {
        let batch = BatchCellUpdateData {
            grid_id: "g1".into(),
            cells: vec![
                CellUpdateData {
                    grid_id: "g1".into(),
                    row: 0,
                    col_key: "name".into(),
                    value: "Alice".into(),
                    raw_value: "Alice".into(),
                    status: CellStatus::Generated,
                    tokens_used: None,
                    duration_ms: None,
                    error: None,
                },
                CellUpdateData {
                    grid_id: "g1".into(),
                    row: 1,
                    col_key: "name".into(),
                    value: "Bob".into(),
                    raw_value: "Bob".into(),
                    status: CellStatus::Generated,
                    tokens_used: None,
                    duration_ms: None,
                    error: None,
                },
            ],
        };

        let json = serde_json::to_value(&batch).unwrap();
        assert_eq!(json["gridId"], "g1");
        assert_eq!(json["cells"].as_array().unwrap().len(), 2);
        assert_eq!(json["cells"][0]["row"], 0);
        assert_eq!(json["cells"][1]["row"], 1);
    }

    #[test]
    fn test_error_data_serialization() {
        let error = ErrorData {
            task_id: "t1".into(),
            grid_id: "g1".into(),
            row: Some(5),
            col_key: Some("email".into()),
            message: "LLM returned invalid JSON".into(),
            error_kind: ErrorKind::InvalidResponse,
        };

        let json = serde_json::to_value(&error).unwrap();
        assert_eq!(json["row"], 5);
        assert_eq!(json["colKey"], "email");
        assert_eq!(json["errorKind"], "invalidResponse");
    }
}
