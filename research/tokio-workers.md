# Tokio Worker Pool Patterns for Concurrent LLM Calls (Hagrid Batch Executor)

## Overview

The Hagrid Batch Executor needs to manage many concurrent LLM API calls — potentially hundreds of cells across dozens of rows, each requiring separate LLM invocations. This document explores Tokio async concurrency patterns applicable to this problem.

**Current architecture baseline** (from `backend-agent-architecture.html`):
```rust
let results: Vec<CellResult> = futures::future::join_all(
    (start_row..end_row).map(|row_index| self.process_row(row_index, &plan))
).await;
```

This is the simplest approach — `join_all` fires all futures concurrently and collects
all results. But it lacks: rate limiting, backpressure, cancellation, progress streaming,
and graceful shutdown. The patterns below address each gap.

---

## 1. Semaphore-Based Concurrency Control

### Problem
Spawning thousands of concurrent HTTP requests overwhelms both the local system
(file descriptors, memory) and the upstream LLM API (rate limits, concurrent connection caps).

### Pattern: `tokio::sync::Semaphore`

`Semaphore` is the most direct way to cap the number of in-flight LLM calls.

```rust
use std::sync::Arc;
use tokio::sync::Semaphore;

pub struct ConcurrencyLimiter {
    semaphore: Arc<Semaphore>,
}

impl ConcurrencyLimiter {
    pub fn new(max_concurrent: usize) -> Self {
        Self {
            semaphore: Arc::new(Semaphore::new(max_concurrent)),
        }
    }

    pub async fn call_with_limit<F, T>(&self, f: F) -> T
    where
        F: Future<Output = T>,
    {
        // Acquire a permit – blocks if at capacity
        let _permit = self.semaphore
            .acquire()
            .await
            .expect("Semaphore closed");
        // Permit auto-released on drop when `_permit` falls out of scope
        f.await
    }
}
```

### Key API Details

| Method | Behavior |
|--------|----------|
| `Semaphore::new(n)` | Create with `n` available permits |
| `acquire()` | Async wait for 1 permit; returns `Acquire` RAII guard |
| `acquire_many(n)` | Async wait for `n` permits |
| `try_acquire()` | Non-blocking attempt; returns `Err(TryAcquireError)` if none available |
| `close()` | Wake all waiters with error; future `acquire()` calls return `Err(Closed)` |
| `forget()` | Consume permit without releasing it back (for permanent consumption) |

### RAII Guard Pattern

The returned `SemaphorePermit` guard auto-releases when dropped — this is crucial
for correctness. If the LLM call panics or the future is cancelled, the permit is
still released.

```rust
// ── Wrong: Manual acquire/release can leak ──
semaphore.acquire().await;
let result = llm_call().await;
semaphore.add_permits(1); // Leak if llm_call() panics or times out!

// ── Correct: RAII guard ──
let _permit = semaphore.acquire().await;
let result = llm_call().await; // Guard dropped here, permit released
```

### Integration with Hagrid's Batch Executor

```rust
impl BatchExecutor {
    pub async fn execute(
        &self,
        plan: ResolvedPlan,
    ) -> Result<BatchSummary> {
        let semaphore = Arc::new(Semaphore::new(self.max_concurrent));
        let mut handles = Vec::new();

        for row_idx in 0..plan.row_count {
            let permit = semaphore.clone().acquire_owned().await?;
            let plan = plan.clone();
            handles.push(tokio::spawn(async move {
                let _guard = permit; // held for entire task lifetime
                process_row(row_idx, &plan).await
            }));
        }

        // collect results
        for handle in handles {
            results.push(handle.await??);
        }
    }
}
```

> **Note:** `acquire_owned()` returns an owned permit that can be moved into a spawned task,
> unlike `acquire()` which borrows the `&Semaphore` lifetime.

---

## 2. JoinSet for Dynamic Task Management

### Problem
`futures::future::join_all` eagerly collects all results — you can't process results
as they complete, cancel remaining tasks on first error, or dynamically add tasks.

### Pattern: `tokio::task::JoinSet`

`JoinSet` provides fine-grained control over a dynamic collection of tasks:

```rust
use tokio::task::JoinSet;

let mut set = JoinSet::new();

// Spawn tasks dynamically
for job in job_queue {
    set.spawn(async move { process_job(job).await });
}

// Process results as they complete
while let Some(result) = set.join_next().await {
    match result {
        Ok(Ok(cell)) => {
            progress_tx.send(cell).ok();
        }
        Ok(Err(e)) => {
            // Task completed with application error
            error_handler.handle(e);
        }
        Err(join_err) => {
            // Task panicked or was cancelled
            log::error!("Task failed: {}", join_err);
            if join_err.is_cancelled() {
                break; // Shutdown requested
            }
        }
    }
}
```

### JoinSet vs Alternatives

| Feature | `join_all` | `FuturesUnordered` | `JoinSet` | `StreamBufferUnordered` |
|---------|-----------|-------------------|-----------|----------------------|
| Ordering | preserves insertion order | unordered | unordered | unordered |
| Dynamic spawning | ❌ (must know all upfront) | ✅ via `push()` | ✅ via `spawn()` | ✅ via stream |
| Cancel tasks on drop | ✅ | ✅ | ✅ | ✅ |
| Process as completed | ❌ | ✅ | ✅ | ✅ |
| Detects panics | ❌ | ❌ | ✅ (reports JoinError) | ❌ |
| Built-in runtime integration | ❌ | ❌ | ✅ (respects `JoinHandle`) | ❌ |
| Backpressure | ❌ | ❌ | ❌ (unbounded) | ✅ (bounded buffer) |

### Best Practice: JoinSet for the Batch Executor

```rust
use tokio::task::JoinSet;
use std::sync::Arc;
use tokio::sync::Semaphore;

async fn execute_batch_with_joinset<P, T>(
    jobs: Vec<P>,
    max_concurrent: usize,
    f: impl Fn(P) -> Fut<T>,
) -> Result<Vec<T>>
where
    P: Send + 'static,
    T: Send + 'static,
    Fut: Future<Output = Result<T>> + Send + 'static,
{
    let semaphore = Arc::new(Semaphore::new(max_concurrent));
    let mut set = JoinSet::new();
    let mut results = Vec::new();

    for job in jobs {
        let sem = semaphore.clone();
        set.spawn(async move {
            let _permit = sem.acquire().await.unwrap();
            f(job).await
        });
    }

    while let Some(res) = set.join_next().await {
        match res {
            Ok(Ok(val)) => results.push(val),
            Ok(Err(e)) => return Err(e),
            Err(join_err) => {
                if join_err.is_panic() {
                    std::panic::resume_unwind(join_err.into_panic());
                }
                // If cancelled, our caller cancelled us — propagate
                return Err(anyhow::anyhow!("Task cancelled"));
            }
        }
    }

    Ok(results)
}
```

### `join_next()` vs `try_join_next()`

| Method | Behavior |
|--------|----------|
| `join_next()` | Async, waits for next completed task. Returns `None` when all tasks done. |
| `try_join_next()` | Non-blocking. Returns `Option<Result<T, JoinError>>` immediately. |
| `shutdown().await` | Cancel all remaining tasks and wait for them to finish. |

### `abort_all()` and Shutdown

```rust
// Cancel all remaining in-flight tasks immediately
set.abort_all();
// Wait for all tasks to acknowledge cancellation
set.join_next().await; // None
```

---

## 3. Channel-Based Worker Pool Patterns

### Problem
A semaphore limits concurrency but doesn't provide a job queue, work distribution,
or backpressure signaling.

### Pattern: Fixed-Size Worker Pool with mpsc Job Queue

```rust
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

pub struct WorkerPool<J, R> {
    tx: mpsc::Sender<J>,
    handle: tokio::task::JoinHandle<()>,
    cancel: CancellationToken,
}

impl<J: Send + 'static, R: Send + 'static> WorkerPool<J, R> {
    pub fn new(
        num_workers: usize,
        job_buffer: usize,
        worker_fn: impl Fn(J) -> Fut<R> + Send + 'static + Clone,
        result_tx: mpsc::Sender<R>,
    ) -> Self
    where
        Fut: Future<Output = R> + Send + 'static,
    {
        let (job_tx, job_rx) = mpsc::channel(job_buffer);
        let cancel = CancellationToken::new();

        let handle = tokio::spawn({
            let cancel = cancel.clone();
            async move {
                // Distribute jobs among workers
                let mut workers = Vec::new();
                for _ in 0..num_workers {
                    let rx = mpsc::Receiver::new...; // See full pattern below
                    workers.push(tokio::spawn(worker_loop(rx, worker_fn.clone(), result_tx.clone(), cancel.clone())));
                }
                // wait for all workers
            }
        });

        Self { tx: job_tx, handle, cancel }
    }

    pub async fn submit(&self, job: J) -> Result<(), mpsc::error::SendError<J>> {
        self.tx.send(job).await
    }
}
```

### Direct Pattern: Unbounded Channel + Workers

The simplest worker pool that works well for LLM calls:

```rust
use tokio::sync::mpsc;

pub async fn worker_pool<Task, Output, F, Fut>(
    tasks: Vec<Task>,
    num_workers: usize,
    worker_fn: F,
) -> Vec<Output>
where
    Task: Send + 'static,
    Output: Send + 'static,
    F: Fn(Task) -> Fut + Send + Sync + 'static,
    Fut: Future<Output = Output> + Send + 'static,
{
    let (tx, rx) = mpsc::unbounded_channel::<Task>();
    let rx = Arc::new(tokio::sync::Mutex::new(rx));
    let mut handles = Vec::new();

    for _ in 0..num_workers {
        let rx = rx.clone();
        let worker_fn = &worker_fn;
        handles.push(tokio::spawn(async move {
            loop {
                let task = {
                    let mut rx = rx.lock().await;
                    rx.recv().await
                };
                match task {
                    Some(task) => { worker_fn(task).await; }
                    None => break, // Channel closed
                }
            }
        }));
    }

    for task in tasks {
        tx.send(task).ok();
    }
    drop(tx); // Signal workers to stop

    for handle in handles {
        handle.await.unwrap();
    }
}
```

### Backpressure with Bounded Channels

```rust
// Bounded channel: send() blocks when buffer is full → natural backpressure
let (tx, mut rx) = mpsc::channel::<Job>(128);

// producer blocks when 128 jobs are queued
tx.send(job).await?;

// consumer processes at its own pace
while let Some(job) = rx.recv().await {
    process(job).await;
}
```

### Backpressure Strategies for LLM APIs

| Strategy | How | Pros | Cons |
|----------|-----|------|------|
| **Bounded channel** | Channel with limited buffer | Simple, native Tokio | Blocking producer can stall UI |
| **Semaphore throttling** | Pool of permits | Fine-grained, RAII-safe | No queuing |
| **Hybrid** | Bounded channel + semaphore workers | Queuing + concurrency limit | More complex |
| **Window-based** | Track in-flight requests, adjust window | Adaptive to API latency | Requires feedback loop |

---

## 4. Rate Limiting Strategies

### Token Bucket Algorithm

For LLM APIs with a per-minute request cap (e.g., 60 RPM), a token bucket
is ideal:

```rust
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::Mutex;

pub struct TokenBucket {
    capacity: u64,
    tokens: f64,
    fill_rate: f64, // tokens per second
    last_refill: Instant,
}

impl TokenBucket {
    pub fn new(capacity: u64, fill_rate: f64) -> Self {
        Self {
            capacity,
            tokens: capacity as f64,
            fill_rate,
            last_refill: Instant::now(),
        }
    }

    fn refill(&mut self) {
        let now = Instant::now();
        let elapsed = now.duration_since(self.last_refill).as_secs_f64();
        self.tokens = (self.tokens + elapsed * self.fill_rate).min(self.capacity as f64);
        self.last_refill = now;
    }

    /// Try to consume `n` tokens. Returns `true` if allowed, `false` if rate-limited.
    pub fn try_consume(&mut self, n: u64) -> bool {
        self.refill();
        let needed = n as f64;
        if self.tokens >= needed {
            self.tokens -= needed;
            true
        } else {
            false
        }
    }

    /// Wait until tokens are available
    pub async fn consume(&mut self, n: u64) {
        loop {
            self.refill();
            let needed = n as f64;
            if self.tokens >= needed {
                self.tokens -= needed;
                return;
            }
            // Sleep for enough time for tokens to refill
            let deficit = needed - self.tokens;
            let wait = Duration::from_secs_f64(deficit / self.fill_rate);
            tokio::time::sleep(wait).await;
        }
    }
}

// Async-safe wrapper for sharing across tasks
pub struct RateLimiter {
    inner: Arc<Mutex<TokenBucket>>,
}

impl RateLimiter {
    pub fn new(rps: f64) -> Self {
        Self {
            inner: Arc::new(Mutex::new(TokenBucket::new(rps.ceil() as u64, rps))),
        }
    }

    /// Wait until a token is available, then return the RAII guard.
    pub async fn acquire(&self) {
        let mut inner = self.inner.lock().await;
        inner.consume(1).await;
    }
}
```

### Sliding Window Log (for sub-second precision)

```rust
use std::collections::VecDeque;
use std::time::{Duration, Instant};

pub struct SlidingWindowRateLimiter {
    window: Duration,
    max_requests: usize,
    timestamps: VecDeque<Instant>,
}

impl SlidingWindowRateLimiter {
    pub fn new(window: Duration, max_requests: usize) -> Self {
        Self {
            window,
            max_requests,
            timestamps: VecDeque::with_capacity(max_requests + 1),
        }
    }

    /// Check if a request is allowed without consuming
    pub fn peek(&mut self) -> (bool, Option<Duration>) {
        let now = Instant::now();
        let cutoff = now - self.window;

        // Purge expired timestamps
        while let Some(&ts) = self.timestamps.front() {
            if ts < cutoff {
                self.timestamps.pop_front();
            } else {
                break;
            }
        }

        if self.timestamps.len() < self.max_requests {
            (true, None)
        } else {
            // Calculate when the oldest request expires
            let oldest = self.timestamps.front().copied().unwrap();
            let retry_after = self.window - (now - oldest);
            (false, Some(retry_after))
        }
    }

    /// Record a new request
    pub fn record(&mut self) {
        self.timestamps.push_back(Instant::now());
    }
}
```

### RPS Limiter (for requests-per-second rate limits)

```rust
use std::time::Duration;
use tokio::time::Instant;

/// Simple RPS limiter using tokio's sleep until next allowed time.
pub struct RpsLimiter {
    interval: Duration,
    next_allowed: tokio::time::Instant,
}

impl RpsLimiter {
    pub fn new(max_rps: f64) -> Self {
        assert!(max_rps > 0.0, "RPS must be positive");
        Self {
            interval: Duration::from_secs_f64(1.0 / max_rps),
            next_allowed: tokio::time::Instant::now(),
        }
    }

    pub async fn acquire(&mut self) {
        let now = tokio::time::Instant::now();
        if now < self.next_allowed {
            tokio::time::sleep_until(self.next_allowed).await;
        }
        self.next_allowed = self.next_allowed + self.interval;
        // If we're running behind, jump forward (don't accumulate)
        if self.next_allowed < tokio::time::Instant::now() {
            self.next_allowed = tokio::time::Instant::now() + self.interval;
        }
    }
}
```

### Rate Limiting Strategy Comparison for LLM APIs

| Algorithm | Best For | Implementation Complexity | Memory |
|-----------|----------|--------------------------|--------|
| **Semaphore** (concurrency cap) | Max concurrent connections | Trivial | Minimal |
| **Token Bucket** | Bursty traffic with average rate | Low | Single counter |
| **Sliding Window** | Strict per-window limits | Medium | Timestamp log (O(max_req)) |
| **RPS Limiter** | Steady 1req/n ms pacing | Low | Single timestamp |
| **Hybrid** (concurrency + rate) | Real LLM API slas | Medium | Combined |

### For LLM APIs specifically:

Most LLM providers have two limits:
1. **RPM** (requests per minute) — token bucket or sliding window
2. **Concurrent connections** — semaphore (often 3-5 for free tier, 10-100 for paid)

```rust
pub struct LlmApiRateLimiter {
    concurrency: Arc<Semaphore>,    // Max concurrent calls (API limit)
    rpm_limiter: Arc<Mutex<TokenBucket>>, // Max requests per minute (API limit)
}

impl LlmApiRateLimiter {
    pub fn new(max_concurrent: usize, requests_per_minute: u64) -> Self {
        Self {
            concurrency: Arc::new(Semaphore::new(max_concurrent)),
            rpm_limiter: Arc::new(Mutex::new(
                TokenBucket::new(requests_per_minute, requests_per_minute as f64 / 60.0)
            )),
        }
    }

    pub async fn acquire(&self) {
        let _concurrency_permit = self.concurrency.acquire().await.unwrap();
        let mut rpm = self.rpm_limiter.lock().await;
        rpm.consume(1).await;
    }
}
```

---

## 5. Backpressure Handling

### What Backpressure Means for LLM Calls

When the LLM API responds slowly (or errors), the producer should **not** keep
submitting more work at full speed. Backpressure mechanisms include:

### 1. Bounded Channels

```rust
// Channel with capacity = 128 jobs. If the queue fills up,
// producers block until workers catch up.
let (tx, rx) = mpsc::channel::<Job>(128);
```

### 2. Semaphore with Try-Acquire

For non-blocking backpressure signaling:

```rust
pub fn try_submit(&self) -> Result<(), BackpressureError> {
    let permit = self.semaphore
        .try_acquire()
        .map_err(|_| BackpressureError::AtCapacity)?;

    // We got a permit — spawn the task
    tokio::spawn(async move {
        let _guard = permit;
        call_llm().await
    });
    Ok(())
}
```

### 3. Window-Based Flow Control

Track in-flight requests, adjust submission rate based on completion rate:

```rust
pub struct AdaptiveThrottle {
    in_flight: AtomicUsize,
    max_in_flight: AtomicUsize,
    latency_p99: AtomicU64,
}

impl AdaptiveThrottle {
    /// Dynamic max: if latencies are high, reduce concurrency
    pub fn adjust_window(&self) {
        let latency_ms = self.latency_p99.load(Ordering::Relaxed);
        if latency_ms > 10_000 {
            // API is slow: reduce concurrency
            self.max_in_flight.store(3, Ordering::Relaxed);
        } else if latency_ms > 5_000 {
            self.max_in_flight.store(5, Ordering::Relaxed);
        } else {
            self.max_in_flight.store(10, Ordering::Relaxed);
        }
    }
}
```

### 4. Cooperative Cancellation (Cancel Slow Tasks)

```rust
tokio::select! {
    result = llm_call(&prompt) => {
        // Completed within timeout
        handle_result(result)
    }
    _ = tokio::time::sleep(Duration::from_secs(30)) => {
        // Timed out — slot is freed immediately
        handle_timeout()
    }
}
```

---

## 6. Graceful Shutdown with CancellationToken

### Pattern: Using `tokio_util::sync::CancellationToken`

From the Tokio official docs, `CancellationToken` is the recommended way to
notify many tasks to shut down gracefully.

```rust
use tokio_util::sync::CancellationToken;

let token = CancellationToken::new();
let cloned = token.clone();

// Worker tasks listen for cancellation
tokio::spawn(async move {
    tokio::select! {
        _ = cloned.cancelled() => {
            // Shutdown requested — clean up
            shutdown_worker().await;
        }
        result = process_jobs() => {
            // Normal completion
        }
    }
});

// When it's time to shut down:
token.cancel();
```

### Integration with the Batch Executor

```rust
use tokio_util::sync::CancellationToken;

pub struct BatchExecutor {
    workers: usize,
    llm_router: LlmRouter,
    cancel: CancellationToken,
}

impl BatchExecutor {
    pub async fn execute(
        &self,
        plan: ResolvedPlan,
        progress_tx: mpsc::Sender<ProgressEvent>,
    ) -> Result<BatchSummary> {
        let cancel = self.cancel.clone();
        let semaphore = Arc::new(Semaphore::new(self.workers));

        let mut set = JoinSet::new();
        let total = plan.row_count;

        for row_idx in 0..total {
            let sem = semaphore.clone();
            let cancel = cancel.clone();
            let plan = plan.clone();
            let progress = progress_tx.clone();

            set.spawn(async move {
                // Check before starting
                if cancel.is_cancelled() {
                    return Err(Error::Cancelled);
                }

                let _permit = sem.acquire().await.map_err(|_| Error::ShuttingDown)?;

                // Check after acquiring (maybe cancelled while waiting)
                if cancel.is_cancelled() {
                    return Err(Error::Cancelled);
                }

                tokio::select! {
                    result = process_row(row_idx, &plan) => {
                        progress.send(ProgressEvent::RowComplete { row_idx }).await.ok();
                        result
                    }
                    _ = cancel.cancelled() => {
                        Err(Error::Cancelled)
                    }
                }
            });
        }

        // Collect results, honouring cancellation
        let mut results = Vec::new();
        while let Some(result) = set.join_next().await {
            match result {
                Ok(Ok(cell)) => results.push(cell),
                Ok(Err(Error::Cancelled)) => {
                    set.abort_all();
                    return Ok(BatchSummary { interrupted: true, .. });
                }
                Ok(Err(e)) => return Err(e),
                Err(join_err) => {
                    if join_err.is_cancelled() {
                        set.abort_all();
                        return Ok(BatchSummary { interrupted: true, .. });
                    }
                }
            }
        }

        Ok(BatchSummary { results, interrupted: false })
    }

    pub fn cancel(&self) {
        self.cancel.cancel();
    }
}
```

### Shutdown Sequence Diagram

```
User clicks "Cancel"
    ↓
Executor.cancel() → CancellationToken::cancel()
    ↓
All spawned tasks receive cancellation signal
    ↓
┌────────┬────────┬────────┐
│ Task 1 │ Task 2 │ Task 3 │  (in-flight tasks check at await points)
└───┬────┴───┬────┴───┬────┘
    │        │        │
    ▼        ▼        ▼
tokio::select! picks up cancelled() branch
    ↓        ↓        ↓
Each task returns Error::Cancelled or completes its cleanup
    ↓
JoinSet collects all results (including cancellation errors)
    ↓
Executor returns BatchSummary { interrupted: true }
    ↓
Tauri emits "batch_cancelled" event to frontend
```

### CancellationToken API Reference

| Method | Description |
|--------|-------------|
| `CancellationToken::new()` | Create a new token (not cancelled) |
| `token.clone()` | Create a linked clone — cancelling one cancels all |
| `token.cancel()` | Signal cancellation to all clones |
| `token.cancelled()` | Returns a Future that resolves when token is cancelled |
| `token.is_cancelled()` | Non-blocking check |
| `child_token = token.child_token()` | Create a child; parent cancel cascades to children, but child cancel doesn't affect parent |
| `Drop` | Cancelling a child on drop is optional via `drop_guard` |

---

## 7. Progress Streaming with mpsc Channels

### Pattern: Multi-level Progress Reporting

LLM batch execution has multiple granularity levels for progress:

1. **Batch-level**: "12/45 cells complete"
2. **Row-level**: "Row 3 processing"
3. **Cell-level**: "Cell [3, "description"] generating..."
4. **Token-level**: Streaming delta tokens within a cell

```rust
#[derive(Debug, Clone)]
pub enum ProgressEvent {
    /// A single cell completed
    CellComplete {
        row_index: usize,
        column_id: String,
        tokens_used: u32,
        cost: f64,
    },
    /// A full row completed (all cells in row)
    RowComplete {
        row_index: usize,
    },
    /// A batch of rows completed
    BatchProgress {
        rows_completed: usize,
        total_rows: usize,
        total_tokens: u32,
        total_cost: f64,
        elapsed: Duration,
    },
    /// Cell is actively being generated (streaming text)
    CellStreamDelta {
        row_index: usize,
        column_id: String,
        delta: String,
        accumulated: String,
    },
    /// An error occurred for a specific cell (non-fatal, continues)
    CellError {
        row_index: usize,
        column_id: String,
        error: String,
        retry_attempt: u32,
    },
    /// Overall batch completion
    Complete {
        summary: BatchSummary,
    },
    /// Cancellation was requested
    Cancelled,
}
```

### Progress Streaming in the Worker Pool

```rust
use tokio::sync::mpsc;

pub struct BatchWorkerPool {
    max_concurrent: usize,
    progress_tx: mpsc::Sender<ProgressEvent>,
}

impl BatchWorkerPool {
    /// Returns a receiver that the frontend can poll for real-time updates
    pub fn submit_batch(&self, plan: ResolvedPlan) -> mpsc::Receiver<ProgressEvent> {
        let (progress_tx, progress_rx) = mpsc::channel::<ProgressEvent>(256);
        let pool = self.clone();
        let total = plan.row_count;

        tokio::spawn(async move {
            let start = Instant::now();
            let semaphore = Arc::new(Semaphore::new(pool.max_concurrent));
            let mut set = JoinSet::new();
            let mut completed = 0u32;

            for row_idx in 0..total {
                let sem = semaphore.clone();
                let progress = progress_tx.clone();
                let plan = plan.clone();

                set.spawn(async move {
                    let _permit = sem.acquire().await.unwrap();
                    let result = process_row(row_idx, &plan).await;
                    progress.send(ProgressEvent::RowComplete { row_idx }).await.ok();
                    result
                });
            }

            while let Some(res) = set.join_next().await {
                if let Ok(Ok(_)) = res {
                    completed += 1;
                    progress_tx.send(ProgressEvent::BatchProgress {
                        rows_completed: completed as usize,
                        total_rows: total,
                        total_tokens: 0, // aggregated from tracking
                        total_cost: 0.0,
                        elapsed: start.elapsed(),
                    }).await.ok();
                }
            }

            progress_tx.send(ProgressEvent::Complete {
                summary: BatchSummary { /* ... */ }
            }).await.ok();
        });

        progress_rx
    }
}
```

### Receiver Consumption Patterns

```rust
// Frontend thread (Tauri event emission)
while let Some(event) = progress_rx.recv().await {
    match event {
        ProgressEvent::BatchProgress { rows_completed, total_rows, .. } => {
            app_handle.emit("batch_progress", json!({
                "progress": format!("{}/{}", rows_completed, total_rows),
                "percent": (rows_completed as f64 / total_rows as f64) * 100.0,
            }))?;
        }
        ProgressEvent::CellComplete { row_index, column_id, .. } => {
            app_handle.emit("cell_update", json!({
                "rowIndex": row_index,
                "columnId": column_id,
                "status": "ai_done",
            }))?;
        }
        ProgressEvent::Complete { summary } => {
            app_handle.emit("batch_complete", json!(summary))?;
        }
        _ => {}
    }
}
```

---

## 8. Retry Logic Integration

### Architecture Document Baseline

The current architecture document shows:

```rust
async fn call_llm_with_retry(&self, prompt: &str) -> Result<String> {
    let mut last_error = None;
    for attempt in 0..self.max_retries {
        match self.llm_router.chat_completion()...send().await {
            Ok(response) => return Ok(parse_cell_value(response.content)),
            Err(e) => {
                last_error = Some(e);
                tokio::time::sleep(self.retry_delay * 2u32.pow(attempt)).await;
            }
        }
    }
    Err(last_error.unwrap())
}
```

### Retry with Jitter (Prevents Thundering Herd)

```rust
use fastrand::Rng;

fn retry_backoff(base_ms: u64, attempt: u32, jitter: bool) -> Duration {
    let delay = base_ms * 2u64.pow(attempt.min(6)); // cap at 64x
    if jitter {
        // Add ±25% jitter
        let jitter_range = delay / 4;
        let jitter_amount = if jitter_range > 0 {
            fastrand::i64(-(jitter_range as i64)..=(jitter_range as i64))
        } else {
            0
        };
        Duration::from_millis((delay as i64 + jitter_amount).max(0) as u64)
    } else {
        Duration::from_millis(delay)
    }
}
```

### Retry with Retry-After Header Respect

```rust
use httpdate::parse_http_date;

// ... inside retry loop
Err(OrError::RateLimitExceeded(retry_after)) => {
    let wait = retry_after
        .map(|header| {
            parse_http_date(&header)
                .ok()
                .map(|t| t - std::time::SystemTime::now())
                .unwrap_or(Duration::from_secs(5))
        })
        .unwrap_or(Duration::from_secs(5));
    tokio::time::sleep(wait).await;
}
```

### Built-in Retry from openrouter_api

The `openrouter_api` crate supports client-level retry:

```rust
let client = OpenRouterClient::new()
    .with_retries(3, 500) // max_retries, initial_backoff_ms
    .with_api_key("...")?;
```

---

## 9. Comparison: Concurrency Patterns for LLM Batching

| Pattern | Use Case | Concurrency Control | Ordering | Error Handling | Cancellation | Progress |
|---------|----------|-------------------|----------|---------------|--------------|----------|
| **`join_all`** | Simple, known-size batch | ❌ (all-at-once) | ✅ input order | ❌ (any fail = all fail) | ❌ (can't cancel individual) | ❌ |
| **`FuturesUnordered`** | Known-size, result-driven | ❌ | ❌ unordered | ✅ per-future | ✅ via `futures_unordered` drop | ❌ |
| **`JoinSet`** | Dynamic tasks, panics, cancel | ❌ (but composable) | ❌ unordered | ✅ JoinError detection | ✅ `abort_all()` | ❌ (need channels) |
| **Channel Worker Pool** | Continuous work queue | ✅ bounded channel | ❌ unordered | ✅ per-worker | ✅ CancellationToken | ✅ via secondary channel |
| **Semaphore + JoinSet** | Controlled batch execution | ✅ semaphore | ❌ unordered | ✅ best | ✅ best | ✅ via channel |
| **`StreamBufferUnordered`** | Streaming tasks with backpressure | ✅ bounded buffer | ❌ unordered | ✅ per-item | ✅ via stream drop | ❌ |

### Recommended: Semaphore + JoinSet + Channel for Progress

This is the winning combination for the Hagrid batch executor:

```
join_set: JoinSet
  ┌──────────────┐
  │ spawn task 1  │ ← acquires semaphore permit
  │ spawn task 2  │ ← acquires semaphore permit
  │ spawn task 3  │ ← waits for semaphore
  │ ...           │
  └──────┬───────┘
         │ join_next() loop
         ▼
    ┌─────────┐
    │ result 1 │ → progress_tx.send()
    │ result 2 │ → progress_tx.send()
    │ ...      │
    └─────────┘
         │
         ▼
    progress_rx → Tauri event emission
```

---

## 10. Real-World References

### openrouter_api Crate Streaming

The `openrouter_api` crate uses `tokio_util::codec::FramedRead` with `LinesCodec`
to parse SSE (Server-Sent Events) from the streaming response. The stream is
wrapped in a `futures::channel::mpsc` channel for consumption:

```rust
// From openrouter_api streaming module:
let (mut tx, rx) = futures::channel::mpsc::channel::<StreamEvent>(256);

tokio::spawn(async move {
    let mut stream = chat_api.chat_completion_stream(request);
    while let Some(chunk_result) = stream.next().await {
        match chunk_result {
            Ok(chunk) => {
                // parse delta content
                tx.send(StreamEvent::Delta { text, accumulated }).ok();
            }
            Err(e) => {
                tx.send(StreamEvent::Error { message: e.to_string() }).ok();
                return;
            }
        }
    }
});
// Return rx for consumption
```

### Tokio Graceful Shutdown (Official)

The Tokio team recommends:
1. `tokio::signal::ctrl_c()` for OS signal detection
2. `CancellationToken` for propagating shutdown to all tasks
3. `JoinSet::join_next()` for collecting task results during shutdown
4. `select!` for tasks to choose between work and cancellation

### Other Rust AI Tools

- **rig** (Rust LLM framework): Uses `futures::stream::FuturesUnordered` for concurrent
  completions, with `tokio::sync::Semaphore` for rate limiting
- **mistral.rs**: Uses a channel-based worker pool for inference serving
- **llmaestro**: Uses `JoinSet` with `CancellationToken` for multi-step LLM agent calls
- **openrouter_api**: Uses sequential fallback with retry; individual calls are async but
  the client doesn't manage pooling itself

---

## Appendix: Complete Batch Executor Pattern

```rust
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::{mpsc, Semaphore};
use tokio::task::JoinSet;
use tokio_util::sync::CancellationToken;

#[derive(Debug, Clone)]
pub enum BatchProgress {
    RowStarted { row: usize },
    RowComplete { row: usize, tokens: u32, cost: f64 },
    CellUpdate { row: usize, col: String, status: CellStatus },
    BatchStats { done: usize, total: usize, elapsed: Duration },
    Complete { summary: BatchSummary },
    Cancelled,
}

#[derive(Debug, Clone)]
pub enum CellStatus {
    Generating,
    Done { value: String, tokens: u32 },
    Error { msg: String, retries: u32 },
}

#[derive(Debug, Clone, Default)]
pub struct BatchSummary {
    pub rows_processed: usize,
    pub total_tokens: u32,
    pub total_cost: f64,
    pub interrupted: bool,
    pub errors: Vec<String>,
}

pub async fn execute_batch(
    plan: ResolvedPlan,
    max_concurrent: usize,
    cancel: CancellationToken,
) -> (mpsc::Receiver<BatchProgress>, JoinHandle<Result<BatchSummary>>) {
    let (tx, rx) = mpsc::channel::<BatchProgress>(256);
    let semaphore = Arc::new(Semaphore::new(max_concurrent));

    let handle = tokio::spawn(async move {
        let total = plan.row_count;
        let mut set = JoinSet::new();
        let start = Instant::now();
        let mut summary = BatchSummary::default();

        for row in 0..total {
            let sem = semaphore.clone();
            let cancel = cancel.clone();
            let tx = tx.clone();
            let plan = plan.clone();

            set.spawn(async move {
                // Check cancellation before acquiring
                tokio::select! {
                    _permit = sem.acquire() => {
                        // Check cancellation after acquire
                        if cancel.is_cancelled() {
                            return Err(Error::Cancelled);
                        }

                        tx.send(BatchProgress::RowStarted { row }).await.ok();
                        let result = process_row(row, &plan).await;
                        tx.send(BatchProgress::RowComplete { row, tokens: 0, cost: 0.0 }).await.ok();
                        result
                    }
                    _ = cancel.cancelled() => {
                        Err(Error::Cancelled)
                    }
                }
            });
        }

        // Collect results
        while let Some(res) = set.join_next().await {
            match res {
                Ok(Ok(())) => {
                    summary.rows_processed += 1;
                    let _ = tx.send(BatchProgress::BatchStats {
                        done: summary.rows_processed,
                        total,
                        elapsed: start.elapsed(),
                    }).await;
                }
                Ok(Err(Error::Cancelled)) => {
                    set.abort_all();
                    summary.interrupted = true;
                    break;
                }
                Ok(Err(e)) => {
                    summary.errors.push(e.to_string());
                }
                Err(join_err) if join_err.is_cancelled() => {
                    break;
                }
                Err(join_err) => {
                    if join_err.is_panic() {
                        std::panic::resume_unwind(join_err.into_panic());
                    }
                }
            }
        }

        let _ = tx.send(BatchProgress::Complete { summary: summary.clone() }).await;
        Ok(summary)
    });

    (rx, handle)
}
```
