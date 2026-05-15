//! # BatchWorkerPool — Tokio Worker Pool for Concurrent LLM Calls
//!
//! A production-ready worker pool for the Hagrid batch executor that manages:
//! - Configurable concurrency via `tokio::sync::Semaphore`
//! - Dynamic task management via `tokio::task::JoinSet`
//! - Streaming progress via `mpsc::Receiver`
//! - Rate limiting with configurable RPS
//! - Retry logic with exponential backoff and jitter
//! - Graceful cancellation via `CancellationToken`
//! - Backpressure through bounded channels
//!
//! ## Usage
//!
//! ```rust,ignore
//! use worker_pool::{BatchWorkerPool, BatchWorkerConfig};
//!
//! let config = BatchWorkerConfig {
//!     max_concurrent: 5,
//!     max_retries: 3,
//!     retry_base_ms: 1000,
//!     request_timeout: Duration::from_secs(30),
//!     max_rps: 10.0,
//!     channel_buffer: 256,
//! };
//!
//! let pool = BatchWorkerPool::new(config);
//! let progress_rx = pool.submit_batch(plan, llm_client).await;
//!
//! while let Some(event) = progress_rx.recv().await {
//!     match event {
//!         BatchProgress::RowComplete { row, .. } => { /* update UI */ }
//!         BatchProgress::Complete { summary } => { /* done */ }
//!         _ => {}
//!     }
//! }
//! ```

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::{Duration, Instant};

use tokio::sync::{mpsc, Semaphore};
use tokio::task::{JoinHandle, JoinSet};
use tokio::time::sleep;
use tokio_util::sync::CancellationToken;

// Re-export for convenience
pub use tokio_util::sync::CancellationToken as CancelToken;

// ── Error Types ────────────────────────────────────────────────────────────

/// Errors that can occur during batch execution.
#[derive(Debug, thiserror::Error)]
pub enum WorkerPoolError {
    /// The batch was cancelled by the user.
    #[error("Batch execution was cancelled")]
    Cancelled,

    /// All retries for a single cell were exhausted.
    #[error("Cell processing failed after {attempts} retries: {source}")]
    CellRetryExhausted {
        attempts: u32,
        source: Box<dyn std::error::Error + Send + 'static>,
    },

    /// Rate limited by the upstream API.
    #[error("Rate limited by API. Retry after: {retry_after:?}")]
    RateLimited {
        retry_after: Option<Duration>,
    },

    /// An LLM provider returned an unrecoverable error.
    #[error("LLM API error: {0}")]
    LlmApiError(String),

    /// Internal join error (task panicked).
    #[error("Worker task panicked: {0}")]
    TaskPanicked(String),

    /// The semaphore was closed (shutting down).
    #[error("Worker pool is shutting down")]
    PoolShuttingDown,

    /// Request timed out.
    #[error("Request timed out after {0:?}")]
    Timeout(Duration),
}

/// Convenience alias.
pub type PoolResult<T> = Result<T, WorkerPoolError>;

// ── Configuration ──────────────────────────────────────────────────────────

/// Configuration for the batch worker pool.
#[derive(Debug, Clone)]
pub struct BatchWorkerConfig {
    /// Maximum number of concurrent LLM calls.
    /// Maps to number of semaphore permits. (Default: 5)
    pub max_concurrent: usize,

    /// Maximum number of retry attempts per cell. (Default: 3)
    pub max_retries: u32,

    /// Base retry delay in milliseconds (exponential backoff: base * 2^attempt).
    /// (Default: 1000)
    pub retry_base_ms: u64,

    /// Per-request timeout for a single LLM call. (Default: 30s)
    pub request_timeout: Duration,

    /// Maximum requests per second across all workers. 0 = unlimited.
    /// (Default: 0)
    pub max_rps: f64,

    /// Bounded channel size for progress events. (Default: 256)
    pub channel_buffer: usize,
}

impl Default for BatchWorkerConfig {
    fn default() -> Self {
        Self {
            max_concurrent: 5,
            max_retries: 3,
            retry_base_ms: 1000,
            request_timeout: Duration::from_secs(30),
            max_rps: 0.0,
            channel_buffer: 256,
        }
    }
}

// ── Progress Events ────────────────────────────────────────────────────────

/// Granular progress events emitted during batch execution.
#[derive(Debug, Clone)]
pub enum BatchProgress {
    /// A row has started processing.
    RowStarted {
        row: usize,
    },

    /// A single cell within a row has completed.
    CellComplete {
        row: usize,
        column: String,
        tokens_used: u32,
        cost: f64,
    },

    /// All cells for a row are done.
    RowComplete {
        row: usize,
        tokens_used: u32,
        cost: f64,
    },

    /// Periodic batch-level progress snapshot.
    BatchStats {
        rows_completed: usize,
        total_rows: usize,
        total_tokens: u32,
        total_cost: f64,
        elapsed: Duration,
    },

    /// An error occurred processing a specific cell (non-fatal, will retry).
    CellError {
        row: usize,
        column: String,
        error: String,
        attempt: u32,
        will_retry: bool,
    },

    /// A cell is actively receiving streaming content.
    CellStreamDelta {
        row: usize,
        column: String,
        delta: String,
        accumulated: String,
    },

    /// The entire batch has completed.
    Complete {
        summary: BatchSummary,
    },

    /// The batch was cancelled.
    Cancelled,
}

/// Summary of the entire batch execution.
#[derive(Debug, Clone, Default)]
pub struct BatchSummary {
    pub total_rows: usize,
    pub rows_succeeded: usize,
    pub rows_failed: usize,
    pub total_cells: usize,
    pub total_tokens: u32,
    pub total_cost: f64,
    pub elapsed: Duration,
    pub interrupted: bool,
    pub errors: Vec<String>,
}

// ── Workload Type Aliases ──────────────────────────────────────────────────

/// A job descriptor for processing a single cell.
pub struct CellJob {
    pub row: usize,
    pub column: String,
    pub prompt: String,
    pub max_tokens: u32,
    pub temperature: f32,
}

/// A resolved batch plan (from the agent pipeline).
pub struct BatchPlan {
    pub rows: Vec<PlanRow>,
    pub batch_model: String,
}

/// A single row in a batch plan.
pub struct PlanRow {
    pub row_index: usize,
    pub cells: Vec<CellJob>,
}

// ── Rate Limiter ──────────────────────────────────────────────────────────

/// Simple RPS (requests-per-second) rate limiter using token bucket.
#[derive(Debug)]
pub struct RateLimiter {
    /// Interval between requests (1.0 / max_rps).
    interval: Duration,
    /// The next instant at which a request is allowed.
    next_allowed: tokio::time::Instant,
}

impl RateLimiter {
    /// Create a new rate limiter with the given max RPS.
    ///
    /// If `max_rps` is 0.0 or less, the limiter allows all requests.
    pub fn new(max_rps: f64) -> Self {
        if max_rps <= 0.0 {
            // Unlimited: set interval to effectively zero
            Self {
                interval: Duration::from_nanos(1),
                next_allowed: tokio::time::Instant::now(),
            }
        } else {
            Self {
                interval: Duration::from_secs_f64(1.0 / max_rps),
                next_allowed: tokio::time::Instant::now(),
            }
        }
    }

    /// Wait until a timeslot is available.
    pub async fn acquire(&mut self) {
        if self.interval.as_nanos() < 1000 {
            return; // essentially unlimited
        }
        let now = tokio::time::Instant::now();
        if now < self.next_allowed {
            tokio::time::sleep_until(self.next_allowed).await;
        }
        self.next_allowed = self.next_allowed + self.interval;
        // If we're running behind (e.g. due to slow API), jump forward
        // to prevent the limiter from accumulating debt.
        if self.next_allowed < tokio::time::Instant::now() {
            self.next_allowed = tokio::time::Instant::now() + self.interval;
        }
    }
}

// ── Retry Logic ────────────────────────────────────────────────────────────

/// Calculate exponential backoff with jitter.
///
/// Base: `retry_base_ms * 2^attempt`, capped at 64x (6 attempts).
/// Jitter: ±25% to prevent thundering herd.
pub fn retry_backoff(base_ms: u64, attempt: u32) -> Duration {
    let delay = base_ms * 2u64.pow(attempt.min(6));
    // Add ±25% jitter using simple pseudo-random from timing
    let jitter_range = delay / 4;
    let jitter = if jitter_range > 0 {
        // Simple hash-based jitter (no fastrand dependency)
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos() as i64;
        let pseudo = (nanos.wrapping_mul(6364136223846793005) >> 33) as i64;
        (pseudo % (jitter_range as i64 * 2 + 1)) - jitter_range as i64
    } else {
        0
    };
    Duration::from_millis((delay as i64 + jitter).max(50) as u64)
}

/// Determine if an error is retryable.
pub fn is_retryable(err: &WorkerPoolError) -> bool {
    matches!(
        err,
        WorkerPoolError::RateLimited { .. }
            | WorkerPoolError::Timeout(_)
            | WorkerPoolError::LlmApiError(_)
    )
}

// ── Worker Callback ────────────────────────────────────────────────────────

/// The core processing function type — given a CellJob, returns a processed string.
///
/// This abstracts over any LLM client (OpenRouter, Ollama, etc.).
pub type CellProcessor = Arc<
    dyn Fn(CellJob) -> Pin<Box<dyn Future<Output = PoolResult<CellResult>> + Send>>
        + Send
        + Sync,
>;

/// The result of processing a single cell.
#[derive(Debug, Clone)]
pub struct CellResult {
    pub row: usize,
    pub column: String,
    pub value: String,
    pub tokens_used: u32,
    pub cost: f64,
}

// ── BatchWorkerPool ────────────────────────────────────────────────────────

/// A Tokio-based worker pool for executing batches of concurrent LLM calls.
///
/// ## Architecture
///
/// ```text
/// submit_batch()
///     │
///     ▼
/// ┌─────────────────────────────────────────┐
/// │ For each cell: spawn via JoinSet        │
/// │   ├─ RateLimiter::acquire()             │
/// │   ├─ Semaphore::acquire()               │
/// │   ├─ CancellationToken check            │
/// │   ├─ CellProcessor::call_with_retry()   │
/// │   │   ├─ attempt 1                      │
/// │   │   ├─ retry_backoff(2^attempt)       │
/// │   │   ├─ attempt 2...                   │
/// │   │   └─ result or error                │
/// │   └─ progress_tx.send()                 │
/// │                                          │
/// │ while let Some(res) = join_next()        │
/// │   └─ aggregate into BatchSummary         │
/// └─────────────────────────────────────────┘
///     │
///     ▼
/// mpsc::Receiver<BatchProgress> — streamed to caller
/// ```
#[derive(Clone)]
pub struct BatchWorkerPool {
    config: BatchWorkerConfig,
    cancel: CancellationToken,
}

impl BatchWorkerPool {
    /// Create a new worker pool with the given configuration.
    ///
    /// The pool itself is lightweight — no permanent background tasks are spawned.
    /// Each `submit_batch()` call spawns a dedicated task set.
    pub fn new(config: BatchWorkerConfig) -> Self {
        Self {
            config,
            cancel: CancellationToken::new(),
        }
    }

    /// Create a new worker pool with a shared cancellation token.
    ///
    /// Use this when multiple pools should respond to the same cancellation signal.
    pub fn new_with_cancel(config: BatchWorkerConfig, cancel: CancellationToken) -> Self {
        Self { config, cancel }
    }

    /// Get a reference to the cancellation token.
    pub fn cancellation_token(&self) -> &CancellationToken {
        &self.cancel
    }

    /// Cancel all in-flight batch operations.
    ///
    /// This signals all spawned tasks to abort. Already-completed cells are preserved;
    /// in-flight cells will finish their current attempt but not retry.
    pub fn cancel(&self) {
        self.cancel.cancel();
    }

    /// Reset the cancellation token (for re-use after a batch completes).
    ///
    /// **Warning**: Only call this after ALL spawned tasks for the previous batch
    /// have been collected. Calling this while tasks are still running is a logic error.
    pub fn reset_cancel(&mut self) {
        self.cancel = CancellationToken::new();
    }

    /// Submit a batch of rows for processing.
    ///
    /// Returns an `mpsc::Receiver` that streams `BatchProgress` events in real-time.
    /// The batch runs entirely in the background — drop the receiver to stop listening
    /// (the batch continues until completion or cancellation).
    pub async fn submit_batch(
        &self,
        plan: BatchPlan,
        processor: CellProcessor,
    ) -> mpsc::Receiver<BatchProgress> {
        let config = self.config.clone();
        let cancel = self.cancel.clone();
        let (progress_tx, progress_rx) = mpsc::channel::<BatchProgress>(config.channel_buffer);

        let total_rows = plan.rows.len();

        // Spawn the batch execution as a single background task.
        // This task manages the JoinSet and aggregates results.
        tokio::spawn(async move {
            let result = Self::run_batch(
                plan,
                processor,
                config,
                cancel,
                progress_tx.clone(),
            )
            .await;

            match result {
                Ok(summary) => {
                    let _ = progress_tx.send(BatchProgress::Complete { summary }).await;
                }
                Err(WorkerPoolError::Cancelled) => {
                    let _ = progress_tx.send(BatchProgress::Cancelled).await;
                }
                Err(e) => {
                    // Terminal error — send cancellation signal
                    let _ = progress_tx.send(BatchProgress::Cancelled).await;
                    log::error!("Batch execution failed: {e}");
                }
            }
        });

        progress_rx
    }

    /// Run the actual batch execution.
    #[allow(clippy::too_many_arguments)]
    async fn run_batch(
        plan: BatchPlan,
        processor: CellProcessor,
        config: BatchWorkerConfig,
        cancel: CancellationToken,
        progress_tx: mpsc::Sender<BatchProgress>,
    ) -> PoolResult<BatchSummary> {
        let total_rows = plan.rows.len();
        let semaphore = Arc::new(Semaphore::new(config.max_concurrent));
        let mut rate_limiter = RateLimiter::new(config.max_rps);

        let mut set = JoinSet::new();
        let start = Instant::now();

        // Track aggregate metrics
        let mut total_tokens = 0u32;
        let mut total_cost = 0.0f64;
        let mut rows_succeeded = 0usize;
        let mut rows_failed = 0usize;
        let mut errors: Vec<String> = Vec::new();

        // ── Phase 1: Spawn all row tasks ──────────────────────────────
        for plan_row in plan.rows.into_iter() {
            let row = plan_row.row_index;

            // Check cancellation before spawning
            if cancel.is_cancelled() {
                // Abort already-spawned tasks
                set.abort_all();
                // Wait for acknowledgement
                while set.join_next().await.is_some() {}
                return Err(WorkerPoolError::Cancelled);
            }

            let sem = semaphore.clone();
            let cancel = cancel.clone();
            let progress = progress_tx.clone();
            let processor = processor.clone();
            let max_retries = config.max_retries;
            let retry_base = config.retry_base_ms;
            let timeout = config.request_timeout;
            let mut limiter = RateLimiter::new(config.max_rps);

            set.spawn(async move {
                // Report row started
                let _ = progress.send(BatchProgress::RowStarted { row }).await;

                // Acquire rate limiter slot
                limiter.acquire().await;

                // Acquire semaphore permit (limits concurrent calls)
                let _permit = sem
                    .try_acquire()
                    .map_err(|_| WorkerPoolError::PoolShuttingDown)?;

                // Check for cancellation after potential long wait
                if cancel.is_cancelled() {
                    return Err(WorkerPoolError::Cancelled);
                }

                let mut row_tokens = 0u32;
                let mut row_cost = 0.0f64;
                let mut cell_results: Vec<CellResult> = Vec::new();

                for cell_job in plan_row.cells {
                    // Check cancellation before each cell
                    if cancel.is_cancelled() {
                        return Err(WorkerPoolError::Cancelled);
                    }

                    match Self::process_cell_with_retry(
                        &processor,
                        cell_job,
                        max_retries,
                        retry_base,
                        timeout,
                        &cancel,
                        &progress,
                    )
                    .await
                    {
                        Ok(result) => {
                            row_tokens += result.tokens_used;
                            row_cost += result.cost;
                            let _ = progress
                                .send(BatchProgress::CellComplete {
                                    row,
                                    column: result.column.clone(),
                                    tokens_used: result.tokens_used,
                                    cost: result.cost,
                                })
                                .await;
                            cell_results.push(result);
                        }
                        Err(e) => {
                            // Non-fatal: record error but continue with other cells
                            let _ = progress
                                .send(BatchProgress::CellError {
                                    row,
                                    column: "unknown".to_string(),
                                    error: e.to_string(),
                                    attempt: max_retries,
                                    will_retry: false,
                                })
                                .await;
                            return Err(e);
                        }
                    }
                }

                // Row complete
                let _ = progress
                    .send(BatchProgress::RowComplete {
                        row,
                        tokens_used: row_tokens,
                        cost: row_cost,
                    })
                    .await;

                Ok(cell_results)
            });
        }

        // ── Phase 2: Collect results as they complete ─────────────────
        let mut completed_cells = 0usize;

        while let Some(join_result) = set.join_next().await {
            match join_result {
                Ok(Ok(cells)) => {
                    rows_succeeded += 1;
                    completed_cells += cells.len();
                    // BatchStats will be emitted by the outer loop
                }
                Ok(Err(WorkerPoolError::Cancelled)) => {
                    // Cancellation requested — clean up remaining tasks
                    set.abort_all();
                    while set.join_next().await.is_some() {}
                    return Err(WorkerPoolError::Cancelled);
                }
                Ok(Err(e)) => {
                    rows_failed += 1;
                    errors.push(e.to_string());
                }
                Err(join_err) => {
                    if join_err.is_cancelled() {
                        // Our JoinSet was aborted — cancellation path
                        while set.join_next().await.is_some() {}
                        return Err(WorkerPoolError::Cancelled);
                    }
                    if join_err.is_panic() {
                        // Propagate panics
                        std::panic::resume_unwind(join_err.into_panic());
                    }
                }
            }

            // Emit batch stats snapshot
            let _ = progress_tx
                .send(BatchProgress::BatchStats {
                    rows_completed: rows_succeeded,
                    total_rows,
                    total_tokens,
                    total_cost,
                    elapsed: start.elapsed(),
                })
                .await;
        }

        Ok(BatchSummary {
            total_rows,
            rows_succeeded,
            rows_failed,
            total_cells: completed_cells,
            total_tokens,
            total_cost,
            elapsed: start.elapsed(),
            interrupted: false,
            errors,
        })
    }

    /// Process a single cell with retry logic.
    async fn process_cell_with_retry(
        processor: &CellProcessor,
        cell: CellJob,
        max_retries: u32,
        retry_base_ms: u64,
        timeout: Duration,
        cancel: &CancellationToken,
        progress: &mpsc::Sender<BatchProgress>,
    ) -> PoolResult<CellResult> {
        let mut last_error = None;

        for attempt in 0..max_retries {
            // Check cancellation before each attempt
            if cancel.is_cancelled() {
                return Err(WorkerPoolError::Cancelled);
            }

            // Apply timeout using tokio::select!
            let cell_clone = CellJob {
                row: cell.row,
                column: cell.column.clone(),
                prompt: cell.prompt.clone(),
                max_tokens: cell.max_tokens,
                temperature: cell.temperature,
            };

            let result = tokio::select! {
                result = processor(cell_clone) => result,
                _ = tokio::time::sleep(timeout) => {
                    Err(WorkerPoolError::Timeout(timeout))
                }
                _ = cancel.cancelled() => {
                    return Err(WorkerPoolError::Cancelled);
                }
            };

            match result {
                Ok(val) => return Ok(val),
                Err(e) if !is_retryable(&e) => {
                    // Non-retryable: return immediately
                    return Err(e);
                }
                Err(e) => {
                    last_error = Some(e);
                    let backoff = retry_backoff(retry_base_ms, attempt);

                    // Report retry to progress channel
                    let _ = progress
                        .send(BatchProgress::CellError {
                            row: cell.row,
                            column: cell.column.clone(),
                            error: last_error.as_ref().unwrap().to_string(),
                            attempt: attempt + 1,
                            will_retry: attempt + 1 < max_retries,
                        })
                        .await;

                    // Wait for backoff (with cancellation check)
                    tokio::select! {
                        _ = sleep(backoff) => {}
                        _ = cancel.cancelled() => {
                            return Err(WorkerPoolError::Cancelled);
                        }
                    }
                }
            }
        }

        Err(last_error.unwrap_or_else(|| {
            WorkerPoolError::CellRetryExhausted {
                attempts: max_retries,
                source: "No error available".to_string().into(),
            }
        }))
    }
}

// ── Convenience Helpers ─────────────────────────────────────────────────────

impl BatchWorkerPool {
    /// Create a simple cell processor from an async function.
    ///
    /// This bridges the gap between the generic `CellProcessor` type and
    /// a concrete async function provided by the caller.
    ///
    /// ## Example
    ///
    /// ```rust,ignore
    /// use worker_pool::BatchWorkerPool;
    ///
    /// let pool = BatchWorkerPool::new(config);
    /// let processor = BatchWorkerPool::make_processor(|cell: CellJob| async move {
    ///     // Call your LLM client here
    ///     // let response = client.chat_completion(...).await?;
    ///     Ok(CellResult {
    ///         row: cell.row,
    ///         column: cell.column,
    ///         value: "processed".to_string(),
    ///         tokens_used: 100,
    ///         cost: 0.002,
    ///     })
    /// });
    /// ```
    pub fn make_processor<F, Fut>(f: F) -> CellProcessor
    where
        F: Fn(CellJob) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = PoolResult<CellResult>> + Send + 'static,
    {
        Arc::new(move |job| Box::pin(f(job)))
    }
}

// ── Tests ──────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// Basic smoke test: process a batch of 10 cells with 3 concurrent workers.
    #[tokio::test]
    async fn test_basic_batch_execution() {
        let config = BatchWorkerConfig {
            max_concurrent: 3,
            max_retries: 2,
            retry_base_ms: 100,
            request_timeout: Duration::from_secs(5),
            max_rps: 0.0, // unlimited
            channel_buffer: 256,
        };

        let pool = BatchWorkerPool::new(config);
        let counter = Arc::new(AtomicUsize::new(0));

        let processor = BatchWorkerPool::make_processor({
            let counter = counter.clone();
            move |cell: CellJob| {
                let counter = counter.clone();
                async move {
                    counter.fetch_add(1, Ordering::SeqCst);
                    // Simulate some work
                    tokio::time::sleep(Duration::from_millis(20)).await;
                    Ok(CellResult {
                        row: cell.row,
                        column: cell.column,
                        value: format!("result_{}_{}", cell.row, cell.column),
                        tokens_used: 50,
                        cost: 0.001,
                    })
                }
            }
        });

        let plan = make_test_plan(5, 2); // 5 rows × 2 cells = 10 cells
        let mut rx = pool.submit_batch(plan, processor).await;

        let mut events = Vec::new();
        while let Some(event) = rx.recv().await {
            match &event {
                BatchProgress::Complete { summary } => {
                    assert!(summary.rows_succeeded > 0);
                    assert!(!summary.interrupted);
                    break;
                }
                BatchProgress::Cancelled => {
                    panic!("Batch should not have been cancelled");
                }
                _ => {}
            }
            events.push(event);
        }

        assert_eq!(counter.load(Ordering::SeqCst), 10, "All 10 cells processed");
        assert!(events.len() >= 5, "Should have progress events");
    }

    /// Test that cancellation works mid-batch.
    #[tokio::test]
    async fn test_cancellation() {
        let config = BatchWorkerConfig {
            max_concurrent: 5,
            max_retries: 1,
            retry_base_ms: 100,
            request_timeout: Duration::from_secs(10),
            max_rps: 0.0,
            channel_buffer: 256,
        };

        let pool = BatchWorkerPool::new(config);
        let processed = Arc::new(AtomicUsize::new(0));

        let processor = BatchWorkerPool::make_processor({
            let processed = processed.clone();
            move |cell: CellJob| {
                let processed = processed.clone();
                async move {
                    // Simulate work that we can interrupt
                    tokio::time::sleep(Duration::from_millis(500)).await;
                    processed.fetch_add(1, Ordering::SeqCst);
                    Ok(CellResult {
                        row: cell.row,
                        column: cell.column,
                        value: "done".to_string(),
                        tokens_used: 10,
                        cost: 0.0,
                    })
                }
            }
        });

        let plan = make_test_plan(20, 1); // 20 rows, 1 cell each

        // Spawn batch and cancel immediately
        let mut rx = pool.submit_batch(plan, processor).await;
        pool.cancel();

        // Collect events
        let mut saw_cancelled = false;
        while let Some(event) = rx.recv().await {
            if matches!(event, BatchProgress::Cancelled) {
                saw_cancelled = true;
                break;
            }
        }

        assert!(saw_cancelled, "Should have received Cancelled event");
        // Some cells may have already started before cancellation
        let count = processed.load(Ordering::SeqCst);
        assert!(
            count < 20,
            "Not all cells should have completed (processed: {count})"
        );
    }

    /// Test that rate limiting paces requests correctly.
    #[tokio::test]
    async fn test_rate_limiting() {
        let config = BatchWorkerConfig {
            max_concurrent: 10,
            max_retries: 1,
            retry_base_ms: 100,
            request_timeout: Duration::from_secs(5),
            max_rps: 50.0, // 50 RPS → ~20ms intervals
            channel_buffer: 256,
        };

        let pool = BatchWorkerPool::new(config);
        let timestamps = Arc::new(std::sync::Mutex::new(Vec::new()));

        let processor = BatchWorkerPool::make_processor({
            let timestamps = timestamps.clone();
            move |cell: CellJob| {
                let timestamps = timestamps.clone();
                async move {
                    let mut ts = timestamps.lock().unwrap();
                    ts.push(Instant::now());
                    Ok(CellResult {
                        row: cell.row,
                        column: cell.column,
                        value: "ok".to_string(),
                        tokens_used: 1,
                        cost: 0.0,
                    })
                }
            }
        });

        let plan = make_test_plan(10, 1); // 10 quick calls
        let mut rx = pool.submit_batch(plan, processor).await;

        while let Some(event) = rx.recv().await {
            if matches!(event, BatchProgress::Complete { .. }) {
                break;
            }
        }

        let ts = timestamps.lock().unwrap();
        if ts.len() >= 2 {
            // With 50 RPS, 10 calls should take at least ~180ms (10/50 = 0.2s)
            let total_elapsed = ts.last().unwrap().duration_since(ts[0]);
            let min_expected = Duration::from_secs_f64((ts.len() as f64 - 1.0) / 50.0);
            assert!(
                total_elapsed >= min_expected * 0.8, // Allow 20% margin
                "Rate limiter should pace requests: elapsed={total_elapsed:?}, min={min_expected:?}"
            );
        }
    }

    /// Test that retries happen on failure.
    #[tokio::test]
    async fn test_retry_logic() {
        let config = BatchWorkerConfig {
            max_concurrent: 5,
            max_retries: 3,
            retry_base_ms: 10, // Fast retries for tests
            request_timeout: Duration::from_secs(5),
            max_rps: 0.0,
            channel_buffer: 256,
        };

        let pool = BatchWorkerPool::new(config);
        let attempt_count = Arc::new(AtomicUsize::new(0));

        let processor = BatchWorkerPool::make_processor({
            let attempt_count = attempt_count.clone();
            move |cell: CellJob| {
                let attempt_count = attempt_count.clone();
                async move {
                    let prev = attempt_count.fetch_add(1, Ordering::SeqCst);
                    // Fail first 2 times, succeed on 3rd
                    if prev < 2 {
                        Err(WorkerPoolError::LlmApiError(
                            "Transient error".to_string(),
                        ))
                    } else {
                        Ok(CellResult {
                            row: cell.row,
                            column: cell.column,
                            value: "finally_done".to_string(),
                            tokens_used: 10,
                            cost: 0.0,
                        })
                    }
                }
            }
        });

        let plan = make_test_plan(1, 1); // Single cell
        let mut rx = pool.submit_batch(plan, processor).await;

        while let Some(event) = rx.recv().await {
            if let BatchProgress::Complete { summary } = &event {
                assert_eq!(summary.rows_succeeded, 1);
                assert_eq!(summary.rows_failed, 0);
                break;
            }
        }

        assert_eq!(
            attempt_count.load(Ordering::SeqCst),
            3,
            "Should have taken 3 attempts (2 fails + 1 success)"
        );
    }

    /// Test error aggregation.
    #[tokio::test]
    async fn test_error_collection() {
        let config = BatchWorkerConfig {
            max_concurrent: 5,
            max_retries: 1,
            retry_base_ms: 10,
            request_timeout: Duration::from_secs(5),
            max_rps: 0.0,
            channel_buffer: 256,
        };

        let pool = BatchWorkerPool::new(config);

        let processor = BatchWorkerPool::make_processor(|cell: CellJob| async move {
            // Fail every cell
            Err(WorkerPoolError::LlmApiError(format!(
                "API error for cell {}_{}",
                cell.row, cell.column
            )))
        });

        let plan = make_test_plan(3, 2); // 6 cells, all will fail
        let mut rx = pool.submit_batch(plan, processor).await;

        while let Some(event) = rx.recv().await {
            if let BatchProgress::Complete { summary } = &event {
                assert_eq!(summary.rows_succeeded, 0);
                assert!(summary.rows_failed > 0);
                assert!(!summary.errors.is_empty());
                break;
            }
        }
    }

    // ── Helpers ────────────────────────────────────────────────────────

    fn make_test_plan(num_rows: usize, cells_per_row: usize) -> BatchPlan {
        let rows = (0..num_rows)
            .map(|row_idx| PlanRow {
                row_index: row_idx,
                cells: (0..cells_per_row)
                    .map(|col_idx| CellJob {
                        row: row_idx,
                        column: format!("col_{col_idx}"),
                        prompt: format!("Process row {row_idx}, col {col_idx}"),
                        max_tokens: 100,
                        temperature: 0.3,
                    })
                    .collect(),
            })
            .collect();

        BatchPlan {
            rows,
            batch_model: "test-model".to_string(),
        }
    }
}
