//! Shared Tauri-managed application state.

use std::collections::HashSet;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use tokio::sync::Mutex;

use crate::orchestrator::Orchestrator;

#[derive(Clone)]
pub struct AppState {
    pub db: Arc<Mutex<libsql::Connection>>,
    pub orchestrator: Option<Arc<Orchestrator>>,
    /// Set by `cancel_generation` to stop [`super::batch_cells::generate_cells`] between rows.
    pub cancel_generation: Arc<AtomicBool>,
    /// Run-aware cancellation flags for plan execution commands.
    pub canceled_plan_runs: Arc<Mutex<HashSet<String>>>,
}
